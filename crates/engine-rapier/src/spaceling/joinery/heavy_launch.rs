//! Tier-2 crewed heavy launch infrastructure: an open-throat [`CrawlerSled`]
//! that rolls an unliftable 135 kg heavy booster across an excavated exhaust
//! pit, a [`HeavyLaunchPad`] that locks the sled, clamps the heavy propellant
//! tank, and bolts a real structural crew harness onto the armored spaceling,
//! and a [`CrewedFlight`] handle that enforces clamp, harness, and exhaust
//! safety on every burn step.
use super::{Board, GAP, MAX_BEARING_SPIN, REACH, SpacelingAssembly, ground_root, right};
use crate::{
    thruster::{PropellantTank, TankSpec, Thruster, ThrusterSpec},
    tree::LooseWood,
    world::{
        BodyId, BodyKind, BodyMotion, BodyRole, BodySpec, ColliderId, ColliderMassProperties,
        ColliderRole, ColliderSpec, ConnectionSpec, JointId, PhysicsId, PhysicsWorld,
    },
};
use engine_core::Vec2;
use engine_material::{Beam, Connection, HULL};

/// Vertical half-thickness (capsule radius) of the curved steel-runner skids
/// (runner height 0.06 m; 3 cm curved ski tips glide over sill seams).
pub const SLED_SKID_HALF_Y: f32 = 0.03;
/// Thickness of the flat steel booster bearing decks bolted atop the runners (m).
pub const SLED_PAD_HEIGHT: f32 = 0.04;
/// Height of the sled booster deck above the rail sills (m).
pub const SLED_DECK_HEIGHT: f32 = 2.0 * SLED_SKID_HALF_Y + SLED_PAD_HEIGHT;
/// Open exhaust blast-bay half-width between the sled's left and right skids (m).
pub const SLED_BAY_HALF: f32 = 0.18;
/// Outer half-span of the crawler sled skids (each runner is 0.50 m long with a
/// 0.44 m flat sole > 0.42 m vent trench, plus 3 cm rounded ski-tips so it
/// bridges both trench lips simultaneously without dipping or wheelieing).
pub const SLED_OUTER_HALF: f32 = 0.68;
/// Horizontal clearance between the sled cradle cheeks and the heavy booster.
pub const SLED_CHEEK_CLEARANCE: f32 = 0.004;
/// Top of the lower booster cradle cheeks in sled-local Y (`y_sill = 0.52 m`,
/// 10 cm above the 135 kg booster's center of mass at `y_sill = 0.42 m` so it
/// cannot tip out while rolling, while clearing the 0.56 m gantry deck by 4 cm).
pub const SLED_CHEEK_TOP_LOCAL_Y: f32 = 0.49;
/// Inner X of the right tank-alignment post (`+0.284 m`, clearing the ±0.24 m
/// booster by 4.4 cm while catching the ±0.28 m heavy tank centered at x = 0).
pub const SLED_STOP_INNER_X: f32 = TankSpec::HEAVY.half.y + 0.004;
/// Symmetric left clearance X (`0.284 m`) for the cantilevered gantry loading
/// deck so the centered 0.56 m heavy tank rests cleanly on the booster nose
/// without overhanging or tilting on the gantry lip.
pub const GANTRY_DECK_EDGE_X: f32 = TankSpec::HEAVY.half.y + 0.004;
/// Outer X of the right tank-alignment post / push handle.
pub const SLED_STOP_OUTER_X: f32 = 0.36;
/// Top of the right tank-alignment post in sled-local Y (`y_sill = 0.78 m`,
/// giving a 4 cm catch lip above the 0.74 m booster nose).
pub const SLED_STOP_TOP_LOCAL_Y: f32 = 0.75;

/// Low rolling friction on the steel-shod sled runners (`Min` combine rule).
const SLED_RUNNER_FRICTION: f32 = 0.10;
/// Low vertical wall friction on the cradle cheeks so the booster lifts cleanly.
const SLED_CHEEK_FRICTION: f32 = 0.05;
/// Maximum lateral misalignment (m) between the 0.56 m heavy tank and booster nose.
const TANK_ALIGN_TOLERANCE: f32 = 0.020;
/// Maximum lateral offset (m) from the heavy tank deck center when latching harness.
pub const HARNESS_SEAT_TOLERANCE: f32 = 0.12;

