//! An elevated timber launch trestle on the Clock floor using the canonical
//! `LaunchCradle`, `PropellantTank`, `FuelPress`, and autonomous `Launcher`
//! from `engine-rapier`.
//!
//! Because the Clock floor is a solid slab rather than destructible bedrock,
//! two floor-bolted compound timber trestle bents raise the split deck `1.60 m`
//! above `layout.floor_y`, providing a real `1.60 m > 1.50 m` unobstructed
//! blast shaft beneath the salvaged pod thruster's nozzle. All joints are real
//! Rapier structural connections: losing a trestle anchor or obstructing the
//! shaft disarms ignition honestly without spending propellant.
use super::*;
use crate::evergreen::house_pin;
use engine_common::{ClockLaunch, ClockLaunchStage};
use engine_material::{Beam, Connection, HULL, WOOD};
use engine_rapier::{
    spaceling::{
        joinery::{LaunchCradle, TimberPeg, VerticalFlight},
        shelter::{
            build::{FLOORBOARD_HALF, Fastening},
            launch::{LaunchStage, LaunchView, Launcher},
        },
    },
    thruster::{self, PropellantTank, Thruster, tank},
    tree::{DRAG, LooseWood},
    world::{BodySpec, ColliderSpec, ConnectionSpec, JointId, JointRole},
};
use std::f32::consts::FRAC_PI_2;

pub(crate) mod heavy;
mod progression;
pub(crate) use heavy::{
    BEACON_RESPONSE_DELAY, HeavyMonument, HeavyPadLaunch, MONUMENT_SURVEY_DELAY, RecoveryDrop,
    RecoveryDropKind, choose_heavy_pad_x,
};
pub(crate) use progression::{LaunchPrep, PrepStage};

pub(crate) const LEFT_TRESTLE: PhysicsId = PhysicsId::new(canonical::STRANDED_LAUNCH.start);
pub(crate) const RIGHT_TRESTLE: PhysicsId = PhysicsId::new(canonical::STRANDED_LAUNCH.start + 1);
pub(crate) const CHEEK: PhysicsId = PhysicsId::new(canonical::STRANDED_LAUNCH.start + 2);
pub(crate) const TABLE: PhysicsId = PhysicsId::new(canonical::STRANDED_LAUNCH.start + 3);
pub(crate) const STOP: PhysicsId = PhysicsId::new(canonical::STRANDED_LAUNCH.start + 4);
pub(crate) const TANK: PhysicsId = PhysicsId::new(canonical::STRANDED_LAUNCH.start + 5);
pub(crate) const FEEDSTOCK: [PhysicsId; 2] = [
    PhysicsId::new(canonical::STRANDED_LAUNCH.start + 6),
    PhysicsId::new(canonical::STRANDED_LAUNCH.start + 7),
];

/// Height of the launch deck above `layout.floor_y` (`> thruster::EXHAUST_LENGTH = 1.50 m`).
pub(crate) const DECK_TOP: f32 = 1.60;
pub(crate) const SILL_HALF_Y: f32 = 0.10;
pub(crate) const PIER_HALF: Vec2 = Vec2::new(0.25, (DECK_TOP - 2.0 * SILL_HALF_Y) * 0.5);
const VENT_HALF: f32 = 0.112;
const LEFT_SILL_OUTER: f32 = 3.60;
const LEFT_SILL_HALF_X: f32 = (LEFT_SILL_OUTER - VENT_HALF) * 0.5;
const RIGHT_SILL_HALF_X: f32 = 0.75;
const LEFT_SILL_CENTER_X: f32 = -VENT_HALF - LEFT_SILL_HALF_X;
const RIGHT_SILL_CENTER_X: f32 = VENT_HALF + RIGHT_SILL_HALF_X;
const LEFT_OUTER_PIER_X: f32 = -2.75;
const LEFT_INNER_PIER_X: f32 = -0.50;
const RIGHT_PIER_X: f32 = 0.55;
const SLOT: f32 = thruster::HALF.y + 0.002;
// Leave 1.5 mm clearance past tank::HALF.y (0.2500 m) so the 0.50 m tank
// contacts the stop centered squarely on x = 0.000 rather than wedged 2.5 mm
// left by Rapier's contact margin.
const STOP_OFFSET: f32 = 0.2515;
/// Starting pilot offset on `RIGHT_TRESTLE` beside `STOP`.
pub(crate) const START_OFFSET_X: f32 = 0.92;
/// Remaining internal charge matching a salvaged Clock pod motor after its
/// 0.5 s workshop proof burn; together with 22.5 kg of pressed timber fuel
/// (3.0 s) the 3.5 s burn reaches ~121 m apogee and clears 4:3, 5:3, and 16:9.
pub(crate) const POST_PROOF_CHARGE: f32 = 0.5;
/// Clearance above `layout.bounds_max.y` at which an ascending rocket is
/// considered to have departed the Clock into space.
const DEPARTURE_MARGIN: f32 = 2.0;

