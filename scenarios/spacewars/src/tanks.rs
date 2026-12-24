//! Seat-independent tanks in the canonical Spacewars physics world.
//!
//! The host owns stepping and gravity. Material admission uses completed-world
//! queries. Raw assembly admission validates geometry only. A build records
//! its home for work eligibility. Gravity and contact carry the chassis.
//!
//! Each tank keeps what is left of its armor. The host's weapons and contact
//! charges wear it. Failure of the plate or the frame sends the tank
//! through the same breakup and crew recovery (#238).
//!
//! Each tank's cannon fires the shared cannon's rounds by its rules, in
//! [`cannon`], as Scorched Earth's tanks do. A round is a shell in the host's
//! debris, a body in the world from the step it is fired in. Each shot has a
//! record of how it left, flew and ended: its [`TankShot`].
//!
//! A tank can tell which units near it oppose it, and whether it sees each
//! one: its [`Opponent`]s and its [`Sight`] of them.
//!
//! The game can give a tank a guard, control that runs inside the game's step
//! and fights from where the tank stands, or drives it a little way when it
//! can't fight from there: [`SpacewarsState::guard_tank`].

use std::collections::BTreeMap;

use engine_core::Vec2;
use engine_rapier::{
    cannon::{self, Barrel, Carriage},
    rover::{RoverAssembly, RoverControl, RoverSnapshot, RoverSpawnPose, RoverSpec},
    tank::{Frame, FrameLoad, FrameSupport},
    world::{
        BodyId, BodyMotion, ColliderId, PhysicsId, PhysicsWorld, RayCastOptions, SurfaceContact,
        loading::charges::ContactCharge,
    },
};

use crate::{Allegiance, DebrisState, surface_sortie::SpacelingId};

#[path = "tanks_assembly.rs"]
mod construction;
pub use construction::{AssemblyStatus, TANK_SETTLE_TIME, TankAssembly, TankPhase, TankSite};

#[path = "tanks_shot_records.rs"]
mod shot_records;
pub use shot_records::{
    ENDED_SHOTS, SHOT_HARMS, ShotApproach, ShotBody, ShotEnd, ShotFlight, ShotHarm, ShotLaunch,
    ShotOutcome, ShotStop, TankShot, TankShotId, TargetMotion,
};

#[path = "tanks_sensing.rs"]
mod sensing;
pub use sensing::{MAX_OPPONENTS, Opponent, Sight};

#[path = "tanks_ballistics.rs"]
mod ballistics;

#[path = "tanks_guard.rs"]
mod guard;
pub use guard::{
    GUARD_PLAN_TICKS, GUARD_PLANS_PER_STEP, GUARD_RANGE, GuardHalt, GuardHold, GuardLesson,
    GuardObservation, LEAD_LIMIT, LEASH, MOVE_TICKS, MOVES, PURSUIT_RANGE, RETAIN_TICKS,
    START_ELEVATION, STILL_SPEED, STILL_SPIN, STILL_TICKS, TRAVEL, friend_clearance,
};

pub const MAX_TANKS: usize = 16;
pub use engine_rapier::tank::FULL_HEALTH as TANK_HEALTH;
pub const CONTACT_BUDGET: usize = 128;
pub(crate) const PLACEMENT_NORMAL: f32 = 0.85;
pub(crate) const PLACEMENT_GAP: f32 = 0.08;
pub(crate) const SUPPORT_NORMAL: f32 = 0.7;
pub(crate) const SUPPORT_GAP: f32 = 0.05;
pub(crate) const STEP_HEIGHT: f32 = 0.6;
const SPATIAL_BUDGET: usize = 8192;
const ADMISSION_BUDGET: usize = 8192;
pub(super) const ENTITY_BASE: u64 = 1 << 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub struct TankId(u64);

impl TankId {
    pub(crate) fn number(self) -> u64 {
        self.0
    }

    /// The value of the tank's physics entity.
    pub(crate) fn entity(self) -> u64 {
        ENTITY_BASE + self.0
    }

    /// The tank whose physics entity has the value `entity`, if the value is
    /// in the tanks' range.
    pub(crate) fn of_entity(entity: u64) -> Option<Self> {
        entity
            .checked_sub(ENTITY_BASE)
            .filter(|&id| id > 0)
            .map(Self)
    }
}

/// What cost a tank health.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TankDamageCause {
    /// An impact its contact charges priced, such as a crash or a rock's
    /// strike.
    Contact,
    /// Opposing loads buckled the frame while the plate still held.
    Crush,
    Laser,
    Round,
    /// A factory failed while this chassis was still part of the build.
    BaseDestroyed,
}

/// The last hit that cost a tank health.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TankDamage {
    /// The world's tick once the step that dealt it ends.
    pub tick: u64,
    pub cause: TankDamageCause,
    /// The health it cost.
    pub amount: f32,
    /// The side whose round or laser it was: a ship's player, or the side of
    /// the tank that fired the round. A contact has none, and neither does a
    /// shell no ship or tank fired.
    pub source: Option<Allegiance>,
}

/// A tank destroyed in the last step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TankLoss {
    pub id: TankId,
    pub allegiance: Allegiance,
    /// The job can identify an unfinished loss by this phase and the same ID.
    pub phase: TankPhase,
    /// What ended the tank.
    pub damage: TankDamage,
    /// Its chassis's motion as it left the world, or none if the world no
    /// longer held it.
    pub chassis: Option<BodyMotion>,
}

/// Who commands a tank. A tank has one lease at a time, so a pilot's commands
/// and the tank's own control never both reach it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub enum TankLease {
    /// The tank's own control: its guard, if it has one, or whatever else
    /// commands it.
    #[default]
    Ai,
    /// The pilot has asked to board the tank, and the tank holds its brake
    /// while the pilot waits.
    Boarding(SpacelingId),
    /// The pilot is aboard the tank.
    Crewed(SpacelingId),
}

impl TankLease {
    /// The pilot that holds the lease, if a pilot does.
    pub fn pilot(self) -> Option<SpacelingId> {
        match self {
            Self::Ai => None,
            Self::Boarding(pilot) | Self::Crewed(pilot) => Some(pilot),
        }
    }
}

/// What a failed tank leaves behind.
pub(crate) struct Wreck {
    pub loss: TankLoss,
    /// Its chassis's and its wheels' motion and mass as it left the world, or
    /// none if the world no longer held them.
    pub bodies: Option<[(BodyMotion, f32); 3]>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TankCommand {
    pub drive: f32,
    pub brake: bool,
    /// How far the barrel aims above the horizontal, in radians, from
    /// [`cannon::MIN_ELEVATION`] to [`cannon::MAX_ELEVATION`] for a guard.
    /// A pilot can pan through vertical to the other side. The horizontal
    /// is square to the tank's up, against the gravity its chassis feels.
    pub elevation: f32,
    /// The side the barrel aims toward: 1 for the side clockwise of the
    /// tank's up, and -1 for the other.
    pub facing: f32,
    /// How fast a round leaves the barrel, relative to the hull, from
    /// [`cannon::MIN_POWER`] to [`cannon::MAX_POWER`].
    pub power: f32,
    /// Whether the trigger is held. A held trigger fires each time the cannon
    /// may.
    pub fire: bool,
    /// The body the shots fired under this command are meant for, if any. It
    /// labels their records, so that they tell how the target moved and how
    /// close each round came. It changes nothing about a round or what the
    /// round can hit.
    pub target: Option<ShotBody>,
}

impl Default for TankCommand {
    /// No drive and no brake, the barrel 45° up toward the side clockwise of
    /// up at the power halfway between the limits, the trigger released, and
    /// no target.
    fn default() -> Self {
        Self {
            drive: 0.0,
            brake: false,
            elevation: 45.0_f32.to_radians(),
            facing: 1.0,
            power: (cannon::MIN_POWER + cannon::MAX_POWER) * 0.5,
            fire: false,
            target: None,
        }
    }
}

/// The tank whose cannon fired a round, the side that tank fights for, which
/// the round's hits name, and the shot whose record the round's flight fills.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TankRound {
    pub tank: TankId,
    pub allegiance: Allegiance,
    pub shot: TankShotId,
}

#[derive(Debug, Clone)]
struct Tank {
    assembly: RoverAssembly,
    frame: Frame,
    phase: TankPhase,
    /// Fixed at activation. A live defender never changes sides.
    allegiance: Allegiance,
    /// What is left of its armor, out of [`TANK_HEALTH`].
    health: f32,
    last_damage: Option<TankDamage>,
    command: TankCommand,
    blocked: bool,
    gravity: [Vec2; 3],
    /// The tick its cannon has reloaded by.
    reloaded: u64,
    /// The tank's guard, while the game gives it one.
    guard: Option<Box<guard::Guard>>,
    lease: TankLease,
}

