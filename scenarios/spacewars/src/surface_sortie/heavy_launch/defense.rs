//! Physically honest, Field-Foundry-forged surface defenses for Spacewars
//! Planetary Start:
//!
//! - [`FoundryCanopy`]: a `72 kg`, `2.20 m × 0.22 m` solid alloy overhead blast
//!   canopy bolted structurally onto [`FieldFoundry`] (`3.90 m` above the hearth
//!   deck so tall `Carry::over_ledge` hops pass freely underneath). Physically
//!   stops incoming Spacewars ship lasers and cannon shells, takes real armor
//!   damage (`140 HP`), and shatters into real `DebrisKind::Fragment` shards at
//!   `0 HP` (allowing the engineer to re-forge a replacement).
//! - [`DefenseTurret`]: a `72 kg`, `0.56 m × 0.44 m` carriable anti-air cannon
//!   pod forged loose on the foundry hearth. The pilot carries it onto intact
//!   planetary bedrock (`TURRET_TARGET_X = -6.92 m` autonomously, or anywhere
//!   on solid rock manually) and bolts it down with a real `HULL` anchor
//!   (`J / RB`, `1.0 s`). Once anchored, it autonomously tracks raiding hostile
//!   ships within `130 m` above the local horizon, computes 1st-order lead +
//!   gravity intercept, checks an unobstructed firing corridor (never shooting
//!   own terrain, canopy, pilot, pad, or friendly craft), and fires real
//!   Spacewars `DebrisKind::Shell` ground cannon rounds (`cannon::ROUND_RADIUS`,
//!   `cannon::ROUND_MASS`, `cannon::BLAST`) with real recoil. Cratering its
//!   bedrock footing releases the `HULL` anchor via canonical terrain release
//!   and immediately disarms the turret; taking `100 HP` of orbital fire
//!   shatters it into real debris fragments.

use super::*;
use engine_material::{Beam, Connection, HULL};
use engine_rapier::{
    cannon,
    tree::LooseWood,
    world::{
        BodyId, CollisionGroups, ConnectionSpec, JointId, PhysicsId, PhysicsWorld, RayCastOptions,
    },
};

pub(crate) const FOUNDRY_CANOPY: PhysicsId = PhysicsId::new(44_012);
pub(crate) const DEFENSE_TURRET: PhysicsId = PhysicsId::new(44_013);

/// Solid alloy overhead blast canopy half-extents (`2.20 m × 0.22 m`, `72 kg`).
pub(crate) const CANOPY_HALF: Vec2 = Vec2::new(1.10, 0.11);
/// Center elevation above `SILL_TOP` (`0.20 m`), placing the roof underside at
/// `3.99 m` (`3.79 m` clear headroom above the foundry hearth for `Carry` hops).
pub(crate) const CANOPY_ELEVATION: f32 = 3.90;
pub(crate) const CANOPY_MAX_HEALTH: f32 = 140.0;

/// Carriable anti-air defense turret deployment pod half-extents
/// (`0.52 m × 0.52 m` symmetric armored cube, `72 kg`). Square symmetry lets
/// the pilot grip and carry it off the foundry hearth without tipping onto an
/// unanchorable edge; whichever flat face points skyward deploys the cannon dome.
pub(crate) const TURRET_HALF: Vec2 = Vec2::splat(0.26);
/// Nominal autonomous bedrock anchor position left of `FieldFoundry` on compact
/// curved worlds (`R < 55 m`) outside `FoundryCanopy`'s eaves.
pub(crate) const TURRET_TARGET_X: f32 = -6.92;
/// Bedrock anchor position on flatter large worlds (`R >= 55 m`) clearing
/// `TrussDeck`'s `[-7.60, -4.50]` casting footprint horizontally.
pub(crate) const TURRET_TARGET_X_FLAT: f32 = -7.95;