/// Compound collider boxes (`(local_center, half_extents)`) of [`CrawlerSled`]
/// in sled-local coordinates (`+X` pad right, `+Y` pad up, origin at runner mid-height):
/// `[left_runner, right_runner, left_deck, right_deck, left_cheek, right_cheek, right_stop]`.
pub const SLED_COLLIDER_BOXES: [(Vec2, Vec2); 7] = {
    let skid_w = (SLED_OUTER_HALF - SLED_BAY_HALF) * 0.5;
    let skid_cx = SLED_BAY_HALF + skid_w;
    let pad_h = SLED_PAD_HEIGHT * 0.5;
    let pad_cy = SLED_SKID_HALF_Y + pad_h;
    let deck_top = SLED_SKID_HALF_Y + SLED_PAD_HEIGHT;
    let left_pad_w = (0.30 - SLED_BAY_HALF) * 0.5;
    let left_pad_cx = -(SLED_BAY_HALF + left_pad_w);
    let right_pad_w = (SLED_STOP_OUTER_X - SLED_BAY_HALF) * 0.5;
    let right_pad_cx = SLED_BAY_HALF + right_pad_w;
    let cheek_h = (SLED_CHEEK_TOP_LOCAL_Y - deck_top) * 0.5;
    let cheek_cy = deck_top + cheek_h;
    let left_cheek_in = -(ThrusterSpec::HEAVY.half.y + SLED_CHEEK_CLEARANCE);
    let left_cheek_out = -0.30;
    let left_cheek_w = (left_cheek_in - left_cheek_out) * 0.5;
    let left_cheek_cx = left_cheek_out + left_cheek_w;
    let right_cheek_in = ThrusterSpec::HEAVY.half.y + SLED_CHEEK_CLEARANCE;
    let right_cheek_w = (SLED_STOP_OUTER_X - right_cheek_in) * 0.5;
    let right_cheek_cx = right_cheek_in + right_cheek_w;
    let stop_w = (SLED_STOP_OUTER_X - SLED_STOP_INNER_X) * 0.5;
    let stop_cx = SLED_STOP_INNER_X + stop_w;
    let stop_h = (SLED_STOP_TOP_LOCAL_Y - SLED_CHEEK_TOP_LOCAL_Y) * 0.5;
    let stop_cy = SLED_CHEEK_TOP_LOCAL_Y + stop_h;
    [
        (
            Vec2::new(-skid_cx, 0.0),
            Vec2::new(skid_w, SLED_SKID_HALF_Y),
        ),
        (Vec2::new(skid_cx, 0.0), Vec2::new(skid_w, SLED_SKID_HALF_Y)),
        (Vec2::new(left_pad_cx, pad_cy), Vec2::new(left_pad_w, pad_h)),
        (
            Vec2::new(right_pad_cx, pad_cy),
            Vec2::new(right_pad_w, pad_h),
        ),
        (
            Vec2::new(left_cheek_cx, cheek_cy),
            Vec2::new(left_cheek_w, cheek_h),
        ),
        (
            Vec2::new(right_cheek_cx, cheek_cy),
            Vec2::new(right_cheek_w, cheek_h),
        ),
        (Vec2::new(stop_cx, stop_cy), Vec2::new(stop_w, stop_h)),
    ]
};

const SLED_PART_MASSES: [f32; 7] = [0.055, 0.055, 0.006, 0.006, 0.0025, 0.003, 0.0025];

/// An open-center heavy steel mobile launch table (130 kg) with curved steel
/// runners and flat booster bearing decks that carries the 135 kg heavy booster
/// upright along level timber rails across an excavated exhaust pit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrawlerSled {
    body: BodyId,
}

