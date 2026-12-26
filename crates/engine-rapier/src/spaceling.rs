//! Contact-based arcade character mechanics. No terrain or gravity ownership.

use crate::navigation::NavigationSample;
use engine_core::Vec2;

use crate::world::{
    BodyId, BodyMotion, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec,
    CollisionGroups, JointId, PhysicsId, PhysicsWorld, SurfaceContact,
};

pub mod clearance;
pub mod fetch;
pub mod grip;
pub mod jetpack;
pub mod joinery;
mod recovery;
pub mod shelter;
pub mod swimming;

/// The spaceling's capsule radius, m. The spaceling is Spacewars' pilot,
/// 0.9 m tall, and every scenario takes it at this size.
pub const RADIUS: f32 = 0.15;
/// Half the length of the capsule's straight segment, m.
pub const HALF_SEGMENT: f32 = 0.3;

const AIR_BALANCE_STRENGTH: f32 = 0.15;
const BALANCE_CONTACT_FADE_SECONDS: f32 = 0.15;
/// Factor applied once to outward jump velocity when Jump is released while
/// ascending from an unboosted ground jump. Halving outward speed quarters the
/// remaining rise (~31% height on a 1-tick tap, smooth monotonic control up to
/// full 1.78 m height when held to apex).
pub const JUMP_CUT_VELOCITY_SCALE: f32 = 0.5;
/// Seconds to refill the shared jump and jetpack reserve while standing still.
pub const ENERGY_RECHARGE_SECONDS: f32 = jetpack::RECHARGE_SECONDS;
/// At full walking speed the suit recovers 60% of the standing rate
/// (0.15 per second). Half speed recovers 0.20 per second.
const WALK_REGEN_FRACTION: f32 = 0.60;
/// Energy consumed on a ground jump launch.
pub const JUMP_TAKEOFF_ENERGY: f32 = 0.12;
/// Additional energy drained per second while holding Jump through unboosted
/// ascent (~0.08 across a full 0.44 s rise, ~0.20 total per full jump so short
/// hops save ~40% energy and ~5 full jumps drain a full tank).
pub const JUMP_HOLD_ENERGY_PER_SECOND: f32 = 0.18;
/// Minimum energy required for a full-strength jump; below this, launch speed
/// scales smoothly down to `JUMP_EXHAUSTED_VELOCITY_SCALE`.
pub const JUMP_FULL_ENERGY: f32 = 0.20;
/// Launch velocity multiplier when jumping at zero energy (`0.65^2 ≈ 42%` height).
pub const JUMP_EXHAUSTED_VELOCITY_SCALE: f32 = 0.65;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpacelingSpec {
    pub collision_groups: CollisionGroups,
    pub radius: f32,
    pub half_segment: f32,
    pub walk_speed: f32,
    pub ground_acceleration: f32,
    pub air_acceleration: f32,
    pub jump_speed: f32,
    /// Minimum dot product of support normal and gravity-relative up.
    pub min_support_alignment: f32,
    pub max_angular_speed: f32,
    pub angular_acceleration: f32,
    pub balance: SpacelingBalanceSpec,
}

/// Arcade thresholds, independent of terrain identity and controller source.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpacelingBalanceSpec {
    /// Unexpected linear velocity change between controller ticks, in units/s.
    pub knockdown_velocity_change: f32,
    /// Angular speed relative to support (world-frame when airborne), in rad/s.
    pub knockdown_angular_speed: f32,
    pub settle_speed: f32,
    pub settle_angular_speed: f32,
    pub settle_seconds: f32,
    pub recovery_seconds: f32,
    /// Brief gaps during physical self-righting do not restart the whole attempt.
    pub support_grace_seconds: f32,
}