pub(crate) fn turret_target_x(surface_radius: f32) -> f32 {
    if surface_radius < 55.0 {
        TURRET_TARGET_X
    } else {
        TURRET_TARGET_X_FLAT
    }
}
pub(crate) const TURRET_MAX_HEALTH: f32 = 100.0;
pub(crate) const TURRET_ANCHOR_SECONDS: f32 = 1.0;
pub(crate) const TURRET_REACH_RANGE: f32 = 1.65;
pub(crate) const TURRET_BARREL_LENGTH: f32 = 0.90;
pub const TURRET_RANGE: f32 = 130.0;
pub(crate) const TURRET_MUZZLE_SPEED: f32 = 240.0;
pub(crate) const TURRET_SLEW_RATE: f32 = 4.2;
/// Maximum barrel deflection from turret local vertical (`±75.6°`), ensuring
/// rounds always launch cleanly above the local planetary horizon.
pub(crate) const TURRET_MAX_DEFLECTION: f32 = 1.32;
pub(crate) const TURRET_MIN_HORIZON_DOT: f32 = 0.25;
pub(crate) const TURRET_RELOAD_TICKS: u64 = cannon::RELOAD_TICKS;
/// Direct Spacewars ship/tank cannon shell armor damage against surface defenses
/// (`140 HP` canopy absorbs 2 direct shells and shatters on the 3rd; `100 HP`
/// turret absorbs 2 direct shells and shatters on the 3rd).
pub(crate) const SHELL_ARMOR_DAMAGE: f32 = 48.0;
/// Maximum payload blast splash damage at zero distance.
pub(crate) const BLAST_ARMOR_DAMAGE: f32 = 35.0;
/// Scale converting `lasers::pulse_energy(length)` into armor HP/tick, matching
/// a Spacewars tank's ~6 s armor survival under a close-range continuous laser.
pub(crate) const LASER_PULSE_ARMOR_SCALE: f32 = 0.00125;
/// Maximum autonomous initial + rebuild casts per defense type so an AI
/// builder fortifies and repairs under raid pressure without looping forever.
pub(crate) const MAX_AUTO_DEFENSE_CASTS: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct CanopyObservation {
    pub position: Vec2,
    pub angle: f32,
    pub anchored: bool,
    pub health: f32,
    pub max_health: f32,
    pub hit_flash: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct TurretObservation {
    pub position: Vec2,
    pub angle: f32,
    pub aim_angle: f32,
    pub anchored: bool,
    pub anchoring: bool,
    pub progress: f32,
    pub health: f32,
    pub max_health: f32,
    pub shots_fired: u32,
    pub target_locked: bool,
    pub locked_seat: Option<usize>,
    pub target_position: Option<Vec2>,
    pub bedrock_ready: bool,
    pub muzzle_flash: f32,
    pub hit_flash: f32,
    pub pin: Option<Vec2>,
    pub anchor_target: Option<Vec2>,
    pub hand: Option<Vec2>,
}

/// One weapon hit recorded during `lasers::fire` or `shots::settle` against a
/// live `FoundryCanopy` or `DefenseTurret` body.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DefenseHit {
    pub(crate) entity: PhysicsId,
    pub(crate) damage: f32,
    pub(crate) point: Vec2,
    pub(crate) direction: Vec2,
}

#[derive(Debug, Clone)]
pub(crate) struct FoundryCanopy {
    pub(crate) body: LooseWood,
    pub(crate) joint: JointId,
    pub(crate) health: f32,
    pub(crate) max_health: f32,
    pub(crate) hit_flash_ticks: u8,
}

impl FoundryCanopy {
    pub(crate) fn new(body: LooseWood, joint: JointId) -> Self {
        Self {
            body,
            joint,
            health: CANOPY_MAX_HEALTH,
            max_health: CANOPY_MAX_HEALTH,
            hit_flash_ticks: 0,
        }
    }

    pub(crate) fn anchored(&self, world: &PhysicsWorld, foundry_anchored: bool) -> bool {
        foundry_anchored
            && world
                .connection(self.joint)
                .is_some_and(|c| c.failure.is_none())
    }

    pub(crate) fn tick_flash(&mut self) {
        self.hit_flash_ticks = self.hit_flash_ticks.saturating_sub(1);
    }

    pub(crate) fn observe(
        &self,
        world: &PhysicsWorld,
        foundry_anchored: bool,
    ) -> Option<CanopyObservation> {
        let pose = world.motion(self.body.body)?;
        Some(CanopyObservation {
            position: pose.position,
            angle: pose.angle,
            anchored: self.anchored(world, foundry_anchored),
            health: self.health.max(0.0),
            max_health: self.max_health,
            hit_flash: f32::from(self.hit_flash_ticks) / 14.0,
        })
    }
}

#[derive(Debug, Clone)]
pub(crate) struct DefenseTurret {
    pub(crate) body: LooseWood,
    pub(crate) pin: JointId,
    pub(crate) health: f32,
    pub(crate) max_health: f32,
    /// Which 90° face of the symmetric deployment pod faces skyward (`0`,
    /// `±π/2`, or `π`), set when the turret's bedrock anchor bolts down.
    pub(crate) mount_offset: f32,
    /// Barrel deflection in radians CCW from the mounted skyward axis (`0.0` = straight up).
    pub(crate) local_aim: f32,
    pub(crate) reloaded_tick: u64,
    pub(crate) shots_fired: u32,
    pub(crate) target_locked: bool,
    pub(crate) locked_seat: Option<usize>,
    pub(crate) locked_position: Option<Vec2>,
    pub(crate) muzzle_flash_ticks: u8,
    pub(crate) hit_flash_ticks: u8,
    pub(crate) anchoring_elapsed: f32,
    pub(crate) hand: Option<Vec2>,
}