impl CrawlerSled {
    pub fn insert(world: &mut PhysicsWorld, entity: PhysicsId, motion: BodyMotion) -> Option<Self> {
        let body = BodyId::new(entity, BodyRole::PRIMARY);
        let colliders: [ColliderSpec; 7] = std::array::from_fn(|part| {
            let (center, half) = SLED_COLLIDER_BOXES[part];
            let mass = SLED_PART_MASSES[part];
            let inertia = mass * (half.x * half.x + half.y * half.y) / 3.0;
            let id = ColliderId::new(entity, ColliderRole::PRIMARY, part as u16);
            let mut spec = if part < 2 {
                // Horizontal capsule runners: dead-flat sole with 3 cm rounded
                // ski-tips that glide cleanly across sill lips.
                let mut capsule = ColliderSpec::capsule(id, half.x - half.y, half.y);
                capsule.local_angle = std::f32::consts::FRAC_PI_2;
                capsule
            } else {
                ColliderSpec::cuboid(id, half.x, half.y)
            };
            spec.local_position = center;
            spec.friction = if part < 2 {
                SLED_RUNNER_FRICTION
            } else if part < 4 {
                0.55
            } else {
                SLED_CHEEK_FRICTION
            };
            spec.mass_properties = Some(ColliderMassProperties {
                center: Vec2::ZERO,
                mass,
                inertia,
            });
            spec
        });
        let body_spec = BodySpec {
            position: motion.position,
            angle: motion.angle,
            linear_velocity: motion.linear_velocity,
            angular_velocity: motion.angular_velocity,
            ccd_enabled: true,
            additional_solver_iterations: 12,
            ..Default::default()
        };
        if !world.insert_body(body, body_spec, &colliders) {
            return None;
        }
        // Low-friction steel rollers on the runners and smooth lift guides on the
        // cheeks use Min combine; flat booster decks keep normal friction.
        for (part, spec) in colliders.iter().enumerate() {
            if part < 2 || part >= 4 {
                let handle = world.collider_handle(spec.id)?;
                world
                    .raw
                    .colliders
                    .get_mut(handle)?
                    .set_friction_combine_rule(rapier2d::prelude::CoefficientCombineRule::Min);
            }
        }
        Some(Self { body })
    }

    pub fn body(self) -> BodyId {
        self.body
    }

    pub fn colliders(self) -> [ColliderId; 7] {
        std::array::from_fn(|part| {
            ColliderId::new(self.body.entity, ColliderRole::PRIMARY, part as u16)
        })
    }

    pub fn skid_colliders(self) -> [ColliderId; 2] {
        let all = self.colliders();
        [all[0], all[1]]
    }

    pub fn deck_colliders(self) -> [ColliderId; 2] {
        let all = self.colliders();
        [all[2], all[3]]
    }

    pub fn handle_collider(self) -> ColliderId {
        // Grip the mid-height right cradle cheek rather than the high tank-stop
        // post so pushing the 265 kg sled+booster stays near its center of mass.
        self.colliders()[5]
    }

    pub fn is_collider(self, id: ColliderId) -> bool {
        id.entity == self.body.entity && id.role == ColliderRole::PRIMARY && id.part < 7
    }

    /// True for the waist-height push/pull handle collider so grabbing the
    /// sled drives horizontally near its center of mass instead of lifting the
    /// ankle-height rear runner like a wheelbarrow.
    pub fn is_handle(self, id: ColliderId) -> bool {
        id == self.handle_collider()
    }
}

/// Optional forged upper-stage spacecraft core bolted axially atop the heavy
/// propellant tank before crew harness latching and liftoff.
#[derive(Debug, Clone, Copy)]
pub struct PayloadStage {
    pub body: LooseWood,
    pub clamp: JointId,
}

impl PayloadStage {
    pub fn collider(self) -> ColliderId {
        ColliderId::new(self.body.body.entity, ColliderRole::PRIMARY, 0)
    }
}

