//! Elevated Tier-2 crewed heavy launch complex (`HeavyPadLaunch`), two-stage
//! physical escape out the top of the Clock (`BoosterBurn` -> `StageSeparation`
//! -> `JetpackClimb`), persistent floor monument (`HeavyMonument`), and the
//! retro-braked orbital `RecoveryDrop` that answers a living Clock's Tier-1
//! beacon rocket (`rockets_launched >= 1`).
//!
//! All heavy hardware is 100% canonical `engine-rapier`:
//! - `CrawlerSled` (`130 kg` open-throat steel table with curved runners)
//! - `ThrusterSpec::HEAVY` (`135 kg` dry, `14.4 kN`, `2.00 m` exhaust length)
//! - `TankSpec::HEAVY` (`45 kg` dry, `150 kg` propellant capacity, `50 kg/s`)
//! - Two `75.0 kg` (`0.50 m x 0.50 m`) evergreen-density timber blocks
//! - Autonomous `CrewLauncher` + `CrewedFlight` + real `FixedJoint` harness.
//!
//! Because Clock's uniform `18 m/s^2` gravity never falls off with altitude,
//! the `3.0 s` Stage-1 heavy booster burn carries the `580.7 -> 430.7 kg`
//! stack to `~44 m` altitude at `+32 m/s` (past the lower Clock digits). At
//! tank burnout, the pilot releases its real structural crew harness
//! (`detach_harness`), leaving the spent `180 kg` Stage-1 booster + empty tank
//! to arc ballistically back down while the armored spaceling lights its
//! canonical suit jetpack off the live `+32 m/s` velocity frame and climbs at
//! `+41 m/s` right out the top of 4:3, 5:3, and 16:9 Clock frames.

use super::*;
use engine_common::{ClockCrewLaunch, ClockCrewLaunchStage};
use engine_material::{Beam, Connection, HULL};
use engine_rapier::{
    spaceling::{
        joinery::{
            CrawlerSled, CrewedFlight, HeavyLaunchPad,
            heavy_launch::{
                GANTRY_DECK_EDGE_X, SLED_DECK_HEIGHT, SLED_OUTER_HALF, SLED_SKID_HALF_Y,
            },
        },
        shelter::{
            build::Fastening,
            crew_launch::{CrewLaunchStage, CrewLaunchView, CrewLauncher},
        },
    },
    thruster::{PropellantTank, TankSpec, Thruster, ThrusterSpec},
    tree::{DRAG, LooseWood},
    world::{
        BodyMotion, BodySpec, ColliderId, ColliderMassProperties, ColliderRole, ConnectionSpec,
        JointId, JointRole,
    },
};
use std::f32::consts::FRAC_PI_2;

pub(crate) const HEAVY_LEFT_TRESTLE: PhysicsId =
    PhysicsId::new(canonical::STRANDED_HEAVY_LAUNCH.start);
pub(crate) const HEAVY_RIGHT_TRESTLE: PhysicsId =
    PhysicsId::new(canonical::STRANDED_HEAVY_LAUNCH.start + 1);
pub(crate) const HEAVY_GANTRY_PIER: PhysicsId =
    PhysicsId::new(canonical::STRANDED_HEAVY_LAUNCH.start + 2);
pub(crate) const HEAVY_GANTRY_DECK: PhysicsId =
    PhysicsId::new(canonical::STRANDED_HEAVY_LAUNCH.start + 3);
pub(crate) const HEAVY_SLED: PhysicsId = PhysicsId::new(canonical::STRANDED_HEAVY_LAUNCH.start + 4);
pub(crate) const HEAVY_BOOSTER: PhysicsId =
    PhysicsId::new(canonical::STRANDED_HEAVY_LAUNCH.start + 5);
pub(crate) const HEAVY_TANK: PhysicsId = PhysicsId::new(canonical::STRANDED_HEAVY_LAUNCH.start + 6);
pub(crate) const HEAVY_FEEDSTOCK: [PhysicsId; 2] = [
    PhysicsId::new(canonical::STRANDED_HEAVY_LAUNCH.start + 7),
    PhysicsId::new(canonical::STRANDED_HEAVY_LAUNCH.start + 8),
];
pub(crate) const RECOVERY_POD: PhysicsId =
    PhysicsId::new(canonical::STRANDED_HEAVY_LAUNCH.start + 9);

/// Height of the heavy rail sills above `layout.floor_y`
/// (`2.20 m > ThrusterSpec::HEAVY.exhaust_length = 2.00 m`).
pub(crate) const HEAVY_DECK_TOP: f32 = 2.20;
pub(crate) const HEAVY_SILL_HALF_Y: f32 = 0.10;
const HEAVY_VENT_HALF: f32 = 0.21;
const HEAVY_LEFT_OUTER: f32 = 4.20;
const HEAVY_RIGHT_OUTER: f32 = 2.81;
const HEAVY_LEFT_HALF_X: f32 = (HEAVY_LEFT_OUTER - HEAVY_VENT_HALF) * 0.5;
const HEAVY_RIGHT_HALF_X: f32 = (HEAVY_RIGHT_OUTER - HEAVY_VENT_HALF) * 0.5;
const HEAVY_LEFT_CENTER_X: f32 = -HEAVY_VENT_HALF - HEAVY_LEFT_HALF_X;
const HEAVY_RIGHT_CENTER_X: f32 = HEAVY_VENT_HALF + HEAVY_RIGHT_HALF_X;
const HEAVY_PIER_HALF: Vec2 = Vec2::new(0.25, (HEAVY_DECK_TOP - 2.0 * HEAVY_SILL_HALF_Y) * 0.5);
const HEAVY_LEFT_OUTER_LEG_X: f32 = -3.45;
const HEAVY_LEFT_INNER_LEG_X: f32 = -0.75;
const HEAVY_RIGHT_INNER_LEG_X: f32 = 0.75;
const HEAVY_RIGHT_OUTER_LEG_X: f32 = 2.30;
const GANTRY_PIER_HEIGHT: f32 = 0.56;
const SLED_START_X: f32 = 0.95;
/// Starting pilot offset on `HEAVY_RIGHT_TRESTLE` beside the parked crawler sled.
pub(crate) const HEAVY_START_OFFSET_X: f32 = 1.88;
/// Quiet calm ticks after a living Clock's Tier-1 beacon rocket departs before
/// an orbital recovery drop descends to unlock Stage-2 crewed Clock escape.
pub(crate) const BEACON_RESPONSE_DELAY: u64 = 20 * SECOND;
/// Half-extents of the retro-braked orbital supply capsule (`0.50 m x 0.36 m`).
pub(crate) const RECOVERY_POD_HALF: Vec2 = Vec2::new(0.25, 0.18);
const RECOVERY_POD_MASS: f32 = 0.18;