impl DefenseTurret {
    pub(crate) fn new(body: LooseWood, pin: JointId) -> Self {
        Self {
            body,
            pin,
            health: TURRET_MAX_HEALTH,
            max_health: TURRET_MAX_HEALTH,
            mount_offset: 0.0,
            local_aim: 0.0,
            reloaded_tick: 0,
            shots_fired: 0,
            target_locked: false,
            locked_seat: None,
            locked_position: None,
            muzzle_flash_ticks: 0,
            hit_flash_ticks: 0,
            anchoring_elapsed: 0.0,
            hand: None,
        }
    }

    pub(crate) fn anchored(&self, world: &PhysicsWorld) -> bool {
        world
            .connection(self.pin)
            .is_some_and(|c| c.failure.is_none())
    }

    pub(crate) fn reset_work(&mut self) {
        self.anchoring_elapsed = 0.0;
        self.hand = None;
    }

    pub(crate) fn tick_flash(&mut self) {
        self.muzzle_flash_ticks = self.muzzle_flash_ticks.saturating_sub(1);
        self.hit_flash_ticks = self.hit_flash_ticks.saturating_sub(1);
    }

    pub(crate) fn world_aim_dir(&self, body_angle: f32) -> Vec2 {
        Vec2::Y
            .rotate_radians(body_angle + self.mount_offset + self.local_aim)
            .normalized()
    }