impl Tank {
    /// Which way is up where the tank stands: against the gravity its
    /// chassis felt in the last step, or the hull's up if it felt none.
    fn up(&self, angle: f32) -> Vec2 {
        let gravity = self.gravity[0];
        if gravity.length_squared() > 0.0 {
            -gravity.normalized()
        } else {
            Vec2::Y.rotate_radians(angle)
        }
    }

    /// The way the barrel points as the tank's command aims it, and the
    /// barrel, on a chassis at `position` turned `angle`.
    fn barrel(&self, position: Vec2, angle: f32) -> (Vec2, Barrel) {
        let direction =
            cannon::direction(self.command.elevation, self.command.facing, self.up(angle));
        (direction, Barrel::new(position, angle, direction))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TankSnapshot {
    pub id: TankId,
    pub phase: TankPhase,
    pub allegiance: Allegiance,
    /// Out of [`TANK_HEALTH`].
    pub health: f32,
    /// Fraction of the load-bearing frame intact.
    pub frame_integrity: f32,
    pub last_damage: Option<TankDamage>,
    pub command: TankCommand,
    /// Who commands the tank.
    pub lease: TankLease,
    pub assembly: RoverSnapshot,
    /// The barrel's pivot.
    pub mount_position: Vec2,
    pub mount_velocity: Vec2,
    pub muzzle_position: Vec2,
    pub muzzle_direction: Vec2,
    /// The barrel holds its aim as the hull turns, so its muzzle moves as its
    /// pivot does.
    pub muzzle_velocity: Vec2,
    pub mount_angular_velocity: f32,
    pub drive_blocked: bool,
    pub local_gravity: Vec2,
    /// Which way is up where the tank stands, which the barrel's elevation is
    /// measured from: against the gravity its chassis felt in the last step,
    /// or the hull's up if it felt none.
    pub up: Vec2,
    pub body_gravity: [Vec2; 3],
    pub support: Option<SurfaceContact>,
}

/// Counts of explicit tank control work, of every tank together, in the most
/// recent host step. Sight lines told after that step, before the next one
/// begins, count with it. Snapshot/presentation queries are outside this
/// control budget.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TankWork {
    pub queries: usize,
    pub contacts: usize,
    pub spatial_traversal: usize,
    pub spatial_exhaustions: usize,
    /// Underlying pairs, manifolds and contacts visited before filtering.
    pub contact_traversal: usize,
    /// Casts along a barrel as a tank fires: one for each shot fired.
    pub barrel_casts: usize,
    /// Casts along the sight lines that tanks looked along: one for each
    /// [`Sight`] told.
    pub sight_casts: usize,
    /// Plans that tanks' guards made: one for each guard whose turn it was.
    pub guard_plans: usize,
}

/// Most recent placement attempt, including rejected admission.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TankAdmissionWork {
    pub traversal: usize,
    pub exhausted: bool,
    pub capacity_rejected: bool,
}

/// Measured host integration counts, separate from support-query work.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TankStepAudit {
    pub physics_steps: u64,
    pub gravity_applications: usize,
    pub gravity_bodies: usize,
    pub duplicate_gravity_applications: usize,
}

/// One canonical assembly per actor. Keep this collection paired with its host world.
/// Removal and clearing never rewind identity allocation, so stale commands cannot
/// address a replacement actor. Clone only together with the host physics world.
#[derive(Debug, Clone, Default)]
pub struct Tanks {
    actors: BTreeMap<TankId, Tank>,
    pub(super) drive_probe: Option<DriveProbe>,
    pub(super) frame_probe: Option<Box<FrameProbe>>,
    next_id: u64,
    /// How many shots the tanks have fired, which names the next. Removal and
    /// clearing never rewind it either.
    shots_fired: u64,
    /// The records of the tanks' shots, by shot: each round in flight, and
    /// the last [`ENDED_SHOTS`] of each live tank's shots to end.
    shots: BTreeMap<TankShotId, TankShot>,
    work: TankWork,
    admission: TankAdmissionWork,
    audit: TankStepAudit,
    gravity_counts: BTreeMap<BodyId, usize>,
}

/// One crewed tank in a traction trial. The route query still runs for
/// both settings so the instrument can compare its advice to wheel motion.
#[derive(Debug, Clone, Copy)]
pub(super) struct DriveProbe {
    pub id: TankId,
    pub direct: bool,
    pub refused: bool,
    pub motor: RoverControl,
}

/// Optional lab instrument. Keep the reading even on a step that removes
/// this actor. Reading the compression probe a second time would lose it.
#[derive(Debug, Clone)]
pub(super) struct FrameProbe {
    pub id: TankId,
    pub support: FrameSupport,
    pub load: Option<FrameLoad>,
    pub integrity: f32,
}

impl Tanks {
    /// Starts counting the sight lines that tanks look along in a step.
    pub(crate) fn begin_sight_step(&mut self) {
        self.work.sight_casts = 0;
    }

    pub(crate) fn begin_gravity_step(&mut self) {
        self.gravity_counts.clear();
        self.audit.gravity_applications = 0;
        self.audit.gravity_bodies = 0;
        self.audit.duplicate_gravity_applications = 0;
    }

    pub(crate) fn record_physics_step(&mut self) {
        self.audit.physics_steps += 1;
    }

    pub(crate) fn record_gravity(&mut self, body: BodyId, acceleration: Vec2) {
        let count = self.gravity_counts.entry(body).or_default();
        *count += 1;
        self.audit.gravity_applications += 1;
        self.audit.duplicate_gravity_applications += usize::from(*count > 1);
        self.audit.gravity_bodies = self.gravity_counts.len();
        for tank in self.actors.values_mut() {
            if let Some(index) = tank
                .assembly
                .bodies()
                .iter()
                .position(|candidate| *candidate == body)
            {
                tank.gravity[index] = acceleration;
                break;
            }
        }
    }

    pub(crate) fn bodies(&self) -> Vec<BodyId> {
        self.actors
            .values()
            .flat_map(|tank| tank.assembly.bodies())
            .collect()
    }