/// Local `(offset, half_extents)` parts of `HEAVY_LEFT_TRESTLE` relative to its
/// body origin at `(pad_x + HEAVY_LEFT_CENTER_X, floor_y)`.
pub(crate) const HEAVY_LEFT_PARTS: [(Vec2, Vec2); 3] = [
    (
        Vec2::new(0.0, HEAVY_DECK_TOP - HEAVY_SILL_HALF_Y),
        Vec2::new(HEAVY_LEFT_HALF_X, HEAVY_SILL_HALF_Y),
    ),
    (
        Vec2::new(
            HEAVY_LEFT_INNER_LEG_X - HEAVY_LEFT_CENTER_X,
            HEAVY_PIER_HALF.y,
        ),
        HEAVY_PIER_HALF,
    ),
    (
        Vec2::new(
            HEAVY_LEFT_OUTER_LEG_X - HEAVY_LEFT_CENTER_X,
            HEAVY_PIER_HALF.y,
        ),
        HEAVY_PIER_HALF,
    ),
];

/// Local `(offset, half_extents)` parts of `HEAVY_RIGHT_TRESTLE` relative to
/// its body origin at `(pad_x + HEAVY_RIGHT_CENTER_X, floor_y)`.
pub(crate) const HEAVY_RIGHT_PARTS: [(Vec2, Vec2); 3] = [
    (
        Vec2::new(0.0, HEAVY_DECK_TOP - HEAVY_SILL_HALF_Y),
        Vec2::new(HEAVY_RIGHT_HALF_X, HEAVY_SILL_HALF_Y),
    ),
    (
        Vec2::new(
            HEAVY_RIGHT_INNER_LEG_X - HEAVY_RIGHT_CENTER_X,
            HEAVY_PIER_HALF.y,
        ),
        HEAVY_PIER_HALF,
    ),
    (
        Vec2::new(
            HEAVY_RIGHT_OUTER_LEG_X - HEAVY_RIGHT_CENTER_X,
            HEAVY_PIER_HALF.y,
        ),
        HEAVY_PIER_HALF,
    ),
];