    /// Return the 90°-multiple offset (`0`, `±π/2`, `π`) aligning the pod's
    /// sky-facing hatch with `local_up`, if the cube rests flat within `~35°`.
    pub(crate) fn flat_mount_offset(body_angle: f32, local_up: Vec2) -> Option<f32> {
        let mut best: Option<(f32, f32)> = None;
        for step in 0..4 {
            let offset = (step as f32) * core::f32::consts::FRAC_PI_2;
            let face_up = Vec2::Y.rotate_radians(body_angle + offset);
            let dot = face_up.dot(local_up);
            if dot >= 0.80 && best.is_none_or(|(b, _)| dot > b) {
                best = Some((dot, offset));
            }
        }
        best.map(|(_, offset)| offset)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn observe(
        &self,
        physics: &physics::SpacewarsPhysics,
        planet_index: usize,
        planet_frame: motion::SurfaceFrame,
        foundry_id: PhysicsId,
        pad_pose: Option<(Vec2, Vec2, Vec2)>,
        surface_radius: f32,
    ) -> Option<TurretObservation> {
        let world = &physics.world;
        let pose = world.motion(self.body.body)?;
        let anchored = self.anchored(world);
        let anchoring = !anchored && self.anchoring_elapsed > 0.0;
        let aim_dir = self.world_aim_dir(pose.angle);
        let aim_angle = libm::atan2f(aim_dir.y, aim_dir.x);
        let pin = world.connection_pose(self.pin).map(|p| p.0);
        let anchor_target = (!anchored)
            .then(|| {
                pad_pose.map(|(pad_origin, pad_up, pad_right)| {
                    let tx = turret_target_x(surface_radius);
                    let drop = (tx * tx) / (2.0 * surface_radius);
                    pad_origin + pad_right * tx + pad_up * (-drop + TURRET_HALF.y)
                })
            })
            .flatten();
        let bedrock_ready = if anchored {
            false
        } else {
            let turret_id = self.body.body.entity;
            let on_foundry = world
                .surface_contacts(solid(self.body))
                .any(|c| c.collider.entity == foundry_id);
            let local_up = (pose.position - planet_frame.position).normalized();
            let local_right = Vec2::new(local_up.y, -local_up.x);
            let flat = Self::flat_mount_offset(pose.angle, local_up).is_some();
            let p_vel = motion::point_velocity(planet_frame, pose.position);
            let steady = (pose.linear_velocity - p_vel).length() <= 0.30;
            !on_foundry
                && flat
                && steady
                && bedrock_support_ray(
                    physics,
                    planet_index,
                    pose.position,
                    local_up,
                    local_right,
                    1.40,
                    0.95,
                    Some(turret_id),
                )
                .is_some()
        };
        let target_locked = anchored && self.target_locked;
        Some(TurretObservation {
            position: pose.position,
            angle: pose.angle + self.mount_offset,
            aim_angle,
            anchored,
            anchoring,
            progress: if anchoring {
                (self.anchoring_elapsed / TURRET_ANCHOR_SECONDS).clamp(0.0, 1.0)
            } else {
                0.0
            },
            health: self.health.max(0.0),
            max_health: self.max_health,
            shots_fired: self.shots_fired,
            target_locked,
            locked_seat: target_locked.then_some(self.locked_seat).flatten(),
            target_position: target_locked.then_some(self.locked_position).flatten(),
            bedrock_ready,
            muzzle_flash: f32::from(self.muzzle_flash_ticks) / 10.0,
            hit_flash: f32::from(self.hit_flash_ticks) / 14.0,
            pin,
            anchor_target,
            hand: self.hand,
        })
    }

    /// Drive a structural `HULL` bedrock anchor (`1.0 s`, `J / RB`) into solid
    /// surviving planetary rock directly beneath an upright, steady, unanchored
    /// `DefenseTurret`. Refuses to anchor atop the foundry hearth, sills, or
    /// over a cratered void so the pilot must stage it on intact bedrock.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step_anchor(
        &mut self,
        physics: &mut physics::SpacewarsPhysics,
        body: &SpacelingAssembly,
        planet_index: usize,
        planet_body: BodyId,
        planet_frame: motion::SurfaceFrame,
        foundry_id: PhysicsId,
        allow_repair: bool,
        dt: f32,
    ) -> bool {
        if self.anchored(&physics.world) {
            self.reset_work();
            return false;
        }
        let Some(suit) = body.snapshot(&physics.world) else {
            self.reset_work();
            return false;
        };
        if !suit.grounded()
            || suit.needs_get_up()
            || suit.relative_speed.abs() > 0.22
            || body.grip(&physics.world).is_some()
        {
            self.reset_work();
            return false;
        }
        let Some(pose) = physics.world.motion(self.body.body) else {
            self.reset_work();
            return false;
        };
        let turret_id = self.body.body.entity;
        if suit.motion.position.distance_to(pose.position) > TURRET_REACH_RANGE {
            self.reset_work();
            return false;
        }
        // Refuse anchoring while still sitting atop the foundry hearth slab.
        if physics
            .world
            .surface_contacts(solid(self.body))
            .any(|c| c.collider.entity == foundry_id)
        {
            self.reset_work();
            return false;
        }
        let local_up = (pose.position - planet_frame.position).normalized();
        let local_right = Vec2::new(local_up.y, -local_up.x);
        let Some(mount_offset) = Self::flat_mount_offset(pose.angle, local_up) else {
            self.reset_work();
            return false;
        };
        // Verify steady relative to planet bedrock before bolting.
        let p_vel = motion::point_velocity(planet_frame, pose.position);
        if (pose.linear_velocity - p_vel).length() > 0.30 {
            self.reset_work();
            return false;
        }
        // Probe straight down from the turret center (excluding the turret
        // itself) so a sloped bevel on a small planet never buries the ray start.
        let Some(hit) = bedrock_support_ray(
            physics,
            planet_index,
            pose.position,
            local_up,
            local_right,
            1.40,
            0.95,
            Some(turret_id),
        ) else {
            self.reset_work();
            return false;
        };
        self.anchoring_elapsed += dt;
        self.hand = Some(pose.position - local_up * (TURRET_HALF.y * 0.5));
        if self.anchoring_elapsed >= TURRET_ANCHOR_SECONDS {
            if allow_repair
                && physics
                    .world
                    .connection(self.pin)
                    .is_some_and(|c| c.failure.is_some())
            {
                let _ = physics.world.remove_connection(self.pin);
            }
            let orbiting = physics
                .world
                .motion(planet_body)
                .is_some_and(|m| m.linear_velocity.length_squared() > 1e-4);
            let beam_width = if orbiting { 0.70 } else { 0.40 };
            if physics
                .world
                .insert_connection(
                    self.pin,
                    ConnectionSpec {
                        root_body: planet_body,
                        body: self.body.body,
                        root: hit.point,
                        axis: local_up,
                        connection: Connection::new(
                            HULL,
                            Beam::new(beam_width, beam_width, TURRET_HALF.y * 2.0),
                        )
                        .expect("valid defense turret anchor beam"),
                        bends: false,
                    },
                )
                .is_ok()
            {
                self.mount_offset = mount_offset;
                self.local_aim = 0.0;
                self.reloaded_tick = 0;
            }
            self.reset_work();
        }
        true
    }
}