/// Structural assembly rules for a Tier-2 crewed heavy launch complex.
#[derive(Debug, Clone, Copy)]
pub struct HeavyLaunchPad {
    pub sled: CrawlerSled,
    /// Rail sill collider beneath the sled's right skid when positioned over the pit.
    pub sled_support: ColliderId,
    pub sled_lock: JointId,
    /// Cantilevered gantry loading deck on the left sill, flush with the booster nose.
    pub gantry_deck: LooseWood,
    pub clamp: JointId,
    pub harness: JointId,
    pub payload: Option<PayloadStage>,
}

/// Issued by the first live heavy ignition pulse. Rechecks clamp, optional
/// upper-stage payload clamp, crew harness, and exhaust clearance on every
/// burn step without constraining trajectory.
#[derive(Debug, Clone)]
pub struct CrewedFlight {
    motor: BodyId,
    tank: BodyId,
    pilot: BodyId,
    clamp: JointId,
    harness: JointId,
    harness_root: BodyId,
    payload: Option<(BodyId, JointId)>,
}

impl HeavyLaunchPad {
    fn support_ground(self, world: &PhysicsWorld) -> Option<(BodyId, BodyId)> {
        let sill = world.collider_body(self.sled_support)?;
        let ground = ground_root(world, sill);
        (world.body_kind(ground) != Some(BodyKind::Dynamic)).then_some((sill, ground))
    }

    /// True while both the rail sill and the gantry loading deck remain
    /// structurally tied to the same non-dynamic planetary ground body.
    pub fn pad_intact(self, world: &PhysicsWorld) -> bool {
        let Some((_, ground)) = self.support_ground(world) else {
            return false;
        };
        ground_root(world, self.gantry_deck.body) == ground
    }

    pub fn sled_locked(self, world: &PhysicsWorld) -> bool {
        let Some((sill, _)) = self.support_ground(world) else {
            return false;
        };
        world.connection(self.sled_lock).is_some_and(|c| {
            c.failure.is_none() && c.root_body == sill && c.body == self.sled.body()
        })
    }

    pub fn mounted(self, world: &PhysicsWorld, booster: &Thruster, tank: &PropellantTank) -> bool {
        world.connection(self.clamp).is_some_and(|c| {
            c.failure.is_none() && c.root_body == tank.body() && c.body == booster.body()
        })
    }

    /// True when no upper-stage payload is configured, or when the configured
    /// payload core is structurally clamped onto the heavy propellant tank.
    pub fn payload_mounted(self, world: &PhysicsWorld, tank: &PropellantTank) -> bool {
        match self.payload {
            None => true,
            Some(stage) => world.connection(stage.clamp).is_some_and(|c| {
                c.failure.is_none() && c.root_body == tank.body() && c.body == stage.body.body
            }),
        }
    }

    pub fn harnessed(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        tank: &PropellantTank,
    ) -> bool {
        let root_body = self.payload.map_or(tank.body(), |stage| stage.body.body);
        pilot.harness(world) == Some(self.harness)
            && world.connection(self.harness).is_some_and(|c| {
                c.failure.is_none() && c.root_body == root_body && c.body == pilot.body()
            })
    }

    /// Check that the heavy booster stands upright and settled across both
    /// skids of the crawler sled.
    pub fn booster_seated(self, world: &PhysicsWorld, booster: &Thruster) -> Option<Vec2> {
        let pose = world.motion(booster.body())?;
        let sled_pose = world.motion(self.sled.body())?;
        let axis = Vec2::from_radians(pose.angle);
        let sled_up = Vec2::Y.rotate_radians(sled_pose.angle);
        if axis.dot(sled_up) < 0.99 {
            return None;
        }
        let bell = pose.position - axis * booster.spec().half.x;
        let slip = world.velocity_at_point(booster.body(), bell)?
            - world.velocity_at_point(self.sled.body(), bell)?;
        let across = right(axis);
        if slip.dot(across).abs() > 0.15
            || slip.dot(axis).abs() > 0.35
            || (pose.angular_velocity - sled_pose.angular_velocity).abs() > MAX_BEARING_SPIN
        {
            return None;
        }
        let [left_deck, right_deck] = self.sled.deck_colliders();
        let has_contact = world.surface_contacts(booster.collider()).any(|c| {
            (c.collider == left_deck || c.collider == right_deck)
                && Board::bears(&c, axis, Board::max_sink(world))
        });
        if !has_contact {
            return None;
        }
        // Require both booster shoulders to sit squarely on the two flat steel
        // bearing decks outside the open blast bay.
        let lip_offset = 0.5 * (SLED_BAY_HALF + booster.spec().half.y);
        let tol = Board::max_sink(world) + GAP;
        for (deck, sign) in [(left_deck, -1.0_f32), (right_deck, 1.0)] {
            let lip = bell + across * (sign * lip_offset);
            let (surface, _) = world.nearest_boundary_point(deck, lip)?;
            if surface.distance_to(lip) > tol {
                return None;
            }
        }
        Some(axis)
    }