    pub fn ids(&self) -> impl Iterator<Item = TankId> + '_ {
        self.actors.keys().copied()
    }

    /// The live tank whose physics entity has the value `entity`.
    pub(crate) fn by_entity(&self, entity: u64) -> Option<TankId> {
        TankId::of_entity(entity).filter(|id| self.actors.contains_key(id))
    }

    /// Tank `id`'s chassis, which carries its motion.
    pub(crate) fn chassis_body(&self, id: TankId) -> Option<BodyId> {
        Some(self.actors.get(&id)?.assembly.bodies()[0])
    }

    /// Where tank `id`'s chassis is, and the side it fights for: what its hits
    /// need to draw their sparks.
    pub(crate) fn chassis(&self, physics: &PhysicsWorld, id: TankId) -> Option<(Vec2, Allegiance)> {
        let tank = self.actors.get(&id)?;
        let chassis = physics.motion(tank.assembly.bodies()[0])?;
        Some((chassis.position, tank.allegiance))
    }

    /// Each live tank's entity value and health, in entity order, for the
    /// weapons and contact charges to read while they hold the physics.
    pub(crate) fn healths(&self) -> Vec<(u64, f32)> {
        self.actors
            .iter()
            .map(|(id, tank)| (id.entity(), tank.health))
            .collect()
    }

    pub(crate) fn observe_frames(&self, world: &mut PhysicsWorld) {
        for tank in self.actors.values() {
            Frame::observe(world, &tank.assembly);
        }
    }

    pub(crate) fn load_frames(&mut self, world: &mut PhysicsWorld, charges: &[ContactCharge]) {
        for (&id, tank) in &mut self.actors {
            if let Some(probe) = self.frame_probe.as_mut().filter(|p| p.id == id) {
                probe.load =
                    tank.frame
                        .advance_measured(world, &tank.assembly, charges, 1., probe.support);
                probe.integrity = tank.frame.integrity();
            } else {
                tank.frame.advance(world, &tank.assembly, charges, 1.0);
            }
        }
    }

    /// Preserve an earlier lethal hit in this step. A collapse ends a
    /// surviving tank without pricing the rest of its armor as impact work.
    pub(crate) fn finish_frames(&mut self, tick: u64) {
        for tank in self.actors.values_mut() {
            if tank.frame.failed() && tank.health > 0.0 {
                tank.last_damage = Some(TankDamage {
                    tick,
                    cause: TankDamageCause::Crush,
                    amount: std::mem::take(&mut tank.health),
                    source: None,
                });
            }
        }
    }

    /// Takes `hit.amount` from tank `id`'s health, never more than it has,
    /// and records and returns what it took. A hit that takes nothing, or
    /// whose amount is not a finite number, records nothing.
    pub(crate) fn damage(&mut self, id: TankId, hit: TankDamage) -> f32 {
        let Some(tank) = self.actors.get_mut(&id) else {
            return 0.0;
        };
        if !hit.amount.is_finite() {
            return 0.0;
        }
        let amount = hit.amount.min(tank.health);
        if amount <= 0.0 {
            return 0.0;
        }
        tank.health -= amount;
        tank.last_damage = Some(TankDamage { amount, ..hit });
        amount
    }

    pub(crate) fn operational(&self, id: TankId) -> bool {
        self.actors.get(&id).is_some_and(|t| t.phase.operational())
    }

    /// Each live defender's chassis, its colliders with the chassis's first, and
    /// its allegiance: what the surface presence gate needs to count it (#234).
    pub(crate) fn ground_forces(
        &self,
    ) -> impl Iterator<Item = (BodyId, [ColliderId; 3], Allegiance)> + '_ {
        self.actors
            .values()
            .filter(|tank| tank.phase.operational())
            .map(|tank| {
                let [left, right] = tank.assembly.wheel_colliders();
                (
                    tank.assembly.bodies()[0],
                    [tank.assembly.chassis_collider(), left, right],
                    tank.allegiance,
                )
            })
    }

    pub fn len(&self) -> usize {
        self.actors.len()
    }

    pub fn is_empty(&self) -> bool {
        self.actors.is_empty()
    }

    pub fn insert(
        &mut self,
        physics: &mut PhysicsWorld,
        pose: RoverSpawnPose,
        spec: RoverSpec,
        allegiance: Allegiance,
    ) -> Option<TankId> {
        self.insert_in_phase(
            physics,
            pose,
            spec,
            allegiance,
            TankPhase::Operational { built_at: None },
        )
    }

    fn insert_in_phase(
        &mut self,
        physics: &mut PhysicsWorld,
        pose: RoverSpawnPose,
        spec: RoverSpec,
        allegiance: Allegiance,
        phase: TankPhase,
    ) -> Option<TankId> {
        if self.len() >= MAX_TANKS {
            return None;
        }
        let next = self.next_id.checked_add(1)?;
        let entity = PhysicsId::new(ENTITY_BASE.checked_add(next)?);
        let assembly = RoverAssembly::insert_at(physics, entity, pose, spec)?;
        let id = TankId(next);
        self.next_id = next;
        self.actors.insert(
            id,
            Tank {
                assembly,
                frame: Frame::default(),
                allegiance,
                phase,
                health: TANK_HEALTH,
                last_damage: None,
                command: TankCommand {
                    brake: !phase.operational(),
                    ..TankCommand::default()
                },
                blocked: false,
                gravity: [Vec2::ZERO; 3],
                reloaded: 0,
                guard: None,
                lease: TankLease::Ai,
            },
        );
        Some(id)
    }

    /// Apply source-independent motor intent; no simulation step or gravity is applied.
    /// Each value is held to its range, and a command with a value that is
    /// not a finite number is refused. The tank refuses commands during
    /// assembly and while a pilot holds its lease.
    pub fn command(
        &mut self,
        physics: &mut PhysicsWorld,
        id: TankId,
        command: TankCommand,
    ) -> bool {
        self.command_for(physics, id, TankLease::Ai, command)
    }

    pub(crate) fn current_command(&self, id: TankId) -> Option<TankCommand> {
        Some(self.actors.get(&id)?.command)
    }

    pub(crate) fn command_for(
        &mut self,
        physics: &mut PhysicsWorld,
        id: TankId,
        lease: TankLease,
        command: TankCommand,
    ) -> bool {
        let values = [
            command.drive,
            command.elevation,
            command.facing,
            command.power,
        ];
        if !values.iter().all(|value| value.is_finite()) {
            return false;
        }
        let Some(tank) = self.actors.get_mut(&id) else {
            return false;
        };
        if !tank.phase.operational()
            || tank.lease != lease
            || matches!(lease, TankLease::Boarding(_))
        {
            return false;
        }
        let max_elevation = match lease {
            TankLease::Crewed(_) => std::f32::consts::FRAC_PI_2,
            _ => cannon::MAX_ELEVATION,
        };
        let command = TankCommand {
            drive: command.drive.clamp(-1.0, 1.0),
            elevation: command
                .elevation
                .clamp(cannon::MIN_ELEVATION, max_elevation),
            facing: if command.facing >= 0.0 { 1.0 } else { -1.0 },
            power: command.power.clamp(cannon::MIN_POWER, cannon::MAX_POWER),
            ..command
        };
        if !tank.assembly.set_control(
            physics,
            RoverControl {
                throttle: command.drive,
                brake: command.brake,
            },
        ) {
            return false;
        }
        tank.command = command;
        true
    }

    pub(crate) fn wheel_colliders(&self, id: TankId) -> Option<[ColliderId; 2]> {
        Some(self.actors.get(&id)?.assembly.wheel_colliders())
    }

    pub fn snapshot(&self, physics: &PhysicsWorld, id: TankId) -> Option<TankSnapshot> {
        let tank = self.actors.get(&id)?;
        let assembly = tank.assembly.snapshot_bounded(physics, CONTACT_BUDGET)?;
        let (muzzle_direction, barrel) =
            tank.barrel(assembly.chassis.position, assembly.chassis.angle);
        let mount_velocity = physics.velocity_at_point(tank.assembly.bodies()[0], barrel.pivot)?;
        let remaining = std::cell::Cell::new(CONTACT_BUDGET);
        Some(TankSnapshot {
            id,
            phase: tank.phase,
            allegiance: tank.allegiance,
            health: tank.health,
            frame_integrity: tank.frame.integrity(),
            last_damage: tank.last_damage,
            command: tank.command,
            lease: tank.lease,
            drive_blocked: tank.blocked,
            local_gravity: tank.gravity[0],
            up: tank.up(assembly.chassis.angle),
            body_gravity: tank.gravity,
            support: tank
                .assembly
                .wheel_colliders()
                .into_iter()
                .flat_map(|c| physics.surface_contacts_bounded(c, &remaining))
                .find(|c| {
                    c.normal.dot(Vec2::Y.rotate_radians(assembly.chassis.angle)) > SUPPORT_NORMAL
                        && c.separation <= SUPPORT_GAP
                }),
            mount_position: barrel.pivot,
            mount_velocity,
            muzzle_position: barrel.muzzle,
            muzzle_velocity: mount_velocity,
            mount_angular_velocity: assembly.chassis.angular_velocity,
            muzzle_direction,
            assembly,
        })
    }

    /// Bounded lookahead in the current contact frame. Refusal only changes motor
    /// intent: no pose correction, teleport, or artificial ground is introduced.
    pub(crate) fn prepare_controls(&mut self, physics: &mut PhysicsWorld, dirty: bool) {
        // The step's sighting, guards and firing came first, and their work
        // stays counted.
        self.work = TankWork {
            barrel_casts: self.work.barrel_casts,
            sight_casts: self.work.sight_casts,
            guard_plans: self.work.guard_plans,
            ..TankWork::default()
        };
        for tank in self.actors.values_mut() {
            // A build has only a parking brake. Its own support check
            // samples the integrated contacts once, after the solve.
            if !tank.phase.operational() {
                tank.assembly.set_control(
                    physics,
                    RoverControl {
                        throttle: 0.,
                        brake: true,
                    },
                );
                continue;
            }
            let Some(chassis) = physics.motion(tank.assembly.bodies()[0]) else {
                continue;
            };
            let up = Vec2::Y.rotate_radians(chassis.angle);
            let remaining = std::cell::Cell::new(CONTACT_BUDGET);
            let supports: Vec<_> = tank
                .assembly
                .wheel_colliders()
                .into_iter()
                .flat_map(|c| physics.surface_contacts_bounded(c, &remaining))
                .inspect(|_| self.work.contacts += 1)
                .filter(|c| c.normal.dot(up) > SUPPORT_NORMAL && c.separation <= SUPPORT_GAP)
                .collect();
            // A wheel on loose grains has several different point normals.
            // Their actual contact frame avoids extrapolating one grain's flank
            // across the whole route. Apply the gravity slope limit to this frame.
            let support = supports.first().copied().map(|mut support| {
                let normal = supports.iter().fold(Vec2::ZERO, |sum, c| sum + c.normal);
                support.normal = normal.normalized();
                let right = Vec2::new(up.y, -up.x);
                let left = supports
                    .iter()
                    .min_by(|a, b| a.position.dot(right).total_cmp(&b.position.dot(right)))
                    .unwrap();
                let rightmost = supports
                    .iter()
                    .max_by(|a, b| a.position.dot(right).total_cmp(&b.position.dot(right)))
                    .unwrap();
                let span = rightmost.position - left.position;
                if span.dot(right) > 2.0 {
                    let frame_normal = Vec2::new(-span.y, span.x).normalized();
                    if frame_normal.dot(support.normal) > 0.85 {
                        support.normal = frame_normal;
                    }
                }
                support.position = supports.iter().fold(Vec2::ZERO, |sum, c| sum + c.position)
                    / supports.len() as f32;
                support
            });
            self.work.contact_traversal += CONTACT_BUDGET - remaining.get();
            // Only a tank that drives needs its route checked, and the check
            // scans every collider in the world.
            let safe = tank.command.drive != 0.0
                && !dirty
                && remaining.get() > 0
                && support.is_some_and(|support| {
                    if support.normal.dot(-tank.gravity[0].normalized()) < SUPPORT_NORMAL {
                        return false;
                    }
                    let tangent = Vec2::new(support.normal.y, -support.normal.x);
                    let relative = chassis.linear_velocity - support.velocity;
                    let ahead = tangent
                        * tank.command.drive.signum()
                        * (3.5 + relative.dot(tangent).abs() * 0.5);
                    let options = RayCastOptions {
                        max_distance: 3.0,
                        collision_groups: super::physics::tank_material_groups(),
                        exclude_entity: Some(tank.assembly.entity()),
                        ..Default::default()
                    };
                    let origin = support.position + ahead + support.normal;

                    // Include the undercarriage above the admitted step height.
                    // A chassis-only envelope misses low solid obstacles that the
                    // wheels can otherwise climb despite the route refusal limit.
                    let spec = super::physics::tank_spec();
                    let chassis_height = (chassis.position - support.position).dot(support.normal);
                    let top = chassis_height + spec.chassis_half_height;
                    let radius = ((top - STEP_HEIGHT) * 0.5).max(0.01);
                    let center = chassis.position
                        + ahead
                        + support.normal * ((top + STEP_HEIGHT) * 0.5 - chassis_height);
                    let mut budget = SPATIAL_BUDGET;
                    let mut normal_sum = Vec2::ZERO;
                    let mut route_safe = true;
                    // Sample a narrow footprint rather than treating one grain
                    // flank as the slope of the entire route. Every sample must
                    // retain material within the step limit and solid clearance.
                    for offset in [-0.125, 0.0, 0.125] {
                        self.work.queries += 2;
                        let result = physics.tank_route_query(
                            origin + tangent * offset,
                            -support.normal,
                            options,
                            center,
                            chassis.angle - std::f32::consts::FRAC_PI_2,
                            (spec.chassis_half_width - radius).max(0.0),
                            radius,
                            super::physics::tank_clearance_groups(),
                            &mut budget,
                        );
                        match result {
                            Ok((Some(hit), true))
                                if (hit.point - support.position).dot(support.normal).abs()
                                    <= STEP_HEIGHT =>
                            {
                                normal_sum += hit.normal;
                            }
                            Err(()) => {
                                self.work.spatial_exhaustions += 1;
                                route_safe = false;
                                break;
                            }
                            _ => {
                                route_safe = false;
                                break;
                            }
                        }
                    }
                    self.work.spatial_traversal += SPATIAL_BUDGET - budget;
                    route_safe && normal_sum.normalized().dot(support.normal) > 0.85
                });
            tank.blocked = tank.command.drive != 0.0 && !safe;
            let mut probe = self.drive_probe.as_mut().filter(|p| {
                tank.assembly.entity().value() == p.id.entity()
                    && matches!(tank.lease, TankLease::Crewed(_))
            });
            if let Some(p) = probe.as_mut() {
                p.refused = tank.blocked;
                tank.blocked &= !p.direct;
            }
            let motor = RoverControl {
                throttle: if tank.blocked {
                    0.0
                } else {
                    tank.command.drive
                },
                brake: tank.command.brake || tank.blocked,
            };
            if let Some(p) = probe {
                p.motor = motor;
            }
            tank.assembly.set_control(physics, motor);
        }
    }

    /// The side tank `id` fights for.
    pub fn allegiance(&self, id: TankId) -> Option<Allegiance> {
        Some(self.actors.get(&id)?.allegiance)
    }

    /// Tank `id`'s health, out of [`TANK_HEALTH`].
    pub fn health(&self, id: TankId) -> Option<f32> {
        Some(self.actors.get(&id)?.health)
    }

    /// Who commands tank `id`.
    pub fn lease(&self, id: TankId) -> Option<TankLease> {
        Some(self.actors.get(&id)?.lease)
    }

    /// Leases tank `id` to the pilot that `lease` names, if the tank is under
    /// its own control or that pilot holds it already. On transfer,
    /// the tank holds its brake, stops driving and releases its
    /// trigger, keeping its aim. Its guard, if it has one, drops the move it
    /// was making and counts the tank still afresh. False if there is no
    /// such tank, `lease` names no pilot, another pilot holds the tank, or
    /// its wheels can't take the brake.
    pub(crate) fn lease_to(
        &mut self,
        physics: &mut PhysicsWorld,
        id: TankId,
        lease: TankLease,
    ) -> bool {
        let Some(pilot) = lease.pilot() else {
            return false;
        };
        let Some(tank) = self.actors.get_mut(&id) else {
            return false;
        };
        if !tank.phase.operational() || tank.lease.pilot().is_some_and(|holder| holder != pilot) {
            return false;
        }
        let control = RoverControl {
            throttle: 0.0,
            brake: true,
        };
        if !tank.assembly.set_control(physics, control) {
            return false;
        }
        tank.command = TankCommand {
            drive: 0.0,
            brake: true,
            fire: false,
            target: None,
            ..tank.command
        };
        if let Some(guard) = &mut tank.guard {
            guard.interrupt();
        }
        tank.lease = lease;
        true
    }

    /// Returns tank `id` to its own control, if `pilot` holds it, and else
    /// changes nothing. The tank holds its brake until its control commands
    /// it.
    pub(crate) fn release_lease(&mut self, id: TankId, pilot: SpacelingId) -> bool {
        let Some(tank) = self.actors.get_mut(&id) else {
            return false;
        };
        if tank.lease.pilot() != Some(pilot) {
            return false;
        }
        tank.command.drive = 0.0;
        tank.command.brake = true;
        tank.command.fire = false;
        tank.command.target = None;
        tank.lease = TankLease::Ai;
        true
    }

    /// Takes tank `id` out of the world, unless a pilot holds its lease. Its
    /// ended shots' records go with it, and its rounds in flight keep theirs
    /// until they end.
    pub fn remove(&mut self, physics: &mut PhysicsWorld, id: TankId) -> bool {
        if self
            .actors
            .get(&id)
            .is_none_or(|tank| tank.lease != TankLease::Ai)
        {
            return false;
        }
        let Some(tank) = self.actors.remove(&id) else {
            return false;
        };
        self.forget_ended_shots(id);
        tank.assembly.remove(physics)
    }

    /// Takes each failed tank out of the world and returns its
    /// wreck. A tank leaves once, and nothing replaces it. Its ended shots'
    /// records go with it, and its rounds in flight keep theirs until they
    /// end.
    pub(crate) fn remove_failed(&mut self, physics: &mut PhysicsWorld) -> Vec<Wreck> {
        let failed: Vec<_> = self
            .actors
            .iter()
            .filter(|(_, tank)| tank.health <= 0.0)
            .map(|(&id, _)| id)
            .collect();
        let mut wrecks = Vec::with_capacity(failed.len());
        for id in failed {
            let tank = self.actors.remove(&id).expect("each failed tank is live");
            self.forget_ended_shots(id);
            let bodies = tank
                .assembly
                .bodies()
                .map(|body| Some((physics.motion(body)?, physics.body_mass(body)?)));
            tank.assembly.remove(physics);
            let damage = tank
                .last_damage
                .expect("only a recorded hit lowers a tank's health");
            wrecks.push(Wreck {
                loss: TankLoss {
                    id,
                    phase: tank.phase,
                    allegiance: tank.allegiance,
                    damage,
                    chassis: bodies[0].map(|(motion, _)| motion),
                },
                bodies: match bodies {
                    [Some(chassis), Some(left), Some(right)] => Some([chassis, left, right]),
                    _ => None,
                },
            });
        }
        wrecks
    }

    /// Takes every tank out of the world, and drops every shot's record. A
    /// round still in flight flies on without one. No pilot may hold a tank
    /// as they go.
    pub fn clear(&mut self, physics: &mut PhysicsWorld) {
        debug_assert!(
            self.actors.values().all(|tank| tank.lease == TankLease::Ai),
            "a pilot holds a tank being cleared"
        );
        for (_, tank) in std::mem::take(&mut self.actors) {
            tank.assembly.remove(physics);
        }
        self.shots.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_core::Vec2;
    use engine_rapier::world::PhysicsWorldConfig;

    fn pose(x: f32) -> RoverSpawnPose {
        RoverSpawnPose {
            wheel_center: Vec2::new(x, 0.0),
            up_angle: std::f32::consts::FRAC_PI_2,
        }
    }

    fn host_step(state: &mut super::super::SpacewarsState) {
        use engine_common::Scenario;
        super::super::SpacewarsScenario::step(
            state,
            &[],
            std::time::Duration::from_secs_f32(1.0 / 60.0),
        );
    }

    #[test]
    fn moving_material_drive_and_brake_trace() {
        for mode in [
            None,
            Some(engine_common::DirtMode::Round),
            Some(engine_common::DirtMode::Angular),
        ] {
            let mut state = super::super::SpacewarsScenario::init_tank_proving_ground(42);
            state.ships[0].position = Vec2::new(700.0, 700.0);
            state.ships[1].position = Vec2::new(800.0, 500.0);
            if let Some(mode) = mode {
                state
                    .enable_loose_terrain(super::super::surface_sortie::dirt_config(mode))
                    .unwrap();
            }
            host_step(&mut state);
            let a = state
                .place_tank(
                    Vec2::new(496.0, 565.0),
                    -Vec2::Y,
                    Allegiance::INITIAL_GOVERNMENT,
                )
                .unwrap();
            host_step(&mut state);
            let b = state
                .place_tank(
                    Vec2::new(435.0, 500.0),
                    Vec2::X,
                    Allegiance::INITIAL_GOVERNMENT,
                )
                .unwrap();
            state.command_tank(
                a,
                TankCommand {
                    brake: true,
                    ..Default::default()
                },
            );
            state.command_tank(
                b,
                TankCommand {
                    brake: true,
                    ..Default::default()
                },
            );
            for _ in 0..90 {
                host_step(&mut state);
            }
            for (phase, command) in [
                (
                    "drive",
                    TankCommand {
                        drive: 1.0,
                        ..Default::default()
                    },
                ),
                (
                    "brake",
                    TankCommand {
                        brake: true,
                        ..Default::default()
                    },
                ),
            ] {
                state.command_tank(a, command);
                let mut speed_sum = [0.0; 2];
                let mut samples = [0; 2];
                for tick in 0..120 {
                    state.planets[0].position += Vec2::X * (0.3 / 60.0);
                    host_step(&mut state);
                    for (i, id) in [a, b].into_iter().enumerate() {
                        let s = state.tank_snapshot(id).unwrap();
                        let speed = s.support.map(|c| {
                            (s.assembly.chassis.linear_velocity - c.velocity)
                                .dot(Vec2::new(c.normal.y, -c.normal.x))
                        });
                        if tick >= 60 {
                            if let Some(speed) = speed {
                                speed_sum[i] += speed;
                                samples[i] += 1;
                            }
                        }
                        if tick % 30 == 0 || tick == 119 {
                            eprintln!(
                                "{mode:?} {phase} {tick} tank={i}: {:?} speed={speed:?} blocked={}",
                                s.assembly.chassis.position, s.drive_blocked
                            );
                        }
                    }
                }
                assert!(
                    samples.into_iter().all(|n| n >= 50),
                    "sustained real material contacts required: {samples:?}"
                );
                let mean = [
                    speed_sum[0] / samples[0] as f32,
                    speed_sum[1] / samples[1] as f32,
                ];
                if phase == "drive" {
                    assert!(mean[0] > 1.0, "successful independent drive: {mean:?}");
                } else {
                    assert!(mean[0].abs() < 0.8, "support-relative brake: {mean:?}");
                }
                assert!(
                    mean[1].abs() < 0.8,
                    "other tank must remain braked: {mean:?}"
                );
            }
        }
    }

    #[test]
    fn material_gap_refusal_keeps_real_support_and_inertia() {
        use engine_terrain::{Brush, EditMode, TerrainEdit};
        let mut state = super::super::SpacewarsScenario::init_tank_proving_ground(42);
        state.ships[0].position = Vec2::new(700.0, 700.0);
        host_step(&mut state);
        let id = state
            .place_tank(
                Vec2::new(500.0, 565.0),
                -Vec2::Y,
                Allegiance::INITIAL_GOVERNMENT,
            )
            .unwrap();
        state.command_tank(
            id,
            TankCommand {
                brake: true,
                ..Default::default()
            },
        );
        for _ in 0..90 {
            host_step(&mut state);
        }
        let before = state.tank_snapshot(id).unwrap();
        let planet = state.planets[0];
        let contact = before.support.expect("supported before planning gap");
        let tangent = Vec2::new(contact.normal.y, -contact.normal.x);
        let local = (contact.position + tangent * 7.0 - planet.position)
            .rotate_radians(-planet.wrapper_angle);
        let center = state
            .planet_terrain(0)
            .unwrap()
            .local_to_cell(local)
            .unwrap();
        state
            .queue_planet_edit(
                0,
                TerrainEdit {
                    brush: Brush::Circle { center, radius: 3 },
                    mode: EditMode::Remove,
                },
            )
            .unwrap();
        state.command_tank(
            id,
            TankCommand {
                drive: 1.0,
                ..Default::default()
            },
        );
        let mut blocked = 0;
        let mut supported = 0;
        for tick in 0..180 {
            host_step(&mut state);
            let s = state.tank_snapshot(id).unwrap();
            blocked += usize::from(s.drive_blocked);
            supported += usize::from(s.support.is_some());
            if tick % 30 == 0 {
                eprintln!(
                    "gap {tick}: {:?} blocked={} support={}",
                    s.assembly.chassis.position,
                    s.drive_blocked,
                    s.support.is_some()
                );
            }
        }
        assert!(blocked > 30, "must refuse unsafe route");
        assert!(supported > 150, "must retain actual ground: {supported}");
        let after = state.tank_snapshot(id).unwrap();
        assert!((after.assembly.chassis.position - state.planets[0].position).length() > 58.0);
    }

    #[test]
    fn host_material_placement_two_bearings_pause_clone_replay_and_cleanup() {
        use engine_common::Scenario;
        let mut state = super::super::SpacewarsScenario::init_tank_proving_ground(42);
        // No stale spatial index may authorize placement.
        assert!(
            state
                .place_tank(
                    Vec2::new(500.0, 565.0),
                    -Vec2::Y,
                    Allegiance::INITIAL_GOVERNMENT
                )
                .is_none()
        );
        host_step(&mut state);
        let a = state
            .place_tank(
                Vec2::new(500.0, 565.0),
                -Vec2::Y,
                Allegiance::INITIAL_GOVERNMENT,
            )
            .expect("top material placement");
        host_step(&mut state);
        let b = state
            .place_tank(
                Vec2::new(435.0, 500.0),
                Vec2::X,
                Allegiance::INITIAL_GOVERNMENT,
            )
            .expect("side material placement");
        host_step(&mut state);
        assert_ne!(a, b);
        assert!(matches!(
            super::super::physics::classify_entity(state.physics.tanks.bodies()[0].entity),
            Some(super::super::physics::MechanicalEntity::Tank(_))
        ));
        let before = state.tank_snapshot(a).unwrap();
        assert!(before.local_gravity.y < 0.0);
        assert!(state.tank_snapshot(b).unwrap().local_gravity.x > 0.0);
        assert!(
            state
                .place_tank(
                    before.assembly.chassis.position + Vec2::Y * 5.0,
                    -Vec2::Y,
                    Allegiance::INITIAL_GOVERNMENT
                )
                .is_none()
        );
        super::super::SpacewarsScenario::step(&mut state, &[], std::time::Duration::ZERO);
        assert_eq!(state.tank_snapshot(a).unwrap(), before);
        state.command_tank(
            a,
            TankCommand {
                drive: 1.0,
                elevation: 0.3,
                facing: -1.0,
                ..Default::default()
            },
        );
        state.command_tank(
            b,
            TankCommand {
                brake: true,
                ..Default::default()
            },
        );
        let mut restored = state.clone();
        let bytes = state.physics.world.snapshot_bytes().unwrap();
        restored.physics.world = PhysicsWorld::from_snapshot_bytes(&bytes).unwrap();
        assert_eq!(state.tank_snapshot(a), restored.tank_snapshot(a));
        assert_eq!(state.tank_snapshot(b), restored.tank_snapshot(b));
        for _ in 0..90 {
            let steps = state.tank_step_audit().physics_steps;
            host_step(&mut state);
            let audit = state.tank_step_audit();
            assert_eq!(audit.physics_steps, steps + 1);
            assert_eq!(audit.gravity_applications, 6);
            assert_eq!(audit.gravity_bodies, 6);
            assert_eq!(audit.duplicate_gravity_applications, 0);
            assert!(state.tank_work().queries <= 12);
            assert!(state.tank_work().contacts <= 256);
            assert!(state.tank_work().contact_traversal <= 256);
            host_step(&mut restored);
        }
        assert_eq!(state.tank_snapshot(a), restored.tank_snapshot(a));
        assert_eq!(state.tank_snapshot(b), restored.tank_snapshot(b));
        let bodies = state.physics.world.body_count();
        let joints = state.physics.world.joint_count();
        let colliders = state.physics.world.collider_count();
        let entities = state.physics.world.entity_count();
        state.clear_tanks();
        assert_eq!(state.physics.world.joint_count(), joints - 4);
        assert_eq!(state.physics.world.collider_count(), colliders - 6);
        assert_eq!(state.physics.world.entity_count(), entities - 2);
        assert_eq!(state.physics.world.body_count(), bodies - 6);
        assert_eq!(state.tank_ids().count(), 0);
        assert!(state.tank_snapshot(a).is_none());
    }

    #[test]
    fn queued_material_cut_removes_support_and_tank_falls_without_frame_glue() {
        use engine_terrain::{Brush, EditMode, TerrainEdit};
        let mut state = super::super::SpacewarsScenario::init_tank_proving_ground(42);
        host_step(&mut state);
        let id = state
            .place_tank(
                Vec2::new(500.0, 565.0),
                -Vec2::Y,
                Allegiance::INITIAL_GOVERNMENT,
            )
            .unwrap();
        for _ in 0..60 {
            host_step(&mut state);
        }
        let before = state.tank_snapshot(id).unwrap();
        assert!(
            before.support.is_some(),
            "tank must contact material before cut"
        );
        let planet = state.planets[0];
        let local = (before.assembly.chassis.position - planet.position)
            .rotate_radians(-planet.wrapper_angle);
        let center = state
            .planet_terrain(0)
            .unwrap()
            .local_to_cell(local)
            .unwrap();
        state
            .queue_planet_edit(
                0,
                TerrainEdit {
                    brush: Brush::Circle { center, radius: 10 },
                    mode: EditMode::Remove,
                },
            )
            .unwrap();
        host_step(&mut state);
        assert!(state.terrain_removed_cells() > 0);
        let mut lost_support = false;
        for _ in 0..8 {
            host_step(&mut state);
            lost_support |= state.tank_snapshot(id).unwrap().support.is_none();
        }
        assert!(lost_support);
        // Half a second after the cut, the ground's pull has dropped it about
        // 2 units.
        for _ in 0..21 {
            host_step(&mut state);
        }
        let after = state.tank_snapshot(id).unwrap();
        let radial = (before.assembly.chassis.position - planet.position).normalized();
        assert!(
            (after.assembly.chassis.position - before.assembly.chassis.position).dot(radial) < -1.0
        );
    }

    #[test]
    fn unsupported_host_tank_retains_inertia_and_receives_gravity_once() {
        let mut state = super::super::SpacewarsScenario::init_tank_proving_ground(42);
        host_step(&mut state);
        let id = state
            .place_tank(
                Vec2::new(500.0, 565.0),
                -Vec2::Y,
                Allegiance::INITIAL_GOVERNMENT,
            )
            .unwrap();
        // Remove the actual supporting material body, retaining the gravity source.
        state
            .physics
            .world
            .remove_entity(super::super::physics::planet_entity(0));
        let before = state.tank_snapshot(id).unwrap().assembly.chassis;
        // The tank keeps the motion it took from the turning ground.
        let bodies = state.physics.tanks.bodies();
        let started: Vec<Vec2> = bodies
            .iter()
            .map(|body| state.physics.world.motion(*body).unwrap().linear_velocity)
            .collect();
        host_step(&mut state);
        let after = state.tank_snapshot(id).unwrap();
        let dt = 1.0 / 60.0;
        assert!(!after.drive_blocked);
        assert!(after.support.is_none());
        assert!(after.assembly.chassis.position.y < before.position.y);
        // Suspension transfers momentum between bodies. Compare total assembly
        // momentum, allowing only the assembly's small ordinary damping loss.
        let mut expected = Vec2::ZERO;
        let mut measured = Vec2::ZERO;
        let mut mass = 0.0;
        for (index, body) in bodies.iter().enumerate() {
            let m = state.physics.world.body_mass(*body).unwrap();
            expected += (started[index] + after.body_gravity[index] * dt) * m;
            measured += state.physics.world.motion(*body).unwrap().linear_velocity * m;
            mass += m;
        }
        assert!(
            ((measured - expected) / mass).length() < 0.02,
            "{measured:?} {expected:?}"
        );
        assert!(after.assembly.chassis.angle.abs() < 0.01);
    }

    /// A tank placed on the proving ground, whose planet turns, starts moving
    /// as the ground under it does: each of its bodies with the planet's
    /// velocity at the body's center of mass, and the planet's spin. Braked,
    /// it holds where it was put, and goes nowhere along the ground.
    #[test]
    fn a_placed_tank_moves_with_the_turning_ground_and_holds_where_put() {
        let mut state = super::super::SpacewarsScenario::init_tank_proving_ground(42);
        host_step(&mut state);
        let id = state
            .place_tank(
                Vec2::new(500.0, 565.0),
                -Vec2::Y,
                Allegiance::INITIAL_GOVERNMENT,
            )
            .unwrap();
        let ground = state.physics.planet_body(0);
        let world = &state.physics.world;
        let planet = world.motion(ground).unwrap();
        assert!(planet.angular_velocity.abs() > 0.01);
        for body in state.physics.tanks.actors[&id].assembly.bodies() {
            let center = world.center_of_mass(body).unwrap();
            let carried = world.velocity_at_point(ground, center).unwrap();
            let motion = world.motion(body).unwrap();
            assert!(motion.linear_velocity.distance_to(carried) < 1.0e-5);
            assert_eq!(motion.angular_velocity, planet.angular_velocity);
        }
        let brake = TankCommand {
            brake: true,
            ..Default::default()
        };
        assert!(state.command_tank(id, brake));
        // Where the chassis stands in the planet's turning frame, and how far
        // it has gone along the ground there since it was put. Coming down
        // onto its wheels moves it only out from the planet.
        let local = |state: &super::super::SpacewarsState| {
            let planet = state.physics.world.motion(ground).unwrap();
            let chassis = state.tank_snapshot(id).unwrap().assembly.chassis;
            (chassis.position - planet.position).rotate_radians(-planet.angle)
        };
        let put = local(&state);
        let along = Vec2::new(put.y, -put.x).normalized();
        for _ in 0..210 {
            host_step(&mut state);
        }
        let moved = (local(&state) - put).dot(along).abs();
        assert!(moved < 0.05, "{moved}");
        let tank = state.tank_snapshot(id).unwrap();
        assert_eq!(tank.assembly.grounded_wheel_count(), 2);
    }

    /// A tank placed over loose material starts moving as the planet under it
    /// does, not as the loose body does, which a blast may have set spinning.
    #[test]
    fn a_tank_placed_over_loose_material_moves_with_the_planet() {
        use engine_rapier::world::{BodyRole, BodySpec, ColliderRole, ColliderSpec};
        let mut state = super::super::SpacewarsScenario::init_tank_proving_ground(42);
        host_step(&mut state);
        let origin = Vec2::new(500.0, 565.0);
        let options = RayCastOptions {
            max_distance: 20.0,
            collision_groups: super::super::physics::tank_material_groups(),
            ..Default::default()
        };
        let ground = state
            .physics
            .world
            .cast_ray(origin, -Vec2::Y, options)
            .unwrap();
        // A weightless grain of the planet's material, spinning fast, hangs
        // a unit above the ground where the tank is to be placed.
        let grain = BodyId::new(PhysicsId::new(20_000), BodyRole::PRIMARY);
        let groups = super::super::physics::terrain_spec().collision_groups;
        let collider = ColliderSpec {
            collision_groups: groups,
            solver_groups: groups,
            ..ColliderSpec::ball(ColliderId::new(grain.entity, ColliderRole::PRIMARY, 0), 0.3)
        };
        let spec = BodySpec {
            position: ground.point + ground.normal,
            linear_velocity: Vec2::new(5.0, 0.0),
            angular_velocity: 8.0,
            gravity_scale: 0.0,
            can_sleep: false,
            ..BodySpec::default()
        };
        assert!(state.physics.world.insert_body(grain, spec, &[collider]));
        host_step(&mut state);
        // The tank's ray meets the grain, not the ground.
        let met = state.physics.world.cast_ray(origin, -Vec2::Y, options);
        assert_eq!(met.unwrap().collider.entity, grain.entity);
        let id = state
            .place_tank(origin, -Vec2::Y, Allegiance::INITIAL_GOVERNMENT)
            .unwrap();
        let planet = state.physics.planet_body(0);
        let world = &state.physics.world;
        let spin = world.motion(planet).unwrap().angular_velocity;
        assert!(spin.abs() > 0.01);
        for body in state.physics.tanks.actors[&id].assembly.bodies() {
            let center = world.center_of_mass(body).unwrap();
            let carried = world.velocity_at_point(planet, center).unwrap();
            let motion = world.motion(body).unwrap();
            assert!(motion.linear_velocity.distance_to(carried) < 1.0e-5);
            assert_eq!(motion.angular_velocity, spin);
        }
    }

    #[test]
    fn bounded_admission_and_repeated_cleanup_preserve_stale_identity_safety() {
        let mut physics = PhysicsWorld::new(PhysicsWorldConfig::default());
        let mut tanks = Tanks::default();
        let mut stale = None;
        for _ in 0..3 {
            let ids: Vec<_> = (0..MAX_TANKS)
                .map(|i| {
                    tanks
                        .insert(
                            &mut physics,
                            pose(i as f32 * 10.0),
                            RoverSpec::default(),
                            Allegiance::INITIAL_GOVERNMENT,
                        )
                        .unwrap()
                })
                .collect();
            assert_eq!(physics.body_count(), MAX_TANKS * 3);
            assert!(
                tanks
                    .insert(
                        &mut physics,
                        pose(1000.0),
                        RoverSpec::default(),
                        Allegiance::INITIAL_GOVERNMENT
                    )
                    .is_none()
            );
            if let Some(old) = stale {
                assert!(!tanks.command(&mut physics, old, TankCommand::default()));
                assert!(tanks.snapshot(&physics, old).is_none());
            }
            stale = Some(ids[0]);
            assert!(tanks.remove(&mut physics, ids[0]));
            assert!(!tanks.remove(&mut physics, ids[0]));
            tanks.clear(&mut physics);
            assert!(tanks.is_empty());
            assert_eq!(physics.body_count(), 0);
        }
    }

    #[test]
    fn commands_are_independent_and_invalid_admission_does_not_allocate_bodies() {
        let mut physics = PhysicsWorld::new(PhysicsWorldConfig::default());
        let mut tanks = Tanks::default();
        assert!(
            tanks
                .insert(
                    &mut physics,
                    pose(f32::NAN),
                    RoverSpec::default(),
                    Allegiance::INITIAL_GOVERNMENT
                )
                .is_none()
        );
        assert_eq!(physics.body_count(), 0);
        let a = tanks
            .insert(
                &mut physics,
                pose(0.0),
                RoverSpec::default(),
                Allegiance::INITIAL_GOVERNMENT,
            )
            .unwrap();
        let b = tanks
            .insert(
                &mut physics,
                pose(10.0),
                RoverSpec::default(),
                Allegiance::INITIAL_GOVERNMENT,
            )
            .unwrap();
        let before = tanks.snapshot(&physics, b).unwrap();
        assert_eq!(before.command, TankCommand::default());
        assert_eq!(
            TankCommand::default(),
            TankCommand {
                drive: 0.0,
                brake: false,
                elevation: 45.0_f32.to_radians(),
                facing: 1.0,
                power: 30.0,
                fire: false,
                target: None,
            }
        );
        // Each value is held to its range, and any input below zero faces the
        // other way.
        assert!(tanks.command(
            &mut physics,
            a,
            TankCommand {
                drive: 2.0,
                brake: true,
                elevation: 2.0,
                facing: -0.25,
                power: 100.0,
                fire: true,
                target: Some(ShotBody::Ship(1)),
            }
        ));
        assert_eq!(tanks.snapshot(&physics, b).unwrap(), before);
        let held = TankCommand {
            drive: 1.0,
            brake: true,
            elevation: cannon::MAX_ELEVATION,
            facing: -1.0,
            power: cannon::MAX_POWER,
            fire: true,
            target: Some(ShotBody::Ship(1)),
        };
        assert_eq!(tanks.snapshot(&physics, a).unwrap().command, held);
        let low = TankCommand {
            elevation: 0.0,
            facing: 0.0,
            power: 0.0,
            ..held
        };
        assert!(tanks.command(&mut physics, b, low));
        let held_low = TankCommand {
            elevation: cannon::MIN_ELEVATION,
            facing: 1.0,
            power: cannon::MIN_POWER,
            ..held
        };
        assert_eq!(tanks.snapshot(&physics, b).unwrap().command, held_low);
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let refused = [
                TankCommand {
                    drive: value,
                    ..TankCommand::default()
                },
                TankCommand {
                    elevation: value,
                    ..TankCommand::default()
                },
                TankCommand {
                    facing: value,
                    ..TankCommand::default()
                },
                TankCommand {
                    power: value,
                    ..TankCommand::default()
                },
            ];
            for command in refused {
                assert!(!tanks.command(&mut physics, a, command), "{command:?}");
            }
        }
        assert_eq!(tanks.snapshot(&physics, a).unwrap().command, held);
        tanks.clear(&mut physics);
    }
}