/// Aim every anchored [`DefenseTurret`] (homeworld launch pads and deployed
/// forward outposts) and fire real Spacewars ground cannon rounds
/// (`DebrisKind::Shell`, `cannon::ROUND_RADIUS`, `cannon::ROUND_MASS`,
/// `cannon::BLAST`) at hostile raiding ships within [`TURRET_RANGE`].
///
/// Called immediately after `fire_tanks()` in the Spacewars step so newly fired
/// turret shells are admitted to Rapier physics and `Weapons` on the same tick.
pub(crate) fn step_surface_defenses(state: &mut SpacewarsState) {
    if state.terrain.heavy_launches.is_empty() && state.terrain.forward_outposts.is_empty() {
        return;
    }
    let heavy_count = state.terrain.heavy_launches.len();
    for idx in 0..heavy_count {
        step_turret_site(state, TurretSite::Heavy(idx));
    }
    let outpost_count = state.terrain.forward_outposts.len();
    for idx in 0..outpost_count {
        step_turret_site(state, TurretSite::Outpost(idx));
    }
}

#[derive(Clone, Copy)]
enum TurretSite {
    Heavy(usize),
    Outpost(usize),
}

fn turret_mut(state: &mut SpacewarsState, site: TurretSite) -> Option<&mut DefenseTurret> {
    match site {
        TurretSite::Heavy(idx) => state.terrain.heavy_launches[idx].turret.as_mut(),
        TurretSite::Outpost(idx) => state.terrain.forward_outposts[idx].turret.as_mut(),
    }
}