impl Default for SpacelingBalanceSpec {
    fn default() -> Self {
        Self {
            knockdown_velocity_change: 12.0,
            // A spin that moves the capsule's ends at 7.2 m/s.
            knockdown_angular_speed: 16.0,
            settle_speed: 2.0,
            settle_angular_speed: 2.0,
            settle_seconds: 0.25,
            recovery_seconds: 0.8,
            support_grace_seconds: 0.1,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SpacelingBalance {
    #[default]
    Balanced,
    KnockedDown,
    Recovering,
}

/// Outcome of the most recent explicit get-up request, for player feedback and
/// diagnostics. Ordinary jumps do not change this result or the attempt count.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum SpacelingGetUpResult {
    #[default]
    NotRequested,
    Started,
    Succeeded,
    NoGravity,
    NoSupport,
    Unsettled,
    Blocked,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpacelingDisturbance {
    pub velocity_change: f32,
    pub angular_speed: f32,
}

impl Default for SpacelingSpec {
    fn default() -> Self {
        Self {
            collision_groups: CollisionGroups::ALL,
            radius: RADIUS,
            half_segment: HALF_SEGMENT,
            walk_speed: 5.0,
            ground_acceleration: 32.0,
            air_acceleration: 7.0,
            jump_speed: 8.0,
            min_support_alignment: 0.65,
            max_angular_speed: 10.0,
            // Enough to keep its feet against ordinary contacts across the
            // playable range of surface gravity.
            angular_acceleration: 240.0,
            balance: SpacelingBalanceSpec::default(),
        }
    }
}

impl SpacelingSpec {
    pub fn half_height(self) -> f32 {
        self.radius + self.half_segment
    }

    fn valid(self) -> bool {
        [
            self.radius,
            self.half_segment,
            self.walk_speed,
            self.ground_acceleration,
            self.air_acceleration,
            self.jump_speed,
            self.max_angular_speed,
            self.angular_acceleration,
            self.balance.knockdown_velocity_change,
            self.balance.knockdown_angular_speed,
            self.balance.settle_speed,
            self.balance.settle_angular_speed,
            self.balance.settle_seconds,
            self.balance.recovery_seconds,
            self.balance.support_grace_seconds,
        ]
        .into_iter()
        .all(|value| value.is_finite() && value > 0.0)
            && self.min_support_alignment.is_finite()
            && self.min_support_alignment > 0.0
            && self.min_support_alignment <= 1.0
            && self.balance.knockdown_angular_speed > self.max_angular_speed
            && self.balance.settle_angular_speed < self.balance.knockdown_angular_speed
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SpacelingControl {
    pub walk: f32,
    pub jump_held: bool,
}

/// Turn an empty-handed suit with the walk input. A grip keeps its own
/// side so the pilot can walk backward without turning away from the load.
pub fn turn_with_walk(facing: &mut f32, walk: f32) {
    if walk.abs() > 0.01 {
        *facing = walk.signum();
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpacelingSnapshot {
    pub motion: BodyMotion,
    pub up: Vec2,
    pub support: Option<SurfaceContact>,
    pub relative_speed: f32,
    pub contacts: usize,
    pub jumps: u64,
    /// Remaining regenerating organism energy in `[0.0, 1.0]`. Shared across
    /// jumping and jetpack lift.
    pub energy: f32,
    pub balance: SpacelingBalance,
    pub recovery_progress: f32,
    pub settled_seconds: f32,
    pub knockdowns: u64,
    pub recoveries: u64,
    pub last_knockdown: Option<SpacelingDisturbance>,
    pub get_up_attempts: u64,
    pub get_up_result: SpacelingGetUpResult,
    pub swimming: bool,
    pub swim_seconds: f32,
}

impl SpacelingSnapshot {
    /// Facing follows the suit and hand, including when backing up or upside down.
    pub fn navigation_sample(self, facing: f32) -> NavigationSample {
        NavigationSample {
            position: self.motion.position,
            velocity: self.motion.linear_velocity,
            spin: self.motion.angular_velocity,
            grounded: self.grounded(),
            balanced: self.balance == SpacelingBalance::Balanced,
            facing: (facing.is_finite() && facing != 0.)
                .then(|| Vec2::from_radians(self.motion.angle) * facing.signum()),
        }
    }

    pub fn grounded(self) -> bool {
        self.support.is_some()
    }

    pub fn needs_get_up(self) -> bool {
        self.balance != SpacelingBalance::Balanced
            || angle_error(self.up, self.motion.angle).abs() > std::f32::consts::FRAC_PI_4
    }
}

/// One dynamic body and collider. Cached controller intent never integrates pose.
#[derive(Clone)]
pub struct SpacelingAssembly {
    body: BodyId,
    collider: ColliderId,
    spec: SpacelingSpec,
    up: Vec2,
    jump_was_held: bool,
    jump_cut_armed: bool,
    pending_get_up: bool,
    jumps: u64,
    energy: f32,
    balance: SpacelingBalance,
    settled_seconds: f32,
    recovery_seconds: f32,
    unsupported_seconds: f32,
    /// Upright authority fades across short contact gaps; this grants no traction.
    balance_support_weight: f32,
    /// Inertial velocity inherited at takeoff, not ongoing transport by terrain.
    air_reference_velocity: Vec2,
    recovery_support: Option<BodyId>,
    get_up_assist: Option<recovery::GetUpAssist>,
    get_up_attempts: u64,
    get_up_result: SpacelingGetUpResult,
    expected_velocity: Option<Vec2>,
    knockdowns: u64,
    recoveries: u64,
    last_knockdown: Option<SpacelingDisturbance>,
    jetpack: Option<jetpack::Jetpack>,
    held: Option<grip::Hold>,
    pull: grip::Pull,
    lost_grip: Option<(grip::GripLoss, f32)>,
    harness: Option<JointId>,
    microgravity_eva_override: Option<bool>,
    swim: swimming::SwimState,
}

impl SpacelingAssembly {
    /// Angle is the body's local +X direction; local +Y points toward the head.
    pub fn insert(
        physics: &mut PhysicsWorld,
        entity: PhysicsId,
        position: Vec2,
        angle: f32,
        spec: SpacelingSpec,
    ) -> Option<Self> {
        if !spec.valid() || physics.contains_entity(entity) {
            return None;
        }
        let body = BodyId::new(entity, BodyRole::PRIMARY);
        let collider = ColliderId::new(entity, ColliderRole::PRIMARY, 0);
        let mut shape = ColliderSpec::capsule(collider, spec.half_segment, spec.radius);
        shape.collision_groups = spec.collision_groups;
        shape.solver_groups = spec.collision_groups;
        // Traction is the bounded controller, not a large passive friction torque.
        shape.friction = 0.0;
        if !physics.insert_body(
            body,
            BodySpec {
                position,
                angle,
                ccd_enabled: true,
                ..BodySpec::default()
            },
            &[shape],
        ) {
            return None;
        }
        // Averaging zero with a rough planet's friction still produces a large
        // tipping torque. The controller supplies traction, so choose zero for
        // the pair too, not just for this collider's material.
        let handle = physics.collider_handle(collider)?;
        physics
            .raw
            .colliders
            .get_mut(handle)?
            .set_friction_combine_rule(rapier2d::prelude::CoefficientCombineRule::Min);
        Some(Self {
            body,
            collider,
            spec,
            up: Vec2::new(0.0, 1.0).rotate_radians(angle),
            jump_was_held: false,
            jump_cut_armed: false,
            pending_get_up: false,
            jumps: 0,
            energy: 1.0,
            balance: SpacelingBalance::Balanced,
            settled_seconds: 0.0,
            recovery_seconds: 0.0,
            unsupported_seconds: 0.0,
            balance_support_weight: 0.0,
            air_reference_velocity: Vec2::ZERO,
            recovery_support: None,
            get_up_assist: None,
            get_up_attempts: 0,
            get_up_result: SpacelingGetUpResult::NotRequested,
            expected_velocity: None,
            knockdowns: 0,
            recoveries: 0,
            last_knockdown: None,
            jetpack: None,
            held: None,
            pull: grip::Pull::default(),
            lost_grip: None,
            harness: None,
            microgravity_eva_override: None,
            swim: swimming::SwimState::default(),
        })
    }

    pub fn body(&self) -> BodyId {
        self.body
    }

    /// Override orbital microgravity EVA classification when a host solar
    /// system distinguishes planetary surface proximity from high orbit.
    /// `None` (default) uses `gravity.length() < MICROGRAVITY_EVA_MAX_G`.
    pub fn set_microgravity_eva(&mut self, override_mode: Option<bool>) {
        self.microgravity_eva_override = override_mode;
    }

    /// Live structural harness joint strapping the spaceling to a vehicle, if
    /// still intact in `world`.
    pub fn harness(&self, world: &PhysicsWorld) -> Option<JointId> {
        let id = self.harness?;
        world
            .connection(id)
            .is_some_and(|c| c.failure.is_none() && c.body == self.body)
            .then_some(id)
    }

    /// Bind the spaceling to an already-inserted structural harness connection
    /// so on-foot boot traction and uprighting overrides stand down while real
    /// rigid-body mass, inertia, and gravity remain active.
    pub fn attach_harness(&mut self, world: &mut PhysicsWorld, joint: JointId) -> bool {
        if !world
            .connection(joint)
            .is_some_and(|c| c.failure.is_none() && c.body == self.body)
        {
            return false;
        }
        self.release_grip(world);
        self.set_balance(world, SpacelingBalance::Balanced);
        self.expected_velocity = None;
        self.jump_cut_armed = false;
        self.pending_get_up = false;
        if let Some(pack) = &mut self.jetpack {
            pack.active = false;
            pack.armed = false;
        }
        self.harness = Some(joint);
        true
    }

    /// Unlatch the pilot harness, removing its structural joint and returning
    /// the spaceling to ordinary on-foot/airborne motion at its live pose and
    /// velocity.
    pub fn detach_harness(&mut self, world: &mut PhysicsWorld) -> bool {
        let Some(id) = self.harness.take() else {
            return false;
        };
        let removed = world.remove_connection(id);
        self.expected_velocity = None;
        self.jump_cut_armed = false;
        self.pending_get_up = false;
        if let Some(motion) = world.motion(self.body) {
            self.air_reference_velocity = motion.linear_velocity;
            if let Some(pack) = &mut self.jetpack {
                pack.reference_velocity = motion.linear_velocity;
                pack.active = false;
                pack.armed = false;
            }
        }
        removed
    }

    pub fn collider(&self) -> ColliderId {
        self.collider
    }

    pub fn spec(&self) -> SpacelingSpec {
        self.spec
    }

    /// Remaining regenerating organism energy in `[0.0, 1.0]`.
    pub fn energy(&self) -> f32 {
        self.energy
    }

    /// Sets remaining organism energy in `[0.0, 1.0]`.
    pub fn set_energy(&mut self, energy: f32) -> bool {
        if !energy.is_finite() || !(0.0..=1.0).contains(&energy) {
            return false;
        }
        self.energy = energy;
        true
    }

    /// Changes how the spaceling moves and keeps its feet, as when it breaks
    /// into a run. Its shape and what it meets stay as they were, and so does
    /// its balance until its next tick. Answers false, changing nothing, for
    /// a spec that is not valid or would change them.
    pub fn set_spec(&mut self, spec: SpacelingSpec) -> bool {
        if !spec.valid()
            || spec.radius != self.spec.radius
            || spec.half_segment != self.spec.half_segment
            || spec.collision_groups != self.spec.collision_groups
        {
            return false;
        }
        self.spec = spec;
        true
    }

    /// Leaves it limp, as a knockdown does, with the ordinary contact
    /// friction a limp body settles by, without counting a knockdown. Only
    /// its control raises it again, so a caller that stops driving it, as
    /// when it has died, leaves it to lie where it comes to rest.
    pub fn go_limp(&mut self, physics: &mut PhysicsWorld) {
        self.set_balance(physics, SpacelingBalance::KnockedDown);
    }

    /// Updates this spaceling's current water immersion state before control
    /// and force steps. Passing `None` clears swimming state immediately.
    pub fn update_water_immersion(&mut self, sample: Option<swimming::SwimSample>, dt: f32) {
        let jetpack_active = self.jetpack.as_ref().is_some_and(|pack| pack.active);
        self.swim.update(sample, jetpack_active, dt);
    }

    /// True while the spaceling is actively swimming in water.
    pub fn is_swimming(&self) -> bool {
        self.swim.active
    }

    /// Applies physical swimming kick and paddle acceleration after
    /// `physics.clear_forces()` when actively swimming without jetpack lift.
    pub fn apply_swim_forces(&self, physics: &mut PhysicsWorld, control: SpacelingControl) -> bool {
        if !self.swim.active || self.jetpack.as_ref().is_some_and(|pack| pack.active) {
            return false;
        }
        let across = if control.walk.is_finite() {
            control.walk.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let kick_effort = if control.jump_held {
            1.0
        } else {
            swimming::IDLE_TREAD_EFFORT
        };
        let up = if self.swim.water_up.length_squared() > 0.5 {
            self.swim.water_up
        } else {
            self.up
        };
        let accel =
            swimming::stroke_acceleration(up, across, self.swim.submerged_fraction, kick_effort);
        if accel.length_squared() > 1e-8 {
            physics.apply_acceleration(self.body, accel, true);
        }
        true
    }

    /// Call once before each world step. The caller applies the supplied gravity
    /// acceleration over that same `dt`. The previous commanded velocity plus
    /// gravity is a disturbance reference only, never a second pose integrator.
    /// Solver impacts are noticed on the next controller tick; impulses applied
    /// before this call are noticed immediately.
    /// Returns true only when this tick actually launches a supported jump.
    pub fn apply_control(
        &mut self,
        physics: &mut PhysicsWorld,
        control: SpacelingControl,
        gravity: Vec2,
        dt: f32,
    ) -> bool {
        self.apply_control_with_queries(physics, control, gravity, dt, true)
    }

    /// Structural edits can temporarily invalidate swept-clearance queries.
    /// Keep real button edges; defer a fresh get-up while it remains held.
    /// Releasing before queries become current cancels the pending request.
    /// Ordinary jumps do not use a spatial query and retain their normal gate.
    pub fn apply_control_with_queries(
        &mut self,
        physics: &mut PhysicsWorld,
        control: SpacelingControl,
        gravity: Vec2,
        dt: f32,
        queries_ready: bool,
    ) -> bool {
        if !dt.is_finite() || dt <= 0.0 {
            return false;
        }
        let gravity = if gravity.x.is_finite() && gravity.y.is_finite() {
            gravity
        } else {
            Vec2::ZERO
        };
        let has_gravity = gravity.length_squared() > 1e-6;
        if has_gravity {
            self.up = gravity.normalized() * -1.0;
        }
        if let Some(id) = self.harness {
            if physics
                .connection(id)
                .is_some_and(|c| c.failure.is_none() && c.body == self.body)
            {
                self.jump_was_held = control.jump_held;
                self.jump_cut_armed = false;
                self.pending_get_up = false;
                self.expected_velocity = None;
                self.balance_support_weight = 0.0;
                if let Some(pack) = &mut self.jetpack {
                    pack.active = false;
                    pack.armed = false;
                }
                return false;
            }
            // The harness connection failed or was externally removed; resume
            // ordinary rigid-body balance and flight from the live state.
            self.harness = None;
            if let Some(motion) = physics.motion(self.body) {
                self.air_reference_velocity = motion.linear_velocity;
                if let Some(pack) = &mut self.jetpack {
                    pack.reference_velocity = motion.linear_velocity;
                }
            }
        }
        let Some(snapshot) = self.snapshot(physics) else {
            return false;
        };
        let motion = snapshot.motion;
        let eva_regime = self
            .microgravity_eva_override
            .unwrap_or(gravity.length() < jetpack::MICROGRAVITY_EVA_MAX_G);
        let severe = self.update_balance(physics, &snapshot, has_gravity, eva_regime, dt);
        if self.swim.active && self.balance != SpacelingBalance::Balanced {
            // Water cushions impact shocks so splashing down does not strand a
            // swimmer knocked down beneath the surface. Route through
            // `set_balance` so knockdown collider friction is cleanly cleared.
            self.set_balance(physics, SpacelingBalance::Balanced);
        }
        if self.held.is_some() || self.lost_grip.is_some() {
            self.check_grip(physics, &snapshot, control.walk, dt);
        }
        let walk_cmd = if control.walk.is_finite() {
            control.walk.abs().clamp(0.0, 1.0)
        } else {
            0.0
        };
        if let Some(pack) = &mut self.jetpack {
            pack.active = false;
            if snapshot.grounded() && !control.jump_held {
                pack.armed = false;
                pack.reference_velocity = snapshot.support.unwrap().velocity;
            }
        }
        if snapshot.grounded() && !control.jump_held && self.balance == SpacelingBalance::Balanced {
            // Count both pushing against an obstacle and coasting after
            // release. Travel with the supporting surface costs no effort.
            let speed_effort =
                (snapshot.relative_speed.abs() / self.spec.walk_speed).clamp(0.0, 1.0);
            let effort = walk_cmd.max(speed_effort);
            let recovery = 1.0 - (1.0 - WALK_REGEN_FRACTION) * effort;
            self.energy = (self.energy + recovery * dt / ENERGY_RECHARGE_SECONDS).min(1.0);
        } else if self.swim.active
            && !self.swim.visor_submerged
            && !control.jump_held
            && self.balance == SpacelingBalance::Balanced
        {
            // Catching breath at the waterline gently restores suit energy so
            // a pilot can jetpack onto a steep shoreline bank.
            self.energy = (self.energy + 0.5 * dt / ENERGY_RECHARGE_SECONDS).min(1.0);
        }
        // A fresh press requests getting up while prone; a held request never
        // turns into an ordinary jump or repeated lift after recovery.
        let jump_pressed = control.jump_held && !self.jump_was_held;
        self.jump_was_held = control.jump_held;
        let get_up_pressed = jump_pressed && snapshot.needs_get_up();
        if get_up_pressed && let Some(pack) = &mut self.jetpack {
            pack.armed = false;
        }
        if !control.jump_held {
            self.pending_get_up = false;
        }
        self.pending_get_up |= get_up_pressed;
        if queries_ready && self.pending_get_up {
            self.pending_get_up = false;
            if snapshot.needs_get_up() {
                self.try_get_up(physics, &snapshot, has_gravity, severe);
            }
        }
        if self.balance == SpacelingBalance::KnockedDown || !has_gravity {
            self.balance_support_weight = 0.0;
            self.jump_cut_armed = false;
            self.expected_velocity = Some(motion.linear_velocity + gravity * dt);
            return false;
        }

        self.balance_support_weight = if let Some(support) = snapshot.support {
            self.air_reference_velocity = support.velocity;
            1.0
        } else {
            (self.balance_support_weight - dt / BALANCE_CONTACT_FADE_SECONDS).max(0.0)
        };
        let recovering = self.balance == SpacelingBalance::Recovering;
        let strength = if self.get_up_assist.is_some() {
            1.0
        } else if recovering {
            (self.recovery_seconds / self.spec.balance.recovery_seconds).clamp(0.1, 1.0)
        } else {
            let base =
                AIR_BALANCE_STRENGTH + (1.0 - AIR_BALANCE_STRENGTH) * self.balance_support_weight;
            if self.swim.active {
                base.max(0.6)
            } else {
                base
            }
        };
        // Righting itself unaided, it turns no faster than its support can
        // hold it: at sqrt(g / h) its center would lift off the ground.
        let max_rate = if recovering && self.get_up_assist.is_none() {
            self.spec
                .max_angular_speed
                .min((gravity.length() / self.spec.half_height()).sqrt())
        } else {
            self.spec.max_angular_speed
        };
        let desired_rate = (angle_error(self.up, motion.angle) * 12.0).clamp(-max_rate, max_rate);
        let rate = motion.angular_velocity
            + (desired_rate - motion.angular_velocity).clamp(
                -self.spec.angular_acceleration * strength * dt,
                self.spec.angular_acceleration * strength * dt,
            );
        physics.set_velocity(self.body, motion.linear_velocity, rate, true);

        let walk = if control.walk.is_finite() {
            // Slow supported movement lets a prone body work clear of a ledge
            // or low roof while its recovery rotation remains collision-bound.
            control.walk.clamp(-1.0, 1.0) * if recovering { 0.25 } else { 1.0 }
        } else {
            0.0
        };
        let normal = snapshot.support.map_or(self.up, |contact| contact.normal);
        let tangent = right(normal);
        let microgravity_eva = !snapshot.grounded()
            && !recovering
            && !self.swim.active
            && !self.swim.blocks_jetpack()
            && eva_regime
            && self.jetpack.is_some();
        if microgravity_eva {
            // Orbital / microgravity EVA suit RCS: apply pure Newtonian thrust
            // deltas along local tangent (`walk`) and local outward radial
            // (`jump_held`), consuming real suit energy with zero phantom drag
            // or launch-pad speed caps when coasting.
            if let Some(pack) = &mut self.jetpack {
                let tangent_accel = tangent * (walk * jetpack::AIR_ACCELERATION);
                let radial_accel = if control.jump_held {
                    self.up * jetpack::THRUST
                } else {
                    Vec2::ZERO
                };
                let desired_dv = (tangent_accel + radial_accel) * dt;
                let dv_mag = desired_dv.length();
                let max_dv = self.energy * jetpack::THRUST * jetpack::BURN_SECONDS;
                if dv_mag > 1e-6 && max_dv > 0.0 {
                    let scale = (max_dv / dv_mag).min(1.0);
                    physics.apply_velocity_delta(self.body, desired_dv * scale, true);
                    let burn = (dv_mag * scale) / jetpack::THRUST;
                    self.energy = (self.energy - burn / jetpack::BURN_SECONDS).max(0.0);
                    pack.burn_seconds += burn;
                    pack.active = true;
                    pack.armed = true;
                    self.jump_cut_armed = false;
                }
            }
            self.expected_velocity = physics
                .motion(self.body)
                .map(|motion| motion.linear_velocity + gravity * dt);
            return false;
        }
        let acceleration = if snapshot.grounded() {
            if self.held.is_some() && walk != 0.0 {
                // Ease into a pull. Full acceleration jerks a heavy load
                // out of reach before it can start sliding.
                self.spec.ground_acceleration.min(12.0)
            } else {
                self.spec.ground_acceleration * if recovering { strength } else { 1.0 }
            }
        } else if self
            .jetpack
            .as_ref()
            .is_some_and(|pack| pack.armed && self.energy > 0.0)
        {
            jetpack::AIR_ACCELERATION
        } else {
            self.spec.air_acceleration
        };
        // Airborne braking requires an armed, energized jetpack. While swimming
        // off the seabed, physical paddling handles lateral motion smoothly.
        let powered_steering = !snapshot.grounded()
            && !self.swim.blocks_jetpack()
            && self
                .jetpack
                .as_ref()
                .is_some_and(|pack| pack.armed && self.energy > 0.0);
        if snapshot.grounded()
            || (!self.swim.active && !recovering && (walk != 0.0 || powered_steering))
        {
            let speed = if powered_steering {
                jetpack::AIR_SPEED
            } else {
                self.spec.walk_speed
            };
            let relative_speed = if powered_steering {
                (motion.linear_velocity - self.jetpack.as_ref().unwrap().reference_velocity)
                    .dot(tangent)
            } else if snapshot.grounded() {
                snapshot.relative_speed
            } else {
                // Holding Run through a hop must not brake toward a world-frame
                // speed. Keep the takeoff frame without following the platform.
                (motion.linear_velocity - self.air_reference_velocity).dot(tangent)
            };
            let delta =
                (walk * speed - relative_speed).clamp(-acceleration * dt, acceleration * dt);
            physics.apply_velocity_delta(self.body, tangent * delta, true);
        }
        self.drive_get_up(physics, gravity, dt);
        let jump = jump_pressed && !get_up_pressed && !recovering && snapshot.grounded();
        if jump {
            // A deliberate launch enters air control directly. Contact grace
            // is only angular assistance, never coyote time or ground adhesion.
            self.balance_support_weight = 0.0;
            let support_velocity = snapshot.support.unwrap().velocity;
            self.air_reference_velocity = support_velocity;
            let outward_speed = (motion.linear_velocity - support_velocity).dot(self.up);
            let energy_strength = (self.energy / JUMP_FULL_ENERGY).clamp(0.0, 1.0);
            let vel_scale = JUMP_EXHAUSTED_VELOCITY_SCALE
                + (1.0 - JUMP_EXHAUSTED_VELOCITY_SCALE) * energy_strength;
            let target_speed = self.spec.jump_speed * vel_scale;
            physics.apply_velocity_delta(
                self.body,
                self.up * (target_speed - outward_speed).max(0.0),
                true,
            );
            self.energy = (self.energy - JUMP_TAKEOFF_ENERGY).max(0.0);
            self.jump_cut_armed = true;
            self.jumps += 1;
        } else if self.jump_cut_armed {
            let velocity = physics.motion(self.body).unwrap().linear_velocity;
            let outward_speed = (velocity - self.air_reference_velocity).dot(self.up);
            if recovering || outward_speed <= 0.0 {
                self.jump_cut_armed = false;
            } else if !control.jump_held {
                let cut = outward_speed * (1.0 - JUMP_CUT_VELOCITY_SCALE);
                physics.apply_velocity_delta(self.body, self.up * -cut, true);
                self.jump_cut_armed = false;
            } else {
                self.energy = (self.energy - JUMP_HOLD_ENERGY_PER_SECOND * dt).max(0.0);
            }
        }
        if let Some(pack) = &mut self.jetpack {
            if self.swim.blocks_jetpack() {
                pack.armed = false;
                pack.active = false;
            } else {
                if jump {
                    pack.armed = true;
                    pack.reference_velocity = snapshot.support.unwrap().velocity;
                } else if self.swim.active
                    && !snapshot.grounded()
                    && control.jump_held
                    && self.energy > 0.0
                {
                    // With the visor clear at the waterline, holding Jump lights
                    // the jetpack cleanly off the water's surface frame.
                    pack.armed = true;
                    pack.reference_velocity = self.swim.water_velocity;
                } else if jump_pressed && !snapshot.grounded() && !snapshot.needs_get_up() {
                    pack.armed = true;
                }
                if !snapshot.grounded() && !recovering && pack.armed && control.jump_held {
                    let velocity = physics.motion(self.body).unwrap().linear_velocity;
                    let ascent = (velocity - pack.reference_velocity).dot(self.up);
                    // A thrust limit, not a velocity clamp: impacts retain their momentum.
                    let impulse = (jetpack::RISE_SPEED + gravity.length() * dt - ascent)
                        .clamp(0.0, jetpack::THRUST * dt)
                        .min(self.energy * jetpack::THRUST * jetpack::BURN_SECONDS);
                    if impulse > 0.0 {
                        physics.apply_velocity_delta(self.body, self.up * impulse, true);
                        let burn = impulse / jetpack::THRUST;
                        self.energy = (self.energy - burn / jetpack::BURN_SECONDS).max(0.0);
                        pack.burn_seconds += burn;
                        pack.active = true;
                        // Once the jetpack actively lifts, fuel burn duration governs
                        // height smoothly instead of snapping velocity on release.
                        self.jump_cut_armed = false;
                    }
                }
            }
        }
        self.expected_velocity = physics
            .motion(self.body)
            .map(|motion| motion.linear_velocity + gravity * dt);
        jump
    }

    fn update_balance(
        &mut self,
        physics: &mut PhysicsWorld,
        snapshot: &SpacelingSnapshot,
        has_gravity: bool,
        eva_regime: bool,
        dt: f32,
    ) -> bool {
        let support_spin = snapshot
            .support
            .map_or(0.0, |support| support.angular_velocity);
        let spin = (snapshot.motion.angular_velocity - support_spin).abs();
        let shock = self.expected_velocity.map_or(0.0, |velocity| {
            (snapshot.motion.linear_velocity - velocity).length()
        });
        let severe = shock >= self.spec.balance.knockdown_velocity_change
            || spin >= self.spec.balance.knockdown_angular_speed;
        if severe && self.balance != SpacelingBalance::KnockedDown {
            if self.get_up_assist.is_some() {
                self.get_up_result = SpacelingGetUpResult::Unsettled;
            }
            self.set_balance(physics, SpacelingBalance::KnockedDown);
            self.knockdowns += 1;
            self.last_knockdown = Some(SpacelingDisturbance {
                velocity_change: shock,
                angular_speed: spin,
            });
        }
        let stable = has_gravity
            && snapshot.support.is_some_and(|support| {
                contact_relative_velocity(snapshot.motion, support).length()
                    <= self.spec.balance.settle_speed
            })
            && spin <= self.spec.balance.settle_angular_speed
            && !severe;
        match self.balance {
            SpacelingBalance::Balanced => {}
            SpacelingBalance::KnockedDown => {
                let support = snapshot
                    .support
                    .and_then(|contact| physics.collider_body(contact.collider));
                let eva_detumble = has_gravity
                    && !snapshot.grounded()
                    && eva_regime
                    && self.jetpack.is_some()
                    && self.energy > 0.03
                    && !severe;
                if !stable && !eva_detumble {
                    self.settled_seconds = 0.0;
                }
                self.recovery_support = support;
                if stable {
                    self.settled_seconds += dt;
                    if self.settled_seconds >= self.spec.balance.settle_seconds {
                        self.set_balance(physics, SpacelingBalance::Recovering);
                    }
                } else if eva_detumble {
                    // In orbital microgravity EVA there is no ground under the
                    // boots to push off; after a brief tumble daze, powered
                    // suit RCS spends a small energy pulse to detumble and
                    // restore attitude control.
                    self.settled_seconds += dt;
                    if self.settled_seconds >= self.spec.balance.settle_seconds {
                        self.energy = (self.energy - 0.03).max(0.0);
                        if let Some(motion) = physics.motion(self.body) {
                            physics.set_velocity(self.body, motion.linear_velocity, 0.0, true);
                        }
                        self.set_balance(physics, SpacelingBalance::Balanced);
                        self.recoveries += 1;
                    }
                }
            }
            SpacelingBalance::Recovering => {
                let support = snapshot
                    .support
                    .and_then(|contact| physics.collider_body(contact.collider));
                if support.is_none() {
                    self.unsupported_seconds += dt;
                } else {
                    self.unsupported_seconds = 0.0;
                    self.recovery_support = support;
                }
                let support_removed = self
                    .recovery_support
                    .is_none_or(|body| !physics.contains_body(body));
                if !has_gravity
                    || support_removed
                    || (self.get_up_assist.is_none()
                        && self.unsupported_seconds > self.spec.balance.support_grace_seconds)
                {
                    if self.get_up_assist.is_some() {
                        self.get_up_result = if has_gravity {
                            SpacelingGetUpResult::NoSupport
                        } else {
                            SpacelingGetUpResult::NoGravity
                        };
                    }
                    self.set_balance(physics, SpacelingBalance::KnockedDown);
                } else if support.is_some() || self.get_up_assist.is_some() {
                    self.recovery_seconds += dt;
                    if (self.get_up_assist.is_some()
                        || (self.recovery_seconds >= self.spec.balance.recovery_seconds && stable))
                        && angle_error(self.up, snapshot.motion.angle).abs() < 0.15
                        && spin < 0.8
                    {
                        if self.get_up_assist.is_some() {
                            self.get_up_result = SpacelingGetUpResult::Succeeded;
                        }
                        self.set_balance(physics, SpacelingBalance::Balanced);
                        self.recoveries += 1;
                    }
                }
            }
        }
        severe
    }

    fn set_balance(&mut self, physics: &mut PhysicsWorld, balance: SpacelingBalance) {
        if balance != SpacelingBalance::Balanced && self.held.is_some() {
            self.lose_grip(physics, grip::GripLoss::KnockedDown);
        }
        self.balance = balance;
        if balance != SpacelingBalance::Balanced {
            self.jump_cut_armed = false;
        }
        self.recovery_seconds = 0.0;
        self.unsupported_seconds = 0.0;
        self.settled_seconds = 0.0;
        self.get_up_assist = None;
        if balance != SpacelingBalance::Recovering {
            self.recovery_support = None;
        }
        // A limp body needs ordinary contact friction to settle. Walking and
        // recovering supply their own bounded traction, as in the baseline.
        if let Some(collider) = physics
            .collider_handle(self.collider)
            .and_then(|handle| physics.raw.colliders.get_mut(handle))
        {
            collider.set_friction(if balance == SpacelingBalance::KnockedDown {
                0.6
            } else {
                0.0
            });
        }
    }

    pub fn snapshot(&self, physics: &PhysicsWorld) -> Option<SpacelingSnapshot> {
        let motion = physics.motion(self.body)?;
        let mut support: Option<SurfaceContact> = None;
        let mut contacts = 0;
        for contact in physics.surface_contacts(self.collider) {
            if !contact.impulses_enabled {
                continue;
            }
            contacts += 1;
            let offset = contact.position - motion.position;
            let point_velocity =
                motion.linear_velocity + Vec2::new(-offset.y, offset.x) * motion.angular_velocity;
            let alignment = contact.normal.dot(self.up);
            if contact.separation > 0.04
                || alignment < self.spec.min_support_alignment
                // A prone capsule can be supported too; support is not balance.
                || offset.dot(self.up) > -self.spec.radius * 0.25
                || (point_velocity - contact.velocity).dot(contact.normal) > 1.0
            {
                continue;
            }
            // Stable ties, independent of broad-phase pair traversal order.
            let better = support.is_none_or(|previous| {
                alignment > previous.normal.dot(self.up)
                    || (alignment == previous.normal.dot(self.up)
                        && (
                            contact.collider,
                            contact.position.x.to_bits(),
                            contact.position.y.to_bits(),
                        ) < (
                            previous.collider,
                            previous.position.x.to_bits(),
                            previous.position.y.to_bits(),
                        ))
            });
            if better {
                support = Some(contact);
            }
        }
        let normal = support.map_or(self.up, |contact| contact.normal);
        let relative_velocity = support.map_or(motion.linear_velocity, |contact| {
            let offset = contact.position - motion.position;
            motion.linear_velocity + Vec2::new(-offset.y, offset.x) * motion.angular_velocity
                - contact.velocity
        });
        Some(SpacelingSnapshot {
            motion,
            up: self.up,
            support,
            relative_speed: relative_velocity.dot(right(normal)),
            contacts,
            jumps: self.jumps,
            energy: self.energy,
            balance: self.balance,
            recovery_progress: if self.balance == SpacelingBalance::Recovering {
                (self.recovery_seconds / self.spec.balance.recovery_seconds).min(1.0)
            } else {
                0.0
            },
            settled_seconds: self.settled_seconds,
            knockdowns: self.knockdowns,
            recoveries: self.recoveries,
            last_knockdown: self.last_knockdown,
            get_up_attempts: self.get_up_attempts,
            get_up_result: self.get_up_result,
            swimming: self.swim.active,
            swim_seconds: self.swim.seconds,
        })
    }
}

fn angle_error(up: Vec2, angle: f32) -> f32 {
    let desired = libm::atan2f(up.y, up.x) - std::f32::consts::FRAC_PI_2;
    (desired - angle + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
        - std::f32::consts::PI
}

fn contact_relative_velocity(motion: BodyMotion, contact: SurfaceContact) -> Vec2 {
    let offset = contact.position - motion.position;
    motion.linear_velocity + Vec2::new(-offset.y, offset.x) * motion.angular_velocity
        - contact.velocity
}

fn right(up: Vec2) -> Vec2 {
    Vec2::new(up.y, -up.x)
}

#[cfg(test)]
mod tests;