impl super::SpacewarsState {
    /// Cast at most 20 world units onto actual material, then validate a conservative
    /// assembly envelope against every reciprocal solid collision group. Queries
    /// share an 8192-unit traversal cap; capacity rejection does no query work.
    /// Admission requires a completed host step and invalidates queries afterward.
    /// The tank fights for `allegiance` for as long as it lives. It starts
    /// moving as the planet it is placed on does, so that a tank placed on a
    /// planet that orbits or turns lands where it was put.
    pub fn place_tank(
        &mut self,
        origin: Vec2,
        down: Vec2,
        allegiance: Allegiance,
    ) -> Option<TankId> {
        self.place_tank_within(origin, down, allegiance, ADMISSION_BUDGET)
    }

    /// Places a tank as `place_tank` does, with `budget` units of query work
    /// rather than 8192, for a placement made once rather than on demand.
    pub(crate) fn place_tank_within(
        &mut self,
        origin: Vec2,
        down: Vec2,
        allegiance: Allegiance,
        budget: usize,
    ) -> Option<TankId> {
        self.physics.tanks.admission = TankAdmissionWork::default();
        if self.physics.tanks.len() >= MAX_TANKS {
            self.physics.tanks.admission.capacity_rejected = true;
            return None;
        }
        let mut remaining = budget;
        let result = self.place_tank_bounded(origin, down, allegiance, &mut remaining);
        self.physics.tanks.admission.traversal = budget - remaining;
        self.physics.tanks.admission.exhausted = remaining == 0 && result.is_none();
        result
    }