fn step_turret_site(state: &mut SpacewarsState, site: TurretSite) {
    let dt = state.config.delta_time();
    let tick = state.tick;
    let (owner, planet_idx, turret_body, turret_id, turret_pin, mount_offset, anchored) = {
        let (owner, planet_idx, turret) = match site {
            TurretSite::Heavy(idx) => {
                let h = &mut state.terrain.heavy_launches[idx];
                (h.owner, h.planet, h.turret.as_mut())
            }
            TurretSite::Outpost(idx) => {
                let o = &mut state.terrain.forward_outposts[idx];
                (o.owner, o.planet, o.turret.as_mut())
            }
        };
        let Some(turret) = turret else {
            return;
        };
        let anchored = turret.anchored(&state.physics.world);
        if !anchored {
            turret.target_locked = false;
            turret.locked_seat = None;
            turret.locked_position = None;
            return;
        }
        (
            owner,
            planet_idx,
            turret.body.body,
            turret.body.body.entity,
            turret.pin,
            turret.mount_offset,
            anchored,
        )
    };
    if !anchored || state.physics.world.connection_pose(turret_pin).is_none() {
        return;
    }
    let Some(planet) = state.planets.get(planet_idx).copied() else {
        return;
    };
    let Some(turret_pose) = state.physics.world.motion(turret_body) else {
        return;
    };
    let turret_pos = turret_pose.position;
    let turret_vel = turret_pose.linear_velocity;
    let local_up = (turret_pos - planet.position).normalized();
    let body_up = Vec2::Y
        .rotate_radians(turret_pose.angle + mount_offset)
        .normalized();
    let body_right = Vec2::new(body_up.y, -body_up.x);
    let r_planet = turret_pos.distance_to(planet.position).max(1.0);
    let local_g = 60.0 * crate::GRAVITY * planet.mass / (r_planet * r_planet);
    let g_vec = -local_up * local_g;

    // Pick closest eligible live hostile ShipForm::Ship within TURRET_RANGE
    // and above the local horizon.
    let mut best_target: Option<(usize, f32, Vec2, f32)> = None;
    for (seat, ship) in state.ships.iter().enumerate() {
        if ship.dead || ship.form != ShipForm::Ship || state.same_side(owner, seat) {
            continue;
        }
        let ship_body = state.physics.ship_body(seat);
        let Some(ship_motion) = state.physics.world.motion(ship_body) else {
            continue;
        };
        let rel = ship_motion.position - turret_pos;
        let dist = rel.length();
        if dist < 4.0 || dist > TURRET_RANGE {
            continue;
        }
        let rel_vel = ship_motion.linear_velocity - turret_vel;
        let t_flight = (dist / TURRET_MUZZLE_SPEED).clamp(0.02, 0.85);
        let intercept =
            ship_motion.position + rel_vel * t_flight - g_vec * (0.5 * t_flight * t_flight);
        let aim_dir = (intercept - turret_pos).normalized();
        if aim_dir.dot(local_up) < TURRET_MIN_HORIZON_DOT {
            continue;
        }
        let desired_local = libm::atan2f(-aim_dir.dot(body_right), aim_dir.dot(body_up));
        if desired_local.abs() > TURRET_MAX_DEFLECTION {
            continue;
        }
        if best_target.is_none_or(|(_, best_d, _, _)| dist < best_d) {
            best_target = Some((seat, dist, ship_motion.position, desired_local));
        }
    }

    let Some((target_seat, target_dist, target_ship_pos, desired_local)) = best_target else {
        if let Some(turret) = turret_mut(state, site) {
            turret.target_locked = false;
            turret.locked_seat = None;
            turret.locked_position = None;
            let max_step = TURRET_SLEW_RATE * dt * 0.45;
            if turret.local_aim.abs() <= max_step {
                turret.local_aim = 0.0;
            } else {
                turret.local_aim -= turret.local_aim.signum() * max_step;
            }
        }
        return;
    };

    let (fire_dir, aligned, ready_to_fire) = {
        let turret = turret_mut(state, site).unwrap();
        let err = desired_local - turret.local_aim;
        let max_step = TURRET_SLEW_RATE * dt;
        if err.abs() <= max_step {
            turret.local_aim = desired_local;
        } else {
            turret.local_aim += err.signum() * max_step;
        }
        turret.local_aim = turret
            .local_aim
            .clamp(-TURRET_MAX_DEFLECTION, TURRET_MAX_DEFLECTION);
        let dir = turret.world_aim_dir(turret_pose.angle);
        let aligned = (desired_local - turret.local_aim).abs() <= 0.14;
        let ready = tick >= turret.reloaded_tick;
        (dir, aligned, ready)
    };

    if fire_dir.dot(local_up) < TURRET_MIN_HORIZON_DOT {
        if let Some(turret) = turret_mut(state, site) {
            turret.target_locked = false;
            turret.locked_seat = None;
            turret.locked_position = None;
        }
        return;
    }

    let target_ship_entity = physics::ship_entity(target_seat);
    let ray_origin = turret_pos + fire_dir * 0.35;
    let ray_len = (target_dist - 0.35).max(1.0);
    let corridor_clear = match state.physics.world.cast_ray(
        ray_origin,
        fire_dir,
        RayCastOptions {
            max_distance: ray_len,
            collision_groups: CollisionGroups::ALL,
            exclude_entity: Some(turret_id),
            ..Default::default()
        },
    ) {
        None => true,
        Some(hit) => hit.collider.entity == target_ship_entity,
    };

    let muzzle_pos = turret_pos + fire_dir * (TURRET_BARREL_LENGTH + cannon::ROUND_RADIUS + 0.14);
    let muzzle_clear = corridor_clear
        && state.physics.world.current_cuboid_is_clear(
            muzzle_pos,
            0.0,
            Vec2::splat(cannon::ROUND_RADIUS + 0.04),
            CollisionGroups::ALL,
            &[turret_id, target_ship_entity],
        );

    if let Some(turret) = turret_mut(state, site) {
        turret.target_locked = muzzle_clear;
        if muzzle_clear {
            turret.locked_seat = Some(target_seat);
            turret.locked_position = Some(target_ship_pos);
        } else {
            turret.locked_seat = None;
            turret.locked_position = None;
        }
    }
    if !aligned || !ready_to_fire || !muzzle_clear {
        return;
    }

    let launch_vel = turret_vel + fire_dir * TURRET_MUZZLE_SPEED;
    state.debris.push(DebrisState::new_turret_round(
        owner, tick, muzzle_pos, launch_vel,
    ));
    let _ = state
        .physics
        .world
        .apply_velocity_delta(turret_body, -fire_dir * 0.75, true);

    if let Some(turret) = turret_mut(state, site) {
        turret.reloaded_tick = tick + TURRET_RELOAD_TICKS;
        turret.shots_fired = turret.shots_fired.saturating_add(1);
        turret.muzzle_flash_ticks = 10;
    }
}

/// Record a weapon impact if `entity` belongs to any live `FoundryCanopy` or
/// `DefenseTurret` in the world (homeworld or forward outpost).
pub(crate) fn record_defense_hit(
    terrain: &mut terrain::TerrainState,
    entity: PhysicsId,
    damage: f32,
    point: Vec2,
    direction: Vec2,
) -> bool {
    if !damage.is_finite()
        || damage <= 0.0
        || (terrain.heavy_launches.is_empty() && terrain.forward_outposts.is_empty())
    {
        return false;
    }
    let is_defense = terrain.heavy_launches.iter().any(|heavy| {
        heavy
            .canopy
            .as_ref()
            .is_some_and(|c| c.body.body.entity == entity)
            || heavy
                .turret
                .as_ref()
                .is_some_and(|t| t.body.body.entity == entity)
    }) || terrain.forward_outposts.iter().any(|outpost| {
        outpost
            .canopy
            .as_ref()
            .is_some_and(|c| c.body.body.entity == entity)
            || outpost
                .turret
                .as_ref()
                .is_some_and(|t| t.body.body.entity == entity)
    });
    if is_defense {
        terrain.defense_hits.push(DefenseHit {
            entity,
            damage,
            point,
            direction,
        });
    }
    is_defense
}