    fn sled_settled(self, world: &PhysicsWorld, ground: BodyId) -> Option<(Vec2, Vec2)> {
        let sled_pose = world.motion(self.sled.body())?;
        let ground_pose = world.motion(ground)?;
        let sled_up = Vec2::Y.rotate_radians(sled_pose.angle);
        let slip = world.velocity_at_point(self.sled.body(), sled_pose.position)?
            - world.velocity_at_point(ground, sled_pose.position)?;
        if slip.length() > 0.15
            || (sled_pose.angular_velocity - ground_pose.angular_velocity).abs() > MAX_BEARING_SPIN
        {
            return None;
        }
        let [left_skid, right_skid] = self.sled.skid_colliders();
        let right_contact = world.surface_contacts(right_skid).any(|c| {
            c.collider == self.sled_support && Board::bears(&c, sled_up, Board::max_sink(world))
        });
        let left_contact = world.surface_contacts(left_skid).any(|c| {
            world
                .collider_body(c.collider)
                .is_some_and(|b| ground_root(world, b) == ground)
                && Board::bears(&c, sled_up, Board::max_sink(world))
        });
        if !right_contact && !left_contact {
            return None;
        }
        let sled_right = right(sled_up);
        let tol = Board::max_sink(world) + GAP;
        let right_foot = sled_pose.position + sled_right * 0.40 - sled_up * SLED_SKID_HALF_Y;
        let (right_surface, _) = world.nearest_boundary_point(self.sled_support, right_foot)?;
        if right_surface.distance_to(right_foot) > tol {
            return None;
        }
        let left_foot = sled_pose.position - sled_right * 0.40 - sled_up * SLED_SKID_HALF_Y;
        let left_ok = left_contact
            || world
                .cast_ray(
                    left_foot + sled_up * 0.05,
                    -sled_up,
                    crate::world::RayCastOptions {
                        exclude_entity: Some(self.sled.body().entity),
                        max_distance: 0.05 + tol,
                        ..Default::default()
                    },
                )
                .and_then(|hit| world.collider_body(hit.collider))
                .is_some_and(|b| ground_root(world, b) == ground);
        left_ok.then_some((sled_pose.position, sled_up))
    }