/// Local `(offset, half_extents)` parts of `LEFT_TRESTLE` relative to its body
/// origin at `(pad_x + LEFT_SILL_CENTER_X, floor_y)`:
/// part 0 = horizontal deck sill, part 1 = inner pier leg, part 2 = outer pier leg.
pub(crate) const LEFT_TRESTLE_PARTS: [(Vec2, Vec2); 3] = [
    (
        Vec2::new(0.0, DECK_TOP - SILL_HALF_Y),
        Vec2::new(LEFT_SILL_HALF_X, SILL_HALF_Y),
    ),
    (
        Vec2::new(LEFT_INNER_PIER_X - LEFT_SILL_CENTER_X, PIER_HALF.y),
        PIER_HALF,
    ),
    (
        Vec2::new(LEFT_OUTER_PIER_X - LEFT_SILL_CENTER_X, PIER_HALF.y),
        PIER_HALF,
    ),
];

/// Local `(offset, half_extents)` parts of `RIGHT_TRESTLE` relative to its body
/// origin at `(pad_x + RIGHT_SILL_CENTER_X, floor_y)`:
/// part 0 = horizontal deck sill, part 1 = right pier leg.
pub(crate) const RIGHT_TRESTLE_PARTS: [(Vec2, Vec2); 2] = [
    (
        Vec2::new(0.0, DECK_TOP - SILL_HALF_Y),
        Vec2::new(RIGHT_SILL_HALF_X, SILL_HALF_Y),
    ),
    (
        Vec2::new(RIGHT_PIER_X - RIGHT_SILL_CENTER_X, PIER_HALF.y),
        PIER_HALF,
    ),
];

fn body_of(id: PhysicsId) -> BodyId {
    BodyId::new(id, BodyRole::PRIMARY)
}

fn deck_collider(id: PhysicsId) -> ColliderId {
    ColliderId::new(id, ColliderRole::PRIMARY, 0)
}

fn insert_timber(
    world: &mut PhysicsWorld,
    id: PhysicsId,
    half: Vec2,
    position: Vec2,
    angle: f32,
    solver_iterations: usize,
) -> Option<LooseWood> {
    let wood = LooseWood {
        body: body_of(id),
        half,
        rounded: false,
    };
    let spec = BodySpec {
        position,
        angle,
        ccd_enabled: true,
        additional_solver_iterations: solver_iterations,
        ..Default::default()
    };
    wood.insert(world, spec).then_some(wood)
}

fn insert_trestle_bent(
    world: &mut PhysicsWorld,
    id: PhysicsId,
    origin: Vec2,
    parts: &[(Vec2, Vec2)],
) -> Option<BodyId> {
    let body = body_of(id);
    let colliders: Vec<_> = parts
        .iter()
        .enumerate()
        .map(|(i, &(offset, half))| {
            let mut c = ColliderSpec::cuboid(
                ColliderId::new(id, ColliderRole::PRIMARY, i as u16),
                half.x,
                half.y,
            );
            c.local_position = offset;
            // Matches LooseWood's 0.30 t/m^2 planar timber mass density.
            c.density = 0.30;
            c.friction = 0.7;
            c.restitution = 0.0;
            c
        })
        .collect();
    let spec = BodySpec {
        position: origin,
        linear_damping: DRAG,
        angular_damping: DRAG,
        ccd_enabled: true,
        additional_solver_iterations: 12,
        ..Default::default()
    };
    world.insert_body(body, spec, &colliders).then_some(body)
}