/// Record splash damage from a payload detonation (`WeaponEvent::Burst`) on any
/// live `FoundryCanopy` or `DefenseTurret` within `cannon::BLAST.radius`.
pub(crate) fn record_defense_blast(
    terrain: &mut terrain::TerrainState,
    world: &PhysicsWorld,
    center: Vec2,
    direct_entity: Option<PhysicsId>,
) {
    if terrain.heavy_launches.is_empty() && terrain.forward_outposts.is_empty() {
        return;
    }
    let radius = cannon::BLAST.radius;
    let mut hits = Vec::new();
    let mut check_body = |body: BodyId| {
        let entity = body.entity;
        if direct_entity != Some(entity)
            && let Some(pose) = world.motion(body)
        {
            let delta = pose.position - center;
            let dist = delta.length();
            if dist < radius {
                let frac = (1.0 - dist / radius).clamp(0.0, 1.0);
                hits.push(DefenseHit {
                    entity,
                    damage: BLAST_ARMOR_DAMAGE * frac,
                    point: center,
                    direction: if dist > 1e-4 { delta / dist } else { Vec2::Y },
                });
            }
        }
    };
    for heavy in &terrain.heavy_launches {
        if let Some(canopy) = &heavy.canopy {
            check_body(canopy.body.body);
        }
        if let Some(turret) = &heavy.turret {
            check_body(turret.body.body);
        }
    }
    for outpost in &terrain.forward_outposts {
        if let Some(canopy) = &outpost.canopy {
            check_body(canopy.body.body);
        }
        if let Some(turret) = &outpost.turret {
            check_body(turret.body.body);
        }
    }
    terrain.defense_hits.extend(hits);
}