    /// Lock the crawler sled onto the rail sill once its open blast bay is
    /// rolled squarely over the excavated exhaust pit (`exhaust_clear`).
    pub(in crate::spaceling) fn lock_fit(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        booster: &Thruster,
        facing: f32,
    ) -> Option<(Vec2, ConnectionSpec)> {
        if self.sled_locked(world)
            || world.connection(self.sled_lock).is_some()
            || !self.pad_intact(world)
        {
            return None;
        }
        let (sill, ground) = self.support_ground(world)?;
        let suit = pilot.snapshot(world)?;
        if ground_root(world, world.collider_body(suit.support?.collider)?) != ground
            || suit.needs_get_up()
            || suit.relative_speed.abs() > 0.12
            || pilot.grip(world).is_some()
            || pilot.harness(world).is_some()
        {
            return None;
        }
        let (sled_pos, sled_up) = self.sled_settled(world, ground)?;
        let axis = self.booster_seated(world, booster)?;
        if axis.dot(sled_up) < 0.99 || !booster.exhaust_clear(world) {
            return None;
        }
        let sled_right = right(sled_up);
        let pin_foot = sled_pos + sled_right * 0.34 - sled_up * SLED_SKID_HALF_Y;
        let pin_top = sled_pos + sled_right * 0.54 + sled_up * SLED_SKID_HALF_Y;
        let (surface, _) = world.nearest_boundary_point(self.sled_support, pin_foot)?;
        if surface.distance_to(pin_foot) > 0.03 {
            return None;
        }
        let [_, right_skid] = self.sled.skid_colliders();
        let hand = pilot
            .reachable_surface(world, right_skid, facing, Some(pin_top))
            .or_else(|| {
                pilot.reachable_surface(world, self.sled.handle_collider(), facing, None)
            })?;
        if suit.motion.position.distance_to(hand) > REACH {
            return None;
        }
        // Place the rail-clamp reaction symmetrically on the sled centerline so
        // the 580 kg vertical rocket stack carries zero cantilever bending.
        let lock_root = sled_pos - sled_up * SLED_SKID_HALF_Y;
        Some((
            hand,
            ConnectionSpec {
                root_body: sill,
                body: self.sled.body(),
                root: lock_root,
                axis: sled_up,
                connection: Connection::new(HULL, Beam::new(0.28, 0.30, 0.16)).ok()?,
                bends: false,
            },
        ))
    }

    /// Clamp the heavy propellant tank axially onto the heavy booster nose once
    /// the crawler sled is locked and the tank rests flush and centered.
    pub(in crate::spaceling) fn clamp_fit(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        booster: &Thruster,
        tank: &PropellantTank,
        facing: f32,
    ) -> Option<(Vec2, ConnectionSpec)> {
        if !self.sled_locked(world)
            || !self.pad_intact(world)
            || world.connection(self.clamp).is_some()
            || world.joints_on(booster.body()).next().is_some()
            || world.joints_on(tank.body()).next().is_some()
        {
            return None;
        }
        let (_, ground) = self.support_ground(world)?;
        let suit = pilot.snapshot(world)?;
        if ground_root(world, world.collider_body(suit.support?.collider)?) != ground
            || suit.needs_get_up()
            || suit.relative_speed.abs() > 0.15
            || pilot.grip(world).is_some()
            || pilot.harness(world).is_some()
        {
            return None;
        }
        let axis = self.booster_seated(world, booster)?;
        let board = Board::level(world, tank.as_payload(), axis)?;
        let booster_pose = world.motion(booster.body())?;
        let tank_pose = world.motion(tank.body())?;
        let root = booster_pose.position + axis * booster.spec().half.x;
        let tank_bottom = board.center - axis * board.half_height;
        if (tank_bottom - root).dot(axis).abs() > TANK_ALIGN_TOLERANCE
            || (board.center - root).dot(right(axis)).abs() > TANK_ALIGN_TOLERANCE
        {
            return None;
        }
        let slip = world.velocity_at_point(tank.body(), root)?
            - world.velocity_at_point(booster.body(), root)?;
        if slip.length() > 0.15
            || (tank_pose.angular_velocity - booster_pose.angular_velocity).abs() > MAX_BEARING_SPIN
        {
            return None;
        }
        let hand_target = root - right(axis) * (facing.signum() * booster.spec().half.y);
        if suit.motion.position.distance_to(hand_target) > REACH {
            return None;
        }
        let corner = board.center - right(axis) * (facing.signum() * (board.half_width - GAP));
        let hand = pilot
            .reachable_surface(world, tank.collider(), facing, Some(corner))
            .or_else(|| pilot.reachable_surface(world, tank.collider(), facing, None))?;
        Some((
            hand,
            ConnectionSpec {
                root_body: tank.body(),
                body: booster.body(),
                root,
                axis,
                connection: Connection::new(HULL, Beam::new(0.20, 0.44, 0.32)).ok()?,
                bends: false,
            },
        ))
    }