    pub fn tank_admission_work(&self) -> TankAdmissionWork {
        self.physics.tanks.admission
    }

    /// The bodies of tank `id`'s assembly, its chassis first, for a fixture
    /// that moves the whole tank.
    pub(crate) fn tank_bodies(&self, id: TankId) -> Option<[BodyId; 3]> {
        Some(self.physics.tanks.actors.get(&id)?.assembly.bodies())
    }

    fn place_tank_bounded(
        &mut self,
        origin: Vec2,
        down: Vec2,
        allegiance: Allegiance,
        remaining: &mut usize,
    ) -> Option<TankId> {
        if self.physics.material_queries_dirty {
            return None;
        }
        let options = RayCastOptions {
            max_distance: 20.0,
            collision_groups: super::physics::tank_material_groups(),
            ..Default::default()
        };
        let (hit, _) = self
            .physics
            .world
            .tank_route_query(
                origin,
                down,
                options,
                origin,
                0.0,
                0.0,
                0.01,
                engine_rapier::world::CollisionGroups::new(0, 0),
                remaining,
            )
            .ok()?;
        let hit = hit?;
        let up = hit.normal;
        if up.dot(-down.normalized()) < PLACEMENT_NORMAL {
            return None;
        }
        let pose = self.clear_tank_pose(origin, down, hit.point, up, remaining)?;
        // The tank starts moving as the planet under it does, so that it
        // lands on the ground rather than having the ground run under it.
        // Each of its bodies takes the planet's velocity at the body's center
        // of mass, and the planet's spin. A ray that meets loose material
        // takes the planet whose surface lies nearest, never the loose body's
        // own motion, which a blast may have set spinning.
        let planet = super::physics::planet_index(hit.collider.entity).or_else(|| {
            let gap = |planet: &super::PlanetState| {
                planet.position.distance_to(hit.point) - planet.radius
            };
            let planets = &self.planets;
            (0..planets.len()).min_by(|&a, &b| gap(&planets[a]).total_cmp(&gap(&planets[b])))
        });
        self.insert_ground_tank(
            pose,
            planet,
            allegiance,
            TankPhase::Operational { built_at: None },
        )
    }