/// Drain recorded weapon impacts on `FoundryCanopy` and `DefenseTurret` bodies,
/// subtract real armor health, emit sparks, and break destroyed `72 kg`
/// defenses into exact conserved mass: four `4.5 kg` spall `DebrisKind::Fragment`
/// shards (`18 kg`) plus a persistent `54 kg` scorched `BattlefieldWreck` hull
/// ready to be plasma torch-cut into a `45 kg` salvage alloy plate.
pub(crate) fn apply_surface_defense_damage(state: &mut SpacewarsState) {
    let hits = std::mem::take(&mut state.terrain.defense_hits);
    if hits.is_empty() {
        return;
    }
    struct DestroyedDefense {
        entity: PhysicsId,
        joint: JointId,
        kind: super::super::salvage::WreckKind,
        planet: usize,
        pos: Vec2,
        angle: f32,
        base_vel: Vec2,
        ang_vel: f32,
        color: Color,
    }
    let mut destroyed: Vec<DestroyedDefense> = Vec::new();
    for hit in hits {
        let mut matched: Option<(Vec2, Color)> = None;
        for heavy in &mut state.terrain.heavy_launches {
            let seat_color = state
                .players
                .get(heavy.owner)
                .map_or(Color::WHITE, |p| p.color);
            if let Some(canopy) = heavy.canopy.as_mut()
                && canopy.body.body.entity == hit.entity
            {
                canopy.health = (canopy.health - hit.damage).max(0.0);
                canopy.hit_flash_ticks = 14;
                if let Some(pose) = state.physics.world.motion(canopy.body.body) {
                    matched = Some((pose.position, seat_color));
                    if canopy.health <= 0.0 {
                        destroyed.push(DestroyedDefense {
                            entity: hit.entity,
                            joint: canopy.joint,
                            kind: super::super::salvage::WreckKind::CanopyHull,
                            planet: heavy.planet,
                            pos: pose.position,
                            angle: pose.angle,
                            base_vel: pose.linear_velocity,
                            ang_vel: pose.angular_velocity,
                            color: seat_color,
                        });
                        heavy.canopy = None;
                    }
                }
                break;
            }
            if let Some(turret) = heavy.turret.as_mut()
                && turret.body.body.entity == hit.entity
            {
                turret.health = (turret.health - hit.damage).max(0.0);
                turret.hit_flash_ticks = 14;
                if let Some(pose) = state.physics.world.motion(turret.body.body) {
                    matched = Some((pose.position, seat_color));
                    if turret.health <= 0.0 {
                        destroyed.push(DestroyedDefense {
                            entity: hit.entity,
                            joint: turret.pin,
                            kind: super::super::salvage::WreckKind::TurretHull,
                            planet: heavy.planet,
                            pos: pose.position,
                            angle: pose.angle,
                            base_vel: pose.linear_velocity,
                            ang_vel: pose.angular_velocity,
                            color: seat_color,
                        });
                        heavy.turret = None;
                    }
                }
                break;
            }
        }
        if matched.is_none() {
            for outpost in &mut state.terrain.forward_outposts {
                let seat_color = state
                    .players
                    .get(outpost.owner)
                    .map_or(Color::WHITE, |p| p.color);
                if let Some(canopy) = outpost.canopy.as_mut()
                    && canopy.body.body.entity == hit.entity
                {
                    canopy.health = (canopy.health - hit.damage).max(0.0);
                    canopy.hit_flash_ticks = 14;
                    if let Some(pose) = state.physics.world.motion(canopy.body.body) {
                        matched = Some((pose.position, seat_color));
                        if canopy.health <= 0.0 {
                            destroyed.push(DestroyedDefense {
                                entity: hit.entity,
                                joint: canopy.joint,
                                kind: super::super::salvage::WreckKind::CanopyHull,
                                planet: outpost.planet,
                                pos: pose.position,
                                angle: pose.angle,
                                base_vel: pose.linear_velocity,
                                ang_vel: pose.angular_velocity,
                                color: seat_color,
                            });
                            outpost.canopy = None;
                        }
                    }
                    break;
                }
                if let Some(turret) = outpost.turret.as_mut()
                    && turret.body.body.entity == hit.entity
                {
                    turret.health = (turret.health - hit.damage).max(0.0);
                    turret.hit_flash_ticks = 14;
                    if let Some(pose) = state.physics.world.motion(turret.body.body) {
                        matched = Some((pose.position, seat_color));
                        if turret.health <= 0.0 {
                            destroyed.push(DestroyedDefense {
                                entity: hit.entity,
                                joint: turret.pin,
                                kind: super::super::salvage::WreckKind::TurretHull,
                                planet: outpost.planet,
                                pos: pose.position,
                                angle: pose.angle,
                                base_vel: pose.linear_velocity,
                                ang_vel: pose.angular_velocity,
                                color: seat_color,
                            });
                            outpost.turret = None;
                        }
                    }
                    break;
                }
            }
        }
        if let Some((center, color)) = matched {
            let dir = if hit.direction.length_squared() > 1e-6 {
                hit.direction.normalized()
            } else {
                Vec2::Y
            };
            crate::spawn_impact_particles(
                state,
                dir,
                center,
                hit.point,
                color,
                (hit.damage * 0.45).clamp(2.5, 18.0),
                1.0,
                0xD3F3_0000 ^ hit.entity.value(),
            );
        }
    }
    for d in destroyed {
        let _ = state.physics.world.remove_connection(d.joint);
        state.physics.world.remove_entity(d.entity);
        state.terrain.wood.remove(&d.entity);
        state.physics.material_queries_dirty = true;
        // Exact 72 kg conservation: four 4.5 kg flying spall shards (18 kg) bursting
        // outward above the planet surface plus one persistent 54 kg scorched
        // BattlefieldWreck hull resting on-site.
        let shard_shape = [
            Vec2::new(-0.30, -0.18),
            Vec2::new(0.36, 0.0),
            Vec2::new(-0.24, 0.22),
        ];
        let outward = state
            .planets
            .get(d.planet)
            .map(|p| (d.pos - p.position).normalized())
            .filter(|v| v.length_squared() > 1e-4)
            .unwrap_or(Vec2::Y);
        let base_theta = libm::atan2f(outward.y, outward.x);
        for (i, spread) in [-1.05_f32, -0.35, 0.35, 1.05].into_iter().enumerate() {
            let radial = Vec2::from_radians(base_theta + spread);
            let mut shard = DebrisState::new_fragment(
                d.pos + radial * 0.95,
                shard_shape,
                d.base_vel + radial * (7.5 + (i as f32) * 1.6),
                if i % 2 == 0 { 4.5 } else { -5.2 },
                d.color,
            );
            shard.inertial_mass = Some(super::super::salvage::DEFENSE_SPALL_SHARD_MASS);
            state.debris.push(shard);
        }
        let _ = super::super::salvage::spawn_battlefield_wreck(
            state,
            d.kind,
            d.pos,
            d.angle,
            d.base_vel,
            d.ang_vel,
            d.color,
            Some(d.planet),
        );
    }
}