/// Choose a clear bank x-coordinate away from the center drain and evergreen
/// trunks so the launch trestle sits cleanly on closed floor slabs.
pub(crate) fn default_pad_x(
    layout: Layout,
    grove: &[crate::evergreen::Evergreen],
    world: &PhysicsWorld,
) -> f32 {
    let candidates = [-18.0_f32, 18.0, -34.0, 34.0];
    let min_x = layout.bounds_min.x + layout.frame_width + 5.0;
    let max_x = layout.bounds_max.x - layout.frame_width - 3.5;
    let drain = layout.drain_half_width() + 4.5;
    let mut tree_xs = Vec::new();
    for tree in grove {
        if let Some(m) = world.motion(tree.ball()) {
            tree_xs.push(m.position.x);
        }
    }
    for x in candidates {
        if x < min_x || x > max_x || x.abs() < drain {
            continue;
        }
        if tree_xs.iter().all(|&tx| (tx - x).abs() > 8.5) {
            return x;
        }
    }
    candidates[0].clamp(min_x, max_x)
}

fn find_floor_body(world: &PhysicsWorld, x: f32, floor_y: f32) -> Option<(BodyId, Vec2)> {
    for body in world.body_ids() {
        if !canonical::ARENA_FLOOR.contains(&body.entity.value()) {
            continue;
        }
        let Some((min, max)) = world.body_solid_bounds(body) else {
            continue;
        };
        if x >= min.x && x <= max.x && (max.y - floor_y).abs() < 0.25 {
            return Some((body, Vec2::new(x, max.y)));
        }
    }
    None
}

pub(crate) struct PadLaunch {
    pub(crate) pad_x: f32,
    pub(crate) deck_y: f32,
    pub(crate) trestles: [BodyId; 2],
    pub(crate) trestle_pins: [JointId; 2],
    pub(crate) cheek: LooseWood,
    pub(crate) cradle: LaunchCradle,
    pub(crate) jet: Thruster,
    pub(crate) tank: PropellantTank,
    pub(crate) feedstock: Vec<LooseWood>,
    pub(crate) flight: Option<VerticalFlight>,
    pub(crate) launcher: Launcher,
    pub(crate) tool: Fastening,
    pub(crate) paused: bool,
    pub(crate) firing: bool,
    pub(crate) last_pulse: Option<u64>,
    pub(crate) fired: u64,
    pub(crate) origin_y: f32,
    pub(crate) height: f32,
    pub(crate) apogee: f32,
    pub(crate) departed: bool,
    pub(crate) departure_pending: bool,
    pub(crate) departure_recorded: bool,
}

impl PadLaunch {
    /// Build the elevated timber launch trestle on the live Clock floor using
    /// fresh workshop-spec boards and a salvaged pod thruster with `charge` s
    /// of internal propellant remaining.
    pub(crate) fn insert(
        world: &mut PhysicsWorld,
        layout: Layout,
        pad_x: f32,
        charge: f32,
    ) -> Option<Self> {
        Self::insert_with_parts(world, layout, pad_x, charge, None, None)
    }