    /// The same conservative hull and wheel checks for a garrison, an
    /// explicitly placed tank and a base's unfinished chassis.
    pub(crate) fn clear_tank_pose(
        &self,
        origin: Vec2,
        down: Vec2,
        point: Vec2,
        up: Vec2,
        remaining: &mut usize,
    ) -> Option<RoverSpawnPose> {
        let spec = super::physics::tank_spec();
        let tangent = Vec2::new(up.y, -up.x);
        let wheel_center = point + up * (spec.wheel_radius + PLACEMENT_GAP);
        // The cutter follows this pose for dozens of pulses. Round only
        // once so native and Wasm start the suspension at the same angle.
        let angle = if self.terrain.fracture.is_some() {
            libm::atan2(f64::from(up.y), f64::from(up.x)) as f32
        } else {
            libm::atan2f(up.y, up.x)
        };
        let chassis =
            wheel_center + up * (spec.suspension_rest_length - spec.suspension_anchor_height);
        let world = &self.physics.world;
        let clearance_groups = super::physics::tank_clearance_groups();
        if !world
            .tank_cuboid_clear(
                chassis,
                angle - std::f32::consts::FRAC_PI_2,
                Vec2::new(spec.chassis_half_width, spec.chassis_half_height),
                clearance_groups,
                remaining,
            )
            .is_ok_and(|clear| clear)
        {
            return None;
        }
        let clear_options = RayCastOptions {
            max_distance: 0.0,
            collision_groups: engine_rapier::world::CollisionGroups::new(0, 0),
            ..Default::default()
        };
        for sign in [-1.0, 1.0] {
            let wheel = wheel_center + tangent * (sign * spec.wheel_offset);
            if !world
                .tank_route_query(
                    origin,
                    down,
                    clear_options,
                    wheel,
                    0.0,
                    0.0,
                    spec.wheel_radius,
                    clearance_groups,
                    remaining,
                )
                .is_ok_and(|(_, clear)| clear)
            {
                return None;
            }
        }
        Some(RoverSpawnPose {
            wheel_center,
            up_angle: angle,
        })
    }