    /// Clamp the forged upper-stage spacecraft core axially atop the mounted
    /// heavy propellant tank once it rests upright, centered, and steady.
    pub(in crate::spaceling) fn payload_clamp_fit(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        booster: &Thruster,
        tank: &PropellantTank,
        facing: f32,
    ) -> Option<(Vec2, ConnectionSpec)> {
        let stage = self.payload?;
        if !self.sled_locked(world)
            || !self.pad_intact(world)
            || !self.mounted(world, booster, tank)
            || self.payload_mounted(world, tank)
            || world.connection(stage.clamp).is_some()
            || world.joints_on(stage.body.body).next().is_some()
        {
            return None;
        }
        let (_, ground) = self.support_ground(world)?;
        let suit = pilot.snapshot(world)?;
        if ground_root(world, world.collider_body(suit.support?.collider)?) != ground
            || suit.needs_get_up()
            || suit.relative_speed.abs() > 0.15
            || pilot.grip(world).is_some()
            || pilot.harness(world).is_some()
        {
            return None;
        }
        let axis = self.booster_seated(world, booster)?;
        let tank_pose = world.motion(tank.body())?;
        let core_pose = world.motion(stage.body.body)?;
        let core_up = Vec2::Y.rotate_radians(core_pose.angle);
        let core_right = Vec2::X.rotate_radians(core_pose.angle);
        let upright = core_up.dot(axis).abs() >= 0.96;
        let sideways_flat = (stage.body.half.x - stage.body.half.y).abs() < 1e-4
            && core_right.dot(axis).abs() >= 0.96;
        if !upright && !sideways_flat {
            return None;
        }
        let root = tank_pose.position + axis * tank.spec().half.x;
        let core_bottom = core_pose.position - axis * stage.body.half.y;
        if (core_bottom - root).dot(axis).abs() > 0.045
            || (core_pose.position - root).dot(right(axis)).abs() > 0.065
        {
            return None;
        }
        let slip = world.velocity_at_point(stage.body.body, root)?
            - world.velocity_at_point(tank.body(), root)?;
        if slip.length() > 0.20
            || (core_pose.angular_velocity - tank_pose.angular_velocity).abs() > MAX_BEARING_SPIN
        {
            return None;
        }
        let core_collider = stage.collider();
        let touches_tank = world
            .surface_contacts(core_collider)
            .any(|c| c.collider == tank.collider());
        if !touches_tank {
            return None;
        }
        let across = right(axis);
        let corner = root - across * (facing.signum() * stage.body.half.x) + axis * 0.08;
        let hand = pilot
            .reachable_surface(world, core_collider, facing, Some(corner))
            .or_else(|| pilot.reachable_surface(world, core_collider, facing, None))?;
        Some((
            hand,
            ConnectionSpec {
                root_body: tank.body(),
                body: stage.body.body,
                root,
                axis,
                connection: Connection::new(HULL, Beam::new(0.20, 0.44, 0.24)).ok()?,
                bends: false,
            },
        ))
    }

    /// Bolt the structural crew harness between the heavy tank's top crew deck
    /// (or the bolted upper-stage spacecraft core when present) and the armored
    /// spaceling standing centered on top of it.
    pub(in crate::spaceling) fn harness_fit(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        booster: &Thruster,
        tank: &PropellantTank,
    ) -> Option<(Vec2, ConnectionSpec)> {
        if !self.sled_locked(world)
            || !self.pad_intact(world)
            || !self.mounted(world, booster, tank)
            || !self.payload_mounted(world, tank)
            || pilot.harness(world).is_some()
            || world.connection(self.harness).is_some()
            || pilot.grip(world).is_some()
        {
            return None;
        }
        let axis = self.booster_seated(world, booster)?;
        let suit = pilot.snapshot(world)?;
        let (root_body, expected_collider, deck) = if let Some(stage) = self.payload {
            let core_pose = world.motion(stage.body.body)?;
            (
                stage.body.body,
                stage.collider(),
                core_pose.position + axis * stage.body.half.y,
            )
        } else {
            let tank_pose = world.motion(tank.body())?;
            (
                tank.body(),
                tank.collider(),
                tank_pose.position + axis * tank.spec().half.x,
            )
        };
        if suit.needs_get_up()
            || suit.relative_speed.abs() > 0.15
            || suit.support?.collider != expected_collider
        {
            return None;
        }
        let across = right(axis);
        if (suit.motion.position - deck).dot(across).abs() > HARNESS_SEAT_TOLERANCE
            || Vec2::Y.rotate_radians(suit.motion.angle).dot(axis) < 0.96
        {
            return None;
        }
        Some((
            deck,
            ConnectionSpec {
                root_body,
                body: pilot.body(),
                root: deck,
                axis,
                connection: Connection::new(HULL, Beam::new(0.18, 0.30, 0.25)).ok()?,
                bends: false,
            },
        ))
    }