/// Pick a clear closed-slab floor site for the `7.0 m` wide heavy launch
/// complex where both trestle bents bolt onto the same static floor body, clear
/// of the center drain, evergreen trunks, and any excluded sites (e.g. a
/// standing Tier-1 trestle or workshop mill).
pub(crate) fn choose_heavy_pad_x(
    layout: Layout,
    grove: &[crate::evergreen::Evergreen],
    world: &PhysicsWorld,
    avoid_xs: &[f32],
) -> Option<f32> {
    let candidates = [
        -18.0_f32, 18.0, 26.0, -26.0, 34.0, -34.0, 14.0, -14.0, 42.0, -42.0,
    ];
    let min_x = layout.bounds_min.x + layout.frame_width + HEAVY_LEFT_OUTER + 1.5;
    let max_x = layout.bounds_max.x - layout.frame_width - HEAVY_RIGHT_OUTER - 1.5;
    let drain = layout.drain_half_width();
    let mut tree_xs = Vec::new();
    for tree in grove {
        if let Some(m) = world.motion(tree.ball()) {
            tree_xs.push(m.position.x);
        }
    }
    for x in candidates {
        if x < min_x || x > max_x {
            continue;
        }
        // Keep the entire heavy trestle span outside the center drain.
        if (x - HEAVY_LEFT_OUTER) < drain + 1.0 && (x + HEAVY_RIGHT_OUTER) > -(drain + 1.0) {
            continue;
        }
        if tree_xs.iter().any(|&tx| (tx - x).abs() < 8.5) {
            continue;
        }
        if avoid_xs.iter().any(|&ax| (ax - x).abs() < 10.0) {
            continue;
        }
        let Some((left_floor, _)) = find_floor_body(world, x + HEAVY_LEFT_CENTER_X, layout.floor_y)
        else {
            continue;
        };
        let Some((right_floor, _)) =
            find_floor_body(world, x + HEAVY_RIGHT_CENTER_X, layout.floor_y)
        else {
            continue;
        };
        if left_floor == right_floor {
            return Some(x);
        }
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HeavyAscent {
    OnPad,
    BoosterBurn,
    StageSeparation,
    JetpackClimb,
    Escaped,
}

/// Active elevated Tier-2 crewed heavy launch complex and two-stage escape
/// state owned by a stranded spaceling while it builds, launches, and climbs
/// out the top of the Clock.
pub(crate) struct HeavyPadLaunch {
    pub(crate) pad_x: f32,
    pub(crate) deck_y: f32,
    pub(crate) trestles: [BodyId; 2],
    pub(crate) trestle_pins: [JointId; 2],
    pub(crate) pier: LooseWood,
    pub(crate) pier_joint: JointId,
    pub(crate) deck_joint: JointId,
    pub(crate) pad: HeavyLaunchPad,
    pub(crate) booster: Thruster,
    pub(crate) tank: PropellantTank,
    pub(crate) feedstock: Vec<LooseWood>,
    pub(crate) flight: Option<CrewedFlight>,
    pub(crate) launcher: CrewLauncher,
    pub(crate) tool: Fastening,
    pub(crate) ascent: HeavyAscent,
    pub(crate) paused: bool,
    pub(crate) firing: bool,
    pub(crate) harnessed: bool,
    pub(crate) fired: u64,
    pub(crate) origin_y: f32,
    pub(crate) height: f32,
    pub(crate) apogee: f32,
    pub(crate) departed_stage: bool,
}

/// Persistent heavy launch monument retained by `Scene` after the spaceling
/// leaves the Clock under its own power (`Gone::EscapedByRocket`): keeps the
/// elevated timber trestle, cantilevered gantry, locked crawler sled, and the
/// ballistically returning/settled spent Stage-1 heavy booster & empty tank
/// physically live and rendered on the Clock floor.
pub(crate) struct HeavyMonument {
    pub(crate) trestles: [BodyId; 2],
    pub(crate) pier: LooseWood,
    pub(crate) gantry_deck: LooseWood,
    pub(crate) sled: CrawlerSled,
    pub(crate) sled_lock: JointId,
    pub(crate) clamp: JointId,
    pub(crate) booster: Thruster,
    pub(crate) tank: PropellantTank,
    pub(crate) feedstock: Vec<LooseWood>,
    pub(crate) stage_removed: bool,
}

impl HeavyMonument {
    pub(crate) fn step(&mut self, world: &mut PhysicsWorld, layout: Layout) {
        if self.stage_removed {
            return;
        }
        if world.contains_body(self.booster.body()) {
            world.clear_body_forces(self.booster.body());
        }
        if world.contains_body(self.tank.body()) {
            world.clear_body_forces(self.tank.body());
        }
        // On shorter widescreen frames (e.g. 16:9), the uncrewed spent Stage-1
        // booster can coast past the top border; retire it cleanly once out.
        if let Some(pose) = world.motion(self.booster.body())
            && pose.position.y > layout.bounds_max.y + DEPARTURE_MARGIN
        {
            world.remove_connection(self.clamp);
            world.remove_entity(self.booster.body().entity);
            world.remove_entity(self.tank.body().entity);
            self.stage_removed = true;
        }
    }
}

/// Retro-braked orbital supply capsule that descends into a living Clock after
/// a stranded spaceling launches its Tier-1 beacon rocket, delivering the dry
/// Tier-2 heavy extraction kit onto a clear floor bank.
pub(crate) struct RecoveryDrop {
    pub(crate) body: BodyId,
    pub(crate) pad_x: f32,
    pub(crate) firing: bool,
    pub(crate) landed_ticks: u64,
}

impl RecoveryDrop {
    pub(crate) fn insert(world: &mut PhysicsWorld, layout: Layout, pad_x: f32) -> Option<Self> {
        let body = body_of(RECOVERY_POD);
        let collider_id = ColliderId::new(RECOVERY_POD, ColliderRole::PRIMARY, 0);
        let mut collider =
            ColliderSpec::cuboid(collider_id, RECOVERY_POD_HALF.x, RECOVERY_POD_HALF.y);
        let inertia = RECOVERY_POD_MASS
            * (RECOVERY_POD_HALF.x * RECOVERY_POD_HALF.x
                + RECOVERY_POD_HALF.y * RECOVERY_POD_HALF.y)
            / 3.0;
        collider.mass_properties = Some(ColliderMassProperties {
            center: Vec2::ZERO,
            mass: RECOVERY_POD_MASS,
            inertia,
        });
        collider.friction = 0.8;
        collider.restitution = 0.0;
        let start = Vec2::new(pad_x, layout.bounds_max.y - 1.5);
        let spec = BodySpec {
            position: start,
            angle: 0.0,
            linear_velocity: Vec2::new(0.0, -7.0),
            angular_velocity: 0.0,
            linear_damping: 0.25,
            angular_damping: 2.0,
            ccd_enabled: true,
            ..Default::default()
        };
        world.insert_body(body, spec, &[collider]).then_some(Self {
            body,
            pad_x,
            firing: true,
            landed_ticks: 0,
        })
    }

    pub(crate) fn drive_retro(&mut self, world: &mut PhysicsWorld, layout: Layout) {
        let Some(pose) = world.motion(self.body) else {
            self.firing = false;
            return;
        };
        let height = (pose.position.y - (layout.floor_y + RECOVERY_POD_HALF.y)).max(0.0);
        if height <= 0.12 && pose.linear_velocity.y.abs() <= 0.8 {
            self.firing = false;
            return;
        }
        let g = -world.gravity().y;
        // Guided descent speed tapers smoothly down to a 0.6 m/s soft touchdown.
        let desired_vy = -(0.6 + height * 0.45).min(14.0);
        let ay = (g + (desired_vy - pose.linear_velocity.y) * 5.0).clamp(0.0, g * 2.8);
        let ax = ((self.pad_x - pose.position.x) * 2.5 - pose.linear_velocity.x * 2.0)
            .clamp(-10.0, 10.0);
        let force = Vec2::new(ax, ay) * RECOVERY_POD_MASS;
        world.apply_force(self.body, force, true);
        // Gently keep the capsule upright.
        let torque = (-pose.angle * 3.0 - pose.angular_velocity * 1.5) * RECOVERY_POD_MASS;
        world.apply_torque(self.body, torque, true);
        self.firing = ay > g * 0.2;
    }

    pub(crate) fn post_step(
        &mut self,
        world: &mut PhysicsWorld,
        layout: Layout,
        puffs: &mut Vec<Puff>,
        age: u64,
    ) -> bool {
        if world.contains_body(self.body) {
            world.clear_body_forces(self.body);
        }
        let Some(pose) = world.motion(self.body) else {
            return true;
        };
        if self.firing && age.is_multiple_of(3) {
            puffs.push(Puff {
                point: pose.position - Vec2::Y * (RECOVERY_POD_HALF.y + 0.14),
                tick: age,
            });
        }
        let height = pose.position.y - (layout.floor_y + RECOVERY_POD_HALF.y);
        if height <= 0.15 && pose.linear_velocity.length() <= 0.8 {
            self.landed_ticks += 1;
        } else {
            self.landed_ticks = 0;
        }
        self.landed_ticks >= SECOND / 2
    }

    pub(crate) fn remove(&self, world: &mut PhysicsWorld) {
        world.remove_entity(self.body.entity);
    }
}

impl HeavyPadLaunch {
    /// Build the elevated `2.20 m` heavy timber launch trestle, cantilevered
    /// gantry service deck, `130 kg` `CrawlerSled`, dry `135 kg` heavy booster,
    /// dry `45 kg` heavy propellant tank, and two `75 kg` evergreen-density
    /// timber fuel blocks on the live Clock floor.
    pub(crate) fn insert(
        world: &mut PhysicsWorld,
        layout: Layout,
        pad_x: f32,
        pilot_entity: PhysicsId,
    ) -> Option<Self> {
        let floor_y = layout.floor_y;
        let deck_y = floor_y + HEAVY_DECK_TOP;
        let (left_floor, left_anchor) =
            find_floor_body(world, pad_x + HEAVY_LEFT_CENTER_X, floor_y)?;
        let (right_floor, right_anchor) =
            find_floor_body(world, pad_x + HEAVY_RIGHT_CENTER_X, floor_y)?;
        if left_floor != right_floor {
            return None;
        }

        let left_trestle = insert_trestle_bent(
            world,
            HEAVY_LEFT_TRESTLE,
            Vec2::new(pad_x + HEAVY_LEFT_CENTER_X, floor_y),
            &HEAVY_LEFT_PARTS,
        )?;
        let right_trestle = insert_trestle_bent(
            world,
            HEAVY_RIGHT_TRESTLE,
            Vec2::new(pad_x + HEAVY_RIGHT_CENTER_X, floor_y),
            &HEAVY_RIGHT_PARTS,
        )?;

        let left_pin = house_pin(left_trestle);
        let right_pin = house_pin(right_trestle);
        for (pin, root_body, body, root) in [
            (left_pin, left_floor, left_trestle, left_anchor),
            (right_pin, right_floor, right_trestle, right_anchor),
        ] {
            if world
                .insert_connection(
                    pin,
                    ConnectionSpec {
                        root_body,
                        body,
                        root,
                        axis: Vec2::Y,
                        connection: Connection::new(HULL, Beam::new(0.55, 0.55, HEAVY_DECK_TOP))
                            .expect("valid heavy trestle floor beam"),
                        bends: false,
                    },
                )
                .is_err()
            {
                return None;
            }
        }

        // Cantilevered gantry platform matching `CrewLauncher`'s exact geometry:
        // `-0.002` matches Spacewars' `heavy_launch.rs` so the gantry lip sits
        // flush (~0.6 mm) with the settled heavy booster nose under 18 m/s^2.
        let gantry_top =
            HEAVY_DECK_TOP + SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x - 0.002;
        let pier_half = Vec2::new(1.50, GANTRY_PIER_HEIGHT * 0.5);
        let pier_x = -(SLED_OUTER_HALF + 0.004) - pier_half.x;
        let pier = insert_timber(
            world,
            HEAVY_GANTRY_PIER,
            pier_half,
            Vec2::new(pad_x + pier_x, deck_y + pier_half.y),
            0.0,
            12,
        )?;
        let deck_h = (gantry_top - (HEAVY_DECK_TOP + GANTRY_PIER_HEIGHT)) * 0.5;
        let deck_half = Vec2::new(1.85, deck_h);
        let deck_x = -GANTRY_DECK_EDGE_X - deck_half.x;
        let gantry_deck = insert_timber(
            world,
            HEAVY_GANTRY_DECK,
            deck_half,
            Vec2::new(pad_x + deck_x, floor_y + gantry_top - deck_h),
            0.0,
            12,
        )?;
        for part in [pier, gantry_deck] {
            world.set_damping(part.body, DRAG, DRAG);
        }

        let pier_joint = JointId::new(HEAVY_GANTRY_PIER, JointRole::PRIMARY);
        if world
            .insert_connection(
                pier_joint,
                ConnectionSpec {
                    root_body: left_trestle,
                    body: pier.body,
                    root: Vec2::new(pad_x + pier_x, deck_y),
                    axis: Vec2::Y,
                    connection: Connection::new(HULL, Beam::new(0.45, 0.45, GANTRY_PIER_HEIGHT))
                        .expect("valid heavy pier beam"),
                    bends: false,
                },
            )
            .is_err()
        {
            return None;
        }
        let deck_joint = JointId::new(HEAVY_GANTRY_DECK, JointRole::PRIMARY);
        if world
            .insert_connection(
                deck_joint,
                ConnectionSpec {
                    root_body: pier.body,
                    body: gantry_deck.body,
                    root: Vec2::new(pad_x + pier_x, deck_y + GANTRY_PIER_HEIGHT),
                    axis: Vec2::Y,
                    connection: Connection::new(HULL, Beam::new(0.45, 0.45, deck_h * 2.0))
                        .expect("valid heavy gantry deck beam"),
                    bends: false,
                },
            )
            .is_err()
        {
            return None;
        }

        // Park the 130 kg steel crawler sled + dry 135 kg heavy booster on the
        // right trestle rail (exhaust blocked until rolled over the 0.42 m pit).
        let sled = CrawlerSled::insert(
            world,
            HEAVY_SLED,
            BodyMotion {
                position: Vec2::new(pad_x + SLED_START_X, deck_y + SLED_SKID_HALF_Y),
                angle: 0.0,
                linear_velocity: Vec2::ZERO,
                angular_velocity: 0.0,
            },
        )?;
        let booster_y = deck_y + SLED_DECK_HEIGHT + ThrusterSpec::HEAVY.half.x;
        let booster = Thruster::insert_with_spec(
            world,
            HEAVY_BOOSTER,
            BodyMotion {
                position: Vec2::new(pad_x + SLED_START_X, booster_y),
                angle: FRAC_PI_2,
                linear_velocity: Vec2::ZERO,
                angular_velocity: 0.0,
            },
            ThrusterSpec::HEAVY,
            0.0,
        )?;

        // Dry 45 kg heavy tank + two 75.0 kg evergreen-density timber blocks on
        // the cantilevered gantry service deck.
        let tank = PropellantTank::insert_with_spec(
            world,
            HEAVY_TANK,
            BodyMotion {
                position: Vec2::new(pad_x - 0.86, floor_y + gantry_top + TankSpec::HEAVY.half.x),
                angle: FRAC_PI_2,
                linear_velocity: Vec2::ZERO,
                angular_velocity: 0.0,
            },
            TankSpec::HEAVY,
            0.0,
        )?;

        let mut feedstock = Vec::with_capacity(2);
        for (id, offset_x) in HEAVY_FEEDSTOCK.into_iter().zip([-2.55_f32, -3.20]) {
            let block = insert_timber(
                world,
                id,
                Vec2::splat(0.25),
                Vec2::new(pad_x + offset_x, floor_y + gantry_top + 0.25),
                0.0,
                8,
            )?;
            world.set_damping(block.body, DRAG, DRAG);
            feedstock.push(block);
        }

        let pad = HeavyLaunchPad {
            sled,
            sled_support: deck_collider(HEAVY_RIGHT_TRESTLE),
            sled_lock: JointId::new(HEAVY_SLED, JointRole::PRIMARY),
            gantry_deck,
            clamp: JointId::new(HEAVY_BOOSTER, JointRole::PRIMARY),
            harness: JointId::new(pilot_entity, JointRole::new(31)),
            payload: None,
        };

        Some(Self {
            pad_x,
            deck_y,
            trestles: [left_trestle, right_trestle],
            trestle_pins: [left_pin, right_pin],
            pier,
            pier_joint,
            deck_joint,
            pad,
            booster,
            tank,
            feedstock,
            flight: None,
            launcher: CrewLauncher::default(),
            tool: Fastening::default(),
            ascent: HeavyAscent::OnPad,
            paused: false,
            firing: false,
            harnessed: false,
            fired: 0,
            origin_y: booster_y,
            height: 0.0,
            apogee: 0.0,
            departed_stage: false,
        })
    }

    pub(crate) fn view(&self) -> CrewLaunchView<'_> {
        CrewLaunchView {
            pad: self.pad,
            booster: &self.booster,
            tank: &self.tank,
            feedstock: &self.feedstock,
            airborne: self.flight.is_some(),
        }
    }

    pub(crate) fn diagnostics(&self) -> ClockCrewLaunch {
        let stage = match self.ascent {
            HeavyAscent::OnPad => map_crew_stage(self.launcher.stage()),
            HeavyAscent::BoosterBurn => ClockCrewLaunchStage::BoosterBurn,
            HeavyAscent::StageSeparation => ClockCrewLaunchStage::StageSeparation,
            HeavyAscent::JetpackClimb => ClockCrewLaunchStage::JetpackClimb,
            HeavyAscent::Escaped => ClockCrewLaunchStage::Escaped,
        };
        ClockCrewLaunch {
            stage,
            fuel_grams: (self.tank.fuel() * 1_000_000.0)
                .round()
                .clamp(0.0, 999_999.0) as u32,
            firing: self.firing,
            harnessed: self.harnessed,
            airborne: self.flight.is_some(),
            separated: matches!(
                self.ascent,
                HeavyAscent::StageSeparation | HeavyAscent::JetpackClimb | HeavyAscent::Escaped
            ),
            height_milli: (self.height * 1000.0).round() as i32,
            apogee_milli: (self.apogee * 1000.0).round() as i32,
            escaped: self.ascent == HeavyAscent::Escaped,
        }
    }

    pub(crate) fn can_grip(&self, sled_locked: bool, mounted: bool, collider: ColliderId) -> bool {
        if self.flight.is_some() {
            return false;
        }
        (!sled_locked && self.pad.sled.is_handle(collider))
            || (!mounted && collider == self.tank.collider())
            || self
                .feedstock
                .iter()
                .any(|piece| piece.body.entity == collider.entity)
    }

    fn on_complex(&self, suit: SpacelingSnapshot) -> bool {
        let Some(support) = suit.support else {
            return false;
        };
        let entity = support.collider.entity;
        entity == HEAVY_LEFT_TRESTLE
            || entity == HEAVY_RIGHT_TRESTLE
            || entity == HEAVY_GANTRY_PIER
            || entity == HEAVY_GANTRY_DECK
            || entity == HEAVY_SLED
            || entity == HEAVY_BOOSTER
            || entity == HEAVY_TANK
            || self.feedstock.iter().any(|p| p.body.entity == entity)
    }

    fn revisit_spot(&self, world: &PhysicsWorld) -> Vec2 {
        if !self.pad.sled_locked(world) {
            Vec2::new(self.pad_x + HEAVY_START_OFFSET_X, self.deck_y)
        } else {
            let gantry_top = self.deck_y + SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x;
            Vec2::new(self.pad_x - 1.55, gantry_top)
        }
    }

    /// Pause assembly cleanly on a Clock event without losing locked sled,
    /// clamped tank, or pressed propellant mass. Once ignited, ascent never
    /// pauses.
    pub(crate) fn pause(&mut self, world: &mut PhysicsWorld, spaceling: &mut SpacelingAssembly) {
        if self.flight.is_some() {
            return;
        }
        spaceling.release_grip(world);
        self.tool = Fastening::default();
        self.paused = true;
    }

    /// Pre-step Stage-1 heavy booster ignition and continuous burn.
    pub(crate) fn drive_engine(
        &mut self,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        around: Surroundings<'_>,
    ) {
        if self.ascent == HeavyAscent::Escaped {
            self.firing = false;
            return;
        }
        let burned = if let Some(flight) = &self.flight {
            if self.ascent == HeavyAscent::BoosterBurn && self.firing {
                flight.fire(world, &mut self.booster, &mut self.tank, 0.0, DT) > 0.0
            } else {
                false
            }
        } else if around.quiet_floor() && self.launcher.fire_held() {
            self.flight = self
                .pad
                .ignite(pilot, world, &mut self.booster, &mut self.tank, 0.0, DT);
            if self.flight.is_some() {
                if let Some(pose) = world.motion(pilot.body()) {
                    self.origin_y = pose.position.y;
                }
                // Clear air drag on the ascending rocket bodies so the Stage-1
                // burn matches true canonical vacuum/high-altitude ballistics.
                world.set_damping(self.booster.body(), 0.0, 0.0);
                world.set_damping(self.tank.body(), 0.0, 0.0);
                self.ascent = HeavyAscent::BoosterBurn;
            }
            self.flight.is_some()
        } else {
            false
        };
        self.firing = burned;
        if burned {
            self.fired += 1;
        }
    }

    /// Clear booster forces after the physics step, track pilot altitude and
    /// exhaust puffs, transition cleanly from Stage-1 burnout -> Stage-2
    /// harness separation -> suit jetpack climb, and return `true` the tick
    /// the spaceling clears the top of the Clock frame into space.
    pub(crate) fn post_step(
        &mut self,
        pilot: &mut SpacelingAssembly,
        world: &mut PhysicsWorld,
        layout: Layout,
        puffs: &mut Vec<Puff>,
        age: u64,
    ) -> bool {
        if world.contains_body(self.booster.body()) {
            world.clear_body_forces(self.booster.body());
        }
        if world.contains_body(self.tank.body()) {
            world.clear_body_forces(self.tank.body());
        }
        self.harnessed = self.pad.harnessed(pilot, world, &self.tank);
        if let Some(pose) = world.motion(pilot.body()) {
            let h = pose.position.y - self.origin_y;
            self.height = h;
            if h > self.apogee {
                self.apogee = h;
            }
            if self.flight.is_some() && pose.position.y > layout.bounds_max.y + DEPARTURE_MARGIN {
                // Make sure harness is unlatched before the pilot exits the world.
                pilot.detach_harness(world);
                self.harnessed = false;
                self.firing = false;
                self.ascent = HeavyAscent::Escaped;
                return true;
            }
        }
        if let Some(pose) = world.motion(self.booster.body()) {
            if self.firing && age.is_multiple_of(2) {
                let axis = Vec2::from_radians(pose.angle);
                puffs.push(Puff {
                    point: pose.position - axis * (ThrusterSpec::HEAVY.half.x + 0.36),
                    tick: age,
                });
            }
            if self.ascent != HeavyAscent::BoosterBurn
                && !self.departed_stage
                && pose.position.y > layout.bounds_max.y + DEPARTURE_MARGIN
            {
                world.remove_connection(self.pad.clamp);
                world.remove_entity(self.booster.body().entity);
                world.remove_entity(self.tank.body().entity);
                self.departed_stage = true;
            }
        }
        false
    }

    pub(crate) fn into_monument(self) -> HeavyMonument {
        HeavyMonument {
            trestles: self.trestles,
            pier: self.pier,
            gantry_deck: self.pad.gantry_deck,
            sled: self.pad.sled,
            sled_lock: self.pad.sled_lock,
            clamp: self.pad.clamp,
            booster: self.booster,
            tank: self.tank,
            feedstock: self.feedstock,
            stage_removed: self.departed_stage,
        }
    }
}

fn map_crew_stage(stage: CrewLaunchStage) -> ClockCrewLaunchStage {
    match stage {
        CrewLaunchStage::ApproachSled => ClockCrewLaunchStage::ApproachSled,
        CrewLaunchStage::GripSled => ClockCrewLaunchStage::GripSled,
        CrewLaunchStage::RollSled => ClockCrewLaunchStage::RollSled,
        CrewLaunchStage::LockSled => ClockCrewLaunchStage::LockSled,
        CrewLaunchStage::ClimbGantry => ClockCrewLaunchStage::ClimbGantry,
        CrewLaunchStage::GripTank => ClockCrewLaunchStage::GripTank,
        CrewLaunchStage::SeatTank => ClockCrewLaunchStage::SeatTank,
        CrewLaunchStage::ClampTank => ClockCrewLaunchStage::ClampTank,
        CrewLaunchStage::FetchBlock => ClockCrewLaunchStage::FetchBlock,
        CrewLaunchStage::CarryBlock => ClockCrewLaunchStage::CarryBlock,
        CrewLaunchStage::PressBlock => ClockCrewLaunchStage::PressBlock,
        CrewLaunchStage::BoardTank => ClockCrewLaunchStage::BoardTank,
        CrewLaunchStage::LatchHarness => ClockCrewLaunchStage::LatchHarness,
        CrewLaunchStage::Ignite => ClockCrewLaunchStage::Ignite,
        CrewLaunchStage::Launched => ClockCrewLaunchStage::BoosterBurn,
        CrewLaunchStage::Stopped => ClockCrewLaunchStage::Stopped,
    }
}

impl Stranded {
    pub(in crate::stranded) fn run_heavy_launch_engine(
        &mut self,
        world: &mut PhysicsWorld,
        around: Surroundings<'_>,
    ) {
        if let Some(heavy) = &mut self.heavy_launch {
            heavy.drive_engine(&self.spaceling, world, around);
        }
    }

    pub(in crate::stranded) fn pause_heavy_launch(&mut self, world: &mut PhysicsWorld) {
        if let Some(heavy) = &mut self.heavy_launch {
            heavy.pause(world, &mut self.spaceling);
        }
    }

    pub(in crate::stranded) fn tend_heavy_launch(
        &mut self,
        world: &mut PhysicsWorld,
        suit: SpacelingSnapshot,
        around: Surroundings<'_>,
    ) -> bool {
        let Some(mut heavy) = self.heavy_launch.take() else {
            return false;
        };
        if heavy.ascent == HeavyAscent::Escaped
            || (heavy.ascent == HeavyAscent::OnPad
                && heavy.launcher.stage() == CrewLaunchStage::Stopped)
        {
            self.heavy_launch = Some(heavy);
            return false;
        }

        // Active two-stage ascent: Stage-1 heavy booster burn -> real harness
        // separation at tank burnout -> Stage-2 canonical suit jetpack climb.
        if heavy.flight.is_some() {
            match heavy.ascent {
                HeavyAscent::BoosterBurn => {
                    if heavy.tank.fuel() <= 1e-4 || !heavy.firing {
                        // Stage-1 MECO / burnout: unlatch the real structural
                        // crew harness so the spent 180 kg booster falls away
                        // while `pack.reference_velocity` locks onto the live
                        // `+32 m/s` climb velocity.
                        heavy.firing = false;
                        self.spaceling.detach_harness(world);
                        // Restore mild atmospheric damping on the spent Stage-1
                        // hull so it arcs back down cleanly.
                        if world.contains_body(heavy.booster.body()) {
                            world.set_damping(heavy.booster.body(), DRAG, DRAG);
                        }
                        if world.contains_body(heavy.tank.body()) {
                            world.set_damping(heavy.tank.body(), DRAG, DRAG);
                        }
                        heavy.ascent = HeavyAscent::StageSeparation;
                        self.control = SpacelingControl::default();
                    } else {
                        self.control = SpacelingControl::default();
                    }
                    if self.phase != Phase::Standing {
                        self.enter(Phase::Standing);
                    }
                }
                HeavyAscent::StageSeparation => {
                    // Arm and ignite the canonical suit jetpack on the very
                    // next physics tick (`prev_jump_held` was false -> rising
                    // edge arms the pack off the `+32 m/s` booster velocity!).
                    heavy.ascent = HeavyAscent::JetpackClimb;
                    if self.phase != Phase::Standing {
                        self.enter(Phase::Standing);
                    }
                    let walk = ((-suit.motion.linear_velocity.x) * 0.15).clamp(-0.5, 0.5);
                    self.control = SpacelingControl {
                        walk,
                        jump_held: true,
                    };
                }
                HeavyAscent::JetpackClimb => {
                    let walk = ((-suit.motion.linear_velocity.x) * 0.15
                        + (heavy.pad_x - suit.motion.position.x) * 0.05)
                        .clamp(-0.5, 0.5);
                    self.control = SpacelingControl {
                        walk,
                        jump_held: true,
                    };
                }
                HeavyAscent::OnPad | HeavyAscent::Escaped => {}
            }
            self.heavy_launch = Some(heavy);
            return true;
        }

        if !around.quiet_floor() {
            heavy.pause(world, &mut self.spaceling);
            self.heavy_launch = Some(heavy);
            return false;
        }

        if heavy.paused || (!heavy.on_complex(suit) && suit.grounded() && !suit.needs_get_up()) {
            if heavy.on_complex(suit) && suit.grounded() && !suit.needs_get_up() {
                heavy.feedstock.retain(|p| world.contains_body(p.body));
                heavy.launcher = CrewLauncher::resume(heavy.view(), &self.spaceling, world);
                heavy.paused = false;
            } else {
                heavy.paused = true;
                self.spaceling.release_grip(world);
                heavy.tool = Fastening::default();
                if suit.grounded() && !suit.needs_get_up() && self.spaceling.energy() >= 0.85 {
                    let spot = heavy.revisit_spot(world);
                    let destination = if self.reachable(world, spot) {
                        spot
                    } else {
                        let mid_x = (self.feet.x + spot.x) * 0.5;
                        let drain = self.layout.drain_half_width() + 1.2;
                        let safe_x = if mid_x.abs() < drain {
                            drain * (spot.x - self.feet.x).signum()
                        } else {
                            mid_x
                        };
                        Vec2::new(safe_x, self.layout.floor_y)
                    };
                    self.fly(Place::Floor(destination));
                    self.heavy_launch = Some(heavy);
                    return true;
                }
                self.heavy_launch = Some(heavy);
                return false;
            }
        }

        heavy.feedstock.retain(|p| world.contains_body(p.body));
        let mut launcher = heavy.launcher;
        let action = launcher.decide(heavy.view(), &self.spaceling, world, self.facing, DT);
        heavy.launcher = launcher;
        if heavy.launcher.stage() == CrewLaunchStage::Stopped {
            self.spaceling.release_grip(world);
            heavy.tool = Fastening::default();
            self.pause_on_floor();
            self.heavy_launch = Some(heavy);
            return false;
        }
        let sled_locked = heavy.pad.sled_locked(world);
        let mounted = heavy.pad.mounted(world, &heavy.booster, &heavy.tank);
        let grip_ok = |c: ColliderId| heavy.can_grip(sled_locked, mounted, c);
        self.spaceling
            .control_grip(world, &mut self.facing, action.walk, action.toggle, grip_ok);
        let phase = if action.walk == 0.0 {
            Phase::Standing
        } else {
            Phase::Walking
        };
        if self.phase != phase {
            self.enter(phase);
        }
        self.control = SpacelingControl {
            walk: action.walk,
            jump_held: action.jump_held,
        };
        self.place = Place::Floor(self.feet);
        let pad = heavy.pad;
        let tool_held = heavy.launcher.tool_held();
        if let Some(consumed) = heavy.tool.work_heavy_launch(
            pad,
            &heavy.booster,
            &mut heavy.tank,
            &heavy.feedstock,
            &mut self.spaceling,
            world,
            self.facing,
            tool_held,
            DT,
        ) {
            heavy.feedstock.retain(|p| p.body.entity != consumed);
        }
        heavy.harnessed = heavy.pad.harnessed(&self.spaceling, world, &heavy.tank);
        self.heavy_launch = Some(heavy);
        true
    }
}

impl crate::ClockState {
    /// Whether this Clock run was started in the opt-in `clock-crewed-launch`
    /// crewed heavy booster escape scene.
    pub fn is_crewed_launch_preview(&self) -> bool {
        self.stranded.crewed_launch_preview
    }

    /// Admit a stranded spaceling onto an elevated `2.20 m` heavy timber
    /// launch trestle + cantilevered gantry on the Clock floor so canonical
    /// `CrewLauncher` rolls the 135 kg heavy booster over the blast shaft,
    /// clamps the 45 kg heavy tank, presses two 75 kg evergreen blocks into
    /// 150 kg of propellant, bolts its structural crew harness, fires the
    /// 14.4 kN booster, stages at burnout, and climbs out the top of the Clock
    /// under its own power.
    pub fn start_spaceling_crewed_launch(&mut self) -> bool {
        let layout = Layout::new(self.aspect_ratio());
        let mut owners = self.arena_owners();
        if !owners.contains(&crate::arena::Owner::Stranded) {
            owners.push(crate::arena::Owner::Stranded);
        }
        if self.stranded.spaceling.is_some() || self.arena.admit(&owners).is_err() {
            return false;
        }
        let around = Surroundings {
            surfaces: &self.published,
            ..self.stranded_view()
        };
        self.arena
            .claim_resident(crate::arena::Owner::Stranded, layout);
        let fitted = self.arena.floor_layout(layout);
        self.arena
            .bind_floor(self.active_event.as_ref(), self.floor.geometry(fitted));
        let world = self
            .arena
            .held_mut(crate::arena::Owner::Stranded)
            .expect("Stranded claim keeps a world");
        let Some(pad_x) = choose_heavy_pad_x(layout, &self.grove, world, &[]) else {
            self.arena.release(crate::arena::Owner::Stranded);
            return false;
        };
        let pilot_entity = PhysicsId::new(canonical::STRANDED.start);
        let Some(heavy) = HeavyPadLaunch::insert(world, layout, pad_x, pilot_entity) else {
            self.arena.release(crate::arena::Owner::Stranded);
            return false;
        };
        let feet = Vec2::new(pad_x + HEAVY_START_OFFSET_X, heavy.deck_y);
        let position = feet + Vec2::Y * spec(1.0).half_height();
        let strand = Strand {
            slot: 0,
            motion: BodyMotion {
                position,
                angle: 0.0,
                linear_velocity: Vec2::ZERO,
                angular_velocity: 0.0,
            },
            facing: -1.0,
            scale: 1.0,
            fall: -world.gravity().y,
            energy: 1.0,
            pod: None,
            seed: self.schedule.next_seed(ClockEventKind::Tanks),
        };
        self.stranded.admit_crewed_launch(
            world,
            layout,
            strand,
            self.schedule.event_id,
            around,
            heavy,
        );
        true
    }
}