    pub(crate) fn insert_ground_tank(
        &mut self,
        pose: RoverSpawnPose,
        planet: Option<usize>,
        allegiance: Allegiance,
        phase: TankPhase,
    ) -> Option<TankId> {
        let id = self.physics.tanks.insert_in_phase(
            &mut self.physics.world,
            pose,
            super::physics::tank_spec(),
            allegiance,
            phase,
        )?;
        let ground = planet.map(|index| self.physics.planet_body(index));
        let world = &mut self.physics.world;
        if let Some(ground) = ground
            && let Some(motion) = world.motion(ground)
        {
            for body in self.physics.tanks.actors[&id].assembly.bodies() {
                if let Some(center) = world.center_of_mass(body)
                    && let Some(velocity) = world.velocity_at_point(ground, center)
                {
                    world.set_velocity(body, velocity, motion.angular_velocity, true);
                }
            }
        }
        self.physics.material_queries_dirty = true;
        Some(id)
    }

    pub fn tank_step_audit(&self) -> TankStepAudit {
        self.physics.tanks.audit
    }

    pub fn tank_work(&self) -> TankWork {
        self.physics.tanks.work
    }

    pub fn tank_ids(&self) -> impl Iterator<Item = TankId> + '_ {
        self.physics.tanks.ids()
    }

    pub fn command_tank(&mut self, id: TankId, command: TankCommand) -> bool {
        self.physics
            .tanks
            .command(&mut self.physics.world, id, command)
    }

    pub fn tank_snapshot(&self, id: TankId) -> Option<TankSnapshot> {
        self.physics.tanks.snapshot(&self.physics.world, id)
    }

    pub fn remove_tank(&mut self, id: TankId) -> bool {
        self.physics.tanks.remove(&mut self.physics.world, id)
    }

    pub fn clear_tanks(&mut self) {
        self.physics.tanks.clear(&mut self.physics.world);
        self.tank_shots_ended.clear();
    }

    /// Fires each tank that holds its trigger, in id order, where the shared
    /// cannon lets it: once it has reloaded, and while fewer than
    /// [`cannon::MAX_ROUNDS_PER_CANNON`] of its rounds and [`cannon::MAX_ROUNDS`]
    /// tanks' rounds in all are in flight. A round leaves where the barrel's
    /// cast stops, or else at the muzzle, at the velocity the cannon gives it.
    /// Runs once the step has reconciled the physics with the game, and
    /// before the rounds it fires take bodies, so the barrel is cast against
    /// the world as the last step left it, less the bodies of what has left
    /// the game since. Returns the record that each shot fired starts, for
    /// [`Self::record_tank_shots`] to keep. A refused shot starts none.
    #[must_use = "each round fired names a record that the step must keep"]
    pub(super) fn fire_tanks(&mut self) -> Vec<TankShot> {
        let mut flying: Vec<TankId> = self
            .debris
            .iter()
            .filter(|item| !item.dead)
            .filter_map(|item| item.tank_round.map(|round| round.tank))
            .collect();
        let mut fired = Vec::new();
        let Tanks {
            actors,
            shots_fired,
            work,
            ..
        } = &mut self.physics.tanks;
        work.barrel_casts = 0;
        let world = &self.physics.world;
        for (&id, tank) in actors {
            let own = flying.iter().filter(|&&tank| tank == id).count();
            if !tank.phase.operational()
                || !tank.command.fire
                || cannon::may_fire(self.tick, tank.reloaded, own, flying.len()).is_err()
            {
                continue;
            }
            let chassis = tank.assembly.bodies()[0];
            let (Some(motion), Some(center)) =
                (world.motion(chassis), world.center_of_mass(chassis))
            else {
                continue;
            };
            let (direction, barrel) = tank.barrel(motion.position, motion.angle);
            let mut blocked = false;
            let position = barrel.exit(|from, along| {
                let options = RayCastOptions {
                    max_distance: along.length(),
                    collision_groups: super::physics::tank_round_groups(),
                    exclude_entity: Some(tank.assembly.entity()),
                    ..Default::default()
                };
                work.barrel_casts += 1;
                let met = world.cast_ray(from, along, options).map(|hit| hit.point);
                blocked = met.is_some();
                met
            });
            let carriage = Carriage::new(motion, center);
            let velocity =
                cannon::launch_velocity(direction, tank.command.power, barrel.pivot, carriage);
            let round = TankRound {
                tank: id,
                allegiance: tank.allegiance,
                shot: TankShotId::next(shots_fired),
            };
            let launch = ShotLaunch {
                tick: self.tick,
                elevation: tank.command.elevation,
                facing: tank.command.facing,
                power: tank.command.power,
                up: tank.up(motion.angle),
                hull: motion,
                pivot: barrel.pivot,
                direction,
                position,
                velocity,
                blocked,
                target: None,
            };
            fired.push(TankShot::fired(round, tank.command.target, launch));
            tank.reloaded = self.tick + cannon::RELOAD_TICKS;
            self.debris.push(DebrisState::new_tank_round(
                round, self.tick, position, velocity,
            ));
            flying.push(id);
        }
        fired
    }

    /// Fires the tanks and keeps their shots' records at once, for a test
    /// that reads a round before a step moves it.
    #[cfg(test)]
    pub(crate) fn fire_and_record_tanks(&mut self) {
        let fired = self.fire_tanks();
        self.record_tank_shots(fired);
    }

    /// Lets each round pass through the tank that fired it on its first
    /// [`cannon::CLEARANCE_TICKS`] steps, which carry it clear of that tank's
    /// hull, and ends that on the step its age reaches them. Every other tank
    /// meets it from launch. Runs once the step's rounds have bodies, before
    /// the step.
    pub(super) fn clear_rounds(&mut self) {
        let clearance = u64::from(cannon::CLEARANCE_TICKS);
        let world = &mut self.physics.world;
        for item in self.debris.iter().filter(|item| !item.dead) {
            let Some(round) = item.tank_round else {
                continue;
            };
            let entity = PhysicsId::new(item.physics_id);
            let tank = PhysicsId::new(round.tank.entity());
            // A tank that is gone has nothing left to clear.
            let clearing = self.tick.saturating_sub(item.spawn_tick) < clearance
                && self.physics.tanks.actors.contains_key(&round.tank);
            let passing = world.passes_through(entity);
            if clearing && passing != Some(tank) {
                world.pass_through(entity, tank);
            } else if !clearing && passing.is_some() {
                world.end_pass_through(entity);
            }
        }
    }
}

#[cfg(test)]
#[path = "tanks_physical_tests.rs"]
mod physical_tests;

#[cfg(test)]
#[path = "tanks_fire_tests.rs"]
mod fire_tests;