    /// Build the elevated timber launch trestle, optionally reusing an
    /// existing salvaged `Thruster` and real `Evergreen`-milled floorboards.
    pub(crate) fn insert_with_parts(
        world: &mut PhysicsWorld,
        layout: Layout,
        pad_x: f32,
        charge: f32,
        existing_jet: Option<Thruster>,
        existing_boards: Option<Vec<LooseWood>>,
    ) -> Option<Self> {
        let floor_y = layout.floor_y;
        let deck_y = floor_y + DECK_TOP;
        let left_origin = Vec2::new(pad_x + LEFT_SILL_CENTER_X, floor_y);
        let right_origin = Vec2::new(pad_x + RIGHT_SILL_CENTER_X, floor_y);

        let (left_floor, left_hit) = find_floor_body(world, left_origin.x, floor_y)?;
        let (right_floor, right_hit) = find_floor_body(world, right_origin.x, floor_y)?;

        let left_trestle =
            insert_trestle_bent(world, LEFT_TRESTLE, left_origin, &LEFT_TRESTLE_PARTS)?;
        let right_trestle =
            insert_trestle_bent(world, RIGHT_TRESTLE, right_origin, &RIGHT_TRESTLE_PARTS)?;

        let left_pin = house_pin(left_trestle);
        let right_pin = house_pin(right_trestle);
        for (pin, root_body, body, root) in [
            (left_pin, left_floor, left_trestle, left_hit),
            (right_pin, right_floor, right_trestle, right_hit),
        ] {
            world
                .insert_connection(
                    pin,
                    ConnectionSpec {
                        root_body,
                        body,
                        root,
                        axis: Vec2::Y,
                        connection: Connection::new(HULL, Beam::new(0.45, 0.45, 0.40)).ok()?,
                        bends: false,
                    },
                )
                .ok()?;
        }

        let table_half = Vec2::new(0.151, thruster::HALF.x);
        let stop_half = Vec2::new(0.16, 0.195);
        let table = insert_timber(
            world,
            TABLE,
            table_half,
            Vec2::new(pad_x - SLOT - table_half.x, deck_y + table_half.y),
            0.0,
            8,
        )?;
        let stop = insert_timber(
            world,
            STOP,
            stop_half,
            Vec2::new(pad_x + STOP_OFFSET + stop_half.x, deck_y + stop_half.y),
            0.0,
            8,
        )?;
        let cheek_half = Vec2::new(
            (STOP_OFFSET - 0.002 - SLOT) * 0.5,
            thruster::HALF.x - 0.0015,
        );
        let cheek_x = pad_x + SLOT + cheek_half.x;
        let cheek = insert_timber(
            world,
            CHEEK,
            cheek_half,
            Vec2::new(cheek_x, deck_y + cheek_half.y),
            0.0,
            8,
        )?;
        for piece in [table, stop, cheek] {
            world.set_damping(piece.body, DRAG, DRAG);
        }
        world
            .insert_connection(
                JointId::new(CHEEK, JointRole::PRIMARY),
                ConnectionSpec {
                    root_body: right_trestle,
                    body: cheek.body,
                    root: Vec2::new(cheek_x, deck_y),
                    axis: Vec2::Y,
                    connection: Connection::new(
                        WOOD,
                        Beam::new(0.10, cheek_half.x * 2.0, cheek_half.y * 2.0),
                    )
                    .ok()?,
                    bends: false,
                },
            )
            .ok()?;

        let tank_pos = Vec2::new(pad_x - 0.38, deck_y + 2.0 * table_half.y + tank::HALF.x);
        let tank = PropellantTank::insert(
            world,
            TANK,
            BodyMotion {
                position: tank_pos,
                angle: FRAC_PI_2,
                linear_velocity: Vec2::ZERO,
                angular_velocity: 0.0,
            },
            0.0,
        )?;

        let feedstock = if let Some(boards) = existing_boards {
            for (i, piece) in boards.iter().enumerate() {
                let flat_angle = if piece.half.x < piece.half.y {
                    FRAC_PI_2
                } else {
                    0.0
                };
                let flat_half_y = piece.half.x.min(piece.half.y);
                let pos = Vec2::new(pad_x - 1.72, deck_y + (2 * i + 1) as f32 * flat_half_y);
                if !world.set_pose(piece.body, pos, flat_angle, true) {
                    return None;
                }
                world.set_velocity(piece.body, Vec2::ZERO, 0.0, true);
            }
            boards
        } else {
            let mut boards = Vec::with_capacity(FEEDSTOCK.len());
            for (i, id) in FEEDSTOCK.into_iter().enumerate() {
                let pos = Vec2::new(
                    pad_x - 1.72,
                    deck_y + (2 * i + 1) as f32 * FLOORBOARD_HALF.x,
                );
                let board = insert_timber(world, id, FLOORBOARD_HALF, pos, FRAC_PI_2, 0)?;
                boards.push(board);
            }
            boards
        };

        let motor_pos = Vec2::new(pad_x, deck_y + thruster::HALF.x);
        let jet = if let Some(jet) = existing_jet {
            world.set_body_enabled(jet.body(), true);
            if !world.set_pose(jet.body(), motor_pos, FRAC_PI_2, true) {
                return None;
            }
            world.set_velocity(jet.body(), Vec2::ZERO, 0.0, true);
            jet
        } else {
            Thruster::insert_with_charge(
                world,
                pod::POD_JET,
                BodyMotion {
                    position: motor_pos,
                    angle: FRAC_PI_2,
                    linear_velocity: Vec2::ZERO,
                    angular_velocity: 0.0,
                },
                charge,
            )?
        };

        let cradle = LaunchCradle {
            guides: [
                TimberPeg {
                    timber: table,
                    support: deck_collider(LEFT_TRESTLE),
                    foot: JointId::new(TABLE, JointRole::PRIMARY),
                },
                TimberPeg {
                    timber: stop,
                    support: deck_collider(RIGHT_TRESTLE),
                    foot: JointId::new(STOP, JointRole::PRIMARY),
                },
            ],
            board: tank.as_payload(),
            clamp: JointId::new(jet.body().entity, JointRole::PRIMARY),
            restraint: JointId::new(TANK, JointRole::PRIMARY),
        };

        Some(Self {
            pad_x,
            deck_y,
            trestles: [left_trestle, right_trestle],
            trestle_pins: [left_pin, right_pin],
            cheek,
            cradle,
            jet,
            tank,
            feedstock,
            flight: None,
            launcher: Launcher::default(),
            tool: Fastening::default(),
            paused: false,
            firing: false,
            last_pulse: None,
            fired: 0,
            origin_y: motor_pos.y,
            height: 0.0,
            apogee: 0.0,
            departed: false,
            departure_pending: false,
            departure_recorded: false,
        })
    }