    pub fn ready(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        booster: &Thruster,
        tank: &PropellantTank,
    ) -> bool {
        let has_propellant = tank.fuel() > 0.0 || booster.remaining() > 0.0;
        let tank_joints: Vec<_> = world.joints_on(tank.body()).collect();
        let stack_clean = if let Some(stage) = self.payload {
            let core_joints: Vec<_> = world.joints_on(stage.body.body).collect();
            self.payload_mounted(world, tank)
                && tank_joints.len() == 2
                && tank_joints.contains(&self.clamp)
                && tank_joints.contains(&stage.clamp)
                && core_joints.len() == 2
                && core_joints.contains(&stage.clamp)
                && core_joints.contains(&self.harness)
        } else {
            tank_joints.len() == 2
                && tank_joints.contains(&self.clamp)
                && tank_joints.contains(&self.harness)
        };
        self.sled_locked(world)
            && self.pad_intact(world)
            && self.mounted(world, booster, tank)
            && self.harnessed(pilot, world, tank)
            && self.booster_seated(world, booster).is_some()
            && has_propellant
            && booster.exhaust_clear(world)
            && world.joints_on(booster.body()).eq([self.clamp])
            && stack_clean
    }

    /// Verify pad, mount, optional upper-stage payload, crew harness, and
    /// exhaust, then deliver the first heavy ignition pulse in the same step.
    pub fn ignite(
        self,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        booster: &mut Thruster,
        tank: &mut PropellantTank,
        steer: f32,
        dt: f32,
    ) -> Option<CrewedFlight> {
        if !self.ready(pilot, world, booster, tank)
            || booster.fire_with_tank_and_gimbal(world, Some(tank), steer, dt) <= 0.0
        {
            return None;
        }
        Some(CrewedFlight {
            motor: booster.body(),
            tank: tank.body(),
            pilot: pilot.body(),
            clamp: self.clamp,
            harness: self.harness,
            harness_root: self.payload.map_or(tank.body(), |s| s.body.body),
            payload: self.payload.map(|s| (s.body.body, s.clamp)),
        })
    }
}

impl CrewedFlight {
    /// Recheck the booster clamp, optional payload clamp, pilot harness
    /// (dead-man switch), and clear exhaust on every flight step. Unlatching
    /// or losing a joint closes the valve immediately without spending
    /// remaining propellant.
    pub fn fire(
        &self,
        world: &mut PhysicsWorld,
        booster: &mut Thruster,
        tank: &mut PropellantTank,
        steer: f32,
        dt: f32,
    ) -> f32 {
        let clamp_ok = world.connection(self.clamp).is_some_and(|c| {
            c.failure.is_none() && c.root_body == self.tank && c.body == self.motor
        });
        let payload_ok = self.payload.is_none_or(|(core_body, core_clamp)| {
            world.connection(core_clamp).is_some_and(|c| {
                c.failure.is_none() && c.root_body == self.tank && c.body == core_body
            })
        });
        let harness_ok = world.connection(self.harness).is_some_and(|c| {
            c.failure.is_none() && c.root_body == self.harness_root && c.body == self.pilot
        });
        if booster.body() != self.motor
            || tank.body() != self.tank
            || !clamp_ok
            || !payload_ok
            || !harness_ok
            || !booster.nozzle_clear(world)
        {
            return 0.0;
        }
        booster.fire_with_tank_and_gimbal(world, Some(tank), steer, dt)
    }
}

#[cfg(test)]
mod tests;
