//! Canonical Rapier-backed mechanics world.
//!
//! This module owns every raw Rapier handle. Callers identify physical
//! entities and their parts with stable engine IDs and read authoritative
//! motion or normalized contact data after each step.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    hash::{BuildHasherDefault, Hasher},
    sync::Mutex,
    time::{Duration, Instant},
};

/// Fast non-cryptographic hasher for internal ID-to-index lookup tables.
/// Never used where iteration order affects simulation determinism.
#[derive(Default)]
pub(crate) struct FastHasher(u64);

impl Hasher for FastHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        let mut chunks = bytes.chunks_exact(8);
        for chunk in chunks.by_ref() {
            let word = u64::from_ne_bytes(chunk.try_into().unwrap());
            h = (h.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        let rem = chunks.remainder();
        if !rem.is_empty() {
            let mut tail = 0u64;
            for (i, &b) in rem.iter().enumerate() {
                tail |= (b as u64) << (i * 8);
            }
            h = (h.rotate_left(5) ^ tail).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        self.0 = h;
    }

    #[inline]
    fn write_u16(&mut self, i: u16) {
        self.0 = (self.0.rotate_left(5) ^ i as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.0 = (self.0.rotate_left(5) ^ i as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.0 = (self.0.rotate_left(5) ^ i as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

pub(crate) type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<FastHasher>>;

use engine_core::Vec2;
use rapier2d::prelude::{
    ActiveEvents, ActiveHooks, BroadPhaseBvh, CCDSolver, Collider, ColliderBuilder, ColliderHandle,
    ColliderSet, CollisionEvent, ContactPair, EventHandler, GenericJoint, Group, ImpulseJoint,
    ImpulseJointHandle, ImpulseJointSet, IntegrationParameters, InteractionGroups,
    InteractionTestMode, IslandManager, LockedAxes, MassProperties, MultibodyJointSet, NarrowPhase,
    PhysicsPipeline, PhysicsWorld as RapierWorld, Pose, QueryFilter, QueryFilterFlags, Ray,
    RigidBody, RigidBodyBuilder, RigidBodyHandle, RigidBodySet, RigidBodyType, SharedShape,
    SolverFlags, Vector,
};
use serde::{Deserialize, Serialize};

mod ball_cast;
pub use ball_cast::{BallCastHit, BallCastOptions, BallCastStatus};
mod ccd;
#[cfg(feature = "ccd-diagnostics")]
pub mod ccd_diagnostics;
mod clearance;
pub(crate) use clearance::{SolidDependency, SolidObstacles};
mod compression;
mod connection;
pub use connection::{
    AnchorSpec, ConnectionFailure, ConnectionLoadSample, ConnectionRejection, ConnectionSpec,
    ConnectionState, Flexure, FlexureSample, anchor_stiffness, hinge_stiffness,
};
#[cfg(feature = "query-diagnostics")]
mod connectivity;
#[cfg(feature = "query-diagnostics")]
pub use connectivity::{CapsuleConnectivity, ConnectivityGrid};
pub mod drag;
mod forecast_body;
pub mod loading;
use loading::response::gravity::Invalidation as GravityInvalidation;
mod point_projection;
pub use point_projection::{PointProjectionHit, PointProjectionOptions};
pub mod polar;
mod quarter_turn;
pub use quarter_turn::QuarterTurn;
mod query_snapshot;
mod surface_drive;
mod tether;
pub use query_snapshot::{
    AreaValidation, CapsuleQuery, LightingVisibility, MAX_LIGHT_COLLIDERS, MAX_LIGHT_FOOTPRINTS,
    MAX_OPTICAL_EXCLUSIONS, OpaqueFootprint, QueryArea, QueryChange, QueryColliderState,
    QueryFrame, QueryRegion, QuerySnapshot, RegionChanges, TranslucentFootprint,
    VisibilityCounters, light_collider_id,
};
pub use surface_drive::SurfaceDrive;
pub use tether::{TetherSpec, TetherState};
pub mod weapon;

const SNAPSHOT_VERSION: u32 = 1;
const LOADING_SNAPSHOT_VERSION: u32 = 2;
const RESPONSE_SNAPSHOT_VERSION: u32 = 3;
const ARRIVAL_SNAPSHOT_VERSION: u32 = 4;
const FLAT_ARRIVAL_SNAPSHOT_VERSION: u32 = 5;
const GRAVITY_SNAPSHOT_VERSION: u32 = 6;
const STACK_GRAVITY_SNAPSHOT_VERSION: u32 = 7;
const MASS_GRAVITY_SNAPSHOT_VERSION: u32 = 8;
const MASS_STACK_GRAVITY_SNAPSHOT_VERSION: u32 = 9;
const TRANSLATED_GRAVITY_SNAPSHOT_VERSION: u32 = 10;
const TRANSLATED_STACK_GRAVITY_SNAPSHOT_VERSION: u32 = 11;
const ORIENTED_GRAVITY_SNAPSHOT_VERSION: u32 = 12;
const ORIENTED_STACK_GRAVITY_SNAPSHOT_VERSION: u32 = 13;
const COMPRESSION_SNAPSHOT_VERSION: u32 = 14;
const DYNAMIC_COMPRESSION_SNAPSHOT_VERSION: u32 = 15;
const REBOUND_SNAPSHOT_VERSION: u32 = 16;
const FALLING_SUPPORT_SNAPSHOT_VERSION: u32 = 17;
const CHANGING_LOAD_SNAPSHOT_VERSION: u32 = 18;
const MOVING_SUPPORT_SNAPSHOT_VERSION: u32 = 19;
const PAIRED_COMPRESSION_SNAPSHOT_VERSION: u32 = 20;
const PAIRED_COMPRESSION_SNAPSHOT_TAG: u64 = 0x5041_4952_434f_4d50;
const COLLAPSING_SUPPORT_SNAPSHOT_VERSION: u32 = 21;
const COLLAPSING_SUPPORT_SNAPSHOT_TAG: u64 = 0x434f_4c4c_4150_5345;
const MOVING_COLLAPSE_SNAPSHOT_VERSION: u32 = 22;
const MOVING_COLLAPSE_SNAPSHOT_TAG: u64 = 0x4d4f_5645_434f_4c4c;
const PAIRED_COLLAPSE_SNAPSHOT_VERSION: u32 = 23;
const PAIRED_COLLAPSE_SNAPSHOT_TAG: u64 = 0x5041_4952_434f_4c4c;
const MOVING_SUPPORT_SNAPSHOT_TAG: u64 = 0x4d4f_5645_5355_5050;
const CHANGING_LOAD_SNAPSHOT_TAG: u64 = 0x4348_4e47_4c4f_4144;
const FALLING_SUPPORT_SNAPSHOT_TAG: u64 = 0x4641_4c4c_5355_5050;
const REBOUND_SNAPSHOT_TAG: u64 = 0x5245_424f_554e_4432;
const DYNAMIC_COMPRESSION_SNAPSHOT_TAG: u64 = 0x4459_4e43_4f4d_5052;
const COMPRESSION_SNAPSHOT_TAG: u64 = 0x434f_4d50_5245_5353;
/// Marks the weights carried into a step not yet taken, which follow
/// whatever else a snapshot holds and only when there are any.
const CARRIED_WEIGHT_SNAPSHOT_TAG: u64 = 0x4341_5252_4945_4457;
/// Marks the entities that pass through others, each with the other, which
/// follow the carried weights and only when there are any.
const PASS_THROUGH_SNAPSHOT_TAG: u64 = 0x5041_5353_5448_5255;
/// Marks the entities that are parts of pieces, each with its piece, which
/// follow the pass-throughs and only when there are any.
const PIECE_SNAPSHOT_TAG: u64 = 0x5049_4543_4553_4554;
/// Marks a capture that admits speculative arrivals. The tag carries nothing
/// else and comes first among a snapshot's tagged sections.
const SPECULATIVE_ARRIVALS_SNAPSHOT_TAG: u64 = 0x5350_4543_4152_5256;
const USER_DATA_COLLIDER_TAG: u128 = 0x43;
const USER_DATA_BODY_TAG: u128 = 0x42;
const USER_DATA_ROLE_SHIFT: u32 = 64;
const USER_DATA_PART_SHIFT: u32 = 96;
const USER_DATA_TAG_SHIFT: u32 = 112;

/// Stable scenario-selected identity for one physical entity or assembly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PhysicsId(u64);

impl PhysicsId {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn value(self) -> u64 {
        self.0
    }
}

/// Semantic role for one rigid body within an entity assembly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct BodyRole(u32);

impl BodyRole {
    pub const PRIMARY: Self = Self(0);

    pub const fn new(value: u32) -> Self {
        Self(value)
    }

    pub const fn value(self) -> u32 {
        self.0
    }
}

/// Semantic role for a collider. Several collider parts may share one role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ColliderRole(u32);

impl ColliderRole {
    pub const PRIMARY: Self = Self(0);

    pub const fn new(value: u32) -> Self {
        Self(value)
    }

    pub const fn value(self) -> u32 {
        self.0
    }
}

/// Semantic role for a joint within an entity assembly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct JointRole(u32);

impl JointRole {
    pub const PRIMARY: Self = Self(0);

    pub const fn new(value: u32) -> Self {
        Self(value)
    }

    pub const fn value(self) -> u32 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct BodyId {
    pub entity: PhysicsId,
    pub role: BodyRole,
}

impl BodyId {
    pub const fn new(entity: PhysicsId, role: BodyRole) -> Self {
        Self { entity, role }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ColliderId {
    pub entity: PhysicsId,
    pub role: ColliderRole,
    pub part: u16,
}

impl ColliderId {
    pub const fn new(entity: PhysicsId, role: ColliderRole, part: u16) -> Self {
        Self { entity, role, part }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct JointId {
    pub entity: PhysicsId,
    pub role: JointRole,
}

impl JointId {
    pub const fn new(entity: PhysicsId, role: JointRole) -> Self {
        Self { entity, role }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyKind {
    Dynamic,
    Fixed,
    KinematicPosition,
    KinematicVelocity,
}

impl BodyKind {
    fn to_rapier(self) -> RigidBodyType {
        match self {
            Self::Dynamic => RigidBodyType::Dynamic,
            Self::Fixed => RigidBodyType::Fixed,
            Self::KinematicPosition => RigidBodyType::KinematicPositionBased,
            Self::KinematicVelocity => RigidBodyType::KinematicVelocityBased,
        }
    }
}

/// Engine-native initial state and integration settings for one body.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodySpec {
    pub kind: BodyKind,
    pub position: Vec2,
    pub angle: f32,
    pub linear_velocity: Vec2,
    pub angular_velocity: f32,
    /// Constrain angular motion through the solver; translations remain free.
    pub lock_rotation: bool,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub gravity_scale: f32,
    pub can_sleep: bool,
    pub ccd_enabled: bool,
    /// How far ahead along its motion the body's contacts are predicted,
    /// so that it stops at a surface it reaches within a step instead of
    /// sinking into it first. Zero predicts none.
    pub soft_ccd_prediction: f32,
    pub additional_solver_iterations: usize,
}

impl Default for BodySpec {
    fn default() -> Self {
        Self {
            kind: BodyKind::Dynamic,
            position: Vec2::ZERO,
            angle: 0.0,
            linear_velocity: Vec2::ZERO,
            angular_velocity: 0.0,
            lock_rotation: false,
            linear_damping: 0.0,
            angular_damping: 0.0,
            gravity_scale: 1.0,
            can_sleep: true,
            ccd_enabled: false,
            soft_ccd_prediction: 0.0,
            additional_solver_iterations: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ColliderShape {
    Ball {
        radius: f32,
    },
    /// Vertical capsule; half_segment excludes the rounded caps.
    Capsule {
        half_segment: f32,
        radius: f32,
    },
    Cuboid {
        half_width: f32,
        half_height: f32,
    },
    ConvexPolygon {
        vertices: Vec<Vec2>,
    },
    Polyline {
        vertices: Vec<Vec2>,
    },
    /// A flat collection of convex children. Nested compounds and polylines
    /// are rejected before entering the backend.
    Compound {
        children: Vec<CompoundChild>,
    },
}

impl ColliderShape {
    /// Center of a uniform-density shape, in its own local coordinates.
    /// Uses the same backend shape construction as physical colliders, including
    /// convex-hull simplification. Does not create or query a physics world.
    pub fn local_center_of_mass(&self) -> Option<Vec2> {
        if !valid_shape(self) {
            return None;
        }
        let mass = build_shape(self)?.mass_properties(1.0);
        let center = from_rapier(mass.local_com);
        (mass.mass() > 0.0 && finite_vec2(center)).then_some(center)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompoundChild {
    pub shape: ColliderShape,
    pub position: Vec2,
    pub angle: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollisionGroups {
    pub memberships: u32,
    pub filter: u32,
}

impl CollisionGroups {
    pub const ALL: Self = Self {
        memberships: u32::MAX,
        filter: u32::MAX,
    };

    pub const NONE: Self = Self {
        memberships: 0,
        filter: 0,
    };

    pub const fn new(memberships: u32, filter: u32) -> Self {
        Self {
            memberships,
            filter,
        }
    }

    fn to_rapier(self) -> InteractionGroups {
        InteractionGroups::new(
            Group::from_bits_retain(self.memberships),
            Group::from_bits_retain(self.filter),
            InteractionTestMode::And,
        )
    }
}

impl Default for CollisionGroups {
    fn default() -> Self {
        Self::ALL
    }
}

/// Original solver groups saved by [`PhysicsWorld::exclude_solver_surface`]
/// for a specific live collider generation, restored by
/// [`PhysicsWorld::restore_solver_groups`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavedSolverGroup {
    id: ColliderId,
    handle: ColliderHandle,
    original: CollisionGroups,
}

/// Mass independent of a collision boundary approximation (2D polar inertia).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColliderMassProperties {
    pub center: Vec2,
    pub mass: f32,
    pub inertia: f32,
}

/// One collider attached to the body passed to [`PhysicsWorld::insert_body`]
/// or [`PhysicsWorld::insert_collider`].
#[derive(Debug, Clone, PartialEq)]
pub struct ColliderSpec {
    pub id: ColliderId,
    pub shape: ColliderShape,
    pub local_position: Vec2,
    pub local_angle: f32,
    pub density: f32,
    /// Optional material-based mass, in collider-local coordinates. Overrides density.
    pub mass_properties: Option<ColliderMassProperties>,
    pub friction: f32,
    pub restitution: f32,
    pub sensor: bool,
    pub collision_groups: CollisionGroups,
    pub solver_groups: CollisionGroups,
    /// Whether this collider opts into contact force/fallback events when the
    /// world collects events. A pair still emits events if the other collider
    /// opts in.
    pub collect_events: bool,
}

impl ColliderSpec {
    pub fn capsule(id: ColliderId, half_segment: f32, radius: f32) -> Self {
        Self {
            shape: ColliderShape::Capsule {
                half_segment,
                radius,
            },
            ..Self::ball(id, radius)
        }
    }

    pub fn ball(id: ColliderId, radius: f32) -> Self {
        Self {
            id,
            shape: ColliderShape::Ball { radius },
            local_position: Vec2::ZERO,
            local_angle: 0.0,
            density: 1.0,
            mass_properties: None,
            friction: 0.5,
            restitution: 0.0,
            sensor: false,
            collision_groups: CollisionGroups::ALL,
            solver_groups: CollisionGroups::ALL,
            collect_events: true,
        }
    }

    pub fn cuboid(id: ColliderId, half_width: f32, half_height: f32) -> Self {
        Self {
            id,
            shape: ColliderShape::Cuboid {
                half_width,
                half_height,
            },
            local_position: Vec2::ZERO,
            local_angle: 0.0,
            density: 1.0,
            mass_properties: None,
            friction: 0.5,
            restitution: 0.0,
            sensor: false,
            collision_groups: CollisionGroups::ALL,
            solver_groups: CollisionGroups::ALL,
            collect_events: true,
        }
    }

    pub fn convex_polygon(id: ColliderId, vertices: Vec<Vec2>) -> Self {
        Self {
            id,
            shape: ColliderShape::ConvexPolygon { vertices },
            local_position: Vec2::ZERO,
            local_angle: 0.0,
            density: 1.0,
            mass_properties: None,
            friction: 0.5,
            restitution: 0.0,
            sensor: false,
            collision_groups: CollisionGroups::ALL,
            solver_groups: CollisionGroups::ALL,
            collect_events: true,
        }
    }

    pub fn polyline(id: ColliderId, vertices: Vec<Vec2>) -> Self {
        Self {
            id,
            shape: ColliderShape::Polyline { vertices },
            local_position: Vec2::ZERO,
            local_angle: 0.0,
            density: 0.0,
            mass_properties: None,
            friction: 0.5,
            restitution: 0.0,
            sensor: false,
            collision_groups: CollisionGroups::ALL,
            solver_groups: CollisionGroups::ALL,
            collect_events: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysicsWorldConfig {
    pub gravity: Vec2,
    pub length_unit: f32,
    pub solver_iterations: usize,
    pub internal_stabilization_iterations: usize,
    pub max_ccd_substeps: usize,
    pub collect_events: bool,
}

impl Default for PhysicsWorldConfig {
    fn default() -> Self {
        Self {
            gravity: Vec2::ZERO,
            length_unit: 1.0,
            solver_iterations: 4,
            internal_stabilization_iterations: 1,
            max_ccd_substeps: 1,
            collect_events: true,
        }
    }
}

/// Authoritative motion read directly from one Rapier rigid body.
#[derive(Debug, Clone, Copy)]
pub struct BodyFrame {
    position: Vec2,
    world_com: Vector,
    linvel: Vector,
    angvel: f32,
}

impl BodyFrame {
    pub fn position(self) -> Vec2 {
        self.position
    }

    pub fn velocity_at(self, point: Vec2) -> Vec2 {
        let vels = rapier2d::dynamics::RigidBodyVelocity {
            linvel: self.linvel,
            angvel: self.angvel,
        };
        from_rapier(vels.velocity_at_point(to_rapier(point), self.world_com))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodyMotion {
    /// Body-frame origin in world coordinates; not necessarily the center of mass.
    pub position: Vec2,
    pub angle: f32,
    /// Center-of-mass velocity. Use `PhysicsWorld::velocity_at_point` elsewhere.
    pub linear_velocity: Vec2,
    pub angular_velocity: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodyMotionRecord {
    pub id: BodyId,
    pub motion: BodyMotion,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContactPoint {
    pub position: Vec2,
    pub normal: Vec2,
}

/// What a body's contacts did to it in a step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContactPush {
    /// The change their impulses, normal and friction, made to the body's
    /// velocity.
    pub velocity_change: Vec2,
    /// Where the contact that pushed hardest touches the body, its normal
    /// pointing from the body toward what it touches.
    pub strongest: ContactPoint,
}

/// A live solver contact on another body, viewed from the querying collider.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceContact {
    pub collider: ColliderId,
    pub position: Vec2,
    /// Point and outward normal in the supporting body's local frame. Unlike
    /// the solver's world point, this remains attached after body integration.
    pub local_surface: ContactPoint,
    /// Points out of the supporting surface toward the querying collider.
    pub normal: Vec2,
    pub velocity: Vec2,
    /// Angular velocity of the supporting body, in radians per second.
    pub angular_velocity: f32,
    /// Normal impulse applied in the final solve (tonne m/s), excluding the warm start.
    pub normal_impulse: f32,
    /// Signed separation used by the latest solver; positive is speculative.
    pub separation: f32,
    /// True when the solver computes impulses for this manifold
    /// (`SolverFlags::COMPUTE_IMPULSES`); false for contact-only pairs whose
    /// solver groups disable physical response.
    pub impulses_enabled: bool,
}

/// One solver-backed contact pair observed during the latest step, normalized
/// to stable collider order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContactEvent {
    pub collider_a: ColliderId,
    pub collider_b: ColliderId,
    /// Compound child identities keep impact aggregation local to each convex
    /// piece. The collider IDs still identify real physical colliders.
    pub subshape_a: Option<u32>,
    pub subshape_b: Option<u32>,
    pub point: Option<Vec2>,
    /// Surface point and outward normal in each parent body's local frame.
    /// These remain attached to the hit surfaces after motion or CCD substeps.
    pub local_contact_a: Option<ContactPoint>,
    pub local_contact_b: Option<ContactPoint>,
    /// Normal and impulse point from `collider_a` toward `collider_b`.
    pub normal: Vec2,
    pub impulse: Vec2,
    pub impulse_magnitude: f32,
    pub solver_contacts: usize,
    /// Minimum signed solver separation across occurrences in this step.
    /// Positive contacts are speculative; an applied impulse is still a
    /// physical response even if the solver kept the surfaces separated.
    pub minimum_separation: Option<f32>,
}

#[derive(Clone, Copy)]
struct EventSortKey {
    a_entity: u64,
    a_role_part: u64,
    a_sub: u64,
    b_entity: u64,
    b_role_part: u64,
    b_sub: u64,
    imp_desc: u32,
    idx: u32,
}

impl EventSortKey {
    #[inline(always)]
    fn same_pair_group(self, other: Self) -> bool {
        self.a_entity == other.a_entity
            && self.a_role_part == other.a_role_part
            && self.a_sub == other.a_sub
            && self.b_entity == other.b_entity
            && self.b_role_part == other.b_role_part
            && self.b_sub == other.b_sub
    }
}

#[inline(always)]
fn f32_total_order_key_desc(v: f32) -> u32 {
    let bits = v.to_bits();
    let mask = if (bits >> 31) != 0 {
        u32::MAX
    } else {
        0x8000_0000
    };
    !(bits ^ mask)
}

#[derive(Default)]
struct ContactEventCollector {
    events: Mutex<Vec<ContactEvent>>,
    sort_keys: Vec<EventSortKey>,
    compression: compression::Probes,
}

impl ContactEventCollector {
    fn clear(&self) {
        self.events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
    }
}

impl EventHandler for ContactEventCollector {
    fn handle_collision_event(
        &self,
        _bodies: &RigidBodySet,
        _colliders: &ColliderSet,
        _event: CollisionEvent,
        _contact_pair: Option<&ContactPair>,
    ) {
    }

    fn handle_contact_force_event(
        &self,
        _dt: f32,
        bodies: &RigidBodySet,
        colliders: &ColliderSet,
        contact_pair: &ContactPair,
        _total_force_magnitude: f32,
    ) {
        if self.compression.active() {
            self.compression.record(bodies, colliders, contact_pair);
            if self.compression.private() {
                return;
            }
        }
        let mut events = self
            .events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        append_contact_events(colliders, contact_pair, &mut events);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SensorIntersection {
    pub collider_a: ColliderId,
    pub collider_b: ColliderId,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayCastOptions {
    pub max_distance: f32,
    pub solid: bool,
    pub include_sensors: bool,
    pub collision_groups: CollisionGroups,
    pub exclude_entity: Option<PhysicsId>,
}

impl Default for RayCastOptions {
    fn default() -> Self {
        Self {
            max_distance: f32::MAX,
            solid: true,
            include_sensors: false,
            collision_groups: CollisionGroups::ALL,
            exclude_entity: None,
        }
    }
}

/// What [`PhysicsWorld::colliders_within`] looks for, and how much it may look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NearbyOptions {
    pub collision_groups: CollisionGroups,
    pub exclude_entity: Option<PhysicsId>,
    /// The most colliders looked at, whatever they turn out to be.
    pub max_visited: usize,
    /// The most returned.
    pub max_found: usize,
}

/// Colliders near a point, nearest first, and how many were looked at.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Nearby {
    pub colliders: Vec<ColliderId>,
    pub visited: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayHit {
    pub collider: ColliderId,
    pub point: Vec2,
    pub normal: Vec2,
    pub distance: f32,
}

/// Per-step timings and population counters from the canonical world.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PhysicsStepMetrics {
    pub wall_time: Duration,
    pub rapier_step_time: Duration,
    pub update_time: Duration,
    pub user_changes_time: Duration,
    pub kinematic_interpolation_time: Duration,
    pub collision_detection_time: Duration,
    pub broad_phase_time: Duration,
    pub final_broad_phase_time: Duration,
    pub narrow_phase_time: Duration,
    pub island_time: Duration,
    pub island_constraints_time: Duration,
    pub solver_time: Duration,
    /// Contact capture's time over the step's substeps, the material
    /// response's included. Zero in a world without capture.
    pub capture_time: Duration,
    /// None when the physics backend does not provide complete CCD timing.
    pub ccd_time: Option<Duration>,
    pub ccd_first_impact_time: Duration,
    pub ccd_clamping_time: Duration,
    pub ccd_substeps: usize,
    pub active_bodies: usize,
    pub sleeping_bodies: usize,
    pub candidate_pairs: usize,
    pub contact_pairs: usize,
    pub contacts: usize,
}

/// Optional scan of the final narrow-phase candidate graph. Candidates need
/// not touch; same-body shapes cannot generate solver contacts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PhysicsPairDiagnostics {
    pub same_body_candidates: usize,
    pub other_candidates: usize,
    /// Pairs awaiting narrow-phase cleanup after a collider was removed.
    pub removed_collider_candidates: usize,
    pub active_contact_pairs: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhysicsWorldError(String);

impl std::fmt::Display for PhysicsWorldError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for PhysicsWorldError {}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct BodyEntry {
    id: BodyId,
    handle: RigidBodyHandle,
    /// Cached solid bounding radius from the body origin (`Some(Some(r))` =
    /// solid with radius `r`, `Some(None)` = no enabled solid colliders,
    /// `None` = uncached, e.g. after deserialization).
    #[serde(skip)]
    solid_radius: Option<Option<f32>>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct ColliderEntry {
    id: ColliderId,
    parent: BodyId,
    handle: ColliderHandle,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct JointEntry {
    id: JointId,
    body_a: BodyId,
    body_b: BodyId,
    handle: ImpulseJointHandle,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct EntityRecord {
    bodies: Vec<BodyId>,
    colliders: Vec<ColliderId>,
    joints: Vec<JointId>,
}

/// Which entities' colliders pass through each other's, as
/// [`PhysicsWorld::pass_through`] and [`PhysicsWorld::join_piece`] let them.
/// The step's hooks ask it about each contact pair with a collider marked for
/// filtering.
#[derive(Clone, Copy)]
struct PassThrough<'a> {
    passes: &'a BTreeMap<PhysicsId, BTreeSet<PhysicsId>>,
    pieces: &'a BTreeMap<PhysicsId, u64>,
}

impl PassThrough<'_> {
    /// Whether any entity passes through another.
    fn any(self) -> bool {
        !self.passes.is_empty() || !self.pieces.is_empty()
    }

    /// Whether the colliders `a` and `b` pass through each other: one passes
    /// through the other, or the two are parts of one piece.
    fn between(self, colliders: &ColliderSet, a: ColliderHandle, b: ColliderHandle) -> bool {
        let entity = |handle| {
            colliders
                .get(handle)
                .and_then(|collider| decode_collider(collider.user_data))
                .map(|id| id.entity)
        };
        let (Some(a), Some(b)) = (entity(a), entity(b)) else {
            return false;
        };
        let passes = |from: PhysicsId, to: PhysicsId| {
            self.passes
                .get(&from)
                .is_some_and(|others| others.contains(&to))
        };
        let one_piece = self
            .pieces
            .get(&a)
            .is_some_and(|piece| self.pieces.get(&b) == Some(piece));
        passes(a, b) || passes(b, a) || one_piece
    }
}

/// Canonical application mechanics world.
pub struct PhysicsWorld {
    pub(crate) raw: RapierWorld,
    bodies: Vec<BodyEntry>,
    body_indices: FastMap<BodyId, usize>,
    colliders: Vec<ColliderEntry>,
    collider_indices: FastMap<ColliderId, usize>,
    joints: Vec<JointEntry>,
    joint_indices: FastMap<JointId, usize>,
    entities: BTreeMap<PhysicsId, EntityRecord>,
    contact_events: Vec<ContactEvent>,
    contact_event_collector: ContactEventCollector,
    sensor_intersections: Vec<SensorIntersection>,
    collect_events: bool,
    loading: Option<loading::LoadingState>,
    /// Bodies whose weight the next step carries; see [`Self::carry_weight`].
    carried_weights: Vec<RigidBodyHandle>,
    /// The entities whose colliders pass through others', each with its
    /// excluded counterparts; see [`Self::pass_through`] and
    /// [`Self::add_pass_through`].
    passes: BTreeMap<PhysicsId, BTreeSet<PhysicsId>>,
    /// The entities that are parts of pieces, each with its piece; see
    /// [`Self::join_piece`].
    pieces: BTreeMap<PhysicsId, u64>,
    /// Structural connections by identity, live or severed.
    connections: BTreeMap<JointId, connection::ConnectionRecord>,
    /// The connections the last step severed; see [`Self::severed_connections`].
    severed_connections: Vec<JointId>,
    /// Cached per-compound child summaries for fast `PolarSensor` rasterization.
    compound_summaries: FastMap<ColliderHandle, std::sync::Arc<polar::CompoundSummary>>,
    /// Optional `(natural_frequency_hz, damping_ratio)` softness applied to new
    /// rigid welds (`Joining::Weld`); `None` keeps Rapier's `joint_defaults()`.
    weld_softness: Option<(f32, f32)>,
    hinge_softness: Option<(f32, f32)>,
}

impl Clone for PhysicsWorld {
    fn clone(&self) -> Self {
        // Copy simulation state directly. Rapier's shared shapes keep immutable
        // terrain geometry cheap to copy; edits use copy-on-write. The pipeline
        // and event collector are workspaces, not shared simulation state. A
        // world with a loading capture goes through its snapshot instead: the
        // capture's state is restored from the snapshot's tails and has no
        // copy of its own.
        let mut clone = if self.loading.is_some() {
            let snapshot = self
                .snapshot_bytes()
                .expect("an in-memory physics world must serialize");
            Self::from_snapshot_bytes(&snapshot).expect("a same-build physics snapshot must load")
        } else {
            Self {
                raw: RapierWorld {
                    gravity: self.raw.gravity,
                    integration_parameters: self.raw.integration_parameters,
                    physics_pipeline: PhysicsPipeline::new(),
                    islands: self.raw.islands.clone(),
                    broad_phase: self.raw.broad_phase.clone(),
                    narrow_phase: self.raw.narrow_phase.clone(),
                    bodies: self.raw.bodies.clone(),
                    colliders: self.raw.colliders.clone(),
                    impulse_joints: self.raw.impulse_joints.clone(),
                    multibody_joints: self.raw.multibody_joints.clone(),
                    ccd_solver: self.raw.ccd_solver.clone(),
                },
                bodies: self.bodies.clone(),
                body_indices: self.body_indices.clone(),
                colliders: self.colliders.clone(),
                collider_indices: self.collider_indices.clone(),
                joints: self.joints.clone(),
                joint_indices: self.joint_indices.clone(),
                entities: self.entities.clone(),
                contact_events: Vec::new(),
                contact_event_collector: ContactEventCollector::default(),
                sensor_intersections: Vec::new(),
                collect_events: self.collect_events,
                loading: None,
                carried_weights: self.carried_weights.clone(),
                passes: self.passes.clone(),
                pieces: self.pieces.clone(),
                connections: self.connections.clone(),
                // Transient, like the contact events: a snapshot drops it too.
                severed_connections: Vec::new(),
                compound_summaries: self.compound_summaries.clone(),
                weld_softness: self.weld_softness,
                hinge_softness: self.hinge_softness,
            }
        };
        // Match snapshot restoration: report current contacts, without replaying
        // transient force callbacks from the source world's previous step.
        if clone.collect_events {
            if self.loading.as_ref().is_some_and(|s| s.gravity.is_some()) {
                // Gravity phases distinguish physical events from auxiliary
                // projections. Preserve that result, including after invalidation,
                // instead of reconstructing temporary kicks from the contact graph.
                clone.contact_events.clone_from(&self.contact_events);
                clone
                    .sensor_intersections
                    .clone_from(&self.sensor_intersections);
            } else {
                clone.rebuild_events();
            }
        }
        clone
    }
}

impl std::fmt::Debug for PhysicsWorld {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PhysicsWorld")
            .field("entities", &self.entities.len())
            .field("bodies", &self.bodies.len())
            .field("colliders", &self.colliders.len())
            .field("joints", &self.joints.len())
            .field("contacts", &self.contact_events.len())
            .field("sensor_intersections", &self.sensor_intersections.len())
            .field("collect_events", &self.collect_events)
            .finish()
    }
}

#[derive(Serialize)]
struct PhysicsSnapshotRef<'a> {
    version: u32,
    gravity: &'a Vector,
    integration_parameters: &'a IntegrationParameters,
    islands: &'a IslandManager,
    broad_phase: &'a BroadPhaseBvh,
    narrow_phase: &'a NarrowPhase,
    bodies: &'a RigidBodySet,
    colliders: &'a ColliderSet,
    impulse_joints: &'a ImpulseJointSet,
    multibody_joints: &'a MultibodyJointSet,
    ccd_solver: &'a CCDSolver,
    body_entries: &'a [BodyEntry],
    collider_entries: &'a [ColliderEntry],
    joint_entries: &'a [JointEntry],
    entities: &'a BTreeMap<PhysicsId, EntityRecord>,
    collect_events: bool,
}

#[derive(Deserialize)]
struct PhysicsSnapshot {
    version: u32,
    gravity: Vector,
    integration_parameters: IntegrationParameters,
    islands: IslandManager,
    broad_phase: BroadPhaseBvh,
    narrow_phase: NarrowPhase,
    bodies: RigidBodySet,
    colliders: ColliderSet,
    impulse_joints: ImpulseJointSet,
    multibody_joints: MultibodyJointSet,
    ccd_solver: CCDSolver,
    body_entries: Vec<BodyEntry>,
    collider_entries: Vec<ColliderEntry>,
    joint_entries: Vec<JointEntry>,
    entities: BTreeMap<PhysicsId, EntityRecord>,
    collect_events: bool,
}

/// Calling-thread counters for detecting accidental worlds/steps in consumers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhysicsActivity {
    /// Worlds built by `PhysicsWorld::new`.
    pub worlds: u64,
    pub steps: u64,
    /// Worlds dropped, clones and loaded snapshots included.
    pub dropped: u64,
}
thread_local! {
    static PHYSICS_ACTIVITY: std::cell::Cell<PhysicsActivity> = const { std::cell::Cell::new(PhysicsActivity { worlds: 0, steps: 0, dropped: 0 }) };
}
pub fn physics_activity() -> PhysicsActivity {
    PHYSICS_ACTIVITY.get()
}

impl Drop for PhysicsWorld {
    fn drop(&mut self) {
        // A world dropped while the thread shuts down goes uncounted.
        let _ = PHYSICS_ACTIVITY.try_with(|cell| {
            let mut c = cell.get();
            c.dropped += 1;
            cell.set(c);
        });
    }
}

impl PhysicsWorld {
    pub fn new(config: PhysicsWorldConfig) -> Self {
        PHYSICS_ACTIVITY.with(|cell| {
            let mut c = cell.get();
            c.worlds += 1;
            cell.set(c);
        });
        let config = normalized_world_config(config);
        let mut narrow_phase = NarrowPhase::with_query_dispatcher(ccd::CompoundCcdDispatcher);
        narrow_phase.set_fast_2d_narrow_phase(true);
        narrow_phase.set_skip_empty_ball_manifolds(true);
        if engine_core::parallel::enabled() {
            narrow_phase.set_parallel_join(Some(engine_core::parallel::join_dyn));
        }
        let mut raw = RapierWorld {
            gravity: to_rapier(config.gravity),
            narrow_phase,
            ..RapierWorld::default()
        };
        raw.integration_parameters.dt = 1.0 / 60.0;
        raw.integration_parameters.length_unit = config.length_unit;
        raw.integration_parameters.num_solver_iterations = config.solver_iterations;
        raw.integration_parameters
            .num_internal_stabilization_iterations = config.internal_stabilization_iterations;
        raw.integration_parameters.max_ccd_substeps = config.max_ccd_substeps;

        Self {
            raw,
            bodies: Vec::new(),
            body_indices: FastMap::default(),
            colliders: Vec::new(),
            collider_indices: FastMap::default(),
            joints: Vec::new(),
            joint_indices: FastMap::default(),
            entities: BTreeMap::new(),
            contact_events: Vec::new(),
            contact_event_collector: ContactEventCollector::default(),
            sensor_intersections: Vec::new(),
            collect_events: config.collect_events,
            loading: None,
            carried_weights: Vec::new(),
            passes: BTreeMap::new(),
            pieces: BTreeMap::new(),
            connections: BTreeMap::new(),
            severed_connections: Vec::new(),
            compound_summaries: FastMap::default(),
            weld_softness: None,
            hinge_softness: None,
        }
    }

    pub fn reserve(&mut self, bodies: usize, colliders: usize, joints: usize) {
        self.bodies.reserve(bodies);
        self.body_indices.reserve(bodies);
        self.colliders.reserve(colliders);
        self.collider_indices.reserve(colliders);
        self.joints.reserve(joints);
        self.joint_indices.reserve(joints);
    }

    pub fn entity_count(&self) -> usize {
        self.entities.len()
    }

    pub fn body_count(&self) -> usize {
        self.bodies.len()
    }

    pub fn joint_count(&self) -> usize {
        self.joints.len()
    }

    pub fn collider_count(&self) -> usize {
        self.colliders.len()
    }

    /// Stable identities for inspecting derived geometry without exposing Rapier.
    pub fn collider_ids(&self) -> impl ExactSizeIterator<Item = ColliderId> + '_ {
        self.colliders.iter().map(|entry| entry.id)
    }

    pub fn contains_entity(&self, id: PhysicsId) -> bool {
        self.entities.contains_key(&id)
    }

    /// Every entity in the world, in identity order.
    pub fn entity_ids(&self) -> impl ExactSizeIterator<Item = PhysicsId> + '_ {
        self.entities.keys().copied()
    }

    /// The bodies of `entity`, none if the world has no such entity.
    pub fn entity_bodies(&self, entity: PhysicsId) -> &[BodyId] {
        self.entities
            .get(&entity)
            .map_or(&[], |record| record.bodies.as_slice())
    }

    /// Every body's stable identity.
    pub fn body_ids(&self) -> impl ExactSizeIterator<Item = BodyId> + '_ {
        self.bodies.iter().map(|entry| entry.id)
    }

    /// Every joint's stable identity.
    pub fn joint_ids(&self) -> impl ExactSizeIterator<Item = JointId> + '_ {
        self.joints.iter().map(|entry| entry.id)
    }

    /// The first place the stable identities and Rapier's own sets disagree,
    /// if any. In a consistent world every body, collider and joint identity
    /// names exactly one live Rapier object, which names it back, a collider's
    /// parent and a joint's ends are the bodies their identities say, and each
    /// identity belongs to the entity records it should, once. A stale handle,
    /// an unnamed Rapier object or an identity listed twice is a fault.
    pub fn identity_fault(&self) -> Option<String> {
        let counts = |named: usize, indexed: usize, raw: usize| named == indexed && named == raw;
        if !counts(
            self.bodies.len(),
            self.body_indices.len(),
            self.raw.bodies.len(),
        ) || !counts(
            self.colliders.len(),
            self.collider_indices.len(),
            self.raw.colliders.len(),
        ) || !counts(
            self.joints.len(),
            self.joint_indices.len(),
            self.raw.impulse_joints.len(),
        ) {
            return Some(format!(
                "bodies {}/{}/{}, colliders {}/{}/{}, joints {}/{}/{} (named/indexed/Rapier)",
                self.bodies.len(),
                self.body_indices.len(),
                self.raw.bodies.len(),
                self.colliders.len(),
                self.collider_indices.len(),
                self.raw.colliders.len(),
                self.joints.len(),
                self.joint_indices.len(),
                self.raw.impulse_joints.len()
            ));
        }
        // With the counts equal, an object naming its own identity back makes
        // the mapping one to one.
        for (index, entry) in self.bodies.iter().enumerate() {
            if self.body_indices.get(&entry.id) != Some(&index)
                || self.raw.bodies.get(entry.handle).map(|body| body.user_data)
                    != Some(encode_body(entry.id))
            {
                return Some(format!("{:?} has a stale handle", entry.id));
            }
        }
        for (index, entry) in self.colliders.iter().enumerate() {
            let collider = self.raw.colliders.get(entry.handle);
            if self.collider_indices.get(&entry.id) != Some(&index)
                || collider.map(|collider| collider.user_data) != Some(encode_collider(entry.id))
            {
                return Some(format!("{:?} has a stale handle", entry.id));
            }
            if collider.and_then(|collider| collider.parent()) != self.body_handle(entry.parent) {
                return Some(format!(
                    "{:?} is not attached to {:?}",
                    entry.id, entry.parent
                ));
            }
        }
        for (index, entry) in self.joints.iter().enumerate() {
            let joint = self.raw.impulse_joints.get(entry.handle);
            if self.joint_indices.get(&entry.id) != Some(&index)
                || joint.map(|joint| (joint.body1(), joint.body2()))
                    != self
                        .body_handle(entry.body_a)
                        .zip(self.body_handle(entry.body_b))
            {
                return Some(format!("{:?} has a stale handle", entry.id));
            }
        }
        let mut bodies = vec![false; self.bodies.len()];
        let mut colliders = vec![false; self.colliders.len()];
        for (entity, record) in &self.entities {
            if record.bodies.is_empty() && record.colliders.is_empty() && record.joints.is_empty() {
                return Some(format!("{entity:?} has an empty record"));
            }
            for id in &record.bodies {
                match self.body_indices.get(id) {
                    Some(&index) if id.entity == *entity && !bodies[index] => bodies[index] = true,
                    _ => return Some(format!("{entity:?} lists {id:?} wrongly")),
                }
            }
            for id in &record.colliders {
                match self.collider_indices.get(id) {
                    Some(&index) if id.entity == *entity && !colliders[index] => {
                        colliders[index] = true;
                    }
                    _ => return Some(format!("{entity:?} lists {id:?} wrongly")),
                }
            }
            for id in &record.joints {
                let touches = self.joint_indices.get(id).is_some_and(|&index| {
                    let joint = &self.joints[index];
                    joint.body_a.entity == *entity || joint.body_b.entity == *entity
                });
                if !touches {
                    return Some(format!("{entity:?} lists {id:?} wrongly"));
                }
            }
        }
        if let Some(index) = bodies.iter().position(|listed| !listed) {
            return Some(format!("{:?} has no entity", self.bodies[index].id));
        }
        if let Some(index) = colliders.iter().position(|listed| !listed) {
            return Some(format!("{:?} has no entity", self.colliders[index].id));
        }
        for joint in &self.joints {
            for entity in [joint.body_a.entity, joint.body_b.entity] {
                if !self
                    .entities
                    .get(&entity)
                    .is_some_and(|record| record.joints.contains(&joint.id))
                {
                    return Some(format!("{entity:?} does not list {:?}", joint.id));
                }
            }
        }
        for (id, record) in &self.connections {
            let weld = self
                .joint_indices
                .get(id)
                .and_then(|&index| self.joints.get(index));
            if !record.consistent(weld) {
                return Some(format!("{id:?} disagrees with its weld"));
            }
        }
        None
    }

    pub fn contains_body(&self, id: BodyId) -> bool {
        self.body_indices.contains_key(&id)
    }

    pub fn contains_joint(&self, id: JointId) -> bool {
        self.joint_indices.contains_key(&id)
    }

    /// Live joints touching this body, including those owned by other entities.
    pub fn joints_on(&self, body: BodyId) -> impl Iterator<Item = JointId> + '_ {
        self.entities
            .get(&body.entity)
            .into_iter()
            .flat_map(|entity| entity.joints.iter().copied())
            .filter(move |id| {
                let joint = &self.joints[self.joint_indices[id]];
                joint.body_a == body || joint.body_b == body
            })
    }

    pub fn insert_body(&mut self, id: BodyId, spec: BodySpec, colliders: &[ColliderSpec]) -> bool {
        if self.body_indices.contains_key(&id)
            || !valid_body_spec(spec)
            || colliders
                .iter()
                .any(|collider| collider.id.entity != id.entity)
        {
            return false;
        }

        let mut collider_builders = Vec::with_capacity(colliders.len());
        for collider in colliders {
            if self.collider_indices.contains_key(&collider.id)
                || colliders
                    .iter()
                    .filter(|candidate| candidate.id == collider.id)
                    .count()
                    != 1
            {
                return false;
            }
            let Some(builder) = build_collider(collider, self.collect_events) else {
                return false;
            };
            collider_builders.push((collider.id, builder));
        }

        self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        let body = build_body(id, spec);
        let handle = self.raw.insert_body(body);
        let body_index = self.bodies.len();
        self.bodies.push(BodyEntry {
            id,
            handle,
            solid_radius: None,
        });
        self.body_indices.insert(id, body_index);
        self.entities.entry(id.entity).or_default().bodies.push(id);

        for (collider_id, collider) in collider_builders {
            let collider_handle = self.raw.insert_collider(collider, Some(handle));
            self.register_collider(collider_id, id, collider_handle);
        }
        self.refresh_body_solid_radius(id);
        true
    }

    pub fn insert_collider(&mut self, parent: BodyId, spec: &ColliderSpec) -> bool {
        if spec.id.entity != parent.entity || self.collider_indices.contains_key(&spec.id) {
            return false;
        }
        let Some(parent_handle) = self.body_handle(parent) else {
            return false;
        };
        let Some(collider) = build_collider(spec, self.collect_events) else {
            return false;
        };
        let handle = self.raw.insert_collider(collider, Some(parent_handle));
        self.register_collider(spec.id, parent, handle);
        self.refresh_body_solid_radius(parent);
        true
    }

    /// Atomically validate and replace one collider role on an existing body.
    /// Call at the lifecycle boundary, outside contact iteration. Motion, joints,
    /// sensors in other roles, and unrelated bodies retain their identities.
    #[inline]
    pub(crate) fn collects_events(&self) -> bool {
        self.collect_events
    }

    pub(crate) fn build_role_colliders(
        entity: PhysicsId,
        role: ColliderRole,
        specs: &[ColliderSpec],
        collect_events: bool,
    ) -> Option<Vec<(ColliderId, Collider)>> {
        let mut ids = BTreeSet::new();
        let mut builders = Vec::with_capacity(specs.len());
        for spec in specs {
            if spec.id.entity != entity || spec.id.role != role || !ids.insert(spec.id) {
                return None;
            }
            let collider = build_collider(spec, collect_events)?;
            builders.push((spec.id, collider));
        }
        builders.sort_by_key(|(id, _)| *id);
        Some(builders)
    }

    pub(crate) fn replace_built_colliders(
        &mut self,
        parent: BodyId,
        role: ColliderRole,
        builders: Vec<(ColliderId, Collider)>,
    ) -> bool {
        let Some(parent_handle) = self.body_handle(parent) else {
            return false;
        };
        let old: Vec<_> = self
            .colliders
            .iter()
            .filter(|entry| entry.id.entity == parent.entity && entry.id.role == role)
            .copied()
            .collect();
        if old.iter().any(|entry| entry.parent != parent) {
            return false;
        }
        let removed: BTreeSet<_> = old.iter().map(|entry| entry.id).collect();
        if !old.is_empty() || !builders.is_empty() {
            self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        }
        for entry in old {
            self.raw.remove_collider(entry.handle);
            self.remove_collider_mapping(entry.id);
        }
        if let Some(entity) = self.entities.get_mut(&parent.entity) {
            entity.colliders.retain(|id| !removed.contains(id));
        }
        self.contact_events.retain(|event| {
            !removed.contains(&event.collider_a) && !removed.contains(&event.collider_b)
        });
        self.sensor_intersections.retain(|event| {
            !removed.contains(&event.collider_a) && !removed.contains(&event.collider_b)
        });
        for (id, collider) in builders {
            let handle = self.raw.insert_collider(collider, Some(parent_handle));
            self.register_collider(id, parent, handle);
        }
        self.refresh_body_solid_radius(parent);
        true
    }

    /// Step the world before querying the new geometry through the broad phase.
    pub fn replace_colliders(
        &mut self,
        parent: BodyId,
        role: ColliderRole,
        specs: &[ColliderSpec],
    ) -> bool {
        if self.body_handle(parent).is_none() {
            return false;
        }
        let Some(builders) =
            Self::build_role_colliders(parent.entity, role, specs, self.collect_events)
        else {
            return false;
        };
        self.replace_built_colliders(parent, role, builders)
    }

    /// Reshape a cuboid collider where it is: `half` becomes its half extents
    /// and `local_position` its place on its body. It keeps its identity and
    /// its handle, so whatever holds on to it keeps holding, and the broad
    /// phase takes the new shape in at the next step. False for a collider the
    /// world does not have, one that is not a cuboid, or an extent that is not
    /// positive.
    pub fn set_cuboid(&mut self, id: ColliderId, half: Vec2, local_position: Vec2) -> bool {
        if !finite_vec2(half) || half.x <= 0.0 || half.y <= 0.0 || !finite_vec2(local_position) {
            return false;
        }
        let Some(handle) = self.collider_handle(id) else {
            return false;
        };
        let Some(collider) = self.raw.colliders.get_mut(handle) else {
            return false;
        };
        if collider.shape().as_cuboid().is_none() {
            return false;
        }
        collider.set_shape(SharedShape::cuboid(half.x, half.y));
        collider.set_translation_wrt_parent(to_rapier(local_position));
        if let Some(&collider_idx) = self.collider_indices.get(&id) {
            let parent = self.colliders[collider_idx].parent;
            self.refresh_body_solid_radius(parent);
        }
        self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        true
    }

    /// Retag only colliders with the specified solver mask. This leaves
    /// detection, sensors, queries and custom exclusions intact. Returns the
    /// number changed, so callers can also include newly arrived bodies.
    pub fn replace_solver_groups(&mut self, from: CollisionGroups, to: CollisionGroups) -> usize {
        let from = from.to_rapier();
        let to = to.to_rapier();
        let mut changed = 0;
        for entry in &self.colliders {
            if self.raw.colliders[entry.handle].solver_groups() == from && from != to {
                self.raw.colliders[entry.handle].set_solver_groups(to);
                changed += 1;
            }
        }
        if changed > 0 {
            self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        }
        changed
    }

    /// Rewrites every collider belonging to `entity` whose solver groups equal
    /// `from` to `to`, leaving collision groups, sensors and queries intact.
    pub fn replace_entity_solver_groups(
        &mut self,
        entity: PhysicsId,
        from: CollisionGroups,
        to: CollisionGroups,
    ) -> usize {
        let from = from.to_rapier();
        let to = to.to_rapier();
        if from == to {
            return 0;
        }
        let mut changed = 0;
        for entry in &self.colliders {
            if entry.id.entity == entity && self.raw.colliders[entry.handle].solver_groups() == from
            {
                self.raw.colliders[entry.handle].set_solver_groups(to);
                changed += 1;
            }
        }
        if changed > 0 {
            self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        }
        changed
    }

    /// Removes `surface_bits` from the solver filter of every collider whose
    /// solver memberships are not exactly `only_memberships`, preserving all
    /// other collision and solver group bits (such as `FIGHT` or wreck groups).
    /// Returns the original solver groups for each modified live collider so
    /// [`Self::restore_solver_groups`] can undo exactly those edits.
    pub fn exclude_solver_surface(
        &mut self,
        surface_bits: u32,
        only_memberships: u32,
    ) -> Vec<SavedSolverGroup> {
        let mut saved = Vec::new();
        for entry in &self.colliders {
            let groups = self.raw.colliders[entry.handle].solver_groups();
            let memberships = groups.memberships.bits();
            let filter = groups.filter.bits();
            if memberships != only_memberships && (filter & surface_bits) != 0 {
                self.raw.colliders[entry.handle].set_solver_groups(
                    CollisionGroups::new(memberships, filter & !surface_bits).to_rapier(),
                );
                saved.push(SavedSolverGroup {
                    id: entry.id,
                    handle: entry.handle,
                    original: CollisionGroups::new(memberships, filter),
                });
            }
        }
        if !saved.is_empty() {
            self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        }
        saved
    }

    /// Restores solver groups previously recorded by
    /// [`Self::exclude_solver_surface`] for colliders that are still live at
    /// the same collider generation.
    pub fn restore_solver_groups(&mut self, saved: &[SavedSolverGroup]) -> usize {
        let mut restored = 0;
        for entry in saved {
            if self.collider_handle(entry.id) != Some(entry.handle) {
                continue;
            }
            let target = entry.original.to_rapier();
            if self.raw.colliders[entry.handle].solver_groups() != target {
                self.raw.colliders[entry.handle].set_solver_groups(target);
                restored += 1;
            }
        }
        if restored > 0 {
            self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        }
        restored
    }

    /// Changes what a collider meets: `groups` take the place of its
    /// collision groups, and the next step makes and drops its contacts by
    /// them. False for a collider the world does not have.
    pub fn set_collision_groups(&mut self, id: ColliderId, groups: CollisionGroups) -> bool {
        let Some(handle) = self.collider_handle(id) else {
            return false;
        };
        let Some(collider) = self.raw.colliders.get_mut(handle) else {
            return false;
        };
        collider.set_collision_groups(groups.to_rapier());
        self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        true
    }

    /// Lets the colliders of `entity` and of `other` pass through each other
    /// until [`Self::end_pass_through`], as a round leaving the tank that
    /// fired it does. From the next step the two make no contact, even where
    /// they rest on each other, while each still meets everything else. Only
    /// contacts stop: sensors and queries still see both. That step wakes
    /// `entity`'s bodies and any near them. Replaces any previous pass-throughs
    /// held by `entity`; use [`Self::add_pass_through`] to keep existing ones.
    /// False when the world lacks either entity, or for `other` the same as
    /// `entity`.
    pub fn pass_through(&mut self, entity: PhysicsId, other: PhysicsId) -> bool {
        if entity == other
            || !self.entities.contains_key(&other)
            || !self.entities.contains_key(&entity)
        {
            return false;
        }
        self.passes.insert(entity, BTreeSet::from([other]));
        self.refilter(entity);
        true
    }

    /// Adds `other` to the entities whose colliders pass through `entity`'s,
    /// keeping any existing pass-throughs held by `entity`, until
    /// [`Self::remove_pass_through`] or [`Self::end_pass_through`]. False when
    /// the world lacks either entity, or for `other` the same as `entity`.
    pub fn add_pass_through(&mut self, entity: PhysicsId, other: PhysicsId) -> bool {
        if entity == other
            || !self.entities.contains_key(&other)
            || !self.entities.contains_key(&entity)
        {
            return false;
        }
        self.passes.entry(entity).or_default().insert(other);
        self.refilter(entity);
        true
    }

    /// Ends `entity`'s pass-through with `other`, keeping any other
    /// pass-throughs `entity` holds. From the next step their colliders meet
    /// again, and that step wakes `entity`'s bodies and any near them. False
    /// when `entity` does not pass through `other`.
    pub fn remove_pass_through(&mut self, entity: PhysicsId, other: PhysicsId) -> bool {
        let Some(others) = self.passes.get_mut(&entity) else {
            return false;
        };
        if !others.remove(&other) {
            return false;
        }
        if others.is_empty() {
            self.passes.remove(&entity);
        }
        self.refilter(entity);
        true
    }

    /// Ends every pass-through initiated by `entity`: from the next step its
    /// colliders meet the other entities' again, and that step wakes
    /// `entity`'s bodies and any near them. False for an entity that passes
    /// through nothing.
    pub fn end_pass_through(&mut self, entity: PhysicsId) -> bool {
        if self.passes.remove(&entity).is_none() {
            return false;
        }
        self.refilter(entity);
        true
    }

    /// Makes `entity` a part of `piece`: from the next step its colliders pass
    /// through those of every other part of the piece, as the parts of one
    /// jointed structure overlap where they join, while each still meets
    /// everything else that its collision groups let it. Only contacts stop:
    /// sensors and queries still see every part. That step wakes `entity`'s
    /// bodies and any near them. An entity is a part of one piece at a time,
    /// the last named here, and a piece is any number its caller chooses.
    /// False when the world lacks the entity.
    pub fn join_piece(&mut self, entity: PhysicsId, piece: u64) -> bool {
        if !self.entities.contains_key(&entity) {
            return false;
        }
        if self.pieces.insert(entity, piece) != Some(piece) {
            self.refilter(entity);
        }
        true
    }

    /// Ends what [`Self::join_piece`] began for `entity`: from the next step
    /// its colliders meet the piece's other parts again, and that step wakes
    /// `entity`'s bodies and any near them. False for an entity that is a part
    /// of no piece.
    pub fn leave_piece(&mut self, entity: PhysicsId) -> bool {
        if self.pieces.remove(&entity).is_none() {
            return false;
        }
        self.refilter(entity);
        true
    }

    /// The piece `entity` is a part of, if any.
    pub fn piece_of(&self, entity: PhysicsId) -> Option<u64> {
        self.pieces.get(&entity).copied()
    }

    /// Marks `entity`'s colliders for the step's hooks to filter their contact
    /// pairs while it passes through another or is a part of a piece, and
    /// unmarks them otherwise. Either way the step looks at their pairs again.
    fn refilter(&mut self, entity: PhysicsId) {
        let filter = self.passes.contains_key(&entity) || self.pieces.contains_key(&entity);
        let colliders = self
            .entities
            .get(&entity)
            .map_or_else(Vec::new, |record| record.colliders.clone());
        for id in colliders {
            self.filter_contact_pairs(id, filter);
        }
    }

    /// Ends every pass-through that names `entity` as the one passed through,
    /// keeping any other pass-throughs those callers hold.
    fn end_passes_naming(&mut self, entity: PhysicsId) {
        let named: Vec<_> = self
            .passes
            .iter()
            .filter(|&(_, others)| others.contains(&entity))
            .map(|(from, _)| *from)
            .collect();
        for from in named {
            self.remove_pass_through(from, entity);
        }
    }

    /// The first entity whose colliders `entity`'s pass through, if any.
    pub fn passes_through(&self, entity: PhysicsId) -> Option<PhysicsId> {
        self.passes
            .get(&entity)
            .and_then(|others| others.iter().next().copied())
    }

    /// Whether `entity` has an active pass-through entry targeting `other`.
    pub fn passes_through_entity(&self, entity: PhysicsId, other: PhysicsId) -> bool {
        self.passes
            .get(&entity)
            .is_some_and(|others| others.contains(&other))
    }

    /// Marks the collider `id` for the step's hooks to filter its contact
    /// pairs, or unmarks it. Rapier looks at a pair again only once one of its
    /// colliders changes, and skips pairs at rest, so this changes the
    /// collider's place on its body to the same place. On the next step Rapier
    /// then wakes the body and any near it, and recomputes the body's mass
    /// from its colliders, which comes out the same.
    fn filter_contact_pairs(&mut self, id: ColliderId, filter: bool) {
        let Some(handle) = self.collider_handle(id) else {
            return;
        };
        if let Some(collider) = self.raw.colliders.get_mut(handle) {
            let mut hooks = collider.active_hooks();
            hooks.set(ActiveHooks::FILTER_CONTACT_PAIRS, filter);
            collider.set_active_hooks(hooks);
            if let Some(&place) = collider.position_wrt_parent() {
                collider.set_position_wrt_parent(place);
            }
        }
    }

    pub fn remove_entity(&mut self, entity: PhysicsId) -> bool {
        let Some(record) = self.entities.get(&entity).cloned() else {
            return false;
        };
        self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        if let Some(loading) = &mut self.loading {
            loading.retire_entity(entity);
        }

        for joint in record.joints {
            self.remove_joint(joint);
        }
        self.connections
            .retain(|_, connection| !connection.touches(entity));
        for body in record.bodies {
            if let Some(handle) = self.body_handle(body) {
                self.raw.remove_body(handle);
            }
            self.remove_body_mapping(body);
        }
        for collider in record.colliders {
            self.remove_collider_mapping(collider);
        }
        self.entities.remove(&entity);
        // It passes through nothing now, nothing passes through it, and it is
        // a part of no piece.
        self.end_pass_through(entity);
        self.end_passes_naming(entity);
        self.pieces.remove(&entity);
        true
    }

    /// Move `entity` into `target` as it is. Its bodies keep their pose,
    /// velocity, mass, sleep state and gravity scale, its colliders keep every
    /// property, and all of them keep their identities. It passes through
    /// what it passed through here, if anything, and what passed through it
    /// here no longer does. It is a part of the same piece there, if it was
    /// one here. Only contact history
    /// stays behind, as it would for a body inserted there. Refused, changing
    /// neither world, when the entity has joints or connections, severed ones
    /// included, when `target` already has it, or when the two worlds differ
    /// in collecting contact events, which each collider is built for.
    pub fn transfer_entity(&mut self, entity: PhysicsId, target: &mut PhysicsWorld) -> bool {
        let Some(record) = self.entities.get(&entity) else {
            return false;
        };
        if !record.joints.is_empty()
            || self.connections.values().any(|c| c.touches(entity))
            || target.entities.contains_key(&entity)
            || self.collect_events != target.collect_events
        {
            return false;
        }
        let record = self.entities.remove(&entity).expect("a checked entity");
        if let Some(other) = self.passes.remove(&entity) {
            target.passes.insert(entity, other);
        }
        if let Some(piece) = self.pieces.remove(&entity) {
            target.pieces.insert(entity, piece);
        }
        self.end_passes_naming(entity);
        self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        target.invalidate_gravity(GravityInvalidation::ExternalEdit);
        if let Some(loading) = &mut self.loading {
            loading.retire_entity(entity);
        }
        for body in record.bodies {
            let handle = self.body_handle(body).expect("an entity's body");
            // Reattach in the body's own order, which its mass is summed in.
            let attached = self.raw.bodies[handle].colliders().to_vec();
            let mut colliders = Vec::with_capacity(attached.len());
            for collider_handle in attached {
                let id = record
                    .colliders
                    .iter()
                    .copied()
                    .find(|id| self.collider_handle(*id) == Some(collider_handle))
                    .expect("an entity's collider");
                let collider = self
                    .raw
                    .colliders
                    .remove(
                        collider_handle,
                        &mut self.raw.islands,
                        &mut self.raw.bodies,
                        false,
                    )
                    .expect("a registered collider");
                self.remove_collider_mapping(id);
                colliders.push((id, collider));
            }
            let moved = self.raw.remove_body(handle).expect("a registered body");
            self.remove_body_mapping(body);
            let handle = target.raw.insert_body(moved);
            target.body_indices.insert(body, target.bodies.len());
            target.bodies.push(BodyEntry {
                id: body,
                handle,
                solid_radius: None,
            });
            target.entities.entry(entity).or_default().bodies.push(body);
            for (id, collider) in colliders {
                let collider_handle = target.raw.insert_collider(collider, Some(handle));
                target.register_collider(id, body, collider_handle);
            }
            target.refresh_body_solid_radius(body);
            // Attaching adds each collider's mass to what the body already
            // carried. Count it again from the colliders, as a step would.
            target.raw.bodies[handle]
                .recompute_mass_properties_from_colliders(&target.raw.colliders);
        }
        true
    }

    pub fn motion(&self, id: BodyId) -> Option<BodyMotion> {
        let handle = self.body_handle(id)?;
        self.raw.bodies.get(handle).map(body_motion)
    }

    /// Position, linear velocity and angular velocity without computing `atan2`
    /// for callers that do not need the body's orientation angle.
    #[inline]
    pub fn kinematics(&self, id: BodyId) -> Option<(Vec2, Vec2, f32)> {
        let handle = self.body_handle(id)?;
        let body = self.raw.bodies.get(handle)?;
        Some((
            from_rapier(body.translation()),
            from_rapier(body.linvel()),
            body.angvel(),
        ))
    }

    /// Position, raw `(cos, sin)` rotation components, linear velocity and
    /// angular velocity without computing `atan2`. Call [`rotation_angle`]
    /// lazily only when the scalar angle is actually needed.
    #[inline]
    pub fn raw_motion(&self, id: BodyId) -> Option<(Vec2, (f32, f32), Vec2, f32)> {
        let handle = self.body_handle(id)?;
        let body = self.raw.bodies.get(handle)?;
        let rot = body.rotation();
        Some((
            from_rapier(body.translation()),
            (rot.re, rot.im),
            from_rapier(body.linvel()),
            body.angvel(),
        ))
    }

    /// Visit every body's incoming motion and world center of mass directly
    /// from the dense body list without per-body map lookups or allocations.
    pub(crate) fn visit_incoming_motions(
        &self,
        dt: f32,
        mut visit: impl FnMut(BodyId, BodyMotion, Vec2),
    ) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        for entry in &self.bodies {
            let Some(body) = self.raw.bodies.get(entry.handle) else {
                continue;
            };
            let mut motion = body_motion(body);
            if body.is_fixed() {
                motion.linear_velocity = Vec2::ZERO;
                motion.angular_velocity = 0.0;
            } else if body.body_type() == RigidBodyType::KinematicPositionBased {
                let center = body.local_center_of_mass();
                motion.linear_velocity =
                    from_rapier((body.next_position() * center - body.position() * center) / dt);
                motion.angular_velocity =
                    (body.next_position().rotation * body.rotation().inverse()).angle() / dt;
            }
            visit(entry.id, motion, from_rapier(body.center_of_mass()));
        }
    }

    /// Motion entering a solve, including a position-driven body's prescribed
    /// velocity for this timestep. Its previous solved velocity can be stale.
    pub fn incoming_motion(&self, id: BodyId, dt: f32) -> Option<BodyMotion> {
        if !dt.is_finite() || dt <= 0.0 {
            return None;
        }
        let body = self.raw.bodies.get(self.body_handle(id)?)?;
        let mut motion = body_motion(body);
        if body.is_fixed() {
            motion.linear_velocity = Vec2::ZERO;
            motion.angular_velocity = 0.0;
        } else if body.body_type() == RigidBodyType::KinematicPositionBased {
            let center = body.local_center_of_mass();
            motion.linear_velocity =
                from_rapier((body.next_position() * center - body.position() * center) / dt);
            motion.angular_velocity =
                (body.next_position().rotation * body.rotation().inverse()).angle() / dt;
        }
        Some(motion)
    }

    /// The half extents of a single, centered box on the body's axes.
    /// Water uses the current collider even when a growing body has changed.
    pub(crate) fn centered_box(&self, id: BodyId) -> Option<Vec2> {
        let body = self.raw.bodies.get(self.body_handle(id)?)?;
        // A contact-only, massless attachment (such as a branch's
        // needles) adds no displaced volume to the weighted hull.
        let mut solid = body
            .colliders()
            .iter()
            .map(|h| &self.raw.colliders[*h])
            .filter(|c| c.mass() > 0.0);
        let collider = solid.next()?;
        if solid.next().is_some() {
            return None;
        }
        if !body.is_dynamic()
            || !collider.is_enabled()
            || collider.is_sensor()
            || collider.position_wrt_parent().copied().unwrap_or_default() != Pose::default()
        {
            return None;
        }
        Some(from_rapier(collider.shape().as_cuboid()?.half_extents))
    }

    /// Current world-space min/max of one body's enabled solid colliders.
    /// Allocation-free and local to that body's parts; sensors do not enlarge
    /// physical support. Uses the current body pose even before the next step.
    pub fn body_solid_bounds(&self, id: BodyId) -> Option<(Vec2, Vec2)> {
        let body = self.raw.bodies.get(self.body_handle(id)?)?;
        body.colliders()
            .iter()
            .filter_map(|handle| self.raw.colliders.get(*handle))
            .filter(|collider| collider.is_enabled() && !collider.is_sensor())
            .map(|collider| {
                let pose =
                    body.position() * collider.position_wrt_parent().copied().unwrap_or_default();
                let bounds = collider.shape().compute_aabb(&pose);
                (from_rapier(bounds.mins), from_rapier(bounds.maxs))
            })
            .reduce(|(min, max), (next_min, next_max)| {
                (
                    Vec2::new(min.x.min(next_min.x), min.y.min(next_min.y)),
                    Vec2::new(max.x.max(next_max.x), max.y.max(next_max.y)),
                )
            })
    }

    /// Conservative radius about the body's origin, from current enabled solid
    /// shapes in body-local coordinates. Independent of the body's world angle.
    /// None means missing/disabled body or no solid shapes; sensors do not enlarge it.
    pub fn body_solid_radius(&self, id: BodyId) -> Option<f32> {
        let index = *self.body_indices.get(&id)?;
        let body = self.raw.bodies.get(self.bodies[index].handle)?;
        if !body.is_enabled() {
            return None;
        }
        match self.bodies[index].solid_radius {
            Some(cached) => cached,
            None => self.compute_solid_radius(body),
        }
    }

    /// Conservative current solid bound about an explicit body-local point.
    pub fn body_solid_radius_about(&self, id: BodyId, local_center: Vec2) -> Option<f32> {
        if !finite_vec2(local_center) {
            return None;
        }
        let body = self.raw.bodies.get(self.body_handle(id)?)?;
        if !body.is_enabled() {
            return None;
        }
        let center = to_rapier(local_center);
        body.colliders()
            .iter()
            .filter_map(|handle| self.raw.colliders.get(*handle))
            .filter(|collider| collider.is_enabled() && !collider.is_sensor())
            .map(|collider| {
                let pose = collider.position_wrt_parent().copied().unwrap_or_default();
                let sphere = collider.shape().compute_bounding_sphere(&pose);
                (sphere.center - center).length() + sphere.radius
            })
            .reduce(f32::max)
    }

    fn compute_solid_radius(&self, body: &RigidBody) -> Option<f32> {
        if !body.is_enabled() {
            return None;
        }
        body.colliders()
            .iter()
            .filter_map(|handle| self.raw.colliders.get(*handle))
            .filter(|collider| collider.is_enabled() && !collider.is_sensor())
            .map(|collider| {
                let pose = collider.position_wrt_parent().copied().unwrap_or_default();
                if pose.translation.x == 0.0 && pose.translation.y == 0.0 {
                    if let Some(cuboid) = collider.shape().as_cuboid() {
                        return cuboid.half_extents.length();
                    }
                    if let Some(ball) = collider.shape().as_ball() {
                        return ball.radius;
                    }
                }
                let sphere = collider.shape().compute_bounding_sphere(&pose);
                sphere.center.length() + sphere.radius
            })
            .reduce(f32::max)
    }

    fn refresh_body_solid_radius(&mut self, id: BodyId) {
        let Some(&index) = self.body_indices.get(&id) else {
            return;
        };
        let handle = self.bodies[index].handle;
        let radius = self
            .raw
            .bodies
            .get(handle)
            .and_then(|body| self.compute_solid_radius(body));
        self.bodies[index].solid_radius = Some(radius);
    }

    #[cfg(test)]
    pub(crate) fn solid_body_motions(
        &self,
        excluded_entity: PhysicsId,
    ) -> impl Iterator<Item = (BodyMotionRecord, f32, bool)> + '_ {
        self.solid_body_motions_filtered(excluded_entity, CollisionGroups::ALL)
    }

    pub(crate) fn solid_body_motions_filtered(
        &self,
        excluded_entity: PhysicsId,
        groups: CollisionGroups,
    ) -> impl Iterator<Item = (BodyMotionRecord, f32, bool)> + '_ {
        let all = groups == CollisionGroups::ALL;
        let filter = groups.to_rapier();
        self.bodies.iter().filter_map(move |entry| {
            if entry.id.entity == excluded_entity {
                return None;
            }
            let body = self.raw.bodies.get(entry.handle)?;
            if !body.is_enabled() {
                return None;
            }
            let radius = if all {
                match entry.solid_radius {
                    Some(cached) => cached?,
                    None => self.compute_solid_radius(body)?,
                }
            } else {
                let mut any_match = false;
                let mut any_skip = false;
                for handle in body.colliders() {
                    let Some(collider) = self.raw.colliders.get(*handle) else {
                        continue;
                    };
                    if !collider.is_enabled() || collider.is_sensor() {
                        continue;
                    }
                    if collider.collision_groups().test(filter) {
                        any_match = true;
                    } else {
                        any_skip = true;
                    }
                }
                if !any_match {
                    return None;
                }
                if !any_skip {
                    match entry.solid_radius {
                        Some(cached) => cached?,
                        None => self.compute_solid_radius(body)?,
                    }
                } else {
                    body.colliders()
                        .iter()
                        .filter_map(|handle| self.raw.colliders.get(*handle))
                        .filter(|collider| {
                            collider.is_enabled()
                                && !collider.is_sensor()
                                && collider.collision_groups().test(filter)
                        })
                        .map(|collider| {
                            let pose = collider.position_wrt_parent().copied().unwrap_or_default();
                            if pose.translation.x == 0.0 && pose.translation.y == 0.0 {
                                if let Some(cuboid) = collider.shape().as_cuboid() {
                                    return cuboid.half_extents.length();
                                }
                                if let Some(ball) = collider.shape().as_ball() {
                                    return ball.radius;
                                }
                            }
                            let sphere = collider.shape().compute_bounding_sphere(&pose);
                            sphere.center.length() + sphere.radius
                        })
                        .reduce(f32::max)?
                }
            };
            Some((
                BodyMotionRecord {
                    id: entry.id,
                    motion: body_motion(body),
                },
                radius,
                body.is_fixed(),
            ))
        })
    }

    /// A point fixed to a body, where it is now, by the body's own pose and
    /// with no trigonometry of its own.
    pub fn body_point_to_world(&self, id: BodyId, local: Vec2) -> Option<Vec2> {
        let body = self.raw.bodies.get(self.body_handle(id)?)?;
        finite_vec2(local).then(|| from_rapier(*body.position() * to_rapier(local)))
    }

    /// Where a world point sits in a body's own frame, the inverse of
    /// [`Self::body_point_to_world`].
    pub fn world_point_to_body(&self, id: BodyId, point: Vec2) -> Option<Vec2> {
        let body = self.raw.bodies.get(self.body_handle(id)?)?;
        finite_vec2(point).then(|| from_rapier(body.position().inverse() * to_rapier(point)))
    }

    /// A direction fixed to a body, turned with it into world coordinates.
    pub fn body_vector_to_world(&self, id: BodyId, local: Vec2) -> Option<Vec2> {
        let body = self.raw.bodies.get(self.body_handle(id)?)?;
        finite_vec2(local).then(|| from_rapier(body.position().rotation * to_rapier(local)))
    }

    /// A world direction turned into a body's own frame.
    pub fn world_vector_to_body(&self, id: BodyId, vector: Vec2) -> Option<Vec2> {
        let body = self.raw.bodies.get(self.body_handle(id)?)?;
        finite_vec2(vector)
            .then(|| from_rapier(body.position().rotation.inverse() * to_rapier(vector)))
    }

    /// Velocity at a world-space point, accounting for an off-center mass.
    /// `BodyMotion::position` is the body origin, whereas its linear velocity
    /// is Rapier's center-of-mass velocity. They need not coincide.
    pub fn velocity_at_point(&self, id: BodyId, point: Vec2) -> Option<Vec2> {
        if !finite_vec2(point) {
            return None;
        }
        let body = self.raw.bodies.get(self.body_handle(id)?)?;
        Some(from_rapier(body.velocity_at_point(to_rapier(point))))
    }

    /// Snapshot of one body's pose and velocity frame for repeated point
    /// velocity queries within the same step, matching `velocity_at_point`.
    pub fn body_frame(&self, id: BodyId) -> Option<BodyFrame> {
        let body = self.raw.bodies.get(self.body_handle(id)?)?;
        Some(BodyFrame {
            position: from_rapier(body.position().translation),
            world_com: body.center_of_mass(),
            linvel: body.linvel(),
            angvel: body.angvel(),
        })
    }

    /// Velocity at a world point fixed to a body through the coming step of
    /// `dt`. A position-driven body moves as its next pose prescribes, which
    /// its solved velocity, a step old, need not show.
    pub fn incoming_velocity_at_point(&self, id: BodyId, point: Vec2, dt: f32) -> Option<Vec2> {
        if !finite_vec2(point) || !dt.is_finite() || dt <= 0.0 {
            return None;
        }
        let body = self.raw.bodies.get(self.body_handle(id)?)?;
        let point = to_rapier(point);
        Some(from_rapier(if body.is_fixed() {
            Vector::ZERO
        } else if body.body_type() == RigidBodyType::KinematicPositionBased {
            (*body.next_position() * (body.position().inverse() * point) - point) / dt
        } else {
            body.velocity_at_point(point)
        }))
    }

    pub fn motions(&self) -> impl ExactSizeIterator<Item = BodyMotionRecord> + '_ {
        self.bodies.iter().map(|entry| BodyMotionRecord {
            id: entry.id,
            motion: body_motion(&self.raw.bodies[entry.handle]),
        })
    }

    pub fn body_mass(&self, id: BodyId) -> Option<f32> {
        let handle = self.body_handle(id)?;
        self.raw.bodies.get(handle).map(RigidBody::mass)
    }

    pub fn collider_friction(&self, id: ColliderId) -> Option<f32> {
        let handle = self.collider_handle(id)?;
        self.raw.colliders.get(handle).map(Collider::friction)
    }

    pub fn body_kind(&self, id: BodyId) -> Option<BodyKind> {
        let body = self.raw.bodies.get(self.body_handle(id)?)?;
        Some(match body.body_type() {
            RigidBodyType::Dynamic => BodyKind::Dynamic,
            RigidBodyType::Fixed => BodyKind::Fixed,
            RigidBodyType::KinematicPositionBased => BodyKind::KinematicPosition,
            RigidBodyType::KinematicVelocityBased => BodyKind::KinematicVelocity,
        })
    }

    pub fn center_of_mass(&self, id: BodyId) -> Option<Vec2> {
        let body = self.raw.bodies.get(self.body_handle(id)?)?;
        Some(from_rapier(body.center_of_mass()))
    }

    /// Scalar rotational inertia about the COM. Non-dynamic bodies are not
    /// force-responsive and return None. Rapier remains the mass authority.
    pub fn dynamic_body_inertia(&self, id: BodyId) -> Option<f32> {
        let body = self.raw.bodies.get(self.body_handle(id)?)?;
        body.is_dynamic()
            .then(|| body.mass_properties().local_mprops.principal_inertia())
    }

    pub fn body_rotation_locked(&self, id: BodyId) -> Option<bool> {
        let body = self.raw.bodies.get(self.body_handle(id)?)?;
        Some(body.is_rotation_locked())
    }

    /// Make edited collider mass, inertia, and center of mass available before
    /// the next step. The caller chooses how velocity should change after a cut.
    pub fn refresh_mass_properties(&mut self, id: BodyId) -> bool {
        let Some(handle) = self.body_handle(id) else {
            return false;
        };
        // Ordinary worlds do not need a copy (additional mass may own a Box).
        let before = self
            .loading
            .as_ref()
            .is_some_and(|l| l.gravity.is_some())
            .then(|| self.raw.bodies[handle].mass_properties().clone());
        self.raw.bodies[handle].recompute_mass_properties_from_colliders(&self.raw.colliders);
        if before
            .as_ref()
            .is_some_and(|old| self.raw.bodies[handle].mass_properties() != old)
        {
            self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        }
        true
    }

    /// Update one collider's explicit mass properties and immediately recompute
    /// its parent body's mass, inertia, and center of mass while preserving the
    /// body's current linear and angular velocity.
    pub fn set_collider_mass_properties(
        &mut self,
        id: ColliderId,
        mass: ColliderMassProperties,
    ) -> bool {
        if !finite_vec2(mass.center)
            || !mass.mass.is_finite()
            || mass.mass <= 0.0
            || !mass.inertia.is_finite()
            || mass.inertia <= 0.0
        {
            return false;
        }
        let (Some(collider_handle), Some(body_id)) =
            (self.collider_handle(id), self.collider_body(id))
        else {
            return false;
        };
        let Some(collider) = self.raw.colliders.get_mut(collider_handle) else {
            return false;
        };
        collider.set_mass_properties(MassProperties::new(
            to_rapier(mass.center),
            mass.mass,
            mass.inertia,
        ));
        if !self.refresh_mass_properties(body_id) {
            return false;
        }
        if let Some(body) = self.body_mut(body_id)
            && body.is_dynamic()
        {
            body.wake_up(true);
        }
        true
    }

    pub fn set_body_kind(&mut self, id: BodyId, kind: BodyKind, wake_up: bool) -> bool {
        let Some(body) = self.body_mut(id) else {
            return false;
        };
        let before = body.body_type();
        body.set_body_type(kind.to_rapier(), wake_up);
        if body.body_type() != before {
            self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        }
        true
    }

    pub fn gravity_scale(&self, id: BodyId) -> Option<f32> {
        let body = self.raw.bodies.get(self.body_handle(id)?)?;
        Some(body.gravity_scale())
    }

    /// Suspend an assembly's body during an authored entrance. Disabled
    /// bodies keep their identity and pose but do not collide or simulate.
    pub fn set_body_enabled(&mut self, id: BodyId, enabled: bool) -> bool {
        let Some(body) = self.body_mut(id) else {
            return false;
        };
        let changed = body.is_enabled() != enabled;
        body.set_enabled(enabled);
        if changed {
            if let Some(&index) = self.body_indices.get(&id) {
                self.bodies[index].solid_radius = None;
            }
            self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        }
        true
    }

    /// Carry a dynamic body's weight through the next step only. That step
    /// applies the body's whole weight as one impulse before it solves, and
    /// keeps gravity off the body while it does. Impulses that hold a body up
    /// then meet its weight at once, not across the solver's substeps, which
    /// would let them lift it faster than they mean to. A body nobody carries
    /// again falls as every other body does. Refused for a body that is
    /// missing or not dynamic.
    pub fn carry_weight(&mut self, id: BodyId) -> bool {
        let Some(handle) = self.body_handle(id) else {
            return false;
        };
        if !self
            .raw
            .bodies
            .get(handle)
            .is_some_and(RigidBody::is_dynamic)
        {
            return false;
        }
        if !self.carried_weights.contains(&handle) {
            self.carried_weights.push(handle);
            self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        }
        true
    }

    pub(crate) fn is_weight_carried(&self, id: BodyId) -> bool {
        self.body_handle(id)
            .is_some_and(|handle| self.carried_weights.contains(&handle))
    }

    /// How fast a body's own motion dies away, linear then angular, as its
    /// spec's `linear_damping` and `angular_damping` set them.
    pub fn damping(&self, id: BodyId) -> Option<(f32, f32)> {
        let body = self.raw.bodies.get(self.body_handle(id)?)?;
        Some((body.linear_damping(), body.angular_damping()))
    }

    /// Change how fast a body's own motion dies away without rebuilding it,
    /// as its spec's `linear_damping` and `angular_damping` set it. Refused
    /// for a missing body or a rate that is negative or not finite.
    pub fn set_damping(&mut self, id: BodyId, linear: f32, angular: f32) -> bool {
        if !(linear.is_finite() && linear >= 0.0 && angular.is_finite() && angular >= 0.0) {
            return false;
        }
        let Some(before) = self.damping(id) else {
            return false;
        };
        if before != (linear, angular) {
            let body = self.body_mut(id).expect("a body with damping");
            body.set_linear_damping(linear);
            body.set_angular_damping(angular);
            self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        }
        true
    }

    /// Change acceleration without rebuilding a body or discarding its contacts.
    pub fn set_gravity_scale(&mut self, id: BodyId, scale: f32, wake_up: bool) -> bool {
        if !scale.is_finite() {
            return false;
        }
        let Some(body) = self.body_mut(id) else {
            return false;
        };
        let before = body.gravity_scale();
        body.set_gravity_scale(scale, wake_up);
        if body.gravity_scale() != before {
            self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        }
        true
    }

    pub fn set_pose(&mut self, id: BodyId, position: Vec2, angle: f32, wake_up: bool) -> bool {
        if !finite_vec2(position) || !angle.is_finite() {
            return false;
        }
        let Some(body) = self.body_mut(id) else {
            return false;
        };
        let before = *body.position();
        body.set_position(Pose::new(to_rapier(position), angle), wake_up);
        if *body.position() != before {
            self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        }
        true
    }

    pub fn set_next_kinematic_pose(&mut self, id: BodyId, position: Vec2, angle: f32) -> bool {
        if !finite_vec2(position) || !angle.is_finite() {
            return false;
        }
        let Some(body) = self.body_mut(id) else {
            return false;
        };
        let before = *body.next_position();
        body.set_next_kinematic_position(Pose::new(to_rapier(position), angle));
        if *body.next_position() != before {
            self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        }
        true
    }

    pub fn set_velocity(
        &mut self,
        id: BodyId,
        linear_velocity: Vec2,
        angular_velocity: f32,
        wake_up: bool,
    ) -> bool {
        if !finite_vec2(linear_velocity) || !angular_velocity.is_finite() {
            return false;
        }
        let Some(body) = self.body_mut(id) else {
            return false;
        };
        let before = (body.linvel(), body.angvel());
        body.set_linvel(to_rapier(linear_velocity), wake_up);
        body.set_angvel(angular_velocity, wake_up);
        if (body.linvel(), body.angvel()) != before {
            self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        }
        true
    }

    /// End a body's force interval without clearing any other owner's inputs.
    pub fn clear_body_forces(&mut self, id: BodyId) {
        if let Some(body) = self.body_mut(id)
            && (body.user_force() != Vector::ZERO || body.user_torque() != 0.)
        {
            body.reset_forces(false);
            body.reset_torques(false);
            self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        }
    }

    pub fn clear_forces(&mut self) {
        let mut changed = false;
        let bodies = &self.bodies;
        let raw_bodies = &mut self.raw.bodies;
        for entry in bodies {
            if let Some(body) = raw_bodies.get_mut(entry.handle) {
                changed |= body.user_force() != Vector::ZERO || body.user_torque() != 0.0;
                body.reset_forces(false);
                body.reset_torques(false);
            }
        }
        if changed {
            self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        }
    }

    pub fn apply_force(&mut self, id: BodyId, force: Vec2, wake_up: bool) -> bool {
        if !finite_vec2(force) {
            return false;
        }
        let Some(body) = self.body_mut(id) else {
            return false;
        };
        let before = body.user_force();
        body.add_force(to_rapier(force), wake_up);
        if body.user_force() != before {
            self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        }
        true
    }

    pub fn apply_acceleration(&mut self, id: BodyId, acceleration: Vec2, wake_up: bool) -> bool {
        if !finite_vec2(acceleration) {
            return false;
        }
        let Some(body) = self.body_mut(id) else {
            return false;
        };
        let before = body.user_force();
        let force = to_rapier(acceleration) * body.mass();
        body.add_force(force, wake_up);
        if body.user_force() != before {
            self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        }
        true
    }

    pub fn apply_impulse(&mut self, id: BodyId, impulse: Vec2, wake_up: bool) -> bool {
        if !finite_vec2(impulse) {
            return false;
        }
        let Some(body) = self.body_mut(id) else {
            return false;
        };
        let before = (body.linvel(), body.angvel());
        body.apply_impulse(to_rapier(impulse), wake_up);
        if (body.linvel(), body.angvel()) != before {
            self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        }
        true
    }

    /// Apply an impulse at a world-space point. Rapier derives both translation
    /// and rotation from the body's mass, inertia, and center of mass.
    pub fn apply_impulse_at_point(
        &mut self,
        id: BodyId,
        impulse: Vec2,
        point: Vec2,
        wake_up: bool,
    ) -> bool {
        if !finite_vec2(impulse) || !finite_vec2(point) {
            return false;
        }
        let Some(body) = self.body_mut(id) else {
            return false;
        };
        let before = (body.linvel(), body.angvel());
        body.apply_impulse_at_point(to_rapier(impulse), to_rapier(point), wake_up);
        if (body.linvel(), body.angvel()) != before {
            self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        }
        true
    }

    /// Torque about the center of mass. Like other forces, persists until
    /// `clear_forces`; Rapier applies inverse inertia during integration.
    pub fn apply_torque(&mut self, id: BodyId, torque: f32, wake_up: bool) -> bool {
        if !torque.is_finite() {
            return false;
        }
        let Some(body) = self.body_mut(id) else {
            return false;
        };
        let before = body.user_torque();
        body.add_torque(torque, wake_up);
        if body.user_torque() != before {
            self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        }
        true
    }

    /// Apply a mass-independent linear velocity change as a center-of-mass
    /// impulse.
    ///
    /// Rapier retains authority over inertial mass, locked axes, body kind,
    /// sleeping, and joint response. For continuous fields, `apply_acceleration`
    /// distributes the force over solver substeps instead of one initial kick.
    pub fn apply_velocity_delta(
        &mut self,
        id: BodyId,
        delta_velocity: Vec2,
        wake_up: bool,
    ) -> bool {
        if !finite_vec2(delta_velocity) {
            return false;
        }
        let Some(body) = self.body_mut(id) else {
            return false;
        };
        let before = (body.linvel(), body.angvel());
        let impulse = to_rapier(delta_velocity) * body.mass();
        body.apply_impulse(impulse, wake_up);
        if (body.linvel(), body.angvel()) != before {
            self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        }
        true
    }

    pub fn set_gravity(&mut self, gravity: Vec2) -> bool {
        if !finite_vec2(gravity) {
            return false;
        }
        let next = to_rapier(gravity);
        if self.raw.gravity != next {
            self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        }
        self.raw.gravity = next;
        true
    }

    pub fn gravity(&self) -> Vec2 {
        from_rapier(self.raw.gravity)
    }

    /// Retune the solver's length scale on a world that outlives the geometry
    /// it was built for. A world whose characteristic size has changed keeps the
    /// construction-time scale otherwise, which leaves its tolerances calibrated
    /// for the old one. Rejected without mutating unless finite and positive, to
    /// match the construction-time normalization.
    pub fn set_length_unit(&mut self, length_unit: f32) -> bool {
        if !length_unit.is_finite() || length_unit <= 0.0 {
            return false;
        }
        self.raw.integration_parameters.length_unit = length_unit;
        true
    }

    pub fn length_unit(&self) -> f32 {
        self.raw.integration_parameters.length_unit
    }

    /// Cap Baumgarte softness on future rigid welds (`Joining::Weld`) so
    /// sub-millimeter `f32` quantization on distant orbiting bodies does not
    /// amplify into impulses during short CCD remainder substeps. Rejected
    /// without mutating unless both parameters are finite and positive.
    pub fn set_weld_softness(&mut self, natural_frequency: f32, damping_ratio: f32) -> bool {
        if !natural_frequency.is_finite()
            || natural_frequency <= 0.0
            || !damping_ratio.is_finite()
            || damping_ratio <= 0.0
        {
            return false;
        }
        self.weld_softness = Some((natural_frequency, damping_ratio));
        true
    }

    /// Cap Baumgarte softness on future hinge/flexure locked axes
    /// (`Joining::Hinge` / `Joining::Flexure`) so sub-millimeter `f32`
    /// quantization on distant orbiting bodies does not amplify into explosive
    /// impulses during short CCD remainder substeps. Rejected without mutating
    /// unless both parameters are finite and positive.
    pub fn set_hinge_softness(&mut self, natural_frequency: f32, damping_ratio: f32) -> bool {
        if !natural_frequency.is_finite()
            || natural_frequency <= 0.0
            || !damping_ratio.is_finite()
            || damping_ratio <= 0.0
        {
            return false;
        }
        self.hinge_softness = Some((natural_frequency, damping_ratio));
        true
    }

    /// Enable or disable continuous collision detection on a live rigid body.
    pub fn set_ccd_enabled(&mut self, id: BodyId, enabled: bool) -> bool {
        let Some(body) = self.body_mut(id) else {
            return false;
        };
        body.enable_ccd(enabled);
        true
    }

    pub fn step(&mut self, dt_seconds: f32) -> PhysicsStepMetrics {
        self.step_with_surface_drives(dt_seconds, &[])
    }

    /// Advance with transient moving surfaces. The caller supplies each step's
    /// commands; no motor configuration is hidden outside a scenario snapshot.
    pub fn step_with_surface_drives(
        &mut self,
        dt_seconds: f32,
        drives: &[SurfaceDrive],
    ) -> PhysicsStepMetrics {
        self.step_internal(dt_seconds, drives, true, None)
    }

    fn step_internal(
        &mut self,
        dt_seconds: f32,
        drives: &[SurfaceDrive],
        reset_loading: bool,
        flight: Option<&std::sync::atomic::AtomicBool>,
    ) -> PhysicsStepMetrics {
        if dt_seconds.is_finite()
            && dt_seconds > 0.0
            && let Some(loading) = &mut self.loading
        {
            loading.invalidate_gravity(GravityInvalidation::OtherStep);
            loading.invalidate_arrival_proofs();
        }
        self.step_controlled(dt_seconds, drives, reset_loading, flight, None)
    }

    fn step_controlled(
        &mut self,
        dt_seconds: f32,
        drives: &[SurfaceDrive],
        reset_loading: bool,
        flight: Option<&std::sync::atomic::AtomicBool>,
        arrival: Option<&dyn loading::ArrivalControl>,
    ) -> PhysicsStepMetrics {
        let _span = crate::profile::span("world_step");
        if reset_loading && let Some(loading) = &mut self.loading {
            loading.begin_step();
        }
        if !dt_seconds.is_finite() || dt_seconds <= 0.0 {
            self.contact_events.clear();
            self.contact_event_collector.clear();
            self.contact_event_collector.compression = Default::default();
            self.sensor_intersections.clear();
            return PhysicsStepMetrics::default();
        }
        PHYSICS_ACTIVITY.with(|cell| {
            let mut c = cell.get();
            c.steps += 1;
            cell.set(c);
        });
        self.raw.integration_parameters.dt = dt_seconds;

        // Rapier 0.34 interpolates a position-based target over each CCD
        // substep's dt, spending the full move in the first substep and then
        // reporting zero velocity. Integrate the prescribed full-step velocity
        // instead, so moving ground cannot kick its passengers during CCD.
        // Restore the public position-based control mode after the solve.
        let mut kinematic_targets = Vec::new();
        if self.raw.integration_parameters.max_ccd_substeps > 1 {
            for entry in &self.bodies {
                let body = &self.raw.bodies[entry.handle];
                if body.body_type() != RigidBodyType::KinematicPositionBased
                    || body.next_position() == body.position()
                {
                    continue;
                }
                let body = &mut self.raw.bodies[entry.handle];
                body.recompute_mass_properties_from_colliders(&self.raw.colliders);
                let target = *body.next_position();
                let center = body.local_center_of_mass();
                let velocity = (target * center - *body.position() * center) / dt_seconds;
                let spin = (target.rotation * body.rotation().inverse()).angle() / dt_seconds;
                body.set_body_type(RigidBodyType::KinematicVelocityBased, false);
                body.set_linvel(velocity, false);
                body.set_angvel(spin, false);
                kinematic_targets.push((entry.handle, target));
            }
        }

        // A carried body meets its whole weight now, and none of it across
        // the solver's substeps. Its own gravity scale returns after the solve.
        let gravity = self.raw.gravity;
        let carried: Vec<(RigidBodyHandle, f32)> = std::mem::take(&mut self.carried_weights)
            .into_iter()
            .filter_map(|handle| {
                let body = self.raw.bodies.get_mut(handle)?;
                if !body.is_dynamic() || !body.is_enabled() {
                    return None;
                }
                let scale = body.gravity_scale();
                body.apply_impulse(gravity * (scale * body.mass() * dt_seconds), true);
                body.set_gravity_scale(0.0, false);
                Some((handle, scale))
            })
            .collect();

        let capture_loading = self.loading.is_some();
        if let Some(loading) = &mut self.loading {
            loading.sync_handles(&self.collider_indices, &self.colliders);
        }
        let hooks = loading::Hooks {
            report_applied_contact_impulses: false,
            arrival,
            flight,
            speculative: loading::SpeculativeSweep {
                gravity: self.raw.gravity,
                dt: dt_seconds,
                solver_iterations: self.raw.integration_parameters.num_solver_iterations,
            },
            drives: surface_drive::DriveHooks(drives),
            loading: self.loading.as_mut().map(Mutex::new),
            external_constraints: self.raw.gravity != Vector::ZERO
                || !self.raw.impulse_joints.is_empty()
                || self.raw.multibody_joints.iter().next().is_some(),
            passes: PassThrough {
                passes: &self.passes,
                pieces: &self.pieces,
            },
        };
        let restored_hooks =
            hooks
                .drives
                .enable(&mut self.raw, &self.collider_indices, &self.colliders);
        let probes = &mut self.contact_event_collector.compression;
        probes.begin(self.collect_events);
        let started = Instant::now();
        if self.collect_events || probes.active() {
            self.contact_event_collector.clear();
            self.raw
                .step_with_events(&hooks, &self.contact_event_collector);
        } else if !drives.is_empty()
            || capture_loading
            || hooks.passes.any()
            || self
                .bodies
                .iter()
                .any(|entry| self.raw.bodies[entry.handle].soft_ccd_prediction() > 0.0)
        {
            self.raw.step_with_events(&hooks, &());
        } else {
            self.raw.step();
        }
        let wall_time = started.elapsed();
        for (handle, scale) in carried {
            if let Some(body) = self.raw.bodies.get_mut(handle) {
                body.set_gravity_scale(scale, false);
            }
        }
        for (handle, flags) in restored_hooks {
            if let Some(collider) = self.raw.colliders.get_mut(handle) {
                collider.set_active_hooks(flags);
            }
        }
        for (handle, target) in kinematic_targets {
            let body = &mut self.raw.bodies[handle];
            body.set_body_type(RigidBodyType::KinematicPositionBased, false);
            // Preserve the exact prescribed endpoint instead of feeding f32
            // integration drift into the following step's velocity. Only the
            // kinematic driver is corrected; dynamic passengers are untouched.
            body.set_position(target, false);
            let children = body.colliders().to_vec();
            for child in children {
                let collider = &mut self.raw.colliders[child];
                collider.set_position(target * collider.position_wrt_parent().copied().unwrap());
                let aabb = collider
                    .compute_broad_phase_aabb(&self.raw.integration_parameters, &self.raw.bodies);
                self.raw
                    .broad_phase
                    .set_aabb(&self.raw.integration_parameters, child, aabb);
            }
        }
        self.charge_connections(dt_seconds);
        for index in 0..self.bodies.len() {
            if self.bodies[index].solid_radius.is_none() {
                let handle = self.bodies[index].handle;
                let radius = self
                    .raw
                    .bodies
                    .get(handle)
                    .and_then(|body| self.compute_solid_radius(body));
                self.bodies[index].solid_radius = Some(radius);
            }
        }

        let counts = if self.collect_events {
            Some(self.rebuild_events_inner(true))
        } else {
            self.contact_events.clear();
            self.sensor_intersections.clear();
            None
        };

        self.backend_step_metrics_with_counts(wall_time, counts)
    }

    // Shared by ordinary steps and certified internal gravity phases. Timings
    // are observational; they do not participate in snapshot/replay identity.
    fn backend_step_metrics(&self, wall_time: Duration) -> PhysicsStepMetrics {
        self.backend_step_metrics_with_counts(wall_time, None)
    }

    fn backend_step_metrics_with_counts(
        &self,
        wall_time: Duration,
        counts: Option<(usize, usize, usize)>,
    ) -> PhysicsStepMetrics {
        let counters = self.raw.physics_pipeline.counters;
        let (candidate_pairs, contact_pairs, contacts) = counts.unwrap_or_else(|| {
            let candidate_pairs = self.raw.narrow_phase.contact_pair_count();
            let mut contact_pairs = 0;
            let mut contacts = 0;
            for pair in self.raw.narrow_phase.active_contact_pairs() {
                let mut pair_contacts = 0usize;
                for manifold in &pair.manifolds {
                    pair_contacts += manifold.data.solver_contacts.len();
                }
                if pair_contacts > 0 {
                    contact_pairs += 1;
                    contacts += pair_contacts;
                }
            }
            (candidate_pairs, contact_pairs, contacts)
        });

        PhysicsStepMetrics {
            wall_time,
            rapier_step_time: counters.step_time(),
            update_time: counters.stages.update_time.time(),
            user_changes_time: counters.stages.user_changes.time(),
            kinematic_interpolation_time: counters.custom_time(),
            collision_detection_time: counters.stages.collision_detection_time.time(),
            broad_phase_time: counters.cd.broad_phase_time.time(),
            final_broad_phase_time: counters.cd.final_broad_phase_time.time(),
            narrow_phase_time: counters.cd.narrow_phase_time.time(),
            island_time: counters.stages.island_construction_time.time(),
            island_constraints_time: counters.stages.island_constraints_collection_time.time(),
            solver_time: counters.stages.solver_time.time(),
            capture_time: self
                .loading
                .as_ref()
                .map_or(Duration::ZERO, loading::LoadingState::capture_time),
            // The vendored backend times both substep selection and clamping,
            // accumulating across every substep (see SPACEWARS_PATCH.md).
            ccd_time: Some(counters.stages.ccd_time.time()),
            ccd_first_impact_time: counters.ccd.first_impact_time.time(),
            ccd_clamping_time: counters.ccd.toi_computation_time.time(),
            ccd_substeps: counters.ccd.num_substeps,
            active_bodies: self.raw.islands.active_bodies().count(),
            sleeping_bodies: self
                .bodies
                .iter()
                .filter_map(|entry| self.raw.bodies.get(entry.handle))
                .filter(|body| body.is_dynamic() && body.is_sleeping())
                .count(),
            candidate_pairs,
            contact_pairs,
            contacts,
        }
    }

    pub fn collect_events(&self) -> bool {
        self.collect_events
    }

    pub fn solver_iterations(&self) -> usize {
        self.raw.integration_parameters.num_solver_iterations
    }

    pub fn contact_events(&self) -> &[ContactEvent] {
        &self.contact_events
    }

    /// Scan only when profiling: this is linear in the candidate-pair count,
    /// which can greatly exceed the number of live contacts.
    pub fn pair_diagnostics(&self) -> PhysicsPairDiagnostics {
        let mut result = PhysicsPairDiagnostics::default();
        for pair in self.raw.contact_pairs() {
            let (Some(a), Some(b)) = (
                self.raw.colliders.get(pair.collider1),
                self.raw.colliders.get(pair.collider2),
            ) else {
                result.removed_collider_candidates += 1;
                continue;
            };
            let a = a.parent();
            let b = b.parent();
            if a.is_some() && a == b {
                result.same_body_candidates += 1;
            } else {
                result.other_candidates += 1;
            }
            result.active_contact_pairs += usize::from(pair.has_any_active_contact());
        }
        result
    }

    pub fn sensor_intersections(&self) -> &[SensorIntersection] {
        &self.sensor_intersections
    }

    pub fn contact_points(&self, collider: ColliderId) -> Vec<ContactPoint> {
        let Some(handle) = self.collider_handle(collider) else {
            return Vec::new();
        };
        let mut points = Vec::new();
        for pair in self.raw.contact_pairs_with(handle) {
            let direction = if pair.collider1 == handle { 1.0 } else { -1.0 };
            for manifold in &pair.manifolds {
                for contact in &manifold.data.solver_contacts {
                    points.push(ContactPoint {
                        position: from_rapier(contact.point),
                        normal: from_rapier(manifold.data.normal) * direction,
                    });
                }
            }
        }
        points
    }

    /// What a dynamic body's contacts did to it in the last step: the change
    /// their impulses, normal and friction, summed over the solver's
    /// substeps, made to its velocity, and the contact that pushed hardest.
    /// None for a body that is not dynamic, asleep, not in the world or not
    /// pushed. Reads the narrow phase alone, so it works whether or not the
    /// world collects contact events. A new contact reads exactly what it
    /// gave. A lasting one also counts what its last substep gave in the step
    /// before, as ordinary steps report it (see
    /// `vendor/rapier2d/SPACEWARS_PATCH.md`).
    pub fn body_contact_push(&self, id: BodyId) -> Option<ContactPush> {
        let body = self
            .body_handle(id)
            .and_then(|handle| self.raw.bodies.get(handle))?;
        if !body.is_dynamic() || body.is_sleeping() || body.mass() <= 0.0 {
            return None;
        }
        let mut impulse = Vec2::ZERO;
        let mut strongest: Option<(f32, ContactPoint)> = None;
        for &handle in body.colliders() {
            for pair in self.raw.contact_pairs_with(handle) {
                let direction = if pair.collider1 == handle { 1.0 } else { -1.0 };
                for manifold in &pair.manifolds {
                    let normal = from_rapier(manifold.data.normal) * direction;
                    // The solver pushes the body away from what it touches,
                    // and drags it along the surface a quarter turn from that.
                    let along = Vec2::new(normal.y, -normal.x);
                    for solver in &manifold.data.solver_contacts {
                        let Some(point) = manifold.points.get(solver.contact_id[0] as usize) else {
                            continue;
                        };
                        let push =
                            -normal * point.data.impulse + along * point.data.tangent_impulse.x;
                        let pushed = push.length();
                        if pushed == 0.0 {
                            continue;
                        }
                        impulse += push;
                        if strongest.is_none_or(|(most, _)| pushed > most) {
                            let position = from_rapier(solver.point);
                            strongest = Some((pushed, ContactPoint { position, normal }));
                        }
                    }
                }
            }
        }
        let (_, strongest) = strongest?;
        Some(ContactPush {
            velocity_change: impulse * (1.0 / body.mass()),
            strongest,
        })
    }

    /// Allocation-free, local contact traversal; no scan of the world's bodies
    /// or collected events. Removed colliders cannot remain supports.
    pub fn surface_contacts(
        &self,
        collider: ColliderId,
    ) -> impl Iterator<Item = SurfaceContact> + '_ {
        self.surface_contacts_budgeted(collider, None)
    }

    /// Fast support check for resting fine-grain packets. Evaluates normal
    /// alignment and separation before touching the opposing collider or body,
    /// Single-lookup kinematics + single-collider handle fast path for dust
    /// packets (each packet owns a dynamic body with one ball collider).
    #[inline]
    pub(crate) fn single_collider_kinematics(
        &self,
        body_id: BodyId,
        collider_id: ColliderId,
    ) -> Option<(Vec2, Vec2, f32, ColliderHandle)> {
        let body = self.raw.bodies.get(self.body_handle(body_id)?)?;
        let colliders = body.colliders();
        let collider_handle = if colliders.len() == 1 {
            let h = colliders[0];
            debug_assert_eq!(self.collider_handle(collider_id), Some(h));
            h
        } else {
            self.collider_handle(collider_id)?
        };
        Some((
            from_rapier(body.position().translation),
            from_rapier(body.linvel()),
            body.angvel(),
            collider_handle,
        ))
    }

    #[inline]
    fn pair_supports_collider(
        &self,
        pair: &ContactPair,
        other_handle: ColliderHandle,
        direction: f32,
        up: Vec2,
        frame_body: Option<RigidBodyHandle>,
        frame_vel: &mut impl FnMut(Vec2) -> Vec2,
    ) -> bool {
        let has_planet = frame_body.is_some();
        let mut cached_body: Option<(RigidBodyHandle, &RigidBody)> = None;
        for manifold in &pair.manifolds {
            if manifold.data.solver_contacts.is_empty() {
                continue;
            }
            let normal = from_rapier(manifold.data.normal) * direction;
            let lift = normal.dot(up);
            if lift <= 0.0 {
                continue;
            }
            for contact in &manifold.data.solver_contacts {
                if contact.dist > 0.005 {
                    continue;
                }
                if !(lift > 0.25 || (has_planet && contact.dist <= 0.0)) {
                    continue;
                }
                if manifold
                    .points
                    .get(contact.contact_id[0] as usize)
                    .is_none()
                {
                    continue;
                }
                let (parent_handle, body) = match cached_body {
                    Some(b) => b,
                    None => {
                        let Some(other) = self.raw.colliders.get(other_handle) else {
                            return false;
                        };
                        if decode_collider(other.user_data).is_none() {
                            return false;
                        }
                        let Some(parent_h) = other.parent() else {
                            return false;
                        };
                        let Some(b) = self.raw.bodies.get(parent_h) else {
                            return false;
                        };
                        cached_body = Some((parent_h, b));
                        (parent_h, b)
                    }
                };
                let pt = contact.point;
                if frame_body == Some(parent_handle) && pt.is_finite() {
                    return true;
                }
                let other_vel = from_rapier(body.velocity_at_point(pt));
                if (other_vel - frame_vel(from_rapier(pt))).length_squared() < 0.22 * 0.22 {
                    return true;
                }
            }
        }
        false
    }

    /// Check whether `collider` has a supporting contact, skipping redundant
    /// map lookups and skipping relative-velocity math when the supporting
    /// body is the reference frame body itself (zero relative velocity).
    #[inline]
    pub(crate) fn has_supporting_contact_handle(
        &self,
        handle: ColliderHandle,
        up: Vec2,
        frame_body: Option<RigidBodyHandle>,
        mut frame_vel: impl FnMut(Vec2) -> Vec2,
    ) -> bool {
        self.raw
            .narrow_phase
            .try_for_each_contact_pair_with(handle, |pair| {
                if pair.manifolds.is_empty() {
                    return false;
                }
                let (other_handle, direction) = if pair.collider1 == handle {
                    (pair.collider2, -1.0f32)
                } else {
                    (pair.collider1, 1.0f32)
                };
                self.pair_supports_collider(
                    pair,
                    other_handle,
                    direction,
                    up,
                    frame_body,
                    &mut frame_vel,
                )
            })
    }

    /// Batch version of [`Self::has_supporting_contact_handle`]: performs one
    /// sequential scan over active contact pairs instead of one contact-graph
    /// adjacency walk per packet.
    pub(crate) fn mark_supporting_contacts_batch(
        &self,
        candidates: &[(usize, ColliderHandle, Vec2)],
        slot_to_cand: &[u32],
        supported: &mut [bool],
        frame_body: Option<RigidBodyHandle>,
        mut frame_vel: impl FnMut(Vec2) -> Vec2,
    ) {
        let slot_len = slot_to_cand.len();
        for pair in self.raw.narrow_phase.active_contact_pairs() {
            let s1 = pair.collider1.into_raw_parts().0 as usize;
            if s1 < slot_len {
                let ci = slot_to_cand[s1];
                if ci != u32::MAX {
                    let ci = ci as usize;
                    if !supported[ci] && candidates[ci].1 == pair.collider1 {
                        if self.pair_supports_collider(
                            pair,
                            pair.collider2,
                            -1.0,
                            candidates[ci].2,
                            frame_body,
                            &mut frame_vel,
                        ) {
                            supported[ci] = true;
                        }
                    }
                }
            }
            let s2 = pair.collider2.into_raw_parts().0 as usize;
            if s2 < slot_len {
                let ci = slot_to_cand[s2];
                if ci != u32::MAX {
                    let ci = ci as usize;
                    if !supported[ci] && candidates[ci].1 == pair.collider2 {
                        if self.pair_supports_collider(
                            pair,
                            pair.collider1,
                            1.0,
                            candidates[ci].2,
                            frame_body,
                            &mut frame_vel,
                        ) {
                            supported[ci] = true;
                        }
                    }
                }
            }
        }
    }

    /// Batch contact scan for loose-terrain support graphs: visits active
    /// grain-grain and grain-terrain pairs in one linear pass over active
    /// narrow-phase pairs, avoiding per-grain adjacency list traversals.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn visit_loose_support_pairs(
        &self,
        grain_handles: &[ColliderHandle],
        grain_max_sep: &[f32],
        slot_to_grain: &[u32],
        field_body_handles: &[RigidBodyHandle],
        mut on_grain_pair: impl FnMut(usize, usize, f32),
        mut on_terrain_contact: impl FnMut(usize, usize, &mut dyn FnMut() -> ContactPoint) -> bool,
    ) {
        let slot_len = slot_to_grain.len();
        let lookup_grain = |handle: ColliderHandle| -> Option<usize> {
            let s = handle.into_raw_parts().0 as usize;
            if s < slot_len {
                let gi = slot_to_grain[s];
                if gi != u32::MAX && grain_handles[gi as usize] == handle {
                    return Some(gi as usize);
                }
            }
            None
        };

        for pair in self.raw.narrow_phase.active_contact_pairs() {
            let g1 = lookup_grain(pair.collider1);
            let g2 = lookup_grain(pair.collider2);
            match (g1, g2) {
                (Some(i), Some(j)) => {
                    let limit = grain_max_sep[i].max(grain_max_sep[j]);
                    let mut min_dist = f32::INFINITY;
                    for manifold in &pair.manifolds {
                        for contact in &manifold.data.solver_contacts {
                            if contact.dist <= limit
                                && manifold
                                    .points
                                    .get(contact.contact_id[0] as usize)
                                    .is_some()
                                && contact.dist < min_dist
                            {
                                min_dist = contact.dist;
                            }
                        }
                    }
                    if min_dist <= limit {
                        on_grain_pair(i, j, min_dist);
                    }
                }
                (Some(i), None) | (None, Some(i)) => {
                    if field_body_handles.is_empty() {
                        continue;
                    }
                    let (other_handle, direction) = if g1.is_some() {
                        (pair.collider2, -1.0f32)
                    } else {
                        (pair.collider1, 1.0f32)
                    };
                    let Some(other) = self.raw.colliders.get(other_handle) else {
                        continue;
                    };
                    if decode_collider(other.user_data).is_none() {
                        continue;
                    }
                    let Some(parent_handle) = other.parent() else {
                        continue;
                    };
                    let Some(field_idx) =
                        field_body_handles.iter().position(|&h| h == parent_handle)
                    else {
                        continue;
                    };
                    let max_sep = grain_max_sep[i];
                    'pair_manifolds: for manifold in &pair.manifolds {
                        if manifold.data.solver_contacts.is_empty() {
                            continue;
                        }
                        for contact in &manifold.data.solver_contacts {
                            if contact.dist > max_sep {
                                continue;
                            }
                            let Some(point) = manifold.points.get(contact.contact_id[0] as usize)
                            else {
                                continue;
                            };
                            let mut local_surface = || {
                                let (subshape, position, normal) = if direction < 0.0 {
                                    (manifold.subshape_pos2, point.local_p2, manifold.local_n2)
                                } else {
                                    (manifold.subshape_pos1, point.local_p1, manifold.local_n1)
                                };
                                let pose = other.position_wrt_parent().copied().unwrap_or_default()
                                    * subshape.unwrap_or_default();
                                ContactPoint {
                                    position: from_rapier(pose * position),
                                    normal: from_rapier(pose.rotation * normal),
                                }
                            };
                            if on_terrain_contact(i, field_idx, &mut local_surface) {
                                break 'pair_manifolds;
                            }
                        }
                    }
                }
                (None, None) => {}
            }
        }
    }

    /// Visit active solver contacts for `collider` without building local-surface
    /// transforms. `other_velocity` evaluates `velocity_at_point` lazily so the
    /// caller can reject contacts by normal or separation first. Stops early
    /// when `visit` returns `true`.
    pub fn visit_active_contacts(
        &self,
        collider: ColliderId,
        mut visit: impl FnMut(PhysicsId, Vec2, Vec2, f32, &mut dyn FnMut() -> Vec2) -> bool,
    ) -> bool {
        let Some(handle) = self.collider_handle(collider) else {
            return false;
        };
        self.raw
            .narrow_phase
            .try_for_each_contact_pair_with(handle, |pair| {
                if !pair.has_any_active_contact() {
                    return false;
                }
                let (other_handle, direction) = if pair.collider1 == handle {
                    (pair.collider2, -1.0)
                } else {
                    (pair.collider1, 1.0)
                };
                let Some(other) = self.raw.colliders.get(other_handle) else {
                    return false;
                };
                let Some(other_id) = decode_collider(other.user_data) else {
                    return false;
                };
                let Some(body) = other.parent().and_then(|h| self.raw.bodies.get(h)) else {
                    return false;
                };
                for manifold in &pair.manifolds {
                    if manifold.data.solver_contacts.is_empty() {
                        continue;
                    }
                    let normal = from_rapier(manifold.data.normal) * direction;
                    for contact in &manifold.data.solver_contacts {
                        if manifold
                            .points
                            .get(contact.contact_id[0] as usize)
                            .is_none()
                        {
                            continue;
                        }
                        let pt = contact.point;
                        let mut other_vel = || from_rapier(body.velocity_at_point(pt));
                        if visit(
                            other_id.entity,
                            from_rapier(pt),
                            normal,
                            contact.dist,
                            &mut other_vel,
                        ) {
                            return true;
                        }
                    }
                }
                false
            })
    }

    /// Each pair, manifold and solver contact consumes one unit before filtering.
    /// Exhaustion yields no further support, including for empty manifolds.
    pub fn surface_contacts_bounded<'a>(
        &'a self,
        collider: ColliderId,
        remaining: &'a std::cell::Cell<usize>,
    ) -> impl Iterator<Item = SurfaceContact> + 'a {
        self.surface_contacts_budgeted(collider, Some(remaining))
    }

    fn surface_contacts_budgeted<'a>(
        &'a self,
        collider: ColliderId,
        remaining: Option<&'a std::cell::Cell<usize>>,
    ) -> impl Iterator<Item = SurfaceContact> + 'a {
        let consume = move || {
            remaining.is_none_or(|budget| {
                let available = budget.get();
                budget.set(available.saturating_sub(1));
                available > 0
            })
        };
        self.collider_handle(collider)
            .into_iter()
            .flat_map(move |handle| {
                let unbounded = remaining.is_none();
                self.raw
                    .contact_pairs_with(handle)
                    .take_while(move |_| consume())
                    .filter(move |pair| !unbounded || pair.has_any_active_contact())
                    .flat_map(move |pair| {
                        let (other, direction) = if pair.collider1 == handle {
                            (pair.collider2, -1.0)
                        } else {
                            (pair.collider1, 1.0)
                        };
                        let other = self.raw.colliders.get(other);
                        pair.manifolds
                            .iter()
                            .take_while(move |_| consume())
                            .flat_map(move |manifold| {
                                let impulses_enabled = manifold
                                    .data
                                    .solver_flags
                                    .contains(SolverFlags::COMPUTE_IMPULSES);
                                manifold
                                    .data
                                    .solver_contacts
                                    .iter()
                                    .take_while(move |_| consume())
                                    .filter_map(move |contact| {
                                        let other = other?;
                                        let body = self.raw.bodies.get(other.parent()?)?;
                                        let point =
                                            manifold.points.get(contact.contact_id[0] as usize)?;
                                        let (subshape, position, normal) = if direction < 0.0 {
                                            (
                                                manifold.subshape_pos2,
                                                point.local_p2,
                                                manifold.local_n2,
                                            )
                                        } else {
                                            (
                                                manifold.subshape_pos1,
                                                point.local_p1,
                                                manifold.local_n1,
                                            )
                                        };
                                        let pose = other
                                            .position_wrt_parent()
                                            .copied()
                                            .unwrap_or_default()
                                            * subshape.unwrap_or_default();
                                        Some(SurfaceContact {
                                            collider: decode_collider(other.user_data)?,
                                            position: from_rapier(contact.point),
                                            local_surface: ContactPoint {
                                                position: from_rapier(pose * position),
                                                normal: from_rapier(pose.rotation * normal),
                                            },
                                            normal: from_rapier(manifold.data.normal) * direction,
                                            velocity: from_rapier(
                                                body.velocity_at_point(contact.point),
                                            ),
                                            angular_velocity: body.angvel(),
                                            normal_impulse: (point.data.impulse
                                                - contact.warmstart_impulse)
                                                .max(0.),
                                            separation: contact.dist,
                                            impulses_enabled,
                                        })
                                    })
                            })
                    })
            })
    }

    /// Test placement against solid colliders in the last completed physics
    /// step's spatial index. Call before mutating scene poses for the next step.
    /// Malformed capsules fail closed. Intended for infrequent spawn/entry
    /// checks, not a replacement for the narrow-phase support iterator.
    pub fn capsule_is_clear(
        &self,
        position: Vec2,
        angle: f32,
        half_segment: f32,
        radius: f32,
        groups: CollisionGroups,
    ) -> bool {
        self.capsule_is_clear_except(position, angle, half_segment, radius, groups, None)
    }

    /// Clearance for an existing actor's route. Its own collider is excluded;
    /// all other solid obstacles retain the ordinary collision-group filter.
    pub fn capsule_is_clear_except(
        &self,
        position: Vec2,
        angle: f32,
        half_segment: f32,
        radius: f32,
        groups: CollisionGroups,
        exclude_entity: Option<PhysicsId>,
    ) -> bool {
        self.capsule_clearance_test(half_segment, radius, groups, exclude_entity)(position, angle)
    }

    /// Prepare a read-only predicate for many placements in this completed world.
    /// Reuse the query shape instead of allocating one per route sample. Holding
    /// the predicate borrows the world, preventing a step during the survey.
    pub fn capsule_clearance_test(
        &self,
        half_segment: f32,
        radius: f32,
        groups: CollisionGroups,
        exclude_entity: Option<PhysicsId>,
    ) -> impl Fn(Vec2, f32) -> bool + '_ {
        self.capsule_clearance_test_excluding(
            half_segment,
            radius,
            groups,
            exclude_entity.into_iter().collect(),
        )
    }

    /// A replacement preview may exclude the actor and the assembly being
    /// replaced. Callers must keep all other solid obstacles in the query.
    pub fn capsule_clearance_test_excluding(
        &self,
        half_segment: f32,
        radius: f32,
        groups: CollisionGroups,
        excluded: Vec<PhysicsId>,
    ) -> impl Fn(Vec2, f32) -> bool + '_ {
        let capsule =
            (half_segment.is_finite() && half_segment >= 0.0 && radius.is_finite() && radius > 0.0)
                .then(|| ColliderBuilder::capsule_y(half_segment, radius).build());
        move |position, angle| {
            let Some(capsule) = &capsule else {
                return false;
            };
            if !finite_vec2(position) || !angle.is_finite() {
                return false;
            }
            let predicate = |_: ColliderHandle, collider: &Collider| {
                decode_collider(collider.user_data).is_none_or(|id| !excluded.contains(&id.entity))
            };
            self.raw
                .intersect_shape(
                    Pose::new(to_rapier(position), angle),
                    capsule.shape(),
                    QueryFilter {
                        flags: QueryFilterFlags::EXCLUDE_SENSORS,
                        groups: Some(groups.to_rapier()),
                        predicate: Some(&predicate),
                        ..QueryFilter::default()
                    },
                )
                .next()
                .is_none()
        }
    }

    /// Read-only capsule tests against a proposed assembly at an explicit pose.
    /// Uses the same collider geometry as insertion without allocating bodies,
    /// changing the spatial index, or advancing a speculative physics world.
    pub fn capsule_assembly_clearance_test(
        colliders: &[ColliderSpec],
        half_segment: f32,
        radius: f32,
        groups: CollisionGroups,
    ) -> impl Fn(Vec2, f32, Vec2, f32) -> bool + use<> {
        let capsule =
            (half_segment.is_finite() && half_segment >= 0.0 && radius.is_finite() && radius > 0.0)
                .then(|| ColliderBuilder::capsule_y(half_segment, radius).build());
        let shapes: Option<Vec<_>> = colliders
            .iter()
            .filter(|c| {
                !c.sensor
                    && groups.memberships & c.collision_groups.filter != 0
                    && groups.filter & c.collision_groups.memberships != 0
            })
            .map(|c| build_collider(c, false))
            .collect();
        // A capsule centered farther than this from the assembly's origin cannot
        // touch it: the farthest any shape reaches, the capsule's own reach and
        // a margin. Only when the exact test answers for every shape, as it
        // does for balls and convex shapes; otherwise every pose is tested.
        let apart = shapes.as_ref().and_then(|shapes| {
            shapes
                .iter()
                .try_fold(0.0_f32, |farthest, collider| {
                    let shape = collider.shape();
                    (shape.as_ball().is_some() || shape.as_support_map().is_some()).then(|| {
                        let sphere = shape.compute_bounding_sphere(collider.position());
                        farthest.max(from_rapier(sphere.center()).length() + sphere.radius())
                    })
                })
                .map(|farthest| farthest + half_segment + radius + 0.05)
        });
        move |point, angle, assembly_position, assembly_angle| {
            let (Some(capsule), Some(shapes)) = (&capsule, &shapes) else {
                return false;
            };
            if !finite_vec2(point)
                || !angle.is_finite()
                || !finite_vec2(assembly_position)
                || !assembly_angle.is_finite()
            {
                return false;
            }
            if apart.is_some_and(|apart| point.distance_to(assembly_position) > apart) {
                return true;
            }
            let pose = Pose::new(to_rapier(point), angle);
            let assembly = Pose::new(to_rapier(assembly_position), assembly_angle);
            shapes.iter().all(|shape| {
                rapier2d::parry::query::intersection_test(
                    &pose,
                    capsule.shape(),
                    &(assembly * shape.position()),
                    shape.shape(),
                ) == Ok(false)
            })
        }
    }

    pub fn cast_ray(
        &self,
        origin: Vec2,
        direction: Vec2,
        options: RayCastOptions,
    ) -> Option<RayHit> {
        self.cast_ray_keeping(origin, direction, options, |_| true)
    }

    /// Casts as [`Self::cast_ray`] does, and passes also through each
    /// collider that `keep` turns away.
    pub fn cast_ray_keeping(
        &self,
        origin: Vec2,
        direction: Vec2,
        options: RayCastOptions,
        keep: impl Fn(ColliderId) -> bool,
    ) -> Option<RayHit> {
        if !finite_vec2(origin)
            || !finite_vec2(direction)
            || direction.length_squared() <= f32::EPSILON
            || !options.max_distance.is_finite()
            || options.max_distance < 0.0
        {
            return None;
        }

        let direction = direction.normalized();
        let excluded = options.exclude_entity;
        let predicate = |_: ColliderHandle, collider: &Collider| {
            decode_collider(collider.user_data)
                .is_none_or(|id| Some(id.entity) != excluded && keep(id))
        };
        let mut flags = QueryFilterFlags::empty();
        if !options.include_sensors {
            flags |= QueryFilterFlags::EXCLUDE_SENSORS;
        }
        let filter = QueryFilter {
            flags,
            groups: Some(options.collision_groups.to_rapier()),
            predicate: Some(&predicate),
            ..QueryFilter::default()
        };
        let ray = Ray::new(to_rapier(origin), to_rapier(direction));
        let (handle, intersection) =
            self.raw
                .cast_ray_and_get_normal(&ray, options.max_distance, options.solid, filter)?;
        let collider = self.raw.colliders.get(handle)?;
        let id = decode_collider(collider.user_data)?;
        Some(RayHit {
            collider: id,
            point: origin + direction * intersection.time_of_impact,
            normal: from_rapier(intersection.normal),
            distance: intersection.time_of_impact,
        })
    }

    /// Solid colliders other than `exclude_entity`'s that `keep` accepts and
    /// whose geometry comes within `radius` of `center`, nearest first. At
    /// most `max_visited` colliders whose indexed bounds meet the ball's are
    /// looked at, whatever they turn out to be, so the work stays bounded
    /// however crowded the spot is. The index is the last step's, and each
    /// collider is measured where its body is now.
    pub fn colliders_within(
        &self,
        center: Vec2,
        radius: f32,
        options: NearbyOptions,
        keep: impl Fn(ColliderId) -> bool,
    ) -> Nearby {
        if !finite_vec2(center) || !radius.is_finite() || radius <= 0.0 {
            return Nearby::default();
        }
        use rapier2d::parry::bounding_volume::Aabb;
        let center = to_rapier(center);
        let reach = Vector::new(radius, radius);
        let groups = options.collision_groups.to_rapier();
        let mut visited = 0;
        let mut found = Vec::new();
        for (_, collider) in self
            .raw
            .intersect_aabb_conservative(
                Aabb::new(center - reach, center + reach),
                QueryFilter::default(),
            )
            .take(options.max_visited)
        {
            visited += 1;
            let Some(id) = decode_collider(collider.user_data) else {
                continue;
            };
            if collider.is_sensor()
                || !collider.collision_groups().test(groups)
                || Some(id.entity) == options.exclude_entity
                || !keep(id)
            {
                continue;
            }
            let pose = self.current_collider_pose(collider);
            let nearest = collider.shape().project_point(&pose, center, true).point;
            let distance = (nearest - center).length();
            if distance <= radius {
                found.push((distance, id));
            }
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        found.truncate(options.max_found);
        Nearby {
            colliders: found.into_iter().map(|(_, id)| id).collect(),
            visited,
        }
    }

    /// The point of a collider's boundary nearest `point`, and whether `point`
    /// lies inside the collider, with the collider where its body is now.
    pub fn nearest_boundary_point(
        &self,
        collider: ColliderId,
        point: Vec2,
    ) -> Option<(Vec2, bool)> {
        if !finite_vec2(point) {
            return None;
        }
        let collider = self.raw.colliders.get(self.collider_handle(collider)?)?;
        let pose = self.current_collider_pose(collider);
        let projection = collider
            .shape()
            .project_point(&pose, to_rapier(point), false);
        Some((from_rapier(projection.point), projection.is_inside))
    }

    /// Where a collider is now: on its body's pose, which the collider's own
    /// pose and the spatial index catch up with only at the next step.
    fn current_collider_pose(&self, collider: &Collider) -> Pose {
        match (collider.parent(), collider.position_wrt_parent()) {
            (Some(parent), Some(offset)) => self
                .raw
                .bodies
                .get(parent)
                .map_or(*collider.position(), |body| *body.position() * *offset),
            _ => *collider.position(),
        }
    }

    /// Where a point a query found on a collider sits in the frame of the
    /// collider's body. Queries see each collider where the last step left
    /// it, so the point stays on the collider when its body has been moved
    /// since.
    pub fn queried_point_to_body(&self, collider: ColliderId, point: Vec2) -> Option<Vec2> {
        let pose = self.queried_body_pose(collider)?;
        finite_vec2(point).then(|| from_rapier(pose.inverse() * to_rapier(point)))
    }

    /// A direction a query found at a collider, turned into the frame of the
    /// collider's body as [`Self::queried_point_to_body`] does a point.
    pub fn queried_vector_to_body(&self, collider: ColliderId, vector: Vec2) -> Option<Vec2> {
        let pose = self.queried_body_pose(collider)?;
        finite_vec2(vector).then(|| from_rapier(pose.rotation.inverse() * to_rapier(vector)))
    }

    /// The pose of a collider's body as queries see it.
    fn queried_body_pose(&self, collider: ColliderId) -> Option<Pose> {
        let collider = self.raw.colliders.get(self.collider_handle(collider)?)?;
        Some(*collider.position() * collider.position_wrt_parent()?.inverse())
    }

    /// Linear, metered route queries. Every collider (including rejected ones)
    /// and every compound child consumes a unit before geometry dispatch. The
    /// caller must refuse driving on Err; partial hits never establish safety.
    pub fn tank_route_query(
        &self,
        origin: Vec2,
        direction: Vec2,
        options: RayCastOptions,
        capsule_position: Vec2,
        capsule_angle: f32,
        half_segment: f32,
        radius: f32,
        clearance_groups: CollisionGroups,
        remaining: &mut usize,
    ) -> Result<(Option<RayHit>, bool), ()> {
        if !finite_vec2(origin)
            || !finite_vec2(direction)
            || direction.length_squared() <= f32::EPSILON
            || !finite_vec2(capsule_position)
            || !capsule_angle.is_finite()
            || !half_segment.is_finite()
            || half_segment < 0.0
            || !radius.is_finite()
            || radius <= 0.0
            || !options.max_distance.is_finite()
            || options.max_distance < 0.0
        {
            return Err(());
        }
        let capsule = rapier2d::parry::shape::Capsule::new_y(half_segment, radius);
        let capsule_pose = Pose::new(to_rapier(capsule_position), capsule_angle);
        self.tank_shape_query(
            Some((origin, direction, options)),
            &capsule_pose,
            &capsule,
            clearance_groups,
            remaining,
        )
    }

    /// Linear, metered oriented-cuboid clearance query sharing the traversal
    /// and budget rules of [`Self::tank_route_query`].
    pub fn tank_cuboid_clear(
        &self,
        position: Vec2,
        angle: f32,
        half_extents: Vec2,
        clearance_groups: CollisionGroups,
        remaining: &mut usize,
    ) -> Result<bool, ()> {
        if !finite_vec2(position)
            || !angle.is_finite()
            || !finite_vec2(half_extents)
            || half_extents.x <= 0.0
            || half_extents.y <= 0.0
        {
            return Err(());
        }
        let cuboid = rapier2d::parry::shape::Cuboid::new(to_rapier(half_extents));
        let pose = Pose::new(to_rapier(position), angle);
        self.tank_shape_query(None, &pose, &cuboid, clearance_groups, remaining)
            .map(|(_, clear)| clear)
    }

    fn tank_shape_query(
        &self,
        ray_query: Option<(Vec2, Vec2, RayCastOptions)>,
        shape_pose: &Pose,
        query_shape: &dyn rapier2d::parry::shape::Shape,
        clearance_groups: CollisionGroups,
        remaining: &mut usize,
    ) -> Result<(Option<RayHit>, bool), ()> {
        use rapier2d::parry::bounding_volume::{Aabb, BoundingVolume};
        use rapier2d::parry::shape::ShapeType;
        let ray_data = ray_query.map(|(origin, direction, options)| {
            let direction = direction.normalized();
            let ray = Ray::new(to_rapier(origin), to_rapier(direction));
            (origin, direction, options, ray)
        });
        let mut bounds = query_shape.compute_aabb(shape_pose);
        if let Some((origin, direction, options, _)) = ray_data {
            let ray_start = to_rapier(origin);
            let ray_end = to_rapier(origin + direction * options.max_distance);
            bounds.merge(&Aabb::new(ray_start.min(ray_end), ray_start.max(ray_end)));
        }
        let bounds_scale = bounds
            .mins
            .x
            .abs()
            .max(bounds.mins.y.abs())
            .max(bounds.maxs.x.abs())
            .max(bounds.maxs.y.abs());
        // Coordinate-aware outward margin covering f32 rounding in both
        // transforms and AABB construction at arbitrary world coordinates.
        let bounds_pad = 1.0e-3_f32.max(bounds_scale * (32.0 * f32::EPSILON));
        let mut nearest: Option<RayHit> = None;
        let mut clear = true;
        let spend = |remaining: &mut usize| -> Result<(), ()> {
            *remaining = remaining.checked_sub(1).ok_or(())?;
            Ok(())
        };
        let is_simple_convex = |ty: ShapeType| {
            matches!(
                ty,
                ShapeType::Ball
                    | ShapeType::Cuboid
                    | ShapeType::Capsule
                    | ShapeType::Segment
                    | ShapeType::Triangle
                    | ShapeType::ConvexPolygon
                    | ShapeType::RoundCuboid
                    | ShapeType::RoundTriangle
                    | ShapeType::RoundConvexPolygon
            )
        };
        for entry in &self.colliders {
            spend(remaining)?;
            let collider = self.raw.colliders.get(entry.handle).ok_or(())?;
            if collider.is_sensor() {
                continue;
            }
            let id = decode_collider(collider.user_data).ok_or(())?;
            if let Some((_, _, options, _)) = ray_data
                && Some(id.entity) == options.exclude_entity
            {
                continue;
            }
            let groups = collider.collision_groups();
            let matches = |wanted: CollisionGroups| {
                groups.memberships.bits() & wanted.filter != 0
                    && groups.filter.bits() & wanted.memberships != 0
            };
            let ground =
                ray_data.is_some_and(|(_, _, options, _)| matches(options.collision_groups));
            let obstacle = matches(clearance_groups);
            if !ground && !obstacle {
                continue;
            }
            let mut visit = |pose: Pose,
                             shape: &dyn rapier2d::parry::shape::Shape,
                             remaining: &mut usize|
             -> Result<(), ()> {
                // Convex dispatch has no composite traversal. Charge vertices
                // too, so a large convex hull cannot hide work behind one unit.
                if let Some(poly) = shape.as_convex_polygon() {
                    let vertices = poly.points().len();
                    if *remaining < vertices {
                        *remaining = 0;
                        return Err(());
                    }
                    *remaining -= vertices;
                }
                if shape.as_composite_shape().is_some() {
                    return Err(());
                }
                let ty = shape.shape_type();
                let simple = is_simple_convex(ty);
                if simple && bounds_pad.is_finite() {
                    if let Some(ball) = shape.as_ball() {
                        let c = pose.translation;
                        let local_scale = c.x.abs().max(c.y.abs()).max(ball.radius);
                        let pad = bounds_pad.max(local_scale * (32.0 * f32::EPSILON));
                        let r = ball.radius + pad;
                        if r.is_finite()
                            && (c.x + r < bounds.mins.x
                                || c.x - r > bounds.maxs.x
                                || c.y + r < bounds.mins.y
                                || c.y - r > bounds.maxs.y)
                        {
                            return Ok(());
                        }
                    } else {
                        let aabb = shape.compute_aabb(&pose);
                        let shape_scale = aabb
                            .mins
                            .x
                            .abs()
                            .max(aabb.mins.y.abs())
                            .max(aabb.maxs.x.abs())
                            .max(aabb.maxs.y.abs());
                        let pad = bounds_pad.max(shape_scale * (32.0 * f32::EPSILON));
                        if pad.is_finite() && !aabb.loosened(pad).intersects(&bounds) {
                            return Ok(());
                        }
                    }
                }
                if ground
                    && let Some((origin, direction, options, ray)) = ray_data
                    && let Some(hit) = shape.cast_ray_and_get_normal(
                        &pose,
                        &ray,
                        options.max_distance,
                        options.solid,
                    )
                    && nearest.is_none_or(|old| hit.time_of_impact < old.distance)
                {
                    nearest = Some(RayHit {
                        collider: id,
                        point: origin + direction * hit.time_of_impact,
                        normal: from_rapier(hit.normal),
                        distance: hit.time_of_impact,
                    });
                }
                if obstacle && (clear || !simple) {
                    clear &= rapier2d::parry::query::intersection_test(
                        shape_pose,
                        query_shape,
                        &pose,
                        shape,
                    )
                    .map_err(|_| ())?
                        == false;
                }
                Ok(())
            };
            if let Some(compound) = collider.shape().as_compound() {
                // The compound stores its root AABB. Pad with the same
                // coordinate-aware margin used for primitives so large world
                // coordinates cannot drop a barely overlapping child.
                let root = compound.local_aabb().transform_by(collider.position());
                let root_scale = root
                    .mins
                    .x
                    .abs()
                    .max(root.mins.y.abs())
                    .max(root.maxs.x.abs())
                    .max(root.maxs.y.abs());
                let pad = bounds_pad.max(root_scale * (32.0 * f32::EPSILON));
                if pad.is_finite() && !root.loosened(pad).intersects(&bounds) {
                    continue;
                }
                for (local, shape) in compound.shapes() {
                    spend(remaining)?;
                    visit(*collider.position() * *local, shape.as_ref(), remaining)?;
                }
            } else {
                visit(*collider.position(), collider.shape(), remaining)?;
            }
        }
        Ok((nearest, clear))
    }

    pub fn collider_body(&self, id: ColliderId) -> Option<BodyId> {
        self.colliders
            .get(*self.collider_indices.get(&id)?)
            .map(|entry| entry.parent)
    }

    /// Conservative clearance for an infrequent terrain addition. Unlike the
    /// completed-step query index, this checks current bodies and colliders,
    /// including edits published earlier at this same tick boundary. The caller
    /// supplies an envelope containing every changed surface patch.
    pub fn current_cuboid_is_clear(
        &self,
        position: Vec2,
        angle: f32,
        half_extents: Vec2,
        groups: CollisionGroups,
        excluded: &[PhysicsId],
    ) -> bool {
        if !finite_vec2(position)
            || !angle.is_finite()
            || !finite_vec2(half_extents)
            || half_extents.x <= 0.0
            || half_extents.y <= 0.0
        {
            return false;
        }
        let shape = SharedShape::cuboid(half_extents.x, half_extents.y);
        let pose = Pose::new(to_rapier(position), angle);
        self.current_shapes_are_clear(&[(pose, shape)], groups, excluded)
    }

    /// Check convex additions against current solid bodies, including unflushed
    /// edits. Patches are local to the supplied pose and should contain only new
    /// solid area, so an actor touching unchanged terrain does not veto a deposit.
    pub fn current_polygons_are_clear(
        &self,
        position: Vec2,
        angle: f32,
        polygons: &[Vec<Vec2>],
        groups: CollisionGroups,
        excluded: &[PhysicsId],
    ) -> bool {
        self.current_polygons_clearance(position, angle, polygons, groups, excluded)
            .into_iter()
            .all(|clear| clear)
    }

    /// Per-patch result for a prepared edit. The caller can discard obstructed
    /// placements without reconstructing and querying the same surface again.
    pub fn current_polygons_clearance(
        &self,
        position: Vec2,
        angle: f32,
        polygons: &[Vec<Vec2>],
        groups: CollisionGroups,
        excluded: &[PhysicsId],
    ) -> Vec<bool> {
        self.polygons_clearance(position, angle, polygons, groups, excluded, None)
    }

    /// Development query: the same conservative clearance test, retaining all
    /// blocking collider identities per patch. Empty identities with `false`
    /// mean invalid geometry, rather than a confirmed obstacle. No world state
    /// or completed-step query index is changed.
    pub fn current_polygon_obstacles(
        &self,
        position: Vec2,
        angle: f32,
        polygons: &[Vec<Vec2>],
        groups: CollisionGroups,
        excluded: &[PhysicsId],
    ) -> Vec<(bool, Vec<ColliderId>)> {
        let mut obstacles = vec![SolidObstacles::default(); polygons.len()];
        let clear = self.polygons_clearance(
            position,
            angle,
            polygons,
            groups,
            excluded,
            Some(&mut obstacles),
        );
        clear
            .into_iter()
            .zip(obstacles.into_iter().map(SolidObstacles::into_ids))
            .collect()
    }

    fn polygons_clearance(
        &self,
        position: Vec2,
        angle: f32,
        polygons: &[Vec<Vec2>],
        groups: CollisionGroups,
        excluded: &[PhysicsId],
        obstacles: Option<&mut Vec<SolidObstacles>>,
    ) -> Vec<bool> {
        if !finite_vec2(position) || !angle.is_finite() {
            return vec![false; polygons.len()];
        }
        let mut shapes = Vec::with_capacity(polygons.len());
        for polygon in polygons {
            if polygon.len() < 3 || polygon.iter().any(|v| !finite_vec2(*v)) {
                return vec![false; polygons.len()];
            }
            let center = Vec2::new(
                (polygon.iter().map(|v| f64::from(v.x)).sum::<f64>() / polygon.len() as f64) as f32,
                (polygon.iter().map(|v| f64::from(v.y)).sum::<f64>() / polygon.len() as f64) as f32,
            );
            let vertices: Vec<_> = polygon.iter().map(|v| to_rapier(*v - center)).collect();
            if vertices
                .iter()
                .any(|v| !v.x.is_finite() || !v.y.is_finite())
            {
                return vec![false; polygons.len()];
            }
            let shape = clearance::polygon_shape(&vertices);
            shapes.push((
                Pose::new(to_rapier(position + center.rotate_radians(angle)), angle),
                shape,
            ));
        }
        self.current_shapes_clearance(&shapes, groups, excluded, false, obstacles)
    }

    fn current_shapes_are_clear(
        &self,
        shapes: &[(Pose, SharedShape)],
        groups: CollisionGroups,
        excluded: &[PhysicsId],
    ) -> bool {
        self.current_shapes_clearance(shapes, groups, excluded, true, None)
            .into_iter()
            .all(|clear| clear)
    }

    fn current_shapes_clearance(
        &self,
        shapes: &[(Pose, SharedShape)],
        groups: CollisionGroups,
        excluded: &[PhysicsId],
        stop_on_first: bool,
        mut obstacles: Option<&mut Vec<SolidObstacles>>,
    ) -> Vec<bool> {
        let bounds: Vec<_> = shapes.iter().map(|(p, s)| s.compute_aabb(p)).collect();
        let Some(mut envelope) = bounds.first().copied() else {
            return Vec::new();
        };
        for b in &bounds[1..] {
            envelope.mins.x = envelope.mins.x.min(b.mins.x);
            envelope.mins.y = envelope.mins.y.min(b.mins.y);
            envelope.maxs.x = envelope.maxs.x.max(b.maxs.x);
            envelope.maxs.y = envelope.maxs.y.max(b.maxs.y);
        }
        let mut results = vec![true; shapes.len()];
        for (_, collider) in self.raw.colliders.iter() {
            if !collider.is_enabled()
                || collider.is_sensor()
                || !collider.collision_groups().test(groups.to_rapier())
                || decode_collider(collider.user_data)
                    .is_some_and(|id| excluded.contains(&id.entity))
            {
                continue;
            }
            let other_pose = collider
                .parent()
                .and_then(|handle| self.raw.bodies.get(handle))
                .map_or(*collider.position(), |body| {
                    *body.position() * collider.position_wrt_parent().copied().unwrap_or_default()
                });
            let other_bounds = collider.shape().compute_aabb(&other_pose);
            // Most of a multi-planet world's colliders are far from this edit.
            // Reject them once, before visiting every local surface patch.
            if envelope.maxs.x <= other_bounds.mins.x
                || envelope.mins.x >= other_bounds.maxs.x
                || envelope.maxs.y <= other_bounds.mins.y
                || envelope.mins.y >= other_bounds.maxs.y
            {
                continue;
            }
            for (i, (((pose, shape), bounds), clear)) in
                shapes.iter().zip(&bounds).zip(&mut results).enumerate()
            {
                if (!*clear && obstacles.is_none())
                    || bounds.maxs.x <= other_bounds.mins.x
                    || bounds.mins.x >= other_bounds.maxs.x
                    || bounds.maxs.y <= other_bounds.mins.y
                    || bounds.mins.y >= other_bounds.maxs.y
                {
                    continue;
                }
                let blocked = rapier2d::parry::query::intersection_test(
                    pose,
                    shape.as_ref(),
                    &other_pose,
                    collider.shape(),
                )
                .unwrap_or(true);
                if blocked {
                    *clear = false;
                    if let Some(ref mut obstacles) = obstacles {
                        obstacles[i].record(decode_collider(collider.user_data));
                    }
                }
                if stop_on_first && !*clear {
                    return results;
                }
            }
        }
        results
    }

    /// Sweep an existing collider along a world direction, excluding its entity
    /// and sensors. Returns available travel, or None for invalid input. As with
    /// ray queries, call against the last completed physics step.
    pub fn collider_translation_clearance(
        &self,
        id: ColliderId,
        direction: Vec2,
        distance: f32,
    ) -> Option<f32> {
        let collider = self.raw.colliders.get(self.collider_handle(id)?)?;
        self.collider_translation_clearance_from_pose(id, collider.position(), direction, distance)
    }

    /// Sweep the real collider shape from a proposed pose without moving it.
    /// Exclusions and collision groups match `collider_translation_clearance`.
    pub fn collider_translation_clearance_at(
        &self,
        id: ColliderId,
        position: Vec2,
        angle: f32,
        direction: Vec2,
        distance: f32,
    ) -> Option<f32> {
        if !finite_vec2(position) || !angle.is_finite() {
            return None;
        }
        self.collider_translation_clearance_from_pose(
            id,
            &Pose::new(to_rapier(position), angle),
            direction,
            distance,
        )
    }

    fn collider_translation_clearance_from_pose(
        &self,
        id: ColliderId,
        pose: &Pose,
        direction: Vec2,
        distance: f32,
    ) -> Option<f32> {
        if !finite_vec2(direction)
            || direction.length_squared() <= f32::EPSILON
            || !distance.is_finite()
            || distance < 0.0
        {
            return None;
        }
        let collider = self.raw.colliders.get(self.collider_handle(id)?)?;
        let predicate = |_: ColliderHandle, other: &Collider| {
            decode_collider(other.user_data).is_none_or(|other| other.entity != id.entity)
        };
        let hit = self.raw.cast_shape(
            pose,
            to_rapier(direction.normalized()),
            collider.shape(),
            rapier2d::parry::query::ShapeCastOptions {
                max_time_of_impact: distance,
                stop_at_penetration: false,
                ..Default::default()
            },
            QueryFilter {
                flags: QueryFilterFlags::EXCLUDE_SENSORS,
                groups: Some(collider.collision_groups()),
                predicate: Some(&predicate),
                ..Default::default()
            },
        );
        Some(hit.map_or(distance, |(_, hit)| hit.time_of_impact))
    }

    /// Check the complete collider shape at a proposed world pose without moving
    /// it. The query ignores its own entity and sensors, and respects its groups.
    pub fn collider_fits_at(&self, id: ColliderId, position: Vec2, angle: f32) -> Option<bool> {
        if !finite_vec2(position) || !angle.is_finite() {
            return None;
        }
        let collider = self.raw.colliders.get(self.collider_handle(id)?)?;
        let predicate = |_: ColliderHandle, other: &Collider| {
            decode_collider(other.user_data).is_none_or(|other| other.entity != id.entity)
        };
        Some(
            self.raw
                .intersect_shape(
                    Pose::new(to_rapier(position), angle),
                    collider.shape(),
                    QueryFilter {
                        flags: QueryFilterFlags::EXCLUDE_SENSORS,
                        groups: Some(collider.collision_groups()),
                        predicate: Some(&predicate),
                        ..Default::default()
                    },
                )
                .next()
                .is_none(),
        )
    }

    /// Check an explicit collider shape at a proposed world pose using the
    /// entity exclusion and collision groups of an existing collider `id`.
    pub fn collider_shape_fits_at(
        &self,
        id: ColliderId,
        shape: &ColliderShape,
        position: Vec2,
        angle: f32,
    ) -> Option<bool> {
        if !finite_vec2(position) || !angle.is_finite() || !valid_shape(shape) {
            return None;
        }
        let collider = self.raw.colliders.get(self.collider_handle(id)?)?;
        let built = build_shape(shape)?;
        let predicate = |_: ColliderHandle, other: &Collider| {
            decode_collider(other.user_data).is_none_or(|other| other.entity != id.entity)
        };
        Some(
            self.raw
                .intersect_shape(
                    Pose::new(to_rapier(position), angle),
                    built.as_ref(),
                    QueryFilter {
                        flags: QueryFilterFlags::EXCLUDE_SENSORS,
                        groups: Some(collider.collision_groups()),
                        predicate: Some(&predicate),
                        ..Default::default()
                    },
                )
                .next()
                .is_none(),
        )
    }

    /// Serialize authoritative Rapier state and all stable handle mappings.
    pub fn snapshot_bytes(&self) -> Result<Vec<u8>, PhysicsWorldError> {
        let mut bytes = bincode::serialize(&PhysicsSnapshotRef {
            version: if let Some(dynamic) = self
                .loading
                .as_ref()
                .and_then(|s| s.dynamic_compression.as_ref())
            {
                dynamic.snapshot_version()
            } else if self
                .loading
                .as_ref()
                .is_some_and(|s| s.compression.is_some())
            {
                COMPRESSION_SNAPSHOT_VERSION
            } else if let Some(gravity) = self.loading.as_ref().and_then(|s| s.gravity.as_ref()) {
                gravity.snapshot_version()
            } else if self
                .loading
                .as_ref()
                .is_some_and(|s| s.flat_departures.is_some())
            {
                FLAT_ARRIVAL_SNAPSHOT_VERSION
            } else if self
                .loading
                .as_ref()
                .is_some_and(|s| s.arrival_departures.is_some())
            {
                ARRIVAL_SNAPSHOT_VERSION
            } else if self.loading.as_ref().is_some_and(|s| s.response_enabled()) {
                RESPONSE_SNAPSHOT_VERSION
            } else if self.loading.is_some() {
                LOADING_SNAPSHOT_VERSION
            } else {
                SNAPSHOT_VERSION
            },
            gravity: &self.raw.gravity,
            integration_parameters: &self.raw.integration_parameters,
            islands: &self.raw.islands,
            broad_phase: &self.raw.broad_phase,
            narrow_phase: &self.raw.narrow_phase,
            bodies: &self.raw.bodies,
            colliders: &self.raw.colliders,
            impulse_joints: &self.raw.impulse_joints,
            multibody_joints: &self.raw.multibody_joints,
            ccd_solver: &self.raw.ccd_solver,
            body_entries: &self.bodies,
            collider_entries: &self.colliders,
            joint_entries: &self.joints,
            entities: &self.entities,
            collect_events: self.collect_events,
        })
        .map_err(|error| PhysicsWorldError(error.to_string()))?;
        if let Some(loading) = &self.loading {
            bincode::serialize_into(&mut bytes, loading)
                .map_err(|error| PhysicsWorldError(error.to_string()))?;
            loading.serialize_response(&mut bytes)?;
            if let Some(dynamic) = &loading.dynamic_compression {
                bincode::serialize_into(&mut bytes, &loading.arrival_departures)
                    .map_err(|error| PhysicsWorldError(error.to_string()))?;
                bincode::serialize_into(&mut bytes, &loading.flat_departures)
                    .map_err(|error| PhysicsWorldError(error.to_string()))?;
                bincode::serialize_into(&mut bytes, &dynamic.snapshot_tag())
                    .map_err(|error| PhysicsWorldError(error.to_string()))?;
                bincode::serialize_into(&mut bytes, dynamic)
                    .map_err(|error| PhysicsWorldError(error.to_string()))?;
                dynamic.serialize_extensions(&mut bytes)?;
            } else if let Some(compression) = &loading.compression {
                bincode::serialize_into(&mut bytes, &loading.arrival_departures)
                    .map_err(|error| PhysicsWorldError(error.to_string()))?;
                bincode::serialize_into(&mut bytes, &loading.flat_departures)
                    .map_err(|error| PhysicsWorldError(error.to_string()))?;
                bincode::serialize_into(&mut bytes, &COMPRESSION_SNAPSHOT_TAG)
                    .map_err(|error| PhysicsWorldError(error.to_string()))?;
                bincode::serialize_into(&mut bytes, compression)
                    .map_err(|error| PhysicsWorldError(error.to_string()))?;
            } else if let Some(gravity) = &loading.gravity {
                bincode::serialize_into(&mut bytes, &loading.arrival_departures)
                    .map_err(|error| PhysicsWorldError(error.to_string()))?;
                bincode::serialize_into(&mut bytes, &loading.flat_departures)
                    .map_err(|error| PhysicsWorldError(error.to_string()))?;
                bincode::serialize_into(&mut bytes, gravity)
                    .map_err(|error| PhysicsWorldError(error.to_string()))?;
            } else if let Some(tracker) = &loading.flat_departures {
                bincode::serialize_into(&mut bytes, &loading.arrival_departures)
                    .map_err(|error| PhysicsWorldError(error.to_string()))?;
                bincode::serialize_into(&mut bytes, tracker)
                    .map_err(|error| PhysicsWorldError(error.to_string()))?;
            } else if let Some(tracker) = &loading.arrival_departures {
                bincode::serialize_into(&mut bytes, tracker)
                    .map_err(|error| PhysicsWorldError(error.to_string()))?;
            }
            if loading.speculative_arrivals {
                bincode::serialize_into(&mut bytes, &SPECULATIVE_ARRIVALS_SNAPSHOT_TAG)
                    .map_err(|error| PhysicsWorldError(error.to_string()))?;
            }
        }
        if !self.carried_weights.is_empty() {
            bincode::serialize_into(&mut bytes, &CARRIED_WEIGHT_SNAPSHOT_TAG)
                .map_err(|error| PhysicsWorldError(error.to_string()))?;
            bincode::serialize_into(&mut bytes, &self.carried_weights)
                .map_err(|error| PhysicsWorldError(error.to_string()))?;
        }
        if !self.passes.is_empty() {
            bincode::serialize_into(&mut bytes, &PASS_THROUGH_SNAPSHOT_TAG)
                .map_err(|error| PhysicsWorldError(error.to_string()))?;
            bincode::serialize_into(&mut bytes, &self.passes)
                .map_err(|error| PhysicsWorldError(error.to_string()))?;
        }
        if !self.pieces.is_empty() {
            bincode::serialize_into(&mut bytes, &PIECE_SNAPSHOT_TAG)
                .map_err(|error| PhysicsWorldError(error.to_string()))?;
            bincode::serialize_into(&mut bytes, &self.pieces)
                .map_err(|error| PhysicsWorldError(error.to_string()))?;
        }
        self.serialize_connections(&mut bytes)?;
        Ok(bytes)
    }

    pub fn from_snapshot_bytes(bytes: &[u8]) -> Result<Self, PhysicsWorldError> {
        let mut reader = std::io::Cursor::new(bytes);
        let mut snapshot: PhysicsSnapshot = bincode::deserialize_from(&mut reader)
            .map_err(|error| PhysicsWorldError(error.to_string()))?;
        if ![
            SNAPSHOT_VERSION,
            LOADING_SNAPSHOT_VERSION,
            RESPONSE_SNAPSHOT_VERSION,
            ARRIVAL_SNAPSHOT_VERSION,
            FLAT_ARRIVAL_SNAPSHOT_VERSION,
            GRAVITY_SNAPSHOT_VERSION,
            STACK_GRAVITY_SNAPSHOT_VERSION,
            MASS_GRAVITY_SNAPSHOT_VERSION,
            MASS_STACK_GRAVITY_SNAPSHOT_VERSION,
            TRANSLATED_GRAVITY_SNAPSHOT_VERSION,
            TRANSLATED_STACK_GRAVITY_SNAPSHOT_VERSION,
            ORIENTED_GRAVITY_SNAPSHOT_VERSION,
            ORIENTED_STACK_GRAVITY_SNAPSHOT_VERSION,
            COMPRESSION_SNAPSHOT_VERSION,
            DYNAMIC_COMPRESSION_SNAPSHOT_VERSION,
            REBOUND_SNAPSHOT_VERSION,
            FALLING_SUPPORT_SNAPSHOT_VERSION,
            CHANGING_LOAD_SNAPSHOT_VERSION,
            MOVING_SUPPORT_SNAPSHOT_VERSION,
            PAIRED_COMPRESSION_SNAPSHOT_VERSION,
            COLLAPSING_SUPPORT_SNAPSHOT_VERSION,
            MOVING_COLLAPSE_SNAPSHOT_VERSION,
            PAIRED_COLLAPSE_SNAPSHOT_VERSION,
        ]
        .contains(&snapshot.version)
        {
            return Err(PhysicsWorldError(format!(
                "unsupported physics snapshot version {}",
                snapshot.version
            )));
        }
        let mut loading: Option<loading::LoadingState> =
            if snapshot.version >= LOADING_SNAPSHOT_VERSION {
                Some(
                    bincode::deserialize_from(&mut reader)
                        .map_err(|error| PhysicsWorldError(error.to_string()))?,
                )
            } else {
                None
            };
        if snapshot.version >= RESPONSE_SNAPSHOT_VERSION {
            loading
                .as_mut()
                .unwrap()
                .deserialize_response(&mut reader)?;
        }
        if snapshot.version == ARRIVAL_SNAPSHOT_VERSION {
            loading.as_mut().unwrap().arrival_departures = Some(
                bincode::deserialize_from(&mut reader)
                    .map_err(|error| PhysicsWorldError(error.to_string()))?,
            );
        }
        if snapshot.version == FLAT_ARRIVAL_SNAPSHOT_VERSION {
            let state = loading.as_mut().unwrap();
            state.arrival_departures = bincode::deserialize_from(&mut reader)
                .map_err(|error| PhysicsWorldError(error.to_string()))?;
            state.flat_departures = Some(
                bincode::deserialize_from(&mut reader)
                    .map_err(|error| PhysicsWorldError(error.to_string()))?,
            );
        }
        if [
            GRAVITY_SNAPSHOT_VERSION,
            STACK_GRAVITY_SNAPSHOT_VERSION,
            MASS_GRAVITY_SNAPSHOT_VERSION,
            MASS_STACK_GRAVITY_SNAPSHOT_VERSION,
            TRANSLATED_GRAVITY_SNAPSHOT_VERSION,
            TRANSLATED_STACK_GRAVITY_SNAPSHOT_VERSION,
            ORIENTED_GRAVITY_SNAPSHOT_VERSION,
            ORIENTED_STACK_GRAVITY_SNAPSHOT_VERSION,
        ]
        .contains(&snapshot.version)
        {
            let state = loading.as_mut().unwrap();
            state.arrival_departures = bincode::deserialize_from(&mut reader)
                .map_err(|error| PhysicsWorldError(error.to_string()))?;
            state.flat_departures = bincode::deserialize_from(&mut reader)
                .map_err(|error| PhysicsWorldError(error.to_string()))?;
            state.gravity = Some(
                bincode::deserialize_from(&mut reader)
                    .map_err(|error| PhysicsWorldError(error.to_string()))?,
            );
            if state.gravity.as_ref().unwrap().snapshot_version() != snapshot.version {
                return Err(PhysicsWorldError(
                    "gravity snapshot kind/version mismatch".into(),
                ));
            }
        }
        if snapshot.version == COMPRESSION_SNAPSHOT_VERSION {
            let state = loading.as_mut().unwrap();
            state.arrival_departures = bincode::deserialize_from(&mut reader)
                .map_err(|error| PhysicsWorldError(error.to_string()))?;
            state.flat_departures = bincode::deserialize_from(&mut reader)
                .map_err(|error| PhysicsWorldError(error.to_string()))?;
            let tag: u64 = bincode::deserialize_from(&mut reader)
                .map_err(|error| PhysicsWorldError(error.to_string()))?;
            if tag != COMPRESSION_SNAPSHOT_TAG {
                return Err(PhysicsWorldError(
                    "compression snapshot tag mismatch".into(),
                ));
            }
            state.compression = Some(
                bincode::deserialize_from(&mut reader)
                    .map_err(|error| PhysicsWorldError(error.to_string()))?,
            );
        }
        if [
            DYNAMIC_COMPRESSION_SNAPSHOT_VERSION,
            REBOUND_SNAPSHOT_VERSION,
            FALLING_SUPPORT_SNAPSHOT_VERSION,
            CHANGING_LOAD_SNAPSHOT_VERSION,
            MOVING_SUPPORT_SNAPSHOT_VERSION,
            PAIRED_COMPRESSION_SNAPSHOT_VERSION,
            COLLAPSING_SUPPORT_SNAPSHOT_VERSION,
            MOVING_COLLAPSE_SNAPSHOT_VERSION,
            PAIRED_COLLAPSE_SNAPSHOT_VERSION,
        ]
        .contains(&snapshot.version)
        {
            let state = loading.as_mut().unwrap();
            state.arrival_departures = bincode::deserialize_from(&mut reader)
                .map_err(|error| PhysicsWorldError(error.to_string()))?;
            state.flat_departures = bincode::deserialize_from(&mut reader)
                .map_err(|error| PhysicsWorldError(error.to_string()))?;
            let tag: u64 = bincode::deserialize_from(&mut reader)
                .map_err(|error| PhysicsWorldError(error.to_string()))?;
            let expected_tag = if snapshot.version == DYNAMIC_COMPRESSION_SNAPSHOT_VERSION {
                DYNAMIC_COMPRESSION_SNAPSHOT_TAG
            } else if snapshot.version == REBOUND_SNAPSHOT_VERSION {
                REBOUND_SNAPSHOT_TAG
            } else if snapshot.version == FALLING_SUPPORT_SNAPSHOT_VERSION {
                FALLING_SUPPORT_SNAPSHOT_TAG
            } else if snapshot.version == CHANGING_LOAD_SNAPSHOT_VERSION {
                CHANGING_LOAD_SNAPSHOT_TAG
            } else if snapshot.version == MOVING_SUPPORT_SNAPSHOT_VERSION {
                MOVING_SUPPORT_SNAPSHOT_TAG
            } else if snapshot.version == PAIRED_COMPRESSION_SNAPSHOT_VERSION {
                PAIRED_COMPRESSION_SNAPSHOT_TAG
            } else if snapshot.version == COLLAPSING_SUPPORT_SNAPSHOT_VERSION {
                COLLAPSING_SUPPORT_SNAPSHOT_TAG
            } else if snapshot.version == MOVING_COLLAPSE_SNAPSHOT_VERSION {
                MOVING_COLLAPSE_SNAPSHOT_TAG
            } else {
                PAIRED_COLLAPSE_SNAPSHOT_TAG
            };
            if tag != expected_tag {
                return Err(PhysicsWorldError(
                    "dynamic compression snapshot tag mismatch".into(),
                ));
            }
            state.dynamic_compression = Some(
                bincode::deserialize_from(&mut reader)
                    .map_err(|error| PhysicsWorldError(error.to_string()))?,
            );
            if snapshot.version >= FALLING_SUPPORT_SNAPSHOT_VERSION {
                state
                    .dynamic_compression
                    .as_mut()
                    .unwrap()
                    .deserialize_extensions(&mut reader)?;
            }
            if state
                .dynamic_compression
                .as_ref()
                .unwrap()
                .snapshot_version()
                != snapshot.version
            {
                return Err(PhysicsWorldError(
                    "dynamic compression revision/version mismatch".into(),
                ));
            }
        }
        // Optional tagged sections follow in a fixed order: speculative
        // arrivals, carried weights, pass-throughs, then connections.
        let next_tag = |reader: &mut std::io::Cursor<&[u8]>| {
            if reader.position() < bytes.len() as u64 {
                bincode::deserialize_from::<_, u64>(reader)
                    .map(Some)
                    .map_err(|error| PhysicsWorldError(error.to_string()))
            } else {
                Ok(None)
            }
        };
        let mut tag = next_tag(&mut reader)?;
        if tag == Some(SPECULATIVE_ARRIVALS_SNAPSHOT_TAG) {
            loading
                .as_mut()
                .ok_or_else(|| PhysicsWorldError("speculative arrivals without a capture".into()))?
                .speculative_arrivals = true;
            tag = next_tag(&mut reader)?;
        }
        let mut carried_weights = Vec::new();
        if tag == Some(CARRIED_WEIGHT_SNAPSHOT_TAG) {
            carried_weights = bincode::deserialize_from(&mut reader)
                .map_err(|error| PhysicsWorldError(error.to_string()))?;
            tag = next_tag(&mut reader)?;
        }
        let mut passes = BTreeMap::new();
        if tag == Some(PASS_THROUGH_SNAPSHOT_TAG) {
            passes = bincode::deserialize_from(&mut reader)
                .map_err(|error| PhysicsWorldError(error.to_string()))?;
            tag = next_tag(&mut reader)?;
        }
        let mut pieces = BTreeMap::new();
        if tag == Some(PIECE_SNAPSHOT_TAG) {
            pieces = bincode::deserialize_from(&mut reader)
                .map_err(|error| PhysicsWorldError(error.to_string()))?;
            tag = next_tag(&mut reader)?;
        }
        let mut connections = BTreeMap::new();
        if tag == Some(connection::CONNECTION_SNAPSHOT_TAG) {
            connections = connection::restore_connections(
                &mut reader,
                &snapshot.joint_entries,
                &snapshot.impulse_joints,
            )?;
            tag = None;
        }
        if tag.is_some() || reader.position() != bytes.len() as u64 {
            return Err(PhysicsWorldError("trailing physics snapshot data".into()));
        }

        // Rapier omits dispatchers from serialization. Restore our stateless
        // compound sweep filter while retaining the saved contact workspaces.
        snapshot
            .narrow_phase
            .set_query_dispatcher(ccd::CompoundCcdDispatcher);
        snapshot.narrow_phase.set_fast_2d_narrow_phase(true);
        snapshot.narrow_phase.set_skip_empty_ball_manifolds(true);
        if engine_core::parallel::enabled() {
            snapshot
                .narrow_phase
                .set_parallel_join(Some(engine_core::parallel::join_dyn));
        }

        let body_indices = snapshot
            .body_entries
            .iter()
            .enumerate()
            .map(|(index, entry)| (entry.id, index))
            .collect();
        let collider_indices = snapshot
            .collider_entries
            .iter()
            .enumerate()
            .map(|(index, entry)| (entry.id, index))
            .collect();
        let joint_indices = snapshot
            .joint_entries
            .iter()
            .enumerate()
            .map(|(index, entry)| (entry.id, index))
            .collect();

        let mut compound_summaries = FastMap::default();
        for entry in &snapshot.collider_entries {
            if let Some(collider) = snapshot.colliders.get(entry.handle)
                && let Some(compound) = collider.shape().as_compound()
            {
                compound_summaries.insert(
                    entry.handle,
                    std::sync::Arc::new(polar::CompoundSummary::build(compound)),
                );
            }
        }

        let world = Self {
            raw: RapierWorld {
                gravity: snapshot.gravity,
                integration_parameters: snapshot.integration_parameters,
                physics_pipeline: PhysicsPipeline::new(),
                islands: snapshot.islands,
                broad_phase: snapshot.broad_phase,
                narrow_phase: snapshot.narrow_phase,
                bodies: snapshot.bodies,
                colliders: snapshot.colliders,
                impulse_joints: snapshot.impulse_joints,
                multibody_joints: snapshot.multibody_joints,
                ccd_solver: snapshot.ccd_solver,
            },
            bodies: snapshot.body_entries,
            body_indices,
            colliders: snapshot.collider_entries,
            collider_indices,
            joints: snapshot.joint_entries,
            joint_indices,
            entities: snapshot.entities,
            contact_events: Vec::new(),
            contact_event_collector: ContactEventCollector::default(),
            sensor_intersections: Vec::new(),
            collect_events: snapshot.collect_events,
            loading,
            carried_weights,
            passes,
            pieces,
            connections,
            severed_connections: Vec::new(),
            compound_summaries,
            weld_softness: None,
            hinge_softness: None,
        };
        if world
            .loading
            .as_ref()
            .is_some_and(|state| !state.valid_for(&world))
        {
            return Err(PhysicsWorldError("invalid loading capture snapshot".into()));
        }
        Ok(world)
    }

    pub(crate) fn body_handle(&self, id: BodyId) -> Option<RigidBodyHandle> {
        self.body_indices
            .get(&id)
            .and_then(|index| self.bodies.get(*index))
            .map(|entry| entry.handle)
    }

    pub(crate) fn collider_handle(&self, id: ColliderId) -> Option<ColliderHandle> {
        self.collider_indices
            .get(&id)
            .and_then(|index| self.colliders.get(*index))
            .map(|entry| entry.handle)
    }

    pub(crate) fn insert_raw_joint(
        &mut self,
        id: JointId,
        body_a: BodyId,
        body_b: BodyId,
        joint: GenericJoint,
    ) -> bool {
        // A severed connection keeps its identity until the host removes it.
        if self.joint_indices.contains_key(&id) || self.connections.contains_key(&id) {
            return false;
        }
        let Some(handle_a) = self.body_handle(body_a) else {
            return false;
        };
        let Some(handle_b) = self.body_handle(body_b) else {
            return false;
        };
        self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        let handle = self.raw.insert_impulse_joint(handle_a, handle_b, joint);
        let index = self.joints.len();
        self.joints.push(JointEntry {
            id,
            body_a,
            body_b,
            handle,
        });
        self.joint_indices.insert(id, index);
        for entity in [body_a.entity, body_b.entity] {
            let joints = &mut self.entities.entry(entity).or_default().joints;
            if !joints.contains(&id) {
                joints.push(id);
            }
        }
        true
    }

    pub(crate) fn impulse_joint(&self, id: JointId) -> Option<&ImpulseJoint> {
        let index = *self.joint_indices.get(&id)?;
        self.raw.impulse_joints.get(self.joints.get(index)?.handle)
    }

    pub(crate) fn impulse_joint_mut(&mut self, id: JointId) -> Option<&mut ImpulseJoint> {
        let index = *self.joint_indices.get(&id)?;
        let handle = self.joints.get(index)?.handle;
        self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        self.raw.impulse_joints.get_mut(handle, true)
    }

    fn register_collider(&mut self, id: ColliderId, parent: BodyId, handle: ColliderHandle) {
        self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        let index = self.colliders.len();
        self.colliders.push(ColliderEntry { id, parent, handle });
        self.collider_indices.insert(id, index);
        if let Some(collider) = self.raw.colliders.get(handle)
            && let Some(compound) = collider.shape().as_compound()
        {
            self.compound_summaries.insert(
                handle,
                std::sync::Arc::new(polar::CompoundSummary::build(compound)),
            );
        }
        self.entities
            .entry(id.entity)
            .or_default()
            .colliders
            .push(id);
        if self.passes.contains_key(&id.entity) || self.pieces.contains_key(&id.entity) {
            self.filter_contact_pairs(id, true);
        }
        if self
            .body_handle(parent)
            .is_some_and(|body| self.raw.bodies[body].soft_ccd_prediction() > 0.0)
            && let Some(collider) = self.raw.colliders.get_mut(handle)
        {
            collider
                .set_active_hooks(collider.active_hooks() | ActiveHooks::MODIFY_SOLVER_CONTACTS);
        }
    }

    fn body_mut(&mut self, id: BodyId) -> Option<&mut RigidBody> {
        let handle = self.body_handle(id)?;
        self.raw.bodies.get_mut(handle)
    }

    fn invalidate_gravity(&mut self, reason: GravityInvalidation) {
        if let Some(loading) = &mut self.loading {
            loading.invalidate_gravity(reason);
        }
    }

    pub(crate) fn remove_joint(&mut self, id: JointId) -> bool {
        let Some(index) = self.joint_indices.remove(&id) else {
            return false;
        };
        self.invalidate_gravity(GravityInvalidation::ExternalEdit);
        let removed = self.joints.swap_remove(index);
        self.raw.remove_impulse_joint(removed.handle);
        if let Some(replacement) = self.joints.get(index) {
            self.joint_indices.insert(replacement.id, index);
        }
        for entity in [removed.body_a.entity, removed.body_b.entity] {
            if let Some(record) = self.entities.get_mut(&entity) {
                record.joints.retain(|joint| *joint != id);
            }
        }
        true
    }

    fn remove_body_mapping(&mut self, id: BodyId) {
        let Some(index) = self.body_indices.remove(&id) else {
            return;
        };
        self.bodies.swap_remove(index);
        if let Some(replacement) = self.bodies.get(index) {
            self.body_indices.insert(replacement.id, index);
        }
    }

    fn remove_collider_mapping(&mut self, id: ColliderId) {
        if let Some(loading) = &mut self.loading {
            loading.unbind(id);
        }
        let Some(index) = self.collider_indices.remove(&id) else {
            return;
        };
        let removed = self.colliders.swap_remove(index);
        self.compound_summaries.remove(&removed.handle);
        if let Some(replacement) = self.colliders.get(index) {
            self.collider_indices.insert(replacement.id, index);
        }
    }

    fn rebuild_events(&mut self) -> (usize, usize, usize) {
        self.rebuild_events_inner(false)
    }

    fn rebuild_events_inner(&mut self, from_step: bool) -> (usize, usize, usize) {
        self.contact_events.clear();
        self.sensor_intersections.clear();

        // Access the collector's event buffer directly under `&mut self` (no
        // lock or drain copy), append any unsent resting contacts into it,
        // sort compact keys, then gather/dedup surviving events once.
        let skip_emitted = from_step && !self.contact_event_collector.compression.private();
        let raw_events = self
            .contact_event_collector
            .events
            .get_mut()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let sort_keys = &mut self.contact_event_collector.sort_keys;

        // Match `physics_pipeline.rs` (`rapier2d::utils::inv(dt)` returns 0.0
        // when `|dt| <= 1e-20`, suppressing the force callback at tiny timesteps).
        let dt = self.raw.integration_parameters.dt;
        let inv_dt = if (-1.0e-20..=1.0e-20).contains(&dt) {
            0.0
        } else {
            1.0 / dt
        };
        let candidate_pairs = self.raw.narrow_phase.contact_pair_count();
        let mut contact_pairs = 0;
        let mut contacts = 0;
        for pair in self.raw.narrow_phase.active_contact_pairs() {
            let mut pair_contacts = 0usize;
            let mut compute_bodies: Option<(Option<RigidBodyHandle>, Option<RigidBodyHandle>)> =
                None;
            for manifold in &pair.manifolds {
                let sc = manifold.data.solver_contacts.len();
                if sc == 0 {
                    continue;
                }
                pair_contacts += sc;
                if skip_emitted
                    && compute_bodies.is_none()
                    && manifold
                        .data
                        .solver_flags
                        .contains(rapier2d::prelude::SolverFlags::COMPUTE_IMPULSES)
                {
                    compute_bodies = Some((manifold.data.rigid_body1, manifold.data.rigid_body2));
                }
            }
            if pair_contacts == 0 {
                continue;
            }
            contact_pairs += 1;
            contacts += pair_contacts;
            let (Some(a), Some(b)) = (
                self.raw.colliders.get(pair.collider1),
                self.raw.colliders.get(pair.collider2),
            ) else {
                continue;
            };
            if !(a.active_events() | b.active_events()).contains(ActiveEvents::CONTACT_FORCE_EVENTS)
            {
                continue;
            }
            // After a step, any pair that entered the final substep's solver
            // (has an active COMPUTE_IMPULSES manifold on an awake dynamic
            // island) and exceeded its contact-force threshold was already
            // emitted by `handle_contact_force_event` with this exact `pair`.
            // Check impulse threshold before looking up bodies once per pair.
            if let Some((rb1, rb2)) = compute_bodies {
                let effective_threshold = |co: &Collider| {
                    if co
                        .active_events()
                        .contains(ActiveEvents::CONTACT_FORCE_EVENTS)
                    {
                        co.contact_force_event_threshold()
                    } else {
                        f32::MAX
                    }
                };
                let threshold = effective_threshold(a).min(effective_threshold(b));
                if threshold < f32::MAX && pair.total_impulse_magnitude() * inv_dt > threshold {
                    let (dyn1, sleep1) = rb1
                        .and_then(|h| self.raw.bodies.get(h))
                        .map_or((false, true), |rb| (rb.is_dynamic(), rb.is_sleeping()));
                    let (dyn2, sleep2) = rb2
                        .and_then(|h| self.raw.bodies.get(h))
                        .map_or((false, true), |rb| (rb.is_dynamic(), rb.is_sleeping()));
                    if (dyn1 || dyn2) && (!dyn1 || !sleep1) && (!dyn2 || !sleep2) {
                        continue;
                    }
                }
            }
            append_contact_events_resolved(a, b, pair, raw_events);
        }

        // A CCD pair may be reported in more than one solver substep and in
        // the final graph. Gameplay receives the strongest occurrence once.
        // Sort compact 56-byte keys instead of swapping 128-byte ContactEvents.
        if !raw_events.is_empty() {
            sort_keys.clear();
            sort_keys.reserve(raw_events.len());
            for (i, ev) in raw_events.iter().enumerate() {
                sort_keys.push(EventSortKey {
                    a_entity: ev.collider_a.entity.value(),
                    a_role_part: (u64::from(ev.collider_a.role.value()) << 16)
                        | u64::from(ev.collider_a.part),
                    a_sub: ev.subshape_a.map_or(0, |v| u64::from(v) + 1),
                    b_entity: ev.collider_b.entity.value(),
                    b_role_part: (u64::from(ev.collider_b.role.value()) << 16)
                        | u64::from(ev.collider_b.part),
                    b_sub: ev.subshape_b.map_or(0, |v| u64::from(v) + 1),
                    imp_desc: f32_total_order_key_desc(ev.impulse_magnitude),
                    idx: i as u32,
                });
            }
            sort_keys.sort_unstable_by(|l, r| {
                l.a_entity
                    .cmp(&r.a_entity)
                    .then_with(|| l.a_role_part.cmp(&r.a_role_part))
                    .then_with(|| l.a_sub.cmp(&r.a_sub))
                    .then_with(|| l.b_entity.cmp(&r.b_entity))
                    .then_with(|| l.b_role_part.cmp(&r.b_role_part))
                    .then_with(|| l.b_sub.cmp(&r.b_sub))
                    .then_with(|| l.imp_desc.cmp(&r.imp_desc))
            });
            self.contact_events.reserve(sort_keys.len());
            let mut has_equal_impulse_tie = false;
            let mut prev_key: Option<EventSortKey> = None;
            for &key in sort_keys.iter() {
                if let Some(prev) = prev_key
                    && prev.same_pair_group(key)
                {
                    // When any two occurrences in the same collider/subshape
                    // group share an impulse magnitude (including weaker ties
                    // whose `minimum_separation` reduction can depend on -0.0
                    // vs +0.0 order), fall back to sorting `ContactEvent`
                    // directly so unstable tie-breaking matches the unindexed
                    // path bit-for-bit.
                    if prev.imp_desc == key.imp_desc {
                        has_equal_impulse_tie = true;
                        break;
                    }
                    let ev = &raw_events[key.idx as usize];
                    let last = self.contact_events.last_mut().unwrap();
                    last.minimum_separation = match (last.minimum_separation, ev.minimum_separation)
                    {
                        (Some(a), Some(b)) => Some(a.min(b)),
                        (Some(a), None) | (None, Some(a)) => Some(a),
                        (None, None) => None,
                    };
                } else {
                    self.contact_events.push(raw_events[key.idx as usize]);
                }
                prev_key = Some(key);
            }
            if has_equal_impulse_tie {
                self.contact_events.clear();
                self.contact_events.extend(raw_events.drain(..));
                self.contact_events.sort_unstable_by(|left, right| {
                    (
                        left.collider_a,
                        left.subshape_a,
                        left.collider_b,
                        left.subshape_b,
                    )
                        .cmp(&(
                            right.collider_a,
                            right.subshape_a,
                            right.collider_b,
                            right.subshape_b,
                        ))
                        .then_with(|| right.impulse_magnitude.total_cmp(&left.impulse_magnitude))
                });
                self.contact_events.dedup_by(|removed, retained| {
                    let same = (
                        removed.collider_a,
                        removed.subshape_a,
                        removed.collider_b,
                        removed.subshape_b,
                    ) == (
                        retained.collider_a,
                        retained.subshape_a,
                        retained.collider_b,
                        retained.subshape_b,
                    );
                    if same {
                        retained.minimum_separation = retained
                            .minimum_separation
                            .into_iter()
                            .chain(removed.minimum_separation)
                            .reduce(f32::min);
                    }
                    same
                });
            } else {
                raw_events.clear();
            }
        }

        for (_, collider_a, _, collider_b, intersecting) in self.raw.intersection_pairs() {
            if !intersecting {
                continue;
            }
            let Some(mut id_a) = decode_collider(collider_a.user_data) else {
                continue;
            };
            let Some(mut id_b) = decode_collider(collider_b.user_data) else {
                continue;
            };
            if id_b < id_a {
                std::mem::swap(&mut id_a, &mut id_b);
            }
            self.sensor_intersections.push(SensorIntersection {
                collider_a: id_a,
                collider_b: id_b,
            });
        }
        self.sensor_intersections
            .sort_unstable_by_key(|event| (event.collider_a, event.collider_b));
        (candidate_pairs, contact_pairs, contacts)
    }
}

fn build_body(id: BodyId, spec: BodySpec) -> RigidBody {
    RigidBodyBuilder::new(spec.kind.to_rapier())
        .translation(to_rapier(spec.position))
        .rotation(spec.angle)
        .linvel(to_rapier(spec.linear_velocity))
        .angvel(spec.angular_velocity)
        .locked_axes(if spec.lock_rotation {
            LockedAxes::ROTATION_LOCKED
        } else {
            LockedAxes::empty()
        })
        .linear_damping(spec.linear_damping)
        .angular_damping(spec.angular_damping)
        .gravity_scale(spec.gravity_scale)
        .can_sleep(spec.can_sleep)
        .ccd_enabled(spec.ccd_enabled)
        .soft_ccd_prediction(spec.soft_ccd_prediction)
        .additional_solver_iterations(spec.additional_solver_iterations)
        .user_data(encode_body(id))
        .build()
}

fn build_collider(spec: &ColliderSpec, collect_events: bool) -> Option<Collider> {
    if !valid_collider_spec(spec) {
        return None;
    }
    let builder = ColliderBuilder::new(build_shape(&spec.shape)?);
    let builder = builder
        .position(Pose::new(to_rapier(spec.local_position), spec.local_angle))
        .density(spec.density)
        .friction(spec.friction)
        .restitution(spec.restitution.clamp(0.0, 1.0))
        .sensor(spec.sensor)
        .collision_groups(spec.collision_groups.to_rapier())
        .solver_groups(spec.solver_groups.to_rapier())
        .user_data(encode_collider(spec.id));
    let builder = if let Some(mass) = spec.mass_properties {
        builder.mass_properties(MassProperties::new(
            to_rapier(mass.center),
            mass.mass,
            mass.inertia,
        ))
    } else {
        builder
    };
    let builder = if collect_events && spec.collect_events {
        builder
            .active_events(ActiveEvents::CONTACT_FORCE_EVENTS)
            .contact_force_event_threshold(0.0)
    } else {
        builder
    };
    Some(builder.build())
}

fn build_shape(shape: &ColliderShape) -> Option<SharedShape> {
    Some(match shape {
        ColliderShape::Ball { radius } => SharedShape::ball(*radius),
        ColliderShape::Capsule {
            half_segment,
            radius,
        } => SharedShape::capsule_y(*half_segment, *radius),
        ColliderShape::Cuboid {
            half_width,
            half_height,
        } => SharedShape::cuboid(*half_width, *half_height),
        ColliderShape::ConvexPolygon { vertices } => {
            let vertices = vertices.iter().copied().map(to_rapier).collect::<Vec<_>>();
            SharedShape::convex_hull(&vertices)?
        }
        ColliderShape::Polyline { vertices } => {
            SharedShape::polyline(vertices.iter().copied().map(to_rapier).collect(), None)
        }
        ColliderShape::Compound { children } => SharedShape::compound(
            children
                .iter()
                .map(|child| {
                    Some((
                        Pose::new(to_rapier(child.position), child.angle),
                        build_shape(&child.shape)?,
                    ))
                })
                .collect::<Option<Vec<_>>>()?,
        ),
    })
}

fn append_contact_events(
    colliders: &ColliderSet,
    pair: &ContactPair,
    target: &mut Vec<ContactEvent>,
) {
    let Some(a) = colliders.get(pair.collider1) else {
        return;
    };
    let Some(b) = colliders.get(pair.collider2) else {
        return;
    };
    append_contact_events_resolved(a, b, pair, target);
}

fn append_contact_events_resolved(
    a: &Collider,
    b: &Collider,
    pair: &ContactPair,
    target: &mut Vec<ContactEvent>,
) {
    let compound_a = a.shape().shape_type() == rapier2d::parry::shape::ShapeType::Compound;
    let compound_b = b.shape().shape_type() == rapier2d::parry::shape::ShapeType::Compound;
    if !compound_a && !compound_b {
        if pair.manifolds.len() == 1 {
            if let Some(event) =
                contact_event_from_single_manifold(a, b, None, None, &pair.manifolds[0])
            {
                target.push(event);
            }
        } else {
            target.extend(contact_event_from_manifolds(
                a,
                b,
                None,
                None,
                pair.manifolds.iter(),
            ));
        }
        return;
    }
    // Fast path for the common single-manifold compound contact (avoids heap BTreeSet).
    if pair.manifolds.len() == 1 {
        let m = &pair.manifolds[0];
        if !m.data.solver_contacts.is_empty() {
            let part_a = compound_a.then_some(m.subshape1);
            let part_b = compound_b.then_some(m.subshape2);
            if let Some(event) = contact_event_from_single_manifold(a, b, part_a, part_b, m) {
                target.push(event);
            }
        }
        return;
    }
    // A compound is a broad-phase grouping, not one chunk-wide damage event.
    // Preserve one event per convex child pair, including CCD callback contacts.
    let mut small = [(None, None); 8];
    let mut small_len = 0usize;
    let mut overflow: Option<BTreeSet<(Option<u32>, Option<u32>)>> = None;
    for m in &pair.manifolds {
        if m.data.solver_contacts.is_empty() {
            continue;
        }
        let key = (
            compound_a.then_some(m.subshape1),
            compound_b.then_some(m.subshape2),
        );
        if let Some(set) = &mut overflow {
            set.insert(key);
        } else if !small[..small_len].contains(&key) {
            if small_len < small.len() {
                small[small_len] = key;
                small_len += 1;
            } else {
                let mut set: BTreeSet<_> = small[..small_len].iter().copied().collect();
                set.insert(key);
                overflow = Some(set);
            }
        }
    }
    if let Some(keys) = overflow {
        for (part_a, part_b) in keys {
            let manifolds = pair.manifolds.iter().filter(|m| {
                part_a.is_none_or(|part| part == m.subshape1)
                    && part_b.is_none_or(|part| part == m.subshape2)
            });
            target.extend(contact_event_from_manifolds(
                a, b, part_a, part_b, manifolds,
            ));
        }
    } else {
        small[..small_len].sort_unstable();
        for &(part_a, part_b) in &small[..small_len] {
            let manifolds = pair.manifolds.iter().filter(|m| {
                part_a.is_none_or(|part| part == m.subshape1)
                    && part_b.is_none_or(|part| part == m.subshape2)
            });
            target.extend(contact_event_from_manifolds(
                a, b, part_a, part_b, manifolds,
            ));
        }
    }
}

#[inline]
fn transform_local_contact(
    collider: &Collider,
    subshape_pos: Option<Pose>,
    local_p: Vector,
    local_n: Vector,
) -> ContactPoint {
    let wrt = collider.position_wrt_parent().copied();
    match (wrt, subshape_pos) {
        (None, None) => ContactPoint {
            position: from_rapier(local_p),
            normal: from_rapier(local_n),
        },
        (Some(p), None) if p == Pose::IDENTITY => ContactPoint {
            position: from_rapier(local_p),
            normal: from_rapier(local_n),
        },
        (Some(p), None) => ContactPoint {
            position: from_rapier(p * local_p),
            normal: from_rapier(p.rotation * local_n),
        },
        (None, Some(s)) => ContactPoint {
            position: from_rapier(s * local_p),
            normal: from_rapier(s.rotation * local_n),
        },
        (Some(p), Some(s)) if p == Pose::IDENTITY => ContactPoint {
            position: from_rapier(s * local_p),
            normal: from_rapier(s.rotation * local_n),
        },
        (Some(p), Some(s)) => {
            let pose = p * s;
            ContactPoint {
                position: from_rapier(pose * local_p),
                normal: from_rapier(pose.rotation * local_n),
            }
        }
    }
}

#[inline]
fn contact_event_from_single_manifold(
    collider_a: &Collider,
    collider_b: &Collider,
    mut subshape_a: Option<u32>,
    mut subshape_b: Option<u32>,
    m: &rapier2d::geometry::ContactManifold,
) -> Option<ContactEvent> {
    let mut id_a = decode_collider(collider_a.user_data)?;
    let mut id_b = decode_collider(collider_b.user_data)?;
    let m_impulse = if m.points.len() == 1 {
        m.points[0].data.impulse
    } else {
        let mut sum = 0.0_f32;
        for p in &m.points {
            sum += p.data.impulse;
        }
        sum
    };
    let (magnitude, strongest_normal) = if m_impulse > 0.0 {
        (m_impulse, m.data.normal)
    } else {
        (0.0, Vector::ZERO)
    };
    let impulse_vec = m_impulse * m.data.normal;

    let sc = &m.data.solver_contacts;
    let solver_contacts = sc.len();
    let (point, minimum_separation, local_contacts) = if solver_contacts == 0 {
        (None, None, None)
    } else if solver_contacts == 1 {
        let c0 = &sc[0];
        let local = m.points.get(c0.contact_id[0] as usize).map(|contact| {
            (
                transform_local_contact(collider_a, m.subshape_pos1, contact.local_p1, m.local_n1),
                transform_local_contact(collider_b, m.subshape_pos2, contact.local_p2, m.local_n2),
            )
        });
        (Some(from_rapier(c0.point)), Some(c0.dist), local)
    } else {
        let mut min_sep = sc[0].dist;
        for contact in &sc[1..] {
            min_sep = min_sep.min(contact.dist);
        }
        let local = sc
            .iter()
            .filter_map(|solver| m.points.get(solver.contact_id[0] as usize))
            .max_by(|a, b| a.data.impulse.total_cmp(&b.data.impulse))
            .map(|contact| {
                (
                    transform_local_contact(
                        collider_a,
                        m.subshape_pos1,
                        contact.local_p1,
                        m.local_n1,
                    ),
                    transform_local_contact(
                        collider_b,
                        m.subshape_pos2,
                        contact.local_p2,
                        m.local_n2,
                    ),
                )
            });
        (Some(from_rapier(sc[0].point)), Some(min_sep), local)
    };

    let mut normal = from_rapier(strongest_normal);
    let mut impulse = from_rapier(impulse_vec);
    let (mut local_contact_a, mut local_contact_b) =
        local_contacts.map_or((None, None), |(a, b)| (Some(a), Some(b)));
    if id_b < id_a {
        std::mem::swap(&mut id_a, &mut id_b);
        std::mem::swap(&mut subshape_a, &mut subshape_b);
        std::mem::swap(&mut local_contact_a, &mut local_contact_b);
        normal = -normal;
        impulse = -impulse;
    }
    Some(ContactEvent {
        collider_a: id_a,
        collider_b: id_b,
        subshape_a,
        subshape_b,
        point,
        local_contact_a,
        local_contact_b,
        normal,
        impulse,
        impulse_magnitude: magnitude,
        solver_contacts,
        minimum_separation,
    })
}

fn contact_event_from_manifolds<'a>(
    collider_a: &Collider,
    collider_b: &Collider,
    mut subshape_a: Option<u32>,
    mut subshape_b: Option<u32>,
    manifolds: impl Iterator<Item = &'a rapier2d::geometry::ContactManifold>,
) -> Option<ContactEvent> {
    let mut id_a = decode_collider(collider_a.user_data)?;
    let mut id_b = decode_collider(collider_b.user_data)?;
    let mut magnitude = 0.0_f32;
    let mut strongest_normal = Vector::ZERO;
    let mut impulse_vec = Vector::ZERO;
    let mut best_active: Option<(&rapier2d::geometry::ContactManifold, f32)> = None;
    let mut point: Option<Vec2> = None;
    let mut solver_contacts = 0usize;
    let mut minimum_separation: Option<f32> = None;

    for m in manifolds {
        let mut m_impulse = 0.0_f32;
        for p in &m.points {
            m_impulse += p.data.impulse;
        }
        if m_impulse > magnitude {
            magnitude = m_impulse;
            strongest_normal = m.data.normal;
        }
        impulse_vec += m_impulse * m.data.normal;
        let sc = &m.data.solver_contacts;
        if !sc.is_empty() {
            // `Iterator::max_by` prefers the later element on equal values.
            if best_active.is_none_or(|(_, prev)| m_impulse.total_cmp(&prev).is_ge()) {
                best_active = Some((m, m_impulse));
            }
            if point.is_none() {
                point = Some(from_rapier(sc[0].point));
            }
            solver_contacts += sc.len();
            for contact in sc {
                minimum_separation = Some(match minimum_separation {
                    Some(prev) => prev.min(contact.dist),
                    None => contact.dist,
                });
            }
        }
    }

    let mut normal = from_rapier(strongest_normal);
    let mut impulse = from_rapier(impulse_vec);
    let local_contacts = best_active.and_then(|(manifold, _)| {
        let contact = if manifold.data.solver_contacts.len() == 1 {
            manifold
                .points
                .get(manifold.data.solver_contacts[0].contact_id[0] as usize)?
        } else {
            manifold
                .data
                .solver_contacts
                .iter()
                .filter_map(|solver| manifold.points.get(solver.contact_id[0] as usize))
                .max_by(|a, b| a.data.impulse.total_cmp(&b.data.impulse))?
        };
        Some((
            transform_local_contact(
                collider_a,
                manifold.subshape_pos1,
                contact.local_p1,
                manifold.local_n1,
            ),
            transform_local_contact(
                collider_b,
                manifold.subshape_pos2,
                contact.local_p2,
                manifold.local_n2,
            ),
        ))
    });
    let (mut local_contact_a, mut local_contact_b) =
        local_contacts.map_or((None, None), |(a, b)| (Some(a), Some(b)));
    if id_b < id_a {
        std::mem::swap(&mut id_a, &mut id_b);
        std::mem::swap(&mut subshape_a, &mut subshape_b);
        std::mem::swap(&mut local_contact_a, &mut local_contact_b);
        normal = -normal;
        impulse = -impulse;
    }
    Some(ContactEvent {
        collider_a: id_a,
        collider_b: id_b,
        subshape_a,
        subshape_b,
        point,
        local_contact_a,
        local_contact_b,
        normal,
        impulse,
        impulse_magnitude: magnitude,
        solver_contacts,
        minimum_separation,
    })
}

fn normalized_world_config(config: PhysicsWorldConfig) -> PhysicsWorldConfig {
    PhysicsWorldConfig {
        gravity: if finite_vec2(config.gravity) {
            config.gravity
        } else {
            Vec2::ZERO
        },
        length_unit: finite_positive_or(config.length_unit, 1.0),
        solver_iterations: config.solver_iterations.max(1),
        internal_stabilization_iterations: config.internal_stabilization_iterations.max(1),
        max_ccd_substeps: config.max_ccd_substeps.max(1),
        collect_events: config.collect_events,
    }
}

fn valid_body_spec(spec: BodySpec) -> bool {
    finite_vec2(spec.position)
        && spec.angle.is_finite()
        && finite_vec2(spec.linear_velocity)
        && spec.angular_velocity.is_finite()
        && spec.linear_damping.is_finite()
        && spec.linear_damping >= 0.0
        && spec.angular_damping.is_finite()
        && spec.angular_damping >= 0.0
        && spec.gravity_scale.is_finite()
}

fn valid_collider_spec(spec: &ColliderSpec) -> bool {
    valid_shape(&spec.shape)
        && finite_vec2(spec.local_position)
        && spec.local_angle.is_finite()
        && spec.density.is_finite()
        && spec.density >= 0.0
        && spec.mass_properties.is_none_or(|m| {
            finite_vec2(m.center)
                && m.mass.is_finite()
                && m.mass > 0.0
                && m.inertia.is_finite()
                && m.inertia > 0.0
        })
        && spec.friction.is_finite()
        && spec.friction >= 0.0
        && spec.restitution.is_finite()
}

fn valid_shape(shape: &ColliderShape) -> bool {
    match shape {
        ColliderShape::Ball { radius } => radius.is_finite() && *radius > 0.0,
        ColliderShape::Capsule {
            half_segment,
            radius,
        } => {
            half_segment.is_finite() && *half_segment >= 0.0 && radius.is_finite() && *radius > 0.0
        }
        ColliderShape::Cuboid {
            half_width,
            half_height,
        } => {
            half_width.is_finite()
                && *half_width > 0.0
                && half_height.is_finite()
                && *half_height > 0.0
        }
        ColliderShape::ConvexPolygon { vertices } => {
            if vertices.len() < 3 || !vertices.iter().copied().all(finite_vec2) {
                return false;
            }
            let a = vertices[0];
            let mut basis: Option<(f64, f64)> = None;
            for &p in &vertices[1..] {
                let dx = f64::from(p.x) - f64::from(a.x);
                let dy = f64::from(p.y) - f64::from(a.y);
                if dx * dx + dy * dy <= 1e-12 {
                    continue;
                }
                match basis {
                    None => basis = Some((dx, dy)),
                    Some((bx, by)) => {
                        if (bx * dy - by * dx).abs() > 1e-12 {
                            return true;
                        }
                    }
                }
            }
            false
        }
        ColliderShape::Polyline { vertices } => {
            vertices.len() >= 2 && vertices.iter().copied().all(finite_vec2)
        }
        ColliderShape::Compound { children } => {
            !children.is_empty()
                && children.iter().all(|child| {
                    !matches!(
                        child.shape,
                        ColliderShape::Compound { .. } | ColliderShape::Polyline { .. }
                    ) && valid_shape(&child.shape)
                        && finite_vec2(child.position)
                        && child.angle.is_finite()
                })
        }
    }
}

/// Decode raw `(cos, sin)` rotation components to an angle in radians using
/// the exact same fast-zero convention as [`PhysicsWorld::motion`].
#[inline]
pub fn rotation_angle(rot: (f32, f32)) -> f32 {
    if rot.1 == 0.0 && rot.0 >= 0.0 {
        0.0
    } else {
        rapier2d::math::Rotation {
            re: rot.0,
            im: rot.1,
        }
        .angle()
    }
}

fn body_motion(body: &RigidBody) -> BodyMotion {
    let rot = body.rotation();
    let angle = if rot.im == 0.0 && rot.re >= 0.0 {
        0.0
    } else {
        rot.angle()
    };
    BodyMotion {
        position: from_rapier(body.translation()),
        angle,
        linear_velocity: from_rapier(body.linvel()),
        angular_velocity: body.angvel(),
    }
}

fn finite_positive_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

fn finite_vec2(value: Vec2) -> bool {
    value.x.is_finite() && value.y.is_finite()
}

fn encode_body(id: BodyId) -> u128 {
    id.entity.value() as u128
        | ((id.role.value() as u128) << USER_DATA_ROLE_SHIFT)
        | (USER_DATA_BODY_TAG << USER_DATA_TAG_SHIFT)
}

fn encode_collider(id: ColliderId) -> u128 {
    id.entity.value() as u128
        | ((id.role.value() as u128) << USER_DATA_ROLE_SHIFT)
        | ((id.part as u128) << USER_DATA_PART_SHIFT)
        | (USER_DATA_COLLIDER_TAG << USER_DATA_TAG_SHIFT)
}

fn decode_collider(user_data: u128) -> Option<ColliderId> {
    if user_data >> USER_DATA_TAG_SHIFT != USER_DATA_COLLIDER_TAG {
        return None;
    }
    Some(ColliderId {
        entity: PhysicsId::new(user_data as u64),
        role: ColliderRole::new((user_data >> USER_DATA_ROLE_SHIFT) as u32),
        part: (user_data >> USER_DATA_PART_SHIFT) as u16,
    })
}

pub(crate) fn to_rapier(value: Vec2) -> Vector {
    Vector::new(value.x, value.y)
}

pub(crate) fn from_rapier(value: Vector) -> Vec2 {
    Vec2::new(value.x, value.y)
}

#[cfg(test)]
mod tests {
    use super::*;
    mod anchor;
    mod assembly_clearance;
    mod bending;
    mod carry;
    mod cloning;
    mod compound;
    mod connection;
    mod contact_impulses;
    mod contact_pairs;
    mod pass_through;
    mod pieces;
    mod proximity;
    mod tether;

    const BALL_ROLE: BodyRole = BodyRole::new(1);
    const BALL_COLLIDER: ColliderRole = ColliderRole::new(1);

    #[test]
    fn a_massless_catcher_does_not_change_the_displacing_box_or_lose_its_solver_mask() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
        let entity = PhysicsId::new(1);
        let body = BodyId::new(entity, BodyRole::PRIMARY);
        let hull = ColliderSpec::cuboid(ColliderId::new(entity, ColliderRole::PRIMARY, 0), 1., 2.);
        let catcher = ColliderSpec {
            density: 0.,
            solver_groups: CollisionGroups::new(4, 2),
            local_position: Vec2::Y * 3.,
            ..ColliderSpec::cuboid(ColliderId::new(entity, BALL_COLLIDER, 0), 2., 1.)
        };
        assert!(world.insert_body(body, BodySpec::default(), &[hull, catcher]));
        assert_eq!(world.centered_box(body), Some(Vec2::new(1., 2.)));
        let ordinary = CollisionGroups::new(1, 3);
        assert_eq!(
            world.replace_solver_groups(CollisionGroups::ALL, ordinary),
            1
        );
        assert_eq!(
            world.replace_solver_groups(CollisionGroups::ALL, ordinary),
            0
        );
        assert_eq!(
            world.replace_solver_groups(ordinary, CollisionGroups::ALL),
            1
        );
        assert_eq!(
            world.replace_solver_groups(CollisionGroups::new(4, 2), CollisionGroups::ALL),
            1
        );
    }

    #[test]
    fn exclude_solver_surface_clears_only_the_named_surface_bit() {
        const ROUND: u32 = 1 << 29;
        const SURFACE: u32 = 1 << 28;
        const WRECK: u32 = 1 << 30;

        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::new(0.0, -18.0),
            ..Default::default()
        });
        // Fixed surface that only rounds solve against.
        let surface_id = PhysicsId::new(1);
        let mut surface_col = ColliderSpec::cuboid(
            ColliderId::new(surface_id, ColliderRole::PRIMARY, 0),
            10.0,
            0.5,
        );
        surface_col.solver_groups = CollisionGroups::new(SURFACE, ROUND);
        assert!(world.insert_body(
            BodyId::new(surface_id, BodyRole::PRIMARY),
            BodySpec {
                kind: BodyKind::Fixed,
                position: Vec2::new(0.0, 0.0),
                ..Default::default()
            },
            &[surface_col],
        ));
        // Fixed floor underneath (CollisionGroups::ALL).
        let floor_id = PhysicsId::new(2);
        assert!(world.insert_body(
            BodyId::new(floor_id, BodyRole::PRIMARY),
            BodySpec {
                kind: BodyKind::Fixed,
                position: Vec2::new(0.0, -5.0),
                ..Default::default()
            },
            &[ColliderSpec::cuboid(
                ColliderId::new(floor_id, ColliderRole::PRIMARY, 0),
                10.0,
                0.5,
            )],
        ));
        // Custom-group body (WRECK, matching Clock's spaceling) above the surface.
        let wreck_id = PhysicsId::new(3);
        let wreck_body = BodyId::new(wreck_id, BodyRole::PRIMARY);
        let mut wreck_col =
            ColliderSpec::ball(ColliderId::new(wreck_id, ColliderRole::PRIMARY, 0), 0.3);
        wreck_col.collision_groups = CollisionGroups::new(WRECK, !WRECK);
        wreck_col.solver_groups = CollisionGroups::new(WRECK, !WRECK);
        assert!(world.insert_body(
            wreck_body,
            BodySpec {
                kind: BodyKind::Dynamic,
                position: Vec2::new(-2.0, 2.0),
                ..Default::default()
            },
            &[wreck_col],
        ));
        // Round body above the surface.
        let round_id = PhysicsId::new(4);
        let round_body = BodyId::new(round_id, BodyRole::PRIMARY);
        let mut round_col =
            ColliderSpec::ball(ColliderId::new(round_id, ColliderRole::PRIMARY, 0), 0.2);
        round_col.solver_groups = CollisionGroups::new(ROUND, u32::MAX);
        assert!(world.insert_body(
            round_body,
            BodySpec {
                kind: BodyKind::Dynamic,
                position: Vec2::new(2.0, 2.0),
                ..Default::default()
            },
            &[round_col],
        ));

        // Additional synthetic resident already excluding SURFACE must remain untouched.
        let excluded_id = PhysicsId::new(5);
        let excluded_col_id = ColliderId::new(excluded_id, ColliderRole::PRIMARY, 0);
        let mut excluded_col = ColliderSpec::ball(excluded_col_id, 0.2);
        excluded_col.solver_groups = CollisionGroups::new(u32::MAX, !SURFACE);
        assert!(world.insert_body(
            BodyId::new(excluded_id, BodyRole::PRIMARY),
            BodySpec {
                kind: BodyKind::Fixed,
                position: Vec2::new(-8.0, 0.0),
                ..Default::default()
            },
            &[excluded_col],
        ));
        // Synthetic resident with custom membership (1, ALL) must round-trip cleanly.
        let custom_id = PhysicsId::new(6);
        let custom_col_id = ColliderId::new(custom_id, ColliderRole::PRIMARY, 0);
        let mut custom_col = ColliderSpec::ball(custom_col_id, 0.2);
        custom_col.solver_groups = CollisionGroups::new(1, u32::MAX);
        assert!(world.insert_body(
            BodyId::new(custom_id, BodyRole::PRIMARY),
            BodySpec {
                kind: BodyKind::Fixed,
                position: Vec2::new(8.0, 0.0),
                ..Default::default()
            },
            &[custom_col],
        ));

        // Excludes SURFACE from floor, wreck, and custom, leaving surface, round, and excluded untouched.
        let saved = world.exclude_solver_surface(SURFACE, ROUND);
        assert_eq!(saved.len(), 3);
        assert!(world.exclude_solver_surface(SURFACE, ROUND).is_empty());

        for _ in 0..90 {
            world.step(1.0 / 60.0);
        }
        // The round stops on the surface; the wreck passes through it and rests on the floor.
        let round_y = world.motion(round_body).unwrap().position.y;
        let wreck_y = world.motion(wreck_body).unwrap().position.y;
        assert!(round_y > 0.5, "round should rest on surface: y={round_y}");
        assert!(
            (-4.5..-3.5).contains(&wreck_y),
            "wreck should pass surface and rest on floor: y={wreck_y}"
        );

        // Replacing a body with a fresh collider generation prevents stale restoration.
        assert!(world.remove_entity(wreck_id));
        let mut fresh_wreck_col =
            ColliderSpec::ball(ColliderId::new(wreck_id, ColliderRole::PRIMARY, 0), 0.3);
        fresh_wreck_col.solver_groups = CollisionGroups::new(WRECK, WRECK);
        assert!(world.insert_body(
            wreck_body,
            BodySpec {
                kind: BodyKind::Fixed,
                position: Vec2::new(-6.0, 0.0),
                ..Default::default()
            },
            &[fresh_wreck_col],
        ));

        // Restore undoes floor and custom, skips replaced wreck, and leaves excluded unchanged.
        assert_eq!(world.restore_solver_groups(&saved), 2);
        let custom_groups =
            world.raw.colliders[world.collider_handle(custom_col_id).unwrap()].solver_groups();
        assert_eq!(custom_groups, CollisionGroups::new(1, u32::MAX).to_rapier());
        let excluded_groups =
            world.raw.colliders[world.collider_handle(excluded_col_id).unwrap()].solver_groups();
        assert_eq!(
            excluded_groups,
            CollisionGroups::new(u32::MAX, !SURFACE).to_rapier()
        );
        let fresh_wreck_groups = world.raw.colliders[world
            .collider_handle(ColliderId::new(wreck_id, ColliderRole::PRIMARY, 0))
            .unwrap()]
        .solver_groups();
        assert_eq!(
            fresh_wreck_groups,
            CollisionGroups::new(WRECK, WRECK).to_rapier()
        );
    }

    #[test]
    fn speculative_sweep_prunes_missed_corner_without_blocking_direct_hits() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            collect_events: true,
            ..Default::default()
        });
        let box_id = PhysicsId::new(1);
        assert!(world.insert_body(
            BodyId::new(box_id, BodyRole::PRIMARY),
            BodySpec {
                kind: BodyKind::Fixed,
                position: Vec2::ZERO,
                ..Default::default()
            },
            &[ColliderSpec::cuboid(
                ColliderId::new(box_id, ColliderRole::PRIMARY, 0),
                1.0,
                1.0,
            )],
        ));
        // Ball A passes the top-left corner (-1, 1) at 45 deg by 15 mm with
        // large soft_ccd_prediction; without speculative pruning, the linearized
        // corner plane deflects it.
        let radius = 0.14;
        let vel = Vec2::new(25.455_845, 25.455_845);
        let skim_id = PhysicsId::new(2);
        let skim_body = BodyId::new(skim_id, BodyRole::PRIMARY);
        assert!(world.insert_body(
            skim_body,
            BodySpec {
                kind: BodyKind::Dynamic,
                position: Vec2::new(-1.4, 0.819_203_14),
                linear_velocity: vel,
                ccd_enabled: true,
                soft_ccd_prediction: 2.0,
                ..Default::default()
            },
            &[ColliderSpec::ball(
                ColliderId::new(skim_id, ColliderRole::PRIMARY, 0),
                radius,
            )],
        ));
        // Ball B mirrors the same 45 deg corner path 15 mm inside the corner
        // radius and must collide cleanly instead of being pruned.
        let clip_id = PhysicsId::new(3);
        let clip_body = BodyId::new(clip_id, BodyRole::PRIMARY);
        assert!(world.insert_body(
            clip_body,
            BodySpec {
                kind: BodyKind::Dynamic,
                position: Vec2::new(-1.4, 0.819_203_14 - 0.03 * std::f32::consts::SQRT_2),
                linear_velocity: vel,
                ccd_enabled: true,
                soft_ccd_prediction: 2.0,
                ..Default::default()
            },
            &[ColliderSpec::ball(
                ColliderId::new(clip_id, ColliderRole::PRIMARY, 0),
                radius,
            )],
        ));

        let mut clip_hit = false;
        for _ in 0..8 {
            world.step(1.0 / 60.0);
            clip_hit |= world.contact_events().iter().any(|e| {
                e.impulse_magnitude > 0.0
                    && (e.collider_a.entity == clip_id || e.collider_b.entity == clip_id)
            });
        }
        // Ball A cleared the corner cleanly with velocity preserved.
        let skim = world.motion(skim_body).unwrap();
        assert!(
            (skim.linear_velocity - vel).length() < 1e-3,
            "diagonal skim ball deflected: {skim:?}"
        );
        // Ball B collided with the corner and deflected.
        let clip = world.motion(clip_body).unwrap();
        assert!(
            clip_hit && (clip.linear_velocity - vel).length() > 1.0,
            "diagonal corner hit was missed: hit={clip_hit} clip={clip:?}"
        );
    }

    #[test]
    fn speculative_sweep_preserves_single_substep_kinematic_and_applied_force_hits() {
        // 1. Default single CCD substep: a position-driven plate sweeping
        //    toward a soft-CCD ball (which misses a stationary plate by 0.5 mm
        //    in X while its total speed keeps the pair inside speculative range)
        //    must still collide and transfer impulse.
        let dt = 1.0 / 60.0;
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            collect_events: true,
            ..Default::default()
        });
        let plate_id = PhysicsId::new(10);
        let plate_body = BodyId::new(plate_id, BodyRole::PRIMARY);
        let target = Vec2::new(0.025, 0.0);
        assert!(world.insert_body(
            plate_body,
            BodySpec {
                kind: BodyKind::KinematicPosition,
                position: target,
                ..Default::default()
            },
            &[ColliderSpec::cuboid(
                ColliderId::new(plate_id, ColliderRole::PRIMARY, 0),
                0.025,
                1.0,
            )],
        ));
        let ball_id = PhysicsId::new(11);
        let ball_body = BodyId::new(ball_id, BodyRole::PRIMARY);
        let mut ball_col =
            ColliderSpec::ball(ColliderId::new(ball_id, ColliderRole::PRIMARY, 0), 0.25);
        ball_col.friction = 0.0;
        assert!(world.insert_body(
            ball_body,
            BodySpec {
                kind: BodyKind::Dynamic,
                position: Vec2::new(-0.5005, 0.0),
                linear_velocity: Vec2::new(15.0, 4.0),
                ccd_enabled: true,
                soft_ccd_prediction: 2.0,
                ..Default::default()
            },
            &[ball_col],
        ));
        assert!(world.set_next_kinematic_pose(plate_body, target - Vec2::X * 0.7, 0.0));
        world.step(dt);
        let impulse: f32 = world
            .contact_events()
            .iter()
            .map(|e| e.impulse_magnitude)
            .sum();
        let after = world.motion(ball_body).unwrap();
        assert!(
            impulse > 1.0 && after.linear_velocity.x < 0.0,
            "single-substep kinematic plate passed through soft-CCD ball: impulse={impulse} after={after:?}"
        );

        // 2. Dynamic body accelerated by an external force across the 0.5 mm
        //    margin into a fixed plate must retain its speculative contact.
        let mut forced = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            collect_events: true,
            ..Default::default()
        });
        let wall_id = PhysicsId::new(20);
        let wall_body = BodyId::new(wall_id, BodyRole::PRIMARY);
        assert!(forced.insert_body(
            wall_body,
            BodySpec {
                kind: BodyKind::Fixed,
                position: target,
                ..Default::default()
            },
            &[ColliderSpec::cuboid(
                ColliderId::new(wall_id, ColliderRole::PRIMARY, 0),
                0.025,
                1.0,
            )],
        ));
        let accel_id = PhysicsId::new(21);
        let accel_body = BodyId::new(accel_id, BodyRole::PRIMARY);
        let mut accel_col =
            ColliderSpec::ball(ColliderId::new(accel_id, ColliderRole::PRIMARY, 0), 0.25);
        accel_col.friction = 0.0;
        assert!(forced.insert_body(
            accel_body,
            BodySpec {
                kind: BodyKind::Dynamic,
                position: Vec2::new(-0.5005, 0.0),
                linear_velocity: Vec2::new(15.0, 4.0),
                ccd_enabled: true,
                soft_ccd_prediction: 2.0,
                ..Default::default()
            },
            &[accel_col],
        ));
        assert!(forced.apply_acceleration(accel_body, Vec2::new(18.0, 0.0), true));
        forced.step(dt);
        let forced_impulse: f32 = forced
            .contact_events()
            .iter()
            .map(|e| e.impulse_magnitude)
            .sum();
        assert!(
            forced_impulse > 0.0,
            "applied-acceleration collision was pruned: impulse={forced_impulse}"
        );
    }

    #[test]
    fn disabled_body_keeps_its_identity_but_leaves_the_simulation_until_enabled() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::new(0.0, -20.0),
            ..Default::default()
        });
        let body = insert_ball(&mut world, 1, Vec2::ZERO);
        let initial = world.motion(body).unwrap();
        assert!(world.set_body_enabled(body, false));
        world.step(1.0 / 60.0);
        assert_eq!(world.motion(body), Some(initial));
        assert!(world.current_cuboid_is_clear(
            Vec2::ZERO,
            0.0,
            Vec2::new(0.1, 0.1),
            CollisionGroups::ALL,
            &[]
        ));
        let mut checkpoint = world.clone();
        for world in [&mut world, &mut checkpoint] {
            assert!(world.set_body_enabled(body, true));
            world.step(1.0 / 60.0);
            assert!(world.motion(body).unwrap().position.y < 0.0);
            assert!(!world.current_cuboid_is_clear(
                Vec2::ZERO,
                0.0,
                Vec2::new(0.1, 0.1),
                CollisionGroups::ALL,
                &[]
            ));
            assert_eq!(world.identity_fault(), None);
        }
        assert_eq!(world.motion(body), checkpoint.motion(body));
    }

    #[test]
    fn the_length_unit_is_retunable_and_rejects_what_construction_would_reject() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            length_unit: 4.0,
            ..PhysicsWorldConfig::default()
        });
        assert_eq!(world.length_unit(), 4.0);
        assert!(world.set_length_unit(12.5));
        assert_eq!(world.length_unit(), 12.5);
        // The same values normalized_world_config would replace with a
        // fallback are refused here, and leave the live scale alone.
        for refused in [0.0, -3.0, f32::NAN, f32::INFINITY] {
            assert!(!world.set_length_unit(refused), "accepted {refused}");
            assert_eq!(world.length_unit(), 12.5);
        }
    }

    #[test]
    fn standalone_shape_centroid_uses_local_geometry_and_rejects_invalid_shapes() {
        let shape = ColliderShape::ConvexPolygon {
            vertices: vec![
                Vec2::new(2.0, 3.0),
                Vec2::new(4.0, 3.0),
                Vec2::new(4.0, 5.0),
                Vec2::new(2.0, 5.0),
            ],
        };
        assert_eq!(shape.local_center_of_mass(), Some(Vec2::new(3.0, 4.0)));
        assert_eq!(
            ColliderShape::Ball { radius: f32::NAN }.local_center_of_mass(),
            None
        );
        assert_eq!(
            ColliderShape::Polyline {
                vertices: vec![Vec2::ZERO, Vec2::X],
            }
            .local_center_of_mass(),
            None
        );
    }

    fn ball_ids(value: u64) -> (PhysicsId, BodyId, ColliderId) {
        let entity = PhysicsId::new(value);
        (
            entity,
            BodyId::new(entity, BALL_ROLE),
            ColliderId::new(entity, BALL_COLLIDER, 0),
        )
    }

    fn insert_ball(world: &mut PhysicsWorld, value: u64, position: Vec2) -> BodyId {
        let (_, body, collider) = ball_ids(value);
        assert!(world.insert_body(
            body,
            BodySpec {
                position,
                can_sleep: false,
                ..BodySpec::default()
            },
            &[ColliderSpec::ball(collider, 0.25)],
        ));
        body
    }

    #[test]
    fn gravity_scale_changes_acceleration_without_resetting_motion() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::new(0.0, -10.0),
            ..Default::default()
        });
        let body = insert_ball(&mut world, 1, Vec2::new(2.0, 3.0));
        world.set_velocity(body, Vec2::new(1.0, 2.0), 0.5, true);
        let before = world.motion(body).unwrap();
        assert!(!world.set_gravity_scale(body, f32::NAN, true));
        assert!(!world.set_gravity_scale(body, f32::INFINITY, true));
        assert!(!world.set_gravity_scale(ball_ids(9).1, 2.0, true));
        assert!(world.set_gravity_scale(body, 2.0, false));
        assert_eq!(world.motion(body), Some(before));
        world.step(1.0 / 60.0);
        let motion = world.motion(body).unwrap();
        assert!((motion.linear_velocity.y - (2.0 - 20.0 / 60.0)).abs() < 1e-5);
        assert_eq!(motion.linear_velocity.x, before.linear_velocity.x);
        assert_eq!(motion.angular_velocity, before.angular_velocity);
        assert_eq!((world.body_count(), world.collider_count()), (1, 1));
    }

    #[test]
    fn a_transferred_entity_moves_on_as_though_it_had_stayed() {
        let config = PhysicsWorldConfig {
            gravity: Vec2::new(0.0, -10.0),
            ..PhysicsWorldConfig::default()
        };
        let mut source = PhysicsWorld::new(config);
        let (entity, body, ball) = ball_ids(1);
        let mut block = ColliderSpec::cuboid(ColliderId::new(entity, BALL_COLLIDER, 1), 0.5, 0.25);
        block.density = 3.0;
        assert!(source.insert_body(
            body,
            BodySpec {
                position: Vec2::new(2.0, 3.0),
                angle: 0.3,
                linear_velocity: Vec2::new(1.0, 4.0),
                angular_velocity: -2.0,
                gravity_scale: 0.5,
                can_sleep: false,
                ..BodySpec::default()
            },
            &[ColliderSpec::ball(ball, 0.25), block],
        ));
        let other = insert_ball(&mut source, 2, Vec2::new(-50.0, 0.0));
        for _ in 0..5 {
            source.step(1.0 / 60.0);
        }
        // The same world left alone, to hold the moved entity against.
        let mut stayed = source.clone();
        let mut target = PhysicsWorld::new(config);
        let mass = source.body_mass(body);
        assert!(source.transfer_entity(entity, &mut target));
        assert!(!source.contains_entity(entity));
        assert!(source.motion(other).is_some());
        assert_eq!((source.body_count(), source.collider_count()), (1, 1));
        assert_eq!((target.body_count(), target.collider_count()), (1, 2));
        assert_eq!(target.entity_ids().collect::<Vec<_>>(), vec![entity]);
        assert_eq!(target.body_mass(body), mass);
        assert_eq!(target.motion(body), stayed.motion(body));
        for _ in 0..30 {
            target.step(1.0 / 60.0);
            stayed.step(1.0 / 60.0);
            assert_eq!(target.motion(body), stayed.motion(body));
        }

        // Each refusal leaves both worlds as they were.
        let mut quiet = PhysicsWorld::new(PhysicsWorldConfig {
            collect_events: false,
            ..config
        });
        assert!(
            !target.transfer_entity(entity, &mut quiet),
            "event collection"
        );
        assert!(
            !target.transfer_entity(entity, &mut stayed),
            "a taken identity"
        );
        assert!(
            !target.transfer_entity(other.entity, &mut stayed),
            "no such entity"
        );
        assert_eq!((target.body_count(), target.collider_count()), (1, 2));
        assert_eq!((quiet.entity_count(), stayed.entity_count()), (0, 2));
        let a = insert_ball(&mut source, 3, Vec2::ZERO);
        assert!(source.insert_raw_joint(
            JointId::new(a.entity, JointRole::PRIMARY),
            a,
            other,
            GenericJoint::default()
        ));
        for jointed in [a.entity, other.entity] {
            assert!(!source.transfer_entity(jointed, &mut target), "a joint");
        }
        assert_eq!((source.entity_count(), target.entity_count()), (2, 1));
    }

    #[test]
    fn stable_ids_hide_raw_handles_and_survive_dense_removal() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
        let first = insert_ball(&mut world, 1, Vec2::new(-1.0, 0.0));
        let second = insert_ball(&mut world, 2, Vec2::ZERO);
        let third = insert_ball(&mut world, 3, Vec2::new(1.0, 0.0));

        assert!(world.remove_entity(second.entity));
        assert_eq!(world.body_count(), 2);
        assert!(world.motion(first).is_some());
        assert!(world.motion(second).is_none());
        assert!(world.motion(third).is_some());
        assert_eq!(
            world.motions().map(|motion| motion.id).collect::<Vec<_>>(),
            vec![first, third]
        );
    }

    #[test]
    fn activity_counts_built_and_dropped_worlds() {
        let before = physics_activity();
        let world = PhysicsWorld::new(PhysicsWorldConfig::default());
        let clone = world.clone();
        assert_eq!(
            physics_activity(),
            PhysicsActivity {
                worlds: before.worlds + 1,
                ..before
            }
        );
        drop(world);
        drop(clone);
        assert_eq!(
            physics_activity(),
            PhysicsActivity {
                worlds: before.worlds + 1,
                dropped: before.dropped + 2,
                ..before
            }
        );
    }

    #[test]
    fn identities_stay_one_to_one_with_rapiers_objects_and_faults_are_named() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
        assert_eq!(world.identity_fault(), None, "an empty world");
        let first = insert_ball(&mut world, 1, Vec2::new(-1.0, 0.0));
        let second = insert_ball(&mut world, 2, Vec2::ZERO);
        let third = insert_ball(&mut world, 3, Vec2::new(1.0, 0.0));
        let joint = JointId::new(first.entity, JointRole::PRIMARY);
        assert!(world.insert_raw_joint(joint, first, third, GenericJoint::default()));
        let block = ColliderSpec::cuboid(ColliderId::new(third.entity, BALL_COLLIDER, 1), 0.5, 0.5);
        assert!(world.insert_collider(third, &block));
        assert_eq!(world.identity_fault(), None, "after insertion");
        assert_eq!(
            world.body_ids().collect::<Vec<_>>(),
            vec![first, second, third]
        );
        // Dense removal moves the last entries into the gaps.
        assert!(world.remove_entity(first.entity));
        assert_eq!(world.identity_fault(), None, "after removal");
        let mut target = PhysicsWorld::new(PhysicsWorldConfig::default());
        assert!(world.transfer_entity(third.entity, &mut target));
        assert_eq!(world.identity_fault(), None, "after a transfer out");
        assert_eq!(target.identity_fault(), None, "after a transfer in");

        let mut listed_twice = target.clone();
        let collider = ColliderId::new(third.entity, BALL_COLLIDER, 1);
        listed_twice
            .entities
            .get_mut(&third.entity)
            .expect("the moved entity")
            .colliders
            .push(collider);
        assert!(listed_twice.identity_fault().is_some(), "a duplicate");
        let mut unnamed = target.clone();
        unnamed
            .raw
            .colliders
            .insert(ColliderBuilder::ball(1.0).build());
        assert!(unnamed.identity_fault().is_some(), "an unnamed collider");
        let mut stale = target.clone();
        let handle = stale.body_handle(third).expect("the moved body");
        stale.raw.remove_body(handle);
        assert!(stale.identity_fault().is_some(), "a stale handle");
    }

    #[test]
    fn velocity_delta_binding_is_mass_independent() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
        let (_, light_body, light_collider_id) = ball_ids(1);
        let light_collider = ColliderSpec::ball(light_collider_id, 0.25);
        assert!(world.insert_body(light_body, BodySpec::default(), &[light_collider]));

        let (_, heavy_body, heavy_collider_id) = ball_ids(2);
        let mut heavy_collider = ColliderSpec::ball(heavy_collider_id, 0.25);
        heavy_collider.density = 20.0;
        assert!(world.insert_body(heavy_body, BodySpec::default(), &[heavy_collider]));

        let delta = Vec2::new(2.5, -3.0);
        assert!(world.apply_velocity_delta(light_body, delta, true));
        assert!(world.apply_velocity_delta(heavy_body, delta, true));

        assert_eq!(world.motion(light_body).unwrap().linear_velocity, delta);
        assert_eq!(world.motion(heavy_body).unwrap().linear_velocity, delta);
        assert!(!world.apply_velocity_delta(light_body, Vec2::new(f32::NAN, 0.0), true));
    }

    #[test]
    fn off_center_impulse_uses_mass_and_inertia_without_changing_pose() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
        let body = insert_ball(&mut world, 1, Vec2::new(2.0, 3.0));
        let mass = world.body_mass(body).unwrap();
        let before = world.motion(body).unwrap();
        let impulse = Vec2::new(mass * 2.0, 0.0);
        assert!(world.apply_impulse_at_point(body, impulse, before.position, true));
        assert_eq!(world.motion(body).unwrap().angular_velocity, 0.0);
        assert!(world.apply_impulse_at_point(body, impulse, before.position + Vec2::Y, true));
        let after = world.motion(body).unwrap();
        assert!((after.linear_velocity.x - 4.0).abs() < 1e-5);
        assert!(after.angular_velocity < -1.0);
        assert_eq!(after.position, before.position);
        assert_eq!(after.angle, before.angle);
        for (impulse, point) in [
            (Vec2::new(f32::NAN, 0.0), before.position),
            (Vec2::X, Vec2::new(0.0, f32::INFINITY)),
        ] {
            assert!(!world.apply_impulse_at_point(body, impulse, point, true));
            assert_eq!(world.motion(body).unwrap(), after);
        }
        assert!(!world.apply_impulse_at_point(
            BodyId::new(PhysicsId::new(99), BodyRole::PRIMARY),
            impulse,
            before.position,
            true,
        ));
    }

    #[test]
    fn point_velocity_accounts_for_offset_mass_and_rejects_invalid_queries() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
        let (entity, body, collider_id) = ball_ids(1);
        let mut collider = ColliderSpec::ball(collider_id, 1.0);
        collider.local_position = Vec2::new(2.0, 0.0);
        let origin = Vec2::new(10.0, 20.0);
        assert!(world.insert_body(
            body,
            BodySpec {
                position: origin,
                ..BodySpec::default()
            },
            &[collider]
        ));
        // Populate mass properties through the normal lifecycle, with no motion.
        world.step(1.0 / 60.0);
        assert!(world.set_velocity(body, Vec2::new(3.0, 4.0), 2.0, true));
        let before = world.motion(body).unwrap();
        assert_eq!(
            world.velocity_at_point(body, origin),
            Some(Vec2::new(3.0, 0.0))
        );
        assert_eq!(
            world.velocity_at_point(body, origin + Vec2::X * 2.0),
            Some(Vec2::new(3.0, 4.0))
        );
        assert_eq!(
            world.velocity_at_point(body, Vec2::new(f32::NAN, 0.0)),
            None
        );
        assert_eq!(
            world.motion(body),
            Some(before),
            "queries never change state"
        );
        world.remove_entity(entity);
        assert_eq!(world.velocity_at_point(body, origin), None);
    }

    #[test]
    fn pair_diagnostics_separate_same_body_candidates_from_real_contacts() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            ..Default::default()
        });
        let body = insert_ball(&mut world, 1, Vec2::ZERO);
        assert!(world.insert_collider(
            body,
            &ColliderSpec::ball(ColliderId::new(body.entity, BALL_COLLIDER, 1), 0.25)
        ));
        insert_ball(&mut world, 2, Vec2::new(0.2, 0.0));
        let metrics = world.step(1.0 / 60.0);
        let before = world.snapshot_bytes().unwrap();
        let pairs = world.pair_diagnostics();
        assert_eq!(pairs.same_body_candidates, 1);
        assert_eq!(pairs.other_candidates, 2);
        assert_eq!(pairs.active_contact_pairs, 2);
        assert_eq!(
            metrics.candidate_pairs,
            pairs.same_body_candidates + pairs.other_candidates
        );
        assert_eq!(metrics.contact_pairs, pairs.active_contact_pairs);
        assert_eq!(world.snapshot_bytes().unwrap(), before);
    }

    #[test]
    fn pair_diagnostics_accept_removed_colliders_before_the_next_step() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            ..Default::default()
        });
        let first = insert_ball(&mut world, 1, Vec2::ZERO);
        let second = insert_ball(&mut world, 2, Vec2::new(0.2, 0.0));
        world.step(1.0 / 60.0);
        assert_eq!(world.pair_diagnostics().active_contact_pairs, 1);
        assert!(world.remove_entity(second.entity));
        let before = world.snapshot_bytes().unwrap();
        let pairs = world.pair_diagnostics();
        assert_eq!(pairs.removed_collider_candidates, 1);
        assert_eq!(pairs.active_contact_pairs, 0);
        assert_eq!(pairs.same_body_candidates + pairs.other_candidates, 0);
        assert_eq!(world.snapshot_bytes().unwrap(), before);
        assert!(world.motion(first).is_some());
        world.step(1.0 / 60.0);
        assert_eq!(world.pair_diagnostics().removed_collider_candidates, 0);
    }

    #[test]
    fn contacts_are_reported_in_stable_collider_order() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            ..PhysicsWorldConfig::default()
        });
        insert_ball(&mut world, 9, Vec2::new(0.0, 0.0));
        insert_ball(&mut world, 2, Vec2::new(0.2, 0.0));

        let metrics = world.step(1.0 / 60.0);
        assert!(metrics.contact_pairs >= 1);
        let event = world.contact_events().first().unwrap();
        assert!(event.collider_a < event.collider_b);
        assert_eq!(event.collider_a.entity, PhysicsId::new(2));
        assert_eq!(event.collider_b.entity, PhysicsId::new(9));
        assert!(
            event
                .minimum_separation
                .is_some_and(|distance| distance <= 0.0)
        );
    }

    #[test]
    fn transient_ccd_impacts_are_reported_after_the_pair_separates() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            max_ccd_substeps: 4,
            ..PhysicsWorldConfig::default()
        });
        let (_, moving_body, moving_collider_id) = ball_ids(10);
        let mut moving_collider = ColliderSpec::ball(moving_collider_id, 0.25);
        moving_collider.friction = 0.0;
        moving_collider.restitution = 1.0;
        assert!(world.insert_body(
            moving_body,
            BodySpec {
                position: Vec2::new(-1.0, 0.0),
                linear_velocity: Vec2::new(100.0, 0.0),
                can_sleep: false,
                ccd_enabled: true,
                ..BodySpec::default()
            },
            &[moving_collider],
        ));

        let (_, fixed_body, fixed_collider_id) = ball_ids(20);
        let mut fixed_collider = ColliderSpec::ball(fixed_collider_id, 0.25);
        fixed_collider.friction = 0.0;
        fixed_collider.restitution = 1.0;
        assert!(world.insert_body(
            fixed_body,
            BodySpec {
                kind: BodyKind::Fixed,
                ..BodySpec::default()
            },
            &[fixed_collider],
        ));

        let mut transient_event = None;
        for _ in 0..4 {
            let metrics = world.step(1.0 / 60.0);
            if metrics.contact_pairs == 0 {
                transient_event = world.contact_events().first().copied();
                if transient_event.is_some() {
                    break;
                }
            }
        }

        let event = transient_event.expect("a resolving CCD impact should survive pair separation");
        assert_eq!(world.contact_events().len(), 1);
        assert_eq!(event.collider_a, moving_collider_id);
        assert_eq!(event.collider_b, fixed_collider_id);
        assert!(event.impulse_magnitude > 0.0);
        assert!(event.minimum_separation.is_some_and(f32::is_finite));
        assert!(world.motion(moving_body).unwrap().linear_velocity.x < 0.0);

        let cloned = world.clone();
        cloning::assert_same(&cloned, &cloning::snapshot_clone(&world));
        assert!(cloned.contact_events().is_empty());
        assert_eq!(world.contact_events(), &[event]);
    }

    #[test]
    fn sensors_report_stable_intersections_without_solver_contacts() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
        let sensor_entity = PhysicsId::new(8);
        let sensor_body = BodyId::new(sensor_entity, BodyRole::new(2));
        let sensor_id = ColliderId::new(sensor_entity, ColliderRole::new(2), 0);
        let mut sensor = ColliderSpec::ball(sensor_id, 0.5);
        sensor.sensor = true;
        assert!(world.insert_body(
            sensor_body,
            BodySpec {
                kind: BodyKind::Fixed,
                ..BodySpec::default()
            },
            &[sensor],
        ));
        insert_ball(&mut world, 3, Vec2::new(0.25, 0.0));

        let metrics = world.step(1.0 / 60.0);

        assert_eq!(metrics.contact_pairs, 0);
        assert!(world.contact_events().is_empty());
        assert_eq!(world.sensor_intersections().len(), 1);
        let intersection = world.sensor_intersections()[0];
        assert!(intersection.collider_a < intersection.collider_b);
        assert!([intersection.collider_a, intersection.collider_b].contains(&sensor_id));
    }

    #[test]
    fn proposed_collider_sweep_preserves_state_and_respects_rotation_and_sensors() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
        let (entity, body, capsule) = ball_ids(1);
        assert!(world.insert_body(
            body,
            BodySpec {
                kind: BodyKind::Fixed,
                position: Vec2::new(-4.0, 0.0),
                ..Default::default()
            },
            &[ColliderSpec::capsule(capsule, 0.6, 0.3)]
        ));
        let (_, wall, wall_collider) = ball_ids(2);
        assert!(world.insert_body(
            wall,
            BodySpec {
                kind: BodyKind::Fixed,
                ..Default::default()
            },
            &[ColliderSpec::cuboid(wall_collider, 0.2, 4.0)]
        ));
        let (_, sensor_body, sensor_id) = ball_ids(3);
        let mut sensor = ColliderSpec::cuboid(sensor_id, 0.2, 4.0);
        sensor.sensor = true;
        assert!(world.insert_body(
            sensor_body,
            BodySpec {
                kind: BodyKind::Fixed,
                position: Vec2::new(-1.0, 0.0),
                ..Default::default()
            },
            &[sensor]
        ));
        world.step(1.0 / 60.0);
        let before = world.snapshot_bytes().unwrap();
        let probe = |angle| {
            world
                .collider_translation_clearance_at(
                    capsule,
                    Vec2::new(-2.0, 0.0),
                    angle,
                    Vec2::X,
                    3.0,
                )
                .unwrap()
        };
        assert!((probe(0.0) - 1.5).abs() < 0.001);
        assert!((probe(std::f32::consts::FRAC_PI_2) - 0.9).abs() < 0.001);
        assert_eq!(
            world.collider_translation_clearance(capsule, Vec2::X, 1.0),
            Some(1.0)
        );
        assert_eq!(
            world.collider_translation_clearance_at(
                capsule,
                Vec2::new(-2.0, 0.0),
                0.0,
                -Vec2::X,
                3.0,
            ),
            Some(3.0),
            "the retained actor does not block its proposed pose"
        );
        assert!(
            world
                .collider_translation_clearance_at(
                    capsule,
                    Vec2::new(f32::NAN, 0.0),
                    0.0,
                    Vec2::X,
                    1.0,
                )
                .is_none()
        );
        assert_eq!(world.snapshot_bytes().unwrap(), before);
        world.remove_entity(entity);
        assert!(
            world
                .collider_translation_clearance_at(capsule, Vec2::ZERO, 0.0, Vec2::X, 1.0,)
                .is_none()
        );
    }

    #[test]
    fn capsule_clearance_respects_solids_groups_rotation_and_invalid_input() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
        let (_, body, collider) = ball_ids(10);
        let mut shape = ColliderSpec::ball(collider, 1.0);
        shape.collision_groups = CollisionGroups::new(1, 2);
        assert!(world.insert_body(
            body,
            BodySpec {
                kind: BodyKind::Fixed,
                ..BodySpec::default()
            },
            &[shape]
        ));
        world.step(1.0 / 60.0);
        let groups = CollisionGroups::new(2, 1);
        assert!(!world.capsule_is_clear(Vec2::new(0.0, 1.5), 0.0, 0.6, 0.3, groups));
        assert!(world.capsule_is_clear(
            Vec2::new(0.0, 1.5),
            std::f32::consts::FRAC_PI_2,
            0.6,
            0.3,
            groups
        ));
        assert!(world.capsule_is_clear(Vec2::ZERO, 0.0, 0.6, 0.3, CollisionGroups::NONE));
        assert!(!world.capsule_is_clear(Vec2::ZERO, f32::NAN, 0.6, 0.3, groups));
        assert!(!world.capsule_is_clear(Vec2::ZERO, 0.0, 0.6, -0.3, groups));
        world.remove_entity(body.entity);
        let mut sensor = ColliderSpec::ball(collider, 4.0);
        sensor.sensor = true;
        assert!(world.insert_body(
            body,
            BodySpec {
                kind: BodyKind::Fixed,
                ..BodySpec::default()
            },
            &[sensor]
        ));
        world.step(1.0 / 60.0);
        assert!(world.capsule_is_clear(Vec2::ZERO, 0.0, 0.6, 0.3, CollisionGroups::ALL));
    }

    #[test]
    fn route_clearance_excludes_only_the_requested_actor() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
        insert_ball(&mut world, 4, Vec2::ZERO);
        insert_ball(&mut world, 7, Vec2::new(4.0, 0.0));
        world.step(1.0 / 60.0);
        let clear = |position, excluded| {
            world.capsule_is_clear_except(position, 0.0, 0.6, 0.3, CollisionGroups::ALL, excluded)
        };
        assert!(!clear(Vec2::ZERO, None));
        assert!(clear(Vec2::ZERO, Some(PhysicsId::new(4))));
        assert!(!clear(Vec2::ZERO, Some(PhysicsId::new(7))));
        assert!(!clear(Vec2::new(4.0, 0.0), Some(PhysicsId::new(4))));
        assert!(clear(Vec2::new(4.0, 0.0), Some(PhysicsId::new(7))));
    }

    #[test]
    fn proposed_assembly_capsule_checks_match_inserted_rotated_geometry() {
        let id = PhysicsId::new(900);
        let mut hull = ColliderSpec::convex_polygon(
            ColliderId::new(id, ColliderRole::PRIMARY, 0),
            vec![
                Vec2::new(-2.0, -1.0),
                Vec2::new(2.0, -1.0),
                Vec2::new(0.0, 3.0),
            ],
        );
        hull.local_angle = 0.2;
        let mut foot = ColliderSpec::ball(ColliderId::new(id, ColliderRole::PRIMARY, 1), 0.4);
        foot.local_position = Vec2::new(1.5, -1.5);
        let colliders = [hull, foot];
        let clear = PhysicsWorld::capsule_assembly_clearance_test(
            &colliders,
            0.6,
            0.3,
            CollisionGroups::ALL,
        );
        let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
        let position = Vec2::new(12.0, -5.0);
        let angle = 0.7;
        assert!(world.insert_body(
            BodyId::new(id, BodyRole::PRIMARY),
            BodySpec {
                kind: BodyKind::Fixed,
                position,
                angle,
                ..Default::default()
            },
            &colliders
        ));
        world.step(1.0 / 60.0);
        let before = world.snapshot_bytes().unwrap();
        for x in -5..=5 {
            for y in -4..=5 {
                let point = position + Vec2::new(x as f32, y as f32) * 0.7;
                for axis in [0.0, 1.2] {
                    assert_eq!(
                        clear(point, axis, position, angle),
                        world.capsule_is_clear(point, axis, 0.6, 0.3, CollisionGroups::ALL)
                    );
                }
            }
        }
        assert_eq!(world.snapshot_bytes().unwrap(), before);
        assert!(!clear(position, f32::NAN, position, angle));
        let invalid = PhysicsWorld::capsule_assembly_clearance_test(
            &colliders,
            0.6,
            -1.0,
            CollisionGroups::ALL,
        );
        assert!(!invalid(Vec2::ZERO, 0.0, position, angle));
    }

    #[test]
    fn ray_cast_returns_engine_id_and_honors_entity_exclusion() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
        let near = insert_ball(&mut world, 4, Vec2::new(2.0, 0.0));
        let far = insert_ball(&mut world, 7, Vec2::new(4.0, 0.0));
        world.step(1.0 / 60.0);

        let first = world
            .cast_ray(
                Vec2::ZERO,
                Vec2::X,
                RayCastOptions {
                    max_distance: 10.0,
                    ..RayCastOptions::default()
                },
            )
            .unwrap();
        assert_eq!(first.collider.entity, near.entity);

        let second = world
            .cast_ray(
                Vec2::ZERO,
                Vec2::X,
                RayCastOptions {
                    max_distance: 10.0,
                    exclude_entity: Some(near.entity),
                    ..RayCastOptions::default()
                },
            )
            .unwrap();
        assert_eq!(second.collider.entity, far.entity);
        assert!(second.distance > first.distance);
    }

    #[test]
    fn snapshot_restores_authoritative_motion_and_mappings() {
        let mut original = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::new(0.0, -1.0),
            ..PhysicsWorldConfig::default()
        });
        let body = insert_ball(&mut original, 1, Vec2::new(0.0, 2.0));
        for _ in 0..10 {
            original.step(1.0 / 60.0);
        }

        let bytes = original.snapshot_bytes().unwrap();
        let mut restored = PhysicsWorld::from_snapshot_bytes(&bytes).unwrap();
        assert_eq!(original.motion(body), restored.motion(body));

        for _ in 0..10 {
            original.step(1.0 / 60.0);
            restored.step(1.0 / 60.0);
        }
        assert_eq!(original.motion(body), restored.motion(body));
    }

    #[test]
    fn kinematic_target_pushes_a_dynamic_body() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
        let kinematic_entity = PhysicsId::new(1);
        let kinematic = BodyId::new(kinematic_entity, BALL_ROLE);
        let collider = ColliderId::new(kinematic_entity, BALL_COLLIDER, 0);
        assert!(world.insert_body(
            kinematic,
            BodySpec {
                kind: BodyKind::KinematicPosition,
                position: Vec2::new(-0.5, 0.0),
                can_sleep: false,
                ..BodySpec::default()
            },
            &[ColliderSpec::ball(collider, 0.25)],
        ));
        let dynamic = insert_ball(&mut world, 2, Vec2::new(0.0, 0.0));

        assert!(world.set_next_kinematic_pose(kinematic, Vec2::new(0.25, 0.0), 0.0));
        world.step(1.0 / 60.0);

        assert!(world.motion(dynamic).unwrap().linear_velocity.x > 0.0);
    }

    #[test]
    fn a_cuboid_reshaped_in_place_keeps_its_handle_and_takes_its_new_extent() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
        let (entity, body, collider) = ball_ids(1);
        assert!(world.insert_body(
            body,
            BodySpec {
                kind: BodyKind::KinematicPosition,
                ..BodySpec::default()
            },
            &[ColliderSpec::cuboid(collider, 1.0, 1.0)],
        ));
        world.step(1.0 / 60.0);
        let handle = world.collider_handle(collider).unwrap();
        let ray = |world: &PhysicsWorld| {
            world
                .cast_ray(
                    Vec2::new(3.0, 0.0),
                    Vec2::new(-1.0, 0.0),
                    RayCastOptions {
                        max_distance: 10.0,
                        solid: true,
                        include_sensors: false,
                        collision_groups: CollisionGroups::ALL,
                        exclude_entity: None,
                    },
                )
                .map(|hit| hit.point)
        };
        assert_eq!(ray(&world), Some(Vec2::new(1.0, 0.0)));

        // Half as wide, a quarter as tall, and raised off the body's centre.
        assert!(world.set_cuboid(collider, Vec2::new(0.5, 0.25), Vec2::new(0.0, 0.5)));
        assert_eq!(world.collider_handle(collider), Some(handle));
        assert_eq!(
            world.body_solid_bounds(body),
            Some((Vec2::new(-0.5, 0.25), Vec2::new(0.5, 0.75)))
        );
        // The ray along the old centre line misses it once the broad phase
        // has taken the new shape in.
        world.step(1.0 / 60.0);
        assert_eq!(ray(&world), None);

        // A ball is not reshaped, and neither is a cuboid to nothing.
        let (_, ball, round) = ball_ids(2);
        assert!(world.insert_body(ball, BodySpec::default(), &[ColliderSpec::ball(round, 0.5)]));
        assert!(!world.set_cuboid(round, Vec2::new(1.0, 1.0), Vec2::ZERO));
        assert!(!world.set_cuboid(collider, Vec2::new(0.0, 1.0), Vec2::ZERO));
        assert!(!world.set_cuboid(collider, Vec2::new(1.0, f32::NAN), Vec2::ZERO));
        assert!(!world.set_cuboid(
            ColliderId::new(PhysicsId::new(9), BALL_COLLIDER, 0),
            Vec2::new(1.0, 1.0),
            Vec2::ZERO
        ));
        assert_eq!(
            world.body_solid_bounds(body),
            Some((Vec2::new(-0.5, 0.25), Vec2::new(0.5, 0.75)))
        );
        assert!(world.contains_entity(entity));
    }

    #[test]
    fn joint_ids_name_every_joint_and_go_with_either_end() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
        let anchor = insert_ball(&mut world, 1, Vec2::ZERO);
        let bob = insert_ball(&mut world, 2, Vec2::new(0.0, -2.0));
        assert_eq!(world.joint_ids().count(), 0);
        let joint = JointId::new(bob.entity, JointRole::PRIMARY);
        assert!(world.insert_tether(
            joint,
            TetherSpec {
                anchor_body: anchor,
                anchor: Vec2::ZERO,
                body: bob,
                attachment: Vec2::ZERO,
                length: 2.0,
            },
        ));
        assert_eq!(world.joint_ids().collect::<Vec<_>>(), vec![joint]);
        // Removing the anchor's entity takes the joint with it, as removing
        // the bob's would.
        assert!(world.remove_entity(anchor.entity));
        assert_eq!(world.joint_ids().count(), 0);
        assert!(!world.contains_joint(joint));
        assert!(world.contains_body(bob));
    }

    #[test]
    fn solid_bounds_combine_parts_use_current_pose_and_exclude_sensors() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
        let (entity, body, first) = ball_ids(1);
        let mut left = ColliderSpec::cuboid(first, 2.0, 1.0);
        left.local_position = Vec2::new(-3.0, 0.0);
        let mut right = ColliderSpec::cuboid(ColliderId::new(entity, BALL_COLLIDER, 1), 1.0, 2.0);
        right.local_position = Vec2::new(3.0, 0.0);
        let mut sensor = ColliderSpec::ball(ColliderId::new(entity, BALL_COLLIDER, 2), 100.0);
        sensor.sensor = true;
        assert!(world.insert_body(body, BodySpec::default(), &[left, right, sensor]));
        assert_eq!(
            world.body_solid_bounds(body),
            Some((Vec2::new(-5.0, -2.0), Vec2::new(4.0, 2.0)))
        );
        world.set_pose(
            body,
            Vec2::new(10.0, 20.0),
            std::f32::consts::FRAC_PI_2,
            true,
        );
        let before = world.snapshot_bytes().unwrap();
        let (min, max) = world.body_solid_bounds(body).unwrap();
        assert!(min.distance_to(Vec2::new(8.0, 15.0)) < 1e-4);
        assert!(max.distance_to(Vec2::new(12.0, 24.0)) < 1e-4);
        assert_eq!(world.snapshot_bytes().unwrap(), before);
        world.remove_entity(entity);
        assert_eq!(world.body_solid_bounds(body), None);
    }

    #[test]
    fn sensor_only_body_has_no_solid_bounds() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
        let (_, body, collider) = ball_ids(1);
        let mut sensor = ColliderSpec::ball(collider, 1.0);
        sensor.sensor = true;
        assert!(world.insert_body(body, BodySpec::default(), &[sensor]));
        assert_eq!(world.body_solid_bounds(body), None);
    }

    #[test]
    fn surface_contact_anchor_stays_on_the_support_after_integration() {
        for reverse in [false, true] {
            let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
            let (_, floor, floor_collider) = ball_ids(if reverse { 2 } else { 1 });
            let (_, actor, actor_collider) = ball_ids(if reverse { 1 } else { 2 });
            let insert_floor = |world: &mut PhysicsWorld| {
                world.insert_body(
                    floor,
                    BodySpec {
                        kind: BodyKind::KinematicPosition,
                        ..Default::default()
                    },
                    &[ColliderSpec::cuboid(floor_collider, 5.0, 0.5)],
                )
            };
            let insert_actor = |world: &mut PhysicsWorld| {
                world.insert_body(
                    actor,
                    BodySpec {
                        position: Vec2::new(0.0, 0.98),
                        ..Default::default()
                    },
                    &[ColliderSpec::ball(actor_collider, 0.5)],
                )
            };
            if reverse {
                assert!(insert_actor(&mut world));
                assert!(insert_floor(&mut world));
            } else {
                assert!(insert_floor(&mut world));
                assert!(insert_actor(&mut world));
            }
            world.set_next_kinematic_pose(floor, Vec2::new(0.2, 0.3), 0.03);
            world.step(1.0 / 60.0);
            let before = world.snapshot_bytes().unwrap();
            let contact = world.surface_contacts(actor_collider).next().unwrap();
            let budget = std::cell::Cell::new(0);
            assert!(
                world
                    .surface_contacts_bounded(actor_collider, &budget)
                    .next()
                    .is_none()
            );
            // A pair and manifold exhaust two units before a contact is visited.
            budget.set(2);
            assert!(
                world
                    .surface_contacts_bounded(actor_collider, &budget)
                    .next()
                    .is_none()
            );
            assert_eq!(budget.get(), 0);
            budget.set(128);
            let bounded = world
                .surface_contacts_bounded(actor_collider, &budget)
                .next()
                .unwrap();
            assert_eq!(bounded, contact);
            assert!(budget.get() < 128);
            assert_eq!(contact.collider, floor_collider);
            assert!((contact.local_surface.position.y - 0.5).abs() < 1e-5);
            assert!(contact.local_surface.normal.distance_to(Vec2::Y) < 1e-5);
            let motion = world.motion(floor).unwrap();
            let current =
                motion.position + contact.local_surface.position.rotate_radians(motion.angle);
            assert!(current.distance_to(contact.position) > 0.1);
            assert!(contact.impulses_enabled);
            assert_eq!(world.snapshot_bytes().unwrap(), before);
        }
    }

    #[test]
    fn surface_contacts_distinguish_solver_disabled_colliders() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            ..PhysicsWorldConfig::default()
        });
        let actor = BodyId::new(PhysicsId::new(1), BodyRole::PRIMARY);
        let actor_col = ColliderId::new(PhysicsId::new(1), ColliderRole::PRIMARY, 0);
        assert!(world.insert_body(
            actor,
            BodySpec {
                kind: BodyKind::Dynamic,
                position: Vec2::ZERO,
                ..BodySpec::default()
            },
            &[ColliderSpec::ball(actor_col, 1.0)],
        ));
        let solid = BodyId::new(PhysicsId::new(2), BodyRole::PRIMARY);
        let solid_col = ColliderId::new(PhysicsId::new(2), ColliderRole::PRIMARY, 0);
        assert!(world.insert_body(
            solid,
            BodySpec {
                kind: BodyKind::Fixed,
                position: Vec2::new(-1.4, 0.0),
                ..BodySpec::default()
            },
            &[ColliderSpec::cuboid(solid_col, 0.5, 2.0)],
        ));
        let nonphysical = BodyId::new(PhysicsId::new(3), BodyRole::PRIMARY);
        let nonphysical_col = ColliderId::new(PhysicsId::new(3), ColliderRole::PRIMARY, 0);
        let mut ghost = ColliderSpec::cuboid(nonphysical_col, 0.5, 2.0);
        ghost.solver_groups = CollisionGroups::NONE;
        assert!(world.insert_body(
            nonphysical,
            BodySpec {
                kind: BodyKind::Fixed,
                position: Vec2::new(1.4, 0.0),
                ..BodySpec::default()
            },
            &[ghost],
        ));
        world.step(1.0 / 60.0);
        let contacts: Vec<_> = world.surface_contacts(actor_col).collect();
        let solid_contact = contacts
            .iter()
            .find(|c| c.collider == solid_col)
            .expect("solid collider should report contact");
        let ghost_contact = contacts
            .iter()
            .find(|c| c.collider == nonphysical_col)
            .expect("solver-disabled collider still reports contact-only pair");
        assert!(solid_contact.impulses_enabled);
        assert!(!ghost_contact.impulses_enabled);
    }

    #[test]
    fn set_collider_mass_properties_updates_live_mass_inertia_and_dynamics() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            ..PhysicsWorldConfig::default()
        });
        let body = BodyId::new(PhysicsId::new(1), BodyRole::PRIMARY);
        let collider = ColliderId::new(PhysicsId::new(1), ColliderRole::PRIMARY, 0);
        let mut spec = ColliderSpec::cuboid(collider, 0.25, 0.08);
        spec.mass_properties = Some(ColliderMassProperties {
            center: Vec2::ZERO,
            mass: 0.04,
            inertia: 0.002,
        });
        assert!(world.insert_body(
            body,
            BodySpec {
                kind: BodyKind::Dynamic,
                linear_velocity: Vec2::new(3.0, -1.5),
                angular_velocity: 0.5,
                ..BodySpec::default()
            },
            &[spec],
        ));
        assert!((world.body_mass(body).unwrap() - 0.04).abs() < 1e-6);
        assert!((world.dynamic_body_inertia(body).unwrap() - 0.002).abs() < 1e-6);

        // Invalid values and missing colliders are rejected without changing state.
        for bad in [
            ColliderMassProperties {
                center: Vec2::ZERO,
                mass: 0.0,
                inertia: 0.001,
            },
            ColliderMassProperties {
                center: Vec2::ZERO,
                mass: -0.01,
                inertia: 0.001,
            },
            ColliderMassProperties {
                center: Vec2::ZERO,
                mass: f32::NAN,
                inertia: 0.001,
            },
            ColliderMassProperties {
                center: Vec2::ZERO,
                mass: 0.02,
                inertia: 0.0,
            },
            ColliderMassProperties {
                center: Vec2::new(f32::INFINITY, 0.0),
                mass: 0.02,
                inertia: 0.001,
            },
        ] {
            assert!(!world.set_collider_mass_properties(collider, bad));
        }
        assert!(!world.set_collider_mass_properties(
            ColliderId::new(PhysicsId::new(999), ColliderRole::PRIMARY, 0),
            ColliderMassProperties {
                center: Vec2::ZERO,
                mass: 0.02,
                inertia: 0.001,
            },
        ));
        assert!((world.body_mass(body).unwrap() - 0.04).abs() < 1e-6);
        assert!((world.dynamic_body_inertia(body).unwrap() - 0.002).abs() < 1e-6);

        // Measure one step under constant force & torque at 0.04 t.
        let dt = 1.0 / 60.0;
        let before_heavy = world.motion(body).unwrap();
        assert!(world.apply_force(body, Vec2::new(0.4, 0.0), true));
        assert!(world.apply_torque(body, 0.02, true));
        world.step(dt);
        world.clear_body_forces(body);
        let after_heavy = world.motion(body).unwrap();
        let dv_heavy = after_heavy.linear_velocity.x - before_heavy.linear_velocity.x;
        let dw_heavy = after_heavy.angular_velocity - before_heavy.angular_velocity;

        // Halve mass and inertia live: velocity must be preserved immediately,
        // and the same force & torque on the next step must double acceleration.
        assert!(world.set_collider_mass_properties(
            collider,
            ColliderMassProperties {
                center: Vec2::ZERO,
                mass: 0.02,
                inertia: 0.001,
            },
        ));
        assert!((world.body_mass(body).unwrap() - 0.02).abs() < 1e-6);
        assert!((world.dynamic_body_inertia(body).unwrap() - 0.001).abs() < 1e-6);
        let after_update = world.motion(body).unwrap();
        assert_eq!(after_update.linear_velocity, after_heavy.linear_velocity);
        assert_eq!(after_update.angular_velocity, after_heavy.angular_velocity);

        assert!(world.apply_force(body, Vec2::new(0.4, 0.0), true));
        assert!(world.apply_torque(body, 0.02, true));
        world.step(dt);
        world.clear_body_forces(body);
        let after_light = world.motion(body).unwrap();
        let dv_light = after_light.linear_velocity.x - after_update.linear_velocity.x;
        let dw_light = after_light.angular_velocity - after_update.angular_velocity;
        assert!(
            (dv_light - 2.0 * dv_heavy).abs() < 1e-4,
            "expected doubled linear dv: heavy={dv_heavy}, light={dv_light}"
        );
        assert!(
            (dw_light - 2.0 * dw_heavy).abs() < 1e-4,
            "expected doubled angular dw: heavy={dw_heavy}, light={dw_light}"
        );
    }
}