    pub(crate) fn view(&self) -> LaunchView<'_> {
        LaunchView {
            cradle: self.cradle,
            jet: &self.jet,
            tank: Some(&self.tank),
            feedstock: &self.feedstock,
            airborne: self.flight.is_some(),
        }
    }

    #[cfg(test)]
    pub(crate) fn stage(&self) -> LaunchStage {
        self.launcher.stage()
    }

    pub(crate) fn diagnostics(&self) -> ClockLaunch {
        ClockLaunch {
            stage: map_stage(self.launcher.stage()),
            fuel_grams: (self.tank.fuel() * 1_000_000.0).round() as u16,
            remaining_ms: (self.jet.remaining() * 1000.0).round() as u16,
            firing: self.firing,
            airborne: self.flight.is_some(),
            height_milli: (self.height * 1000.0).round() as i32,
            apogee_milli: (self.apogee * 1000.0).round() as i32,
            departed: self.departed,
        }
    }

    pub(crate) fn can_grip(&self, collider: ColliderId) -> bool {
        collider == self.tank.collider()
            || self
                .feedstock
                .iter()
                .any(|piece| piece.body.entity == collider.entity)
    }

    fn on_deck(&self, suit: SpacelingSnapshot) -> bool {
        let Some(support) = suit.support else {
            return false;
        };
        let entity = support.collider.entity;
        entity == LEFT_TRESTLE
            || entity == RIGHT_TRESTLE
            || entity == TABLE
            || entity == STOP
            || entity == CHEEK
            || entity == TANK
            || self.feedstock.iter().any(|p| p.body.entity == entity)
    }

    fn revisit_spot(&self, world: &PhysicsWorld) -> Vec2 {
        if !self.cradle.guides[1].anchored(world) {
            Vec2::new(self.pad_x + 1.05, self.deck_y)
        } else {
            Vec2::new(self.pad_x - 2.65, self.deck_y)
        }
    }

    /// Pause autonomous assembly when weather or a Clock event interrupts the
    /// floor. Preserves all pegged guides and pressed propellant mass so
    /// `Launcher::resume` can pick up cleanly once quiet weather returns.
    pub(crate) fn pause(&mut self, world: &mut PhysicsWorld, spaceling: &mut SpacelingAssembly) {
        if self.departed || self.flight.is_some() {
            return;
        }
        spaceling.release_grip(world);
        self.tool = Fastening::default();
        self.paused = true;
    }

    /// Clear thrust forces after each arena step, update altitude/apogee, emit
    /// exhaust puffs, and retire the rocket cleanly once it sails out the top
    /// of the Clock frame.
    pub(crate) fn post_step(
        &mut self,
        world: &mut PhysicsWorld,
        layout: Layout,
        puffs: &mut Vec<Puff>,
        age: u64,
    ) -> bool {
        if world.contains_body(self.jet.body()) {
            world.clear_body_forces(self.jet.body());
        }
        if world.contains_body(self.tank.body()) {
            world.clear_body_forces(self.tank.body());
        }
        if self.departed {
            self.firing = false;
            return false;
        }
        if let Some(pose) = world.motion(self.jet.body()) {
            let h = pose.position.y - self.origin_y;
            self.height = h;
            if h > self.apogee {
                self.apogee = h;
            }
            if self.firing && age.is_multiple_of(2) {
                let axis = Vec2::from_radians(pose.angle);
                puffs.push(Puff {
                    point: pose.position - axis * (thruster::HALF.x + 0.25),
                    tick: age,
                });
            }
            if self.flight.is_some() && pose.position.y > layout.bounds_max.y + DEPARTURE_MARGIN {
                self.departed = true;
                self.firing = false;
                world.remove_connection(self.cradle.clamp);
                world.remove_entity(self.jet.body().entity);
                world.remove_entity(self.tank.body().entity);
                if !self.departure_recorded {
                    self.departure_recorded = true;
                    self.departure_pending = true;
                    return true;
                }
            }
        }
        false
    }

    /// Pre-step rocket ignition and burn execution on the physics boundary.
    pub(crate) fn drive_engine(
        &mut self,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        around: Surroundings<'_>,
        age: u64,
    ) {
        if self.departed {
            self.firing = false;
            return;
        }
        let burned = if let Some(flight) = &self.flight {
            if self.firing {
                flight.fire_with_tank(world, &mut self.jet, Some(&mut self.tank), DT) > 0.0
            } else {
                false
            }
        } else if around.quiet_floor() && self.launcher.fire_held() {
            self.flight =
                self.cradle
                    .ignite_with_tank(pilot, world, &mut self.jet, Some(&mut self.tank), DT);
            if let Some(pose) = world.motion(self.jet.body())
                && self.flight.is_some()
            {
                self.origin_y = pose.position.y;
            }
            self.flight.is_some()
        } else {
            false
        };
        self.firing = burned;
        if burned {
            self.last_pulse = Some(age + 1);
            self.fired += 1;
        }
    }
}

fn map_stage(stage: LaunchStage) -> ClockLaunchStage {
    match stage {
        LaunchStage::PegStop => ClockLaunchStage::PegStop,
        LaunchStage::CrossToTable => ClockLaunchStage::CrossToTable,
        LaunchStage::PegTable => ClockLaunchStage::PegTable,
        LaunchStage::FetchFuel => ClockLaunchStage::FetchFuel,
        LaunchStage::CarryFuel => ClockLaunchStage::CarryFuel,
        LaunchStage::PressFuel => ClockLaunchStage::PressFuel,
        LaunchStage::GripPayload => ClockLaunchStage::GripPayload,
        LaunchStage::SeatPayload => ClockLaunchStage::SeatPayload,
        LaunchStage::ClampPayload => ClockLaunchStage::ClampPayload,
        LaunchStage::UnpinProof => ClockLaunchStage::UnpinProof,
        LaunchStage::Retreat => ClockLaunchStage::Retreat,
        LaunchStage::Ignite => ClockLaunchStage::Ignite,
        LaunchStage::Launched => ClockLaunchStage::Launched,
        LaunchStage::Stopped => ClockLaunchStage::Stopped,
    }
}

impl Stranded {
    pub(super) fn run_launch_engine(&mut self, world: &mut PhysicsWorld, around: Surroundings<'_>) {
        if let Some(pad) = &mut self.launch {
            pad.drive_engine(&self.spaceling, world, around, self.age);
        }
    }

    pub(super) fn pause_launch(&mut self, world: &mut PhysicsWorld) {
        if let Some(pad) = &mut self.launch {
            pad.pause(world, &mut self.spaceling);
        }
    }

    pub(super) fn tend_launch(
        &mut self,
        world: &mut PhysicsWorld,
        suit: SpacelingSnapshot,
        around: Surroundings<'_>,
    ) -> bool {
        let Some(mut pad) = self.launch.take() else {
            return false;
        };
        if pad.departed || pad.launcher.stage() == LaunchStage::Stopped {
            self.launch = Some(pad);
            return false;
        }
        if pad.flight.is_some() {
            if pad.launcher.stage() == LaunchStage::Launched {
                self.launch = Some(pad);
                return false;
            }
            let mut launcher = pad.launcher;
            let _ = launcher.decide(pad.view(), &self.spaceling, world, self.facing, DT);
            pad.launcher = launcher;
            self.control = SpacelingControl::default();
            if self.phase != Phase::Standing {
                self.enter(Phase::Standing);
            }
            self.launch = Some(pad);
            return true;
        }
        if !around.quiet_floor() {
            pad.pause(world, &mut self.spaceling);
            self.launch = Some(pad);
            return false;
        }
        if pad.paused || (!pad.on_deck(suit) && suit.grounded() && !suit.needs_get_up()) {
            if pad.on_deck(suit) && suit.grounded() && !suit.needs_get_up() {
                pad.feedstock.retain(|p| world.contains_body(p.body));
                pad.launcher = Launcher::resume(pad.view(), &self.spaceling, world);
                pad.paused = false;
            } else {
                pad.paused = true;
                self.spaceling.release_grip(world);
                pad.tool = Fastening::default();
                if suit.grounded() && !suit.needs_get_up() && self.spaceling.energy() >= 0.85 {
                    let spot = pad.revisit_spot(world);
                    let destination = if self.reachable(world, spot) {
                        spot
                    } else {
                        // Cross the Clock floor in two hops when the trestle
                        // stands on the opposite bank from the workshop.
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
                    self.launch = Some(pad);
                    return true;
                }
                self.launch = Some(pad);
                return false;
            }
        }

        pad.feedstock.retain(|p| world.contains_body(p.body));
        let mut launcher = pad.launcher;
        let action = launcher.decide(pad.view(), &self.spaceling, world, self.facing, DT);
        pad.launcher = launcher;
        if pad.launcher.stage() == LaunchStage::Stopped {
            self.spaceling.release_grip(world);
            pad.tool = Fastening::default();
            self.pause_on_floor();
            self.launch = Some(pad);
            return false;
        }
        let grip_ok = |c: ColliderId| pad.can_grip(c);
        self.spaceling
            .control_grip(world, &mut self.facing, action.walk, action.toggle, grip_ok);
        self.control = SpacelingControl {
            walk: action.walk,
            jump_held: action.jump_held,
        };
        let phase = if action.walk == 0.0 {
            Phase::Standing
        } else {
            Phase::Walking
        };
        if self.phase != phase {
            self.enter(phase);
        }
        self.place = Place::Floor(self.feet);
        let cradle = pad.cradle;
        let tool_held = pad.launcher.tool_held();
        if let Some(consumed) = pad.tool.work_launch_with_press(
            cradle,
            &pad.jet,
            Some(&mut pad.tank),
            &pad.feedstock,
            &self.spaceling,
            world,
            self.facing,
            tool_held,
            DT,
        ) {
            pad.feedstock.retain(|p| p.body.entity != consumed);
        }
        self.launch = Some(pad);
        true
    }
}

impl crate::ClockState {
    /// Whether this Clock run was started in the opt-in `clock-launch`
    /// spaceling rocket launch scene.
    pub fn is_launch_preview(&self) -> bool {
        self.stranded.launch_preview
    }

    /// Admit a stranded spaceling onto an elevated timber launch trestle on
    /// the Clock floor so canonical `Launcher` assembles the cradle, presses
    /// two workshop-spec boards into propellant, clamps the tank onto its
    /// salvaged pod thruster, and launches straight up out of the Clock.
    pub fn start_spaceling_launch(&mut self) -> bool {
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
            .ensure_resident(crate::arena::Owner::Stranded, layout);
        let fitted = self.arena.floor_layout(layout);
        self.arena
            .bind_floor(self.active_event.as_ref(), self.floor.geometry(fitted));
        let world = self
            .arena
            .held_mut(crate::arena::Owner::Stranded)
            .expect("Stranded claim keeps a world");
        let pad_x = default_pad_x(layout, &self.grove, world);
        let Some(pad) = PadLaunch::insert(world, layout, pad_x, POST_PROOF_CHARGE) else {
            if self.stranded.monument.is_none() {
                self.arena.release(crate::arena::Owner::Stranded);
            }
            return false;
        };
        let feet = Vec2::new(pad_x + START_OFFSET_X, pad.deck_y);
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
        self.stranded
            .admit_launch(world, layout, strand, self.schedule.event_id, around, pad);
        true
    }
}
