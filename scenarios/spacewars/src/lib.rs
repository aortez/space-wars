//! Initial Spacewars scenario port.
//!
//! Current slices cover deterministic sun/planet setup, ship controls, gravity,
//! collision response, damage, debris, asteroids, weapons, exhaust trails, and
//! escape pods. Sounds, scoring, and final HUD polish land in later slices.

pub mod bases;
mod contact_charges;
pub mod guard_fixture;
pub mod integrity;
mod lasers;
mod physics;
pub mod planetary_water;
pub mod ship_geometry;
mod shots;
pub mod siege;
pub mod spaceling_geometry;
#[cfg(feature = "ccd-diagnostics")]
pub mod step_diagnostics;
pub mod surface_sortie;
pub mod tank_fixture;
pub mod tanks;
mod terrain;
pub mod terrain_art;
pub mod thrusters;
pub mod weapons;
pub use contact_charges::{ContactDiagnostics, ContactHit};
pub use planetary_water::{PlanetaryWaterDiagnostics, water_fixture_controls};
pub use terrain::{
    TerrainDiagnostics, TerrainMotionAnomaly, TerrainMotionBody, TerrainMotionFrame,
    TerrainMotionPeaks, TerrainMotionStage, fixture_controls as terrain_fixture_controls,
};

use ship_geometry::{Part as ShipArtPart, Sink as ShipArtSink};
use std::{
    collections::{BTreeMap, BTreeSet, BinaryHeap},
    num::NonZeroU64,
    time::{Duration, Instant},
};

use engine_common::{
    Action, Camera2, Fill, Observation, RenderCircle, RenderColor, RenderFrame, RenderPoint,
    RenderPolygon, RenderPrimitive, RenderText, Scenario, StepResult, Stroke, TextAnchor,
    TickModel,
};
use engine_core::{
    Bounds2, BoundsList, Circle, Color, PlayerConfig, SpacewarsConfig, Transform2, Vec2,
    constants::{
        DEFAULT_ELASTICITY, GRAVITY, PLANET_DAMAGE_SCALAR, PLANET_ELASTICITY, REALLY_SMALL,
    },
    rng::{SpacewarsRng, random_range_f32, random_unit_f32, seeded_rng},
    triangle_high_bounds, triangle_low_bound,
};
use engine_gravity::{
    GravityBackend, GravityConfig, GravityId, GravityParticipant, GravitySolver, GravityStepMetrics,
};
use engine_rapier::{
    cannon,
    rover::{RoverControl, RoverSnapshot, RoverSpec},
    world::{BodyMotion, PhysicsStepMetrics, weapon::Blast},
};
use physics::{MechanicalContact, MechanicalEntity};
use serde::{Deserialize, Serialize};

#[cfg(test)]
use engine_core::constants::COLLISION_TRANSLATION_SCALAR;
#[cfg(test)]
use engine_core::{Line, physics::gravity_acceleration_attracted_to};

const STARFIELD_LAYER: i32 = -30;
const WORLD_LAYER: i32 = -20;
const SUN_LAYER: i32 = -15;
const PLANET_LAYER: i32 = -10;
const SPACEPORT_LAYER: i32 = -5;
const SPACEPORT_FEEDBACK_LAYER: i32 = -4;
const PLANET_OWNERSHIP_LAYER: i32 = -3;
const ROVER_LAYER: i32 = -2;
const EXHAUST_LAYER: i32 = -1;
const SHIP_LAYER: i32 = 0;
const DEBRIS_LAYER: i32 = 1;
const LASER_LAYER: i32 = 2;
const PARTICLE_LAYER: i32 = 3;
const BOUNDS_HIGH_LAYER: i32 = 4;
const BOUNDS_LOW_LAYER: i32 = 5;
const VIEW_RECTANGLE_LAYER: i32 = 8;
const LABEL_LAYER: i32 = 10;

const MAX_PLANETS: usize = 99;
const SUN_RADIUS: f32 = 200.0;
const MIN_PLANET_RADIUS: f32 = 15.0;
const MAX_PLANET_RADIUS: f32 = 150.0;
const MIN_PLANET_SPACING: f32 = 10.0;
const MAX_PLANET_SPACING: f32 = 50.0;
const PLANET_MASS_DENSITY: f32 = 750.0;
const PLANET_ORBIT_PERIOD_SCALAR: f32 = 5.0;
const BODY_BOUNDS_RADIUS_SCALE: f32 = 0.99;
// Rapier reports the impulse that supports an object against gravity on every
// solver step. Only a newly-started contact with a meaningful impact speed is
// a crash; support impulses must not grind a resting ship's health away.
const MIN_DAMAGING_BODY_IMPACT_SPEED: f32 = 30.0;
const SPACEPORT_LANDING_CLEARANCE: f32 = 12.0;
const SPACEPORT_PAD_OUTER_REACH: f32 = 24.0;
const SPACEPORT_PAD_MIN_HALF_WIDTH: f32 = 10.0;
const SPACEPORT_PAD_MAX_HALF_WIDTH: f32 = 24.0;
const SPACEPORT_PAD_RADIUS_WIDTH_SCALE: f32 = 0.75;
const SPACEPORT_APPROACH_EPSILON: f32 = 1.0e-5;
const SPACEPORT_DAMPING: f32 = 0.94;
const SPACEPORT_PULL_SCALE: f32 = 3.0;
const FLAG_CENTER_RADIUS: f32 = 6.0;
const FLAG_SCALE_FACTOR: f32 = 0.6;
const FLAG_HEIGHT_FACTOR: f32 = 0.3;
const FLAG_WIDTH_FACTOR: f32 = 0.45;
const FLAG_STEM_FACTOR: f32 = 0.7;
const FLAG_RADIUS_DIVISOR: f32 = 15.0;
const OVERVIEW_OWNERSHIP_STROKE_WIDTH: f32 = 2.25;
const ROVER_MIN_PLANET_RADIUS: f32 = 45.0;
const ROVER_PATROL_SPEED: f32 = 6.0;
const ROVER_PATROL_SPEED_ERROR_SCALE: f32 = 3.0;
const ROVER_OVERVIEW_RADIUS: f32 = 4.0;
const ROVER_LIFE_MAX: f32 = 25.0;
const ROVER_BUILD_SECS: f32 = 6.0;
const ROVER_BUILD_COMPLETION_EPSILON: f32 = 1.0e-5;
const ROVER_BREAKUP_SURFACE_MARGIN: f32 = 1.0;
const PLANET_CAPTURE_SECS: f32 = 4.0;
const PLANET_CAPTURE_DECAY_RATE: f32 = 0.5;
const POD_REBUILD_SECS: f32 = 8.0;
const OWNED_SPACEPORT_HEAL_PER_SEC: f32 = 3.0;
const SPACEPORT_CONTEST_EJECT_DELAY_SECS: f32 = 0.25;
const SPACEPORT_EJECT_MARGIN: f32 = 5.0;
const SPACEPORT_EJECT_SPEED: f32 = 120.0;
const SPACEPORT_EJECT_TANGENTIAL_SPEED: f32 = 60.0;
const SPACEPORT_EJECT_TARGET_SECS: f32 = 0.3;
const SPACEPORT_EJECT_TIMEOUT_SECS: f32 = 0.5;
const SPACEPORT_EJECT_MAX_SPEED: f32 = 200.0;
const SPACEPORT_REENTRY_LOCKOUT_SECS: f32 = 0.75;
const DEFAULT_PLAYER_VIEW_HEIGHT: f32 = 320.0;
const MIN_PLAYER_VIEW_HEIGHT: f32 = 15.0;
const DEBRIS_DEATH_SHRINK_FACTOR: f32 = 0.01;
const DEBRIS_DEATH_LIFE_FACTOR: f32 = 0.8;
// Non-damaging breakup triangles become dust before collider precision fails.
const MIN_BREAKUP_FRAGMENT_RADIUS: f32 = 0.1;
const DEBRIS_BODY_DAMAGE_SCALAR: f32 = 0.05;
const CANNON_SHELL_SPEED: f32 = 300.0;
const CANNON_RECOIL_SPEED: f32 = 200.0;
const CANNON_COOLDOWN_SECS: f32 = 0.5;
const CANNON_SHELL_OMEGA: f32 = 2.0;
const CANNON_SHELL_SPAWN_OFFSET: f32 = 5.0;
const CANNON_SHELL_RADIUS: f32 = 2.0;
/// A shell hit's spark strength per unit of its impact speed, as the old
/// shell's damage was.
const CANNON_SHELL_SPARK_STRENGTH: f32 = 0.1;
const LASER_GROWTH_PER_TICK: f32 = 50.0;
/// A laser hit's spark strength times its beam's length, as the old laser's
/// damage was.
const LASER_SPARK_STRENGTH: f32 = 10.0;
const ASTEROID_RNG_SALT: u64 = 0xA57E_201D_5EED;
const MAX_ASTEROIDS: usize = 1_000;
const ASTEROID_SPAWN_RADIUS_FACTOR: f32 = 0.99;
const ASTEROID_MAX_AIM_ANGLE: f32 = core::f32::consts::FRAC_PI_2;
const ASTEROID_MAX_SPEED: f32 = 200.0;
const ASTEROID_DAMAGE_SCALAR: f32 = 0.01;
const ASTEROID_MAX_OMEGA: f32 = 10.0;
const ASTEROID_GRAVITY_FRAME_MODULUS: u64 = 7;
const ASTEROID_GRAVITY_SCALE: f32 = 7.0;
const ASTEROID_CHIP_MAX: u8 = 3;
const ASTEROID_CHIP_DAMAGE_FACTOR: f32 = 0.05;
const ASTEROID_CHIP_MIN_DAMAGE: f32 = 0.25;
const ASTEROID_CHIP_RADIUS_STEP: f32 = 0.08;
const ASTEROID_CHIP_SPEED: f32 = 30.0;
const ASTEROID_CHIP_OMEGA: f32 = 1.5;
const ASTEROID_CHIP_ANGLE_VARIANCE: f32 = 0.35;
const STARFIELD_RNG_SALT: u64 = 0x57A2_F13D_5EED_BA5E;
const STARFIELD_DENSITY: f32 = 0.0025;
const STARFIELD_COLOR_ROTATE_RATE: f32 = 0.02;
const STARFIELD_COLOR_ROTATE_RANGE: f32 = 0.2;
const STARFIELD_MAX_STARS: usize = 100_000;
const STARFIELD_POINTS: usize = 3;
const STARFIELD_POINT_RADIUS_SCALE: f32 = 0.35;
const STARFIELD_POINT_MIN_RADIUS: f32 = 0.35;
const STARFIELD_POINT_MAX_RADIUS: f32 = 0.85;
const EXHAUST_RNG_SALT: u64 = 0xE7A7_5A11_5EED;
const EXHAUST_DECAY: f32 = 0.1;
const EXHAUST_MOVE_SCALE: f32 = 0.01;
const EXHAUST_LENGTH_SCALE: f32 = 0.025;
const SHIP_TURN_EXHAUST_SCALAR: f32 = 50.0;
const PARTICLE_RNG_SALT: u64 = 0x9A17_1C1E_5EED;
const MAX_PARTICLES: usize = 5_000;
const PARTICLE_FADE_RATE: f32 = 0.5882353;
const PARTICLE_DONE_THRESHOLD: f32 = 0.1;
const PARTICLE_GRAVITY_FRAME_MODULUS: u64 = 3;
const PARTICLE_GRAVITY_SCALE: f32 = 3.0;
const PARTICLE_IMPACT_RANDOM_ANGLE: f32 = 1.5;
const PARTICLE_IMPACT_SPEED_SCALE: f32 = 20.0;
const BREAKUP_RNG_SALT: u64 = 0xB2EA_4A9E_5EED;
const BREAKUP_FRAGMENT_SPEED: f32 = 50.0;
const BREAKUP_FRAGMENT_OMEGA: f32 = 1.0;
const BREAKUP_FRAGMENT_DAMAGE_SCALAR: f32 = 0.0;
const BENCHMARK_RNG_SALT: u64 = 0xBE4C_2026_5EED;
const BENCHMARK_ASTEROIDS: usize = 100;
const BENCHMARK_PARTICLES: usize = 1_200;
const GRAVITY_SOFTENING: f32 = 0.0;
const GRAVITY_TAG_SHIFT: u32 = 60;
const GRAVITY_PAYLOAD_MASK: u64 = (1_u64 << GRAVITY_TAG_SHIFT) - 1;
const GRAVITY_BODY_TAG: u64 = 1;
const GRAVITY_SHIP_TAG: u64 = 2;
const GRAVITY_DEBRIS_TAG: u64 = 3;
const GRAVITY_PARTICLE_TAG: u64 = 4;
const GRAVITY_ROVER_TAG: u64 = 5;
const GRAVITY_ROVER_FRAME_TAG: u64 = 6;
const GRAVITY_SURFACE_PILOT_TAG: u64 = 7;
const GRAVITY_TERRAIN_FRAGMENT_TAG: u64 = 8;
const GRAVITY_TANK_TAG: u64 = 9;
const GRAVITY_BASE_TAG: u64 = 10;
const ROVER_BODY_COUNT: u64 = 3;

pub const SPACEWARS_PLAYER_COUNT: usize = 2;
pub const MAX_SPACEWARS_SEATS: usize = 4;

/// Stable identity for a player-controlled actor within one Spacewars episode.
///
/// Scenario actions still carry their compact wire-format player index. AI and
/// observation APIs use this type so callers cannot accidentally confuse a
/// player with another indexed entity such as a planet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PlayerId {
    #[serde(rename = "player_1")]
    Player1,
    #[serde(rename = "player_2")]
    Player2,
    #[serde(rename = "player_3")]
    Player3,
    #[serde(rename = "player_4")]
    Player4,
}

impl PlayerId {
    pub const PLAYER_1: Self = Self::Player1;
    pub const PLAYER_2: Self = Self::Player2;
    pub const PLAYER_3: Self = Self::Player3;
    pub const PLAYER_4: Self = Self::Player4;
    pub const ALL: [Self; MAX_SPACEWARS_SEATS] =
        [Self::Player1, Self::Player2, Self::Player3, Self::Player4];

    pub const fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::PLAYER_1),
            1 => Some(Self::PLAYER_2),
            2 => Some(Self::PLAYER_3),
            3 => Some(Self::PLAYER_4),
            _ => None,
        }
    }

    pub const fn index(self) -> usize {
        match self {
            Self::Player1 => 0,
            Self::Player2 => 1,
            Self::Player3 => 2,
            Self::Player4 => 3,
        }
    }

    /// The opposing seat in a two-seat match. Callers supporting more than two
    /// seats should inspect the match roster and sides instead.
    pub const fn opponent(self) -> Self {
        match self {
            Self::Player1 => Self::Player2,
            Self::Player2 => Self::Player1,
            Self::Player3 | Self::Player4 => {
                panic!("PlayerId::opponent is only defined for two-seat matches")
            }
        }
    }
}

/// Stable identity for one side (team or solo faction) in a Spacewars match.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SideId(u8);

impl SideId {
    pub const SIDE_1: Self = Self(0);
    pub const SIDE_2: Self = Self(1);
    pub const SIDE_3: Self = Self(2);
    pub const SIDE_4: Self = Self(3);
    pub const ALL: [Self; MAX_SPACEWARS_SEATS] =
        [Self::SIDE_1, Self::SIDE_2, Self::SIDE_3, Self::SIDE_4];

    pub const fn from_index(index: usize) -> Option<Self> {
        if index < MAX_SPACEWARS_SEATS {
            Some(Self(index as u8))
        } else {
            None
        }
    }

    pub const fn index(self) -> usize {
        self.0 as usize
    }

    pub const fn number(self) -> usize {
        self.0 as usize + 1
    }
}

/// The side a unit fights for. It depends on neither a planet's flag nor the
/// player seats, so a government's units are no extra player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Allegiance {
    Player(PlayerId),
    Government(u64),
}

impl Allegiance {
    /// The one government of the first garrisons: hostile to every player and
    /// friendly to its own units.
    pub const INITIAL_GOVERNMENT: Self = Self::Government(0);

    /// Whether this unit opposes `player` when every player fights alone.
    pub fn opposes(self, player: PlayerId) -> bool {
        self != Self::Player(player)
    }

    /// Whether this unit opposes `player` under the match's seat-to-side table.
    pub fn opposes_in(self, player: PlayerId, sides: &[SideId]) -> bool {
        let player_side = seat_side_in(sides, player.index());
        match self {
            Self::Player(other) => seat_side_in(sides, other.index()) != player_side,
            Self::Government(_) => true,
        }
    }

    /// Whether two allegiances fight for different sides under `sides`.
    pub fn opposes_allegiance_in(self, other: Self, sides: &[SideId]) -> bool {
        match (self, other) {
            (Self::Player(a), Self::Player(b)) => {
                seat_side_in(sides, a.index()) != seat_side_in(sides, b.index())
            }
            (Self::Government(a), Self::Government(b)) => a != b,
            _ => true,
        }
    }
}

pub(crate) fn seat_side_in(sides: &[SideId], seat: usize) -> SideId {
    sides
        .get(seat)
        .copied()
        .unwrap_or_else(|| SideId::from_index(seat).unwrap_or(SideId::SIDE_1))
}

pub(crate) fn default_seat_color(seat: usize) -> Color {
    match seat {
        0 => Color::RED,
        1 => Color::GREEN,
        2 => Color::scale_255(64.0, 175.0, 255.0),
        _ => Color::scale_255(255.0, 196.0, 64.0),
    }
}

/// Distinct side accent used for team badges, overview halos, and HUD markers.
pub fn side_color(side: SideId) -> Color {
    match side.index() {
        0 => Color::scale_255(255.0, 106.0, 74.0),
        1 => Color::scale_255(54.0, 218.0, 174.0),
        2 => Color::scale_255(96.0, 176.0, 255.0),
        _ => Color::scale_255(255.0, 206.0, 78.0),
    }
}

pub(crate) fn sides_have_teams(sides: &[SideId]) -> bool {
    for (i, side) in sides.iter().enumerate() {
        if sides[i + 1..].contains(side) {
            return true;
        }
    }
    false
}

/// Assigns a distinct color to each seat while pairing teammates into matching
/// warm/cool color families whenever any side has multiple seats.
pub fn seat_color_for_sides(seat: usize, sides: &[SideId]) -> Color {
    if !sides_have_teams(sides) {
        return default_seat_color(seat);
    }
    let side = seat_side_in(sides, seat);
    let rank = sides[..seat.min(sides.len())]
        .iter()
        .filter(|&&other| other == side)
        .count();
    match (side.index(), rank) {
        // Side 1 (Warm): Crimson Red, Amber Gold, Coral Pink
        (0, 0) => Color::scale_255(245.0, 68.0, 68.0),
        (0, 1) => Color::scale_255(255.0, 188.0, 56.0),
        (0, _) => Color::scale_255(255.0, 120.0, 168.0),
        // Side 2 (Cool): Emerald Green, Sky Blue, Lavender
        (1, 0) => Color::scale_255(56.0, 224.0, 112.0),
        (1, 1) => Color::scale_255(64.0, 184.0, 255.0),
        (1, _) => Color::scale_255(178.0, 132.0, 255.0),
        // Side 3: Sky Blue, Violet
        (2, 0) => Color::scale_255(64.0, 184.0, 255.0),
        (2, _) => Color::scale_255(178.0, 132.0, 255.0),
        // Side 4: Gold, Peach
        (_, 0) => Color::scale_255(255.0, 196.0, 64.0),
        _ => Color::scale_255(255.0, 140.0, 96.0),
    }
}

/// Stable index for a planet. Spacewars planets persist for the episode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PlanetId(u32);

impl PlanetId {
    pub const fn from_index(index: usize) -> Option<Self> {
        if index <= u32::MAX as usize {
            Some(Self(index as u32))
        } else {
            None
        }
    }

    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// Monotonic scenario entity identity, not a Rapier body or collider handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DebrisId(NonZeroU64);

impl DebrisId {
    pub const fn from_value(value: u64) -> Option<Self> {
        match NonZeroU64::new(value) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }

    pub const fn value(self) -> u64 {
        self.0.get()
    }
}

const SHIP_THRUST_FORCE: f32 = 50_000.0;
const SHIP_TURN_FORCE: f32 = 200.0;
const SHIP_MASS: f32 = 31.25;
const BASE_MAX_OMEGA: f32 = 1.0;
const MAX_SPEED: f32 = 150.0;
const WING_DELTA_SPEED: f32 = 5.0;
const WING_CLOSED_SPEED: f32 = MAX_SPEED * 5.0;
const WING_CLOSED_MAX_OMEGA: f32 = BASE_MAX_OMEGA * 0.25;
const MAX_WING_THETA: f32 = core::f32::consts::FRAC_PI_4;
const SHIP_LEFT_WING_TRIANGLE_INDEX: usize = 0;
const SHIP_RIGHT_WING_TRIANGLE_INDEX: usize = 1;
const SHIP_THRUSTER_TRIANGLE_INDEX: usize = 3;
const SHIP_BODY_TRIANGLE_INDEX: usize = 4;
const SHIP_LASER_TRIANGLE_INDEX: usize = 5;
const POD_THRUST_FORCE: f32 = 50_000.0;
const POD_TURN_FORCE: f32 = 10.0;
const POD_MASS: f32 = 1.0;
const POD_CRUISE_SPEED: f32 = MAX_SPEED;
const POD_MAX_SPEED: f32 = 500.0;
const POD_VELOCITY_DAMPING: f32 = 0.8;
const POD_TURN_EXHAUST_SCALAR: f32 = 15.0;
const POD_COCKPIT_RADIUS: f32 = 0.5;

const SHIP_BODY: [Vec2; 3] = [
    Vec2::new(0.0, 0.0),
    Vec2::new(5.0, 0.0),
    Vec2::new(2.5, 7.0),
];
const SHIP_WING_MOUNT: [Vec2; 3] = [
    Vec2::new(2.5, 5.5),
    Vec2::new(0.77, 2.5),
    Vec2::new(4.23, 2.5),
];
const SHIP_THRUSTER: [Vec2; 3] = [
    Vec2::new(0.0, -1.0),
    Vec2::new(2.5, 0.0),
    Vec2::new(5.0, -1.0),
];
const SHIP_LASER: [Vec2; 3] = [
    Vec2::new(2.0, 6.0),
    Vec2::new(2.5, 7.0),
    Vec2::new(3.0, 6.0),
];
const SHIP_LEFT_WING: [Vec2; 3] = [
    Vec2::new(2.5, 2.0),
    Vec2::new(1.0, -0.5),
    Vec2::new(-3.0, 2.0),
];
const SHIP_RIGHT_WING: [Vec2; 3] = [
    Vec2::new(2.5, 2.0),
    Vec2::new(4.0, -0.5),
    Vec2::new(8.0, 2.0),
];
const SHELL_BODY: [Vec2; 3] = [
    Vec2::new(-2.0, 0.0),
    Vec2::new(1.0, -1.7320508),
    Vec2::new(1.0, 1.7320508),
];
// The cabin surrounds the window and fits inside the full ship's fuselage.
const POD_BODY: [Vec2; 4] = [
    Vec2::new(-1.0, 0.0),
    Vec2::new(1.0, 0.0),
    Vec2::new(0.5, 1.1),
    Vec2::new(-0.5, 1.1),
];
const POD_THRUSTER: [Vec2; 3] = [
    Vec2::new(-0.8, 0.0),
    Vec2::new(0.8, 0.0),
    Vec2::new(0.0, 0.15),
];
const POD_LASER: [Vec2; 3] = [
    Vec2::new(-0.5, 0.5),
    Vec2::new(0.0, 2.5),
    Vec2::new(0.5, 0.5),
];
const SHIP_PIVOT: Vec2 = Vec2::new(2.5, 3.5);
const SHIP_WING_PIVOT: Vec2 = Vec2::new(2.5, 2.0);
const POD_PIVOT: Vec2 = Vec2::new(0.0, 1.0 / 3.0);
const POD_COCKPIT_CENTER: Vec2 = Vec2::new(0.0, 0.55);
const POD_TRIANGLES: [[Vec2; 3]; 4] = [
    POD_LASER,
    POD_THRUSTER,
    [POD_BODY[0], POD_BODY[1], POD_BODY[2]],
    [POD_BODY[0], POD_BODY[2], POD_BODY[3]],
];

pub struct SpacewarsScenario;

#[derive(Debug, Clone)]
pub struct SpacewarsState {
    pub config: SpacewarsConfig,
    pub seed: u64,
    pub tick: u64,
    pub winner: Option<usize>,
    pub players: Vec<PlayerState>,
    pub ships: Vec<ShipState>,
    pub sides: Vec<SideId>,
    pub debris: Vec<DebrisState>,
    pub sun: Option<SunState>,
    pub planets: Vec<PlanetState>,
    pub rovers: Vec<RoverState>,
    pub rover_builds: Vec<RoverBuildState>,
    pub starfield: Option<StarFieldState>,
    pub particles: Vec<ParticleState>,
    pub laser_hits: Vec<LaserHit>,
    pub ship_collisions: Vec<ShipCollision>,
    pub ship_debris_collisions: Vec<ShipDebrisCollision>,
    pub rover_debris_collisions: Vec<RoverDebrisCollision>,
    pub debris_collisions: Vec<DebrisCollision>,
    pub debris_body_collisions: Vec<DebrisBodyCollision>,
    pub body_collisions: Vec<BodyCollision>,
    pub body_impacts: Vec<BodyImpact>,
    /// Each new impact contact charges priced in this step.
    pub contact_hits: Vec<ContactHit>,
    /// Each tank destroyed in this step.
    pub tank_losses: Vec<tanks::TankLoss>,
    /// The record of each tank's shot that ended in the last step that
    /// advanced the world, whether its tank still lives or not. A call that
    /// advances nothing, as one with no time to step or one after the game is
    /// decided, leaves the list as it was, so a reader that polls tells the
    /// records apart by their ids.
    pub tank_shots_ended: Vec<tanks::TankShot>,
    pub spaceport_contacts: Vec<SpaceportContact>,
    pub player_view_heights: Vec<f32>,
    pub last_step_metrics: SpacewarsStepMetrics,
    terrain: terrain::TerrainState,
    planetary_water: Option<Box<planetary_water::live::SpacewarsWater>>,
    physics: physics::SpacewarsPhysics,
    gravity_solver: GravitySolver,
    gravity_participants: Vec<GravityParticipant>,
    /// What each shell's shot charged in this step, by the shell's physics id.
    shot_hits: BTreeMap<u64, shots::ShotHit>,
    /// What each payload's blast charged the bodies it reached in this step.
    blast_hits: Vec<shots::BlastHit>,
    /// How the shot of each tank's round that ended in this step ended, by
    /// the round's physics id.
    round_ends: BTreeMap<u64, shots::RoundEnd>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SpacewarsBenchmarkCounts {
    pub asteroids: usize,
    pub fragments: usize,
    pub shells: usize,
    pub particles: usize,
    pub active_bodies: usize,
    pub sleeping_bodies: usize,
    pub candidate_pairs: usize,
    pub contact_pairs: usize,
    pub contacts: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SpacewarsStepMetrics {
    /// Optional motion-history capture, excluded from mechanics timing.
    pub motion_diagnostics_time: Duration,
    pub workload_time: Duration,
    pub lifecycle_time: Duration,
    /// The tank guards' plans, part of the lifecycle.
    pub guard_time: Duration,
    pub gravity_time: Duration,
    pub collision_time: Duration,
    pub physics_time: Duration,
    /// Binding new colliders to contact regions, part of the workload.
    pub contact_bind_time: Duration,
    /// Pricing the step's impacts and wearing asteroids by them, part of the
    /// collisions.
    pub contact_price_time: Duration,
    pub added: usize,
    pub removed: usize,
    pub gravity: GravityStepMetrics,
    pub rapier: PhysicsStepMetrics,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlayerState {
    pub id: usize,
    pub name: String,
    pub health_percent: u32,
    pub color: Color,
    pub planet_count: usize,
    pub eliminated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SunState {
    pub position: Vec2,
    pub radius: f32,
    pub mass: f32,
    pub color: Color,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlanetState {
    pub position: Vec2,
    pub radius: f32,
    pub mass: f32,
    pub color: Color,
    pub owner_id: Option<usize>,
    pub capturing_player_id: Option<usize>,
    pub previous_docked_ship: Option<usize>,
    pub dock_contest_time: f32,
    pub taking_ownership_time: f32,
    pub building_new_ship_time: f32,
    pub orbit_radius: f32,
    pub orbit_angle: f32,
    pub orbit_omega: f32,
    pub wrapper_angle: f32,
    pub wrapper_omega: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoverState {
    pub id: u64,
    pub planet: usize,
    pub owner_id: usize,
    pub deployed_tick: u64,
    pub intent: RoverIntent,
    pub life: f32,
    pub life_max: f32,
    pub dead: bool,
}

impl RoverState {
    fn new(id: u64, planet: usize, owner_id: usize, deployed_tick: u64) -> Self {
        Self {
            id,
            planet,
            owner_id,
            deployed_tick,
            intent: RoverIntent::default(),
            life: ROVER_LIFE_MAX,
            life_max: ROVER_LIFE_MAX,
            dead: false,
        }
    }

    fn apply_damage(&mut self, damage: f32) {
        if self.dead || !damage.is_finite() || damage <= 0.0 {
            return;
        }
        self.life = (self.life - damage).max(0.0);
        self.dead = self.life <= 0.0;
    }

    fn life_fraction(self) -> f32 {
        if self.life_max > 0.0 {
            (self.life / self.life_max).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RoverBuildState {
    pub owner_id: Option<usize>,
    /// Normalized deterministic construction progress in the range 0..=1.
    pub progress: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RoverIntent {
    pub throttle: f32,
    pub brake: bool,
}

impl RoverIntent {
    fn control(self) -> RoverControl {
        RoverControl {
            throttle: self.throttle,
            brake: self.brake,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoverObservation {
    pub id: u64,
    pub planet: usize,
    pub owner_id: usize,
    pub chassis_position: Vec2,
    pub surface_relative_speed: f32,
    pub grounded_wheels: u8,
    pub suspension_lengths: [f32; 2],
    pub life: f32,
    pub life_max: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StarFieldState {
    pub stars: Vec<StarState>,
    pub base_color: Color,
    pub color_theta: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StarState {
    pub points: [Vec2; STARFIELD_POINTS],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DebrisState {
    pub kind: DebrisKind,
    pub position: Vec2,
    pub velocity: Vec2,
    pub radius: f32,
    pub base_radius: f32,
    pub breakup_radius: f32,
    pub fragment_shape: Option<[Vec2; 3]>,
    pub rotation_radians: f32,
    pub omega: f32,
    pub damage_scalar: f32,
    pub chip_damage: f32,
    pub chip_count: u8,
    pub life: f32,
    pub life_max: f32,
    pub dead: bool,
    pub fragmented: bool,
    pub color: Color,
    pub owner_id: Option<usize>,
    pub spawn_tick: u64,
    rail_launched: bool,
    /// A mass apart from the body's size, as the body was made: a supplied
    /// round's, which it keeps, or the share of a round, an asteroid or a tank
    /// that one of its chips or breakup pieces carries. A chip or a piece
    /// loses that share in step with its radius as it wears, while its
    /// material region keeps the whole of it. Without one, a body weighs what
    /// its radius gives, as an asteroid and a shell without a set mass do.
    inertial_mass: Option<f32>,
    physics_id: u64,
    /// Whether a material weapon shot carries this shell (#330).
    shot: bool,
    /// The blast a shell's payload releases where its shot ends, if it
    /// carries one. A ship's shells carry none.
    blast: Option<Blast>,
    /// The tank that fired this shell, if it is a tank's round.
    tank_round: Option<tanks::TankRound>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DebrisKind {
    Asteroid,
    Fragment,
    Shell,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LaserBeamState {
    pub head: Vec2,
    pub tail: Vec2,
    pub direction: Vec2,
}

impl LaserBeamState {
    fn length(self) -> f32 {
        self.head.distance_to(self.tail)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BodyCollision {
    pub ship: usize,
    pub body: BodyId,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodyImpact {
    pub ship: usize,
    pub body: BodyId,
    pub speed: f32,
    pub damage: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum BodyId {
    Sun,
    Planet(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShipCollision {
    pub a: usize,
    pub b: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LaserHit {
    pub shooter: usize,
    pub target: LaserTarget,
    pub point: Vec2,
    /// The health the hit costs its target: what the beam charged it.
    pub damage: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaserTarget {
    Ship(usize),
    Spaceling(usize),
    Rover(u64),
    Tank(tanks::TankId),
    Base(bases::BaseId),
    Debris(usize),
    Body(BodyId),
    TerrainFragment(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShipDebrisCollision {
    pub ship: usize,
    pub debris: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoverDebrisCollision {
    pub rover: u64,
    pub debris: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DebrisCollision {
    pub a: usize,
    pub b: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DebrisBodyCollision {
    pub debris: usize,
    pub body: BodyId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpaceportContact {
    pub ship: usize,
    pub planet: usize,
    pub phase: SpaceportContactPhase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpaceportContactPhase {
    Touchdown,
    Landed,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct SpaceportOccupancy {
    ships: Vec<usize>,
    owner_pods: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SpaceportStatus {
    Empty,
    Active(usize),
    Contested,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct SpaceportEjection {
    planet: usize,
    outward: Vec2,
    target_outward_speed: f32,
    minimum_tangential_speed: f32,
    elapsed: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoundsDrawMode {
    High,
    LowAndHigh,
    Low,
}

impl BoundsDrawMode {
    fn show_low(self) -> bool {
        matches!(self, Self::Low | Self::LowAndHigh)
    }

    fn show_high(self) -> bool {
        matches!(self, Self::High | Self::LowAndHigh)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ShipState {
    pub owner_id: usize,
    pub form: ShipForm,
    pub position: Vec2,
    pub velocity: Vec2,
    pub rotation_radians: f32,
    pub direction: Vec2,
    pub omega: f32,
    pub color: Color,
    pub wing_theta: f32,
    pub wing_state: WingState,
    pub wing_behavior: WingBehavior,
    pub wings_closed: bool,
    pub thrust: f32,
    pub brake: f32,
    pub turn: f32,
    pub laser_firing: bool,
    pub cannon_firing: bool,
    pub laser_beam: Option<LaserBeamState>,
    pub exhaust_trails: Vec<ExhaustTrailState>,
    /// Surface-controller feedback only; legacy exhaust stays independent.
    pub thrusters: Option<thrusters::ThrusterVisuals>,
    pub life: f32,
    pub life_max: f32,
    pub dead: bool,
    pub fragmented: bool,
    turn_power: f32,
    thrust_power: f32,
    current_max_omega: f32,
    cannon_cooldown_remaining: f32,
    armament: Option<weapons::ShipArmament>,
    spaceport_reentry_lockout: f32,
    spaceport_ejection: Option<SpaceportEjection>,
    queued_laser_fire: bool,
    queued_cannon_fire: bool,
    delta_time: f32,
    /// The velocity change the hit that kills this ship gives its escape pod:
    /// the hit's damage as a speed along it. It is a game rule, not energy the
    /// hit carried, so the material ledger leaves it out. A weapon's source
    /// charged the hull only for what it delivered.
    death_impulse: Vec2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShipForm {
    Ship,
    EscapePod,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WingState {
    Opened,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WingBehavior {
    None,
    Close,
    Open,
}

/// Named perception policy used to construct versioned ship observations.
///
/// `FullMapRadar` exposes both ships and every strategic body, matching the
/// global awareness already available through local-play radar. Tactical
/// debris is range- and count-bounded so one controller cannot turn a dense
/// asteroid field into an unbounded per-tick allocation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShipSensorProfile {
    #[default]
    FullMapRadar,
}

pub const SHIP_SENSOR_HAZARD_RANGE: f32 = 600.0;
pub const SHIP_SENSOR_MAX_HAZARDS: usize = 64;

/// A ship observation's coordinate frame.
///
/// Positions and vectors use the observing ship as the origin. Positive `x`
/// is to its right and positive `y` is forward. This keeps policy inputs
/// independent of world position and camera orientation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShipObservationV1 {
    pub tick: u64,
    pub delta_seconds: f32,
    pub actor: PlayerId,
    pub sensor_profile: ShipSensorProfile,
    pub own_ship: OwnShipObservationV1,
    pub opponent: Option<ShipContactObservationV1>,
    pub universe: UniverseObservationV1,
    pub sun: Option<CelestialBodyObservationV1>,
    pub planets: Vec<PlanetObservationV1>,
    pub hazards: Vec<HazardObservationV1>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct OwnShipObservationV1 {
    pub id: PlayerId,
    /// Absolute linear velocity expressed in the local ship frame.
    pub local_velocity: Vec2,
    pub angular_velocity: f32,
    pub collision_radius: f32,
    pub form: ShipForm,
    pub life_fraction: f32,
    pub eliminated: bool,
    pub wings_closed: bool,
    pub laser_available: bool,
    pub cannon_ready: bool,
    pub docked_planet: Option<PlanetId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ShipContactObservationV1 {
    pub id: PlayerId,
    pub local_position: Vec2,
    /// Contact velocity minus observer velocity, in the observer frame.
    pub local_velocity: Vec2,
    pub local_forward: Vec2,
    pub angular_velocity: f32,
    pub collision_radius: f32,
    pub form: ShipForm,
    pub life_fraction: f32,
    pub eliminated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct UniverseObservationV1 {
    pub local_center: Vec2,
    pub radius: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CelestialBodyObservationV1 {
    pub local_position: Vec2,
    pub local_velocity: Vec2,
    pub radius: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PlanetObservationV1 {
    pub id: PlanetId,
    pub local_position: Vec2,
    pub local_velocity: Vec2,
    pub radius: f32,
    pub owner: Option<PlayerId>,
    pub capturing_player: Option<PlayerId>,
    pub capture_progress: f32,
    pub local_spaceport_position: Vec2,
    pub local_spaceport_velocity: Vec2,
}

/// A collision-free staging point on a spaceport's outward axis.
///
/// The position and velocity use the same actor-local frame as the containing
/// [`ShipObservationV1`]. The velocity is extrapolated along the rotating
/// planet wrapper, so a controller can match a moving approach point without
/// knowing the scenario's orbit or wrapper implementation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SpaceportApproachObservationV1 {
    pub local_position: Vec2,
    pub local_velocity: Vec2,
    pub local_outward: Vec2,
}

impl PlanetObservationV1 {
    /// Derive a safe staging point outside the planet on its spaceport axis.
    ///
    /// `clearance` is measured outward from the planet surface. Callers can
    /// include their collision radius and a policy-specific maneuver margin.
    pub fn spaceport_approach(&self, clearance: f32) -> SpaceportApproachObservationV1 {
        let port_offset = self.local_spaceport_position - self.local_position;
        let port_radius = port_offset.length();
        let local_outward = if port_radius > SPACEPORT_APPROACH_EPSILON {
            port_offset / port_radius
        } else {
            Vec2::Y
        };
        self.moving_surface_approach(local_outward, clearance)
    }

    /// Derive a moving staging point on any outward axis around the planet.
    ///
    /// This is useful for first reaching a safe holding ring before tracking a
    /// rotating spaceport. The returned velocity includes both center motion
    /// and wrapper rotation inferred from the observed port motion.
    pub fn moving_surface_approach(
        &self,
        local_outward: Vec2,
        clearance: f32,
    ) -> SpaceportApproachObservationV1 {
        let port_offset = self.local_spaceport_position - self.local_position;
        let port_radius_squared = port_offset.length_squared();
        let fallback_outward = if port_radius_squared > SPACEPORT_APPROACH_EPSILON {
            port_offset.normalized()
        } else {
            Vec2::Y
        };
        let local_outward = if local_outward.length_squared() > SPACEPORT_APPROACH_EPSILON {
            local_outward.normalized()
        } else {
            fallback_outward
        };
        let approach_radius = self.radius + clearance.max(0.0);
        let approach_offset = local_outward * approach_radius;
        let port_velocity_delta = self.local_spaceport_velocity - self.local_velocity;
        let wrapper_omega = if port_radius_squared > SPACEPORT_APPROACH_EPSILON {
            (port_offset.x * port_velocity_delta.y - port_offset.y * port_velocity_delta.x)
                / port_radius_squared
        } else {
            0.0
        };
        let wrapper_velocity = Vec2::new(-approach_offset.y, approach_offset.x) * wrapper_omega;

        SpaceportApproachObservationV1 {
            local_position: self.local_position + approach_offset,
            local_velocity: self.local_velocity + wrapper_velocity,
            local_outward,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HazardObservationV1 {
    pub id: DebrisId,
    pub kind: DebrisKind,
    pub owner: Option<PlayerId>,
    pub local_position: Vec2,
    /// Hazard velocity minus observer velocity, in the observer frame.
    pub local_velocity: Vec2,
    pub radius: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExhaustTrailState {
    pub start: Vec2,
    pub end: Vec2,
    pub velocity: Vec2,
    pub color: Color,
    pub decay: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParticleState {
    pub points: [Vec2; 3],
    pub velocity: Vec2,
    pub color: Color,
    pub fade_rate: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum SpacewarsActionKind {
    SetWings = 1,
    SetThrust = 2,
    SetBrake = 3,
    SetTurn = 4,
    SetLaser = 5,
    SetCannon = 6,
    ZoomIn = 7,
    ZoomOut = 8,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SpacewarsAction {
    SetWings { player: usize, closed: bool },
    SetThrust { player: usize, amount: f32 },
    SetBrake { player: usize, amount: f32 },
    SetTurn { player: usize, rate: f32 },
    SetLaser { player: usize, on: bool },
    SetCannon { player: usize, on: bool },
    ZoomIn { player: usize },
    ZoomOut { player: usize },
}

/// What one control source wants a ship to do this tick.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ShipIntent {
    pub turn: f32,
    pub thrust: f32,
    pub brake: f32,
    pub wings_closed: bool,
    pub laser: bool,
    pub cannon: bool,
}

impl ShipIntent {
    pub fn normalized(self) -> Self {
        Self {
            turn: quantize_control(self.turn, -1.0, 1.0),
            thrust: quantize_control(self.thrust, -1.0, 1.0),
            brake: quantize_control(self.brake, 0.0, 1.0),
            ..self
        }
    }

    pub fn merged_with(self, other: Self) -> Self {
        let self_intent = self.normalized();
        let other = other.normalized();
        Self {
            turn: larger_magnitude(self_intent.turn, other.turn),
            thrust: larger_magnitude(self_intent.thrust, other.thrust),
            brake: self_intent.brake.max(other.brake),
            wings_closed: self_intent.wings_closed || other.wings_closed,
            laser: self_intent.laser || other.laser,
            cannon: self_intent.cannon || other.cannon,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ShipIntentEncoder {
    last_sent: [ShipIntent; MAX_SPACEWARS_SEATS],
}

impl Default for ShipIntentEncoder {
    fn default() -> Self {
        Self {
            last_sent: [ShipIntent::default(); MAX_SPACEWARS_SEATS],
        }
    }
}

impl ShipIntentEncoder {
    pub fn encode(&mut self, player: usize, intent: ShipIntent) -> Vec<Action> {
        let Some(previous) = self.last_sent.get_mut(player) else {
            return Vec::new();
        };
        let intent = intent.normalized();
        let mut actions = Vec::new();

        if intent.turn != previous.turn {
            actions.push(SpacewarsAction::set_turn(player, intent.turn));
        }
        if intent.thrust != previous.thrust {
            actions.push(SpacewarsAction::set_thrust(player, intent.thrust));
        }
        if intent.brake != previous.brake {
            actions.push(SpacewarsAction::set_brake(player, intent.brake));
        }
        if intent.wings_closed != previous.wings_closed {
            actions.push(SpacewarsAction::set_wings(player, intent.wings_closed));
        }
        if intent.laser != previous.laser {
            actions.push(SpacewarsAction::set_laser(player, intent.laser));
        }
        if intent.cannon != previous.cannon {
            actions.push(SpacewarsAction::set_cannon(player, intent.cannon));
        }

        *previous = intent;
        actions
    }

    pub fn reset(&mut self) {
        self.last_sent = [ShipIntent::default(); MAX_SPACEWARS_SEATS];
    }
}

fn quantize_control(value: f32, min: f32, max: f32) -> f32 {
    let value = if value.is_nan() {
        0.0
    } else {
        value.clamp(min, max)
    };
    let quantized = (value * 100.0).round() / 100.0;
    if quantized == -0.0 { 0.0 } else { quantized }
}

fn larger_magnitude(current: f32, candidate: f32) -> f32 {
    if candidate.abs() >= current.abs() {
        candidate
    } else {
        current
    }
}

impl SpacewarsAction {
    pub fn encode(self) -> Action {
        let player = u8::try_from(self.player()).unwrap_or(u8::MAX);
        let mut payload = vec![player];
        match self {
            Self::SetWings { closed, .. } => payload.push(u8::from(closed)),
            Self::SetThrust { amount, .. } | Self::SetBrake { amount, .. } => {
                payload.extend_from_slice(&amount.to_le_bytes());
            }
            Self::SetTurn { rate, .. } => payload.extend_from_slice(&rate.to_le_bytes()),
            Self::SetLaser { on, .. } | Self::SetCannon { on, .. } => {
                payload.push(u8::from(on));
            }
            Self::ZoomIn { .. } | Self::ZoomOut { .. } => {}
        }
        Action::scenario(self.kind() as u32, payload)
    }

    pub fn decode(action: &Action) -> Option<Self> {
        let Action::Scenario { kind, payload } = action else {
            return None;
        };
        let (&player, value) = payload.split_first()?;
        let player = player as usize;
        if player >= MAX_SPACEWARS_SEATS {
            return None;
        }

        match SpacewarsActionKind::from_u32(*kind)? {
            SpacewarsActionKind::SetWings => Some(Self::SetWings {
                player,
                closed: decode_bool(value)?,
            }),
            SpacewarsActionKind::SetThrust => Some(Self::SetThrust {
                player,
                amount: decode_f32(value, -1.0, 1.0)?,
            }),
            SpacewarsActionKind::SetBrake => Some(Self::SetBrake {
                player,
                amount: decode_f32(value, 0.0, 1.0)?,
            }),
            SpacewarsActionKind::SetTurn => Some(Self::SetTurn {
                player,
                rate: decode_f32(value, -1.0, 1.0)?,
            }),
            SpacewarsActionKind::SetLaser => Some(Self::SetLaser {
                player,
                on: decode_bool(value)?,
            }),
            SpacewarsActionKind::SetCannon => Some(Self::SetCannon {
                player,
                on: decode_bool(value)?,
            }),
            SpacewarsActionKind::ZoomIn if value.is_empty() => Some(Self::ZoomIn { player }),
            SpacewarsActionKind::ZoomOut if value.is_empty() => Some(Self::ZoomOut { player }),
            SpacewarsActionKind::ZoomIn | SpacewarsActionKind::ZoomOut => None,
        }
    }

    pub const fn player(self) -> usize {
        match self {
            Self::SetWings { player, .. }
            | Self::SetThrust { player, .. }
            | Self::SetBrake { player, .. }
            | Self::SetTurn { player, .. }
            | Self::SetLaser { player, .. }
            | Self::SetCannon { player, .. }
            | Self::ZoomIn { player }
            | Self::ZoomOut { player } => player,
        }
    }

    pub const fn kind(self) -> SpacewarsActionKind {
        match self {
            Self::SetWings { .. } => SpacewarsActionKind::SetWings,
            Self::SetThrust { .. } => SpacewarsActionKind::SetThrust,
            Self::SetBrake { .. } => SpacewarsActionKind::SetBrake,
            Self::SetTurn { .. } => SpacewarsActionKind::SetTurn,
            Self::SetLaser { .. } => SpacewarsActionKind::SetLaser,
            Self::SetCannon { .. } => SpacewarsActionKind::SetCannon,
            Self::ZoomIn { .. } => SpacewarsActionKind::ZoomIn,
            Self::ZoomOut { .. } => SpacewarsActionKind::ZoomOut,
        }
    }

    pub fn set_wings(player: usize, closed: bool) -> Action {
        Self::SetWings { player, closed }.encode()
    }

    pub fn set_thrust(player: usize, amount: f32) -> Action {
        Self::SetThrust { player, amount }.encode()
    }

    pub fn set_brake(player: usize, amount: f32) -> Action {
        Self::SetBrake { player, amount }.encode()
    }

    pub fn set_turn(player: usize, rate: f32) -> Action {
        Self::SetTurn { player, rate }.encode()
    }

    pub fn set_laser(player: usize, on: bool) -> Action {
        Self::SetLaser { player, on }.encode()
    }

    pub fn set_cannon(player: usize, on: bool) -> Action {
        Self::SetCannon { player, on }.encode()
    }

    pub fn zoom_in(player: usize) -> Action {
        Self::ZoomIn { player }.encode()
    }

    pub fn zoom_out(player: usize) -> Action {
        Self::ZoomOut { player }.encode()
    }
}

fn decode_bool(bytes: &[u8]) -> Option<bool> {
    match bytes {
        [0] => Some(false),
        [1] => Some(true),
        _ => None,
    }
}

fn decode_f32(bytes: &[u8], min: f32, max: f32) -> Option<f32> {
    let bytes: [u8; 4] = bytes.try_into().ok()?;
    let value = f32::from_le_bytes(bytes);
    Some(if value.is_nan() {
        0.0
    } else {
        value.clamp(min, max)
    })
}

impl SpacewarsActionKind {
    fn from_u32(value: u32) -> Option<Self> {
        match value {
            1 => Some(Self::SetWings),
            2 => Some(Self::SetThrust),
            3 => Some(Self::SetBrake),
            4 => Some(Self::SetTurn),
            5 => Some(Self::SetLaser),
            6 => Some(Self::SetCannon),
            7 => Some(Self::ZoomIn),
            8 => Some(Self::ZoomOut),
            _ => None,
        }
    }
}

impl Scenario for SpacewarsScenario {
    type State = SpacewarsState;
    type Config = SpacewarsConfig;

    fn init(config: Self::Config, seed: u64) -> Self::State {
        let players = vec![
            player_state(0, &config.players[0]),
            player_state(1, &config.players[1]),
        ];
        let delta_time = config.delta_time();
        let ships = vec![
            ShipState::new(
                0,
                Vec2::new(375.0, 450.0),
                config.players[0].color,
                config.players[0].health_percent,
                delta_time,
            ),
            ShipState::new(
                1,
                Vec2::new(375.0, 500.0),
                config.players[1].color,
                config.players[1].health_percent,
                delta_time,
            ),
        ];
        let sides = vec![SideId::SIDE_1, SideId::SIDE_2];
        let (sun, planets) = build_world(&config, seed);
        let starfield = build_starfield(&config, seed);
        let player_view_heights = normalize_player_view_heights(
            config.player_view_heights,
            config.universe_hypot() as f32,
        )
        .to_vec();
        let physics =
            physics::SpacewarsPhysics::new(config.universe_radius as f32, &ships, sun, &planets);
        let rover_builds = vec![RoverBuildState::default(); planets.len()];

        SpacewarsState {
            config,
            seed,
            tick: 0,
            winner: None,
            players,
            ships,
            sides,
            debris: Vec::new(),
            sun,
            planets,
            rovers: Vec::new(),
            rover_builds,
            starfield,
            particles: Vec::new(),
            laser_hits: Vec::new(),
            ship_collisions: Vec::new(),
            ship_debris_collisions: Vec::new(),
            rover_debris_collisions: Vec::new(),
            debris_collisions: Vec::new(),
            debris_body_collisions: Vec::new(),
            body_collisions: Vec::new(),
            body_impacts: Vec::new(),
            contact_hits: Vec::new(),
            tank_losses: Vec::new(),
            tank_shots_ended: Vec::new(),
            spaceport_contacts: Vec::new(),
            player_view_heights,
            last_step_metrics: SpacewarsStepMetrics::default(),
            physics,
            terrain: terrain::TerrainState::default(),
            planetary_water: None,
            gravity_solver: GravitySolver::new(),
            gravity_participants: Vec::new(),
            shot_hits: BTreeMap::new(),
            blast_hits: Vec::new(),
            round_ends: BTreeMap::new(),
        }
    }

    fn step(state: &mut Self::State, actions: &[Action], dt: Duration) -> StepResult {
        Self::step_with_surface_pilots(state, actions, dt, &mut [], None, None, false, None, None)
    }

    fn observe(state: &Self::State) -> Observation {
        terrain::observation(state)
    }

    fn render_frame(state: &Self::State) -> RenderFrame {
        render_state(state)
    }

    fn tick_model() -> TickModel {
        TickModel::FixedTimestep { hz: 60 }
    }
}

impl SpacewarsScenario {
    fn prepare_terrain(state: &mut SpacewarsState, actions: &[Action]) -> (Duration, Duration) {
        terrain::apply_fixture_controls(state, actions);
        let mut diagnostics = terrain::capture_motion(state, TerrainMotionStage::BeforeEdits);
        let started = Instant::now();
        terrain::commit(state);
        let elapsed = started.elapsed();
        diagnostics += terrain::capture_motion(state, TerrainMotionStage::AfterEdits);
        (elapsed, diagnostics)
    }

    // The opt-in fixture shares this exact physics step. Ordinary Spacewars
    // passes no pilot and retains its existing services and observation model.
    #[allow(clippy::too_many_arguments)]
    fn step_with_surface_pilots(
        state: &mut SpacewarsState,
        actions: &[Action],
        dt: Duration,
        surface_pilots: &mut [surface_sortie::SurfacePilot],
        prepared_terrain: Option<(Duration, Duration)>,
        asteroid_pressure: Option<&mut surface_sortie::asteroids::AsteroidPressure>,
        passive_pilots: bool,
        garrison: Option<&mut surface_sortie::garrison::Garrison>,
        surface_forces: Option<&mut surface_sortie::surface_forces::SurfaceForces>,
    ) -> StepResult {
        let experimental = !surface_pilots.is_empty() && !passive_pilots;
        state.last_step_metrics = SpacewarsStepMetrics::default();
        if state.winner.is_some() {
            return StepResult::default();
        }
        if dt.is_zero() {
            return StepResult::default();
        }
        let step_started = Instant::now();
        // The sortie prepares terrain before entering this shared step. Include
        // that external time in the total before subtracting the measured phases.
        let prepared_time = prepared_terrain.map_or(Duration::ZERO, |(terrain, diagnostics)| {
            terrain + diagnostics
        });
        let (terrain_time, mut motion_diagnostics_time) =
            prepared_terrain.unwrap_or_else(|| Self::prepare_terrain(state, actions));

        for action in actions.iter().filter_map(SpacewarsAction::decode) {
            state.apply_action(action);
        }
        planetary_water::live::apply_fixture_controls(state, actions);

        let dt = dt.as_secs_f32();
        if !experimental {
            if let Some(sun) = state.sun {
                for planet in &mut state.planets {
                    if state.physics.tanks.drive_probe.is_some() {
                        // On long traction replays one ulp of orbital motion
                        // can change the contact that engages the brake.
                        planet.update_orbit_with(sun.position, dt, siege::Traction::radial);
                    } else {
                        planet.update_orbit(sun.position, dt);
                    }
                }
            }
            update_spaceports(state, dt);
            reconcile_rover_deployments(state, dt);
        }
        if !experimental
            && state.sun.is_none()
            && (state.terrain.fixture || state.is_water_fixture())
        {
            for planet in &mut state.planets {
                planet.wrapper_angle += planet.wrapper_omega * dt;
            }
        }
        state.physics.tanks.begin_sight_step();
        update_rover_patrol(state);

        let universe_radius = state.config.universe_radius as f32;
        for (index, ship) in state.ships.iter_mut().enumerate() {
            if experimental
                && !surface_pilots
                    .iter()
                    .any(|pilot| pilot.vehicle_index() == index)
            {
                continue;
            }
            if experimental {
                if ship.dead {
                    continue;
                }
                // The surface controller publishes visual actuation after its
                // force calculation; do not run legacy control/exhaust here.
            } else {
                ship.update(dt, state.seed, state.tick);
            }
            if !surface_pilots.iter().any(|pilot| {
                pilot.vehicle_index() == index
                    && pilot.flight_control_mode()
                        == surface_sortie::flight::FlightControlMode::Learned
            }) {
                recover_ship_outside_universe(ship, universe_radius);
            }
        }
        finish_spaceport_ejections(state, dt);
        for ship in &mut state.ships {
            if !ship.dead
                && ship.form == ShipForm::Ship
                && let Some(armament) = &mut ship.armament
            {
                armament.advance(dt);
            }
        }
        let new_shells = if experimental {
            state
                .ships
                .iter_mut()
                .enumerate()
                .filter_map(|(index, ship)| {
                    let combat = surface_pilots
                        .iter_mut()
                        .find(|p| p.vehicle_index() == index)
                        .and_then(|p| p.combat.as_mut());
                    if let Some(combat) = combat {
                        let shell = ship.update_cannon_with_recoil(
                            dt,
                            state.tick,
                            surface_sortie::combat::CANNON_RECOIL,
                        );
                        combat.telemetry.shells_fired += u64::from(shell.is_some());
                        shell
                    } else {
                        ship.update_cannon(dt, state.tick)
                    }
                })
                .collect()
        } else {
            spawn_cannon_shells(state, dt)
        };
        state.debris.extend(new_shells);
        handle_ship_deaths_with_surface_pilots(state, surface_pilots);

        let lifecycle_started = Instant::now();
        state
            .physics
            .bases
            .begin_step(state.tick, &mut state.debris);
        // The tanks fire once the world holds the bodies of just what the
        // game holds, so nothing that has left the game stands in a barrel.
        // Their guards aim them first, against the same world. Their rounds
        // then take bodies as the rest of the debris did.
        let mut lifecycle = reconcile_physics(state, dt);
        let guards_started = Instant::now();
        state.guard_tanks();
        let guard_time = guards_started.elapsed();
        let fired_from = state.debris.len();
        let fired = state.fire_tanks();
        let rounds = &mut state.debris[fired_from..];
        state
            .physics
            .admit_debris(state.tick, rounds, &mut lifecycle);
        state.record_tank_shots(fired);
        shots::launch(state);
        state.clear_rounds();
        let lifecycle_time = lifecycle_started.elapsed() + terrain_time;

        motion_diagnostics_time +=
            terrain::capture_motion(state, TerrainMotionStage::BeforeGravity);
        planetary_water::live::sync_pre_step_water(state, surface_pilots, dt);
        let gravity_started = Instant::now();
        let gravity = if !surface_pilots.is_empty() {
            apply_world_gravity_with_pilots(state, surface_pilots, dt, passive_pilots)
        } else {
            apply_world_gravity(state)
        };
        let gravity_time = gravity_started.elapsed();
        motion_diagnostics_time += terrain::capture_motion(state, TerrainMotionStage::AfterGravity);
        planetary_water::live::apply_forces_before_physics(state, surface_pilots, dt);

        let mut thruster_outputs = [thrusters::ThrusterOutput::default(); MAX_SPACEWARS_SEATS];
        for pilot in surface_pilots.iter_mut().filter(|_| !passive_pilots) {
            thruster_outputs[pilot.vehicle_index()] = pilot.control_vehicle(
                &mut state.physics,
                &state.ships[pilot.vehicle_index()],
                &state.planets,
                dt,
            );
        }

        terrain::loose::capture_impacts(state, dt);
        let shots = shots::prepare(state, dt);
        let bind_started = Instant::now();
        contact_charges::bind(&mut state.physics, &state.terrain);
        let contact_bind_time = bind_started.elapsed();
        // A planned garrison's tank is placed after the step's controls and
        // shots have made their queries, since placing it leaves the queries
        // stale until the physics that follows settles them. No seat's
        // controls or observations ever read them stale, and the tank takes
        // no gravity until the next step.
        if let Some(garrison) = garrison {
            garrison.admit(state);
        }
        let rapier = state.physics.step(dt);
        planetary_water::live::advance_after_physics(state, dt);
        terrain::loose::sample_impacts(state, dt);
        motion_diagnostics_time += terrain::capture_motion(state, TerrainMotionStage::AfterPhysics);
        state
            .physics
            .synchronize_motion(&mut state.ships, &mut state.debris);
        state.track_tank_shots();
        for pilot in surface_pilots.iter() {
            let index = pilot.vehicle_index();
            if pilot.aboard_ship() {
                thrusters::advance(&mut state.ships[index], thruster_outputs[index], dt);
            } else {
                // Unoccupied craft retain the existing landing stabilization,
                // but must not look controlled by the spaceling's inputs.
                thrusters::suspend(&mut state.ships[index]);
            }
        }

        let collision_started = Instant::now();
        let debris_masses = DebrisMasses::before_damage(&state.debris);
        let price_started = Instant::now();
        let base_charges = contact_charges::price(state, surface_pilots);
        let mut contact_price_time = price_started.elapsed();
        update_ship_lasers(state, dt);
        state.laser_hits = resolve_laser_hits(state, surface_pilots);
        surface_sortie::match_rules::apply_lasers(state, surface_pilots);
        handle_ship_deaths_with_surface_pilots(state, surface_pilots);

        terrain::queue_cannon_hits(state);
        shots::settle(state, surface_pilots, shots, dt);
        surface_sortie::match_rules::apply_blasts(state, surface_pilots);
        let contacts = state
            .physics
            .contacts_with(|id| state.terrain.fragments.contains_key(&id));
        let port_intersections = state.physics.spaceport_contacts();
        let accepted_ports = if experimental {
            BTreeSet::new()
        } else {
            resolve_physics_spaceport_contacts(state, &port_intersections)
        };
        if let Some(pressure) = asteroid_pressure {
            // Capture incoming size before collision damage chips the asteroid.
            pressure.record_contacts(state, &contacts);
        }
        surface_sortie::match_rules::apply_contacts(state, surface_pilots, &contacts);
        resolve_physics_collisions(state, &contacts, &accepted_ports, &debris_masses);
        let wear_started = Instant::now();
        contact_charges::wear_asteroids(state);
        contact_charges::wear_tanks(state);
        for charge in base_charges {
            state
                .physics
                .bases
                .charge(charge.id, state.tick + 1, charge.source, charge.work);
        }
        contact_price_time += wear_started.elapsed();
        surface_sortie::solar::apply_damage(state, surface_pilots, dt);
        surface_sortie::match_rules::apply_heat(state, surface_pilots, dt);
        handle_ship_deaths_with_surface_pilots(state, surface_pilots);
        handle_rover_deaths(state);
        if let Some(forces) = surface_forces {
            forces.record_crew_support(state, surface_pilots);
        }
        state.destroy_unfinished_tanks();
        let outpost_wrecks = handle_tank_deaths(state, surface_pilots);
        state.finish_tank_shots();
        surface_sortie::combat::record_hits(state, surface_pilots);
        surface_sortie::impact::record_contacts(state, surface_pilots);

        // Count impact chips against the budget, but keep the ordinary
        // tank-before-chips insertion order for the next solver step.
        let tank_wreck_start = state.debris.len();
        spawn_debris_breakup_fragments(state);
        state.insert_outpost_tank_wreck(tank_wreck_start, outpost_wrecks);
        state.finish_base_damage(&mut lifecycle);
        let collision_time = collision_started.elapsed();
        remove_finished_debris(state);
        update_particles(state, dt);
        spawn_random_asteroid(state, dt);
        if !experimental && !state.terrain.fixture && !state.is_water_fixture() {
            update_game_over(state);
        }

        motion_diagnostics_time +=
            terrain::capture_motion(state, TerrainMotionStage::AfterCollisions);
        state.tick += 1;
        let accounted = lifecycle_time
            + gravity_time
            + collision_time
            + rapier.wall_time
            + motion_diagnostics_time;
        state.last_step_metrics = SpacewarsStepMetrics {
            motion_diagnostics_time,
            workload_time: (step_started.elapsed() + prepared_time).saturating_sub(accounted),
            lifecycle_time,
            guard_time,
            gravity_time,
            collision_time,
            physics_time: rapier.wall_time,
            contact_bind_time,
            contact_price_time,
            added: lifecycle.added,
            removed: lifecycle.removed,
            gravity,
            rapier,
        };
        StepResult::default()
    }
}

impl SpacewarsState {
    pub fn seat_side(&self, seat: usize) -> SideId {
        seat_side_in(&self.sides, seat)
    }

    pub fn same_side(&self, a: usize, b: usize) -> bool {
        self.seat_side(a) == self.seat_side(b)
    }

    pub fn allegiance_opposes_player(&self, allegiance: Allegiance, player: PlayerId) -> bool {
        allegiance.opposes_in(player, &self.sides)
    }

    pub fn allegiances_oppose(&self, a: Allegiance, b: Allegiance) -> bool {
        a.opposes_allegiance_in(b, &self.sides)
    }

    pub fn side_eliminated(&self, side: SideId) -> bool {
        let mut has_seat = false;
        for (seat, player) in self.players.iter().enumerate() {
            if self.seat_side(seat) == side {
                has_seat = true;
                if !player.eliminated {
                    return false;
                }
            }
        }
        has_seat
    }

    pub(crate) fn configure_seats(&mut self, seat_count: usize, sides: Vec<SideId>) {
        assert!((2..=MAX_SPACEWARS_SEATS).contains(&seat_count));
        assert_eq!(sides.len(), seat_count);
        let delta_time = self.config.delta_time();
        let default_health = self.config.players[0].health_percent;
        let default_view = self
            .player_view_heights
            .first()
            .copied()
            .unwrap_or(DEFAULT_PLAYER_VIEW_HEIGHT);
        while self.players.len() < seat_count {
            let seat = self.players.len();
            let color = default_seat_color(seat);
            let cfg = PlayerConfig::new(format!("Player {}", seat + 1), default_health, color);
            self.players.push(player_state(seat, &cfg));
            self.ships.push(ShipState::new(
                seat,
                Vec2::new(375.0, 450.0 + seat as f32 * 50.0),
                color,
                default_health,
                delta_time,
            ));
            self.player_view_heights.push(default_view);
        }
        self.players.truncate(seat_count);
        self.ships.truncate(seat_count);
        self.player_view_heights.truncate(seat_count);
        self.sides = sides;
        for seat in 0..seat_count {
            let color = seat_color_for_sides(seat, &self.sides);
            self.players[seat].color = color;
            self.ships[seat].color = color;
        }
    }

    pub fn has_teams(&self) -> bool {
        sides_have_teams(&self.sides)
    }

    pub fn seat_color(&self, seat: usize) -> Color {
        self.players
            .get(seat)
            .map(|p| p.color)
            .unwrap_or_else(|| default_seat_color(seat))
    }

    pub fn seat_side_color(&self, seat: usize) -> Color {
        side_color(self.seat_side(seat))
    }

    fn apply_action(&mut self, action: SpacewarsAction) {
        match action {
            SpacewarsAction::ZoomIn { player } => {
                self.zoom_player_in(player);
                return;
            }
            SpacewarsAction::ZoomOut { player } => {
                self.zoom_player_out(player);
                return;
            }
            _ => {}
        }

        let player = action.player();
        if self
            .players
            .get(player)
            .map(|player| player.eliminated)
            .unwrap_or(true)
        {
            return;
        }

        let Some(ship) = self.ships.get_mut(player) else {
            return;
        };

        match action {
            SpacewarsAction::SetWings { closed, .. } => ship.set_wings(closed),
            SpacewarsAction::SetThrust { amount, .. } => ship.set_thrust(amount),
            SpacewarsAction::SetBrake { amount, .. } => ship.set_brake(amount),
            SpacewarsAction::SetTurn { rate, .. } => ship.set_turn(rate),
            SpacewarsAction::SetLaser { on, .. } => ship.set_laser(on),
            SpacewarsAction::SetCannon { on, .. } => ship.set_cannon(on),
            SpacewarsAction::ZoomIn { .. } | SpacewarsAction::ZoomOut { .. } => unreachable!(),
        }
    }

    pub fn zoom_player_in(&mut self, player: usize) {
        self.adjust_player_zoom(player, -player_zoom_step(&self.config));
    }

    pub fn zoom_player_out(&mut self, player: usize) {
        self.adjust_player_zoom(player, player_zoom_step(&self.config));
    }

    fn adjust_player_zoom(&mut self, player: usize, delta: f32) {
        let max_height = self.config.universe_hypot() as f32;
        if let Some(height) = self.player_view_heights.get_mut(player) {
            *height = normalize_player_view_height(*height + delta, max_height);
        }
    }
}

impl SpacewarsScenario {
    pub fn init_benchmark(seed: u64) -> SpacewarsState {
        let mut config = SpacewarsConfig::default();
        config.asteroid_probability_per_sec = 100.0;
        config.players[0].health_percent = 500;
        config.players[1].health_percent = 500;

        let mut state = Self::init(config, seed);
        prepare_benchmark_state(&mut state);
        state
    }

    pub fn benchmark_actions(state: &SpacewarsState) -> Vec<Action> {
        let mut encoder = ShipIntentEncoder::default();
        let mut actions = Vec::new();
        for player in 0..SPACEWARS_PLAYER_COUNT {
            actions.extend(encoder.encode(player, Self::benchmark_intent(state, player)));
        }
        actions
    }

    pub fn benchmark_intent(state: &SpacewarsState, player: usize) -> ShipIntent {
        let turn = if (state.tick / 90) % 2 == 0 {
            if player == 0 { 1.0 } else { -1.0 }
        } else if player == 0 {
            -1.0
        } else {
            1.0
        };
        ShipIntent {
            turn,
            thrust: 1.0,
            laser: true,
            cannon: true,
            ..ShipIntent::default()
        }
    }

    pub fn benchmark_counts(state: &SpacewarsState) -> SpacewarsBenchmarkCounts {
        let rapier = state.last_step_metrics.rapier;
        state.debris.iter().fold(
            SpacewarsBenchmarkCounts {
                particles: state.particles.len(),
                active_bodies: rapier.active_bodies,
                sleeping_bodies: rapier.sleeping_bodies,
                candidate_pairs: rapier.candidate_pairs,
                contact_pairs: rapier.contact_pairs,
                contacts: rapier.contacts,
                ..SpacewarsBenchmarkCounts::default()
            },
            |mut counts, debris| {
                match debris.kind {
                    DebrisKind::Asteroid => counts.asteroids += 1,
                    DebrisKind::Fragment => counts.fragments += 1,
                    DebrisKind::Shell => counts.shells += 1,
                }
                counts
            },
        )
    }

    pub fn observe_rover(state: &SpacewarsState, rover_id: u64) -> Option<RoverObservation> {
        let rover = state.rovers.iter().find(|rover| rover.id == rover_id)?;
        let planet = state.planets.get(rover.planet)?;
        let snapshot = state.physics.rover_snapshot(rover)?;
        let radial = (snapshot.chassis.position - planet.position).normalized();
        let tangent = radial.rotate_radians(core::f32::consts::FRAC_PI_2);
        let surface_velocity = planet_surface_velocity(planet, snapshot.chassis.position);
        Some(RoverObservation {
            id: rover.id,
            planet: rover.planet,
            owner_id: rover.owner_id,
            chassis_position: snapshot.chassis.position,
            surface_relative_speed: (snapshot.chassis.linear_velocity - surface_velocity)
                .dot(tangent),
            grounded_wheels: u8::try_from(snapshot.grounded_wheel_count()).unwrap_or(u8::MAX),
            suspension_lengths: snapshot.suspension_lengths,
            life: rover.life,
            life_max: rover.life_max,
        })
    }

    /// Build the stable, versioned controller view for one ship.
    ///
    /// This is intentionally a projection rather than a reference to
    /// [`SpacewarsState`]. Brains can inspect only declared sensor data and
    /// cannot mutate authoritative scenario state.
    pub fn observe_ship(
        state: &SpacewarsState,
        actor: PlayerId,
        sensor_profile: ShipSensorProfile,
    ) -> Option<ShipObservationV1> {
        let ship = state.ships.get(actor.index())?;
        let player = state.players.get(actor.index())?;
        let frame = ShipObservationFrame::new(ship);
        let docked_planet = state
            .spaceport_contacts
            .iter()
            .find(|contact| contact.ship == actor.index())
            .and_then(|contact| PlanetId::from_index(contact.planet));

        let own_ship = OwnShipObservationV1 {
            id: actor,
            local_velocity: frame.vector(ship.velocity),
            angular_velocity: ship.omega,
            collision_radius: ship_low_bounds(&ship_triangles(ship)).radius,
            form: ship.form,
            life_fraction: normalized_life_fraction(ship.life, ship.life_max),
            eliminated: player.eliminated,
            wings_closed: ship.wings_closed,
            laser_available: !player.eliminated && ship.form == ShipForm::Ship,
            cannon_ready: !player.eliminated
                && ship.form == ShipForm::Ship
                && ship.cannon_cooldown_remaining <= 0.0,
            docked_planet,
        };

        let opponent = state
            .ships
            .iter()
            .enumerate()
            .filter(|&(idx, _)| !state.same_side(actor.index(), idx))
            .filter_map(|(idx, contact)| {
                let contact_player = state.players.get(idx)?;
                let opponent_id = PlayerId::from_index(idx)?;
                let dist_sq = (contact.position - ship.position).length_squared();
                Some((dist_sq, idx, opponent_id, contact, contact_player))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map(
                |(_, _, opponent_id, contact, contact_player)| ShipContactObservationV1 {
                    id: opponent_id,
                    local_position: frame.position(contact.position),
                    local_velocity: frame.vector(contact.velocity - ship.velocity),
                    local_forward: frame.vector(contact.direction),
                    angular_velocity: contact.omega,
                    collision_radius: ship_low_bounds(&ship_triangles(contact)).radius,
                    form: contact.form,
                    life_fraction: normalized_life_fraction(contact.life, contact.life_max),
                    eliminated: contact_player.eliminated,
                },
            );

        let sun = state.sun.map(|sun| CelestialBodyObservationV1 {
            local_position: frame.position(sun.position),
            local_velocity: frame.vector(-ship.velocity),
            radius: sun.radius,
        });

        let planets = state
            .planets
            .iter()
            .enumerate()
            .map(|(index, planet)| {
                let id = PlanetId(index as u32);
                let center_velocity = planet_surface_velocity(planet, planet.position);
                let spaceport_position = spaceport_docking_anchor(planet);
                let spaceport_velocity = planet_surface_velocity(planet, spaceport_position);
                PlanetObservationV1 {
                    id,
                    local_position: frame.position(planet.position),
                    local_velocity: frame.vector(center_velocity - ship.velocity),
                    radius: planet.radius,
                    owner: planet.owner_id.and_then(PlayerId::from_index),
                    capturing_player: planet.capturing_player_id.and_then(PlayerId::from_index),
                    capture_progress: capture_progress(planet),
                    local_spaceport_position: frame.position(spaceport_position),
                    local_spaceport_velocity: frame.vector(spaceport_velocity - ship.velocity),
                }
            })
            .collect();

        let hazard_range_squared = SHIP_SENSOR_HAZARD_RANGE * SHIP_SENSOR_HAZARD_RANGE;
        let mut nearest_hazards = BinaryHeap::with_capacity(SHIP_SENSOR_MAX_HAZARDS + 1);
        for debris in state
            .debris
            .iter()
            .filter(|debris| !debris.dead && debris.physics_id != 0)
        {
            let Some(id) = DebrisId::from_value(debris.physics_id) else {
                continue;
            };
            let local_position = frame.position(debris.position);
            let distance_squared = local_position.length_squared();
            if distance_squared > hazard_range_squared {
                continue;
            }
            nearest_hazards.push(RankedHazardObservation {
                distance_squared,
                observation: HazardObservationV1 {
                    id,
                    kind: debris.kind,
                    owner: debris.owner_id.and_then(PlayerId::from_index),
                    local_position,
                    local_velocity: frame.vector(debris.velocity - ship.velocity),
                    radius: debris.radius,
                },
            });
            if nearest_hazards.len() > SHIP_SENSOR_MAX_HAZARDS {
                nearest_hazards.pop();
            }
        }
        let mut hazards = nearest_hazards
            .into_iter()
            .map(|ranked| ranked.observation)
            .collect::<Vec<_>>();
        hazards.sort_by(|a, b| {
            a.local_position
                .length_squared()
                .total_cmp(&b.local_position.length_squared())
                .then_with(|| a.id.cmp(&b.id))
        });

        let universe_radius = state.config.universe_radius as f32;
        Some(ShipObservationV1 {
            tick: state.tick,
            delta_seconds: state.config.delta_time(),
            actor,
            sensor_profile,
            own_ship,
            opponent,
            universe: UniverseObservationV1 {
                local_center: frame.position(Vec2::splat(universe_radius)),
                radius: universe_radius,
            },
            sun,
            planets,
            hazards,
        })
    }

    pub fn render_player_frames(state: &SpacewarsState) -> Vec<RenderFrame> {
        (0..state.ships.len())
            .map(|player| {
                render_state_with_camera(
                    state,
                    player_camera(state, player),
                    RenderOptions::player(),
                )
            })
            .collect()
    }

    pub fn render_raster_local_play_frames(
        state: &SpacewarsState,
        player_view_aspect_ratio: f32,
    ) -> Vec<RenderFrame> {
        let mut frames = (0..state.ships.len())
            .map(|player| {
                render_state_with_camera(
                    state,
                    player_camera(state, player),
                    RenderOptions::raster_player(),
                )
            })
            .collect::<Vec<_>>();
        for player in 0..state.ships.len() {
            frames.push(render_raster_overview_state(
                state,
                player,
                player_view_aspect_ratio,
            ));
        }
        frames
    }

    pub fn render_local_play_frames(
        state: &SpacewarsState,
        player_view_aspect_ratio: f32,
    ) -> Vec<RenderFrame> {
        let mut frames = Self::render_player_frames(state);
        for player in 0..state.ships.len() {
            frames.push(render_overview_state(
                state,
                player,
                player_view_aspect_ratio,
            ));
        }
        frames
    }
}

fn prepare_benchmark_state(state: &mut SpacewarsState) {
    let radius = state.config.universe_radius as f32;
    let center = universe_center(radius);
    position_benchmark_ships(state, center);
    seed_benchmark_debris(state, center, radius);
    seed_benchmark_particles(state, center, radius);
}

fn position_benchmark_ships(state: &mut SpacewarsState, center: Vec2) {
    let positions = [
        center + Vec2::new(-190.0, -45.0),
        center + Vec2::new(190.0, 45.0),
    ];

    for (ship, position) in state.ships.iter_mut().zip(positions) {
        ship.form = ShipForm::Ship;
        ship.position = position;
        ship.velocity = Vec2::ZERO;
        ship.rotation_radians = rotation_for_direction(center - position);
        ship.direction = direction_from_rotation(ship.rotation_radians);
        ship.omega = 0.0;
        ship.laser_firing = false;
        ship.cannon_firing = false;
        ship.laser_beam = None;
        ship.exhaust_trails.clear();
        ship.life = ship.life_max;
        ship.dead = false;
        ship.fragmented = false;
        ship.death_impulse = Vec2::ZERO;
    }
}

fn seed_benchmark_debris(state: &mut SpacewarsState, center: Vec2, universe_radius: f32) {
    state.debris.clear();
    let mut rng = seeded_rng(state.seed ^ BENCHMARK_RNG_SALT);
    let min_ring = universe_radius * 0.08;
    let max_ring = universe_radius * 0.55;

    for index in 0..BENCHMARK_ASTEROIDS {
        let base_angle = core::f32::consts::TAU * index as f32 / BENCHMARK_ASTEROIDS as f32;
        let angle = base_angle + random_range_f32(&mut rng, -0.06, 0.06);
        let distance = random_range_f32(&mut rng, min_ring, max_ring);
        let position = center + Vec2::from_radians(angle) * distance;
        let inward = (center - position).normalized();
        let tangent = inward.rotate_radians(core::f32::consts::FRAC_PI_2);
        let velocity = inward * random_range_f32(&mut rng, 35.0, 140.0)
            + tangent * random_range_f32(&mut rng, -110.0, 110.0);
        let radius = random_range_f32(&mut rng, 3.0, 9.0);
        let color = Color::DIM_GREY.random_variation(0.24, &mut rng);
        let mut asteroid = DebrisState::new(
            DebrisKind::Asteroid,
            position,
            velocity,
            radius,
            ASTEROID_DAMAGE_SCALAR,
            color,
        );
        asteroid.omega = random_range_f32(&mut rng, -ASTEROID_MAX_OMEGA, ASTEROID_MAX_OMEGA);
        asteroid.spawn_tick = state.tick;
        state.debris.push(asteroid);
    }
}

fn seed_benchmark_particles(state: &mut SpacewarsState, center: Vec2, universe_radius: f32) {
    state.particles.clear();
    let mut rng = seeded_rng(state.seed ^ BENCHMARK_RNG_SALT.rotate_left(17));
    let max_distance = universe_radius * 0.62;

    for _ in 0..BENCHMARK_PARTICLES {
        let angle = random_unit_f32(&mut rng) * core::f32::consts::TAU;
        let distance = random_unit_f32(&mut rng).sqrt() * max_distance;
        let position = center + Vec2::from_radians(angle) * distance;
        let rotation = random_unit_f32(&mut rng) * core::f32::consts::TAU;
        let size = random_range_f32(&mut rng, 0.8, 2.6);
        let points = core::array::from_fn(|index| {
            position
                + Vec2::from_radians(
                    rotation + core::f32::consts::TAU * index as f32 / STARFIELD_POINTS as f32,
                ) * size
        });
        let outward = (position - center).normalized();
        let velocity = outward * random_range_f32(&mut rng, 5.0, 55.0)
            + outward.rotate_radians(core::f32::consts::FRAC_PI_2)
                * random_range_f32(&mut rng, -45.0, 45.0);
        let color = Color::scale_255(220.0, 145.0, 205.0).random_variation(0.2, &mut rng);
        state
            .particles
            .push(ParticleState::new(points, velocity, color));
    }
}

fn rotation_for_direction(direction: Vec2) -> f32 {
    direction.y.atan2(direction.x) - core::f32::consts::FRAC_PI_2
}

pub fn render_ship_bounds_debug_frame(ship: &ShipState, mode: BoundsDrawMode) -> RenderFrame {
    let triangles = ship_triangles(ship);
    let low = ship_low_bounds(&triangles);
    let mut frame = RenderFrame::new(Camera2::new(
        render_point(low.center),
        (low.radius * 2.4).max(30.0),
    ));

    render_ship(&mut frame, ship);
    render_ship_bounds(&mut frame, low, &ship_high_bounds(&triangles), mode);
    frame
}

fn build_world(config: &SpacewarsConfig, seed: u64) -> (Option<SunState>, Vec<PlanetState>) {
    if !config.use_planets {
        return (None, Vec::new());
    }

    let universe_radius = config.universe_radius as f32;
    let sun = SunState {
        position: Vec2::new(universe_radius, universe_radius),
        radius: SUN_RADIUS,
        mass: body_mass(SUN_RADIUS),
        color: Color::YELLOW,
    };
    let mut planets = Vec::new();
    let mut rng = seeded_rng(seed);
    let mut planet_min_orbit = SUN_RADIUS + 20.0;

    while planet_min_orbit < universe_radius && planets.len() < MAX_PLANETS {
        let radius = random_range_f32(&mut rng, MIN_PLANET_RADIUS, MAX_PLANET_RADIUS);
        let spacing = random_range_f32(&mut rng, MIN_PLANET_SPACING, MAX_PLANET_SPACING);
        let orbit_angle = random_range_f32(&mut rng, 0.0, core::f32::consts::TAU);
        let orbit_radius = planet_min_orbit + radius + spacing;

        if orbit_radius + radius >= universe_radius {
            break;
        }

        let max_speed = core::f32::consts::TAU / orbit_radius * PLANET_ORBIT_PERIOD_SCALAR;
        let orbit_omega = random_range_f32(&mut rng, -max_speed, max_speed);
        let wrapper_omega = random_range_f32(
            &mut rng,
            -core::f32::consts::FRAC_PI_6,
            core::f32::consts::FRAC_PI_6,
        );
        let position = sun.position + Vec2::from_radians(orbit_angle) * orbit_radius;

        planets.push(PlanetState {
            position,
            radius,
            mass: body_mass(radius),
            color: random_color(&mut rng),
            owner_id: None,
            capturing_player_id: None,
            previous_docked_ship: None,
            dock_contest_time: 0.0,
            taking_ownership_time: 0.0,
            building_new_ship_time: 0.0,
            orbit_radius,
            orbit_angle,
            orbit_omega,
            wrapper_angle: 0.0,
            wrapper_omega,
        });

        planet_min_orbit += radius * 2.0 + spacing;
    }

    (Some(sun), planets)
}

fn build_starfield(config: &SpacewarsConfig, seed: u64) -> Option<StarFieldState> {
    if !config.use_starfield {
        return None;
    }

    let radius = config.universe_radius as f32;
    let center = universe_center(radius);
    let total_area = core::f32::consts::PI * radius * radius;
    let mut area_filled = 0.0;
    let mut rng = seeded_rng(seed ^ STARFIELD_RNG_SALT);
    let base_color = Color::scale_255(
        220.0 + random_unit_f32(&mut rng) * 35.0,
        225.0 + random_unit_f32(&mut rng) * 30.0,
        235.0 + random_unit_f32(&mut rng) * 20.0,
    )
    .with_intensity(random_unit_f32(&mut rng) * 0.25 + 0.75);
    let mut stars = Vec::new();

    while area_filled / total_area < STARFIELD_DENSITY && stars.len() < STARFIELD_MAX_STARS {
        let size = random_unit_f32(&mut rng).powf(3.0) * 0.5 + 1.2;
        let angle = random_unit_f32(&mut rng) * core::f32::consts::TAU;
        let distance = random_unit_f32(&mut rng) * (radius - size).max(0.0);
        let position = center + Vec2::from_radians(angle) * distance;
        let rotation = random_unit_f32(&mut rng) * core::f32::consts::PI;
        let points = core::array::from_fn(|index| {
            position
                + Vec2::from_radians(
                    rotation + core::f32::consts::TAU / STARFIELD_POINTS as f32 * index as f32,
                ) * size
        });

        stars.push(StarState { points });
        area_filled += core::f32::consts::TAU * size;
    }

    Some(StarFieldState {
        stars,
        base_color,
        color_theta: 1.0,
    })
}

fn random_color(rng: &mut SpacewarsRng) -> Color {
    Color::rgb(
        random_unit_f32(rng),
        random_unit_f32(rng),
        random_unit_f32(rng),
    )
}

/// Natural debris by radius in world units, in four size classes against a
/// hull five units wide and eight long: grit well under the hull, pebbles up
/// to a third of it, rocks about its size and boulders beyond it. Most of what
/// flies by is grit; a rock is occasional and a boulder rare.
const DEBRIS_GRIT_RADIUS: (f32, f32) = (0.5, 1.25);
const DEBRIS_PEBBLE_RADIUS: (f32, f32) = (1.25, 2.5);
const DEBRIS_ROCK_RADIUS: (f32, f32) = (2.5, 4.0);
const DEBRIS_BOULDER_RADIUS: (f32, f32) = (4.0, 6.0);

/// The shares of the size classes a debris source draws from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct DebrisScale {
    /// Cumulative shares of grit, pebbles and rocks; boulders take the rest.
    shares: [f32; 3],
}

impl DebrisScale {
    /// Grit and pebbles alone, nine to one.
    pub(crate) const LIGHT: Self = Self {
        shares: [0.9, 1.0, 1.0],
    };
    /// What space fields on its own: three in four grit, one in six a pebble,
    /// one in sixteen a rock and one in fifty a boulder.
    pub(crate) const NATURAL: Self = Self {
        shares: [0.75, 0.92, 0.98],
    };
    /// A stress setting with a rock or a boulder in every third arrival.
    pub(crate) const HEAVY: Self = Self {
        shares: [0.35, 0.65, 0.88],
    };

    pub(crate) fn radius(self, rng: &mut SpacewarsRng) -> f32 {
        let class = random_unit_f32(rng);
        let (low, high) = if class < self.shares[0] {
            DEBRIS_GRIT_RADIUS
        } else if class < self.shares[1] {
            DEBRIS_PEBBLE_RADIUS
        } else if class < self.shares[2] {
            DEBRIS_ROCK_RADIUS
        } else {
            DEBRIS_BOULDER_RADIUS
        };
        random_range_f32(rng, low, high)
    }
}

fn spawn_random_asteroid(state: &mut SpacewarsState, dt: f32) {
    if asteroid_count(state) >= MAX_ASTEROIDS {
        return;
    }

    let mut rng = asteroid_rng_for_tick(state.seed, state.tick);
    if state.config.asteroid_probability_per_sec * dt <= random_unit_f32(&mut rng) {
        return;
    }

    let universe_radius = state.config.universe_radius as f32;
    let center = universe_center(universe_radius);
    let spawn_angle = random_unit_f32(&mut rng) * core::f32::consts::TAU;
    let position =
        center + Vec2::from_radians(spawn_angle) * (universe_radius * ASTEROID_SPAWN_RADIUS_FACTOR);

    let radius = DebrisScale::NATURAL.radius(&mut rng);

    let aim = (center - position)
        .normalized()
        .rotate_radians(random_range_f32(
            &mut rng,
            -ASTEROID_MAX_AIM_ANGLE,
            ASTEROID_MAX_AIM_ANGLE,
        ));
    let velocity = aim * (ASTEROID_MAX_SPEED * random_unit_f32(&mut rng));
    let color = Color::DIM_GREY.random_variation(0.2, &mut rng);
    let mut asteroid = DebrisState::new(
        DebrisKind::Asteroid,
        position,
        velocity,
        radius,
        ASTEROID_DAMAGE_SCALAR,
        color,
    );
    asteroid.omega = random_unit_f32(&mut rng) * ASTEROID_MAX_OMEGA;
    asteroid.spawn_tick = state.tick;
    state.debris.push(asteroid);
}

fn spawn_cannon_shells(state: &mut SpacewarsState, dt: f32) -> Vec<DebrisState> {
    state
        .ships
        .iter_mut()
        .filter_map(|ship| {
            if state.terrain.siege {
                ship.update_cannon_with_recoil(
                    dt,
                    state.tick,
                    surface_sortie::combat::CANNON_RECOIL,
                )
            } else {
                ship.update_cannon(dt, state.tick)
            }
        })
        .collect()
}

fn update_ship_lasers(state: &mut SpacewarsState, dt: f32) {
    // The cutter has a separate, finite capacitor and traces the final pose.
    if state.terrain.fracture.is_some() {
        return;
    }
    for ship in &mut state.ships {
        // Energy-equipped ships can use the laser between actual launches,
        // including when a human holds both buttons through an empty rack.
        let cannon_suppresses = ship
            .armament
            .as_ref()
            .map_or(ship.cannon_firing, |a| a.fired_this_step);
        if cannon_suppresses {
            ship.laser_beam = None;
            continue;
        }

        ship.update_laser(dt);
    }
}

/// Each shining laser's hit, whose damage is the health its beam charged the
/// body it ended on (#330).
fn resolve_laser_hits(
    state: &mut SpacewarsState,
    pilots: &[surface_sortie::SurfacePilot],
) -> Vec<LaserHit> {
    let traces = lasers::fire(state, pilots);
    let mut hits = Vec::new();

    for (shooter, beam, trace, damage) in traces {
        if let Some(current) = &mut state.ships[shooter].laser_beam {
            current.tail = trace.point;
        }
        let target = match trace.target {
            Some(MechanicalEntity::Body(body)) => LaserTarget::Body(body),
            Some(MechanicalEntity::TerrainFragment(id)) => LaserTarget::TerrainFragment(id),
            Some(MechanicalEntity::Ship(ship)) => LaserTarget::Ship(ship),
            Some(MechanicalEntity::Spaceling(player)) => LaserTarget::Spaceling(player),
            Some(MechanicalEntity::Rover(id)) => {
                if !state.rovers.iter().any(|rover| rover.id == id) {
                    continue;
                }
                LaserTarget::Rover(id)
            }
            Some(MechanicalEntity::Tank(entity)) => {
                let Some(id) = state.physics.tanks.by_entity(entity) else {
                    continue;
                };
                LaserTarget::Tank(id)
            }
            Some(MechanicalEntity::Debris(id)) => {
                let Some(debris) = state
                    .debris
                    .iter()
                    .position(|debris| debris.physics_id == id)
                else {
                    continue;
                };
                LaserTarget::Debris(debris)
            }
            Some(MechanicalEntity::Base(key)) => {
                LaserTarget::Base(bases::BaseId::of_entity(key).expect("base entity"))
            }
            Some(MechanicalEntity::World) | None => continue,
        };
        let hit = LaserHit {
            shooter,
            target,
            point: trace.point,
            damage,
        };
        if matches!(target, LaserTarget::Ship(ship) if ship == shooter) {
            continue;
        }

        // Sparks keep the old laser's size, whatever the beam charged.
        spawn_laser_hit_particles(state, beam.direction, hit, laser_spark_strength(beam));
        apply_laser_hit(state, hit);
        hits.push(hit);
    }

    hits
}

fn apply_laser_hit(state: &mut SpacewarsState, hit: LaserHit) {
    match hit.target {
        LaserTarget::Ship(ship) => {
            let impulse = state.ships[hit.shooter].direction * hit.damage;
            state.ships[ship].translate_life_with_impulse(-hit.damage, impulse);
        }
        LaserTarget::Rover(id) => {
            if let Some(rover) = state.rovers.iter_mut().find(|rover| rover.id == id) {
                rover.apply_damage(hit.damage);
            }
        }
        LaserTarget::Tank(id) => {
            let shooter = state.ships[hit.shooter].owner_id;
            let damage = tanks::TankDamage {
                tick: state.tick + 1,
                cause: tanks::TankDamageCause::Laser,
                amount: hit.damage,
                source: PlayerId::from_index(shooter).map(Allegiance::Player),
            };
            state.physics.tanks.damage(id, damage);
        }
        LaserTarget::Debris(debris) => {
            let impact_direction = hit.point - state.debris[debris].position;
            damage_debris(state, debris, hit.damage, impact_direction, 0x1A5E_0000);
        }
        // The material delivery already charged the exact work to the base.
        LaserTarget::Base(_)
        | LaserTarget::Body(_)
        | LaserTarget::TerrainFragment(_)
        | LaserTarget::Spaceling(_) => {}
    }
}

fn spawn_laser_hit_particles(
    state: &mut SpacewarsState,
    direction: Vec2,
    hit: LaserHit,
    strength: f32,
) {
    let Some((center, color, scale)) = impact_target_data(state, hit.target) else {
        return;
    };
    spawn_impact_particles(
        state,
        direction,
        center,
        hit.point,
        color,
        strength,
        scale,
        laser_target_salt(hit.target),
    );
}

fn impact_target_data(state: &SpacewarsState, target: LaserTarget) -> Option<(Vec2, Color, f32)> {
    match target {
        LaserTarget::Spaceling(player) => state
            .physics
            .world
            .motion(physics::primary_body(surface_sortie::pilot_physics_id(
                PlayerId::from_index(player)?,
            )))
            .map(|m| (m.position, state.players[player].color, 1.0)),
        LaserTarget::TerrainFragment(id) => state
            .physics
            .world
            .motion(physics::primary_body(engine_rapier::world::PhysicsId::new(
                id,
            )))
            .map(|m| (m.position, Color::rgb(0.3, 0.4, 0.45), 1.0)),
        LaserTarget::Ship(ship) => state
            .ships
            .get(ship)
            .map(|ship| (ship.position, ship.color, 10.0)),
        LaserTarget::Rover(id) => {
            let rover = state.rovers.iter().find(|rover| rover.id == id)?;
            let position = state.physics.rover_snapshot(rover)?.chassis.position;
            let color = state.players.get(rover.owner_id)?.color;
            Some((position, color, 8.0))
        }
        LaserTarget::Tank(id) => {
            let (position, allegiance) = state.physics.tanks.chassis(&state.physics.world, id)?;
            Some((position, tank_color(state, allegiance), 8.0))
        }
        LaserTarget::Base(id) => Some((
            state.physics.world.motion(id.body())?.position,
            Color::WHITE,
            8.0,
        )),
        LaserTarget::Debris(debris) => state
            .debris
            .get(debris)
            .map(|debris| (debris.position, debris.color, 10.0)),
        LaserTarget::Body(body) => {
            body_impact_data(state, body).map(|(position, color)| (position, color, 1.0))
        }
    }
}

fn body_impact_data(state: &SpacewarsState, body: BodyId) -> Option<(Vec2, Color)> {
    match body {
        BodyId::Sun => state.sun.map(|sun| (sun.position, sun.color)),
        BodyId::Planet(index) => state
            .planets
            .get(index)
            .map(|planet| (planet.position, planet.color)),
    }
}

fn laser_target_salt(target: LaserTarget) -> u64 {
    match target {
        LaserTarget::Ship(ship) => 0x5100_0000 ^ ship as u64,
        LaserTarget::Spaceling(player) => 0x5ACE_0000 ^ player as u64,
        LaserTarget::Rover(id) => 0x707E_0000 ^ id,
        LaserTarget::Tank(id) => 0x7A4C_0000 ^ id.entity(),
        LaserTarget::Base(id) => 0xBA5E_0000 ^ id.serial(),
        LaserTarget::Debris(debris) => 0xDEB0_0000 ^ debris as u64,
        LaserTarget::TerrainFragment(id) => 0x7E00_0000 ^ id,
        LaserTarget::Body(BodyId::Sun) => 0x5A00_0000,
        LaserTarget::Body(BodyId::Planet(index)) => 0xB0D0_0000 ^ index as u64,
    }
}

fn spawn_impact_particles(
    state: &mut SpacewarsState,
    flack_dir: Vec2,
    entity_center: Vec2,
    intercept: Vec2,
    color: Color,
    damage: f32,
    scale: f32,
    salt: u64,
) {
    let flack_count = damage * scale;
    if flack_count <= 0.0 || state.particles.len() as f32 + flack_count > MAX_PARTICLES as f32 {
        return;
    }

    let normal = intercept - entity_center;
    let laser_theta = flack_dir.y.atan2(flack_dir.x);
    let normal_theta = normal.y.atan2(normal.x);
    let flack_theta = core::f32::consts::PI + laser_theta - (laser_theta - normal_theta) * 2.0;
    let triangle = [
        intercept + Vec2::from_radians(flack_theta),
        intercept + Vec2::from_radians(flack_theta + 1.0),
        intercept + Vec2::from_radians(flack_theta - 1.0),
    ];
    let mut rng = particle_rng_for_spawn(state, salt ^ damage.to_bits() as u64);

    for _ in 0..flack_count.ceil() as usize {
        if state.particles.len() >= MAX_PARTICLES {
            break;
        }

        let rand_angle =
            random_unit_f32(&mut rng) * random_unit_f32(&mut rng) * PARTICLE_IMPACT_RANDOM_ANGLE;
        let velocity = Vec2::from_radians(flack_theta + rand_angle)
            * (damage * random_unit_f32(&mut rng) * PARTICLE_IMPACT_SPEED_SCALE);
        state
            .particles
            .push(ParticleState::new(triangle, velocity, color));
    }
}

fn damage_debris(
    state: &mut SpacewarsState,
    debris_index: usize,
    amount: f32,
    impact_direction: Vec2,
    salt: u64,
) {
    let Some(debris) = state.debris.get_mut(debris_index) else {
        return;
    };
    let chips = debris.apply_damage(amount);
    let source = *debris;
    spawn_asteroid_chip_fragments(state, debris_index, source, chips, impact_direction, salt);
}

fn spawn_asteroid_chip_fragments(
    state: &mut SpacewarsState,
    debris_index: usize,
    source: DebrisState,
    chips: u8,
    impact_direction: Vec2,
    salt: u64,
) {
    if chips == 0 || source.kind != DebrisKind::Asteroid || source.dead {
        return;
    }

    let fragments = asteroid_chip_fragments(
        &source,
        chips,
        impact_direction,
        state.seed,
        state.tick,
        debris_index,
        salt,
    );
    state.debris.extend(fragments);
}

fn asteroid_chip_fragments(
    source: &DebrisState,
    chips: u8,
    impact_direction: Vec2,
    seed: u64,
    tick: u64,
    debris_index: usize,
    salt: u64,
) -> Vec<DebrisState> {
    let mut rng = breakup_rng_for_event(
        seed,
        tick,
        0xA57E_C111 ^ debris_index as u64 ^ ((source.chip_count as u64) << 24) ^ salt,
    );
    let base_direction = if impact_direction.length_squared() <= REALLY_SMALL {
        Vec2::from_radians(random_unit_f32(&mut rng) * core::f32::consts::TAU)
    } else {
        impact_direction.normalized()
    };
    let first_stage = source.chip_count.saturating_sub(chips) + 1;
    let mut fragments = Vec::with_capacity(chips as usize);

    for offset in 0..chips {
        let stage = first_stage + offset;
        let angle = random_range_f32(
            &mut rng,
            -ASTEROID_CHIP_ANGLE_VARIANCE,
            ASTEROID_CHIP_ANGLE_VARIANCE,
        ) + offset as f32 * ASTEROID_CHIP_ANGLE_VARIANCE;
        let outward = base_direction.rotate_radians(angle).normalized();
        let tangent = outward.rotate_radians(core::f32::consts::FRAC_PI_2);
        let pre_chip_factor = 1.0 - (stage.saturating_sub(1) as f32 * ASTEROID_CHIP_RADIUS_STEP);
        let radius = (source.base_radius * pre_chip_factor).max(1.0);
        let depth = (source.base_radius * ASTEROID_CHIP_RADIUS_STEP * 1.4)
            .max(0.75)
            .min(radius * 0.45);
        let half_width = (radius * 0.2).max(0.6);
        let inner_radius = (radius - depth).max(radius * 0.35);
        let points = [
            outward * radius,
            outward * inner_radius + tangent * half_width,
            outward * inner_radius - tangent * half_width,
        ];
        let center = polygon_center(&points);
        let local_shape = points.map(|point| point - center);
        let velocity = source.velocity
            + outward * random_range_f32(&mut rng, ASTEROID_CHIP_SPEED * 0.7, ASTEROID_CHIP_SPEED)
            + tangent
                * random_range_f32(
                    &mut rng,
                    -ASTEROID_CHIP_SPEED * 0.2,
                    ASTEROID_CHIP_SPEED * 0.2,
                );
        let omega = random_range_f32(&mut rng, -ASTEROID_CHIP_OMEGA, ASTEROID_CHIP_OMEGA);
        let color = source.color.random_variation(0.12, &mut rng);

        let mut fragment = DebrisState::new_fragment(
            source.position + center,
            local_shape,
            velocity,
            omega,
            color,
        );
        fragment.spawn_tick = tick;
        // A chip weighs what its asteroid lost in shrinking as it shed it. Its
        // size alone would give it the mass of a whole body its size.
        let chip_mass = match source.inertial_mass {
            Some(mass) => mass * ASTEROID_CHIP_RADIUS_STEP,
            None => debris_mass(source.base_radius * ASTEROID_CHIP_RADIUS_STEP),
        };
        fragment.inertial_mass = Some(chip_mass);
        fragments.push(fragment);
    }

    fragments
}

/// How hard a hit by `beam` sparks, falling off with the beam's length as the
/// old laser's damage did.
fn laser_spark_strength(beam: LaserBeamState) -> f32 {
    LASER_SPARK_STRENGTH / beam.length().max(REALLY_SMALL)
}

fn asteroid_count(state: &SpacewarsState) -> usize {
    state
        .debris
        .iter()
        .filter(|debris| debris.kind == DebrisKind::Asteroid)
        .count()
}

fn asteroid_rng_for_tick(seed: u64, tick: u64) -> SpacewarsRng {
    seeded_rng(seed ^ ASTEROID_RNG_SALT ^ tick.wrapping_mul(0x9E37_79B9_7F4A_7C15))
}

fn exhaust_rng_for_tick(seed: u64, tick: u64, owner_id: usize) -> SpacewarsRng {
    seeded_rng(
        seed ^ EXHAUST_RNG_SALT
            ^ tick.wrapping_mul(0xD1B5_4A32_D192_ED03)
            ^ (owner_id as u64).wrapping_mul(0x94D0_49BB_1331_11EB),
    )
}

fn particle_rng_for_spawn(state: &SpacewarsState, salt: u64) -> SpacewarsRng {
    seeded_rng(
        state.seed
            ^ PARTICLE_RNG_SALT
            ^ state.tick.wrapping_mul(0xB5AD_4ECEDA1CE2A9)
            ^ (state.particles.len() as u64).wrapping_mul(0x94D0_49BB_1331_11EB)
            ^ salt,
    )
}

fn breakup_rng_for_event(seed: u64, tick: u64, salt: u64) -> SpacewarsRng {
    seeded_rng(seed ^ BREAKUP_RNG_SALT ^ tick.wrapping_mul(0xA24B_AED4_963E_E407) ^ salt)
}

fn remove_finished_debris(state: &mut SpacewarsState) {
    let universe = universe_bounds(state.config.universe_radius as f32);
    state
        .debris
        .retain(|debris| !debris.dead && debris_bounds(debris).intersects_circle(universe));
}

fn universe_bounds(radius: f32) -> Circle {
    Circle::new(universe_center(radius), radius)
}

fn universe_center(radius: f32) -> Vec2 {
    Vec2::new(radius, radius)
}

fn body_mass(radius: f32) -> f32 {
    core::f32::consts::PI * radius * radius * PLANET_MASS_DENSITY
}

/// How far above a planet's bounds [`surface_mass`] sets its pull: a pilot's
/// height.
const SURFACE_PULL_HEIGHT: f32 = 0.9;

/// The mass of a planet of `radius` that pulls
/// [`engine_rapier::SURFACE_GRAVITY`] [`SURFACE_PULL_HEIGHT`] above its bounds,
/// on the world's gravity scale, which is a pull per tick of 60 a second.
/// The surface games' controlled planets weigh this, and so does the planet
/// of the tanks' proving ground. The Surface V1 profile weighs each planet
/// for the same pull at half a pilot's own height, a little lower.
/// [`body_mass`] is the arcade game's, whose planets pull about 39 times as
/// hard.
fn surface_mass(radius: f32) -> f32 {
    engine_rapier::SURFACE_GRAVITY / 60.0 / GRAVITY
        * (radius * BODY_BOUNDS_RADIUS_SCALE + SURFACE_PULL_HEIGHT).powi(2)
}

fn apply_world_gravity(state: &mut SpacewarsState) -> GravityStepMetrics {
    apply_world_gravity_with_pilots(state, &mut [], state.config.delta_time(), false)
}

fn apply_world_gravity_with_pilots(
    state: &mut SpacewarsState,
    pilots: &mut [surface_sortie::SurfacePilot],
    dt: f32,
    passive_pilots: bool,
) -> GravityStepMetrics {
    let SpacewarsState {
        tick,
        ships,
        debris,
        sun,
        planets,
        rovers,
        particles,
        physics,
        gravity_solver,
        gravity_participants,
        terrain,
        ..
    } = state;
    // Forces persist in Rapier. Each tick owns a fresh gravity/control force
    // budget, including ticks where a source disappears or its field is zero.
    physics.world.clear_forces();
    physics.tanks.begin_gravity_step();
    physics.distributed_gravity = terrain.loose.is_some();
    gravity_participants.clear();
    for pilot in pilots.iter_mut() {
        pilot.ship_gravity_delta = Vec2::ZERO;
    }

    if let Some(sun) = *sun {
        gravity_participants.push(GravityParticipant::direct_source(
            tagged_gravity_id(GRAVITY_BODY_TAG, 0),
            sun.position,
            sun.mass,
        ));
    }
    gravity_participants.extend(planets.iter().enumerate().map(|(index, planet)| {
        // The sortie has scheduled the next kinematic terrain pose, but its
        // actors and contacts still describe the completed step. Sample the
        // same current frame for gravity and controls. Legacy gameplay retains
        // its established integration order and deterministic baselines.
        let position = if !pilots.is_empty() && !passive_pilots {
            physics
                .world
                .motion(physics.planet_body(index))
                .unwrap()
                .position
        } else {
            planet.position
        };
        let id = tagged_gravity_id(GRAVITY_BODY_TAG, index as u64 + 1);
        if terrain.planets.contains_key(&index) {
            GravityParticipant::spherical_source(id, position, planet.mass, planet.radius)
        } else {
            GravityParticipant::direct_source(id, position, planet.mass)
        }
    }));
    for pilot in pilots.iter() {
        if let Some(snapshot) = pilot.snapshot(physics) {
            gravity_participants.push(GravityParticipant::target(
                tagged_gravity_id(GRAVITY_SURFACE_PILOT_TAG, pilot.owner.index() as u64),
                snapshot.motion.position,
                1.0,
            ));
        }
    }
    gravity_participants.extend(
        ships
            .iter()
            .enumerate()
            .filter(|(index, ship)| {
                !physics.ship_is_constrained(*index)
                    && (passive_pilots
                        || pilots.is_empty()
                        || (!ship.dead
                            && pilots.iter().any(|pilot| pilot.vehicle_index() == *index)))
            })
            .map(|(index, ship)| {
                GravityParticipant::target(
                    tagged_gravity_id(GRAVITY_SHIP_TAG, index as u64),
                    ship.position,
                    1.0,
                )
            }),
    );
    for (&home, base) in &physics.bases.live {
        gravity_participants.push(GravityParticipant::target(
            tagged_gravity_id(GRAVITY_BASE_TAG, home as u64),
            physics
                .world
                .center_of_mass(base.id.body())
                .expect("base body"),
            1.0,
        ));
    }
    let tank_bodies = physics.tanks.bodies();
    for (index, body) in tank_bodies.iter().enumerate() {
        gravity_participants.push(GravityParticipant::target(
            tagged_gravity_id(GRAVITY_TANK_TAG, index as u64),
            physics.world.center_of_mass(*body).expect("tank body"),
            1.0,
        ));
    }
    for rover in rovers {
        let Some(motions) = physics.rover_body_motions(rover) else {
            continue;
        };
        for (body_index, motion) in motions.into_iter().enumerate() {
            gravity_participants.push(GravityParticipant::target(
                tagged_gravity_id(
                    GRAVITY_ROVER_TAG,
                    rover_gravity_payload(rover.id, body_index),
                ),
                motion.position,
                1.0,
            ));
        }
        // The host planet follows a scripted kinematic orbit and therefore
        // does not receive gravity. Measure its common external acceleration
        // at the center (the coincident host source is ignored) so rover bodies
        // retain local/tidal gravity without being pulled out of that frame.
        gravity_participants.push(GravityParticipant::target(
            tagged_gravity_id(GRAVITY_ROVER_FRAME_TAG, rover.id),
            planets[rover.planet].position,
            1.0,
        ));
    }

    for body in terrain
        .fragments
        .values()
        .map(|fragment| fragment.assembly.body())
        .chain(terrain.wood.values().map(|wood| wood.body))
        .chain(
            terrain
                .fracture
                .iter()
                .flat_map(|trial| trial.dust.packets.iter().map(|p| p.grain.body())),
        )
    {
        gravity_participants.push(GravityParticipant::target(
            tagged_gravity_id(GRAVITY_TERRAIN_FRAGMENT_TAG, body.entity.value()),
            physics.world.center_of_mass(body).expect("loose body mass"),
            1.0,
        ));
    }
    if let Some(pool) = &terrain.loose {
        for grain in pool.iter() {
            gravity_participants.push(GravityParticipant::target(
                tagged_gravity_id(GRAVITY_TERRAIN_FRAGMENT_TAG, grain.id().value()),
                physics
                    .world
                    .center_of_mass(grain.body())
                    .expect("loose mass"),
                1.0,
            ));
        }
    }
    let debris_responds = tick.is_multiple_of(ASTEROID_GRAVITY_FRAME_MODULUS);
    gravity_participants.extend(debris.iter().filter(|debris| !debris.dead).map(|debris| {
        // A tank's round falls as the tank that fired it does, every tick.
        let scale = if debris.tank_round.is_some() {
            1.0
        } else if debris_responds {
            ASTEROID_GRAVITY_SCALE
        } else {
            0.0
        };
        GravityParticipant::target(
            tagged_gravity_id(GRAVITY_DEBRIS_TAG, debris.physics_id),
            debris.position,
            scale,
        )
    }));

    if tick.is_multiple_of(PARTICLE_GRAVITY_FRAME_MODULUS) {
        gravity_participants.extend(particles.iter().enumerate().map(|(index, particle)| {
            GravityParticipant::target(
                tagged_gravity_id(GRAVITY_PARTICLE_TAG, index as u64),
                particle.center(),
                PARTICLE_GRAVITY_SCALE,
            )
        }));
    }

    let outputs = gravity_solver
        .solve(
            gravity_participants,
            GravityConfig {
                backend: GravityBackend::BarnesHut { theta: 0.7 },
                softening: GRAVITY_SOFTENING,
                interaction_scale: GRAVITY,
            },
        )
        .expect("Spacewars mechanics produce valid gravity participants");
    let rover_frame_deltas = outputs
        .iter()
        .filter_map(|output| {
            let (tag, rover_id) = split_gravity_id(output.id);
            (tag == GRAVITY_ROVER_FRAME_TAG).then_some((rover_id, output.velocity_delta))
        })
        .collect::<BTreeMap<_, _>>();
    for output in outputs {
        let (tag, payload) = split_gravity_id(output.id);
        if output.velocity_delta == Vec2::ZERO
            && tag != GRAVITY_ROVER_TAG
            && tag != GRAVITY_TANK_TAG
            && tag != GRAVITY_BASE_TAG
            && tag != GRAVITY_SURFACE_PILOT_TAG
        {
            continue;
        }
        match tag {
            GRAVITY_BASE_TAG => {
                let base = physics.bases.live.get_mut(&(payload as usize)).unwrap();
                base.gravity = output.velocity_delta / dt;
                let body = base.id.body();
                assert!(physics.apply_gravity_delta(body, output.velocity_delta, dt));
            }
            GRAVITY_TANK_TAG => {
                physics
                    .tanks
                    .record_gravity(tank_bodies[payload as usize], output.velocity_delta / dt);
                assert!(physics.apply_gravity_delta(
                    tank_bodies[payload as usize],
                    output.velocity_delta,
                    dt
                ));
            }
            GRAVITY_SURFACE_PILOT_TAG => {
                if let Some(pilot) = pilots
                    .iter_mut()
                    .find(|pilot| pilot.owner.index() as u64 == payload)
                {
                    // Spacewars' historical gravity scale is a per-fixed-tick
                    // velocity delta. Convert it to acceleration for the
                    // controller's disturbance reference, then apply it once.
                    pilot.apply_gravity_and_control(physics, output.velocity_delta, dt);
                }
            }
            GRAVITY_SHIP_TAG => {
                let index = usize::try_from(payload).expect("ship gravity id fits usize");
                if let Some(pilot) = pilots
                    .iter_mut()
                    .find(|pilot| pilot.vehicle_index() == index)
                {
                    pilot.ship_gravity_delta = output.velocity_delta;
                }
                assert!(physics.apply_gravity_delta(
                    physics.ship_body(index),
                    output.velocity_delta,
                    dt,
                ));
            }
            GRAVITY_DEBRIS_TAG => {
                assert!(physics.apply_gravity_delta(
                    physics::primary_body(engine_rapier::world::PhysicsId::new(payload)),
                    output.velocity_delta,
                    dt,
                ));
            }
            GRAVITY_PARTICLE_TAG => {
                let index = usize::try_from(payload).expect("particle gravity id fits usize");
                particles[index].velocity += output.velocity_delta;
            }
            GRAVITY_ROVER_TAG => {
                let (rover_id, body_index) = split_rover_gravity_payload(payload);
                let frame_delta = rover_frame_deltas
                    .get(&rover_id)
                    .copied()
                    .unwrap_or(Vec2::ZERO);
                assert!(physics.apply_rover_gravity_delta(
                    rover_id,
                    body_index,
                    output.velocity_delta - frame_delta,
                    dt,
                ));
            }
            GRAVITY_TERRAIN_FRAGMENT_TAG => {
                assert!(physics.apply_gravity_delta(
                    physics::primary_body(engine_rapier::world::PhysicsId::new(payload)),
                    output.velocity_delta,
                    dt,
                ));
            }
            GRAVITY_BODY_TAG | GRAVITY_ROVER_FRAME_TAG => {}
            _ => unreachable!("gravity ids use known Spacewars tags"),
        }
    }
    gravity_solver.metrics()
}

fn rover_gravity_payload(rover_id: u64, body_index: usize) -> u64 {
    rover_id * ROVER_BODY_COUNT + body_index as u64
}

fn split_rover_gravity_payload(payload: u64) -> (u64, usize) {
    (
        payload / ROVER_BODY_COUNT,
        (payload % ROVER_BODY_COUNT) as usize,
    )
}

fn tagged_gravity_id(tag: u64, payload: u64) -> GravityId {
    debug_assert!(tag < 1_u64 << (64 - GRAVITY_TAG_SHIFT));
    debug_assert_eq!(payload & !GRAVITY_PAYLOAD_MASK, 0);
    GravityId::new((tag << GRAVITY_TAG_SHIFT) | payload)
}

fn split_gravity_id(id: GravityId) -> (u64, u64) {
    (
        id.value() >> GRAVITY_TAG_SHIFT,
        id.value() & GRAVITY_PAYLOAD_MASK,
    )
}

fn reconcile_physics(state: &mut SpacewarsState, dt_seconds: f32) -> physics::PhysicsLifecycle {
    #[cfg(feature = "ccd-diagnostics")]
    let _span = step_diagnostics::Scope::new("lifecycle.reconcile");
    let mut docked_planets = [None; MAX_SPACEWARS_SEATS];
    for contact in &state.spaceport_contacts {
        if let Some(docked) = docked_planets
            .get_mut(contact.ship)
            .filter(|docked| docked.is_none())
        {
            *docked = Some(contact.planet);
        }
    }

    state.physics.reconcile(physics::PhysicsReconcileInput {
        tick: state.tick,
        dt_seconds,
        ships: &mut state.ships,
        debris: &mut state.debris,
        sun: state.sun,
        planets: &state.planets,
        rovers: &state.rovers,
        docked_planets: &docked_planets,
    })
}

fn resolve_physics_spaceport_contacts(
    state: &mut SpacewarsState,
    intersections: &[(usize, usize, bool)],
) -> BTreeSet<(usize, usize)> {
    let mut accepted = BTreeSet::new();
    state.spaceport_contacts.clear();

    for &(ship_index, planet_index, landed) in intersections {
        let Some(planet) = state.planets.get(planet_index).copied() else {
            continue;
        };
        if ship_index >= state.ships.len() {
            continue;
        }
        if !spaceport_accepts_ship(state, ship_index, planet_index) {
            continue;
        }

        let docking_anchor = spaceport_docking_anchor(&planet);
        let spaceport_velocity = planet_surface_velocity(&planet, docking_anchor);
        resolve_spaceport_contact(
            &mut state.ships[ship_index],
            docking_anchor,
            spaceport_velocity,
        );
        accepted.insert((ship_index, planet_index));
        state.spaceport_contacts.push(SpaceportContact {
            ship: ship_index,
            planet: planet_index,
            phase: if landed {
                SpaceportContactPhase::Landed
            } else {
                SpaceportContactPhase::Touchdown
            },
        });
    }

    accepted
}

/// Each debris body's mass as the step's physics had it, by its place in
/// `state.debris`. The contact rules size a contact by its impulse, which the
/// physics step made with these masses, but lasers and the rules themselves
/// can break or chip debris first.
struct DebrisMasses(Vec<(u64, f32)>);

impl DebrisMasses {
    fn before_damage(debris: &[DebrisState]) -> Self {
        Self(
            debris
                .iter()
                .map(|debris| (debris.physics_id, debris.mass()))
                .collect(),
        )
    }

    /// The mass of `debris`, at `index` in `state.debris`, as the physics step
    /// had it, or its mass now if it wasn't there then.
    fn of(&self, index: usize, debris: &DebrisState) -> f32 {
        match self.0.get(index) {
            Some(&(id, mass)) if id == debris.physics_id => mass,
            _ => debris.mass(),
        }
    }
}

fn resolve_physics_collisions(
    state: &mut SpacewarsState,
    contacts: &[MechanicalContact],
    accepted_ports: &BTreeSet<(usize, usize)>,
    masses: &DebrisMasses,
) {
    state.ship_collisions.clear();
    state.ship_debris_collisions.clear();
    state.rover_debris_collisions.clear();
    state.debris_collisions.clear();
    state.debris_body_collisions.clear();
    state.body_impacts.clear();
    state.body_collisions = accepted_ports
        .iter()
        .map(|&(ship, planet)| BodyCollision {
            ship,
            body: BodyId::Planet(planet),
        })
        .collect();

    let bodies = body_physics(state)
        .into_iter()
        .map(|body| (body.id, body))
        .collect::<BTreeMap<_, _>>();
    let debris_indices = state
        .debris
        .iter()
        .enumerate()
        .filter(|(_, debris)| debris.physics_id != 0)
        .map(|(index, debris)| (debris.physics_id, index))
        .collect::<BTreeMap<_, _>>();
    for contact in strongest_entity_contacts(contacts).into_values() {
        match (contact.a, contact.b) {
            (MechanicalEntity::Body(body_id), MechanicalEntity::Ship(ship)) => {
                if matches!(
                    body_id,
                    BodyId::Planet(planet) if accepted_ports.contains(&(ship, planet))
                ) {
                    continue;
                }
                let Some(body) = bodies.get(&body_id) else {
                    continue;
                };
                let Some(ship_state) = state.ships.get(ship) else {
                    continue;
                };
                let speed = contact.closing_speed;
                let damage = if contact.started && speed >= MIN_DAMAGING_BODY_IMPACT_SPEED {
                    speed * PLANET_DAMAGE_SCALAR
                } else {
                    0.0
                };
                let ship_position = ship_state.position;
                let ship_color = ship_state.color;
                let normal = contact.normal;
                let intercept = contact
                    .point
                    .unwrap_or(body.position + normal * body.radius);

                state.body_collisions.push(BodyCollision {
                    ship,
                    body: body_id,
                });
                if contact.started {
                    state.body_impacts.push(BodyImpact {
                        ship,
                        body: body_id,
                        speed,
                        damage,
                    });
                }
                if damage > 0.0 {
                    state.ships[ship].translate_life_with_impulse(-damage, normal * damage);
                    spawn_impact_particles(
                        state,
                        -normal,
                        ship_position,
                        intercept,
                        ship_color,
                        damage,
                        5.0,
                        0x51B0_D000 ^ ship as u64 ^ ((body.order as u64) << 16),
                    );
                }
            }
            (MechanicalEntity::TerrainFragment(_), MechanicalEntity::Ship(ship)) => {
                if contact.started && contact.closing_speed >= MIN_DAMAGING_BODY_IMPACT_SPEED {
                    let damage = contact.closing_speed * PLANET_DAMAGE_SCALAR;
                    state.ships[ship].translate_life_with_impulse(-damage, contact.normal * damage);
                }
            }
            (MechanicalEntity::Ship(a), MechanicalEntity::Ship(b)) => {
                state.ship_collisions.push(ShipCollision { a, b });
            }
            (MechanicalEntity::Ship(ship), MechanicalEntity::Debris(debris_id)) => {
                let Some(&debris_index) = debris_indices.get(&debris_id) else {
                    continue;
                };
                if ship >= state.ships.len() || debris_index >= state.debris.len() {
                    continue;
                }
                let speed = impact_speed(
                    contact.impulse_magnitude,
                    state.ships[ship].mass(),
                    Some(masses.of(debris_index, &state.debris[debris_index])),
                );
                // A shell's hit is its shot's, and counts only on the body the
                // shot stopped on. Its sparks keep the old shell's size.
                let (damage, sparks) = if state.debris[debris_index].kind == DebrisKind::Shell {
                    let Some(damage) =
                        shots::charged(state, debris_id, MechanicalEntity::Ship(ship))
                    else {
                        continue;
                    };
                    (damage, speed * CANNON_SHELL_SPARK_STRENGTH)
                } else {
                    let damage = speed * state.debris[debris_index].damage_scalar;
                    (damage, damage)
                };
                let normal = contact.normal;
                let ship_position = state.ships[ship].position;
                let ship_color = state.ships[ship].color;
                let intercept = contact.point.unwrap_or(ship_position);

                let worn = contact_charges::wears(state, &state.debris[debris_index]);
                state.ships[ship].translate_life_with_impulse(-damage, -normal * damage);
                if !worn {
                    damage_debris(
                        state,
                        debris_index,
                        damage,
                        normal,
                        0x51DE_0000 ^ ship as u64,
                    );
                }
                state.ship_debris_collisions.push(ShipDebrisCollision {
                    ship,
                    debris: debris_index,
                });
                spawn_impact_particles(
                    state,
                    -normal,
                    ship_position,
                    intercept,
                    ship_color,
                    sparks,
                    10.0,
                    0x51DE_BA5E ^ ship as u64 ^ ((debris_index as u64) << 16),
                );
            }
            (MechanicalEntity::Rover(rover_id), MechanicalEntity::Debris(debris_id)) => {
                let Ok(rover_index) = state
                    .rovers
                    .binary_search_by_key(&rover_id, |rover| rover.id)
                else {
                    continue;
                };
                let Some(&debris_index) = debris_indices.get(&debris_id) else {
                    continue;
                };
                let rover = state.rovers[rover_index];
                let debris = state.debris[debris_index];
                let Some(rover_mass) = state.physics.rover_total_mass(&rover) else {
                    continue;
                };
                let speed = impact_speed(
                    contact.impulse_magnitude,
                    rover_mass,
                    Some(masses.of(debris_index, &debris)),
                );
                // A shell's hit is its shot's, and its sparks keep the old
                // shell's size.
                let (damage, sparks) = if debris.kind == DebrisKind::Shell {
                    let Some(damage) =
                        shots::charged(state, debris_id, MechanicalEntity::Rover(rover_id))
                    else {
                        continue;
                    };
                    (damage, speed * CANNON_SHELL_SPARK_STRENGTH)
                } else {
                    let damage = speed * debris.damage_scalar;
                    (damage, damage)
                };
                let rover_position = state
                    .physics
                    .rover_snapshot(&rover)
                    .map(|snapshot| snapshot.chassis.position)
                    .unwrap_or(state.planets[rover.planet].position);
                let rover_color = state.players[rover.owner_id].color;
                let normal = contact.normal;
                let intercept = contact.point.unwrap_or(rover_position);

                state.rovers[rover_index].apply_damage(damage);
                if !contact_charges::wears(state, &debris) {
                    damage_debris(state, debris_index, damage, normal, 0x707E_D000 ^ rover_id);
                }
                state.rover_debris_collisions.push(RoverDebrisCollision {
                    rover: rover_id,
                    debris: debris_index,
                });
                spawn_impact_particles(
                    state,
                    -normal,
                    rover_position,
                    intercept,
                    rover_color,
                    sparks,
                    10.0,
                    0x707E_BA5E ^ rover_id ^ ((debris_index as u64) << 16),
                );
            }
            (MechanicalEntity::Tank(entity), MechanicalEntity::Debris(debris_id)) => {
                // The shot already charged the tank's armor in delivery
                // order. The contact still supplies the sparks.
                let Some(&debris_index) = debris_indices.get(&debris_id) else {
                    continue;
                };
                let shell = state.debris[debris_index];
                if shell.kind != DebrisKind::Shell {
                    continue;
                }
                if shots::charged(state, debris_id, MechanicalEntity::Tank(entity)).is_none() {
                    continue;
                }
                let Some(id) = state.physics.tanks.by_entity(entity) else {
                    continue;
                };
                // Its sparks keep the old shell's size, set by how fast it
                // closed.
                let Some((position, allegiance)) =
                    state.physics.tanks.chassis(&state.physics.world, id)
                else {
                    continue;
                };
                spawn_impact_particles(
                    state,
                    -contact.normal,
                    position,
                    contact.point.unwrap_or(position),
                    tank_color(state, allegiance),
                    contact.closing_speed * CANNON_SHELL_SPARK_STRENGTH,
                    10.0,
                    0x7A4C_BA5E ^ entity ^ ((debris_index as u64) << 16),
                );
            }
            (MechanicalEntity::Body(body_id), MechanicalEntity::Debris(debris_id)) => {
                let Some(body) = bodies.get(&body_id) else {
                    continue;
                };
                let Some(&debris_index) = debris_indices.get(&debris_id) else {
                    continue;
                };
                let Some(debris) = state.debris.get(debris_index).copied() else {
                    continue;
                };
                let speed = impact_speed(
                    contact.impulse_magnitude,
                    masses.of(debris_index, &debris),
                    None,
                );
                let impact_damage = speed * DEBRIS_BODY_DAMAGE_SCALAR;
                let body_damage = speed * PLANET_DAMAGE_SCALAR;
                // Sparks mark an impact, as a ship's do: they come on the
                // contact's first step, sized by how fast it closed. A lasting
                // contact makes none, since its impulse is support and
                // positional correction rather than a blow.
                let sparks = if contact.started {
                    contact.closing_speed.max(0.0)
                        * (DEBRIS_BODY_DAMAGE_SCALAR + PLANET_DAMAGE_SCALAR)
                } else {
                    0.0
                };
                let normal = contact.normal;
                let intercept = contact
                    .point
                    .unwrap_or(body.position + normal * body.radius);

                if !contact_charges::wears(state, &debris) {
                    damage_debris(
                        state,
                        debris_index,
                        impact_damage,
                        normal,
                        0xDEB0_B0D0 ^ debris_index as u64 ^ ((body.order as u64) << 16),
                    );
                    damage_debris(
                        state,
                        debris_index,
                        body_damage,
                        normal,
                        0xDEB0_B0D1 ^ debris_index as u64 ^ ((body.order as u64) << 16),
                    );
                }
                state.debris_body_collisions.push(DebrisBodyCollision {
                    debris: debris_index,
                    body: body_id,
                });
                spawn_impact_particles(
                    state,
                    normal,
                    debris.position,
                    intercept,
                    debris.color,
                    sparks,
                    5.0,
                    0xDEB0_B0D0 ^ debris_index as u64 ^ ((body.order as u64) << 16),
                );
            }
            (MechanicalEntity::Debris(a_id), MechanicalEntity::Debris(b_id)) => {
                let (Some(&a), Some(&b)) = (debris_indices.get(&a_id), debris_indices.get(&b_id))
                else {
                    continue;
                };
                if a == b || a >= state.debris.len() || b >= state.debris.len() {
                    continue;
                }
                let a_state = state.debris[a];
                let b_state = state.debris[b];
                let speed = impact_speed(
                    contact.impulse_magnitude,
                    masses.of(a, &a_state),
                    Some(masses.of(b, &b_state)),
                );
                // A shell's hit is its shot's, and its sparks keep the old
                // shell's size.
                let (damage_to_a, sparks_on_a) = if b_state.kind == DebrisKind::Shell {
                    (
                        shots::charged(state, b_id, MechanicalEntity::Debris(a_id)).unwrap_or(0.0),
                        speed * CANNON_SHELL_SPARK_STRENGTH,
                    )
                } else {
                    let damage = speed * b_state.damage_scalar;
                    (damage, damage)
                };
                let (damage_to_b, sparks_on_b) = if a_state.kind == DebrisKind::Shell {
                    (
                        shots::charged(state, a_id, MechanicalEntity::Debris(b_id)).unwrap_or(0.0),
                        speed * CANNON_SHELL_SPARK_STRENGTH,
                    )
                } else {
                    let damage = speed * a_state.damage_scalar;
                    (damage, damage)
                };
                let normal = contact.normal;
                let intercept = contact.point.unwrap_or(a_state.position);

                // A shell's shot still charges an asteroid it strikes.
                if !contact_charges::wears(state, &a_state) || b_state.kind == DebrisKind::Shell {
                    damage_debris(
                        state,
                        a,
                        damage_to_a,
                        normal,
                        0xDEB1_0000 ^ a as u64 ^ ((b as u64) << 16),
                    );
                }
                if !contact_charges::wears(state, &b_state) || a_state.kind == DebrisKind::Shell {
                    damage_debris(
                        state,
                        b,
                        damage_to_b,
                        -normal,
                        0xDEB2_0000 ^ a as u64 ^ ((b as u64) << 16),
                    );
                }
                state.debris_collisions.push(DebrisCollision { a, b });
                spawn_impact_particles(
                    state,
                    normal,
                    b_state.position,
                    intercept,
                    b_state.color,
                    sparks_on_a,
                    5.0,
                    0xDEB1_0000 ^ a as u64 ^ ((b as u64) << 16),
                );
                spawn_impact_particles(
                    state,
                    -normal,
                    a_state.position,
                    intercept,
                    a_state.color,
                    sparks_on_b,
                    5.0,
                    0xDEB2_0000 ^ a as u64 ^ ((b as u64) << 16),
                );
            }
            _ => {}
        }
    }
}

fn strongest_entity_contacts(
    contacts: &[MechanicalContact],
) -> BTreeMap<(MechanicalEntity, MechanicalEntity), MechanicalContact> {
    let mut strongest: BTreeMap<(MechanicalEntity, MechanicalEntity), MechanicalContact> =
        BTreeMap::new();
    for contact in contacts {
        let normalized = if contact.a <= contact.b {
            *contact
        } else {
            MechanicalContact {
                a: contact.b,
                b: contact.a,
                point: contact.point,
                normal: -contact.normal,
                impulse_magnitude: contact.impulse_magnitude,
                closing_speed: contact.closing_speed,
                started: contact.started,
            }
        };
        let key = (normalized.a, normalized.b);
        match strongest.get(&key) {
            Some(current) if current.impulse_magnitude >= normalized.impulse_magnitude => {}
            _ => {
                strongest.insert(key, normalized);
            }
        }
    }
    strongest
}

fn impact_speed(impulse: f32, mass_a: f32, mass_b: Option<f32>) -> f32 {
    if !impulse.is_finite() || impulse <= 0.0 || !mass_a.is_finite() || mass_a <= 0.0 {
        return 0.0;
    }
    let effective_mass = mass_b
        .filter(|mass| mass.is_finite() && *mass > 0.0)
        .map(|mass| mass_a * mass / (mass_a + mass))
        .unwrap_or(mass_a);
    impulse / effective_mass.max(REALLY_SMALL)
}

#[derive(Debug, Clone, Copy)]
struct BodyPhysics {
    id: BodyId,
    order: usize,
    position: Vec2,
    radius: f32,
    #[cfg(test)]
    mass: f32,
    #[cfg(test)]
    low: Circle,
    high: Circle,
    #[cfg(test)]
    spaceport: Option<SpaceportPhysics>,
}

#[cfg(test)]
#[derive(Debug, Clone, Copy)]
struct SpaceportPhysics {
    planet: usize,
    bounds: Circle,
}

#[cfg(test)]
#[derive(Debug, Clone, Copy)]
struct BodyContact {
    ship: usize,
    body: BodyId,
    body_order: usize,
    body_position: Vec2,
    body_radius: f32,
    ship_radius: f32,
    overlap: f32,
    spaceport: Option<SpaceportPhysics>,
}

#[cfg(test)]
#[derive(Debug, Clone, Copy)]
struct DebrisBodyContact {
    debris: usize,
    body: BodyId,
    body_order: usize,
    body_position: Vec2,
    body_radius: f32,
}

#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct CollisionEvents {
    body_collisions: Vec<BodyCollision>,
    spaceport_contacts: Vec<SpaceportContact>,
}

#[cfg(test)]
#[derive(Debug, Clone, Copy)]
struct EntityCollisionBody {
    position: Vec2,
    velocity: Vec2,
    mass: f32,
    low: Circle,
}

#[cfg(test)]
impl EntityCollisionBody {
    fn from_ship(ship: &ShipState) -> Self {
        let triangles = ship_triangles(ship);
        Self {
            position: ship.position,
            velocity: ship.velocity,
            mass: ship.mass(),
            low: ship_low_bounds(&triangles),
        }
    }

    fn from_debris(debris: &DebrisState) -> Self {
        Self {
            position: debris.position,
            velocity: debris.velocity,
            mass: debris.mass(),
            low: debris_bounds(debris),
        }
    }
}

#[cfg(test)]
fn resolve_ship_debris_collisions(state: &mut SpacewarsState) -> Vec<ShipDebrisCollision> {
    let collisions = detect_ship_debris_collisions(state);

    for collision in &collisions {
        let ship = &state.ships[collision.ship];
        let debris = &state.debris[collision.debris];
        let mut ship_body = EntityCollisionBody::from_ship(ship);
        let mut debris_body = EntityCollisionBody::from_debris(debris);

        collide_entities(&mut ship_body, &mut debris_body);

        state.ships[collision.ship].position = ship_body.position;
        state.ships[collision.ship].velocity = ship_body.velocity;
        state.debris[collision.debris].position = debris_body.position;
        state.debris[collision.debris].velocity = debris_body.velocity;

        let damage =
            state.debris[collision.debris].damage_amount(state.ships[collision.ship].velocity);
        let impulse = if state.debris[collision.debris].velocity.length_squared() <= REALLY_SMALL {
            Vec2::ZERO
        } else {
            state.debris[collision.debris].velocity.normalized() * damage
        };
        state.ships[collision.ship].translate_life_with_impulse(-damage, impulse);

        let ship = &state.ships[collision.ship];
        let debris = &state.debris[collision.debris];
        let normal = collision_normal(ship.position, debris.position);
        damage_debris(
            state,
            collision.debris,
            damage,
            normal,
            0x51DE_0000 ^ collision.ship as u64,
        );
        let ship = &state.ships[collision.ship];
        let debris = &state.debris[collision.debris];
        let ship_radius = ship_low_bounds(&ship_triangles(ship)).radius;
        let intercept = ship.position - normal * ship_radius;
        let flack_dir = if debris.velocity.length_squared() <= REALLY_SMALL {
            -normal
        } else {
            -debris.velocity.normalized()
        };
        spawn_impact_particles(
            state,
            flack_dir,
            ship.position,
            intercept,
            ship.color,
            damage,
            10.0,
            0x51DE_BA5E ^ collision.ship as u64 ^ ((collision.debris as u64) << 16),
        );
    }

    collisions
}

#[cfg(test)]
fn detect_ship_debris_collisions(state: &SpacewarsState) -> Vec<ShipDebrisCollision> {
    let ship_bounds = state
        .ships
        .iter()
        .map(|ship| {
            let triangles = ship_triangles(ship);
            (
                ship_low_bounds(&triangles),
                Bounds2::List(ship_high_bounds(&triangles)),
            )
        })
        .collect::<Vec<_>>();
    let mut collisions = Vec::new();

    for (ship_index, (ship_low, ship_high)) in ship_bounds.iter().enumerate() {
        for (debris_index, debris) in state.debris.iter().enumerate() {
            if debris.dead {
                continue;
            }
            if debris.owner_id == Some(ship_index) && debris.spawn_tick == state.tick {
                continue;
            }

            let debris_bounds = debris_bounds(debris);
            if !Bounds2::Circle(*ship_low).intersects(&Bounds2::Circle(debris_bounds)) {
                continue;
            }
            if !ship_high.intersects(&Bounds2::Circle(debris_bounds)) {
                continue;
            }

            collisions.push(ShipDebrisCollision {
                ship: ship_index,
                debris: debris_index,
            });
        }
    }

    collisions
}

#[cfg(test)]
fn resolve_ship_collisions(state: &mut SpacewarsState) -> Vec<ShipCollision> {
    let collisions = detect_ship_collisions(state);

    for collision in &collisions {
        let (a, b) = ship_pair_mut(&mut state.ships, collision.a, collision.b);
        let mut a_body = EntityCollisionBody::from_ship(a);
        let mut b_body = EntityCollisionBody::from_ship(b);

        collide_entities(&mut a_body, &mut b_body);

        a.position = a_body.position;
        a.velocity = a_body.velocity;
        b.position = b_body.position;
        b.velocity = b_body.velocity;
    }

    collisions
}

#[cfg(test)]
fn resolve_debris_collisions(state: &mut SpacewarsState) -> Vec<DebrisCollision> {
    let collisions = detect_debris_collisions(state);

    for collision in &collisions {
        let (a_effect, b_effect, a_chip, b_chip) = {
            let (a, b) = debris_pair_mut(&mut state.debris, collision.a, collision.b);
            let damage_to_a = b.damage_amount(a.velocity);
            let damage_a_direction = b.position - a.position;
            let a_chips = a.apply_damage(damage_to_a);
            let damage_to_b = a.damage_amount(b.velocity);
            let damage_b_direction = a.position - b.position;
            let b_chips = b.apply_damage(damage_to_b);
            let normal = collision_normal(a.position, b.position);
            let intercept = a.position - normal * a.radius;
            let a_effect = (
                normal,
                b.position,
                intercept,
                b.color,
                damage_to_a,
                0xDEB1_0000 ^ collision.a as u64 ^ ((collision.b as u64) << 16),
            );
            let b_effect = (
                -normal,
                a.position,
                intercept,
                a.color,
                damage_to_b,
                0xDEB2_0000 ^ collision.a as u64 ^ ((collision.b as u64) << 16),
            );

            let mut a_body = EntityCollisionBody::from_debris(a);
            let mut b_body = EntityCollisionBody::from_debris(b);
            collide_entities(&mut a_body, &mut b_body);

            a.position = a_body.position;
            a.velocity = a_body.velocity;
            b.position = b_body.position;
            b.velocity = b_body.velocity;

            let a_chip = (*a, a_chips, damage_a_direction);
            let b_chip = (*b, b_chips, damage_b_direction);
            (a_effect, b_effect, a_chip, b_chip)
        };

        let (source, chips, direction) = a_chip;
        spawn_asteroid_chip_fragments(state, collision.a, source, chips, direction, 0xDEB1_0000);
        let (source, chips, direction) = b_chip;
        spawn_asteroid_chip_fragments(state, collision.b, source, chips, direction, 0xDEB2_0000);

        let (dir, center, intercept, color, damage, salt) = a_effect;
        spawn_impact_particles(state, dir, center, intercept, color, damage, 5.0, salt);
        let (dir, center, intercept, color, damage, salt) = b_effect;
        spawn_impact_particles(state, dir, center, intercept, color, damage, 5.0, salt);
    }

    collisions
}

#[cfg(test)]
fn detect_debris_collisions(state: &SpacewarsState) -> Vec<DebrisCollision> {
    let mut collisions = Vec::new();

    for a in 0..state.debris.len() {
        if state.debris[a].dead {
            continue;
        }

        for b in a + 1..state.debris.len() {
            if state.debris[b].dead {
                continue;
            }

            if debris_bounds(&state.debris[a]).intersects_circle(debris_bounds(&state.debris[b])) {
                collisions.push(DebrisCollision { a, b });
            }
        }
    }

    collisions
}

fn update_particles(state: &mut SpacewarsState, dt: f32) {
    let bodies = body_physics(state);

    for particle in &mut state.particles {
        if let Some(body) = bodies
            .iter()
            .find(|body| particle.bounds().intersects_circle(body.high))
        {
            resolve_particle_body_collision(particle, body.position, body.radius);
        }

        particle.update(dt);
    }

    state.particles.retain(|particle| !particle.done());
}

fn resolve_particle_body_collision(
    particle: &mut ParticleState,
    body_position: Vec2,
    body_radius: f32,
) {
    let bounds = particle.bounds();
    let normal = collision_normal(bounds.center, body_position);
    let target_center = body_position + normal * (body_radius + bounds.radius);
    particle.translate(target_center - bounds.center);
    particle.velocity = (particle.velocity - normal * (2.0 * particle.velocity.dot(normal))) * 0.5;
}

#[cfg(test)]
fn handle_ship_deaths(state: &mut SpacewarsState) {
    handle_ship_deaths_with_surface_pilots(state, &mut []);
}

fn handle_ship_deaths_with_surface_pilots(
    state: &mut SpacewarsState,
    pilots: &mut [surface_sortie::SurfacePilot],
) {
    let mut fragments = Vec::new();

    for (index, ship) in state.ships.iter_mut().enumerate() {
        if !ship.dead || ship.fragmented || ship.form != ShipForm::Ship {
            continue;
        }

        let survivor = pilots
            .iter_mut()
            .find(|pilot| pilot.vehicle_index() == index && pilot.recovery_enabled());
        let mut breakup =
            ship_breakup_fragments(ship, state.seed, state.tick, fragments.len() as u64);
        if survivor.is_some() {
            // Expedition's transient fragment filter protects the new pod and
            // external creatures while the initially overlapping pieces disperse.
            for fragment in &mut breakup {
                fragment.owner_id = Some(ship.owner_id);
            }
        }
        fragments.extend(breakup);
        ship.fragmented = true;
        if let Some(pilot) = survivor {
            pilot.vehicle_destroyed(ship, state.tick + 1);
        } else {
            ship.change_to_escape_pod();
        }
    }

    state.debris.extend(fragments);
}

fn update_game_over(state: &mut SpacewarsState) {
    if state.winner.is_some() {
        return;
    }

    for player_index in 0..state.players.len() {
        if state.ships[player_index].form == ShipForm::Ship {
            state.players[player_index].eliminated = false;
            continue;
        }

        if state.players[player_index].planet_count == 0 {
            state.players[player_index].eliminated = true;
        }
    }

    let living_sides: BTreeSet<SideId> = state
        .players
        .iter()
        .enumerate()
        .filter(|(_, player)| !player.eliminated)
        .map(|(seat, _)| state.seat_side(seat))
        .collect();
    if living_sides.len() != 1 {
        return;
    }

    let winning_side = *living_sides.iter().next().unwrap();
    state.winner = state
        .players
        .iter()
        .enumerate()
        .find(|&(seat, player)| !player.eliminated && state.seat_side(seat) == winning_side)
        .map(|(_, player)| player.id);
}

fn spawn_debris_breakup_fragments(state: &mut SpacewarsState) {
    let mut fragments = Vec::new();

    for (debris_index, debris) in state.debris.iter_mut().enumerate() {
        // A tank's round leaves no wreck, however it ends.
        if !debris.dead
            || debris.fragmented
            || debris.kind == DebrisKind::Fragment
            || debris.tank_round.is_some()
        {
            continue;
        }

        let source = *debris;
        debris.fragmented = true;
        fragments.extend(debris_breakup_fragments(
            &source,
            state.seed,
            state.tick,
            debris_index,
            fragments.len() as u64,
        ));
    }

    state.debris.extend(fragments);
}

fn ship_breakup_fragments(ship: &ShipState, seed: u64, tick: u64, salt: u64) -> Vec<DebrisState> {
    let primitives = ship_fragment_primitives(ship);
    breakup_fragments(
        ship.position,
        ship.velocity,
        primitives,
        seed,
        tick,
        0x51A9_0000 ^ ship.owner_id as u64 ^ salt,
    )
}

fn debris_breakup_fragments(
    debris: &DebrisState,
    seed: u64,
    tick: u64,
    debris_index: usize,
    salt: u64,
) -> Vec<DebrisState> {
    let primitives = debris_fragment_primitives(debris);
    let mut fragments = breakup_fragments(
        debris.position,
        debris.velocity,
        primitives,
        seed,
        tick,
        0xDEB2_0000 ^ debris_index as u64 ^ salt,
    );
    // A round's or an asteroid's fragments share what it weighed before it
    // broke, by their sizes, so that a light round's stay light and an
    // asteroid's together weigh what it did before its death shrank it. Their
    // sizes alone would give each the mass of a whole body its size. A shell
    // without a set mass breaks into pieces weighed by their own sizes.
    let mass = match (debris.kind, debris.inertial_mass) {
        (DebrisKind::Asteroid, Some(mass)) => {
            Some(mass * (debris.breakup_radius.max(debris.radius) / debris.base_radius))
        }
        (_, Some(mass)) => Some(mass),
        (DebrisKind::Asteroid, None) => Some(debris_mass(debris.breakup_radius.max(debris.radius))),
        (_, None) => None,
    };
    if let Some(mass) = mass {
        let total: f32 = fragments.iter().map(|f| f.mass()).sum();
        for fragment in &mut fragments {
            fragment.inertial_mass = Some(mass * fragment.mass() / total);
        }
    }
    fragments
}

fn rover_breakup_fragments_for_state(
    state: &SpacewarsState,
    rover: &RoverState,
    salt: u64,
) -> Vec<DebrisState> {
    let Some(motions) = state.physics.rover_body_motions(rover) else {
        return Vec::new();
    };
    let color = state
        .players
        .get(rover.owner_id)
        .map(|player| player.color)
        .unwrap_or(Color::DIM_GREY);
    let mut fragments = rover_breakup_fragments(
        &physics::spacewars_rover_spec(),
        motions.map(|motion| (motion, None)),
        color,
        Some(rover.owner_id),
        state.seed,
        state.tick,
        salt,
    );
    if let Some(planet) = state.planets.get(rover.planet) {
        for fragment in &mut fragments {
            let offset = fragment.position - planet.position;
            let outward = if offset.length_squared() > REALLY_SMALL {
                offset.normalized()
            } else {
                Vec2::X
            };
            let minimum_radius = planet.radius * BODY_BOUNDS_RADIUS_SCALE
                + fragment.radius
                + ROVER_BREAKUP_SURFACE_MARGIN;
            if offset.length() < minimum_radius {
                fragment.position = planet.position + outward * minimum_radius;
            }
        }
    }
    fragments
}

/// The six fragments an assembly that `spec` shapes breaks into: two from its
/// chassis and two from each wheel, given in `bodies` in that order. Each
/// fragment moves as the point of its body it came from, and a body whose mass
/// is given shares it between its two.
fn rover_breakup_fragments(
    spec: &RoverSpec,
    bodies: [(BodyMotion, Option<f32>); 3],
    color: Color,
    owner_id: Option<usize>,
    seed: u64,
    tick: u64,
    salt: u64,
) -> Vec<DebrisState> {
    let chassis = [
        Vec2::new(-spec.chassis_half_width, -spec.chassis_half_height),
        Vec2::new(spec.chassis_half_width, -spec.chassis_half_height),
        Vec2::new(spec.chassis_half_width, spec.chassis_half_height),
        Vec2::new(-spec.chassis_half_width, spec.chassis_half_height),
    ];
    let wheel = [
        Vec2::new(-spec.wheel_radius, -spec.wheel_radius),
        Vec2::new(spec.wheel_radius, -spec.wheel_radius),
        Vec2::new(spec.wheel_radius, spec.wheel_radius),
        Vec2::new(-spec.wheel_radius, spec.wheel_radius),
    ];
    let parts = [
        (bodies[0], [chassis[0], chassis[1], chassis[2]]),
        (bodies[0], [chassis[0], chassis[2], chassis[3]]),
        (bodies[1], [wheel[0], wheel[1], wheel[2]]),
        (bodies[1], [wheel[0], wheel[2], wheel[3]]),
        (bodies[2], [wheel[0], wheel[1], wheel[2]]),
        (bodies[2], [wheel[0], wheel[2], wheel[3]]),
    ];
    let mut rng = breakup_rng_for_event(seed, tick, salt);

    parts
        .into_iter()
        .map(|((motion, mass), points)| {
            let local_center = polygon_center(&points);
            let local_shape = points.map(|point| point - local_center);
            let world_offset = local_center.rotate_radians(motion.angle);
            let point_velocity = motion.linear_velocity
                + world_offset.rotate_radians(core::f32::consts::FRAC_PI_2)
                    * motion.angular_velocity;
            let mut fragment = DebrisState::new_fragment(
                motion.position + world_offset,
                local_shape,
                point_velocity,
                motion.angular_velocity,
                color.random_variation(0.08, &mut rng),
            );
            fragment.rotation_radians = motion.angle;
            fragment.owner_id = owner_id;
            fragment.spawn_tick = tick;
            fragment.inertial_mass = mass.map(|mass| mass * 0.5);
            fragment
        })
        .collect()
}

fn breakup_fragments(
    position: Vec2,
    base_velocity: Vec2,
    primitives: Vec<BreakupPrimitive>,
    seed: u64,
    tick: u64,
    salt: u64,
) -> Vec<DebrisState> {
    if primitives.is_empty() {
        return Vec::new();
    }

    let mut rng = breakup_rng_for_event(seed, tick, salt);
    let delta_theta = core::f32::consts::TAU / primitives.len() as f32;
    let mut theta = random_unit_f32(&mut rng) * core::f32::consts::TAU;
    let mut fragments = Vec::with_capacity(primitives.len());

    for primitive in primitives {
        let velocity = Vec2::from_radians(theta) * BREAKUP_FRAGMENT_SPEED + base_velocity;
        let color = Color::DIM_GREY.random_variation(0.2, &mut rng);
        let mut fragment = DebrisState::new_fragment(
            position,
            primitive.local_points,
            velocity,
            BREAKUP_FRAGMENT_OMEGA,
            color,
        );
        fragment.spawn_tick = tick;
        fragments.push(fragment);
        theta += delta_theta;
    }

    fragments
}

#[derive(Debug, Clone, Copy)]
struct BreakupPrimitive {
    local_points: [Vec2; 3],
}

fn ship_fragment_primitives(ship: &ShipState) -> Vec<BreakupPrimitive> {
    let triangles = ship_triangles(ship);

    vec![
        BreakupPrimitive::from_world_triangle(triangles[SHIP_LASER_TRIANGLE_INDEX]),
        BreakupPrimitive::from_world_triangle(triangles[SHIP_THRUSTER_TRIANGLE_INDEX]),
        BreakupPrimitive::from_world_triangle(triangles[SHIP_LEFT_WING_TRIANGLE_INDEX]),
        BreakupPrimitive::from_world_triangle(triangles[SHIP_RIGHT_WING_TRIANGLE_INDEX]),
        BreakupPrimitive::from_world_triangle(triangles[SHIP_BODY_TRIANGLE_INDEX]),
    ]
}

fn debris_fragment_primitives(debris: &DebrisState) -> Vec<BreakupPrimitive> {
    if let Some(shape) = debris.fragment_shape {
        return vec![BreakupPrimitive {
            local_points: shape,
        }];
    }

    match debris.kind {
        DebrisKind::Shell => {
            let transform = Transform2 {
                translation: debris.position,
                scale: Vec2::splat(1.0),
                rotation_radians: debris.rotation_radians,
                pivot: Vec2::ZERO,
            };
            vec![BreakupPrimitive::from_world_triangle(transform_points(
                transform, SHELL_BODY,
            ))]
        }
        DebrisKind::Asteroid => asteroid_breakup_primitives(debris),
        DebrisKind::Fragment => Vec::new(),
    }
}

fn asteroid_breakup_primitives(debris: &DebrisState) -> Vec<BreakupPrimitive> {
    let radius = debris.breakup_radius.max(debris.radius).max(1.0);
    (0..3)
        .map(|index| {
            let a = index as f32 * core::f32::consts::TAU / 3.0;
            let b = (index + 1) as f32 * core::f32::consts::TAU / 3.0;
            BreakupPrimitive::from_local_triangle([
                Vec2::ZERO,
                Vec2::from_radians(a) * radius,
                Vec2::from_radians(b) * radius,
            ])
        })
        .collect()
}

impl BreakupPrimitive {
    fn from_world_triangle(points: [Vec2; 3]) -> Self {
        Self {
            local_points: center_triangle(points),
        }
    }

    fn from_local_triangle(points: [Vec2; 3]) -> Self {
        Self {
            local_points: center_triangle(points),
        }
    }
}

#[cfg(test)]
fn resolve_debris_body_collisions(state: &mut SpacewarsState) -> Vec<DebrisBodyCollision> {
    let contacts = select_debris_body_contacts(state);
    let mut collisions = Vec::new();

    for contact in &contacts {
        collisions.push(DebrisBodyCollision {
            debris: contact.debris,
            body: contact.body,
        });

        let (intercept, color, damage, flack_dir, impact_damage, body_damage) = {
            let debris = &mut state.debris[contact.debris];
            resolve_debris_body_collision(debris, contact.body_position, contact.body_radius);
            let collision_dir = (contact.body_position - debris.position).normalized();
            let intercept = contact.body_position - collision_dir * contact.body_radius;
            let flack_dir = if collision_dir.length_squared() <= REALLY_SMALL {
                -debris.velocity.normalized()
            } else {
                collision_dir
            };
            let speed = debris.velocity.length();
            let impact_damage = speed * DEBRIS_BODY_DAMAGE_SCALAR;
            let body_damage = speed * PLANET_DAMAGE_SCALAR;
            let damage = impact_damage + body_damage;
            (
                intercept,
                debris.color,
                damage,
                flack_dir,
                impact_damage,
                body_damage,
            )
        };
        damage_debris(
            state,
            contact.debris,
            impact_damage,
            flack_dir,
            0xDEB0_B0D0 ^ contact.debris as u64 ^ ((contact.body_order as u64) << 16),
        );
        damage_debris(
            state,
            contact.debris,
            body_damage,
            flack_dir,
            0xDEB0_B0D1 ^ contact.debris as u64 ^ ((contact.body_order as u64) << 16),
        );

        spawn_impact_particles(
            state,
            flack_dir,
            state.debris[contact.debris].position,
            intercept,
            color,
            damage,
            5.0,
            0xDEB0_B0D0 ^ contact.debris as u64 ^ ((contact.body_order as u64) << 16),
        );
    }

    collisions
}

#[cfg(test)]
fn select_debris_body_contacts(state: &SpacewarsState) -> Vec<DebrisBodyContact> {
    let contacts = detect_debris_body_contacts(state);
    let mut selected = Vec::new();

    for debris in 0..state.debris.len() {
        let contact = contacts
            .iter()
            .copied()
            .filter(|contact| contact.debris == debris)
            .min_by(|a, b| a.body_order.cmp(&b.body_order));

        if let Some(contact) = contact {
            selected.push(contact);
        }
    }

    selected
}

#[cfg(test)]
fn detect_debris_body_contacts(state: &SpacewarsState) -> Vec<DebrisBodyContact> {
    let bodies = body_physics(state);
    let mut contacts = Vec::new();

    for (debris_index, debris) in state.debris.iter().enumerate() {
        if debris.dead {
            continue;
        }

        let debris_bounds = debris_bounds(debris);
        for body in &bodies {
            if !Bounds2::Circle(debris_bounds).intersects(&Bounds2::Circle(body.low)) {
                continue;
            }
            if !Bounds2::Circle(debris_bounds).intersects(&Bounds2::Circle(body.high)) {
                continue;
            }

            contacts.push(DebrisBodyContact {
                debris: debris_index,
                body: body.id,
                body_order: body.order,
                body_position: body.position,
                body_radius: body.radius,
            });
        }
    }

    contacts
}

#[cfg(test)]
fn detect_ship_collisions(state: &SpacewarsState) -> Vec<ShipCollision> {
    let ship_bounds = state
        .ships
        .iter()
        .map(|ship| {
            let triangles = ship_triangles(ship);
            (
                ship_low_bounds(&triangles),
                Bounds2::List(ship_high_bounds(&triangles)),
            )
        })
        .collect::<Vec<_>>();
    let mut collisions = Vec::new();

    for a in 0..state.ships.len() {
        for b in a + 1..state.ships.len() {
            // Dock occupants overlap by design; their launch vectors separate them while clearing.
            if state.ships[a].spaceport_ejection.is_some()
                || state.ships[b].spaceport_ejection.is_some()
            {
                continue;
            }

            let (a_low, a_high) = &ship_bounds[a];
            let (b_low, b_high) = &ship_bounds[b];
            if !Bounds2::Circle(*a_low).intersects(&Bounds2::Circle(*b_low)) {
                continue;
            }
            if !a_high.intersects(b_high) {
                continue;
            }

            collisions.push(ShipCollision { a, b });
        }
    }

    collisions
}

#[cfg(test)]
fn collide_entities(a: &mut EntityCollisionBody, b: &mut EntityCollisionBody) {
    let angle = collision_normal(a.position, b.position);
    let v1 = a.velocity;
    let v2 = b.velocity;
    let m1 = a.mass;
    let m2 = b.mass;
    let total_velocity = v1.length() + v2.length();
    let (a_velocity_percent, b_velocity_percent) = if total_velocity < REALLY_SMALL {
        (0.5, 0.5)
    } else {
        (v1.length() / total_velocity, v2.length() / total_velocity)
    };

    a.velocity = ((v1 * (m1 - m2) + v2 * (2.0 * m2)) / (m1 + m2)) * DEFAULT_ELASTICITY;
    b.velocity = ((v2 * (m2 - m1) + v1 * (2.0 * m1)) / (m1 + m2)) * DEFAULT_ELASTICITY;

    let overlap = a.low.center.distance_to(b.low.center) - a.low.radius - b.low.radius;
    a.position += angle * (-a_velocity_percent * overlap * COLLISION_TRANSLATION_SCALAR);
    b.position += angle * (b_velocity_percent * overlap * COLLISION_TRANSLATION_SCALAR);
}

#[cfg(test)]
fn ship_pair_mut(ships: &mut [ShipState], a: usize, b: usize) -> (&mut ShipState, &mut ShipState) {
    assert!(a < b);
    let (left, right) = ships.split_at_mut(b);
    (&mut left[a], &mut right[0])
}

#[cfg(test)]
fn debris_pair_mut(
    debris: &mut [DebrisState],
    a: usize,
    b: usize,
) -> (&mut DebrisState, &mut DebrisState) {
    assert!(a < b);
    let (left, right) = debris.split_at_mut(b);
    (&mut left[a], &mut right[0])
}

#[cfg(test)]
fn detect_body_collisions(state: &SpacewarsState) -> Vec<BodyCollision> {
    select_body_contacts(state)
        .into_iter()
        .map(|contact| BodyCollision {
            ship: contact.ship,
            body: contact.body,
        })
        .collect()
}

#[cfg(test)]
fn resolve_body_collisions(state: &mut SpacewarsState) -> CollisionEvents {
    let contacts = select_body_contacts(state);
    let mut events = CollisionEvents {
        body_collisions: Vec::new(),
        spaceport_contacts: Vec::new(),
    };

    for contact in &contacts {
        events.body_collisions.push(BodyCollision {
            ship: contact.ship,
            body: contact.body,
        });

        if let Some(spaceport) = contact.spaceport {
            let docking_anchor = state
                .planets
                .get(spaceport.planet)
                .map_or(spaceport.bounds.center, spaceport_docking_anchor);
            let spaceport_velocity = state
                .planets
                .get(spaceport.planet)
                .map_or(Vec2::ZERO, |planet| {
                    planet_surface_velocity(planet, docking_anchor)
                });
            resolve_spaceport_contact(
                &mut state.ships[contact.ship],
                docking_anchor,
                spaceport_velocity,
            );
            events.spaceport_contacts.push(SpaceportContact {
                ship: contact.ship,
                planet: spaceport.planet,
                phase: SpaceportContactPhase::Touchdown,
            });
        } else {
            let (ship_position, ship_color, damage, intercept, flack_dir) = {
                let ship = &mut state.ships[contact.ship];
                resolve_ship_body_collision(
                    ship,
                    contact.body_position,
                    contact.body_radius,
                    contact.ship_radius,
                );
                let damage = apply_body_collision_damage(ship);
                let collision_dir = (contact.body_position - ship.position).normalized();
                let intercept = contact.body_position - collision_dir * contact.body_radius;
                (ship.position, ship.color, damage, intercept, collision_dir)
            };
            spawn_impact_particles(
                state,
                flack_dir,
                ship_position,
                intercept,
                ship_color,
                damage,
                5.0,
                0x51B0_D000 ^ contact.ship as u64 ^ ((contact.body_order as u64) << 16),
            );
        }
    }

    events
}

#[cfg(test)]
fn select_body_contacts(state: &SpacewarsState) -> Vec<BodyContact> {
    let contacts = detect_body_contacts(state);
    let mut selected = Vec::new();

    for ship in 0..state.ships.len() {
        let contact = contacts
            .iter()
            .copied()
            .filter(|contact| contact.ship == ship)
            .max_by(|a, b| {
                a.overlap
                    .total_cmp(&b.overlap)
                    .then_with(|| b.body_order.cmp(&a.body_order))
            });

        if let Some(contact) = contact {
            selected.push(contact);
        }
    }

    selected
}

#[cfg(test)]
fn detect_body_contacts(state: &SpacewarsState) -> Vec<BodyContact> {
    let bodies = body_physics(state);
    let mut contacts = Vec::new();

    for (ship_index, ship) in state.ships.iter().enumerate() {
        let triangles = ship_triangles(ship);
        let ship_low_circle = ship_low_bounds(&triangles);
        let ship_low = Bounds2::Circle(ship_low_circle);
        let ship_high = Bounds2::List(ship_high_bounds(&triangles));

        for body in &bodies {
            // Launching ships temporarily ignore their own planet while they
            // clear the outward pad corridor.
            if matches!(
                body.id,
                BodyId::Planet(planet)
                    if ship
                        .spaceport_ejection
                        .is_some_and(|ejection| ejection.planet == planet)
            ) {
                continue;
            }

            let body_intersection = ship_low.intersects(&Bounds2::Circle(body.low))
                && ship_high.intersects(&Bounds2::Circle(body.high));
            let spaceport = body.spaceport.filter(|spaceport| {
                spaceport_accepts_ship(state, ship_index, spaceport.planet)
                    && ship_high.intersects(&Bounds2::Circle(spaceport.bounds))
            });
            if !body_intersection && spaceport.is_none() {
                continue;
            }

            contacts.push(BodyContact {
                ship: ship_index,
                body: body.id,
                body_order: body.order,
                body_position: body.position,
                body_radius: body.radius,
                ship_radius: ship_low_circle.radius,
                overlap: (ship_low_circle.radius + body.radius
                    - ship_low_circle.center.distance_to(body.position))
                .max(0.0),
                spaceport,
            });
        }
    }

    contacts
}

fn spaceport_accepts_ship(state: &SpacewarsState, ship_index: usize, planet_index: usize) -> bool {
    if !state.terrain.supported(planet_index) {
        return false;
    }
    let ship = &state.ships[ship_index];
    if ship.spaceport_reentry_lockout > 0.0 {
        return false;
    }
    if ship.form != ShipForm::EscapePod {
        return true;
    }

    state
        .planets
        .get(planet_index)
        .is_some_and(|planet| planet.owner_id == Some(ship.owner_id))
}

#[cfg(test)]
fn resolve_ship_body_collision(
    ship: &mut ShipState,
    body_position: Vec2,
    body_radius: f32,
    ship_radius: f32,
) {
    let normal = collision_normal(ship.position, body_position);
    ship.position = body_position + normal * (ship_radius + body_radius);
    ship.velocity = reflect_inward_velocity(ship.velocity, normal, PLANET_ELASTICITY);
}

#[cfg(test)]
fn resolve_debris_body_collision(debris: &mut DebrisState, body_position: Vec2, body_radius: f32) {
    let normal = collision_normal(debris.position, body_position);
    debris.position = body_position + normal * (debris.radius + body_radius);
    debris.velocity = reflect_inward_velocity(debris.velocity, normal, PLANET_ELASTICITY);
}

#[cfg(test)]
fn reflect_inward_velocity(velocity: Vec2, normal: Vec2, elasticity: f32) -> Vec2 {
    let normal_velocity = velocity.dot(normal);
    if normal_velocity >= 0.0 {
        velocity
    } else {
        (velocity - normal * (2.0 * normal_velocity)) * elasticity
    }
}

#[cfg(test)]
fn apply_body_collision_damage(ship: &mut ShipState) -> f32 {
    let damage = ship.velocity.length() * PLANET_DAMAGE_SCALAR;
    ship.translate_life_with_impulse(-damage, ship.direction * -damage);
    damage
}

fn resolve_spaceport_contact(
    ship: &mut ShipState,
    spaceport_center: Vec2,
    spaceport_velocity: Vec2,
) {
    let offset = spaceport_center - ship.position;
    let relative_velocity = ship.velocity - spaceport_velocity;
    ship.velocity = spaceport_velocity + relative_velocity * SPACEPORT_DAMPING;
    ship.velocity += offset * (SPACEPORT_PULL_SCALE / ship.mass());
}

/// Process contacts saved by the previous physics tick before movement and weapons update.
fn update_spaceports(state: &mut SpacewarsState, dt: f32) {
    let occupancies = (0..state.planets.len())
        .map(|planet| spaceport_occupancy(state, planet))
        .collect::<Vec<_>>();
    let mut planet_counts_dirty = false;

    for (planet_index, occupancy) in occupancies.into_iter().enumerate() {
        let firing_ships = occupancy
            .ships
            .iter()
            .copied()
            .filter(|ship| {
                state
                    .ships
                    .get(*ship)
                    .is_some_and(|ship| ship.laser_firing || ship.cannon_firing)
            })
            .collect::<Vec<_>>();
        // Releasing here moves the muzzle beyond the planet before this tick spawns weapons.
        if !firing_ships.is_empty() {
            eject_ships_from_spaceport(state, planet_index, &firing_ships);
            let planet = &mut state.planets[planet_index];
            planet.previous_docked_ship = None;
            planet.dock_contest_time = 0.0;
            decay_planet_capture(planet, dt);
            continue;
        }

        if spaceport_is_contested(state, &occupancy) {
            let should_eject = {
                let planet = &mut state.planets[planet_index];
                planet.previous_docked_ship = None;
                planet.dock_contest_time += dt;
                decay_planet_capture(planet, dt);
                planet.dock_contest_time >= SPACEPORT_CONTEST_EJECT_DELAY_SECS
            };
            if should_eject {
                eject_ships_from_spaceport(state, planet_index, &occupancy.ships);
                state.planets[planet_index].dock_contest_time = 0.0;
            }
            continue;
        }

        state.planets[planet_index].dock_contest_time = 0.0;

        if let Some(&ship_index) = occupancy.ships.first() {
            let ship_owner_id = state.ships[ship_index].owner_id;
            let owned_by_ship = state.planets[planet_index]
                .owner_id
                .is_some_and(|owner| state.same_side(owner, ship_owner_id));
            if !owned_by_ship && !occupancy.owner_pods.is_empty() {
                eject_ships_from_spaceport(state, planet_index, &occupancy.owner_pods);
            }

            let landed_continuously =
                state.planets[planet_index].previous_docked_ship == Some(ship_index);
            state.planets[planet_index].previous_docked_ship = Some(ship_index);

            if owned_by_ship {
                decay_planet_capture(&mut state.planets[planet_index], dt);
                if landed_continuously {
                    state.ships[ship_index].heal(OWNED_SPACEPORT_HEAL_PER_SEC * dt);
                }
            } else {
                planet_counts_dirty |= advance_planet_capture(
                    &mut state.planets[planet_index],
                    ship_owner_id,
                    landed_continuously,
                    dt,
                );
            }
            continue;
        }

        if let Some(&pod_index) = occupancy.owner_pods.first() {
            let landed_continuously =
                state.planets[planet_index].previous_docked_ship == Some(pod_index);
            state.planets[planet_index].previous_docked_ship = Some(pod_index);
            decay_planet_capture(&mut state.planets[planet_index], dt);

            if landed_continuously {
                let rebuild_progress = {
                    let planet = &mut state.planets[planet_index];
                    planet.building_new_ship_time += dt;
                    planet.building_new_ship_time / POD_REBUILD_SECS
                };
                state.ships[pod_index].set_escape_pod_rebuild_progress(rebuild_progress);

                if rebuild_progress >= 1.0 {
                    state.planets[planet_index].building_new_ship_time = 0.0;
                    state.ships[pod_index].restore_from_escape_pod();
                }
            }
            continue;
        }

        let planet = &mut state.planets[planet_index];
        planet.previous_docked_ship = None;
        decay_planet_capture(planet, dt);
    }

    if planet_counts_dirty {
        refresh_player_planet_counts(state);
    }
}

fn spaceport_occupancy(state: &SpacewarsState, planet_index: usize) -> SpaceportOccupancy {
    let Some(planet) = state.planets.get(planet_index) else {
        return SpaceportOccupancy::default();
    };
    let mut occupancy = SpaceportOccupancy::default();

    for contact in state.spaceport_contacts.iter().filter(|contact| {
        contact.planet == planet_index && contact.phase == SpaceportContactPhase::Landed
    }) {
        let Some(ship) = state.ships.get(contact.ship) else {
            continue;
        };
        if ship.spaceport_reentry_lockout > 0.0 {
            continue;
        }

        match ship.form {
            ShipForm::Ship => occupancy.ships.push(contact.ship),
            ShipForm::EscapePod
                if planet
                    .owner_id
                    .is_some_and(|owner| state.same_side(owner, ship.owner_id)) =>
            {
                occupancy.owner_pods.push(contact.ship);
            }
            ShipForm::EscapePod => {}
        }
    }

    let ship_key = |ship_index: &usize| (state.ships[*ship_index].owner_id, *ship_index);
    occupancy.ships.sort_by_key(ship_key);
    occupancy.ships.dedup();
    occupancy.owner_pods.sort_by_key(ship_key);
    occupancy.owner_pods.dedup();
    occupancy
}

fn spaceport_is_contested(state: &SpacewarsState, occupancy: &SpaceportOccupancy) -> bool {
    let Some(first) = occupancy.ships.first() else {
        return false;
    };
    let first_owner = state.ships[*first].owner_id;
    occupancy
        .ships
        .iter()
        .skip(1)
        .any(|ship| !state.same_side(state.ships[*ship].owner_id, first_owner))
}

fn spaceport_status(state: &SpacewarsState, planet_index: usize) -> SpaceportStatus {
    let occupancy = spaceport_occupancy(state, planet_index);
    if spaceport_is_contested(state, &occupancy) {
        SpaceportStatus::Contested
    } else if let Some(ship) = occupancy.ships.first().or(occupancy.owner_pods.first()) {
        SpaceportStatus::Active(*ship)
    } else {
        SpaceportStatus::Empty
    }
}

fn decay_planet_capture(planet: &mut PlanetState, dt: f32) {
    planet.taking_ownership_time =
        (planet.taking_ownership_time - dt * PLANET_CAPTURE_DECAY_RATE).max(0.0);
    if planet.taking_ownership_time <= REALLY_SMALL {
        planet.taking_ownership_time = 0.0;
        planet.capturing_player_id = None;
    }
}

fn advance_planet_capture(
    planet: &mut PlanetState,
    player: usize,
    landed_continuously: bool,
    dt: f32,
) -> bool {
    if planet.capturing_player_id != Some(player) {
        planet.capturing_player_id = Some(player);
        planet.taking_ownership_time = 0.0;
        return false;
    }
    if !landed_continuously {
        return false;
    }

    planet.taking_ownership_time += dt;
    if planet.taking_ownership_time < PLANET_CAPTURE_SECS {
        return false;
    }

    planet.owner_id = Some(player);
    planet.capturing_player_id = None;
    planet.taking_ownership_time = 0.0;
    planet.building_new_ship_time = 0.0;
    true
}

fn eject_ships_from_spaceport(
    state: &mut SpacewarsState,
    planet_index: usize,
    ship_indices: &[usize],
) {
    let Some(planet) = state.planets.get(planet_index).copied() else {
        return;
    };
    let port_center = spaceport_docking_anchor(&planet);
    let outward_offset = port_center - planet.position;
    let outward = if outward_offset.length_squared() <= REALLY_SMALL {
        Vec2::X
    } else {
        outward_offset.normalized()
    };
    let mut ships = ship_indices
        .iter()
        .copied()
        .filter(|ship| *ship < state.ships.len())
        .collect::<Vec<_>>();
    // Stable owner ordering makes the separation independent of collision iteration order.
    ships.sort_by_key(|ship| (state.ships[*ship].owner_id, *ship));
    ships.dedup();
    let ship_count = ships.len();

    for (rank, ship_index) in ships.into_iter().enumerate() {
        let side = if ship_count <= 1 {
            0.0
        } else {
            rank as f32 * 2.0 / (ship_count - 1) as f32 - 1.0
        };
        let ship = &mut state.ships[ship_index];
        let bounds = ship_low_bounds(&ship_triangles(ship));
        let clearance_radius = spaceport_launch_clearance_radius(&planet, bounds);
        let outward_distance = (bounds.center - planet.position).dot(outward);
        let distance_to_clear = (clearance_radius - outward_distance).max(0.0);
        let target_outward_speed = (distance_to_clear / SPACEPORT_EJECT_TARGET_SECS)
            .clamp(SPACEPORT_EJECT_SPEED, SPACEPORT_EJECT_MAX_SPEED);

        ship.queued_laser_fire |= ship.laser_firing;
        ship.queued_cannon_fire |= ship.cannon_firing;
        ship.laser_beam = None;
        ship.spaceport_ejection = Some(SpaceportEjection {
            planet: planet_index,
            outward,
            target_outward_speed,
            minimum_tangential_speed: side * SPACEPORT_EJECT_TANGENTIAL_SPEED,
            elapsed: 0.0,
        });
        ship.spaceport_reentry_lockout = SPACEPORT_REENTRY_LOCKOUT_SECS;
        ship.maintain_spaceport_ejection_velocity();
    }
}

fn finish_spaceport_ejections(state: &mut SpacewarsState, dt: f32) {
    for ship_index in 0..state.ships.len() {
        let Some(mut ejection) = state.ships[ship_index].spaceport_ejection else {
            continue;
        };
        let Some(planet) = state.planets.get(ejection.planet).copied() else {
            state.ships[ship_index].spaceport_ejection = None;
            continue;
        };

        ejection.elapsed += dt;
        let ship = &mut state.ships[ship_index];
        ship.maintain_spaceport_ejection_velocity();
        let bounds = ship_low_bounds(&ship_triangles(ship));
        let clearance_radius = spaceport_launch_clearance_radius(&planet, bounds);
        let cleared = bounds.center.distance_to(planet.position) >= clearance_radius;

        if cleared {
            ship.spaceport_ejection = None;
            ship.spaceport_reentry_lockout = SPACEPORT_REENTRY_LOCKOUT_SECS;
            continue;
        }

        if ejection.elapsed >= SPACEPORT_EJECT_TIMEOUT_SECS {
            // Preserve lateral travel and correct only the remaining outward clearance.
            let tangent = ejection
                .outward
                .rotate_radians(core::f32::consts::FRAC_PI_2);
            let tangential_offset = (bounds.center - planet.position).dot(tangent);
            let target_center =
                planet.position + ejection.outward * clearance_radius + tangent * tangential_offset;
            ship.position += target_center - bounds.center;
            ship.spaceport_ejection = None;
            ship.spaceport_reentry_lockout = SPACEPORT_REENTRY_LOCKOUT_SECS;
            continue;
        }

        ship.spaceport_ejection = Some(ejection);
    }
}

fn spaceport_launch_clearance_radius(planet: &PlanetState, ship_bounds: Circle) -> f32 {
    let physical_clearance =
        planet.radius * BODY_BOUNDS_RADIUS_SCALE + ship_bounds.radius + SPACEPORT_EJECT_MARGIN;
    let pad_clearance = planet.radius + SPACEPORT_PAD_OUTER_REACH + SPACEPORT_EJECT_MARGIN;
    physical_clearance.max(pad_clearance)
}

fn refresh_player_planet_counts(state: &mut SpacewarsState) {
    for player in &mut state.players {
        player.planet_count = state
            .planets
            .iter()
            .filter(|planet| planet.owner_id == Some(player.id))
            .count();
    }
}

fn reconcile_rover_deployments(state: &mut SpacewarsState, dt: f32) {
    if state.rover_builds.len() > state.planets.len() {
        state.rover_builds.truncate(state.planets.len());
    } else {
        state
            .rover_builds
            .resize(state.planets.len(), RoverBuildState::default());
    }

    let retired = state
        .rovers
        .iter()
        .copied()
        .filter(|rover| {
            state
                .planets
                .get(rover.planet)
                .map(|planet| {
                    planet.radius < ROVER_MIN_PLANET_RADIUS
                        || planet.owner_id != Some(rover.owner_id)
                })
                .unwrap_or(true)
        })
        .collect::<Vec<_>>();
    let mut fragments = Vec::new();
    for rover in &retired {
        fragments.extend(rover_breakup_fragments_for_state(
            state,
            rover,
            0x5C07_71E0 ^ rover.id,
        ));
    }
    if !retired.is_empty() {
        let retired_ids = retired
            .iter()
            .map(|rover| rover.id)
            .collect::<BTreeSet<_>>();
        state
            .rovers
            .retain(|rover| !retired_ids.contains(&rover.id));
        state.debris.extend(fragments);
    }

    let mut deployed_planets = state
        .rovers
        .iter()
        .map(|rover| rover.planet)
        .collect::<BTreeSet<_>>();
    let progress_delta = if dt.is_finite() && dt > 0.0 {
        dt / ROVER_BUILD_SECS
    } else {
        0.0
    };
    for planet_index in 0..state.planets.len() {
        let planet = state.planets[planet_index];
        let eligible_owner = planet.owner_id.filter(|owner| {
            *owner < state.players.len()
                && planet.radius >= ROVER_MIN_PLANET_RADIUS
                && state.terrain.supported(planet_index)
        });
        let build = &mut state.rover_builds[planet_index];
        if build.owner_id != eligible_owner {
            *build = RoverBuildState {
                owner_id: eligible_owner,
                progress: 0.0,
            };
        }

        let Some(owner_id) = eligible_owner else {
            continue;
        };
        if deployed_planets.contains(&planet_index) {
            build.progress = 1.0;
            continue;
        }

        build.progress = (build.progress.clamp(0.0, 1.0) + progress_delta).min(1.0);
        if build.progress >= 1.0 - ROVER_BUILD_COMPLETION_EPSILON {
            build.progress = 1.0;
            deployed_planets.insert(planet_index);
            state.rovers.push(RoverState::new(
                planet_index as u64,
                planet_index,
                owner_id,
                state.tick,
            ));
        }
    }
    state.rovers.sort_unstable_by_key(|rover| rover.id);
}

fn handle_rover_deaths(state: &mut SpacewarsState) {
    let dead = state
        .rovers
        .iter()
        .copied()
        .filter(|rover| rover.dead)
        .collect::<Vec<_>>();
    if dead.is_empty() {
        return;
    }

    let mut fragments = Vec::new();
    for rover in &dead {
        fragments.extend(rover_breakup_fragments_for_state(
            state,
            rover,
            0xDEAD_7000 ^ rover.id,
        ));
        if let Some(build) = state.rover_builds.get_mut(rover.planet) {
            let owner_id = state
                .planets
                .get(rover.planet)
                .and_then(|planet| planet.owner_id)
                .filter(|owner| *owner < state.players.len());
            *build = RoverBuildState {
                owner_id,
                progress: 0.0,
            };
        }
    }

    let dead_ids = dead.iter().map(|rover| rover.id).collect::<BTreeSet<_>>();
    state.rovers.retain(|rover| !dead_ids.contains(&rover.id));
    state.debris.extend(fragments);
}

/// Break each failed tank into six ownerless fragments that inherit its motion
/// and share its mass. Outpost wrecks wait for the other debris to be counted.
fn handle_tank_deaths(
    state: &mut SpacewarsState,
    pilots: &mut [surface_sortie::SurfacePilot],
) -> Vec<DebrisState> {
    let mut outpost_wrecks = Vec::new();
    let wrecks = state.physics.tanks.remove_failed(&mut state.physics.world);
    state.tank_losses = wrecks.iter().map(|wreck| wreck.loss).collect();
    for wreck in wrecks {
        let Some(bodies) = wreck.bodies else {
            continue;
        };
        // Break up the wheel hubs. A square spanning the full tire overlaps
        // the low chassis and kicks its fragments up as they separate.
        let mut pieces = physics::tank_spec();
        pieces.wheel_radius *= 0.5;
        let fragments = rover_breakup_fragments(
            &pieces,
            bodies.map(|(motion, mass)| (motion, Some(mass))),
            tank_color(state, wreck.loss.allegiance),
            None,
            state.seed,
            state.tick,
            0xDEAD_7A4C ^ wreck.loss.id.entity(),
        );
        // Wreckage enters Rapier next step. Let the actual occupant test the
        // six new shapes before committing its release and these pieces.
        if let Some(pilot) = pilots
            .iter_mut()
            .find(|pilot| pilot.tank() == Some(wreck.loss.id))
        {
            pilot.pending_wreck = fragments;
        } else if wreck.loss.phase.site().is_some() {
            outpost_wrecks.extend(fragments);
        } else {
            state.debris.extend(fragments);
        }
    }
    outpost_wrecks
}

fn update_rover_patrol(state: &mut SpacewarsState) {
    let intents = state
        .rovers
        .iter()
        .map(|rover| {
            SpacewarsScenario::observe_rover(state, rover.id)
                .map(rover_patrol_intent)
                .unwrap_or_default()
        })
        .collect::<Vec<_>>();
    for (rover, intent) in state.rovers.iter_mut().zip(intents) {
        rover.intent = intent;
    }
}

fn rover_patrol_intent(observation: RoverObservation) -> RoverIntent {
    if observation.grounded_wheels == 0 {
        return RoverIntent::default();
    }

    let direction = if observation.owner_id.is_multiple_of(2) {
        1.0
    } else {
        -1.0
    };
    let directed_speed = observation.surface_relative_speed * direction;
    if directed_speed > ROVER_PATROL_SPEED + 1.0 {
        return RoverIntent {
            throttle: 0.0,
            brake: true,
        };
    }
    RoverIntent {
        throttle: direction
            * ((ROVER_PATROL_SPEED - directed_speed) / ROVER_PATROL_SPEED_ERROR_SCALE)
                .clamp(0.0, 1.0),
        brake: false,
    }
}

fn collision_normal(ship_position: Vec2, body_position: Vec2) -> Vec2 {
    let offset = ship_position - body_position;
    if offset.length() == 0.0 {
        Vec2::X
    } else {
        offset.normalized()
    }
}

fn body_physics(state: &SpacewarsState) -> Vec<BodyPhysics> {
    let mut bodies = Vec::new();

    bodies.extend(
        state
            .planets
            .iter()
            .enumerate()
            .map(|(index, planet)| BodyPhysics {
                id: BodyId::Planet(index),
                order: index,
                position: planet.position,
                radius: planet.radius,
                #[cfg(test)]
                mass: planet.mass,
                #[cfg(test)]
                low: body_circle(planet.position, planet.radius),
                high: body_circle(planet.position, planet.radius),
                #[cfg(test)]
                spaceport: Some(spaceport_physics(index, planet)),
            }),
    );

    if let Some(sun) = state.sun {
        bodies.push(BodyPhysics {
            id: BodyId::Sun,
            order: bodies.len(),
            position: sun.position,
            radius: sun.radius,
            #[cfg(test)]
            mass: sun.mass,
            #[cfg(test)]
            low: body_circle(sun.position, sun.radius),
            high: body_circle(sun.position, sun.radius),
            #[cfg(test)]
            spaceport: None,
        });
    }

    bodies
}

fn body_circle(position: Vec2, radius: f32) -> Circle {
    Circle::new(position, radius * BODY_BOUNDS_RADIUS_SCALE)
}

fn debris_bounds(debris: &DebrisState) -> Circle {
    Circle::new(debris.position, debris.radius)
}

#[cfg(test)]
fn spaceport_physics(planet: usize, state: &PlanetState) -> SpaceportPhysics {
    SpaceportPhysics {
        planet,
        bounds: polygon_bound(&spaceport_points(state)),
    }
}

fn polygon_bound(points: &[Vec2]) -> Circle {
    let center = polygon_center(points);
    let area = polygon_area(center, points);
    Circle::new(center, (area * 0.99 / core::f32::consts::PI).sqrt())
}

fn polygon_center(points: &[Vec2]) -> Vec2 {
    points
        .iter()
        .copied()
        .fold(Vec2::ZERO, |sum, point| sum + point)
        / points.len() as f32
}

fn center_triangle(points: [Vec2; 3]) -> [Vec2; 3] {
    let center = polygon_center(&points);
    points.map(|point| point - center)
}

fn polygon_area(center: Vec2, points: &[Vec2]) -> f32 {
    if points.len() < 3 {
        return 1.0;
    }

    let mut area = 0.0;
    for index in 0..points.len() - 1 {
        area += triangle_area(center, points[index], points[index + 1]);
    }
    area + triangle_area(center, points[0], points[points.len() - 1])
}

fn triangle_area(a: Vec2, b: Vec2, c: Vec2) -> f32 {
    let ab = a.distance_to(b);
    let bc = b.distance_to(c);
    let ca = c.distance_to(a);
    let s = (ab + bc + ca) * 0.5;
    (s * (s - ab) * (s - bc) * (s - ca)).sqrt()
}

fn spaceport_points(planet: &PlanetState) -> Vec<Vec2> {
    let local = spaceport_local_points(planet.radius);
    local
        .into_iter()
        .map(|point| planet.position + point.rotate_radians(planet.wrapper_angle))
        .collect()
}

#[cfg(test)]
fn spaceport_center(planet: &PlanetState) -> Vec2 {
    polygon_center(&spaceport_points(planet))
}

fn spaceport_docking_anchor(planet: &PlanetState) -> Vec2 {
    planet.position
        + Vec2::from_radians(planet.wrapper_angle) * (planet.radius + SPACEPORT_LANDING_CLEARANCE)
}

fn spaceport_local_points(planet_radius: f32) -> Vec<Vec2> {
    let inner_radius = planet_radius * BODY_BOUNDS_RADIUS_SCALE;
    let outer_radius = planet_radius + SPACEPORT_PAD_OUTER_REACH;
    let half_width = (planet_radius * SPACEPORT_PAD_RADIUS_WIDTH_SCALE)
        .clamp(SPACEPORT_PAD_MIN_HALF_WIDTH, SPACEPORT_PAD_MAX_HALF_WIDTH);

    vec![
        Vec2::new(inner_radius, -half_width),
        Vec2::new(outer_radius, -half_width),
        Vec2::new(outer_radius, half_width),
        Vec2::new(inner_radius, half_width),
    ]
}

fn ship_low_bounds(triangles: &[[Vec2; 3]]) -> Circle {
    let center = triangles
        .iter()
        .copied()
        .max_by(|a, b| {
            polygon_area(polygon_center(a), a).total_cmp(&polygon_area(polygon_center(b), b))
        })
        .map(|triangle| triangle_low_bound(triangle).center)
        .unwrap_or(Vec2::ZERO);
    let radius = triangles
        .iter()
        .map(|triangle| {
            let bounds = triangle_low_bound(*triangle);
            center.distance_to(bounds.center) + bounds.radius
        })
        .fold(0.0, f32::max);

    Circle::new(center, radius)
}

fn ship_high_bounds(triangles: &[[Vec2; 3]]) -> BoundsList {
    let mut bounds = BoundsList::new();
    for triangle in triangles {
        bounds.extend(triangle_high_bounds(*triangle));
    }
    bounds
}

fn ship_triangles(ship: &ShipState) -> Vec<[Vec2; 3]> {
    let transform = ship_transform(ship);
    if ship.form == ShipForm::EscapePod {
        return POD_TRIANGLES
            .map(|triangle| transform_points(transform, triangle))
            .to_vec();
    }

    vec![
        transform_points(
            transform,
            rotate_points(SHIP_LEFT_WING, SHIP_WING_PIVOT, ship.wing_theta),
        ),
        transform_points(
            transform,
            rotate_points(SHIP_RIGHT_WING, SHIP_WING_PIVOT, -ship.wing_theta),
        ),
        transform_points(transform, SHIP_WING_MOUNT),
        transform_points(transform, SHIP_THRUSTER),
        transform_points(transform, SHIP_BODY),
        transform_points(transform, SHIP_LASER),
    ]
}

fn ship_mount_center(ship: &ShipState) -> Vec2 {
    if ship.form == ShipForm::EscapePod {
        return triangle_low_bound(transform_points(ship_transform(ship), POD_LASER)).center;
    }

    triangle_low_bound(ship_triangles(ship)[SHIP_LASER_TRIANGLE_INDEX]).center
}

fn ship_thruster_center(ship: &ShipState) -> Vec2 {
    let thruster = if ship.form == ShipForm::EscapePod {
        POD_THRUSTER
    } else {
        SHIP_THRUSTER
    };
    triangle_low_bound(transform_points(ship_transform(ship), thruster)).center
}

fn ship_wing_centers(ship: &ShipState) -> (Vec2, Vec2) {
    let transform = ship_transform(ship);
    let left = rotate_points(SHIP_LEFT_WING, SHIP_WING_PIVOT, ship.wing_theta);
    let right = rotate_points(SHIP_RIGHT_WING, SHIP_WING_PIVOT, -ship.wing_theta);

    (
        triangle_low_bound(transform_points(transform, left)).center,
        triangle_low_bound(transform_points(transform, right)).center,
    )
}

fn transform_points(transform: Transform2, points: [Vec2; 3]) -> [Vec2; 3] {
    points.map(|point| transform.transform_point(point))
}

impl PlanetState {
    fn update_orbit(&mut self, sun_position: Vec2, dt: f32) {
        self.update_orbit_with(sun_position, dt, Vec2::from_radians);
    }

    fn update_orbit_with(&mut self, sun_position: Vec2, dt: f32, radial: impl FnOnce(f32) -> Vec2) {
        self.orbit_angle += self.orbit_omega * dt;
        self.wrapper_angle += self.wrapper_omega * dt;
        self.position = sun_position + radial(self.orbit_angle) * self.orbit_radius;
    }
}

fn planet_surface_velocity(planet: &PlanetState, world_position: Vec2) -> Vec2 {
    let orbit_offset = Vec2::from_radians(planet.orbit_angle) * planet.orbit_radius;
    let orbit_velocity =
        orbit_offset.rotate_radians(core::f32::consts::FRAC_PI_2) * planet.orbit_omega;
    let surface_offset = world_position - planet.position;
    let spin_velocity =
        surface_offset.rotate_radians(core::f32::consts::FRAC_PI_2) * planet.wrapper_omega;
    orbit_velocity + spin_velocity
}

#[derive(Debug, Clone, Copy)]
struct ShipObservationFrame {
    origin: Vec2,
    right: Vec2,
    forward: Vec2,
}

#[derive(Debug, Clone, Copy)]
struct RankedHazardObservation {
    distance_squared: f32,
    observation: HazardObservationV1,
}

impl PartialEq for RankedHazardObservation {
    fn eq(&self, other: &Self) -> bool {
        self.distance_squared
            .total_cmp(&other.distance_squared)
            .is_eq()
            && self.observation.id == other.observation.id
    }
}

impl Eq for RankedHazardObservation {}

impl PartialOrd for RankedHazardObservation {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for RankedHazardObservation {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.distance_squared
            .total_cmp(&other.distance_squared)
            .then_with(|| self.observation.id.cmp(&other.observation.id))
    }
}

impl ShipObservationFrame {
    fn new(ship: &ShipState) -> Self {
        let forward = if ship.direction.length_squared() > REALLY_SMALL {
            ship.direction.normalized()
        } else {
            Vec2::Y
        };
        Self {
            origin: ship.position,
            right: forward.rotate_radians(-core::f32::consts::FRAC_PI_2),
            forward,
        }
    }

    fn position(self, world_position: Vec2) -> Vec2 {
        self.vector(world_position - self.origin)
    }

    fn vector(self, world_vector: Vec2) -> Vec2 {
        Vec2::new(world_vector.dot(self.right), world_vector.dot(self.forward))
    }
}

fn normalized_life_fraction(life: f32, life_max: f32) -> f32 {
    if life_max > 0.0 {
        (life / life_max).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

impl DebrisState {
    pub fn new(
        kind: DebrisKind,
        position: Vec2,
        velocity: Vec2,
        radius: f32,
        damage_scalar: f32,
        color: Color,
    ) -> Self {
        let life = debris_mass(radius) * 0.5;
        Self {
            kind,
            position,
            velocity,
            radius,
            base_radius: radius,
            breakup_radius: radius,
            fragment_shape: None,
            rotation_radians: 0.0,
            omega: 0.0,
            damage_scalar,
            chip_damage: 0.0,
            chip_count: 0,
            life,
            life_max: life,
            dead: false,
            fragmented: false,
            color,
            owner_id: None,
            spawn_tick: 0,
            rail_launched: false,
            inertial_mass: None,
            physics_id: 0,
            shot: false,
            blast: None,
            tank_round: None,
        }
    }

    pub fn new_shell(
        owner_id: usize,
        spawn_tick: u64,
        position: Vec2,
        velocity: Vec2,
        rotation_radians: f32,
    ) -> Self {
        // A shell's hits are its shot's, so its contacts do no damage of their
        // own.
        let mut shell = Self::new(
            DebrisKind::Shell,
            position,
            velocity,
            CANNON_SHELL_RADIUS,
            0.0,
            Color::DIM_GREY,
        );
        shell.rotation_radians = rotation_radians;
        shell.omega = CANNON_SHELL_OMEGA;
        shell.life = 1.0;
        shell.life_max = 1.0;
        shell.owner_id = Some(owner_id);
        shell.spawn_tick = spawn_tick;
        shell
    }

    /// A round from the cannon of the tank `round` names, fired at
    /// `spawn_tick` from `position`: a shell of the shared cannon's round's
    /// size and mass that carries its payload. No seat owns it, and its hits
    /// name its tank's side.
    pub(crate) fn new_tank_round(
        round: tanks::TankRound,
        spawn_tick: u64,
        position: Vec2,
        velocity: Vec2,
    ) -> Self {
        // A round's hits are its shot's, as a shell's are.
        let mut shell = Self::new(
            DebrisKind::Shell,
            position,
            velocity,
            cannon::ROUND_RADIUS,
            0.0,
            Color::DIM_GREY,
        );
        shell.omega = CANNON_SHELL_OMEGA;
        shell.life = 1.0;
        shell.life_max = 1.0;
        shell.spawn_tick = spawn_tick;
        shell.inertial_mass = Some(cannon::ROUND_MASS);
        shell.blast = Some(cannon::BLAST);
        shell.tank_round = Some(round);
        shell
    }

    /// This piece's identity, which no other piece in its world takes. None
    /// until the world has given the piece a body.
    pub fn id(&self) -> Option<DebrisId> {
        DebrisId::from_value(self.physics_id)
    }

    /// The side a shell's hits name: the side of the tank whose round it is,
    /// or the player in its owner's seat.
    pub fn side(&self) -> Option<Allegiance> {
        match self.tank_round {
            Some(round) => Some(round.allegiance),
            None => self
                .owner_id
                .and_then(PlayerId::from_index)
                .map(Allegiance::Player),
        }
    }

    /// The seat a shell's hits count for in the match rules: its owner's, or
    /// the seat of the player whose tank fired it.
    pub fn seat(&self) -> Option<usize> {
        match self.tank_round {
            Some(round) => match round.allegiance {
                Allegiance::Player(player) => Some(player.index()),
                Allegiance::Government(_) => None,
            },
            None => self.owner_id,
        }
    }

    pub fn new_fragment(
        position: Vec2,
        local_shape: [Vec2; 3],
        velocity: Vec2,
        omega: f32,
        color: Color,
    ) -> Self {
        let radius = triangle_low_bound(local_shape).radius.max(1.0);
        let mut fragment = Self::new(
            DebrisKind::Fragment,
            position,
            velocity,
            radius,
            BREAKUP_FRAGMENT_DAMAGE_SCALAR,
            color,
        );
        fragment.fragment_shape = Some(local_shape);
        fragment.omega = omega;
        fragment
    }

    /// What the body weighs now. A body weighed by its size wears away with
    /// it, and so do chips, breakup pieces, and custom-mass asteroids. A round
    /// keeps its set mass.
    pub fn mass(self) -> f32 {
        match self.inertial_mass {
            // The ratio first, so that a piece or custom-mass asteroid that
            // hasn't worn weighs exactly its share.
            Some(mass) if matches!(self.kind, DebrisKind::Fragment | DebrisKind::Asteroid) => {
                mass * (self.radius / self.base_radius)
            }
            Some(mass) => mass,
            None => debris_mass(self.radius),
        }
    }

    #[cfg(test)]
    pub fn update(&mut self, dt: f32) {
        self.rotation_radians += self.omega * dt;
        self.position += self.velocity * dt;
    }

    pub fn translate_life(&mut self, delta: f32) {
        if delta < 0.0 && self.kind == DebrisKind::Asteroid {
            self.apply_asteroid_damage(-delta);
            return;
        }

        if delta < 0.0 {
            self.breakup_radius = self.radius;
        }
        self.life += delta;
        self.update_size();
    }

    fn apply_damage(&mut self, amount: f32) -> u8 {
        if amount <= 0.0 || self.dead {
            return 0;
        }

        if self.kind == DebrisKind::Asteroid {
            self.apply_asteroid_damage(amount)
        } else {
            self.translate_life(-amount);
            0
        }
    }

    fn apply_asteroid_damage(&mut self, amount: f32) -> u8 {
        self.breakup_radius = self.radius;
        self.life -= amount;

        if self.life / self.life_max < DEBRIS_DEATH_LIFE_FACTOR {
            self.life = 0.0;
            self.dead = true;
            self.chip_damage = 0.0;
            self.radius = (self.base_radius * DEBRIS_DEATH_SHRINK_FACTOR).max(REALLY_SMALL);
            return 0;
        }

        self.chip_damage += amount;
        let threshold = self.asteroid_chip_damage_threshold();
        let mut chips = 0;
        while self.chip_damage >= threshold && self.chip_count < ASTEROID_CHIP_MAX {
            self.chip_damage -= threshold;
            self.chip_count += 1;
            chips += 1;
        }

        if chips > 0 {
            self.radius =
                self.base_radius * (1.0 - self.chip_count as f32 * ASTEROID_CHIP_RADIUS_STEP);
        }

        chips
    }

    fn asteroid_chip_damage_threshold(self) -> f32 {
        (self.life_max * ASTEROID_CHIP_DAMAGE_FACTOR).max(ASTEROID_CHIP_MIN_DAMAGE)
    }

    pub fn damage_amount(self, relative_velocity: Vec2) -> f32 {
        self.damage_scalar * (relative_velocity - self.velocity).length()
    }

    fn update_size(&mut self) {
        let factor = self.life / self.life_max;
        if factor < DEBRIS_DEATH_LIFE_FACTOR {
            self.life = 0.0;
            self.dead = true;
            self.shrink_to(DEBRIS_DEATH_SHRINK_FACTOR);
        } else {
            self.shrink_to(factor);
        }
    }

    fn shrink_to(&mut self, factor: f32) {
        self.radius *= factor;
        if let Some(shape) = &mut self.fragment_shape {
            for point in shape {
                *point *= factor;
            }
        }
        // Repeated grazing damage can shrink visual breakup debris long before
        // its health reaches the normal death threshold. Retire it while the
        // collider still has a usable size; retained terrain fragments have a
        // separate material lifecycle and never pass through this path.
        if self.kind == DebrisKind::Fragment && self.radius < MIN_BREAKUP_FRAGMENT_RADIUS {
            self.life = 0.0;
            self.dead = true;
            self.fragmented = true;
        }
    }
}

impl ExhaustTrailState {
    fn new(position: Vec2, velocity: Vec2, rng: &mut SpacewarsRng) -> Self {
        Self {
            start: position,
            end: position + velocity * EXHAUST_LENGTH_SCALE,
            velocity,
            color: Color::scale_255(
                255.0,
                random_unit_f32(rng) * 50.0,
                random_unit_f32(rng) * 50.0,
            ),
            decay: EXHAUST_DECAY,
        }
    }

    fn update(&mut self, dt: f32) {
        let movement = self.velocity * (dt * EXHAUST_MOVE_SCALE);
        self.start += movement;
        self.end += movement;
        self.color.r = (self.color.r - self.decay).max(0.0);
        self.color.g = (self.color.g - self.decay).max(0.0);
        self.color.b = (self.color.b - self.decay).max(0.0);
    }

    fn done(self) -> bool {
        self.color.r == 0.0 && self.color.g == 0.0 && self.color.b == 0.0
    }
}

impl ParticleState {
    fn new(points: [Vec2; 3], velocity: Vec2, color: Color) -> Self {
        Self {
            points,
            velocity,
            color,
            fade_rate: PARTICLE_FADE_RATE,
        }
    }

    fn update(&mut self, dt: f32) {
        self.translate(self.velocity * dt);
        self.color.r -= self.fade_rate * dt;
        self.color.g -= self.fade_rate * dt;
        self.color.b -= self.fade_rate * dt;
    }

    fn translate(&mut self, offset: Vec2) {
        for point in &mut self.points {
            *point += offset;
        }
    }

    fn center(self) -> Vec2 {
        polygon_center(&self.points)
    }

    fn bounds(self) -> Circle {
        polygon_bound(&self.points)
    }

    fn done(self) -> bool {
        self.color.r <= PARTICLE_DONE_THRESHOLD
            && self.color.g <= PARTICLE_DONE_THRESHOLD
            && self.color.b <= PARTICLE_DONE_THRESHOLD
    }
}

fn debris_mass(radius: f32) -> f32 {
    core::f32::consts::TAU * radius
}

impl ShipState {
    fn new(
        owner_id: usize,
        position: Vec2,
        color: Color,
        health_percent: u32,
        delta_time: f32,
    ) -> Self {
        let life = health_percent as f32;
        Self {
            owner_id,
            form: ShipForm::Ship,
            position,
            velocity: Vec2::ZERO,
            rotation_radians: 0.0,
            direction: direction_from_rotation(0.0),
            omega: 0.0,
            color,
            wing_theta: 0.0,
            wing_state: WingState::Opened,
            wing_behavior: WingBehavior::None,
            wings_closed: false,
            thrust: 0.0,
            brake: 0.0,
            turn: 0.0,
            laser_firing: false,
            cannon_firing: false,
            laser_beam: None,
            exhaust_trails: Vec::new(),
            thrusters: None,
            life,
            life_max: life,
            dead: false,
            fragmented: false,
            turn_power: SHIP_TURN_FORCE / SHIP_MASS * delta_time,
            thrust_power: SHIP_THRUST_FORCE / SHIP_MASS * delta_time,
            current_max_omega: BASE_MAX_OMEGA,
            cannon_cooldown_remaining: 0.0,
            armament: None,
            spaceport_reentry_lockout: 0.0,
            spaceport_ejection: None,
            queued_laser_fire: false,
            queued_cannon_fire: false,
            delta_time,
            death_impulse: Vec2::ZERO,
        }
    }

    #[cfg(test)]
    fn new_with_default_life(
        owner_id: usize,
        position: Vec2,
        color: Color,
        delta_time: f32,
    ) -> Self {
        Self::new(owner_id, position, color, 100, delta_time)
    }

    #[cfg(test)]
    fn translate_life(&mut self, delta: f32) {
        self.translate_life_with_impulse(delta, Vec2::ZERO);
    }

    fn translate_life_with_impulse(&mut self, delta: f32, impulse: Vec2) {
        if self.form == ShipForm::EscapePod {
            return;
        }

        let was_dead = self.dead;
        self.life += delta;
        if !was_dead && self.life <= 0.0 {
            self.dead = true;
            self.death_impulse = impulse;
        }
    }

    fn heal(&mut self, delta: f32) {
        if self.form == ShipForm::EscapePod || self.dead {
            return;
        }

        self.life = (self.life + delta).min(self.life_max);
    }

    fn set_escape_pod_rebuild_progress(&mut self, progress: f32) {
        if self.form != ShipForm::EscapePod {
            return;
        }

        self.life = self.life_max * progress.clamp(0.0, 1.0);
    }

    fn set_wings(&mut self, closed: bool) {
        self.wings_closed = closed;
        if closed {
            self.close_wings();
        } else {
            self.open_wings();
        }
    }

    fn close_wings(&mut self) {
        if self.form == ShipForm::EscapePod {
            self.wing_state = WingState::Closed;
            self.wing_behavior = WingBehavior::None;
            self.wing_theta = MAX_WING_THETA;
            return;
        }
        self.wing_behavior = WingBehavior::Close;
    }

    fn open_wings(&mut self) {
        if self.form == ShipForm::EscapePod {
            self.wing_state = WingState::Opened;
            self.wing_behavior = WingBehavior::None;
            self.wing_theta = 0.0;
            self.cap_speed(POD_CRUISE_SPEED);
            return;
        }
        self.wing_behavior = WingBehavior::Open;
        self.cap_speed(MAX_SPEED);
    }

    fn set_thrust(&mut self, amount: f32) {
        self.thrust = amount.clamp(-1.0, 1.0);
    }

    fn set_brake(&mut self, amount: f32) {
        self.brake = amount.clamp(0.0, 1.0);
    }

    fn set_turn(&mut self, rate: f32) {
        self.turn = rate.clamp(-1.0, 1.0);
    }

    fn set_laser(&mut self, on: bool) {
        self.laser_firing = on;
    }

    fn set_cannon(&mut self, on: bool) {
        self.cannon_firing = on;
    }

    fn update_cannon(&mut self, dt: f32, tick: u64) -> Option<DebrisState> {
        self.update_cannon_with_recoil(dt, tick, CANNON_RECOIL_SPEED)
    }

    fn update_cannon_with_recoil(
        &mut self,
        dt: f32,
        tick: u64,
        recoil: f32,
    ) -> Option<DebrisState> {
        if self.form == ShipForm::EscapePod {
            self.cannon_cooldown_remaining = 0.0;
            self.queued_cannon_fire = false;
            return None;
        }

        if self.spaceport_ejection.is_some() {
            self.queued_cannon_fire |= self.cannon_firing;
            self.cannon_cooldown_remaining = (self.cannon_cooldown_remaining - dt).max(0.0);
            return None;
        }

        let should_fire = self.cannon_firing || self.queued_cannon_fire;
        let supplied = self
            .armament
            .as_ref()
            .is_none_or(|a| !self.dead && a.cannon_ready());
        let shell = if should_fire && supplied && self.cannon_cooldown_remaining <= 0.0 {
            let mount = self.armament.as_mut().and_then(|a| a.take_round());
            let position = mount.map_or_else(
                || ship_mount_center(self) + self.direction * CANNON_SHELL_SPAWN_OFFSET,
                |mount| weapons::mount_position(self, mount),
            );
            let mut shell = DebrisState::new_shell(
                self.owner_id,
                tick,
                position,
                self.direction * CANNON_SHELL_SPEED + self.velocity,
                -self.direction.angle_radians(),
            );
            shell.rail_launched = mount.is_some();
            // A classic shell weighs what a supplied round does, so a hit costs
            // about what a round's does and a laser stops it as fast.
            shell.inertial_mass = Some(weapons::ROUND_MASS);
            self.velocity -= self.direction * recoil;
            self.cannon_cooldown_remaining = CANNON_COOLDOWN_SECS;
            self.queued_cannon_fire = false;
            Some(shell)
        } else {
            None
        };

        self.cannon_cooldown_remaining = (self.cannon_cooldown_remaining - dt).max(0.0);
        shell
    }

    fn update_laser(&mut self, dt: f32) {
        if self.form == ShipForm::EscapePod {
            self.laser_beam = None;
            self.queued_laser_fire = false;
            return;
        }

        if self.spaceport_ejection.is_some() {
            self.queued_laser_fire |= self.laser_firing;
            self.laser_beam = None;
            return;
        }

        let should_fire = self.laser_firing || self.queued_laser_fire;
        self.queued_laser_fire = false;
        if !should_fire {
            self.laser_beam = None;
            return;
        }
        if let Some(armament) = &mut self.armament
            && (self.dead || !armament.power_laser(dt))
        {
            self.laser_beam = None;
            return;
        }

        let head = ship_mount_center(self);
        let direction = self.direction.normalized();
        let length = self
            .laser_beam
            .map(|beam| beam.length() + LASER_GROWTH_PER_TICK)
            .unwrap_or(LASER_GROWTH_PER_TICK);

        self.laser_beam = Some(LaserBeamState {
            head,
            tail: head + direction * length,
            direction,
        });
    }

    fn update(&mut self, dt: f32, seed: u64, tick: u64) {
        self.spaceport_reentry_lockout = (self.spaceport_reentry_lockout - dt).max(0.0);
        self.maintain_spaceport_ejection_velocity();

        if self.form == ShipForm::EscapePod {
            self.update_escape_pod(dt, seed, tick);
            return;
        }

        self.update_exhaust_trails(dt);
        let mut exhaust_rng = exhaust_rng_for_tick(seed, tick, self.owner_id);

        self.rotate_ship(&mut exhaust_rng, tick, SHIP_TURN_EXHAUST_SCALAR);
        self.update_wings(dt);
        self.update_thrust(&mut exhaust_rng, tick);
        self.update_turn();
    }

    fn update_escape_pod(&mut self, dt: f32, seed: u64, tick: u64) {
        if self.spaceport_ejection.is_none() {
            self.velocity *= POD_VELOCITY_DAMPING;
        }
        self.update_exhaust_trails(dt);
        let mut exhaust_rng = exhaust_rng_for_tick(seed, tick, self.owner_id);

        self.rotate_ship(&mut exhaust_rng, tick, POD_TURN_EXHAUST_SCALAR);
        self.update_pod_thrust(&mut exhaust_rng, tick);
        self.update_turn();
    }

    fn maintain_spaceport_ejection_velocity(&mut self) {
        let Some(ejection) = self.spaceport_ejection else {
            return;
        };

        let tangent = ejection
            .outward
            .rotate_radians(core::f32::consts::FRAC_PI_2);
        let outward_speed = self
            .velocity
            .dot(ejection.outward)
            .max(ejection.target_outward_speed)
            .min(SPACEPORT_EJECT_MAX_SPEED);
        let mut tangential_speed = self.velocity.dot(tangent);
        if ejection.minimum_tangential_speed > 0.0 {
            tangential_speed = tangential_speed.max(ejection.minimum_tangential_speed);
        } else if ejection.minimum_tangential_speed < 0.0 {
            tangential_speed = tangential_speed.min(ejection.minimum_tangential_speed);
        }

        let tangential_limit = (SPACEPORT_EJECT_MAX_SPEED * SPACEPORT_EJECT_MAX_SPEED
            - outward_speed * outward_speed)
            .max(0.0)
            .sqrt();
        tangential_speed = tangential_speed.clamp(-tangential_limit, tangential_limit);
        self.velocity = ejection.outward * outward_speed + tangent * tangential_speed;
    }

    fn rotate_ship(&mut self, rng: &mut SpacewarsRng, tick: u64, exhaust_scalar: f32) {
        let delta_theta = self.turn_power * self.omega;
        self.direction = direction_from_rotation(self.rotation_radians);
        if delta_theta.abs() > 0.001 {
            self.fire_exhaust(
                self.direction.rotate_radians(core::f32::consts::FRAC_PI_2)
                    * (delta_theta * exhaust_scalar),
                rng,
                tick,
            );
        }
    }

    fn update_wings(&mut self, dt: f32) {
        match self.wing_behavior {
            WingBehavior::None => {}
            WingBehavior::Close => {
                self.wing_theta += dt * WING_DELTA_SPEED;
                if self.wing_theta >= MAX_WING_THETA {
                    self.wing_behavior = WingBehavior::None;
                    self.wing_state = WingState::Closed;
                    self.wing_theta = MAX_WING_THETA;
                }
                self.update_wing_position();
            }
            WingBehavior::Open => {
                self.wing_theta -= dt * WING_DELTA_SPEED;
                if self.wing_theta <= 0.0 {
                    self.wing_behavior = WingBehavior::None;
                    self.wing_state = WingState::Opened;
                    self.current_max_omega = BASE_MAX_OMEGA;
                    self.wing_theta = 0.0;
                }
                self.update_wing_position();
                self.cap_speed(MAX_SPEED);
            }
        }
    }

    fn update_wing_position(&mut self) {
        if self.brake <= 0.0 {
            let max_velocity =
                (self.wing_theta + 0.46) / MAX_WING_THETA * WING_CLOSED_SPEED + MAX_SPEED;
            let speed = self.velocity.length();
            self.velocity = self.velocity.normalized() * (speed * 0.8 + max_velocity * 0.15);
        }
        self.current_max_omega =
            ((1.0 - self.wing_theta / MAX_WING_THETA) * BASE_MAX_OMEGA).max(WING_CLOSED_MAX_OMEGA);
    }

    fn update_thrust(&mut self, rng: &mut SpacewarsRng, tick: u64) {
        if self.brake > 0.0 {
            if self.velocity.length() > MAX_SPEED * 0.25 {
                self.velocity -= self.velocity.normalized() * (self.thrust_power * self.brake);
            } else {
                self.velocity *= 1.0 - 0.1 * self.brake;
            }

            if self.omega.abs() > 0.01 {
                let turn_delta = self.turn_power * self.brake;
                if self.omega.abs() <= turn_delta {
                    self.omega = 0.0;
                } else {
                    self.omega -= self.omega.signum() * turn_delta;
                }
            } else {
                self.omega = 0.0;
            }
            return;
        }

        let wings_supply_thrust = self.wing_behavior == WingBehavior::Close
            || (self.wing_state == WingState::Closed && self.wing_behavior != WingBehavior::Open);
        let amount = if wings_supply_thrust {
            self.thrust.max(1.0)
        } else {
            self.thrust
        };
        if amount == 0.0 {
            return;
        }

        self.velocity += self.direction * (self.thrust_power * amount);
        if amount > 0.0
            && self.wing_state == WingState::Closed
            && self.wing_behavior != WingBehavior::Open
        {
            self.velocity +=
                self.direction * (self.wing_theta / MAX_WING_THETA * WING_CLOSED_SPEED * amount);
            self.cap_speed(WING_CLOSED_SPEED);
        } else {
            self.cap_speed(MAX_SPEED);
        }

        if amount > 0.0 {
            self.fire_exhaust(self.direction * amount, rng, tick);
        } else {
            self.fire_exhaust(self.direction * amount * 10.0, rng, tick);
        }
    }

    fn update_pod_thrust(&mut self, rng: &mut SpacewarsRng, tick: u64) {
        if self.brake > 0.0 || self.thrust < 0.0 {
            let amount = self.brake.max(-self.thrust);
            if self.omega.abs() > 0.01 {
                let turn_delta = self.turn_power * amount;
                if self.omega.abs() <= turn_delta {
                    self.omega = 0.0;
                } else {
                    self.omega -= self.omega.signum() * turn_delta;
                }
            } else {
                self.omega = 0.0;
            }
            return;
        }

        let max_speed = if self.wing_state == WingState::Closed {
            POD_MAX_SPEED
        } else {
            POD_CRUISE_SPEED
        };
        self.velocity += self.direction * self.thrust_power;
        self.cap_speed(max_speed);
        self.fire_exhaust(self.direction, rng, tick);
    }

    fn update_exhaust_trails(&mut self, dt: f32) {
        for trail in &mut self.exhaust_trails {
            trail.update(dt);
        }
        self.exhaust_trails.retain(|trail| !trail.done());
    }

    fn fire_exhaust(&mut self, direction: Vec2, rng: &mut SpacewarsRng, tick: u64) {
        if direction.length_squared() <= REALLY_SMALL {
            return;
        }

        if self.form == ShipForm::EscapePod {
            let pulse = ((tick % 614) as f32 * 0.001).cos() + core::f32::consts::FRAC_PI_2;
            let velocity = direction * (self.thrust_power * -0.5 * pulse * 0.001);
            let thruster = ship_thruster_center(self);
            self.exhaust_trails.push(ExhaustTrailState::new(
                thruster,
                velocity.rotate_radians(-0.01),
                rng,
            ));
            self.exhaust_trails.push(ExhaustTrailState::new(
                thruster,
                velocity.rotate_radians(0.01),
                rng,
            ));
            return;
        }

        if self.velocity.length() > MAX_SPEED {
            let (left_wing, right_wing) = ship_wing_centers(self);
            let variance = ((tick % 621) as f32 * 0.001 * 0.09).sin();
            let random = random_unit_f32(rng);
            let left_velocity = (self.velocity
                + direction * (self.thrust_power * -0.5 * 0.00025 * (0.5 + random_unit_f32(rng))))
            .rotate_radians(variance)
            .rotate_radians(2.5);
            let right_velocity = (self.velocity
                + direction * (self.thrust_power * -0.5 * 0.00025 * (1.5 - random)))
                .rotate_radians(-variance)
                .rotate_radians(-2.5);

            self.exhaust_trails
                .push(ExhaustTrailState::new(left_wing, left_velocity, rng));
            self.exhaust_trails
                .push(ExhaustTrailState::new(right_wing, right_velocity, rng));
        }

        let pulse = ((tick as f32 + self.owner_id as f32 * 17.0) * 0.073).sin()
            + core::f32::consts::FRAC_PI_2;
        let velocity = direction * (self.thrust_power * -0.5 * pulse * 0.03);
        let thruster = ship_thruster_center(self);
        self.exhaust_trails
            .push(ExhaustTrailState::new(thruster, velocity, rng));
        self.exhaust_trails
            .push(ExhaustTrailState::new(thruster, velocity, rng));
    }

    fn update_turn(&mut self) {
        if self.turn == 0.0 {
            self.omega = 0.0;
            return;
        }
        self.omega = (self.omega + self.turn_power * self.turn)
            .clamp(-self.current_max_omega, self.current_max_omega);
    }

    fn cap_speed(&mut self, max_speed: f32) {
        let speed = self.velocity.length();
        if speed > max_speed {
            self.velocity = self.velocity.normalized() * max_speed;
        }
    }

    fn mass(&self) -> f32 {
        if self.form == ShipForm::EscapePod {
            POD_MASS
        } else {
            SHIP_MASS
        }
    }

    fn change_to_escape_pod(&mut self) {
        let origin = self.position + physics::ship_pivot(self.form);
        self.form = ShipForm::EscapePod;
        self.position = origin - POD_PIVOT;
        self.dead = false;
        self.life = 0.0;
        self.velocity += self.death_impulse;
        self.death_impulse = Vec2::ZERO;
        self.laser_beam = None;
        self.queued_laser_fire = false;
        self.queued_cannon_fire = false;
        self.cannon_cooldown_remaining = 0.0;
        self.armament = None;
        self.wing_theta = if self.wings_closed {
            MAX_WING_THETA
        } else {
            0.0
        };
        self.wing_state = if self.wings_closed {
            WingState::Closed
        } else {
            WingState::Opened
        };
        self.wing_behavior = WingBehavior::None;
        self.turn_power = POD_TURN_FORCE / POD_MASS * self.delta_time;
        self.thrust_power = POD_THRUST_FORCE / POD_MASS * self.delta_time;
        self.thrusters = None;
        self.current_max_omega = BASE_MAX_OMEGA;
    }

    fn restore_from_escape_pod(&mut self) {
        if self.form != ShipForm::EscapePod {
            return;
        }

        let origin = self.position + POD_PIVOT;
        self.form = ShipForm::Ship;
        self.position = origin - SHIP_PIVOT;
        self.dead = false;
        self.fragmented = false;
        self.life = self.life_max;
        self.laser_beam = None;
        self.queued_laser_fire = false;
        self.queued_cannon_fire = false;
        self.cannon_cooldown_remaining = 0.0;
        self.wing_theta = 0.0;
        self.wing_state = WingState::Opened;
        self.wing_behavior = if self.wings_closed {
            WingBehavior::Close
        } else {
            WingBehavior::None
        };
        self.turn_power = SHIP_TURN_FORCE / SHIP_MASS * self.delta_time;
        self.thrust_power = SHIP_THRUST_FORCE / SHIP_MASS * self.delta_time;
        self.thrusters = None;
        self.current_max_omega = BASE_MAX_OMEGA;
    }
}

fn direction_from_rotation(rotation_radians: f32) -> Vec2 {
    let (sin, cos) = (rotation_radians + core::f32::consts::FRAC_PI_2).sin_cos();
    Vec2::new(cos, sin)
}

fn contain_ship(ship: &mut ShipState, universe_radius: f32) {
    let universe_center = Vec2::new(universe_radius, universe_radius);
    let bounds = ship_low_bounds(&ship_triangles(ship));
    let offset = bounds.center - universe_center;
    let max_distance = (universe_radius - bounds.radius).max(0.0);
    let distance = offset.length();

    if distance > max_distance {
        let contained_center = universe_center + offset.normalized() * max_distance;
        ship.position += contained_center - bounds.center;
    }
}

fn recover_ship_outside_universe(ship: &mut ShipState, universe_radius: f32) {
    let center = universe_center(universe_radius);
    let bounds = ship_low_bounds(&ship_triangles(ship));
    if bounds.center.distance_to(center) > universe_radius {
        contain_ship(ship, universe_radius);
    }
}

fn player_state(id: usize, config: &PlayerConfig) -> PlayerState {
    PlayerState {
        id,
        name: config.name.clone(),
        health_percent: config.health_percent,
        color: config.color,
        planet_count: 0,
        eliminated: false,
    }
}

fn render_state(state: &SpacewarsState) -> RenderFrame {
    let radius = state.config.universe_radius as f32;
    let center = Vec2::new(radius, radius);
    render_state_with_camera(
        state,
        Camera2::new(render_point(center), radius * 2.2),
        RenderOptions::player(),
    )
}

fn render_overview_state(
    state: &SpacewarsState,
    player: usize,
    player_view_aspect_ratio: f32,
) -> RenderFrame {
    let radius = state.config.universe_radius as f32;
    let center = Vec2::new(radius, radius);
    render_state_with_camera(
        state,
        Camera2::new(render_point(center), radius * 2.2),
        RenderOptions::overview(player, player_view_aspect_ratio),
    )
}

fn render_raster_overview_state(
    state: &SpacewarsState,
    player: usize,
    player_view_aspect_ratio: f32,
) -> RenderFrame {
    let radius = state.config.universe_radius as f32;
    let center = Vec2::new(radius, radius);
    render_state_with_camera(
        state,
        Camera2::new(render_point(center), radius * 2.2),
        RenderOptions::raster_overview(player, player_view_aspect_ratio),
    )
}

fn player_camera(state: &SpacewarsState, player: usize) -> Camera2 {
    let center = state
        .ships
        .get(player)
        .map(|ship| ship.position)
        .unwrap_or(Vec2::ZERO);
    let height = state
        .player_view_heights
        .get(player)
        .copied()
        .unwrap_or(DEFAULT_PLAYER_VIEW_HEIGHT);
    Camera2::new(render_point(center), height)
}

fn normalize_player_view_heights(heights: [f32; 2], max_height: f32) -> [f32; 2] {
    heights.map(|height| normalize_player_view_height(height, max_height))
}

fn normalize_player_view_height(height: f32, max_height: f32) -> f32 {
    if height.is_finite() {
        height.clamp(
            MIN_PLAYER_VIEW_HEIGHT,
            max_height.max(MIN_PLAYER_VIEW_HEIGHT),
        )
    } else {
        DEFAULT_PLAYER_VIEW_HEIGHT
    }
}

fn player_zoom_step(config: &SpacewarsConfig) -> f32 {
    (config.universe_hypot() as f32 / 100.0).max(1.0)
}

fn render_state_with_camera(
    state: &SpacewarsState,
    camera: Camera2,
    options: RenderOptions,
) -> RenderFrame {
    render_state_with_camera_and_viewport(state, camera, 480.0, options)
}

fn render_state_with_camera_and_viewport(
    state: &SpacewarsState,
    camera: Camera2,
    viewport_height: f32,
    options: RenderOptions,
) -> RenderFrame {
    let radius = state.config.universe_radius as f32;
    let center = Vec2::new(radius, radius);
    let mut frame = RenderFrame::new(camera);

    if options.show_starfield {
        render_starfield(&mut frame, state);
    }

    frame.push_primitive(
        WORLD_LAYER,
        RenderPrimitive::Circle(RenderCircle {
            center: render_point(center),
            radius,
            fill: None,
            stroke: Some(Stroke::new(RenderColor::rgba(0.45, 0.5, 0.56, 0.75), 2.0)),
        }),
    );

    if let Some(sun) = state.sun {
        render_body(
            &mut frame,
            SUN_LAYER,
            sun.position,
            sun.radius,
            RenderColor::rgba(1.0, 0.93, 0.2, 1.0),
            RenderColor::rgba(1.0, 1.0, 0.65, 1.0),
        );
    }

    for (planet_index, planet) in state.planets.iter().enumerate() {
        if let Some(terrain) = state.terrain.planets.get(&planet_index) {
            terrain::render_body(
                &mut frame,
                &terrain.field,
                &terrain.geometry,
                planet.position,
                planet.wrapper_angle,
            );
        } else {
            render_body(
                &mut frame,
                PLANET_LAYER,
                planet.position,
                planet.radius,
                with_alpha(render_color(planet.color), 1.0),
                RenderColor::rgba(0.72, 0.78, 0.84, 1.0),
            );
        }
        if options.show_planet_ownership_halo {
            render_planet_ownership_halo(&mut frame, state, planet);
        }
        render_spaceport(&mut frame, state, planet_index, planet);
        if state.terrain.planets.contains_key(&planet_index) {
            if !options.show_planet_ownership_halo {
                render_planet_ownership_halo(&mut frame, state, planet);
            }
        } else {
            render_planet_flags(&mut frame, state, planet);
        }
        render_rover_build_marker(&mut frame, state, planet_index, planet, options.rover_style);
    }

    for fragment in state.terrain.fragments.values() {
        if let Some(motion) = state.physics.world.motion(fragment.assembly.body()) {
            terrain::render_body(
                &mut frame,
                &fragment.terrain,
                &fragment.geometry,
                motion.position,
                motion.angle,
            );
        }
    }

    terrain::render_loose(&mut frame, state, None);
    planetary_water::live::render_in_world_with_viewport(
        state,
        camera,
        viewport_height,
        &mut frame,
    );

    for rover in &state.rovers {
        let Some(snapshot) = state.physics.rover_snapshot(rover) else {
            continue;
        };
        let color = state
            .players
            .get(rover.owner_id)
            .map(|player| render_color(player.color))
            .unwrap_or(RenderColor::WHITE);
        match options.rover_style {
            RoverRenderStyle::Full => {
                render_rover(&mut frame, snapshot, color, rover.life_fraction())
            }
            RoverRenderStyle::SimpleMark => render_rover_mark(
                &mut frame,
                snapshot.chassis.position,
                color,
                rover.life_fraction(),
            ),
        }
    }

    state.physics.bases.draw(&state.physics.world, &mut frame);
    for id in state.tank_ids() {
        if let Some(tank) = state.tank_snapshot(id) {
            render_tank(
                &mut frame,
                &tank,
                render_color(tank_color(state, tank.allegiance)),
            );
        }
    }

    if options.show_exhaust {
        for ship in &state.ships {
            render_exhaust(&mut frame, ship);
        }
    }

    for ship in &state.ships {
        render_ship(&mut frame, ship);
    }

    for ship in &state.ships {
        render_laser(&mut frame, ship);
    }

    for debris in &state.debris {
        match options.debris_style {
            DebrisRenderStyle::Full => render_debris(&mut frame, debris, None),
            DebrisRenderStyle::SimpleMarks => render_debris_mark(&mut frame, debris),
        }
    }

    if options.show_particles {
        render_particles(&mut frame, state, None);
    }

    if options.show_ship_labels {
        for ship in &state.ships {
            render_ship_label(&mut frame, state, ship);
        }
    }

    if let Some((player, aspect_ratio)) = options.player_view {
        render_player_view_rectangle(&mut frame, state, player, aspect_ratio);
    }

    frame
}

#[derive(Debug, Clone, Copy)]
struct RenderOptions {
    show_ship_labels: bool,
    show_starfield: bool,
    show_exhaust: bool,
    show_particles: bool,
    show_planet_ownership_halo: bool,
    debris_style: DebrisRenderStyle,
    rover_style: RoverRenderStyle,
    player_view: Option<(usize, f32)>,
}

impl RenderOptions {
    fn player() -> Self {
        Self {
            show_ship_labels: true,
            show_starfield: true,
            show_exhaust: true,
            show_particles: true,
            show_planet_ownership_halo: false,
            debris_style: DebrisRenderStyle::Full,
            rover_style: RoverRenderStyle::Full,
            player_view: None,
        }
    }

    fn overview(player: usize, player_view_aspect_ratio: f32) -> Self {
        Self {
            show_ship_labels: false,
            show_starfield: false,
            show_exhaust: false,
            show_particles: false,
            show_planet_ownership_halo: true,
            debris_style: DebrisRenderStyle::SimpleMarks,
            rover_style: RoverRenderStyle::SimpleMark,
            player_view: Some((player, player_view_aspect_ratio)),
        }
    }

    fn raster_player() -> Self {
        Self {
            show_ship_labels: false,
            show_starfield: true,
            show_exhaust: true,
            show_particles: true,
            show_planet_ownership_halo: false,
            debris_style: DebrisRenderStyle::Full,
            rover_style: RoverRenderStyle::Full,
            player_view: None,
        }
    }

    fn raster_overview(player: usize, player_view_aspect_ratio: f32) -> Self {
        Self {
            show_ship_labels: false,
            show_starfield: false,
            show_exhaust: false,
            show_particles: false,
            show_planet_ownership_halo: true,
            debris_style: DebrisRenderStyle::SimpleMarks,
            rover_style: RoverRenderStyle::SimpleMark,
            player_view: Some((player, player_view_aspect_ratio)),
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum DebrisRenderStyle {
    Full,
    SimpleMarks,
}

#[derive(Debug, Clone, Copy)]
enum RoverRenderStyle {
    Full,
    SimpleMark,
}

fn render_player_view_rectangle(
    frame: &mut RenderFrame,
    state: &SpacewarsState,
    player: usize,
    aspect_ratio: f32,
) {
    let Some(ship) = state.ships.get(player) else {
        return;
    };

    let view_height = state
        .player_view_heights
        .get(player)
        .copied()
        .unwrap_or(DEFAULT_PLAYER_VIEW_HEIGHT);
    let aspect_ratio = if aspect_ratio.is_finite() && aspect_ratio > 0.0 {
        aspect_ratio
    } else {
        1.0
    };
    let view_width = view_height * aspect_ratio;
    let half_width = view_width * 0.5;
    let half_height = view_height * 0.5;

    let color = state
        .players
        .get(player)
        .map(|player| render_color(player.color))
        .unwrap_or(RenderColor::WHITE);
    let min = Vec2::new(ship.position.x - half_width, ship.position.y - half_height);
    let max = Vec2::new(ship.position.x + half_width, ship.position.y + half_height);
    frame.push_primitive(
        VIEW_RECTANGLE_LAYER,
        RenderPrimitive::Polygon(RenderPolygon {
            points: vec![
                render_point(Vec2::new(min.x, min.y)),
                render_point(Vec2::new(max.x, min.y)),
                render_point(Vec2::new(max.x, max.y)),
                render_point(Vec2::new(min.x, max.y)),
            ],
            fill: None,
            stroke: Some(Stroke::new(with_alpha(color, 0.95), 1.5)),
        }),
    );
}

fn render_starfield(frame: &mut RenderFrame, state: &SpacewarsState) {
    let Some(starfield) = &state.starfield else {
        return;
    };
    let color = starfield_color(starfield, state.tick);

    for star in &starfield.stars {
        frame.push_primitive(
            STARFIELD_LAYER,
            RenderPrimitive::Circle(RenderCircle {
                center: render_point(star_center(star)),
                radius: star_point_radius(star),
                fill: Some(Fill::new(color)),
                stroke: None,
            }),
        );
    }
}

fn starfield_color(starfield: &StarFieldState, tick: u64) -> RenderColor {
    let intensity = 1.0 - STARFIELD_COLOR_ROTATE_RANGE * 0.5
        + (starfield.color_theta + tick as f32 * STARFIELD_COLOR_ROTATE_RATE).sin()
            * STARFIELD_COLOR_ROTATE_RANGE;
    let color = starfield.base_color.with_intensity(intensity);
    RenderColor::rgba(
        color.r.clamp(0.0, 1.0),
        color.g.clamp(0.0, 1.0),
        color.b.clamp(0.0, 1.0),
        0.9,
    )
}

fn star_center(star: &StarState) -> Vec2 {
    polygon_center(&star.points)
}

fn star_point_radius(star: &StarState) -> f32 {
    let center = star_center(star);
    let max_radius = star
        .points
        .iter()
        .map(|point| point.distance_to(center))
        .fold(0.0, f32::max);
    (max_radius * STARFIELD_POINT_RADIUS_SCALE)
        .clamp(STARFIELD_POINT_MIN_RADIUS, STARFIELD_POINT_MAX_RADIUS)
}

fn render_exhaust(frame: &mut RenderFrame, ship: &ShipState) {
    if ship.thrusters.is_some() {
        thrusters::render(frame, ship);
        return;
    }
    for trail in &ship.exhaust_trails {
        frame.push_primitive(
            EXHAUST_LAYER,
            RenderPrimitive::Line(engine_common::RenderLine::new(
                render_point(trail.start),
                render_point(trail.end),
                Stroke::new(exhaust_color(trail.color), 1.15),
            )),
        );
    }
}

fn exhaust_color(color: Color) -> RenderColor {
    RenderColor::rgba(
        color.r.clamp(0.0, 1.0),
        color.g.clamp(0.0, 1.0),
        color.b.clamp(0.0, 1.0),
        color.r.clamp(0.0, 0.85),
    )
}

/// Draws a piece of debris, and leaves it out when all of it lies outside
/// `view`. Its shape depends on its kind, so the test is on what it drew.
fn render_debris(
    frame: &mut RenderFrame,
    debris: &DebrisState,
    view: Option<engine_common::RenderRect>,
) {
    let Some(view) = view else {
        draw_debris(frame, debris);
        return;
    };
    let layers = frame.layers.len();
    let first = frame
        .layers
        .iter()
        .find(|layer| layer.z == DEBRIS_LAYER)
        .map_or(0, |layer| layer.primitives.len());
    draw_debris(frame, debris);
    let Some(layer) = frame.layers.iter_mut().find(|l| l.z == DEBRIS_LAYER) else {
        return;
    };
    if layer.primitives[first..]
        .iter()
        .all(|primitive| primitive_outside(primitive, view))
    {
        layer.primitives.truncate(first);
        // Debris draws only on its own layer. If that layer is new, it is
        // the last one and now empty.
        frame.layers.truncate(layers);
    }
}

/// Whether a filled or outlined shape lies wholly outside `view`. An
/// outline's joins can reach well past its width, so an outlined polygon is
/// given the wide margin the GPU scene's stroke culling gives it. Lines and
/// text are never left out here.
fn primitive_outside(primitive: &RenderPrimitive, view: engine_common::RenderRect) -> bool {
    match primitive {
        RenderPrimitive::Polygon(polygon) => {
            let Some((min, max)) = point_bounds(&polygon.points) else {
                return false;
            };
            let margin = polygon.stroke.map_or(0.0, |stroke| {
                4.0 * (max.x - min.x + max.y - min.y + stroke.width)
            });
            bounds_outside(min, max, margin, view)
        }
        RenderPrimitive::Circle(circle) => {
            let reach = circle.radius + circle.stroke.map_or(0.0, |stroke| stroke.width);
            bounds_outside(circle.center, circle.center, reach, view)
        }
        RenderPrimitive::Line(_) | RenderPrimitive::Text(_) => false,
    }
}

fn point_bounds(points: &[RenderPoint]) -> Option<(RenderPoint, RenderPoint)> {
    let first = *points.first()?;
    Some(points.iter().fold((first, first), |(min, max), p| {
        (
            RenderPoint::new(min.x.min(p.x), min.y.min(p.y)),
            RenderPoint::new(max.x.max(p.x), max.y.max(p.y)),
        )
    }))
}

/// Whether the box from `min` to `max`, grown by `margin`, misses `view`.
fn bounds_outside(
    min: RenderPoint,
    max: RenderPoint,
    margin: f32,
    view: engine_common::RenderRect,
) -> bool {
    max.x + margin < view.min.x
        || min.x - margin > view.max.x
        || max.y + margin < view.min.y
        || min.y - margin > view.max.y
}

fn draw_debris(frame: &mut RenderFrame, debris: &DebrisState) {
    if debris.dead || debris.radius <= 0.0 {
        return;
    }

    if let Some(shape) = debris.fragment_shape {
        push_filled_polygon(
            frame,
            DEBRIS_LAYER,
            Transform2 {
                translation: debris.position,
                scale: Vec2::splat(1.0),
                rotation_radians: debris.rotation_radians,
                pivot: Vec2::ZERO,
            },
            &shape,
            render_color(debris.color),
            RenderColor::rgba(0.74, 0.78, 0.84, 0.85),
        );
        return;
    }

    if debris.kind == DebrisKind::Shell {
        if debris.tank_round.is_some() {
            // A tank's round looks like a shell of its own size.
            let scale = cannon::ROUND_RADIUS / CANNON_SHELL_RADIUS;
            let transform = Transform2 {
                translation: debris.position,
                scale: Vec2::splat(scale),
                rotation_radians: debris.rotation_radians,
                pivot: Vec2::ZERO,
            };
            frame.push_primitive(
                DEBRIS_LAYER,
                RenderPrimitive::Polygon(RenderPolygon {
                    points: SHELL_BODY
                        .iter()
                        .map(|point| render_point(transform.transform_point(*point)))
                        .collect(),
                    fill: Some(Fill::new(render_color(debris.color))),
                    stroke: Some(Stroke::new(
                        RenderColor::rgba(0.74, 0.78, 0.84, 0.85),
                        0.75 * scale,
                    )),
                }),
            );
            return;
        }
        if debris.rail_launched {
            weapons::render_round(
                frame,
                DEBRIS_LAYER,
                Transform2 {
                    translation: debris.position,
                    // Shell collision geometry/spin is shared; the round's nose
                    // follows its flight direction for readability at this scale.
                    // Vec2::angle_radians is clockwise; transforms are CCW.
                    rotation_radians: -debris.velocity.angle_radians()
                        - core::f32::consts::FRAC_PI_2,
                    ..Transform2::IDENTITY
                },
                1.0,
            );
            return;
        }
        push_filled_polygon(
            frame,
            DEBRIS_LAYER,
            Transform2 {
                translation: debris.position,
                scale: Vec2::splat(1.0),
                rotation_radians: debris.rotation_radians,
                pivot: Vec2::ZERO,
            },
            &SHELL_BODY,
            render_color(debris.color),
            RenderColor::rgba(0.74, 0.78, 0.84, 0.85),
        );
        return;
    }

    frame.push_primitive(
        DEBRIS_LAYER,
        RenderPrimitive::Circle(RenderCircle {
            center: render_point(debris.position),
            radius: debris.radius,
            fill: Some(Fill::new(render_color(debris.color))),
            stroke: Some(Stroke::new(RenderColor::rgba(0.74, 0.78, 0.84, 0.85), 0.75)),
        }),
    );
}

fn render_debris_mark(frame: &mut RenderFrame, debris: &DebrisState) {
    if debris.dead || debris.radius <= 0.0 {
        return;
    }

    let radius = match debris.kind {
        DebrisKind::Asteroid => debris.radius.max(2.0),
        DebrisKind::Fragment => debris.radius.max(1.25),
        DebrisKind::Shell if debris.tank_round.is_some() => cannon::ROUND_RADIUS,
        DebrisKind::Shell => 1.5,
    };
    frame.push_primitive(
        DEBRIS_LAYER,
        RenderPrimitive::Circle(RenderCircle::filled(
            render_point(debris.position),
            radius,
            render_color(debris.color),
        )),
    );
}

/// Draws the particles, leaving out those wholly outside `view`. A particle is
/// a filled triangle with no outline, so its corners bound it.
fn render_particles(
    frame: &mut RenderFrame,
    state: &SpacewarsState,
    view: Option<engine_common::RenderRect>,
) {
    for particle in &state.particles {
        if let Some(view) = view {
            let [a, b, c] = particle.points.map(render_point);
            let min = RenderPoint::new(a.x.min(b.x).min(c.x), a.y.min(b.y).min(c.y));
            let max = RenderPoint::new(a.x.max(b.x).max(c.x), a.y.max(b.y).max(c.y));
            if bounds_outside(min, max, 0.0, view) {
                continue;
            }
        }
        frame.push_primitive(
            PARTICLE_LAYER,
            RenderPrimitive::Polygon(RenderPolygon {
                points: particle.points.into_iter().map(render_point).collect(),
                fill: Some(Fill::new(particle_color(particle.color))),
                stroke: None,
            }),
        );
    }
}

fn particle_color(color: Color) -> RenderColor {
    RenderColor::rgba(
        color.r.clamp(0.0, 1.0),
        color.g.clamp(0.0, 1.0),
        color.b.clamp(0.0, 1.0),
        color.r.max(color.g).max(color.b).clamp(0.0, 0.9),
    )
}

fn render_laser(frame: &mut RenderFrame, ship: &ShipState) {
    let Some(beam) = ship.laser_beam else {
        return;
    };

    let colors = [
        (RenderColor::rgba(1.0, 0.0, 0.0, 0.9), 0.75),
        (RenderColor::rgba(150.0 / 255.0, 0.0, 0.0, 0.75), 1.5),
        (RenderColor::rgba(75.0 / 255.0, 0.0, 0.0, 0.55), 2.0),
    ];

    for (color, width) in colors {
        frame.push_primitive(
            LASER_LAYER,
            RenderPrimitive::Line(engine_common::RenderLine::new(
                render_point(beam.head),
                render_point(beam.tail),
                Stroke::new(color, width),
            )),
        );
    }
}

fn render_body(
    frame: &mut RenderFrame,
    layer: i32,
    position: Vec2,
    radius: f32,
    fill: RenderColor,
    stroke: RenderColor,
) {
    frame.push_primitive(
        layer,
        RenderPrimitive::Circle(RenderCircle {
            center: render_point(position),
            radius,
            fill: Some(Fill::new(fill)),
            stroke: Some(Stroke::new(stroke, 1.25)),
        }),
    );
}

fn render_planet_ownership_halo(
    frame: &mut RenderFrame,
    state: &SpacewarsState,
    planet: &PlanetState,
) {
    let Some(color) = planet
        .owner_id
        .and_then(|owner| state.players.get(owner))
        .map(|player| with_alpha(render_color(player.color), 0.95))
    else {
        return;
    };

    frame.push_primitive(
        PLANET_OWNERSHIP_LAYER,
        RenderPrimitive::Circle(RenderCircle {
            center: render_point(planet.position),
            radius: planet.radius,
            fill: None,
            stroke: Some(Stroke::new(color, OVERVIEW_OWNERSHIP_STROKE_WIDTH)),
        }),
    );
}

fn render_planet_flags(frame: &mut RenderFrame, state: &SpacewarsState, planet: &PlanetState) {
    let Some(color) = planet_flag_color(state, planet) else {
        return;
    };

    frame.push_primitive(
        PLANET_OWNERSHIP_LAYER,
        RenderPrimitive::Circle(RenderCircle::filled(
            render_point(planet.position),
            FLAG_CENTER_RADIUS,
            color,
        )),
    );

    let flag_count = (planet.radius / FLAG_RADIUS_DIVISOR).floor() as usize;
    if flag_count == 0 {
        return;
    }

    let scale = planet.radius * FLAG_SCALE_FACTOR;
    let stem_length = scale * FLAG_STEM_FACTOR;
    let flag_height = scale * FLAG_HEIGHT_FACTOR;
    let flag_width = scale * FLAG_WIDTH_FACTOR;

    for index in 0..flag_count {
        let theta = planet.wrapper_angle - core::f32::consts::FRAC_PI_4
            + index as f32 * core::f32::consts::TAU / flag_count as f32;
        let radial = Vec2::from_radians(theta);
        let tangent = radial.rotate_radians(core::f32::consts::FRAC_PI_2);
        let stem = planet.position + radial * stem_length;
        let tip = stem + radial * flag_height;
        let outer_side = tip + tangent * flag_width;
        let inner_side = stem + tangent * flag_width;

        frame.push_primitive(
            PLANET_OWNERSHIP_LAYER,
            RenderPrimitive::Polygon(RenderPolygon::filled(
                vec![
                    render_point(stem),
                    render_point(tip),
                    render_point(outer_side),
                    render_point(inner_side),
                ],
                color,
            )),
        );
        frame.push_primitive(
            PLANET_OWNERSHIP_LAYER,
            RenderPrimitive::Line(engine_common::RenderLine::new(
                render_point(planet.position),
                render_point(stem),
                Stroke::new(color, 1.0),
            )),
        );
    }
}

fn planet_flag_color(state: &SpacewarsState, planet: &PlanetState) -> Option<RenderColor> {
    if let Some(capturing_player) = planet.capturing_player_id {
        if planet.owner_id != Some(capturing_player) {
            let progress = capture_progress(planet);
            if progress > 0.0 {
                let player = state.players.get(capturing_player)?;
                return Some(with_intensity(render_color(player.color), progress));
            }
        }
    }

    planet
        .owner_id
        .and_then(|owner| state.players.get(owner))
        .map(|player| render_color(player.color))
}

fn render_spaceport(
    frame: &mut RenderFrame,
    state: &SpacewarsState,
    planet_index: usize,
    planet: &PlanetState,
) {
    if !state.terrain.supported(planet_index) {
        return;
    }
    let points = spaceport_points(planet)
        .into_iter()
        .map(render_point)
        .collect::<Vec<_>>();

    frame.push_primitive(
        SPACEPORT_LAYER,
        RenderPrimitive::Polygon(RenderPolygon {
            points: points.clone(),
            fill: Some(Fill::new(spaceport_color(state, planet_index, planet))),
            stroke: Some(Stroke::new(RenderColor::rgba(0.05, 0.08, 0.1, 0.8), 0.75)),
        }),
    );

    let Some(stroke) = spaceport_feedback_stroke(state, planet_index, planet) else {
        return;
    };
    frame.push_primitive(
        SPACEPORT_FEEDBACK_LAYER,
        RenderPrimitive::Polygon(RenderPolygon {
            points,
            fill: None,
            stroke: Some(stroke),
        }),
    );
}

fn spaceport_color(
    state: &SpacewarsState,
    planet_index: usize,
    planet: &PlanetState,
) -> RenderColor {
    if spaceport_status(state, planet_index) == SpaceportStatus::Contested {
        return blend_color(
            base_spaceport_color(state, planet),
            RenderColor::rgba(1.0, 0.6, 0.08, 0.9),
            0.35,
        );
    }

    if let SpaceportStatus::Active(ship_index) = spaceport_status(state, planet_index) {
        if let Some(ship) = state.ships.get(ship_index) {
            let player_color = render_color(state.players[ship.owner_id].color);
            if planet.owner_id != Some(ship.owner_id) && ship.form != ShipForm::EscapePod {
                let progress = capture_progress(planet);
                if progress > 0.0 {
                    return blend_color(
                        RenderColor::rgba(1.0, 1.0, 1.0, 0.82),
                        with_alpha(player_color, 0.82),
                        progress,
                    );
                }
            } else if planet.owner_id == Some(ship.owner_id) && ship.form == ShipForm::EscapePod {
                let progress = rebuild_progress(planet);
                if progress > 0.0 {
                    return blend_color(
                        with_alpha(dim(player_color, 0.55), 0.82),
                        with_alpha(player_color, 0.92),
                        progress,
                    );
                }
            }
        }
    }

    base_spaceport_color(state, planet)
}

fn base_spaceport_color(state: &SpacewarsState, planet: &PlanetState) -> RenderColor {
    planet
        .owner_id
        .and_then(|owner| state.players.get(owner))
        .map(|player| with_alpha(render_color(player.color), 0.82))
        .unwrap_or(RenderColor::rgba(1.0, 1.0, 1.0, 0.82))
}

fn spaceport_feedback_stroke(
    state: &SpacewarsState,
    planet_index: usize,
    planet: &PlanetState,
) -> Option<Stroke> {
    let status = spaceport_status(state, planet_index);
    if status == SpaceportStatus::Contested {
        let pulse = ((state.tick as f32 * 0.35).sin() + 1.0) * 0.5;
        let color = blend_color(
            RenderColor::rgba(1.0, 0.48, 0.02, 0.95),
            RenderColor::rgba(1.0, 0.95, 0.7, 1.0),
            pulse,
        );
        return Some(Stroke::new(color, 2.0 + pulse));
    }

    let SpaceportStatus::Active(ship_index) = status else {
        return None;
    };
    let ship = state.ships.get(ship_index)?;
    let player_color = render_color(state.players[ship.owner_id].color);
    let progress = if planet.owner_id == Some(ship.owner_id) && ship.form == ShipForm::EscapePod {
        rebuild_progress(planet)
    } else if planet.owner_id != Some(ship.owner_id) && ship.form != ShipForm::EscapePod {
        capture_progress(planet)
    } else {
        0.0
    };

    let width = 1.25 + progress * 1.25;
    Some(Stroke::new(with_alpha(player_color, 0.95), width))
}

fn capture_progress(planet: &PlanetState) -> f32 {
    (planet.taking_ownership_time / PLANET_CAPTURE_SECS).clamp(0.0, 1.0)
}

fn rebuild_progress(planet: &PlanetState) -> f32 {
    (planet.building_new_ship_time / POD_REBUILD_SECS).clamp(0.0, 1.0)
}

fn blend_color(from: RenderColor, to: RenderColor, t: f32) -> RenderColor {
    let t = t.clamp(0.0, 1.0);
    RenderColor::rgba(
        from.r + (to.r - from.r) * t,
        from.g + (to.g - from.g) * t,
        from.b + (to.b - from.b) * t,
        from.a + (to.a - from.a) * t,
    )
}

/// A government's tanks are olive.
const GOVERNMENT_TANK_COLOR: Color = Color::rgb(0.60, 0.68, 0.32);
/// Float the bar clear of the muzzle even when the turret points straight up.
const TANK_HEALTH_BAR_HEIGHT: f32 = cannon::PIVOT_HEIGHT + cannon::BARREL_LENGTH + 0.5;

/// A tank takes the color of the player it fights for, or the government's
/// olive, so its side reads at a glance.
fn tank_color(state: &SpacewarsState, allegiance: Allegiance) -> Color {
    match allegiance {
        Allegiance::Player(player) => state.players[player.index()].color,
        Allegiance::Government(_) => GOVERNMENT_TANK_COLOR,
    }
}

/// Draws `tank` in `color`, with a bar above it that its health fills. The
/// bar stays above the tank against its gravity, even with the tank on its
/// back.
fn render_tank(frame: &mut RenderFrame, tank: &tanks::TankSnapshot, color: RenderColor) {
    let spec = physics::tank_spec();
    let outline = RenderColor::rgb(0.07, 0.09, 0.06);
    let chassis = tank.assembly.chassis;
    let drawing = engine_core::tank::Drawing {
        center: chassis.position,
        angle: chassis.angle,
        half_extents: Vec2::new(spec.chassis_half_width, spec.chassis_half_height),
        wheels: tank.assembly.wheels.map(|w| (w.position, w.angle)),
        wheel_radius: spec.wheel_radius,
        barrel: [tank.mount_position, tank.muzzle_position],
        frame_integrity: tank.frame_integrity,
        color,
    };
    match tank.phase {
        tanks::TankPhase::Assembling(build) => build.draw(frame, drawing),
        tanks::TankPhase::Operational { .. } => drawing.draw(frame, ROVER_LAYER),
    }
    let up = tank.up;
    let along = Vec2::new(up.y, -up.x);
    // At full health the bar is as long as the chassis.
    let length = 2.0 * spec.chassis_half_width;
    let start = chassis.position + up * TANK_HEALTH_BAR_HEIGHT - along * length * 0.5;
    frame.push_primitive(
        ROVER_LAYER + 1,
        RenderPrimitive::Line(engine_common::RenderLine::new(
            render_point(start),
            render_point(start + along * length),
            Stroke::new(outline, 0.6),
        )),
    );
    let health = (tank.health / tanks::TANK_HEALTH).clamp(0.0, 1.0);
    if health > 0.0 {
        frame.push_primitive(
            ROVER_LAYER + 1,
            RenderPrimitive::Line(engine_common::RenderLine::new(
                render_point(start),
                render_point(start + along * length * health),
                Stroke::new(color, 0.35),
            )),
        );
    }
}

fn render_rover(
    frame: &mut RenderFrame,
    rover: RoverSnapshot,
    owner_color: RenderColor,
    life_fraction: f32,
) {
    let spec = physics::spacewars_rover_spec();
    let outline = RenderColor::rgba(0.02, 0.02, 0.03, 0.95);
    let owner_color = blend_color(dim(owner_color, 0.35), owner_color, life_fraction);
    let suspension_color = with_alpha(owner_color, 0.9);
    for index in 0..2 {
        let wheel = rover.wheels[index];
        frame.push_primitive(
            ROVER_LAYER,
            RenderPrimitive::Line(engine_common::RenderLine::new(
                render_point(rover.suspension_anchors[index]),
                render_point(wheel.position),
                Stroke::new(suspension_color, 0.3),
            )),
        );
        frame.push_primitive(
            ROVER_LAYER,
            RenderPrimitive::Circle(RenderCircle {
                center: render_point(wheel.position),
                radius: spec.wheel_radius,
                fill: Some(Fill::new(dim(owner_color, 0.22))),
                stroke: Some(Stroke::new(owner_color, 0.24)),
            }),
        );
        let spoke = Vec2::from_radians(wheel.angle) * (spec.wheel_radius * 0.75);
        frame.push_primitive(
            ROVER_LAYER,
            RenderPrimitive::Line(engine_common::RenderLine::new(
                render_point(wheel.position - spoke),
                render_point(wheel.position + spoke),
                Stroke::new(owner_color, 0.18),
            )),
        );
    }

    let chassis_points = [
        Vec2::new(-spec.chassis_half_width, -spec.chassis_half_height),
        Vec2::new(spec.chassis_half_width, -spec.chassis_half_height),
        Vec2::new(spec.chassis_half_width, spec.chassis_half_height),
        Vec2::new(-spec.chassis_half_width, spec.chassis_half_height),
    ]
    .map(|point| rover.chassis.position + point.rotate_radians(rover.chassis.angle));
    frame.push_primitive(
        ROVER_LAYER,
        RenderPrimitive::Polygon(RenderPolygon {
            points: chassis_points.map(render_point).to_vec(),
            fill: Some(Fill::new(owner_color)),
            stroke: Some(Stroke::new(outline, 0.35)),
        }),
    );

    let bar_y = spec.chassis_half_height + 0.55;
    let bar_start = rover.chassis.position
        + Vec2::new(-spec.chassis_half_width, bar_y).rotate_radians(rover.chassis.angle);
    let bar_end = rover.chassis.position
        + Vec2::new(spec.chassis_half_width, bar_y).rotate_radians(rover.chassis.angle);
    let health_end = bar_start + (bar_end - bar_start) * life_fraction.clamp(0.0, 1.0);
    frame.push_primitive(
        ROVER_LAYER,
        RenderPrimitive::Line(engine_common::RenderLine::new(
            render_point(bar_start),
            render_point(bar_end),
            Stroke::new(outline, 0.55),
        )),
    );
    frame.push_primitive(
        ROVER_LAYER,
        RenderPrimitive::Line(engine_common::RenderLine::new(
            render_point(bar_start),
            render_point(health_end),
            Stroke::new(owner_color, 0.32),
        )),
    );
}

fn render_rover_mark(
    frame: &mut RenderFrame,
    position: Vec2,
    owner_color: RenderColor,
    life_fraction: f32,
) {
    let color = blend_color(dim(owner_color, 0.35), owner_color, life_fraction);
    frame.push_primitive(
        ROVER_LAYER,
        RenderPrimitive::Circle(RenderCircle {
            center: render_point(position),
            radius: ROVER_OVERVIEW_RADIUS,
            fill: Some(Fill::new(color)),
            stroke: Some(Stroke::new(RenderColor::WHITE, 0.75)),
        }),
    );
}

fn render_rover_build_marker(
    frame: &mut RenderFrame,
    state: &SpacewarsState,
    planet_index: usize,
    planet: &PlanetState,
    style: RoverRenderStyle,
) {
    let Some(build) = state.rover_builds.get(planet_index).copied() else {
        return;
    };
    let Some(owner_id) = build.owner_id else {
        return;
    };
    if build.progress >= 1.0
        || state
            .rovers
            .iter()
            .any(|rover| rover.planet == planet_index)
    {
        return;
    }
    let Some(player) = state.players.get(owner_id) else {
        return;
    };

    let progress = build.progress.clamp(0.0, 1.0);
    let spec = physics::spacewars_rover_spec();
    let spawn = physics::spacewars_rover_spawn_pose(planet);
    let up = Vec2::from_radians(spawn.up_angle);
    let position =
        spawn.wheel_center + up * (spec.suspension_rest_length - spec.suspension_anchor_height);
    let color = render_color(player.color);

    match style {
        RoverRenderStyle::SimpleMark => {
            frame.push_primitive(
                ROVER_LAYER,
                RenderPrimitive::Circle(RenderCircle {
                    center: render_point(position),
                    radius: ROVER_OVERVIEW_RADIUS * (0.5 + progress * 0.5),
                    fill: Some(Fill::new(with_alpha(color, 0.12 + progress * 0.38))),
                    stroke: Some(Stroke::new(with_alpha(color, 0.8), 0.6)),
                }),
            );
        }
        RoverRenderStyle::Full => {
            frame.push_primitive(
                ROVER_LAYER,
                RenderPrimitive::Circle(RenderCircle {
                    center: render_point(position),
                    radius: spec.chassis_half_width,
                    fill: Some(Fill::new(with_alpha(color, 0.08 + progress * 0.12))),
                    stroke: Some(Stroke::new(with_alpha(color, 0.75), 0.25)),
                }),
            );
            let tangent = up.rotate_radians(core::f32::consts::FRAC_PI_2);
            let start = position - tangent * spec.chassis_half_width;
            let end = position + tangent * spec.chassis_half_width;
            frame.push_primitive(
                ROVER_LAYER,
                RenderPrimitive::Line(engine_common::RenderLine::new(
                    render_point(start),
                    render_point(end),
                    Stroke::new(with_alpha(RenderColor::BLACK, 0.85), 0.5),
                )),
            );
            frame.push_primitive(
                ROVER_LAYER,
                RenderPrimitive::Line(engine_common::RenderLine::new(
                    render_point(start),
                    render_point(start + (end - start) * progress),
                    Stroke::new(color, 0.3),
                )),
            );
        }
    }
}

fn render_ship(frame: &mut impl ShipArtSink, ship: &ShipState) {
    if ship.form == ShipForm::EscapePod {
        render_cockpit(frame, ship);
        return;
    }

    let transform = ship_transform(ship);
    let base = render_color(ship.color);
    let outline = RenderColor::rgba(0.02, 0.02, 0.03, 0.9);
    let left_wing = rotate_points(SHIP_LEFT_WING, SHIP_WING_PIVOT, ship.wing_theta);
    let right_wing = rotate_points(SHIP_RIGHT_WING, SHIP_WING_PIVOT, -ship.wing_theta);

    push_filled_polygon(
        frame,
        SHIP_LAYER,
        transform,
        &left_wing,
        dim(base, 0.72),
        outline,
    );
    push_filled_polygon(
        frame,
        SHIP_LAYER,
        transform,
        &right_wing,
        dim(base, 0.72),
        outline,
    );
    frame.rigid_polygon(
        SHIP_LAYER,
        ShipArtPart::WingMount,
        transform,
        RenderColor::rgba(10.0 / 255.0, 180.0 / 255.0, 50.0 / 255.0, 1.0),
        outline,
    );
    frame.rigid_polygon(
        SHIP_LAYER,
        ShipArtPart::Thruster,
        transform,
        dim(base, 0.58),
        outline,
    );
    frame.rigid_polygon(SHIP_LAYER, ShipArtPart::Hull, transform, base, outline);
    frame.rigid_polygon(
        SHIP_LAYER,
        ShipArtPart::Laser,
        transform,
        dim(base, 1.15),
        outline,
    );
    weapons::render_mounts(frame, ship);
    render_cockpit(frame, ship);
}

// Both forms draw the same pod around the physical body's origin. Destruction
// removes the surrounding hull without moving or rotating this cabin.
fn cockpit_transform(ship: &ShipState) -> Transform2 {
    Transform2 {
        translation: ship.position + physics::ship_pivot(ship.form) - POD_PIVOT,
        pivot: POD_PIVOT,
        ..ship_transform(ship)
    }
}

fn render_cockpit(frame: &mut impl ShipArtSink, ship: &ShipState) {
    let transform = cockpit_transform(ship);
    let base = render_color(ship.color);
    let outline = RenderColor::rgba(0.02, 0.02, 0.03, 0.9);

    frame.rigid_polygon(SHIP_LAYER, ShipArtPart::PodHull, transform, base, outline);
    frame.rigid_polygon(
        SHIP_LAYER,
        ShipArtPart::PodThruster,
        transform,
        dim(base, 0.72),
        outline,
    );
    frame.rigid_polygon(
        SHIP_LAYER,
        ShipArtPart::PodLaser,
        transform,
        RenderColor::BLUE,
        outline,
    );
    frame.push_primitive(
        SHIP_LAYER,
        RenderPrimitive::Circle(RenderCircle {
            center: render_point(transform.transform_point(POD_COCKPIT_CENTER)),
            radius: POD_COCKPIT_RADIUS,
            fill: Some(Fill::new(RenderColor::BLUE)),
            stroke: Some(Stroke::new(outline, 0.75)),
        }),
    );
}

fn render_ship_bounds(
    frame: &mut RenderFrame,
    low: Circle,
    high: &BoundsList,
    mode: BoundsDrawMode,
) {
    if mode.show_high() {
        for bounds in high.iter() {
            if let Bounds2::Circle(circle) = bounds {
                push_bounds_circle(
                    frame,
                    BOUNDS_HIGH_LAYER,
                    *circle,
                    RenderColor::rgba(1.0, 0.85, 0.05, 0.72),
                    0.45,
                );
            }
        }
    }

    if mode.show_low() {
        push_bounds_circle(
            frame,
            BOUNDS_LOW_LAYER,
            low,
            RenderColor::rgba(0.05, 0.8, 1.0, 0.95),
            1.0,
        );
    }
}

fn push_bounds_circle(
    frame: &mut RenderFrame,
    layer: i32,
    circle: Circle,
    color: RenderColor,
    width: f32,
) {
    frame.push_primitive(
        layer,
        RenderPrimitive::Circle(RenderCircle {
            center: render_point(circle.center),
            radius: circle.radius,
            fill: None,
            stroke: Some(Stroke::new(color, width)),
        }),
    );
}

fn ship_transform(ship: &ShipState) -> Transform2 {
    Transform2 {
        translation: ship.position,
        scale: Vec2::splat(1.0),
        rotation_radians: ship.rotation_radians,
        pivot: if ship.form == ShipForm::EscapePod {
            POD_PIVOT
        } else {
            SHIP_PIVOT
        },
    }
}

fn rotate_points(points: [Vec2; 3], pivot: Vec2, radians: f32) -> [Vec2; 3] {
    points.map(|point| (point - pivot).rotate_radians(radians) + pivot)
}

fn render_ship_label(frame: &mut RenderFrame, state: &SpacewarsState, ship: &ShipState) {
    let player = &state.players[ship.owner_id];
    let mut text = RenderText::new(
        render_point(ship.position + Vec2::new(2.5, 18.0)),
        format!("{} {:.1}", player.name, ship.life.max(0.0)),
    );
    text.color = render_color(player.color);
    text.size = 14.0;
    text.anchor = TextAnchor::Center;
    frame.push_primitive(LABEL_LAYER, RenderPrimitive::Text(text));
}

fn push_filled_polygon(
    frame: &mut (impl ShipArtSink + ?Sized),
    layer: i32,
    transform: Transform2,
    points: &[Vec2],
    fill: RenderColor,
    outline: RenderColor,
) {
    frame.push_primitive(
        layer,
        RenderPrimitive::Polygon(RenderPolygon {
            points: points
                .iter()
                .map(|point| render_point(transform.transform_point(*point)))
                .collect(),
            fill: Some(Fill::new(fill)),
            stroke: Some(Stroke::new(outline, 0.75)),
        }),
    );
}

fn render_point(point: Vec2) -> RenderPoint {
    RenderPoint::new(point.x, point.y)
}

fn render_color(color: Color) -> RenderColor {
    RenderColor::rgba(color.r, color.g, color.b, color.a)
}

fn with_alpha(color: RenderColor, alpha: f32) -> RenderColor {
    RenderColor::rgba(color.r, color.g, color.b, alpha)
}

fn dim(color: RenderColor, scale: f32) -> RenderColor {
    RenderColor::rgba(
        (color.r * scale).clamp(0.0, 1.0),
        (color.g * scale).clamp(0.0, 1.0),
        (color.b * scale).clamp(0.0, 1.0),
        color.a,
    )
}

fn with_intensity(color: RenderColor, intensity: f32) -> RenderColor {
    let intensity = intensity.clamp(0.0, 1.0);
    RenderColor::rgba(
        color.r * intensity,
        color.g * intensity,
        color.b * intensity,
        color.a * intensity,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::path::{Path, PathBuf};

    use engine_common::RenderLine;
    use image::{Rgba, RgbaImage};

    const EPS: f32 = 1.0e-4;
    const SNAPSHOT_SIZE: u32 = 768;

    fn init_deathmatch() -> SpacewarsState {
        SpacewarsScenario::init(SpacewarsConfig::deathmatch(), 123)
    }

    fn init_deathmatch_no_asteroids() -> SpacewarsState {
        let mut config = SpacewarsConfig::deathmatch();
        config.asteroid_probability_per_sec = 0.0;
        config.universe_radius = 1_000;
        let mut state = SpacewarsScenario::init(config, 123);
        state.ships[1].position = Vec2::new(800.0, 800.0);
        state
    }

    fn init_default(seed: u64) -> SpacewarsState {
        SpacewarsScenario::init(SpacewarsConfig::default(), seed)
    }

    fn init_rover_world(seed: u64) -> SpacewarsState {
        let config = SpacewarsConfig {
            asteroid_probability_per_sec: 0.0,
            use_starfield: false,
            ..SpacewarsConfig::default()
        };
        SpacewarsScenario::init(config, seed)
    }

    fn largest_rover_planet(state: &SpacewarsState) -> usize {
        state
            .planets
            .iter()
            .enumerate()
            .filter(|(_, planet)| planet.radius >= ROVER_MIN_PLANET_RADIUS)
            .max_by(|(_, left), (_, right)| left.radius.total_cmp(&right.radius))
            .map(|(index, _)| index)
            .expect("default world should contain a rover-sized planet")
    }

    fn deploy_rover_on_next_step(state: &mut SpacewarsState, planet: usize, owner_id: usize) {
        state.planets[planet].owner_id = Some(owner_id);
        state.rover_builds[planet] = RoverBuildState {
            owner_id: Some(owner_id),
            progress: 1.0,
        };
        step(state, &[]);
        assert_eq!(state.rovers.len(), 1);
        assert_eq!(state.rovers[0].planet, planet);
        assert_eq!(state.rovers[0].owner_id, owner_id);
    }

    fn step(state: &mut SpacewarsState, actions: &[Action]) -> StepResult {
        SpacewarsScenario::step(state, actions, Duration::from_secs_f32(1.0 / 60.0))
    }

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() <= EPS,
            "actual {actual} expected {expected}"
        );
    }

    fn assert_vec_close(actual: Vec2, expected: Vec2) {
        assert_close(actual.x, expected.x);
        assert_close(actual.y, expected.y);
    }

    fn expected_gravity_delta(state: &SpacewarsState, ship_position: Vec2) -> Vec2 {
        let mut delta = Vec2::ZERO;

        for body in body_physics(state) {
            delta += gravity_delta(ship_position, body.position, body.mass);
        }

        delta
    }

    fn gravity_delta(ship_position: Vec2, attractor_position: Vec2, attractor_mass: f32) -> Vec2 {
        let offset = attractor_position - ship_position;
        let distance = offset.length();
        offset.normalized() * gravity_acceleration_attracted_to(attractor_mass, distance, 1.0)
    }

    fn test_planet(position: Vec2, radius: f32) -> PlanetState {
        PlanetState {
            position,
            radius,
            mass: 0.0,
            color: Color::GREEN,
            owner_id: None,
            capturing_player_id: None,
            previous_docked_ship: None,
            dock_contest_time: 0.0,
            taking_ownership_time: 0.0,
            building_new_ship_time: 0.0,
            orbit_radius: 0.0,
            orbit_angle: 0.0,
            orbit_omega: 0.0,
            wrapper_angle: 0.0,
            wrapper_omega: 0.0,
        }
    }

    fn land_ship_on_planet(state: &mut SpacewarsState, ship: usize, planet: usize) {
        state.spaceport_contacts = vec![SpaceportContact {
            ship,
            planet,
            phase: SpaceportContactPhase::Landed,
        }];
    }

    fn land_ships_on_planet(state: &mut SpacewarsState, ships: &[usize], planet: usize) {
        state.spaceport_contacts = ships
            .iter()
            .copied()
            .map(|ship| SpaceportContact {
                ship,
                planet,
                phase: SpaceportContactPhase::Landed,
            })
            .collect();
    }

    fn step_until_spaceport_ejection_finishes(state: &mut SpacewarsState, ship: usize) {
        for _ in 0..60 {
            if state.ships[ship].spaceport_ejection.is_none() {
                return;
            }
            step(state, &[]);
        }

        panic!("ship {ship} did not finish its spaceport ejection");
    }

    fn circle_primitive_count(frame: &RenderFrame) -> usize {
        frame
            .layers
            .iter()
            .flat_map(|layer| &layer.primitives)
            .filter(|primitive| matches!(primitive, RenderPrimitive::Circle(_)))
            .count()
    }

    fn polygon_primitive_count(frame: &RenderFrame) -> usize {
        frame
            .layers
            .iter()
            .flat_map(|layer| &layer.primitives)
            .filter(|primitive| matches!(primitive, RenderPrimitive::Polygon(_)))
            .count()
    }

    fn text_values(frame: &RenderFrame) -> Vec<String> {
        frame
            .layers
            .iter()
            .flat_map(|layer| &layer.primitives)
            .filter_map(|primitive| match primitive {
                RenderPrimitive::Text(text) => Some(text.text.clone()),
                _ => None,
            })
            .collect()
    }

    fn test_particle_points(center: Vec2) -> [Vec2; 3] {
        [
            center + Vec2::new(0.0, 1.0),
            center + Vec2::new(-0.8660254, -0.5),
            center + Vec2::new(0.8660254, -0.5),
        ]
    }

    fn artifact_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join("target/test-artifacts/spacewars-bounds")
    }

    fn write_debug_png(frame: &RenderFrame, path: &Path) {
        let mut image = RgbaImage::from_pixel(SNAPSHOT_SIZE, SNAPSHOT_SIZE, Rgba([6, 8, 18, 255]));

        for layer in frame.ordered_layers() {
            for primitive in &layer.primitives {
                match primitive {
                    RenderPrimitive::Circle(circle) => draw_circle(&mut image, frame, circle),
                    RenderPrimitive::Line(line) => draw_line(&mut image, frame, line),
                    RenderPrimitive::Polygon(polygon) => draw_polygon(&mut image, frame, polygon),
                    RenderPrimitive::Text(_) => {}
                }
            }
        }

        image.save(path).expect("debug bounds PNG should save");
    }

    fn draw_circle(image: &mut RgbaImage, frame: &RenderFrame, circle: &RenderCircle) {
        let (cx, cy) = project(frame, circle.center);
        let radius = circle.radius * SNAPSHOT_SIZE as f32 / frame.camera.height;
        let stroke_width = circle
            .stroke
            .as_ref()
            .map(|stroke| stroke.width.max(1.0))
            .unwrap_or(0.0);
        let min_x = (cx - radius - stroke_width).floor().max(0.0) as u32;
        let max_x = (cx + radius + stroke_width)
            .ceil()
            .min(SNAPSHOT_SIZE as f32 - 1.0) as u32;
        let min_y = (cy - radius - stroke_width).floor().max(0.0) as u32;
        let max_y = (cy + radius + stroke_width)
            .ceil()
            .min(SNAPSHOT_SIZE as f32 - 1.0) as u32;

        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let dx = x as f32 + 0.5 - cx;
                let dy = y as f32 + 0.5 - cy;
                let distance = (dx * dx + dy * dy).sqrt();

                if let Some(fill) = circle.fill {
                    if distance <= radius {
                        blend_pixel(image, x, y, fill.color);
                    }
                }

                if let Some(stroke) = circle.stroke {
                    if (distance - radius).abs() <= stroke_width * 0.5 {
                        blend_pixel(image, x, y, stroke.color);
                    }
                }
            }
        }
    }

    fn draw_line(image: &mut RgbaImage, frame: &RenderFrame, line: &RenderLine) {
        let (x1, y1) = project(frame, line.start);
        let (x2, y2) = project(frame, line.end);
        draw_projected_line(
            image,
            x1,
            y1,
            x2,
            y2,
            line.stroke.color,
            line.stroke.width.max(1.0),
        );
    }

    fn draw_polygon(image: &mut RgbaImage, frame: &RenderFrame, polygon: &RenderPolygon) {
        let points = polygon
            .points
            .iter()
            .map(|point| project(frame, *point))
            .collect::<Vec<_>>();
        if points.is_empty() {
            return;
        }

        let min_x = points
            .iter()
            .map(|point| point.0)
            .fold(f32::INFINITY, f32::min)
            .floor()
            .max(0.0) as u32;
        let max_x = points
            .iter()
            .map(|point| point.0)
            .fold(f32::NEG_INFINITY, f32::max)
            .ceil()
            .min(SNAPSHOT_SIZE as f32 - 1.0) as u32;
        let min_y = points
            .iter()
            .map(|point| point.1)
            .fold(f32::INFINITY, f32::min)
            .floor()
            .max(0.0) as u32;
        let max_y = points
            .iter()
            .map(|point| point.1)
            .fold(f32::NEG_INFINITY, f32::max)
            .ceil()
            .min(SNAPSHOT_SIZE as f32 - 1.0) as u32;

        if let Some(fill) = polygon.fill {
            for y in min_y..=max_y {
                for x in min_x..=max_x {
                    if point_in_polygon((x as f32 + 0.5, y as f32 + 0.5), &points) {
                        blend_pixel(image, x, y, fill.color);
                    }
                }
            }
        }

        if let Some(stroke) = polygon.stroke {
            for index in 0..points.len() {
                let start = points[index];
                let end = points[(index + 1) % points.len()];
                draw_projected_line(
                    image,
                    start.0,
                    start.1,
                    end.0,
                    end.1,
                    stroke.color,
                    stroke.width.max(1.0),
                );
            }
        }
    }

    fn draw_projected_line(
        image: &mut RgbaImage,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        color: RenderColor,
        width: f32,
    ) {
        let min_x = x1.min(x2).floor().max(0.0) as u32;
        let max_x = x1.max(x2).ceil().min(SNAPSHOT_SIZE as f32 - 1.0) as u32;
        let min_y = y1.min(y2).floor().max(0.0) as u32;
        let max_y = y1.max(y2).ceil().min(SNAPSHOT_SIZE as f32 - 1.0) as u32;
        let half_width = width * 0.5;

        for y in min_y..=max_y {
            for x in min_x..=max_x {
                if distance_to_segment((x as f32 + 0.5, y as f32 + 0.5), (x1, y1), (x2, y2))
                    <= half_width
                {
                    blend_pixel(image, x, y, color);
                }
            }
        }
    }

    fn point_in_polygon(point: (f32, f32), polygon: &[(f32, f32)]) -> bool {
        let mut inside = false;
        let mut previous = polygon.len() - 1;
        for current in 0..polygon.len() {
            let (xi, yi) = polygon[current];
            let (xj, yj) = polygon[previous];
            if ((yi > point.1) != (yj > point.1))
                && (point.0 < (xj - xi) * (point.1 - yi) / (yj - yi) + xi)
            {
                inside = !inside;
            }
            previous = current;
        }
        inside
    }

    fn distance_to_segment(point: (f32, f32), start: (f32, f32), end: (f32, f32)) -> f32 {
        let segment = (end.0 - start.0, end.1 - start.1);
        let len_sq = segment.0 * segment.0 + segment.1 * segment.1;
        if len_sq == 0.0 {
            return ((point.0 - start.0).powi(2) + (point.1 - start.1).powi(2)).sqrt();
        }

        let t = (((point.0 - start.0) * segment.0 + (point.1 - start.1) * segment.1) / len_sq)
            .clamp(0.0, 1.0);
        let closest = (start.0 + segment.0 * t, start.1 + segment.1 * t);
        ((point.0 - closest.0).powi(2) + (point.1 - closest.1).powi(2)).sqrt()
    }

    fn project(frame: &RenderFrame, point: RenderPoint) -> (f32, f32) {
        let viewport = frame.camera.world_to_viewport(point, 1.0);
        (
            viewport.x * (SNAPSHOT_SIZE - 1) as f32,
            viewport.y * (SNAPSHOT_SIZE - 1) as f32,
        )
    }

    fn blend_pixel(image: &mut RgbaImage, x: u32, y: u32, color: RenderColor) {
        let alpha = color.a.clamp(0.0, 1.0);
        let pixel = image.get_pixel_mut(x, y);
        let dst = pixel.0;
        let src = [
            (color.r.clamp(0.0, 1.0) * 255.0).round() as u8,
            (color.g.clamp(0.0, 1.0) * 255.0).round() as u8,
            (color.b.clamp(0.0, 1.0) * 255.0).round() as u8,
        ];

        pixel.0 = [
            blend_channel(src[0], dst[0], alpha),
            blend_channel(src[1], dst[1], alpha),
            blend_channel(src[2], dst[2], alpha),
            255,
        ];
    }

    fn blend_channel(src: u8, dst: u8, alpha: f32) -> u8 {
        (src as f32 * alpha + dst as f32 * (1.0 - alpha)).round() as u8
    }

    #[test]
    fn init_builds_original_two_ship_starting_positions() {
        let state = init_deathmatch();

        assert_eq!(state.seed, 123);
        assert_eq!(state.tick, 0);
        assert_eq!(state.winner, None);
        assert_eq!(state.config.universe_radius, 300);
        assert_eq!(state.ships[0].owner_id, 0);
        assert_eq!(state.ships[0].form, ShipForm::Ship);
        assert_eq!(state.ships[0].position, Vec2::new(375.0, 450.0));
        assert_eq!(state.ships[1].owner_id, 1);
        assert_eq!(state.ships[1].form, ShipForm::Ship);
        assert_eq!(state.ships[1].position, Vec2::new(375.0, 500.0));
        assert_eq!(state.ships[0].life, 50.0);
        assert_eq!(state.ships[0].life_max, 50.0);
        assert_eq!(state.ships[1].life, 50.0);
        assert_eq!(state.ships[1].life_max, 50.0);
        assert!(!state.ships[0].dead);
        assert!(!state.ships[1].dead);
        assert!(state.ships[0].exhaust_trails.is_empty());
        assert!(state.ships[1].exhaust_trails.is_empty());
        assert_eq!(state.players[0].name, "Player 1");
        assert_eq!(state.players[1].name, "Player 2");
        assert_eq!(state.players[0].planet_count, 0);
        assert_eq!(state.players[1].planet_count, 0);
        assert!(!state.players[0].eliminated);
        assert!(!state.players[1].eliminated);
        assert!(state.sun.is_none());
        assert!(state.planets.is_empty());
        assert!(
            !state
                .starfield
                .as_ref()
                .expect("deathmatch keeps the original startup starfield enabled")
                .stars
                .is_empty()
        );
        assert!(state.particles.is_empty());
        assert!(state.laser_hits.is_empty());
        assert!(state.ship_collisions.is_empty());
        assert!(state.ship_debris_collisions.is_empty());
        assert!(state.debris_collisions.is_empty());
        assert!(state.debris_body_collisions.is_empty());
        assert!(state.body_collisions.is_empty());
        assert!(state.spaceport_contacts.is_empty());
    }

    #[test]
    fn benchmark_init_seeds_dense_deterministic_workload() {
        let first = SpacewarsScenario::init_benchmark(77);
        let replay = SpacewarsScenario::init_benchmark(77);
        let different = SpacewarsScenario::init_benchmark(78);

        assert_eq!(first.debris.len(), BENCHMARK_ASTEROIDS);
        assert_eq!(first.particles.len(), BENCHMARK_PARTICLES);
        assert_eq!(first.debris, replay.debris);
        assert_eq!(first.particles, replay.particles);
        assert_ne!(first.debris, different.debris);
        assert_eq!(
            SpacewarsScenario::benchmark_counts(&first),
            SpacewarsBenchmarkCounts {
                asteroids: BENCHMARK_ASTEROIDS,
                fragments: 0,
                shells: 0,
                particles: BENCHMARK_PARTICLES,
                ..SpacewarsBenchmarkCounts::default()
            }
        );
        assert_eq!(first.config.asteroid_probability_per_sec, 100.0);
        assert_eq!(first.ships[0].life_max, 500.0);
        assert_eq!(first.ships[1].life_max, 500.0);
    }

    #[test]
    fn default_config_builds_original_style_sun_and_planet_bands() {
        let state = init_default(123);
        let sun = state.sun.expect("default config should create a sun");
        let universe_radius = state.config.universe_radius as f32;

        assert_eq!(state.config.universe_radius, 1200);
        assert_eq!(state.ships[0].life, 100.0);
        assert_eq!(state.ships[0].life_max, 100.0);
        assert_eq!(state.ships[1].life, 100.0);
        assert_eq!(state.ships[1].life_max, 100.0);
        assert_eq!(sun.position, Vec2::new(universe_radius, universe_radius));
        assert_eq!(sun.radius, SUN_RADIUS);
        assert_close(sun.mass, body_mass(SUN_RADIUS));
        assert!(!state.planets.is_empty());
        assert!(state.planets.len() <= MAX_PLANETS);
        assert!(
            !state
                .starfield
                .as_ref()
                .expect("default config should create a starfield")
                .stars
                .is_empty()
        );

        for planet in &state.planets {
            assert!(planet.radius >= MIN_PLANET_RADIUS);
            assert!(planet.radius < MAX_PLANET_RADIUS);
            assert_eq!(planet.owner_id, None);
            assert_eq!(planet.capturing_player_id, None);
            assert_eq!(planet.previous_docked_ship, None);
            assert_eq!(planet.dock_contest_time, 0.0);
            assert!(planet.orbit_radius + planet.radius < universe_radius);
            assert_close(
                planet.position.distance_to(sun.position),
                planet.orbit_radius,
            );
            assert_close(planet.mass, body_mass(planet.radius));
        }
    }

    #[test]
    fn world_generation_replays_from_seed() {
        let first = init_default(7);
        let replay = init_default(7);
        let different = init_default(8);

        assert_eq!(first.sun, replay.sun);
        assert_eq!(first.planets, replay.planets);
        assert_eq!(first.starfield, replay.starfield);
        assert_ne!(first.planets, different.planets);
        assert_ne!(first.starfield, different.starfield);
    }

    #[test]
    fn starfield_generation_stays_inside_universe() {
        let state = init_deathmatch();
        let starfield = state
            .starfield
            .as_ref()
            .expect("deathmatch should create a starfield");
        let universe_radius = state.config.universe_radius as f32;
        let center = universe_center(universe_radius);

        assert!(!starfield.stars.is_empty());
        assert!(starfield.stars.len() <= STARFIELD_MAX_STARS);
        for star in &starfield.stars {
            for point in star.points {
                assert!(point.distance_to(center) <= universe_radius + EPS);
            }
            assert!(
                star_center(star).distance_to(center) + star_point_radius(star)
                    <= universe_radius + EPS
            );
        }
    }

    #[test]
    fn starfield_respects_config_flag() {
        let mut config = SpacewarsConfig::deathmatch();
        config.use_starfield = false;

        let state = SpacewarsScenario::init(config, 123);

        assert!(state.starfield.is_none());
    }

    #[test]
    fn planets_advance_on_original_orbit_rates() {
        let mut state = init_default(123);
        let sun = state.sun.expect("default config should create a sun");
        let planet_index = state
            .planets
            .iter()
            .position(|planet| planet.orbit_omega.abs() > EPS)
            .expect("seed should produce at least one moving planet");
        let start = state.planets[planet_index];

        step(&mut state, &[]);

        let updated = state.planets[planet_index];
        assert_close(
            updated.orbit_angle,
            start.orbit_angle + start.orbit_omega / 60.0,
        );
        assert_close(
            updated.wrapper_angle,
            start.wrapper_angle + start.wrapper_omega / 60.0,
        );
        assert_vec_close(
            updated.position,
            sun.position + Vec2::from_radians(updated.orbit_angle) * updated.orbit_radius,
        );
        assert_close(
            updated.position.distance_to(sun.position),
            updated.orbit_radius,
        );
        assert_ne!(updated.position, start.position);
    }

    #[test]
    fn planet_orbits_replay_from_seed_and_tick_count() {
        let mut first = init_default(7);
        let mut replay = init_default(7);
        let mut shorter = init_default(7);

        for _ in 0..10 {
            step(&mut first, &[]);
            step(&mut replay, &[]);
        }
        for _ in 0..9 {
            step(&mut shorter, &[]);
        }

        assert_eq!(first.planets, replay.planets);
        assert_ne!(first.planets, shorter.planets);
    }

    #[test]
    fn world_gravity_accelerates_and_moves_ship_in_the_same_physics_tick() {
        let mut state = init_default(123);
        let start_position = state.ships[0].position;

        step(&mut state, &[]);

        let expected_velocity = expected_gravity_delta(&state, start_position);
        assert_vec_close(state.ships[0].velocity, expected_velocity);
        assert_vec_close(
            state.ships[0].position,
            start_position + expected_velocity / 60.0,
        );
        assert!(
            state.ships[0].velocity.dot(
                state
                    .sun
                    .expect("default config should create a sun")
                    .position
                    - start_position
            ) > 0.0
        );
    }

    #[test]
    fn world_gravity_uses_the_new_velocity_for_each_physics_step() {
        let mut state = init_default(123);

        step(&mut state, &[]);
        let position_after_first_step = state.ships[0].position;
        let velocity_after_first_step = state.ships[0].velocity;
        step(&mut state, &[]);

        assert_vec_close(
            state.ships[0].position,
            position_after_first_step + state.ships[0].velocity / 60.0,
        );
        assert!(
            state.ships[0].velocity.length() > velocity_after_first_step.length(),
            "gravity should continue accelerating the ship"
        );
    }

    #[test]
    fn shared_gravity_keeps_celestial_sources_and_mechanical_targets_distinct() {
        let mut state = SpacewarsScenario::init_benchmark(123);
        let celestial_bodies = usize::from(state.sun.is_some()) + state.planets.len();
        let mechanical_targets = state.ships.len() + state.debris.len() + state.particles.len();

        step(&mut state, &[]);

        let gravity = state.last_step_metrics.gravity;
        assert_eq!(gravity.direct_source_count, celestial_bodies);
        assert_eq!(gravity.hierarchical_source_count, 0);
        assert_eq!(gravity.target_count, mechanical_targets);
        assert_eq!(
            gravity.participant_count,
            celestial_bodies + mechanical_targets
        );
        assert_eq!(gravity.approximations, 0);
    }

    #[test]
    fn gravity_at_zero_distance_leaves_velocity_unchanged() {
        let participants = [
            GravityParticipant::direct_source(
                GravityId::new(1),
                Vec2::new(10.0, 20.0),
                body_mass(10.0),
            ),
            GravityParticipant::dynamic(GravityId::new(2), Vec2::new(10.0, 20.0), SHIP_MASS),
        ];
        let mut solver = GravitySolver::new();
        let outputs = solver
            .solve(
                &participants,
                GravityConfig {
                    backend: GravityBackend::Exact,
                    softening: GRAVITY_SOFTENING,
                    interaction_scale: GRAVITY,
                },
            )
            .unwrap();

        assert_eq!(outputs[1].velocity_delta, Vec2::ZERO);
    }

    #[test]
    fn ship_bounds_replay_from_same_state() {
        let state = init_deathmatch();
        let first = ship_triangles(&state.ships[0]);
        let replay = ship_triangles(&state.ships[0]);

        assert_eq!(first, replay);
        assert_eq!(ship_low_bounds(&first), ship_low_bounds(&replay));
        assert_eq!(ship_high_bounds(&first), ship_high_bounds(&replay));
    }

    #[test]
    fn bounds_debug_modes_control_low_and_high_visibility() {
        let state = init_deathmatch();
        let high = render_ship_bounds_debug_frame(&state.ships[0], BoundsDrawMode::High);
        let low_high = render_ship_bounds_debug_frame(&state.ships[0], BoundsDrawMode::LowAndHigh);
        let low = render_ship_bounds_debug_frame(&state.ships[0], BoundsDrawMode::Low);

        assert!(circle_primitive_count(&high) > 1);
        assert_eq!(circle_primitive_count(&low), 2);
        assert_eq!(
            circle_primitive_count(&low_high),
            circle_primitive_count(&high) + 1
        );
    }

    #[test]
    fn bounds_debug_pngs_are_written_for_all_modes() {
        let state = init_deathmatch();
        let output_dir = artifact_dir();
        std::fs::create_dir_all(&output_dir).expect("debug bounds artifact dir should exist");

        let cases = [
            ("ship-bounds-high.png", BoundsDrawMode::High),
            ("ship-bounds-low-high.png", BoundsDrawMode::LowAndHigh),
            ("ship-bounds-low.png", BoundsDrawMode::Low),
        ];

        for (filename, mode) in cases {
            let path = output_dir.join(filename);
            let frame = render_ship_bounds_debug_frame(&state.ships[0], mode);
            write_debug_png(&frame, &path);

            assert!(path.exists());
            assert!(
                std::fs::metadata(path)
                    .expect("debug bounds PNG should stat")
                    .len()
                    > 0
            );
        }
    }

    #[test]
    fn body_collision_detection_uses_ship_high_bounds() {
        let mut state = init_deathmatch();
        let right_wing_tip = ship_triangles(&state.ships[0])[1][2];
        state.sun = Some(SunState {
            position: right_wing_tip,
            radius: 2.0,
            mass: 0.0,
            color: Color::YELLOW,
        });

        assert_eq!(
            detect_body_collisions(&state),
            vec![BodyCollision {
                ship: 0,
                body: BodyId::Sun,
            }]
        );
    }

    #[test]
    fn body_collision_detection_rejects_distant_body() {
        let mut state = init_deathmatch();
        state.sun = Some(SunState {
            position: Vec2::new(10_000.0, 10_000.0),
            radius: 2.0,
            mass: 0.0,
            color: Color::YELLOW,
        });

        assert!(detect_body_collisions(&state).is_empty());
    }

    #[test]
    fn body_collision_detection_selects_deepest_contact_per_ship() {
        let mut state = init_deathmatch();
        let ship_low = ship_low_bounds(&ship_triangles(&state.ships[0]));
        state.planets = vec![test_planet(ship_low.center, 5.0)];
        state.sun = Some(SunState {
            position: ship_low.center,
            radius: 20.0,
            mass: 0.0,
            color: Color::YELLOW,
        });

        assert_eq!(
            detect_body_collisions(&state),
            vec![BodyCollision {
                ship: 0,
                body: BodyId::Sun,
            }]
        );
    }

    #[test]
    fn ship_collision_detection_uses_high_bounds_after_low_hit() {
        let mut state = init_deathmatch();
        state.ships[1].position = state.ships[0].position + Vec2::new(11.5, 0.0);
        let first_low = ship_low_bounds(&ship_triangles(&state.ships[0]));
        let second_low = ship_low_bounds(&ship_triangles(&state.ships[1]));

        assert!(Bounds2::Circle(first_low).intersects(&Bounds2::Circle(second_low)));
        assert!(detect_ship_collisions(&state).is_empty());
    }

    #[test]
    fn collide_entities_exchanges_equal_mass_velocity_and_separates_by_speed_share() {
        let mut a = EntityCollisionBody {
            position: Vec2::new(-5.0, 0.0),
            velocity: Vec2::new(10.0, 0.0),
            mass: 2.0,
            low: Circle::new(Vec2::new(-5.0, 0.0), 6.0),
        };
        let mut b = EntityCollisionBody {
            position: Vec2::new(5.0, 0.0),
            velocity: Vec2::new(-4.0, 0.0),
            mass: 2.0,
            low: Circle::new(Vec2::new(5.0, 0.0), 6.0),
        };

        collide_entities(&mut a, &mut b);

        assert_vec_close(a.velocity, Vec2::new(-3.6, 0.0));
        assert_vec_close(b.velocity, Vec2::new(9.0, 0.0));
        assert_vec_close(a.position, Vec2::new(-6.428571, 0.0));
        assert_vec_close(b.position, Vec2::new(5.571429, 0.0));
    }

    #[test]
    fn collide_entities_splits_static_overlap_evenly() {
        let mut a = EntityCollisionBody {
            position: Vec2::new(-5.0, 0.0),
            velocity: Vec2::ZERO,
            mass: 2.0,
            low: Circle::new(Vec2::new(-5.0, 0.0), 6.0),
        };
        let mut b = EntityCollisionBody {
            position: Vec2::new(5.0, 0.0),
            velocity: Vec2::ZERO,
            mass: 2.0,
            low: Circle::new(Vec2::new(5.0, 0.0), 6.0),
        };

        collide_entities(&mut a, &mut b);

        assert_eq!(a.velocity, Vec2::ZERO);
        assert_eq!(b.velocity, Vec2::ZERO);
        assert_vec_close(a.position, Vec2::new(-6.0, 0.0));
        assert_vec_close(b.position, Vec2::new(6.0, 0.0));
    }

    #[test]
    fn resolve_ship_collisions_bounces_ships_without_damage() {
        let mut state = init_deathmatch();
        let start_life = [state.ships[0].life, state.ships[1].life];
        state.ships[1].position = state.ships[0].position + Vec2::new(0.0, 3.0);
        state.ships[0].velocity = Vec2::new(0.0, 20.0);
        state.ships[1].velocity = Vec2::new(0.0, -10.0);
        let start_distance = state.ships[0].position.distance_to(state.ships[1].position);

        let collisions = resolve_ship_collisions(&mut state);

        assert_eq!(collisions, vec![ShipCollision { a: 0, b: 1 }]);
        assert_vec_close(state.ships[0].velocity, Vec2::new(0.0, -9.0));
        assert_vec_close(state.ships[1].velocity, Vec2::new(0.0, 18.0));
        assert!(state.ships[0].position.distance_to(state.ships[1].position) > start_distance);
        assert_eq!(state.ships[0].life, start_life[0]);
        assert_eq!(state.ships[1].life, start_life[1]);
    }

    #[test]
    fn ship_debris_collision_bounces_then_applies_shared_damage() {
        let mut state = init_deathmatch();
        let ship_low = ship_low_bounds(&ship_triangles(&state.ships[0]));
        state.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            ship_low.center,
            Vec2::new(0.0, -15.0),
            8.0,
            0.01,
            Color::DIM_GREY,
        ));
        state.ships[0].velocity = Vec2::new(0.0, 20.0);
        let ship_life = state.ships[0].life;
        let debris_life = state.debris[0].life;

        let collisions = resolve_ship_debris_collisions(&mut state);

        let damage = state.debris[0].damage_amount(state.ships[0].velocity);
        assert_eq!(collisions, vec![ShipDebrisCollision { ship: 0, debris: 0 }]);
        assert!(state.ships[0].velocity.y < 0.0);
        assert!(state.debris[0].velocity.y > 0.0);
        assert_close(state.ships[0].life, ship_life - damage);
        assert_close(state.debris[0].life, debris_life - damage);
    }

    #[test]
    fn debris_debris_collision_applies_mutual_damage_before_bounce() {
        let mut state = init_deathmatch();
        state.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            Vec2::new(-4.0, 0.0),
            Vec2::new(10.0, 0.0),
            5.0,
            0.01,
            Color::DIM_GREY,
        ));
        state.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            Vec2::new(4.0, 0.0),
            Vec2::new(-10.0, 0.0),
            5.0,
            0.01,
            Color::DIM_GREY,
        ));
        let start_life = state.debris[0].life;

        let collisions = resolve_debris_collisions(&mut state);

        assert_eq!(collisions, vec![DebrisCollision { a: 0, b: 1 }]);
        assert_close(state.debris[0].life, start_life - 0.2);
        assert_close(state.debris[1].life, start_life - 0.2);
        assert_vec_close(state.debris[0].velocity, Vec2::new(-9.0, 0.0));
        assert_vec_close(state.debris[1].velocity, Vec2::new(9.0, 0.0));
        assert!(state.debris[0].position.x < -4.0);
        assert!(state.debris[1].position.x > 4.0);
    }

    #[test]
    fn surface_spaceport_geometry_uses_pad_bound_and_wrapper_rotation() {
        let mut planet = test_planet(Vec2::new(100.0, 200.0), 50.0);
        let points = spaceport_points(&planet);
        let bounds = spaceport_physics(0, &planet).bounds;
        let center = spaceport_center(&planet);

        planet.wrapper_angle = core::f32::consts::FRAC_PI_2;
        let rotated_bounds = spaceport_physics(0, &planet).bounds;
        let rotated_center = spaceport_center(&planet);

        assert_eq!(points.len(), 4);
        assert_vec_close(center, bounds.center);
        assert_vec_close(rotated_center, rotated_bounds.center);
        assert!(bounds.radius > 0.0);
        assert_close(
            bounds.center.distance_to(planet.position),
            rotated_bounds.center.distance_to(planet.position),
        );
        assert_ne!(bounds.center, rotated_bounds.center);
    }

    #[test]
    fn tiny_planet_docking_anchor_tracks_the_rotating_surface_pad() {
        let mut planet = test_planet(Vec2::new(100.0, 200.0), MIN_PLANET_RADIUS);
        let anchor = spaceport_docking_anchor(&planet);
        let local_anchor = anchor - planet.position;
        let expected_radius = planet.radius + SPACEPORT_LANDING_CLEARANCE;

        assert_close(local_anchor.length(), expected_radius);

        planet.wrapper_angle = core::f32::consts::FRAC_PI_2;
        assert_vec_close(
            spaceport_docking_anchor(&planet),
            planet.position + local_anchor.rotate_radians(planet.wrapper_angle),
        );
    }

    #[test]
    fn spaceport_berth_is_outside_the_visible_planet_surface() {
        for radius in [MIN_PLANET_RADIUS, MAX_PLANET_RADIUS] {
            let planet = test_planet(Vec2::new(420.0, 450.0), radius);
            let berth_radius = spaceport_docking_anchor(&planet).distance_to(planet.position);

            assert!(
                berth_radius > radius,
                "radius {radius}: berth radius {berth_radius} must be outside the visible surface"
            );
        }
    }

    #[test]
    fn surface_berth_keeps_the_complete_ship_hull_clear_at_release() {
        for radius in [MIN_PLANET_RADIUS, MAX_PLANET_RADIUS] {
            for wrapper_angle in [
                0.0,
                core::f32::consts::FRAC_PI_2,
                core::f32::consts::PI,
                core::f32::consts::PI * 1.5,
            ] {
                let mut planet = test_planet(Vec2::new(420.0, 450.0), radius);
                planet.wrapper_angle = wrapper_angle;
                let berth = spaceport_docking_anchor(&planet);

                for rotation in [
                    0.0,
                    core::f32::consts::FRAC_PI_2,
                    core::f32::consts::PI,
                    core::f32::consts::PI * 1.5,
                ] {
                    let mut ship =
                        ShipState::new_with_default_life(0, berth, Color::WHITE, 1.0 / 60.0);
                    ship.rotation_radians = rotation;

                    let closest_hull_point = ship_triangles(&ship)
                        .into_iter()
                        .flatten()
                        .map(|point| point.distance_to(planet.position))
                        .fold(f32::INFINITY, f32::min);

                    assert!(
                        closest_hull_point > radius * BODY_BOUNDS_RADIUS_SCALE,
                        "radius {radius}, wrapper {wrapper_angle}, ship {rotation}: hull distance \
                         {closest_hull_point} must clear the collision surface"
                    );
                }
            }
        }
    }

    #[test]
    fn body_collision_response_pushes_to_surface_and_reflects_velocity() {
        let mut ship =
            ShipState::new_with_default_life(0, Vec2::new(10.0, 0.0), Color::WHITE, 1.0 / 60.0);
        ship.velocity = Vec2::new(-20.0, 0.0);

        resolve_ship_body_collision(&mut ship, Vec2::ZERO, 10.0, 5.0);

        assert_eq!(ship.position, Vec2::new(15.0, 0.0));
        assert_eq!(ship.velocity, Vec2::new(10.0, 0.0));
    }

    #[test]
    fn body_collision_response_preserves_separating_velocity() {
        let mut state = init_deathmatch_no_asteroids();
        state.sun = None;
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        let normal = Vec2::new(-1.0, 0.0);
        let ship_radius = ship_low_bounds(&ship_triangles(&state.ships[0])).radius;
        state.ships[0].position = state.planets[0].position + normal * (50.0 + ship_radius - 1.0);
        state.ships[0].velocity = normal * 20.0;

        assert_eq!(
            detect_body_collisions(&state),
            vec![BodyCollision {
                ship: 0,
                body: BodyId::Planet(0),
            }]
        );

        let events = resolve_body_collisions(&mut state);

        assert!(events.spaceport_contacts.is_empty());
        assert!(
            state.ships[0].velocity.dot(normal) > 0.0,
            "outward velocity should not be reflected back into the planet: {:?}",
            state.ships[0].velocity
        );
    }

    #[test]
    fn normal_thrust_moves_ship_outward_from_a_shallow_body_overlap() {
        let mut state = init_deathmatch_no_asteroids();
        state.sun = None;
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        let normal = Vec2::new(-1.0, 0.0);
        let ship_radius = ship_low_bounds(&ship_triangles(&state.ships[0])).radius;
        state.ships[0].position = state.planets[0].position + normal * (50.0 + ship_radius - 1.0);
        state.ships[0].velocity = Vec2::ZERO;
        state.ships[0].rotation_radians = core::f32::consts::FRAC_PI_2;
        state.ships[0].direction = normal;
        let start_position = state.ships[0].position;

        for _ in 0..4 {
            step(&mut state, &[SpacewarsAction::set_thrust(0, 1.0)]);
        }

        assert!((state.ships[0].position - start_position).dot(normal) > 0.0);
        assert!(
            state.ships[0].velocity.dot(normal) > 0.0,
            "normal thrust should carry the ship away from the planet: {:?}",
            state.ships[0].velocity
        );
    }

    #[test]
    fn ship_fully_inside_solid_planet_generates_rapier_contact() {
        let mut state = init_deathmatch_no_asteroids();
        state.sun = None;
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        state.planets[0].mass = 0.0;
        state.ships[0].position = state.planets[0].position - SHIP_PIVOT;
        state.ships[0].velocity = Vec2::new(-10.0, 0.0);

        step(&mut state, &[]);

        assert_eq!(
            state.body_collisions,
            vec![BodyCollision {
                ship: 0,
                body: BodyId::Planet(0),
            }]
        );
        assert!(
            state.ships[0]
                .position
                .distance_to(state.planets[0].position)
                > SHIP_PIVOT.length()
        );
    }

    #[test]
    fn body_collision_damage_uses_post_bounce_velocity_once() {
        let mut ship =
            ShipState::new_with_default_life(0, Vec2::new(10.0, 0.0), Color::WHITE, 1.0 / 60.0);
        ship.velocity = Vec2::new(-20.0, 0.0);

        resolve_ship_body_collision(&mut ship, Vec2::ZERO, 10.0, 5.0);
        let damage = apply_body_collision_damage(&mut ship);

        assert_close(damage, 0.1);
        assert_close(ship.life, 99.9);
        assert!(!ship.dead);
    }

    #[test]
    fn body_collision_damage_marks_ship_dead_when_life_reaches_zero() {
        let mut ship =
            ShipState::new_with_default_life(0, Vec2::new(10.0, 0.0), Color::WHITE, 1.0 / 60.0);
        ship.life = 0.05;
        ship.velocity = Vec2::new(10.0, 0.0);

        apply_body_collision_damage(&mut ship);

        assert!(ship.life <= 0.0);
        assert!(ship.dead);
    }

    #[test]
    fn spaceport_contact_damps_and_pulls_without_body_bounce() {
        let mut state = init_deathmatch();
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        let spaceport = spaceport_physics(0, &state.planets[0]);
        let start_position = spaceport.bounds.center - Vec2::X;
        let offset = spaceport_docking_anchor(&state.planets[0]) - start_position;
        let start_life = state.ships[0].life;
        state.ships[0].position = start_position;
        state.ships[0].velocity = Vec2::ZERO;

        step(&mut state, &[]);

        assert_eq!(
            state.body_collisions,
            vec![BodyCollision {
                ship: 0,
                body: BodyId::Planet(0),
            }]
        );
        assert_eq!(
            state.spaceport_contacts,
            vec![SpaceportContact {
                ship: 0,
                planet: 0,
                phase: SpaceportContactPhase::Touchdown,
            }]
        );
        assert_eq!(state.ships[0].position, start_position);
        assert_vec_close(
            state.ships[0].velocity,
            offset * (SPACEPORT_PULL_SCALE / SHIP_MASS),
        );
        assert_eq!(state.ships[0].life, start_life);
        assert_eq!(spaceport_status(&state, 0), SpaceportStatus::Empty);
    }

    #[test]
    fn spaceport_contact_damps_velocity_in_the_moving_port_frame() {
        let mut ship =
            ShipState::new_with_default_life(0, Vec2::new(10.0, 20.0), Color::WHITE, 1.0 / 60.0);
        let spaceport_center = Vec2::new(13.0, 16.0);
        let spaceport_velocity = Vec2::new(70.0, -25.0);
        let relative_velocity = Vec2::new(20.0, -10.0);
        ship.velocity = spaceport_velocity + relative_velocity;
        let offset = spaceport_center - ship.position;

        resolve_spaceport_contact(&mut ship, spaceport_center, spaceport_velocity);

        assert_vec_close(
            ship.velocity,
            spaceport_velocity
                + relative_velocity * SPACEPORT_DAMPING
                + offset * (SPACEPORT_PULL_SCALE / SHIP_MASS),
        );
    }

    #[test]
    fn surface_spaceport_transitions_from_touchdown_to_landed_hold() {
        let mut state = init_deathmatch_no_asteroids();
        state.sun = None;
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        state.ships[0].position = spaceport_docking_anchor(&state.planets[0]);
        state.ships[0].velocity = Vec2::ZERO;
        state.ships[0].brake = 1.0;
        state.ships[1].position = Vec2::new(900.0, 900.0);

        step(&mut state, &[]);

        assert_eq!(
            state.spaceport_contacts,
            vec![SpaceportContact {
                ship: 0,
                planet: 0,
                phase: SpaceportContactPhase::Touchdown,
            }]
        );
        assert_eq!(state.planets[0].capturing_player_id, None);
        assert_eq!(state.planets[0].previous_docked_ship, None);

        step(&mut state, &[]);

        assert_eq!(
            state.spaceport_contacts,
            vec![SpaceportContact {
                ship: 0,
                planet: 0,
                phase: SpaceportContactPhase::Landed,
            }]
        );
        assert_eq!(state.planets[0].capturing_player_id, None);

        step(&mut state, &[]);

        assert_eq!(state.planets[0].capturing_player_id, Some(0));
        assert_eq!(state.planets[0].previous_docked_ship, Some(0));

        let anchor = spaceport_docking_anchor(&state.planets[0]);
        let landed_life = state.ships[0].life;
        let mut body_impact_count = 0;
        step(&mut state, &[SpacewarsAction::set_brake(0, 0.0)]);
        for _ in 0..300 {
            step(&mut state, &[]);
            body_impact_count += state
                .body_impacts
                .iter()
                .filter(|impact| impact.ship == 0)
                .count();
        }

        assert!(state.spaceport_contacts.iter().any(|contact| {
            contact.ship == 0 && contact.phase == SpaceportContactPhase::Landed
        }));
        assert!(state.ships[0].position.distance_to(anchor) < 0.05);
        assert_eq!(body_impact_count, 0);
        assert_close(state.ships[0].life, landed_life);
    }

    #[test]
    fn gentle_surface_contact_does_not_repeatedly_drain_ship_health() {
        let mut state = init_deathmatch_no_asteroids();
        state.sun = None;
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        state.planets[0].mass = body_mass(state.planets[0].radius);
        // Keep the port on the opposite hemisphere so this exercises the
        // ordinary continuous surface rather than the docking sensor.
        state.planets[0].wrapper_angle = core::f32::consts::PI;
        // Reconcile the replacement planet before introducing contact so its
        // initial kinematic relocation cannot masquerade as an impact.
        state.ships[0].position = Vec2::new(800.0, 200.0);
        step(&mut state, &[]);
        step(&mut state, &[]);
        state.ships[0].velocity = Vec2::ZERO;
        state.ships[0].rotation_radians = 0.0;
        state.ships[0].direction = direction_from_rotation(0.0);

        let surface_x =
            state.planets[0].position.x + state.planets[0].radius * BODY_BOUNDS_RADIUS_SCALE;
        let closest_hull_x = ship_triangles(&state.ships[0])
            .into_iter()
            .flatten()
            .map(|point| point.x)
            .fold(f32::INFINITY, f32::min);
        state.ships[0].position.x += surface_x + 0.01 - closest_hull_x;
        state.ships[0].position.y = state.planets[0].position.y;
        let starting_life = state.ships[0].life;
        let mut contact_ticks = 0;
        let mut impact_count = 0;
        let mut damaging_impact_count = 0;
        let mut maximum_impact_speed = 0.0_f32;

        for _ in 0..600 {
            step(&mut state, &[]);
            contact_ticks += usize::from(
                state
                    .body_collisions
                    .iter()
                    .any(|contact| contact.ship == 0),
            );
            for impact in state.body_impacts.iter().filter(|impact| impact.ship == 0) {
                impact_count += 1;
                damaging_impact_count += usize::from(impact.damage > 0.0);
                maximum_impact_speed = maximum_impact_speed.max(impact.speed);
            }
        }

        assert!(
            contact_ticks > 300,
            "ship should remain supported by the surface"
        );
        assert_eq!(impact_count, 1);
        assert_eq!(damaging_impact_count, 0);
        assert!(maximum_impact_speed < MIN_DAMAGING_BODY_IMPACT_SPEED);
        assert_close(state.ships[0].life, starting_life);
    }

    #[test]
    fn high_speed_surface_impact_still_damages_the_ship() {
        let mut state = init_deathmatch_no_asteroids();
        state.sun = None;
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        state.planets[0].mass = 0.0;
        state.planets[0].wrapper_angle = core::f32::consts::PI;
        state.ships[0].position = Vec2::new(800.0, 450.0);
        state.ships[1].position = Vec2::new(900.0, 900.0);
        step(&mut state, &[]);
        step(&mut state, &[]);

        let surface_x =
            state.planets[0].position.x + state.planets[0].radius * BODY_BOUNDS_RADIUS_SCALE;
        let closest_hull_x = ship_triangles(&state.ships[0])
            .into_iter()
            .flatten()
            .map(|point| point.x)
            .fold(f32::INFINITY, f32::min);
        state.ships[0].position.x += surface_x + 80.0 - closest_hull_x;
        state.ships[0].position.y = state.planets[0].position.y;
        state.ships[0].velocity = Vec2::new(-100.0, 0.0);
        state.ships[0].rotation_radians = 0.0;
        state.ships[0].direction = direction_from_rotation(0.0);
        let starting_life = state.ships[0].life;
        let mut impact = None;

        for _ in 0..180 {
            step(&mut state, &[]);
            impact = state
                .body_impacts
                .iter()
                .find(|impact| impact.ship == 0 && impact.body == BodyId::Planet(0))
                .copied();
            if impact.is_some() {
                break;
            }
        }

        let impact = impact.expect("ship should reach the planet surface");
        assert!(impact.speed >= MIN_DAMAGING_BODY_IMPACT_SPEED);
        assert!(impact.damage > 0.0);
        assert!(state.ships[0].life < starting_life);
    }

    #[test]
    fn thrust_releases_surface_hold_with_full_hull_clear_of_planet() {
        let mut state = init_deathmatch_no_asteroids();
        state.sun = None;
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), MIN_PLANET_RADIUS)];
        let outward = Vec2::from_radians(state.planets[0].wrapper_angle);
        state.ships[0].position = spaceport_docking_anchor(&state.planets[0]);
        state.ships[0].velocity = Vec2::ZERO;
        state.ships[0].rotation_radians = rotation_for_direction(outward);
        state.ships[0].direction = outward;
        state.ships[0].brake = 1.0;
        state.ships[1].position = Vec2::new(900.0, 900.0);

        step(&mut state, &[]);
        step(&mut state, &[]);
        assert!(state.spaceport_contacts.iter().any(|contact| {
            contact.ship == 0 && contact.phase == SpaceportContactPhase::Landed
        }));
        let life_before_launch = state.ships[0].life;

        step(
            &mut state,
            &[
                SpacewarsAction::set_brake(0, 0.0),
                SpacewarsAction::set_thrust(0, 1.0),
            ],
        );

        assert!(state.spaceport_contacts.iter().all(|contact| {
            contact.ship != 0 || contact.phase == SpaceportContactPhase::Touchdown
        }));
        assert_close(state.ships[0].life, life_before_launch);
        assert!(
            ship_triangles(&state.ships[0])
                .into_iter()
                .flatten()
                .all(|point| point.distance_to(state.planets[0].position)
                    > state.planets[0].radius * BODY_BOUNDS_RADIUS_SCALE)
        );
    }

    #[test]
    fn unowned_surface_spaceport_does_not_accept_escape_pod() {
        let mut state = init_deathmatch_no_asteroids();
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        let spaceport = spaceport_physics(0, &state.planets[0]);
        let start_position = spaceport.bounds.center - Vec2::X;
        state.ships[0].change_to_escape_pod();
        state.ships[0].position = start_position;
        state.ships[0].velocity = Vec2::ZERO;

        let events = resolve_body_collisions(&mut state);

        assert!(events.body_collisions.is_empty());
        assert!(events.spaceport_contacts.is_empty());
        assert!(
            state.ships[0]
                .position
                .distance_to(state.planets[0].position)
                > 50.0
        );
    }

    #[test]
    fn owned_spaceport_accepts_escape_pod_for_rebuild() {
        let mut state = init_deathmatch_no_asteroids();
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        state.planets[0].owner_id = Some(0);
        let spaceport = spaceport_physics(0, &state.planets[0]);
        let start_position = spaceport.bounds.center - Vec2::X;
        state.ships[0].change_to_escape_pod();
        state.ships[0].position = start_position;
        state.ships[0].velocity = Vec2::ZERO;

        let events = resolve_body_collisions(&mut state);

        assert_eq!(
            events.spaceport_contacts,
            vec![SpaceportContact {
                ship: 0,
                planet: 0,
                phase: SpaceportContactPhase::Touchdown,
            }]
        );
        assert_eq!(state.ships[0].position, start_position);
    }

    #[test]
    fn contested_spaceport_is_contact_order_independent_and_pauses_services() {
        let mut forward = init_deathmatch_no_asteroids();
        forward.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        forward.planets[0].owner_id = Some(0);
        forward.planets[0].capturing_player_id = Some(1);
        forward.planets[0].taking_ownership_time = 2.0;
        forward.planets[0].building_new_ship_time = 3.0;
        forward.ships[0].life = 10.0;
        land_ships_on_planet(&mut forward, &[0, 1], 0);
        let mut reverse = forward.clone();
        land_ships_on_planet(&mut reverse, &[1, 0], 0);

        update_spaceports(&mut forward, 0.1);
        update_spaceports(&mut reverse, 0.1);

        assert_eq!(forward.planets, reverse.planets);
        assert_eq!(forward.ships, reverse.ships);
        assert_eq!(spaceport_status(&forward, 0), SpaceportStatus::Contested);
        assert_eq!(forward.planets[0].previous_docked_ship, None);
        assert_close(forward.planets[0].dock_contest_time, 0.1);
        assert_close(forward.planets[0].taking_ownership_time, 1.95);
        assert_close(forward.planets[0].building_new_ship_time, 3.0);
        assert_close(forward.ships[0].life, 10.0);
    }

    #[test]
    fn contested_spaceport_starts_both_ships_ejecting_without_teleporting() {
        let mut forward = init_deathmatch_no_asteroids();
        forward.sun = None;
        forward.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        forward.planets[0].owner_id = Some(0);
        forward.planets[0].capturing_player_id = Some(1);
        forward.planets[0].taking_ownership_time = 2.0;
        let port_center = spaceport_docking_anchor(&forward.planets[0]);
        for ship in &mut forward.ships {
            ship.position = port_center;
            ship.velocity = Vec2::ZERO;
        }
        land_ships_on_planet(&mut forward, &[0, 1], 0);
        let mut reverse = forward.clone();
        land_ships_on_planet(&mut reverse, &[1, 0], 0);
        let starting_life = forward
            .ships
            .iter()
            .map(|ship| ship.life)
            .collect::<Vec<_>>();
        let starting_positions: Vec<_> = forward.ships.iter().map(|ship| ship.position).collect();

        update_spaceports(&mut forward, SPACEPORT_CONTEST_EJECT_DELAY_SECS);
        update_spaceports(&mut reverse, SPACEPORT_CONTEST_EJECT_DELAY_SECS);

        assert_eq!(forward.planets, reverse.planets);
        assert_eq!(forward.ships, reverse.ships);
        assert_eq!(forward.planets[0].previous_docked_ship, None);
        assert_eq!(forward.planets[0].dock_contest_time, 0.0);
        assert_close(forward.planets[0].taking_ownership_time, 1.875);

        let planet = forward.planets[0];
        let outward = (port_center - planet.position).normalized();
        let tangent = outward.rotate_radians(core::f32::consts::FRAC_PI_2);
        for (ship_index, ship) in forward.ships.iter().enumerate() {
            let bounds = ship_low_bounds(&ship_triangles(ship));
            assert!(
                bounds.center.distance_to(planet.position)
                    < spaceport_launch_clearance_radius(&planet, bounds)
            );
            assert_eq!(ship.position, starting_positions[ship_index]);
            assert_close(ship.life, starting_life[ship_index]);
            assert_close(
                ship.spaceport_reentry_lockout,
                SPACEPORT_REENTRY_LOCKOUT_SECS,
            );
            assert_close(ship.velocity.dot(outward), SPACEPORT_EJECT_SPEED);
            assert_eq!(
                ship.spaceport_ejection.map(|ejection| ejection.planet),
                Some(0)
            );
        }
        assert!(forward.ships[0].velocity.dot(tangent) < 0.0);
        assert!(forward.ships[1].velocity.dot(tangent) > 0.0);
    }

    #[test]
    fn spaceport_ejection_normalizes_ship_and_pod_outward_speed() {
        let mut state = init_deathmatch_no_asteroids();
        state.sun = None;
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        state.planets[0].owner_id = Some(0);
        refresh_player_planet_counts(&mut state);
        state.ships[0].change_to_escape_pod();
        let port_center = spaceport_docking_anchor(&state.planets[0]);
        let outward = (port_center - state.planets[0].position).normalized();
        let starting_positions = [port_center, port_center];
        for (ship, position) in state.ships.iter_mut().zip(starting_positions) {
            ship.position = position;
            ship.velocity = -outward * SPACEPORT_EJECT_MAX_SPEED;
        }

        eject_ships_from_spaceport(&mut state, 0, &[0, 1]);

        for (ship, starting_position) in state.ships.iter().zip(starting_positions) {
            assert_eq!(ship.position, starting_position);
            assert_close(ship.velocity.dot(outward), SPACEPORT_EJECT_SPEED);
            assert_close(
                ship.spaceport_ejection
                    .expect("ship should be ejecting")
                    .target_outward_speed,
                SPACEPORT_EJECT_SPEED,
            );
        }
    }

    #[test]
    fn escape_pod_clears_spaceport_without_velocity_damping() {
        let mut state = init_deathmatch_no_asteroids();
        state.sun = None;
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        state.planets[0].owner_id = Some(0);
        refresh_player_planet_counts(&mut state);
        state.ships[0].change_to_escape_pod();
        let port_center = spaceport_docking_anchor(&state.planets[0]);
        state.ships[0].position = port_center;
        state.ships[0].velocity = Vec2::ZERO;
        state.ships[1].position = port_center;
        land_ships_on_planet(&mut state, &[0, 1], 0);

        update_spaceports(&mut state, 1.0 / 60.0);

        assert!(state.ships[0].spaceport_ejection.is_some());
        assert_eq!(state.ships[0].position, port_center);
        let mut ejection_steps = 0;
        while state.ships[0].spaceport_ejection.is_some() && ejection_steps < 60 {
            step(&mut state, &[]);
            ejection_steps += 1;
        }

        assert!(
            ejection_steps < (SPACEPORT_EJECT_TIMEOUT_SECS * 60.0) as usize,
            "pod should clear under the normalized launch velocity"
        );
        let pod = &state.ships[0];
        let bounds = ship_low_bounds(&ship_triangles(pod));
        assert!(
            bounds.center.distance_to(state.planets[0].position)
                >= spaceport_launch_clearance_radius(&state.planets[0], bounds)
        );
        assert_close(
            pod.velocity
                .dot((port_center - state.planets[0].position).normalized()),
            SPACEPORT_EJECT_SPEED,
        );
    }

    #[test]
    fn spaceport_ejection_timeout_only_corrects_remaining_clearance() {
        let mut state = init_deathmatch_no_asteroids();
        state.sun = None;
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        let port_center = spaceport_docking_anchor(&state.planets[0]);
        let outward = (port_center - state.planets[0].position).normalized();
        let tangent = outward.rotate_radians(core::f32::consts::FRAC_PI_2);
        state.ships[0].position = port_center + tangent * 7.0;

        eject_ships_from_spaceport(&mut state, 0, &[0]);
        let start_bounds = ship_low_bounds(&ship_triangles(&state.ships[0]));
        let start_tangential_offset =
            (start_bounds.center - state.planets[0].position).dot(tangent);
        finish_spaceport_ejections(&mut state, SPACEPORT_EJECT_TIMEOUT_SECS);

        let ship = &state.ships[0];
        let bounds = ship_low_bounds(&ship_triangles(ship));
        assert_eq!(ship.spaceport_ejection, None);
        assert!(
            bounds.center.distance_to(state.planets[0].position)
                >= spaceport_launch_clearance_radius(&state.planets[0], bounds)
        );
        assert_close(
            (bounds.center - state.planets[0].position).dot(tangent),
            start_tangential_offset,
        );
        assert_close(
            ship.spaceport_reentry_lockout,
            SPACEPORT_REENTRY_LOCKOUT_SECS,
        );
    }

    #[test]
    fn contested_spaceport_ejects_after_grace_period_in_full_steps() {
        let mut state = init_deathmatch_no_asteroids();
        state.sun = None;
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        state.planets[0].owner_id = Some(0);
        let port_center = spaceport_docking_anchor(&state.planets[0]);
        let outward = (port_center - state.planets[0].position).normalized();
        let tangent = outward.rotate_radians(core::f32::consts::FRAC_PI_2);
        for (index, ship) in state.ships.iter_mut().enumerate() {
            let side = if index == 0 { -1.0 } else { 1.0 };
            ship.position = port_center + tangent * (side * 8.0);
            ship.velocity = Vec2::ZERO;
            ship.brake = 1.0;
        }
        land_ships_on_planet(&mut state, &[0, 1], 0);

        let starting_life: Vec<_> = state.ships.iter().map(|ship| ship.life).collect();
        let mut saw_ejection = false;
        let mut ejection_steps = 0;
        for _ in 0..60 {
            step(&mut state, &[]);
            if state
                .ships
                .iter()
                .any(|ship| ship.spaceport_ejection.is_some())
            {
                saw_ejection = true;
                ejection_steps += 1;
            } else if saw_ejection {
                break;
            }
        }

        assert!(saw_ejection);
        assert!(
            ejection_steps < (SPACEPORT_EJECT_TIMEOUT_SECS * 60.0) as usize,
            "normal ejection should clear without the timeout fallback"
        );
        assert!(state.spaceport_contacts.is_empty());
        for (ship_index, ship) in state.ships.iter().enumerate() {
            let bounds = ship_low_bounds(&ship_triangles(ship));
            assert!(
                bounds.center.distance_to(state.planets[0].position)
                    >= spaceport_launch_clearance_radius(&state.planets[0], bounds)
            );
            assert_eq!(ship.spaceport_ejection, None);
            assert!(ship.spaceport_reentry_lockout > 0.0);
            assert_close(ship.life, starting_life[ship_index]);
        }
    }

    #[test]
    fn firing_laser_while_docked_queues_beam_until_ejection_finishes() {
        let mut state = init_deathmatch_no_asteroids();
        state.sun = None;
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        let port_center = spaceport_docking_anchor(&state.planets[0]);
        let outward = (port_center - state.planets[0].position).normalized();
        state.ships[0].position = port_center;
        state.ships[0].velocity = Vec2::ZERO;
        state.ships[0].rotation_radians = rotation_for_direction(outward);
        state.ships[0].direction = outward;
        state.ships[1].position = Vec2::new(900.0, 900.0);
        land_ship_on_planet(&mut state, 0, 0);

        step(&mut state, &[SpacewarsAction::set_laser(0, true)]);

        assert!(state.ships[0].spaceport_ejection.is_some());
        assert_eq!(state.ships[0].laser_beam, None);
        step(&mut state, &[SpacewarsAction::set_laser(0, false)]);
        step_until_spaceport_ejection_finishes(&mut state, 0);

        let beam = state.ships[0]
            .laser_beam
            .expect("released ship should fire its laser");
        assert!(beam.head.distance_to(state.planets[0].position) > state.planets[0].radius);
        assert!(
            state
                .laser_hits
                .iter()
                .all(|hit| hit.target != LaserTarget::Body(BodyId::Planet(0)))
        );
        assert!(state.ships[0].spaceport_reentry_lockout > 0.0);
        assert!(state.spaceport_contacts.is_empty());
    }

    #[test]
    fn firing_cannon_while_docked_queues_shell_until_ejection_finishes() {
        let mut state = init_deathmatch_no_asteroids();
        state.sun = None;
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        let port_center = spaceport_docking_anchor(&state.planets[0]);
        let outward = (port_center - state.planets[0].position).normalized();
        state.ships[0].position = port_center;
        state.ships[0].velocity = Vec2::ZERO;
        state.ships[0].rotation_radians = rotation_for_direction(outward);
        state.ships[0].direction = outward;
        state.ships[1].position = Vec2::new(900.0, 900.0);
        land_ship_on_planet(&mut state, 0, 0);

        step(&mut state, &[SpacewarsAction::set_cannon(0, true)]);

        assert!(state.ships[0].spaceport_ejection.is_some());
        assert!(
            state
                .debris
                .iter()
                .all(|debris| debris.kind != DebrisKind::Shell)
        );
        step(&mut state, &[SpacewarsAction::set_cannon(0, false)]);
        step_until_spaceport_ejection_finishes(&mut state, 0);

        let shell = state
            .debris
            .iter()
            .find(|debris| debris.kind == DebrisKind::Shell)
            .expect("released ship should retain its cannon shell");
        assert!(shell.position.distance_to(state.planets[0].position) > state.planets[0].radius);
        assert!(
            state
                .debris_body_collisions
                .iter()
                .all(|contact| contact.body != BodyId::Planet(0))
        );
        assert!(state.ships[0].spaceport_reentry_lockout > 0.0);
        assert!(state.spaceport_contacts.is_empty());
    }

    #[test]
    fn owner_pod_does_not_block_hostile_capture_and_does_not_rebuild() {
        let mut state = init_deathmatch_no_asteroids();
        state.sun = None;
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        state.planets[0].owner_id = Some(0);
        state.planets[0].capturing_player_id = Some(1);
        state.planets[0].previous_docked_ship = Some(1);
        state.planets[0].taking_ownership_time = 1.0;
        state.planets[0].building_new_ship_time = 2.0;
        state.ships[0].change_to_escape_pod();
        let port_center = spaceport_docking_anchor(&state.planets[0]);
        state.ships[0].position = port_center;
        state.ships[1].position = port_center;
        land_ships_on_planet(&mut state, &[0, 1], 0);

        update_spaceports(&mut state, 1.0);

        assert_eq!(state.planets[0].owner_id, Some(0));
        assert_close(state.planets[0].taking_ownership_time, 2.0);
        assert_close(state.planets[0].building_new_ship_time, 2.0);
        assert_eq!(state.ships[0].form, ShipForm::EscapePod);
        assert_close(
            state.ships[0].spaceport_reentry_lockout,
            SPACEPORT_REENTRY_LOCKOUT_SECS,
        );
        assert_eq!(state.ships[1].spaceport_reentry_lockout, 0.0);
        assert_eq!(spaceport_status(&state, 0), SpaceportStatus::Active(1));
    }

    #[test]
    fn interrupted_capture_progress_decays_and_eventually_clears() {
        let mut state = init_deathmatch_no_asteroids();
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        state.planets[0].capturing_player_id = Some(1);
        state.planets[0].taking_ownership_time = 2.0;

        update_spaceports(&mut state, 1.0);

        assert_close(state.planets[0].taking_ownership_time, 1.5);
        assert_eq!(state.planets[0].capturing_player_id, Some(1));

        update_spaceports(&mut state, 3.0);

        assert_eq!(state.planets[0].taking_ownership_time, 0.0);
        assert_eq!(state.planets[0].capturing_player_id, None);
    }

    #[test]
    fn landed_ship_captures_planet_after_original_hold_time() {
        let mut state = init_deathmatch_no_asteroids();
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];

        for _ in 0..4 {
            land_ship_on_planet(&mut state, 0, 0);
            update_spaceports(&mut state, 1.0);
        }

        assert_eq!(state.planets[0].owner_id, None);
        assert_eq!(state.players[0].planet_count, 0);

        land_ship_on_planet(&mut state, 0, 0);
        update_spaceports(&mut state, 1.0);

        assert_eq!(state.planets[0].owner_id, Some(0));
        assert_eq!(state.players[0].planet_count, 1);
        assert_eq!(state.players[1].planet_count, 0);
        assert_eq!(state.planets[0].taking_ownership_time, 0.0);
    }

    #[test]
    fn owned_spaceport_heals_landed_ship_after_continuous_contact() {
        let mut state = init_deathmatch_no_asteroids();
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        state.planets[0].owner_id = Some(0);
        state.ships[0].life = 10.0;

        land_ship_on_planet(&mut state, 0, 0);
        update_spaceports(&mut state, 1.0);
        assert_eq!(state.ships[0].life, 10.0);

        land_ship_on_planet(&mut state, 0, 0);
        update_spaceports(&mut state, 1.0);

        assert_close(state.ships[0].life, 13.0);
    }

    #[test]
    fn owned_spaceport_rebuilds_escape_pod_after_original_timer() {
        let mut state = init_deathmatch_no_asteroids();
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        state.planets[0].owner_id = Some(0);
        refresh_player_planet_counts(&mut state);
        state.ships[0].change_to_escape_pod();
        let dt = 1.0 / 60.0;

        for _ in 0..480 {
            land_ship_on_planet(&mut state, 0, 0);
            update_spaceports(&mut state, dt);
        }

        assert_eq!(state.ships[0].form, ShipForm::EscapePod);
        assert!(state.ships[0].life > 0.0);
        assert!(state.ships[0].life < state.ships[0].life_max);

        land_ship_on_planet(&mut state, 0, 0);
        update_spaceports(&mut state, dt);

        assert_eq!(state.ships[0].form, ShipForm::Ship);
        assert_eq!(state.ships[0].life, state.ships[0].life_max);
        assert!(!state.ships[0].dead);
        assert!(!state.ships[0].fragmented);
        assert!(!state.players[0].eliminated);
        assert_eq!(state.winner, None);
        assert_eq!(state.planets[0].building_new_ship_time, 0.0);
    }

    #[test]
    fn escape_pod_cannot_capture_unowned_planet() {
        let mut state = init_deathmatch_no_asteroids();
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        state.ships[0].change_to_escape_pod();
        let dt = 1.0 / 60.0;

        for _ in 0..360 {
            land_ship_on_planet(&mut state, 0, 0);
            update_spaceports(&mut state, dt);
        }

        assert_eq!(state.planets[0].owner_id, None);
        assert_eq!(state.planets[0].taking_ownership_time, 0.0);
        assert_eq!(state.players[0].planet_count, 0);
    }

    #[test]
    fn owned_spaceport_renders_with_player_color() {
        let mut state = init_deathmatch_no_asteroids();
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        state.planets[0].owner_id = Some(0);
        let expected = render_color(state.players[0].color);
        let actual = spaceport_color(&state, 0, &state.planets[0]);

        assert_close(actual.r, expected.r);
        assert_close(actual.g, expected.g);
        assert_close(actual.b, expected.b);
        assert_close(actual.a, 0.82);
    }

    #[test]
    fn owned_planet_renders_original_flags_and_overview_halo() {
        let mut state = init_deathmatch_no_asteroids();
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        state.planets[0].owner_id = Some(0);
        let expected_color = render_color(state.players[0].color);
        let flag_count = (state.planets[0].radius / FLAG_RADIUS_DIVISOR).floor() as usize;

        let player_frame = SpacewarsScenario::render_frame(&state);
        let player_layer = player_frame
            .layers
            .iter()
            .find(|layer| layer.z == PLANET_OWNERSHIP_LAYER)
            .expect("owned planet should render an ownership layer");

        assert_eq!(player_layer.primitives.len(), 1 + flag_count * 2);
        let RenderPrimitive::Circle(center) = &player_layer.primitives[0] else {
            panic!("first ownership primitive should be the flag center");
        };
        assert_eq!(center.radius, FLAG_CENTER_RADIUS);
        assert_eq!(center.fill, Some(Fill::new(expected_color)));
        assert!(center.stroke.is_none());

        let overview = render_overview_state(&state, 0, 1.0);
        let overview_layer = overview
            .layers
            .iter()
            .find(|layer| layer.z == PLANET_OWNERSHIP_LAYER)
            .expect("owned planet overview should render ownership");

        assert_eq!(overview_layer.primitives.len(), 2 + flag_count * 2);
        let RenderPrimitive::Circle(halo) = &overview_layer.primitives[0] else {
            panic!("first overview ownership primitive should be the halo");
        };
        assert!(halo.fill.is_none());
        assert_eq!(
            halo.stroke,
            Some(Stroke::new(
                with_alpha(expected_color, 0.95),
                OVERVIEW_OWNERSHIP_STROKE_WIDTH
            ))
        );
    }

    #[test]
    fn capturing_planet_fades_challenger_flags_without_owned_halo() {
        let mut state = init_deathmatch_no_asteroids();
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        state.planets[0].capturing_player_id = Some(0);
        state.planets[0].taking_ownership_time = PLANET_CAPTURE_SECS * 0.5;
        let expected_color = with_intensity(render_color(state.players[0].color), 0.5);

        let overview = render_overview_state(&state, 0, 1.0);
        let ownership_layer = overview
            .layers
            .iter()
            .find(|layer| layer.z == PLANET_OWNERSHIP_LAYER)
            .expect("capturing planet should render flags");

        let circles = ownership_layer
            .primitives
            .iter()
            .filter_map(|primitive| match primitive {
                RenderPrimitive::Circle(circle) => Some(circle),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(circles.len(), 1, "unowned planet should not have a halo");
        assert_eq!(circles[0].fill, Some(Fill::new(expected_color)));
        assert_close(circles[0].fill.unwrap().color.a, 0.5);
    }

    #[test]
    fn unowned_planet_does_not_render_ownership_primitives() {
        let mut state = init_deathmatch_no_asteroids();
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];

        let overview = render_overview_state(&state, 0, 1.0);

        assert!(
            overview
                .layers
                .iter()
                .all(|layer| layer.z != PLANET_OWNERSHIP_LAYER)
        );
    }

    #[test]
    fn capturing_spaceport_tints_toward_landing_player_color() {
        let mut state = init_deathmatch_no_asteroids();
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        state.planets[0].capturing_player_id = Some(0);
        state.planets[0].taking_ownership_time = PLANET_CAPTURE_SECS * 0.5;
        land_ship_on_planet(&mut state, 0, 0);
        let player_color = render_color(state.players[0].color);
        let expected = blend_color(
            RenderColor::rgba(1.0, 1.0, 1.0, 0.82),
            with_alpha(player_color, 0.82),
            0.5,
        );

        let actual = spaceport_color(&state, 0, &state.planets[0]);

        assert_close(actual.r, expected.r);
        assert_close(actual.g, expected.g);
        assert_close(actual.b, expected.b);
        assert_close(actual.a, expected.a);
    }

    #[test]
    fn rebuilding_pod_tints_owned_spaceport_by_rebuild_progress() {
        let mut state = init_deathmatch_no_asteroids();
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        state.planets[0].owner_id = Some(0);
        state.planets[0].building_new_ship_time = POD_REBUILD_SECS * 0.5;
        state.ships[0].change_to_escape_pod();
        land_ship_on_planet(&mut state, 0, 0);
        let player_color = render_color(state.players[0].color);
        let expected = blend_color(
            with_alpha(dim(player_color, 0.55), 0.82),
            with_alpha(player_color, 0.92),
            0.5,
        );

        let actual = spaceport_color(&state, 0, &state.planets[0]);

        assert_close(actual.r, expected.r);
        assert_close(actual.g, expected.g);
        assert_close(actual.b, expected.b);
        assert_close(actual.a, expected.a);
    }

    #[test]
    fn landed_spaceport_renders_feedback_outline() {
        let mut state = init_deathmatch_no_asteroids();
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        land_ship_on_planet(&mut state, 0, 0);
        let frame = SpacewarsScenario::render_frame(&state);
        let feedback_layer = frame
            .layers
            .iter()
            .find(|layer| layer.z == SPACEPORT_FEEDBACK_LAYER)
            .expect("landing feedback layer should be present");

        assert_eq!(feedback_layer.primitives.len(), 1);
        let RenderPrimitive::Polygon(polygon) = &feedback_layer.primitives[0] else {
            panic!("feedback primitive should be a polygon");
        };
        let stroke = polygon
            .stroke
            .expect("feedback polygon should render as an outline");

        assert!(polygon.fill.is_none());
        assert_close(stroke.color.r, state.players[0].color.r);
        assert_close(stroke.color.g, state.players[0].color.g);
        assert_close(stroke.color.b, state.players[0].color.b);
        assert_close(stroke.color.a, 0.95);
        assert_close(stroke.width, 1.25);
    }

    #[test]
    fn contested_spaceport_renders_pulsing_neutral_feedback() {
        let mut state = init_deathmatch_no_asteroids();
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        state.planets[0].owner_id = Some(0);
        land_ships_on_planet(&mut state, &[1, 0], 0);

        let frame = SpacewarsScenario::render_frame(&state);
        let feedback_layer = frame
            .layers
            .iter()
            .find(|layer| layer.z == SPACEPORT_FEEDBACK_LAYER)
            .expect("contested spaceport should render feedback");
        let RenderPrimitive::Polygon(polygon) = &feedback_layer.primitives[0] else {
            panic!("feedback primitive should be a polygon");
        };
        let stroke = polygon
            .stroke
            .expect("contested feedback should render an outline");
        let expected_color = blend_color(
            RenderColor::rgba(1.0, 0.48, 0.02, 0.95),
            RenderColor::rgba(1.0, 0.95, 0.7, 1.0),
            0.5,
        );

        assert_eq!(spaceport_status(&state, 0), SpaceportStatus::Contested);
        assert_eq!(stroke.color, expected_color);
        assert_close(stroke.width, 2.5);
    }

    #[test]
    fn ship_death_with_no_owned_planets_eliminates_player_and_declares_winner() {
        let mut state = init_deathmatch_no_asteroids();
        let life = state.ships[0].life;
        state.ships[0].translate_life(-life);

        step(&mut state, &[]);

        assert_eq!(state.ships[0].form, ShipForm::EscapePod);
        assert!(state.players[0].eliminated);
        assert!(!state.players[1].eliminated);
        assert_eq!(state.winner, Some(1));
    }

    #[test]
    fn ship_death_with_owned_planet_keeps_player_alive_as_pod() {
        let mut state = init_deathmatch_no_asteroids();
        state.planets = vec![test_planet(Vec2::new(100.0, 100.0), 50.0)];
        state.planets[0].owner_id = Some(0);
        refresh_player_planet_counts(&mut state);
        let life = state.ships[0].life;
        state.ships[0].translate_life(-life);

        step(&mut state, &[]);

        assert_eq!(state.ships[0].form, ShipForm::EscapePod);
        assert!(!state.players[0].eliminated);
        assert_eq!(state.winner, None);
    }

    #[test]
    fn game_over_freezes_step_and_ignores_actions() {
        let mut state = init_deathmatch_no_asteroids();
        state.winner = Some(1);
        let tick = state.tick;
        let position = state.ships[0].position;
        let velocity = state.ships[0].velocity;

        step(&mut state, &[SpacewarsAction::set_thrust(0, 1.0)]);

        assert_eq!(state.tick, tick);
        assert_eq!(state.ships[0].position, position);
        assert_eq!(state.ships[0].velocity, velocity);
    }

    #[test]
    fn step_applies_gravity_before_rapier_resolves_body_contact() {
        let mut state = init_deathmatch();
        let body_radius = 20.0;
        // Keep the ship crossing the surface: a collider fully contained by a
        // circle does not have an unambiguous outward contact normal.
        let body_position = state.ships[0].position + Vec2::new(body_radius + 5.0, 0.0);
        let body_mass = body_mass(body_radius);
        let normal = (state.ships[0].position - body_position).normalized();
        let start_life = state.ships[0].life;

        state.sun = Some(SunState {
            position: body_position,
            radius: body_radius,
            mass: body_mass,
            color: Color::YELLOW,
        });

        step(&mut state, &[]);

        assert_eq!(
            state.body_collisions,
            vec![BodyCollision {
                ship: 0,
                body: BodyId::Sun,
            }]
        );
        assert!(
            state.ships[0].velocity.dot(normal) > 0.0,
            "Rapier should resolve the gravity-driven impact outward: velocity={:?}, normal={normal:?}",
            state.ships[0].velocity
        );
        let impact = state
            .body_impacts
            .iter()
            .find(|impact| impact.ship == 0 && impact.body == BodyId::Sun)
            .expect("initial contact should remain observable as an impact event");
        assert!(impact.speed < MIN_DAMAGING_BODY_IMPACT_SPEED);
        assert_eq!(impact.damage, 0.0);
        assert_eq!(state.ships[0].life, start_life);
    }

    #[test]
    fn step_advances_tick_without_moving_idle_ships() {
        let mut state = init_deathmatch();
        let start_positions = [state.ships[0].position, state.ships[1].position];

        let result = step(&mut state, &[]);

        assert!(!result.terminated);
        assert_eq!(state.tick, 1);
        assert_eq!(state.ships[0].position, start_positions[0]);
        assert_eq!(state.ships[1].position, start_positions[1]);
        assert_eq!(state.ships[0].velocity, Vec2::ZERO);
        assert_eq!(state.ships[1].velocity, Vec2::ZERO);
        assert!(state.ships[0].exhaust_trails.is_empty());
        assert!(state.ships[1].exhaust_trails.is_empty());
        assert!(state.particles.is_empty());
        assert!(state.laser_hits.is_empty());
        assert!(state.ship_collisions.is_empty());
        assert!(state.ship_debris_collisions.is_empty());
        assert!(state.debris_collisions.is_empty());
        assert!(state.debris_body_collisions.is_empty());
    }

    #[test]
    fn thrust_and_reverse_apply_before_each_rapier_step() {
        let mut state = init_deathmatch();
        let speed_delta = SHIP_THRUST_FORCE / SHIP_MASS / 60.0;

        step(&mut state, &[SpacewarsAction::set_thrust(0, 1.0)]);
        assert_vec_close(
            state.ships[0].velocity,
            direction_from_rotation(0.0) * speed_delta,
        );
        assert!((state.ships[0].position.y - (450.0 + speed_delta / 60.0)).abs() < 0.001);

        step(&mut state, &[SpacewarsAction::set_thrust(0, -1.0)]);
        assert_vec_close(state.ships[0].velocity, Vec2::ZERO);
        assert!((state.ships[0].position.y - (450.0 + speed_delta / 60.0)).abs() < 0.001);
    }

    #[test]
    fn analog_thrust_scales_acceleration_and_exhaust_length() {
        let mut full = init_deathmatch_no_asteroids();
        let mut half = full.clone();
        full.sun = None;
        half.sun = None;

        step(&mut full, &[SpacewarsAction::set_thrust(0, 1.0)]);
        step(&mut half, &[SpacewarsAction::set_thrust(0, 0.5)]);

        assert_close(
            half.ships[0].velocity.length(),
            full.ships[0].velocity.length() * 0.5,
        );
        let full_exhaust = full.ships[0].exhaust_trails[0]
            .start
            .distance_to(full.ships[0].exhaust_trails[0].end);
        let half_exhaust = half.ships[0].exhaust_trails[0]
            .start
            .distance_to(half.ships[0].exhaust_trails[0].end);
        assert_close(half_exhaust, full_exhaust * 0.5);
    }

    #[test]
    fn analog_turn_and_brake_scale_existing_power() {
        let mut state = init_deathmatch_no_asteroids();
        state.sun = None;
        state.planets.clear();
        let turn_power = SHIP_TURN_FORCE / SHIP_MASS / 60.0;

        step(&mut state, &[SpacewarsAction::set_turn(0, 0.5)]);
        assert_close(state.ships[0].omega, turn_power * 0.5);

        state.ships[0].velocity = Vec2::new(100.0, 0.0);
        step(
            &mut state,
            &[
                SpacewarsAction::set_turn(0, 0.0),
                SpacewarsAction::set_brake(0, 0.5),
            ],
        );
        let full_speed_delta = SHIP_THRUST_FORCE / SHIP_MASS / 60.0;
        assert_close(state.ships[0].velocity.x, 100.0 - full_speed_delta * 0.5);
    }

    #[test]
    fn held_setpoints_survive_escape_pod_and_ship_rebuild_transitions() {
        let mut ship = ShipState::new_with_default_life(0, Vec2::ZERO, Color::WHITE, 1.0 / 60.0);
        ship.set_wings(true);
        ship.set_thrust(0.5);
        ship.set_brake(0.25);
        ship.set_turn(-0.75);
        ship.set_laser(true);
        ship.set_cannon(true);

        ship.change_to_escape_pod();
        ship.update_laser(1.0 / 60.0);
        assert_eq!(ship.form, ShipForm::EscapePod);
        assert!(ship.wings_closed);
        assert_eq!(ship.wing_state, WingState::Closed);
        assert_eq!(ship.thrust, 0.5);
        assert_eq!(ship.brake, 0.25);
        assert_eq!(ship.turn, -0.75);
        assert!(ship.laser_firing);
        assert!(ship.cannon_firing);
        assert!(ship.laser_beam.is_none());

        ship.restore_from_escape_pod();
        assert_eq!(ship.form, ShipForm::Ship);
        assert_eq!(ship.wing_behavior, WingBehavior::Close);
        assert_eq!(ship.thrust, 0.5);
        assert_eq!(ship.brake, 0.25);
        assert_eq!(ship.turn, -0.75);
        assert!(ship.laser_firing);
        assert!(ship.cannon_firing);
    }

    #[test]
    fn brake_opposes_velocity_without_turning_into_reverse_thrust() {
        let mut state = init_deathmatch_no_asteroids();
        state.sun = None;
        state.planets.clear();
        state.ships[0].velocity = Vec2::new(100.0, 0.0);
        state.ships[0].direction = Vec2::Y;
        let speed_delta = SHIP_THRUST_FORCE / SHIP_MASS / 60.0;

        step(&mut state, &[SpacewarsAction::set_brake(0, 1.0)]);

        assert_vec_close(state.ships[0].velocity, Vec2::new(100.0 - speed_delta, 0.0));
        for _ in 0..180 {
            step(&mut state, &[SpacewarsAction::set_brake(0, 1.0)]);
        }
        assert!(state.ships[0].velocity.x >= 0.0);
        assert_close(state.ships[0].velocity.y, 0.0);
        assert!(state.ships[0].velocity.length() < 0.001);
    }

    #[test]
    fn brake_decelerates_with_sweep_wings_closed() {
        let mut state = init_deathmatch_no_asteroids();
        state.sun = None;
        state.planets.clear();
        state.ships[0].wing_state = WingState::Closed;
        state.ships[0].wing_behavior = WingBehavior::None;
        state.ships[0].wing_theta = MAX_WING_THETA;
        state.ships[0].velocity = Vec2::Y * WING_CLOSED_SPEED;
        let speed_delta = SHIP_THRUST_FORCE / SHIP_MASS / 60.0;

        step(
            &mut state,
            &[
                SpacewarsAction::set_wings(0, true),
                SpacewarsAction::set_brake(0, 1.0),
            ],
        );

        assert_close(
            state.ships[0].velocity.length(),
            WING_CLOSED_SPEED - speed_delta,
        );
        assert_eq!(state.ships[0].brake, 1.0);
    }

    #[test]
    fn thrust_emits_deterministic_exhaust_trails() {
        let mut first = init_deathmatch_no_asteroids();
        let mut replay = init_deathmatch_no_asteroids();
        let start_thruster = ship_thruster_center(&first.ships[0]);

        step(&mut first, &[SpacewarsAction::set_thrust(0, 1.0)]);
        step(&mut replay, &[SpacewarsAction::set_thrust(0, 1.0)]);

        assert_eq!(
            first.ships[0].exhaust_trails,
            replay.ships[0].exhaust_trails
        );
        assert_eq!(first.ships[0].exhaust_trails.len(), 2);
        for trail in &first.ships[0].exhaust_trails {
            assert_vec_close(trail.start, start_thruster);
            assert!(trail.end.y < trail.start.y);
            assert_close(trail.color.r, 1.0);
        }
    }

    #[test]
    fn turn_emits_exhaust_after_rotation_begins() {
        let mut state = init_deathmatch_no_asteroids();

        step(&mut state, &[SpacewarsAction::set_turn(0, 1.0)]);
        assert!(state.ships[0].exhaust_trails.is_empty());

        step(&mut state, &[SpacewarsAction::set_turn(0, 1.0)]);

        assert_eq!(state.ships[0].exhaust_trails.len(), 2);
    }

    #[test]
    fn exhaust_trails_fade_and_are_removed() {
        let mut state = init_deathmatch_no_asteroids();

        step(&mut state, &[SpacewarsAction::set_thrust(0, 1.0)]);
        assert_eq!(state.ships[0].exhaust_trails.len(), 2);

        for _ in 0..12 {
            step(&mut state, &[SpacewarsAction::set_thrust(0, 0.0)]);
        }

        assert!(state.ships[0].exhaust_trails.is_empty());
    }

    #[test]
    fn held_turn_is_integrated_by_rapier_in_the_same_tick() {
        let mut state = init_deathmatch();
        let turn_power = SHIP_TURN_FORCE / SHIP_MASS / 60.0;

        step(&mut state, &[SpacewarsAction::set_turn(0, 1.0)]);
        assert_close(state.ships[0].omega, turn_power);
        assert_close(state.ships[0].rotation_radians, -0.0096);

        step(&mut state, &[]);
        assert_close(state.ships[0].omega, turn_power * 2.0);
        assert_close(state.ships[0].rotation_radians, -0.0288);

        step(&mut state, &[SpacewarsAction::set_turn(0, 0.0)]);
        assert_close(state.ships[0].omega, 0.0);
    }

    #[test]
    fn wings_close_then_open_with_original_hold_release_semantics() {
        let mut state = init_deathmatch();

        step(&mut state, &[SpacewarsAction::set_wings(0, true)]);
        assert_close(state.ships[0].wing_theta, WING_DELTA_SPEED / 60.0);
        assert_eq!(state.ships[0].wing_behavior, WingBehavior::Close);
        assert_eq!(state.ships[0].thrust, 0.0);

        for _ in 0..9 {
            step(&mut state, &[SpacewarsAction::set_wings(0, true)]);
        }
        assert_close(state.ships[0].wing_theta, MAX_WING_THETA);
        assert_eq!(state.ships[0].wing_state, WingState::Closed);
        assert_close(state.ships[0].current_max_omega, WING_CLOSED_MAX_OMEGA);

        step(&mut state, &[SpacewarsAction::set_wings(0, false)]);
        assert_eq!(state.ships[0].wing_behavior, WingBehavior::Open);
        assert!(state.ships[0].wing_theta < MAX_WING_THETA);
    }

    #[test]
    fn speed_caps_match_open_and_closed_wing_modes() {
        let mut state = init_deathmatch();
        state.ships[0].velocity = Vec2::new(0.0, MAX_SPEED * 2.0);

        step(&mut state, &[SpacewarsAction::set_thrust(0, 1.0)]);
        assert_close(state.ships[0].velocity.length(), MAX_SPEED);

        state.ships[0].wing_state = WingState::Closed;
        state.ships[0].wing_theta = MAX_WING_THETA;
        state.ships[0].velocity = Vec2::new(0.0, WING_CLOSED_SPEED * 2.0);
        step(&mut state, &[SpacewarsAction::set_thrust(0, 1.0)]);
        assert_close(state.ships[0].velocity.length(), WING_CLOSED_SPEED);
    }

    #[test]
    fn releasing_sweep_wings_without_thrust_restores_normal_speed_cap() {
        let mut state = init_deathmatch();
        state.ships[0].wing_state = WingState::Closed;
        state.ships[0].wing_theta = MAX_WING_THETA;
        state.ships[0].velocity = Vec2::new(0.0, WING_CLOSED_SPEED);

        step(&mut state, &[SpacewarsAction::set_wings(0, false)]);

        assert_eq!(state.ships[0].wing_behavior, WingBehavior::Open);
        assert_eq!(state.ships[0].thrust, 0.0);
        assert_close(state.ships[0].velocity.length(), MAX_SPEED);

        while state.ships[0].wing_behavior == WingBehavior::Open {
            step(&mut state, &[]);
            assert!(
                state.ships[0].velocity.length() <= MAX_SPEED + EPS,
                "opening wings should not retain sweep speed: {}",
                state.ships[0].velocity.length()
            );
        }
    }

    #[test]
    fn releasing_sweep_wings_while_thrust_is_held_uses_normal_speed_cap() {
        let mut state = init_deathmatch();
        state.ships[0].wing_state = WingState::Closed;
        state.ships[0].wing_theta = MAX_WING_THETA;
        state.ships[0].velocity = Vec2::new(0.0, WING_CLOSED_SPEED);

        step(&mut state, &[SpacewarsAction::set_wings(0, false)]);
        step(&mut state, &[SpacewarsAction::set_thrust(0, 1.0)]);

        assert_eq!(state.ships[0].wing_behavior, WingBehavior::Open);
        assert_eq!(state.ships[0].thrust, 1.0);
        assert_close(state.ships[0].velocity.length(), MAX_SPEED);
    }

    #[test]
    fn ship_is_kept_inside_universe_bounds() {
        let mut state = init_deathmatch();
        let radius = state.config.universe_radius as f32;

        state.ships[0].position = Vec2::new(radius * 2.0, radius);
        step(&mut state, &[]);

        let center = Vec2::new(radius, radius);
        let bounds = ship_low_bounds(&ship_triangles(&state.ships[0]));
        let distance = (bounds.center - center).length();
        assert!(distance <= radius - bounds.radius + EPS);
    }

    #[test]
    fn invalid_actions_are_ignored() {
        let mut state = init_deathmatch();
        let start = state.ships[0].clone();
        let invalid = Action::scenario(999, vec![0]);

        step(&mut state, &[invalid]);

        assert_eq!(state.ships[0], start);
    }

    #[test]
    fn action_payloads_round_trip_and_clamp_untrusted_scalars() {
        let encoded = SpacewarsAction::SetThrust {
            player: 1,
            amount: 0.42,
        }
        .encode();
        assert_eq!(
            SpacewarsAction::decode(&encoded),
            Some(SpacewarsAction::SetThrust {
                player: 1,
                amount: 0.42,
            })
        );

        let mut high = vec![0];
        high.extend_from_slice(&f32::INFINITY.to_le_bytes());
        assert_eq!(
            SpacewarsAction::decode(&Action::scenario(SpacewarsActionKind::SetTurn as u32, high,)),
            Some(SpacewarsAction::SetTurn {
                player: 0,
                rate: 1.0,
            })
        );

        let mut nan = vec![0];
        nan.extend_from_slice(&f32::NAN.to_le_bytes());
        assert_eq!(
            SpacewarsAction::decode(&Action::scenario(SpacewarsActionKind::SetBrake as u32, nan,)),
            Some(SpacewarsAction::SetBrake {
                player: 0,
                amount: 0.0,
            })
        );
    }

    #[test]
    fn action_decoder_rejects_malformed_players_booleans_and_lengths() {
        assert!(SpacewarsAction::decode(&SpacewarsAction::set_thrust(usize::MAX, 1.0)).is_none());
        assert!(
            SpacewarsAction::decode(&Action::scenario(
                SpacewarsActionKind::SetWings as u32,
                vec![MAX_SPACEWARS_SEATS as u8, 1],
            ))
            .is_none()
        );
        assert!(
            SpacewarsAction::decode(&Action::scenario(
                SpacewarsActionKind::SetLaser as u32,
                vec![0, 2],
            ))
            .is_none()
        );
        assert!(
            SpacewarsAction::decode(&Action::scenario(
                SpacewarsActionKind::SetTurn as u32,
                vec![0, 1, 2],
            ))
            .is_none()
        );
        assert!(
            SpacewarsAction::decode(&Action::scenario(
                SpacewarsActionKind::ZoomIn as u32,
                vec![0, 1],
            ))
            .is_none()
        );
    }

    #[test]
    fn intent_encoder_emits_only_changed_normalized_setpoints() {
        let mut encoder = ShipIntentEncoder::default();
        assert!(encoder.encode(0, ShipIntent::default()).is_empty());

        let actions = encoder.encode(
            0,
            ShipIntent {
                turn: 0.456,
                laser: true,
                ..ShipIntent::default()
            },
        );
        assert_eq!(
            actions
                .iter()
                .filter_map(SpacewarsAction::decode)
                .collect::<Vec<_>>(),
            vec![
                SpacewarsAction::SetTurn {
                    player: 0,
                    rate: 0.46,
                },
                SpacewarsAction::SetLaser {
                    player: 0,
                    on: true,
                },
            ]
        );
        assert!(
            encoder
                .encode(
                    0,
                    ShipIntent {
                        turn: 0.459,
                        laser: true,
                        ..ShipIntent::default()
                    }
                )
                .is_empty()
        );

        let released = encoder.encode(0, ShipIntent::default());
        assert_eq!(
            released
                .iter()
                .filter_map(SpacewarsAction::decode)
                .collect::<Vec<_>>(),
            vec![
                SpacewarsAction::SetTurn {
                    player: 0,
                    rate: 0.0,
                },
                SpacewarsAction::SetLaser {
                    player: 0,
                    on: false,
                },
            ]
        );
    }

    #[test]
    fn intents_merge_component_wise_by_magnitude_and_boolean_union() {
        let keyboard = ShipIntent {
            turn: -1.0,
            thrust: 1.0,
            wings_closed: true,
            ..ShipIntent::default()
        };
        let gamepad = ShipIntent {
            turn: 0.4,
            thrust: -0.6,
            brake: 0.75,
            laser: true,
            ..ShipIntent::default()
        };

        assert_eq!(
            keyboard.merged_with(gamepad),
            ShipIntent {
                turn: -1.0,
                thrust: 1.0,
                brake: 0.75,
                wings_closed: true,
                laser: true,
                cannon: false,
            }
        );
    }

    #[test]
    fn fire_cannon_spawns_original_shell_and_recoil() {
        let mut state = init_deathmatch_no_asteroids();
        let start_ship = state.ships[0].clone();
        let mount_center = ship_mount_center(&start_ship);

        step(&mut state, &[SpacewarsAction::set_cannon(0, true)]);

        assert_eq!(state.debris.len(), 1);
        let shell = state.debris[0];
        assert_eq!(shell.kind, DebrisKind::Shell);
        assert_eq!(shell.owner_id, Some(0));
        assert_eq!(shell.spawn_tick, 0);
        assert_close(shell.life, 1.0);
        assert_close(shell.life_max, 1.0);
        assert_close(shell.radius, CANNON_SHELL_RADIUS);
        // A shell's hits are its shot's, and it weighs what a round does.
        assert_close(shell.damage_scalar, 0.0);
        assert_close(shell.mass(), weapons::ROUND_MASS);
        assert_close(shell.omega, CANNON_SHELL_OMEGA);
        assert_close(
            shell.rotation_radians,
            core::f32::consts::FRAC_PI_2 + CANNON_SHELL_OMEGA / 60.0,
        );
        assert_vec_close(
            shell.position,
            mount_center + Vec2::Y * (CANNON_SHELL_SPAWN_OFFSET + CANNON_SHELL_SPEED / 60.0),
        );
        assert_vec_close(shell.velocity, Vec2::new(0.0, CANNON_SHELL_SPEED));
        assert_vec_close(
            state.ships[0].velocity,
            Vec2::new(0.0, -CANNON_RECOIL_SPEED),
        );
    }

    #[test]
    fn held_cannon_respects_original_cooldown() {
        let mut state = init_deathmatch_no_asteroids();

        step(&mut state, &[SpacewarsAction::set_cannon(0, true)]);
        for _ in 0..29 {
            step(&mut state, &[SpacewarsAction::set_cannon(0, true)]);
        }

        assert_eq!(
            state
                .debris
                .iter()
                .filter(|debris| debris.kind == DebrisKind::Shell)
                .count(),
            1
        );

        step(&mut state, &[SpacewarsAction::set_cannon(0, true)]);

        assert_eq!(
            state
                .debris
                .iter()
                .filter(|debris| debris.kind == DebrisKind::Shell)
                .count(),
            2
        );
    }

    #[test]
    fn cannon_shell_damages_other_ship_and_is_removed() {
        let mut state = init_deathmatch_no_asteroids();
        let shell_spawn_position = ship_mount_center(&state.ships[0])
            + state.ships[0].direction * CANNON_SHELL_SPAWN_OFFSET;
        let target_low_offset =
            ship_low_bounds(&ship_triangles(&state.ships[1])).center - state.ships[1].position;
        state.ships[1].position = shell_spawn_position - target_low_offset;
        let start_life = state.ships[1].life;

        step(&mut state, &[SpacewarsAction::set_cannon(0, true)]);

        assert_eq!(
            state.ship_debris_collisions,
            vec![ShipDebrisCollision { ship: 1, debris: 0 }]
        );
        assert!(state.ships[1].life < start_life);
        assert!(
            state
                .debris
                .iter()
                .all(|debris| debris.kind != DebrisKind::Shell)
        );
    }

    #[test]
    fn cannon_shell_damages_asteroid_and_leaves_breakup_fragments() {
        let mut state = init_deathmatch_no_asteroids();
        let shell_spawn_position = ship_mount_center(&state.ships[0])
            + state.ships[0].direction * CANNON_SHELL_SPAWN_OFFSET;
        state.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            shell_spawn_position,
            Vec2::ZERO,
            20.0,
            ASTEROID_DAMAGE_SCALAR,
            Color::DIM_GREY,
        ));
        let start_life = state.debris[0].life;

        step(&mut state, &[SpacewarsAction::set_cannon(0, true)]);

        assert_eq!(
            state.debris_collisions,
            vec![DebrisCollision { a: 0, b: 1 }]
        );
        assert!(start_life > 0.0);
        assert_eq!(state.debris.len(), 4);
        assert!(
            state
                .debris
                .iter()
                .all(|debris| debris.kind == DebrisKind::Fragment)
        );
    }

    #[test]
    fn cannon_shell_hits_body_and_leaves_breakup_fragment() {
        let mut state = init_deathmatch_no_asteroids();

        step(&mut state, &[SpacewarsAction::set_cannon(0, true)]);
        let shell_position = state.debris[0].position;
        state.sun = Some(SunState {
            position: shell_position,
            radius: 5.0,
            mass: 0.0,
            color: Color::YELLOW,
        });

        step(&mut state, &[]);

        assert_eq!(
            state.debris_body_collisions,
            vec![DebrisBodyCollision {
                debris: 0,
                body: BodyId::Sun,
            }]
        );
        assert_eq!(state.debris.len(), 1);
        assert_eq!(state.debris[0].kind, DebrisKind::Fragment);
    }

    #[test]
    fn fire_laser_starts_beam_and_hold_extends_it() {
        let mut state = init_deathmatch_no_asteroids();

        step(&mut state, &[SpacewarsAction::set_laser(0, true)]);
        let first = state.ships[0].laser_beam.expect("laser should start");
        assert_close(first.length(), LASER_GROWTH_PER_TICK);

        step(&mut state, &[SpacewarsAction::set_laser(0, true)]);
        let second = state.ships[0].laser_beam.expect("laser should continue");
        assert_close(second.length(), LASER_GROWTH_PER_TICK * 2.0);
    }

    #[test]
    fn fire_laser_halt_clears_beam() {
        let mut state = init_deathmatch_no_asteroids();

        step(&mut state, &[SpacewarsAction::set_laser(0, true)]);
        assert!(state.ships[0].laser_beam.is_some());

        step(&mut state, &[SpacewarsAction::set_laser(0, false)]);

        assert!(state.ships[0].laser_beam.is_none());
        assert!(state.laser_hits.is_empty());
    }

    #[test]
    fn laser_hits_nearest_target_and_truncates_beam() {
        let mut state = init_deathmatch_no_asteroids();
        let head = ship_mount_center(&state.ships[0]);
        let asteroid_center = head + state.ships[0].direction * 40.0;
        state.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            asteroid_center,
            Vec2::ZERO,
            5.0,
            ASTEROID_DAMAGE_SCALAR,
            Color::DIM_GREY,
        ));
        let target_low_offset =
            ship_low_bounds(&ship_triangles(&state.ships[1])).center - state.ships[1].position;
        state.ships[1].position = head + state.ships[0].direction * 90.0 - target_low_offset;

        step(&mut state, &[SpacewarsAction::set_laser(0, true)]);

        let beam = state.ships[0]
            .laser_beam
            .expect("beam should remain active");
        let expected_hit = Line::new(
            head,
            head + state.ships[0].direction * LASER_GROWTH_PER_TICK,
        )
        .nearest_circle_intersection(Circle::new(asteroid_center, 5.0))
        .expect("asteroid should intersect first beam");

        assert_eq!(state.laser_hits.len(), 1);
        assert_eq!(state.laser_hits[0].target, LaserTarget::Debris(0));
        assert_vec_close(state.laser_hits[0].point, expected_hit);
        assert_vec_close(beam.tail, expected_hit);
        assert!(state.ships[1].life == state.ships[1].life_max);
    }

    #[test]
    fn laser_fired_toward_spaceport_hits_the_continuous_planet_surface() {
        let mut state = init_deathmatch_no_asteroids();
        state.sun = None;
        state.planets = vec![test_planet(Vec2::new(420.0, 450.0), 50.0)];
        state.ships[0].rotation_radians = core::f32::consts::FRAC_PI_2;
        state.ships[0].direction = direction_from_rotation(state.ships[0].rotation_radians);
        state.ships[0].velocity = Vec2::ZERO;

        let planet_center = state.planets[0].position;
        let desired_head = planet_center + Vec2::X * 70.0;
        let head_offset = desired_head - ship_mount_center(&state.ships[0]);
        state.ships[0].position += head_offset;
        let direction = state.ships[0].direction;
        reconcile_physics(&mut state, 1.0 / 60.0);
        state.physics.step(1.0 / 60.0);

        state.apply_action(SpacewarsAction::SetLaser {
            player: 0,
            on: true,
        });
        update_ship_lasers(&mut state, 1.0 / 60.0);
        state.laser_hits = resolve_laser_hits(&mut state, &[]);

        let beam = state.ships[0]
            .laser_beam
            .expect("beam should remain active");
        let expected_surface =
            planet_center + Vec2::X * (state.planets[0].radius * BODY_BOUNDS_RADIUS_SCALE);
        assert_vec_close(beam.head, desired_head);
        assert_eq!(state.laser_hits.len(), 1);
        assert_eq!(
            state.laser_hits[0].target,
            LaserTarget::Body(BodyId::Planet(0))
        );
        assert!(state.laser_hits[0].point.distance_to(expected_surface) < 0.02);
        assert!(beam.tail.distance_to(expected_surface) < 0.02);
        assert!((beam.tail - beam.head).dot(direction) > 0.0);
    }

    #[test]
    fn cannon_input_suppresses_laser_for_that_tick() {
        let mut state = init_deathmatch_no_asteroids();

        step(
            &mut state,
            &[
                SpacewarsAction::set_laser(0, true),
                SpacewarsAction::set_cannon(0, true),
            ],
        );

        assert!(state.ships[0].laser_beam.is_none());
        assert_eq!(
            state
                .debris
                .iter()
                .filter(|debris| debris.kind == DebrisKind::Shell)
                .count(),
            1
        );
    }

    #[test]
    fn render_frame_includes_active_laser_lines() {
        let mut state = init_deathmatch_no_asteroids();

        step(&mut state, &[SpacewarsAction::set_laser(0, true)]);
        let frame = SpacewarsScenario::render_frame(&state);
        let lines = frame
            .layers
            .iter()
            .flat_map(|layer| &layer.primitives)
            .filter(|primitive| matches!(primitive, RenderPrimitive::Line(_)))
            .count();

        assert_eq!(lines, 3);
    }

    #[test]
    fn render_frame_includes_exhaust_lines_behind_ships() {
        let mut state = init_deathmatch_no_asteroids();

        step(&mut state, &[SpacewarsAction::set_thrust(0, 1.0)]);
        let frame = SpacewarsScenario::render_frame(&state);
        let exhaust_layer = frame
            .layers
            .iter()
            .find(|layer| layer.z == EXHAUST_LAYER)
            .expect("exhaust should render on its own layer");

        assert_eq!(
            exhaust_layer.primitives.len(),
            state.ships[0].exhaust_trails.len()
        );
        assert!(EXHAUST_LAYER < SHIP_LAYER);
        assert!(
            exhaust_layer
                .primitives
                .iter()
                .all(|primitive| matches!(primitive, RenderPrimitive::Line(_)))
        );
    }

    #[test]
    fn laser_hit_spawns_deterministic_impact_particles() {
        let mut first = init_deathmatch_no_asteroids();
        let mut replay = init_deathmatch_no_asteroids();
        let head = ship_mount_center(&first.ships[0]);
        let asteroid_center = head + first.ships[0].direction * 40.0;

        for state in [&mut first, &mut replay] {
            state.debris.push(DebrisState::new(
                DebrisKind::Asteroid,
                asteroid_center,
                Vec2::ZERO,
                5.0,
                ASTEROID_DAMAGE_SCALAR,
                Color::DIM_GREY,
            ));
            step(state, &[SpacewarsAction::set_laser(0, true)]);
        }

        assert_eq!(first.particles, replay.particles);
        assert_eq!(first.laser_hits.len(), 1);
        assert_eq!(first.particles.len(), 2);
        assert!(first.particles.iter().all(|particle| {
            particle.velocity.length() > 0.0 && particle.color.r < Color::DIM_GREY.r
        }));
    }

    #[test]
    fn particles_get_gravity_every_third_frame() {
        let mut state = init_deathmatch_no_asteroids();
        let body_radius = 10.0;
        let body_mass = body_mass(body_radius);
        let center = universe_center(state.config.universe_radius as f32);
        state.sun = Some(SunState {
            position: center + Vec2::new(100.0, 0.0),
            radius: body_radius,
            mass: body_mass,
            color: Color::YELLOW,
        });
        state.particles.push(ParticleState::new(
            test_particle_points(center),
            Vec2::ZERO,
            Color::WHITE,
        ));

        step(&mut state, &[]);
        let expected_velocity =
            Vec2::X * gravity_acceleration_attracted_to(body_mass, 100.0, PARTICLE_GRAVITY_SCALE);
        assert_vec_close(state.particles[0].velocity, expected_velocity);

        step(&mut state, &[]);

        assert_vec_close(state.particles[0].velocity, expected_velocity);
    }

    #[test]
    fn a_view_leaves_out_only_particles_and_debris_wholly_outside_it() {
        let mut state = init_deathmatch_no_asteroids();
        state.particles.clear();
        state.debris.clear();
        let view = engine_common::RenderRect {
            min: RenderPoint::new(-100.0, -50.0),
            max: RenderPoint::new(100.0, 50.0),
        };
        // Inside, across an edge, just beyond an edge and far away.
        for center in [
            Vec2::ZERO,
            Vec2::new(100.5, 0.0),
            Vec2::new(-30.0, 50.9),
            Vec2::new(101.2, 10.0),
            Vec2::new(0.0, -52.5),
            Vec2::new(400.0, -300.0),
        ] {
            state.particles.push(ParticleState::new(
                test_particle_points(center),
                Vec2::ZERO,
                Color::WHITE,
            ));
            let debris = |kind, radius| {
                DebrisState::new(
                    kind,
                    center,
                    Vec2::new(10.0, 0.0),
                    radius,
                    1.0,
                    Color::WHITE,
                )
            };
            let mut fragment = debris(DebrisKind::Fragment, 1.5);
            fragment.fragment_shape = Some([
                Vec2::new(-1.5, 0.0),
                Vec2::new(1.0, -1.0),
                Vec2::new(1.0, 1.2),
            ]);
            let shell = debris(DebrisKind::Shell, CANNON_SHELL_RADIUS);
            let mut rail = shell;
            rail.rail_launched = true;
            state
                .debris
                .extend([debris(DebrisKind::Asteroid, 2.0), fragment, shell, rail]);
        }
        let draw = |view| {
            let mut frame = RenderFrame::default();
            for debris in &state.debris {
                render_debris(&mut frame, debris, view);
            }
            render_particles(&mut frame, &state, view);
            frame
        };
        let (full, culled) = (draw(None), draw(Some(view)));
        for z in [DEBRIS_LAYER, PARTICLE_LAYER] {
            let primitives = |frame: &RenderFrame| -> Vec<RenderPrimitive> {
                frame
                    .layers
                    .iter()
                    .filter(|layer| layer.z == z)
                    .flat_map(|layer| layer.primitives.clone())
                    .collect()
            };
            let (all, kept) = (primitives(&full), primitives(&culled));
            assert!(!kept.is_empty() && kept.len() < all.len(), "layer {z}");
            let mut kept = kept.iter().peekable();
            for primitive in &all {
                if kept.peek() == Some(&primitive) {
                    kept.next();
                    continue;
                }
                // Left out, so no part of it reaches the view, its outline
                // included.
                let (points, width) = match primitive {
                    RenderPrimitive::Polygon(polygon) => (
                        polygon.points.clone(),
                        polygon.stroke.map_or(0.0, |stroke| stroke.width),
                    ),
                    RenderPrimitive::Circle(circle) => {
                        let r = circle.radius;
                        let c = circle.center;
                        (
                            vec![
                                RenderPoint::new(c.x - r, c.y - r),
                                RenderPoint::new(c.x + r, c.y + r),
                            ],
                            circle.stroke.map_or(0.0, |stroke| stroke.width),
                        )
                    }
                    other => panic!("unexpected {other:?}"),
                };
                let below = |f: fn(&RenderPoint) -> f32, edge: f32| {
                    points.iter().all(|p| f(p) < edge - width)
                };
                let above = |f: fn(&RenderPoint) -> f32, edge: f32| {
                    points.iter().all(|p| f(p) > edge + width)
                };
                assert!(
                    below(|p| p.x, view.min.x)
                        || above(|p| p.x, view.max.x)
                        || below(|p| p.y, view.min.y)
                        || above(|p| p.y, view.max.y),
                    "{primitive:?}"
                );
            }
            assert!(kept.next().is_none(), "drawing order changed in layer {z}");
        }
        // Debris that is all outside the view leaves no empty layer behind.
        let mut frame = RenderFrame::default();
        render_debris(&mut frame, state.debris.last().unwrap(), Some(view));
        assert!(frame.layers.is_empty());
    }

    #[test]
    fn faded_particles_are_removed() {
        let mut state = init_deathmatch_no_asteroids();
        let center = universe_center(state.config.universe_radius as f32);
        state.particles.push(ParticleState::new(
            test_particle_points(center),
            Vec2::ZERO,
            Color::rgb(0.101, 0.101, 0.101),
        ));

        step(&mut state, &[]);

        assert!(state.particles.is_empty());
    }

    #[test]
    fn render_frame_includes_particle_polygons_above_ships() {
        let mut state = init_deathmatch_no_asteroids();
        let center = universe_center(state.config.universe_radius as f32);
        state.particles.push(ParticleState::new(
            test_particle_points(center),
            Vec2::ZERO,
            Color::WHITE,
        ));

        let frame = SpacewarsScenario::render_frame(&state);
        let particle_layer = frame
            .layers
            .iter()
            .find(|layer| layer.z == PARTICLE_LAYER)
            .expect("particles should render on their own layer");

        assert_eq!(particle_layer.primitives.len(), 1);
        assert!(DEBRIS_LAYER > SHIP_LAYER);
        assert!(DEBRIS_LAYER < LASER_LAYER);
        assert!(PARTICLE_LAYER > SHIP_LAYER);
        assert!(
            particle_layer
                .primitives
                .iter()
                .all(|primitive| matches!(primitive, RenderPrimitive::Polygon(_)))
        );
    }

    #[test]
    fn newly_fired_shell_does_not_hit_its_owner_on_spawn_tick() {
        let mut state = init_deathmatch_no_asteroids();
        let start_life = state.ships[0].life;

        step(&mut state, &[SpacewarsAction::set_cannon(0, true)]);

        assert_eq!(state.ships[0].life, start_life);
        assert!(
            state
                .ship_debris_collisions
                .iter()
                .all(|collision| collision.ship != 0),
            "owner shell should not collide with firing ship on spawn tick"
        );
    }

    #[test]
    fn fuselage_mounted_missiles_clear_the_owner_after_spawn_grace() {
        for angle in [0.0, 0.65, 1.7, -2.4] {
            for sweep in [0.0, MAX_WING_THETA] {
                for speed in [0.0, 200.0] {
                    let mut state = init_deathmatch_no_asteroids();
                    let ship = &mut state.ships[0];
                    ship.position = Vec2::new(1_000.0, 1_000.0);
                    ship.rotation_radians = angle;
                    ship.direction = direction_from_rotation(angle);
                    ship.velocity = ship.direction * speed;
                    ship.wing_theta = sweep;
                    ship.wings_closed = sweep > 0.0;
                    ship.enable_weapon_supply();
                    let start_life = ship.life;

                    for round in 0..weapons::ROUND_CAPACITY {
                        state.ships[0].cannon_cooldown_remaining = 0.0;
                        step(&mut state, &[SpacewarsAction::set_cannon(0, true)]);
                        // Continue beyond the one-tick owner collision grace:
                        // body-mounted launch origins must still safely clear.
                        for _ in 0..6 {
                            step(&mut state, &[SpacewarsAction::set_cannon(0, false)]);
                            assert_eq!(state.ships[0].life, start_life);
                            assert!(state.ship_debris_collisions.is_empty());
                            assert_eq!(
                                state
                                    .debris
                                    .iter()
                                    .filter(|item| item.rail_launched)
                                    .count(),
                                round + 1,
                                "round {round}, angle {angle}, sweep {sweep}, speed {speed}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn debris_constructor_uses_original_mass_and_life_rules() {
        let debris = DebrisState::new(
            DebrisKind::Asteroid,
            Vec2::new(1.0, 2.0),
            Vec2::new(3.0, 4.0),
            5.0,
            0.01,
            Color::WHITE,
        );

        assert_eq!(debris.kind, DebrisKind::Asteroid);
        assert_eq!(debris.position, Vec2::new(1.0, 2.0));
        assert_eq!(debris.velocity, Vec2::new(3.0, 4.0));
        assert_eq!(debris.radius, 5.0);
        assert_close(debris.mass(), core::f32::consts::TAU * 5.0);
        assert_close(debris.life, core::f32::consts::TAU * 5.0 * 0.5);
        assert_eq!(debris.life, debris.life_max);
        assert!(!debris.dead);
    }

    #[test]
    fn debris_update_moves_and_rotates() {
        let mut debris = DebrisState::new(
            DebrisKind::Fragment,
            Vec2::new(1.0, 2.0),
            Vec2::new(3.0, 4.0),
            5.0,
            0.0,
            Color::WHITE,
        );
        debris.omega = 2.0;

        debris.update(0.5);

        assert_eq!(debris.position, Vec2::new(2.5, 4.0));
        assert_close(debris.rotation_radians, 1.0);
    }

    #[test]
    fn debris_life_loss_shrinks_radius_by_current_life_fraction() {
        let mut debris = DebrisState::new(
            DebrisKind::Fragment,
            Vec2::ZERO,
            Vec2::ZERO,
            10.0,
            0.0,
            Color::WHITE,
        );

        debris.translate_life(-debris.life_max * 0.1);

        assert_close(debris.life, debris.life_max * 0.9);
        assert_close(debris.radius, 9.0);
        assert!(!debris.dead);
        assert_close(debris.mass(), core::f32::consts::TAU * 9.0);
    }

    #[test]
    fn tiny_breakup_fragments_retire_before_losing_their_physical_collider() {
        let mut state = init_deathmatch_no_asteroids();
        let baseline = state.physics.body_count();
        let mut fragment = DebrisState::new_fragment(
            Vec2::new(600.0, 600.0),
            [
                Vec2::new(-1.0, -1.0),
                Vec2::new(3.0, -1.0),
                Vec2::new(-2.0, 2.0),
            ],
            Vec2::ZERO,
            0.0,
            Color::WHITE,
        );
        fragment.translate_life(-fragment.life_max * 0.1);
        state.debris.push(fragment);
        for _ in 0..1000 {
            // Positive grazing damage below one health ULP still applies the
            // established breakup shrink; it must eventually retire the body.
            state.debris[0].apply_damage(f32::EPSILON * 0.01);
            reconcile_physics(&mut state, 1.0 / 60.0);
            let fragment = state.debris[0];
            if fragment.dead {
                assert!(fragment.fragmented);
                assert!(fragment.radius < MIN_BREAKUP_FRAGMENT_RADIUS);
                assert_eq!(state.physics.body_count(), baseline);
                remove_finished_debris(&mut state);
                assert!(state.debris.is_empty());
                return;
            }
            assert!(fragment.radius >= MIN_BREAKUP_FRAGMENT_RADIUS);
            assert_eq!(state.physics.body_count(), baseline + 1);
            assert!(state.physics.apply_velocity_delta(
                MechanicalEntity::Debris(fragment.physics_id),
                Vec2::Y * 0.01
            ));
        }
        panic!("grazing fragment never retired");
    }

    #[test]
    fn debris_life_below_original_threshold_kills_and_compound_shrinks() {
        let mut debris = DebrisState::new(
            DebrisKind::Fragment,
            Vec2::ZERO,
            Vec2::ZERO,
            10.0,
            0.0,
            Color::WHITE,
        );

        debris.translate_life(-debris.life_max * 0.21);

        assert_eq!(debris.life, 0.0);
        assert!(debris.dead);
        assert_close(debris.radius, 0.1);
    }

    #[test]
    fn asteroid_damage_accumulates_before_chipping() {
        let mut state = init_deathmatch_no_asteroids();
        state.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            Vec2::new(100.0, 100.0),
            Vec2::ZERO,
            10.0,
            ASTEROID_DAMAGE_SCALAR,
            Color::DIM_GREY,
        ));
        let start_life = state.debris[0].life;
        let threshold = state.debris[0].asteroid_chip_damage_threshold();

        damage_debris(&mut state, 0, threshold * 0.5, Vec2::X, 0x1234);

        assert_eq!(state.debris.len(), 1);
        assert_eq!(state.debris[0].chip_count, 0);
        assert_close(state.debris[0].chip_damage, threshold * 0.5);
        assert_close(state.debris[0].life, start_life - threshold * 0.5);
        assert_close(state.debris[0].radius, 10.0);
    }

    #[test]
    fn asteroid_damage_threshold_spawns_chip_fragment_and_step_shrinks() {
        let mut state = init_deathmatch_no_asteroids();
        state.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            Vec2::new(100.0, 100.0),
            Vec2::ZERO,
            10.0,
            ASTEROID_DAMAGE_SCALAR,
            Color::DIM_GREY,
        ));
        let threshold = state.debris[0].asteroid_chip_damage_threshold();

        damage_debris(&mut state, 0, threshold, Vec2::X, 0x1234);

        assert_eq!(state.debris.len(), 2);
        assert_eq!(state.debris[0].chip_count, 1);
        assert_close(state.debris[0].chip_damage, 0.0);
        assert_close(
            state.debris[0].radius,
            10.0 * (1.0 - ASTEROID_CHIP_RADIUS_STEP),
        );
        assert_eq!(state.debris[1].kind, DebrisKind::Fragment);
        assert!(state.debris[1].fragment_shape.is_some());
        assert!((state.debris[1].position - state.debris[0].position).dot(Vec2::X) > 0.0);
        assert!(state.debris[1].velocity.dot(Vec2::X) > 0.0);
    }

    #[test]
    fn asteroid_large_nonfatal_damage_can_spawn_multiple_chip_fragments() {
        let mut state = init_deathmatch_no_asteroids();
        state.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            Vec2::new(100.0, 100.0),
            Vec2::ZERO,
            10.0,
            ASTEROID_DAMAGE_SCALAR,
            Color::DIM_GREY,
        ));
        let threshold = state.debris[0].asteroid_chip_damage_threshold();

        damage_debris(&mut state, 0, threshold * 2.25, Vec2::X, 0x1234);

        assert_eq!(state.debris.len(), 3);
        assert_eq!(state.debris[0].chip_count, 2);
        assert_close(state.debris[0].chip_damage, threshold * 0.25);
        assert_close(
            state.debris[0].radius,
            10.0 * (1.0 - ASTEROID_CHIP_RADIUS_STEP * 2.0),
        );
        assert!(
            state.debris[1..]
                .iter()
                .all(|debris| debris.kind == DebrisKind::Fragment)
        );
    }

    #[test]
    fn fatal_asteroid_damage_uses_death_breakup_without_chip_fragments() {
        let mut state = init_deathmatch_no_asteroids();
        state.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            Vec2::new(100.0, 100.0),
            Vec2::ZERO,
            10.0,
            ASTEROID_DAMAGE_SCALAR,
            Color::DIM_GREY,
        ));
        let fatal_damage = state.debris[0].life_max * (1.0 - DEBRIS_DEATH_LIFE_FACTOR + 0.01);

        damage_debris(&mut state, 0, fatal_damage, Vec2::X, 0x1234);

        assert_eq!(state.debris.len(), 1);
        assert!(state.debris[0].dead);
        assert_eq!(state.debris[0].chip_count, 0);

        spawn_debris_breakup_fragments(&mut state);

        assert_eq!(state.debris.len(), 4);
        assert!(
            state.debris[1..]
                .iter()
                .all(|debris| debris.kind == DebrisKind::Fragment)
        );
    }

    /// An asteroid makes no mass as it chips and breaks up: each chip weighs
    /// what the asteroid lost in shrinking as it shed it, and its breakup's
    /// fragments share what it weighed before its death shrank it. By their
    /// sizes alone, the largest grit's two chips would together weigh 1.6
    /// times what it did, and the smallest grit's fragments, which are never
    /// sized below radius 1, 6 times.
    #[test]
    fn an_asteroids_chips_and_fragments_together_weigh_what_it_did() {
        for (radius, custom_mass, chips) in [
            (DEBRIS_GRIT_RADIUS.0, None, 0),
            (DEBRIS_GRIT_RADIUS.0, None, 1),
            (DEBRIS_GRIT_RADIUS.1, None, 2),
            (DEBRIS_BOULDER_RADIUS.1, None, 2),
            // Custom-mass buoyant and dense fixture asteroids must conserve mass
            // identically across chipping and breakup.
            (3.2, Some(14.0), 2),
            (1.6, Some(18.0), 2),
        ] {
            let mut state = init_deathmatch_no_asteroids();
            let mut asteroid = DebrisState::new(
                DebrisKind::Asteroid,
                Vec2::new(100.0, 100.0),
                Vec2::ZERO,
                radius,
                ASTEROID_DAMAGE_SCALAR,
                Color::DIM_GREY,
            );
            asteroid.inertial_mass = custom_mass;
            state.debris.push(asteroid);
            let mass = state.debris[0].mass();
            let close = |weight: f32| (weight - mass).abs() < mass * 1.0e-5;
            let threshold = state.debris[0].asteroid_chip_damage_threshold();
            let chipping = threshold * (chips as f32 + 0.1);
            damage_debris(&mut state, 0, chipping, Vec2::X, 0x1234);
            assert_eq!(state.debris.len(), 1 + chips, "{radius}");
            let shed: f32 = state.debris[1..].iter().map(|chip| chip.mass()).sum();
            assert!(close(state.debris[0].mass() + shed), "{radius} {chips}");
            let fatal = state.debris[0].life_max * (1.0 - DEBRIS_DEATH_LIFE_FACTOR);
            damage_debris(&mut state, 0, fatal, Vec2::X, 0x1234);
            assert!(state.debris[0].dead, "{radius} {chips}");
            spawn_debris_breakup_fragments(&mut state);
            assert_eq!(state.debris.len(), 4 + chips, "{radius}");
            let pieces: f32 = state.debris[1 + chips..]
                .iter()
                .map(|piece| piece.mass())
                .sum();
            assert!(close(shed + pieces), "{radius} {chips} {shed} {pieces}");
        }
    }

    /// A chip or a breakup piece loses the share it broke off with in step
    /// with its radius as it wears, as a body weighed by its size does, and
    /// its body in the physics loses it too, while its material region keeps
    /// the whole share. A round keeps its whole mass until it breaks up.
    #[test]
    fn a_chip_or_a_piece_wears_its_share_away_with_its_size() {
        let mut state = init_deathmatch_no_asteroids();
        state.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            Vec2::new(100.0, 100.0),
            Vec2::ZERO,
            DEBRIS_BOULDER_RADIUS.1,
            ASTEROID_DAMAGE_SCALAR,
            Color::DIM_GREY,
        ));
        let threshold = state.debris[0].asteroid_chip_damage_threshold();
        damage_debris(&mut state, 0, threshold * 1.1, Vec2::X, 0x1234);
        let fatal = state.debris[0].life_max * (1.0 - DEBRIS_DEATH_LIFE_FACTOR);
        damage_debris(&mut state, 0, fatal, Vec2::X, 0x1234);
        spawn_debris_breakup_fragments(&mut state);
        assert_eq!(state.debris.len(), 5);
        let mut round = DebrisState::new_shell(0, 0, Vec2::ZERO, Vec2::X * 300.0, 0.0);
        round.inertial_mass = Some(weapons::ROUND_MASS);
        state
            .debris
            .push(debris_breakup_fragments(&round, 42, 1, 0, 0)[0]);
        reconcile_physics(&mut state, 1.0 / 60.0);
        // The asteroid's chip, one of its pieces and the round's piece.
        for index in [1, 4, 5] {
            let fragment = state.debris[index];
            assert_eq!(fragment.kind, DebrisKind::Fragment, "{index}");
            let (share, radius, map) = (fragment.mass(), fragment.radius, fragment.health_map());
            for _ in 0..3 {
                let wear = -0.05 * state.debris[index].life_max;
                state.debris[index].translate_life(wear);
            }
            reconcile_physics(&mut state, 1.0 / 60.0);
            let fragment = state.debris[index];
            assert!(!fragment.dead && fragment.radius < 0.8 * radius, "{index}");
            let worn = share * fragment.radius / radius;
            assert!((fragment.mass() - worn).abs() < share * 1.0e-5, "{index}");
            let id = engine_rapier::world::PhysicsId::new(fragment.physics_id);
            let body = state.physics.world.body_mass(physics::primary_body(id));
            assert!((body.unwrap() - worn).abs() < share * 1.0e-4, "{index}");
            assert_eq!(fragment.health_map(), map, "{index}");
        }
        // A chip or a piece that hasn't worn weighs exactly its share, though
        // for some, the share times the radius, over the radius, rounds away
        // from the share.
        for quarters in 2..=24 {
            for chips in 0..=2 {
                let mut state = init_deathmatch_no_asteroids();
                state.debris.push(DebrisState::new(
                    DebrisKind::Asteroid,
                    Vec2::new(100.0, 100.0),
                    Vec2::ZERO,
                    quarters as f32 * 0.25,
                    ASTEROID_DAMAGE_SCALAR,
                    Color::DIM_GREY,
                ));
                for salt in 0..chips {
                    let threshold = state.debris[0].asteroid_chip_damage_threshold();
                    damage_debris(&mut state, 0, threshold * 1.1, Vec2::X, salt);
                }
                let fatal = state.debris[0].life_max * (1.0 - DEBRIS_DEATH_LIFE_FACTOR);
                damage_debris(&mut state, 0, fatal, Vec2::X, chips);
                spawn_debris_breakup_fragments(&mut state);
                assert!(state.debris.len() > 1, "{quarters} {chips}");
                for piece in &state.debris[1..] {
                    let share = piece.inertial_mass.unwrap();
                    assert_eq!(piece.mass(), share, "{quarters} {chips}");
                }
            }
        }
    }

    #[test]
    fn debris_damage_amount_uses_relative_velocity_to_debris() {
        let debris = DebrisState::new(
            DebrisKind::Asteroid,
            Vec2::ZERO,
            Vec2::new(3.0, 4.0),
            5.0,
            0.01,
            Color::WHITE,
        );

        assert_close(debris.damage_amount(Vec2::new(6.0, 8.0)), 0.05);
    }

    #[test]
    fn dead_ship_spawns_original_primitive_breakup_fragments_once() {
        let mut state = init_deathmatch_no_asteroids();
        let mut replay = init_deathmatch_no_asteroids();
        let original_position = state.ships[0].position;
        state.ships[0].velocity = Vec2::new(3.0, -4.0);
        replay.ships[0].velocity = state.ships[0].velocity;
        let life = state.ships[0].life;
        state.ships[0].translate_life(-life);
        replay.ships[0].translate_life(-life);

        handle_ship_deaths(&mut state);
        handle_ship_deaths(&mut replay);

        assert!(state.ships[0].fragmented);
        assert_eq!(state.ships[0].form, ShipForm::EscapePod);
        assert!(!state.ships[0].dead);
        assert_eq!(state.ships[0].life, 0.0);
        assert_eq!(state.debris.len(), 5);
        assert_eq!(state.debris, replay.debris);
        assert!(state.debris.iter().all(|fragment| {
            fragment.kind == DebrisKind::Fragment
                && fragment.fragment_shape.is_some()
                && fragment.damage_scalar == BREAKUP_FRAGMENT_DAMAGE_SCALAR
        }));
        for fragment in &state.debris {
            assert_eq!(fragment.position, original_position);
            assert_close(fragment.omega, BREAKUP_FRAGMENT_OMEGA);
            assert_close(
                (fragment.velocity - state.ships[0].velocity).length(),
                BREAKUP_FRAGMENT_SPEED,
            );
            assert!((fragment.color.r - Color::DIM_GREY.r).abs() <= 0.1 + EPS);
            assert!((fragment.color.g - Color::DIM_GREY.g).abs() <= 0.1 + EPS);
            assert!((fragment.color.b - Color::DIM_GREY.b).abs() <= 0.1 + EPS);
        }

        let first_fragments = state.debris.clone();
        handle_ship_deaths(&mut state);

        assert_eq!(state.debris, first_fragments);
    }

    #[test]
    fn escape_pod_ignores_damage_and_weapons() {
        let mut state = init_deathmatch_no_asteroids();
        state.ships[0].change_to_escape_pod();

        state.ships[0].translate_life(-100.0);
        step(
            &mut state,
            &[
                SpacewarsAction::set_laser(0, true),
                SpacewarsAction::set_cannon(0, true),
            ],
        );

        assert_eq!(state.ships[0].form, ShipForm::EscapePod);
        assert_eq!(state.ships[0].life, 0.0);
        assert!(!state.ships[0].dead);
        assert!(state.ships[0].laser_beam.is_none());
        assert!(state.debris.is_empty());
    }

    #[test]
    fn escape_pod_uses_pod_motion_limits() {
        let mut state = init_deathmatch_no_asteroids();
        state.ships[0].change_to_escape_pod();

        step(&mut state, &[SpacewarsAction::set_thrust(0, 1.0)]);

        assert_eq!(state.ships[0].form, ShipForm::EscapePod);
        assert!(state.ships[0].velocity.length() > 0.0);
        assert!(state.ships[0].velocity.length() <= POD_MAX_SPEED);
    }

    #[test]
    fn escape_pod_cruises_forward_without_thrust_input() {
        let mut state = init_deathmatch_no_asteroids();
        state.players[0].planet_count = 1;
        state.ships[0].change_to_escape_pod();

        step(&mut state, &[]);

        assert_eq!(state.ships[0].form, ShipForm::EscapePod);
        assert_close(state.ships[0].velocity.length(), POD_CRUISE_SPEED);
        assert!(state.ships[0].velocity.dot(state.ships[0].direction) > 0.0);
    }

    #[test]
    fn escape_pod_reverse_damps_velocity_without_flying_backward() {
        let mut state = init_deathmatch_no_asteroids();
        state.players[0].planet_count = 1;
        state.ships[0].change_to_escape_pod();
        state.ships[0].velocity = state.ships[0].direction * POD_CRUISE_SPEED;

        step(&mut state, &[SpacewarsAction::set_thrust(0, -1.0)]);

        assert_eq!(state.ships[0].form, ShipForm::EscapePod);
        assert!(state.ships[0].velocity.length() < POD_CRUISE_SPEED);
        assert!(state.ships[0].velocity.dot(state.ships[0].direction) > 0.0);

        for _ in 0..30 {
            step(&mut state, &[SpacewarsAction::set_thrust(0, -1.0)]);
        }

        assert!(state.ships[0].velocity.length() < 0.25);
    }

    #[test]
    fn escape_pod_sweep_button_boosts_then_returns_to_cruise_speed() {
        let mut state = init_deathmatch_no_asteroids();
        state.players[0].planet_count = 1;
        state.ships[0].change_to_escape_pod();

        step(&mut state, &[SpacewarsAction::set_wings(0, true)]);

        assert_eq!(state.ships[0].form, ShipForm::EscapePod);
        assert_eq!(state.ships[0].wing_state, WingState::Closed);
        assert_close(state.ships[0].velocity.length(), POD_MAX_SPEED);

        step(&mut state, &[SpacewarsAction::set_wings(0, false)]);

        assert_eq!(state.ships[0].wing_state, WingState::Opened);
        assert_close(state.ships[0].velocity.length(), POD_CRUISE_SPEED);
    }

    #[test]
    fn escape_pod_can_fly_away_from_unowned_spaceport() {
        let mut state = init_deathmatch_no_asteroids();
        state.planets = vec![
            test_planet(Vec2::new(420.0, 450.0), 50.0),
            test_planet(Vec2::new(700.0, 700.0), 40.0),
        ];
        state.planets[1].owner_id = Some(0);
        refresh_player_planet_counts(&mut state);
        let spaceport = spaceport_physics(0, &state.planets[0]);
        let start_position = spaceport.bounds.center - Vec2::X;
        let outward = (spaceport.bounds.center - state.planets[0].position).normalized();
        state.ships[0].change_to_escape_pod();
        state.ships[0].position = start_position;
        state.ships[0].velocity = Vec2::ZERO;
        state.ships[0].rotation_radians = rotation_for_direction(outward);
        state.ships[0].direction = outward;
        let start_distance = state.ships[0]
            .position
            .distance_to(state.planets[0].position);

        for _ in 0..30 {
            step(&mut state, &[]);
            assert!(state.spaceport_contacts.is_empty());
        }

        assert_eq!(state.ships[0].form, ShipForm::EscapePod);
        assert_eq!(state.winner, None);
        assert!(
            state.ships[0]
                .position
                .distance_to(state.planets[0].position)
                > start_distance
        );
    }

    #[test]
    fn destruction_and_rebuild_keep_the_visible_cockpit_at_the_same_pose() {
        for angle in [0.0, 0.7, std::f32::consts::PI, 4.2] {
            let mut ship = ShipState::new_with_default_life(
                0,
                Vec2::new(37.25, -18.5),
                Color::WHITE,
                1.0 / 60.0,
            );
            ship.rotation_radians = angle;
            let mut attached = RenderFrame::default();
            render_cockpit(&mut attached, &ship);
            let mut full = RenderFrame::default();
            render_ship(&mut full, &ship);
            assert!(
                full.layers[0]
                    .primitives
                    .ends_with(&attached.layers[0].primitives)
            );

            ship.change_to_escape_pod();
            let mut ejected = RenderFrame::default();
            render_ship(&mut ejected, &ship);
            assert_eq!(ejected, attached);
            ship.restore_from_escape_pod();
            let mut rebuilt = RenderFrame::default();
            render_cockpit(&mut rebuilt, &ship);
            assert_eq!(rebuilt, attached);
        }
    }

    #[test]
    fn render_frame_draws_escape_pod_geometry() {
        let mut state = init_deathmatch();
        state.ships[0].change_to_escape_pod();
        let star_count = state
            .starfield
            .as_ref()
            .expect("deathmatch should create a starfield")
            .stars
            .len();

        let frame = SpacewarsScenario::render_frame(&state);

        assert_eq!(circle_primitive_count(&frame), 3 + star_count);
        assert_eq!(polygon_primitive_count(&frame), 12);
    }

    #[test]
    fn dead_asteroid_spawns_breakup_fragments_before_cleanup() {
        let mut state = init_deathmatch_no_asteroids();
        let center = universe_center(state.config.universe_radius as f32);
        let velocity = Vec2::new(2.0, -3.0);
        let mut asteroid = DebrisState::new(
            DebrisKind::Asteroid,
            center,
            velocity,
            12.0,
            ASTEROID_DAMAGE_SCALAR,
            Color::DIM_GREY,
        );
        let life = asteroid.life;
        asteroid.translate_life(-life);

        assert!(asteroid.dead);
        assert_close(asteroid.breakup_radius, 12.0);
        state.debris.push(asteroid);

        spawn_debris_breakup_fragments(&mut state);

        assert!(state.debris[0].fragmented);
        assert_eq!(state.debris.len(), 4);
        for fragment in &state.debris[1..] {
            assert_eq!(fragment.kind, DebrisKind::Fragment);
            assert!(fragment.fragment_shape.is_some());
            assert_close(
                (fragment.velocity - velocity).length(),
                BREAKUP_FRAGMENT_SPEED,
            );
        }

        remove_finished_debris(&mut state);

        assert_eq!(state.debris.len(), 3);
        assert!(
            state
                .debris
                .iter()
                .all(|debris| debris.kind == DebrisKind::Fragment && !debris.dead)
        );
    }

    #[test]
    fn render_frame_includes_fragment_polygon() {
        let mut state = init_deathmatch();
        let before = polygon_primitive_count(&SpacewarsScenario::render_frame(&state));
        state.debris.push(DebrisState::new_fragment(
            Vec2::new(400.0, 450.0),
            [
                Vec2::new(0.0, 2.0),
                Vec2::new(-1.7320508, -1.0),
                Vec2::new(1.7320508, -1.0),
            ],
            Vec2::ZERO,
            0.0,
            Color::DIM_GREY,
        ));

        let frame = SpacewarsScenario::render_frame(&state);
        let debris_layer = frame
            .layers
            .iter()
            .find(|layer| layer.z == DEBRIS_LAYER)
            .expect("fragment should render on the debris layer");

        assert_eq!(polygon_primitive_count(&frame), before + 1);
        assert!(
            debris_layer
                .primitives
                .iter()
                .any(|primitive| matches!(primitive, RenderPrimitive::Polygon(_)))
        );
    }

    #[test]
    fn step_spawns_asteroids_deterministically_from_seed() {
        let mut first = init_deathmatch();
        let mut replay = init_deathmatch();
        let mut different = SpacewarsScenario::init(SpacewarsConfig::deathmatch(), 124);

        step(&mut first, &[]);
        step(&mut replay, &[]);
        step(&mut different, &[]);

        assert_eq!(first.debris.len(), 1);
        assert_eq!(first.debris, replay.debris);
        assert_ne!(first.debris, different.debris);

        let asteroid = first.debris[0];
        let universe_radius = first.config.universe_radius as f32;
        assert_eq!(asteroid.kind, DebrisKind::Asteroid);
        assert_close(
            asteroid
                .position
                .distance_to(universe_center(universe_radius)),
            universe_radius * ASTEROID_SPAWN_RADIUS_FACTOR,
        );
        assert!((DEBRIS_GRIT_RADIUS.0..=DEBRIS_BOULDER_RADIUS.1).contains(&asteroid.radius));
        assert!(asteroid.velocity.length() <= ASTEROID_MAX_SPEED);
        assert_eq!(asteroid.damage_scalar, ASTEROID_DAMAGE_SCALAR);
        assert!(!asteroid.dead);
    }

    #[test]
    fn natural_debris_is_mostly_grit_with_the_occasional_rock() {
        let classes = [
            DEBRIS_GRIT_RADIUS,
            DEBRIS_PEBBLE_RADIUS,
            DEBRIS_ROCK_RADIUS,
            DEBRIS_BOULDER_RADIUS,
        ];
        let mut rng = seeded_rng(0xDEB2_15);
        let mut counts = [0usize; 4];
        for _ in 0..20_000 {
            let radius = DebrisScale::NATURAL.radius(&mut rng);
            let class = classes
                .iter()
                .position(|(low, high)| (*low..=*high).contains(&radius))
                .expect("a radius within the classes");
            counts[class] += 1;
        }
        let shares = counts.map(|count| count as f32 / 20_000.0);
        for (share, expected, tolerance) in [
            (shares[0], 0.75, 0.02),
            (shares[1], 0.17, 0.02),
            (shares[2], 0.06, 0.01),
            (shares[3], 0.02, 0.01),
        ] {
            assert!((share - expected).abs() < tolerance, "{counts:?}");
        }
        for _ in 0..2_000 {
            assert!(DebrisScale::LIGHT.radius(&mut rng) <= DEBRIS_PEBBLE_RADIUS.1);
        }
        let boulders = (0..2_000)
            .filter(|_| DebrisScale::HEAVY.radius(&mut rng) >= DEBRIS_BOULDER_RADIUS.0)
            .count();
        assert!(boulders > 160, "{boulders}");
    }

    #[test]
    fn asteroid_spawn_respects_zero_probability() {
        let mut config = SpacewarsConfig::deathmatch();
        config.asteroid_probability_per_sec = 0.0;
        let mut state = SpacewarsScenario::init(config, 123);

        step(&mut state, &[]);

        assert!(state.debris.is_empty());
    }

    #[test]
    fn asteroid_spawn_respects_live_asteroid_cap() {
        let mut config = SpacewarsConfig::deathmatch();
        config.asteroid_probability_per_sec = 1000.0;
        let mut state = SpacewarsScenario::init(config, 123);
        let center = universe_center(state.config.universe_radius as f32);
        state.debris = (0..MAX_ASTEROIDS)
            .map(|_| {
                DebrisState::new(
                    DebrisKind::Asteroid,
                    center,
                    Vec2::ZERO,
                    DEBRIS_GRIT_RADIUS.0,
                    ASTEROID_DAMAGE_SCALAR,
                    Color::DIM_GREY,
                )
            })
            .collect();

        spawn_random_asteroid(&mut state, 1.0 / 60.0);

        assert_eq!(asteroid_count(&state), MAX_ASTEROIDS);
        assert_eq!(state.debris.len(), MAX_ASTEROIDS);
    }

    #[test]
    fn asteroid_gravity_runs_every_seventh_frame() {
        let mut config = SpacewarsConfig::deathmatch();
        config.asteroid_probability_per_sec = 0.0;
        let mut state = SpacewarsScenario::init(config, 123);
        let body_radius = 10.0;
        let body_mass = body_mass(body_radius);
        let debris_position = universe_center(state.config.universe_radius as f32);
        state.sun = Some(SunState {
            position: debris_position + Vec2::new(100.0, 0.0),
            radius: body_radius,
            mass: body_mass,
            color: Color::YELLOW,
        });
        state.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            debris_position,
            Vec2::ZERO,
            5.0,
            ASTEROID_DAMAGE_SCALAR,
            Color::DIM_GREY,
        ));

        step(&mut state, &[]);
        let expected_velocity =
            Vec2::X * gravity_acceleration_attracted_to(body_mass, 100.0, ASTEROID_GRAVITY_SCALE);
        assert_vec_close(state.debris[0].velocity, expected_velocity);

        step(&mut state, &[]);

        assert_vec_close(state.debris[0].velocity, expected_velocity);
    }

    #[test]
    fn debris_body_collision_bounces_and_applies_original_damage_pair() {
        let mut state = init_deathmatch();
        state.sun = Some(SunState {
            position: Vec2::ZERO,
            radius: 10.0,
            mass: 0.0,
            color: Color::YELLOW,
        });
        state.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            Vec2::new(12.0, 0.0),
            Vec2::new(-20.0, 0.0),
            5.0,
            ASTEROID_DAMAGE_SCALAR,
            Color::DIM_GREY,
        ));
        let start_life = state.debris[0].life;

        let collisions = resolve_debris_body_collisions(&mut state);

        assert_eq!(
            collisions,
            vec![DebrisBodyCollision {
                debris: 0,
                body: BodyId::Sun,
            }]
        );
        assert_eq!(state.debris[0].position, Vec2::new(15.0, 0.0));
        assert_eq!(state.debris[0].velocity, Vec2::new(10.0, 0.0));
        assert_close(
            state.debris[0].life,
            start_life - 10.0 * DEBRIS_BODY_DAMAGE_SCALAR - 10.0 * PLANET_DAMAGE_SCALAR,
        );
    }

    #[test]
    fn cleanup_removes_dead_and_out_of_bounds_debris() {
        let mut state = init_deathmatch();
        let center = universe_center(state.config.universe_radius as f32);
        let mut dead = DebrisState::new(
            DebrisKind::Asteroid,
            center,
            Vec2::ZERO,
            5.0,
            ASTEROID_DAMAGE_SCALAR,
            Color::DIM_GREY,
        );
        dead.dead = true;
        state.debris.push(dead);
        state.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            center + Vec2::new(state.config.universe_radius as f32 + 20.0, 0.0),
            Vec2::ZERO,
            5.0,
            ASTEROID_DAMAGE_SCALAR,
            Color::DIM_GREY,
        ));
        state.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            center,
            Vec2::ZERO,
            5.0,
            ASTEROID_DAMAGE_SCALAR,
            Color::DIM_GREY,
        ));

        remove_finished_debris(&mut state);

        assert_eq!(state.debris.len(), 1);
        assert_eq!(state.debris[0].position, center);
    }

    #[test]
    fn render_frame_contains_world_two_ships_and_labels() {
        let state = init_deathmatch();
        let frame = SpacewarsScenario::render_frame(&state);
        let star_count = state
            .starfield
            .as_ref()
            .expect("deathmatch should create a starfield")
            .stars
            .len();

        let circles = frame
            .layers
            .iter()
            .flat_map(|layer| &layer.primitives)
            .filter(|primitive| matches!(primitive, RenderPrimitive::Circle(_)))
            .count();
        let polygons = frame
            .layers
            .iter()
            .flat_map(|layer| &layer.primitives)
            .filter(|primitive| matches!(primitive, RenderPrimitive::Polygon(_)))
            .count();
        let text = frame
            .layers
            .iter()
            .flat_map(|layer| &layer.primitives)
            .filter(|primitive| matches!(primitive, RenderPrimitive::Text(_)))
            .count();
        let labels = text_values(&frame);

        assert_eq!(frame.camera.center, RenderPoint::new(300.0, 300.0));
        assert_eq!(circles, 3 + star_count);
        assert_eq!(polygons, 18);
        assert_eq!(text, 2);
        assert_eq!(
            labels,
            vec!["Player 1 50.0".to_string(), "Player 2 50.0".to_string()]
        );
    }

    #[test]
    fn render_frame_includes_visible_debris_circle() {
        let mut state = init_deathmatch();
        state.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            Vec2::new(400.0, 450.0),
            Vec2::ZERO,
            5.0,
            0.01,
            Color::WHITE,
        ));

        let frame = SpacewarsScenario::render_frame(&state);
        let debris_layer = frame
            .layers
            .iter()
            .find(|layer| layer.z == DEBRIS_LAYER)
            .expect("asteroid should render on the debris layer");
        let circles = frame
            .layers
            .iter()
            .flat_map(|layer| &layer.primitives)
            .filter(|primitive| matches!(primitive, RenderPrimitive::Circle(_)))
            .count();

        let star_count = state
            .starfield
            .as_ref()
            .expect("deathmatch should create a starfield")
            .stars
            .len();

        assert_eq!(circles, 4 + star_count);
        assert_eq!(debris_layer.primitives.len(), 1);
    }

    #[test]
    fn player_cameras_center_on_each_ship_with_equal_zoom() {
        let state = init_deathmatch();
        let player_1 = player_camera(&state, 0);
        let player_2 = player_camera(&state, 1);

        assert_eq!(player_1.center, render_point(state.ships[0].position));
        assert_eq!(player_2.center, render_point(state.ships[1].position));
        assert_eq!(player_1.height, DEFAULT_PLAYER_VIEW_HEIGHT);
        assert_eq!(player_2.height, DEFAULT_PLAYER_VIEW_HEIGHT);
    }

    #[test]
    fn player_cameras_use_configured_per_player_zoom() {
        let mut config = SpacewarsConfig::default();
        config.player_view_heights = [240.0, 640.0];
        let state = SpacewarsScenario::init(config, 0);
        let player_1 = player_camera(&state, 0);
        let player_2 = player_camera(&state, 1);

        assert_eq!(player_1.height, 240.0);
        assert_eq!(player_2.height, 640.0);
    }

    #[test]
    fn zoom_actions_adjust_only_target_player_camera() {
        let mut state = init_deathmatch();
        let initial = state.player_view_heights.clone();
        let step = player_zoom_step(&state.config);

        state.apply_action(SpacewarsAction::ZoomIn { player: 0 });
        state.apply_action(SpacewarsAction::ZoomOut { player: 1 });

        assert_eq!(state.player_view_heights[0], initial[0] - step);
        assert_eq!(state.player_view_heights[1], initial[1] + step);
    }

    #[test]
    fn player_render_frames_use_per_player_cameras() {
        let state = init_deathmatch();
        let frames = SpacewarsScenario::render_player_frames(&state);

        assert_eq!(frames.len(), 2);
        assert_eq!(
            frames[0].camera.center,
            render_point(state.ships[0].position)
        );
        assert_eq!(
            frames[1].camera.center,
            render_point(state.ships[1].position)
        );
        assert_eq!(frames[0].camera.height, DEFAULT_PLAYER_VIEW_HEIGHT);
        assert_eq!(frames[1].camera.height, DEFAULT_PLAYER_VIEW_HEIGHT);
    }

    #[test]
    fn local_play_frames_include_player_views_and_world_overviews() {
        let mut state = init_default(123);
        let player_view_aspect_ratio = 0.75;
        state.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            Vec2::new(100.0, 100.0),
            Vec2::ZERO,
            5.0,
            ASTEROID_DAMAGE_SCALAR,
            Color::DIM_GREY,
        ));
        let frames = SpacewarsScenario::render_local_play_frames(&state, player_view_aspect_ratio);

        assert_eq!(frames.len(), 4);
        assert_eq!(
            frames[0].camera.center,
            render_point(state.ships[0].position)
        );
        assert_eq!(
            frames[1].camera.center,
            render_point(state.ships[1].position)
        );
        assert_eq!(frames[0].camera.height, DEFAULT_PLAYER_VIEW_HEIGHT);
        assert_eq!(frames[1].camera.height, DEFAULT_PLAYER_VIEW_HEIGHT);
        assert_eq!(frames[2].camera.center, RenderPoint::new(1200.0, 1200.0));
        assert_eq!(frames[3].camera, frames[2].camera);
        assert_eq!(text_values(&frames[2]), Vec::<String>::new());
        assert_eq!(text_values(&frames[3]), Vec::<String>::new());
        for (player, frame) in frames[2..].iter().enumerate() {
            assert!(frame.layers.iter().all(|layer| {
                !matches!(layer.z, STARFIELD_LAYER | EXHAUST_LAYER | PARTICLE_LAYER)
            }));
            let debris_layer = frame
                .layers
                .iter()
                .find(|layer| layer.z == DEBRIS_LAYER)
                .expect("overview should retain simplified debris marks");
            assert!(
                debris_layer
                    .primitives
                    .iter()
                    .all(|primitive| matches!(primitive, RenderPrimitive::Circle(_)))
            );
            let view_layer = frame
                .layers
                .iter()
                .find(|layer| layer.z == VIEW_RECTANGLE_LAYER)
                .expect("overview should draw a player view rectangle");
            assert_eq!(view_layer.primitives.len(), 1);
            let RenderPrimitive::Polygon(rectangle) = &view_layer.primitives[0] else {
                panic!("view rectangle should render as a polygon");
            };
            assert_eq!(rectangle.fill, None);
            assert_eq!(
                rectangle.stroke,
                Some(Stroke::new(
                    with_alpha(render_color(state.players[player].color), 0.95),
                    1.5
                ))
            );
            let width = rectangle.points[1].x - rectangle.points[0].x;
            let height = rectangle.points[2].y - rectangle.points[1].y;
            assert_close(width / height, player_view_aspect_ratio);
        }
    }

    #[test]
    fn raster_local_play_frames_use_simplified_overviews() {
        let state = SpacewarsScenario::init_benchmark(123);
        let frames = SpacewarsScenario::render_raster_local_play_frames(&state, 0.75);

        assert_eq!(frames.len(), 4);
        assert_eq!(text_values(&frames[0]), Vec::<String>::new());
        assert_eq!(text_values(&frames[1]), Vec::<String>::new());
        for frame in &frames[2..] {
            assert!(frame.layers.iter().all(|layer| {
                !matches!(layer.z, STARFIELD_LAYER | EXHAUST_LAYER | PARTICLE_LAYER)
            }));
            assert!(text_values(frame).is_empty());
            assert!(
                frame
                    .layers
                    .iter()
                    .flat_map(|layer| &layer.primitives)
                    .any(|primitive| matches!(primitive, RenderPrimitive::Circle(_))),
                "simplified overview should retain circular body/debris marks"
            );
        }
    }

    #[test]
    fn render_frame_draws_starfield_behind_world() {
        let state = init_deathmatch();
        let star_count = state
            .starfield
            .as_ref()
            .expect("deathmatch should create a starfield")
            .stars
            .len();
        let frame = SpacewarsScenario::render_frame(&state);
        let starfield_layer = frame
            .layers
            .iter()
            .find(|layer| layer.z == STARFIELD_LAYER)
            .expect("starfield should render on its own layer");

        assert_eq!(
            frame.ordered_layers().first().map(|layer| layer.z),
            Some(STARFIELD_LAYER)
        );
        assert_eq!(starfield_layer.primitives.len(), star_count);
        assert!(
            starfield_layer
                .primitives
                .iter()
                .all(|primitive| matches!(primitive, RenderPrimitive::Circle(_)))
        );
    }

    #[test]
    fn render_frame_contains_default_sun_and_planets() {
        let state = init_default(123);
        let frame = SpacewarsScenario::render_frame(&state);
        let star_count = state
            .starfield
            .as_ref()
            .expect("default config should create a starfield")
            .stars
            .len();

        let circles = frame
            .layers
            .iter()
            .flat_map(|layer| &layer.primitives)
            .filter(|primitive| matches!(primitive, RenderPrimitive::Circle(_)))
            .count();
        let polygons = polygon_primitive_count(&frame);

        assert_eq!(frame.camera.center, RenderPoint::new(1200.0, 1200.0));
        assert_eq!(circles, 4 + state.planets.len() + star_count);
        assert_eq!(polygons, 18 + state.planets.len());
    }

    #[test]
    fn rapier_spacewars_replays_identical_actions_bit_for_bit() {
        let mut first = init_deathmatch_no_asteroids();
        let mut replay = init_deathmatch_no_asteroids();

        for tick in 0..120 {
            let mut actions = vec![
                SpacewarsAction::set_thrust(0, 1.0),
                SpacewarsAction::set_thrust(1, 1.0),
            ];
            if tick % 4 < 2 {
                actions.push(SpacewarsAction::set_turn(0, 1.0));
                actions.push(SpacewarsAction::set_turn(1, -1.0));
            } else {
                actions.push(SpacewarsAction::set_turn(0, -1.0));
                actions.push(SpacewarsAction::set_turn(1, 1.0));
            }
            if tick % 30 == 0 {
                actions.push(SpacewarsAction::set_cannon(0, true));
                actions.push(SpacewarsAction::set_cannon(1, true));
            }

            step(&mut first, &actions);
            step(&mut replay, &actions);

            assert_eq!(first.ships, replay.ships);
            assert_eq!(first.debris, replay.debris);
            assert_eq!(first.ship_collisions, replay.ship_collisions);
            assert_eq!(first.ship_debris_collisions, replay.ship_debris_collisions);
            assert_eq!(first.debris_collisions, replay.debris_collisions);
            assert_eq!(first.debris_body_collisions, replay.debris_body_collisions);
            assert_eq!(first.body_collisions, replay.body_collisions);
            assert_eq!(first.body_impacts, replay.body_impacts);
            assert_eq!(first.spaceport_contacts, replay.spaceport_contacts);
            assert_eq!(
                first.physics.snapshot_bytes(),
                replay.physics.snapshot_bytes()
            );
        }
    }

    #[test]
    fn debris_lifecycle_removes_rapier_body_and_stable_mapping() {
        let mut state = init_deathmatch_no_asteroids();
        let baseline_bodies = state.physics.body_count();
        state.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            Vec2::new(600.0, 600.0),
            Vec2::ZERO,
            5.0,
            ASTEROID_DAMAGE_SCALAR,
            Color::DIM_GREY,
        ));

        step(&mut state, &[]);
        assert_eq!(state.physics.body_count(), baseline_bodies + 1);
        assert_ne!(state.debris[0].physics_id, 0);

        let removed_id = state.debris[0].physics_id;
        state.debris[0].dead = true;
        step(&mut state, &[]);

        assert_eq!(state.physics.body_count(), baseline_bodies);
        assert!(
            state
                .debris
                .iter()
                .all(|debris| debris.physics_id != removed_id)
        );
        assert_eq!(state.last_step_metrics.removed, 1);
    }

    #[test]
    fn debris_lifecycle_reports_simultaneous_addition_and_removal() {
        let mut state = init_deathmatch_no_asteroids();
        state.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            Vec2::new(600.0, 600.0),
            Vec2::ZERO,
            5.0,
            ASTEROID_DAMAGE_SCALAR,
            Color::DIM_GREY,
        ));
        step(&mut state, &[]);

        state.debris[0].dead = true;
        state.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            Vec2::new(800.0, 800.0),
            Vec2::ZERO,
            5.0,
            ASTEROID_DAMAGE_SCALAR,
            Color::DIM_GREY,
        ));
        step(&mut state, &[]);

        assert_eq!(state.last_step_metrics.added, 1);
        assert_eq!(state.last_step_metrics.removed, 1);
    }

    #[test]
    fn owned_planet_deploys_rover_into_canonical_physics_and_gravity() {
        let mut state = init_rover_world(123);
        let planet = largest_rover_planet(&state);
        let baseline_bodies = state.physics.body_count();

        step(&mut state, &[]);
        let baseline_gravity_targets = state.last_step_metrics.gravity.target_count;
        assert!(state.rovers.is_empty());

        state.planets[planet].owner_id = Some(0);
        step(&mut state, &[]);

        assert!(state.rovers.is_empty());
        assert_eq!(state.rover_builds[planet].owner_id, Some(0));
        assert_close(
            state.rover_builds[planet].progress,
            1.0 / 60.0 / ROVER_BUILD_SECS,
        );
        assert_eq!(state.physics.body_count(), baseline_bodies);

        state.rover_builds[planet].progress = 1.0;
        step(&mut state, &[]);

        assert_eq!(state.rovers.len(), 1);
        assert_eq!(
            state.rovers[0],
            RoverState::new(planet as u64, planet, 0, 2)
        );
        assert_eq!(state.rover_builds[planet].progress, 1.0);
        assert!(SpacewarsScenario::observe_rover(&state, planet as u64).is_some());
        assert_eq!(state.physics.body_count(), baseline_bodies + 3);
        assert_eq!(
            state.last_step_metrics.gravity.target_count,
            baseline_gravity_targets + 4
        );
    }

    #[test]
    fn planets_below_rover_size_threshold_do_not_deploy_one() {
        let mut state = init_rover_world(123);
        let planet = largest_rover_planet(&state);
        state.planets[planet].radius = ROVER_MIN_PLANET_RADIUS - 0.01;
        state.planets[planet].mass = body_mass(state.planets[planet].radius);
        state.planets[planet].owner_id = Some(0);

        step(&mut state, &[]);

        assert!(state.rovers.is_empty());
    }

    #[test]
    fn rover_is_replaced_on_capture_and_removed_when_planet_becomes_unowned() {
        let mut state = init_rover_world(123);
        let planet = largest_rover_planet(&state);
        let baseline_bodies = state.physics.body_count();
        deploy_rover_on_next_step(&mut state, planet, 0);
        assert_eq!(state.physics.body_count(), baseline_bodies + 3);

        state.planets[planet].owner_id = Some(1);
        step(&mut state, &[]);

        assert!(state.rovers.is_empty());
        assert_eq!(state.rover_builds[planet].owner_id, Some(1));
        assert!(state.rover_builds[planet].progress > 0.0);
        assert!(state.rover_builds[planet].progress < 1.0);
        assert_eq!(state.debris.len(), 6);
        assert_eq!(state.physics.body_count(), baseline_bodies + 6);
        assert!(SpacewarsScenario::observe_rover(&state, planet as u64).is_none());

        state.rover_builds[planet].progress = 1.0;
        step(&mut state, &[]);

        assert_eq!(state.rovers.len(), 1);
        assert_eq!(state.rovers[0].id, planet as u64);
        assert_eq!(state.rovers[0].owner_id, 1);
        assert_eq!(state.rovers[0].deployed_tick, 2);
        assert_eq!(state.physics.body_count(), baseline_bodies + 9);
        assert!(SpacewarsScenario::observe_rover(&state, planet as u64).is_some());

        state.planets[planet].owner_id = None;
        step(&mut state, &[]);

        assert!(state.rovers.is_empty());
        assert!(SpacewarsScenario::observe_rover(&state, planet as u64).is_none());
        assert_eq!(state.debris.len(), 12);
        assert_eq!(state.physics.body_count(), baseline_bodies + 12);
    }

    #[test]
    fn rover_patrol_stays_attached_to_moving_spinning_planet() {
        let mut state = init_rover_world(123);
        let planet_index = largest_rover_planet(&state);
        deploy_rover_on_next_step(&mut state, planet_index, 0);

        let start_planet = state.planets[planet_index];
        let start = SpacewarsScenario::observe_rover(&state, planet_index as u64)
            .expect("deployed rover should be observable");
        let start_offset = start.chassis_position - start_planet.position;
        let mut previous_surface_angle =
            start_offset.y.atan2(start_offset.x) - start_planet.wrapper_angle;
        let mut accumulated_surface_travel = 0.0_f32;
        let mut grounded_ticks = 0;
        let mut controlled_ticks = 0;
        let mut minimum_radial_distance = f32::INFINITY;
        let mut maximum_radial_distance = 0.0_f32;

        for _ in 0..600 {
            step(&mut state, &[]);
            let planet = state.planets[planet_index];
            let observation = SpacewarsScenario::observe_rover(&state, planet_index as u64)
                .expect("active rover should remain observable");
            let radial_distance = observation.chassis_position.distance_to(planet.position);
            minimum_radial_distance = minimum_radial_distance.min(radial_distance);
            maximum_radial_distance = maximum_radial_distance.max(radial_distance);
            grounded_ticks += usize::from(observation.grounded_wheels > 0);
            controlled_ticks += usize::from(
                state.rovers[0].intent.throttle.abs() > 0.01 || state.rovers[0].intent.brake,
            );
            let offset = observation.chassis_position - planet.position;
            let surface_angle = offset.y.atan2(offset.x) - planet.wrapper_angle;
            let angle_delta = (surface_angle - previous_surface_angle + core::f32::consts::PI)
                .rem_euclid(core::f32::consts::TAU)
                - core::f32::consts::PI;
            accumulated_surface_travel += angle_delta.abs();
            previous_surface_angle = surface_angle;
        }

        let end_planet = state.planets[planet_index];
        let surface_radius = end_planet.radius * BODY_BOUNDS_RADIUS_SCALE;

        assert!(
            minimum_radial_distance > surface_radius - 3.0,
            "rover sank below planet surface: minimum {minimum_radial_distance}, surface {surface_radius}"
        );
        assert!(
            maximum_radial_distance < surface_radius + 15.0,
            "rover drifted away from planet: maximum {maximum_radial_distance}, surface {surface_radius}"
        );
        assert!(grounded_ticks > 500, "rover should remain grounded");
        assert!(
            controlled_ticks > 500,
            "patrol should keep driving or braking the rover"
        );
        assert!(
            accumulated_surface_travel > 0.05,
            "patrol should travel around the planet surface"
        );
    }

    #[test]
    fn rover_deployment_and_patrol_replay_bit_for_bit() {
        let mut first = init_rover_world(123);
        let mut replay = init_rover_world(123);
        let planet = largest_rover_planet(&first);
        deploy_rover_on_next_step(&mut first, planet, 0);
        deploy_rover_on_next_step(&mut replay, planet, 0);

        for _ in 0..180 {
            step(&mut first, &[]);
            step(&mut replay, &[]);

            assert_eq!(first.rovers, replay.rovers);
            assert_eq!(
                SpacewarsScenario::observe_rover(&first, planet as u64),
                SpacewarsScenario::observe_rover(&replay, planet as u64)
            );
            assert_eq!(
                first.physics.snapshot_bytes(),
                replay.physics.snapshot_bytes()
            );
        }
    }

    #[test]
    fn rover_build_progress_is_deterministic_and_only_deploys_when_complete() {
        let mut state = init_rover_world(123);
        let planet = largest_rover_planet(&state);
        state.planets[planet].owner_id = Some(0);

        for _ in 0..359 {
            reconcile_rover_deployments(&mut state, 1.0 / 60.0);
        }

        assert!(state.rovers.is_empty());
        assert!(state.rover_builds[planet].progress < 1.0);

        reconcile_rover_deployments(&mut state, 1.0 / 60.0);
        assert_eq!(state.rover_builds[planet].progress, 1.0);
        assert_eq!(
            state.rovers,
            vec![RoverState::new(planet as u64, planet, 0, 0)]
        );
    }

    #[test]
    fn rover_build_progress_is_visible_before_deployment() {
        let mut state = init_rover_world(123);
        let planet = largest_rover_planet(&state);
        state.planets[planet].owner_id = Some(0);
        step(&mut state, &[]);

        let player_frame = SpacewarsScenario::render_frame(&state);
        let rover_layer = player_frame
            .layers
            .iter()
            .find(|layer| layer.z == ROVER_LAYER)
            .expect("player view should show rover construction");
        assert_eq!(rover_layer.primitives.len(), 3);
        assert_eq!(
            rover_layer
                .primitives
                .iter()
                .filter(|primitive| matches!(primitive, RenderPrimitive::Circle(_)))
                .count(),
            1
        );
        assert_eq!(
            rover_layer
                .primitives
                .iter()
                .filter(|primitive| matches!(primitive, RenderPrimitive::Line(_)))
                .count(),
            2
        );

        let overview = render_overview_state(&state, 0, 0.75);
        let overview_layer = overview
            .layers
            .iter()
            .find(|layer| layer.z == ROVER_LAYER)
            .expect("overview should show rover construction");
        assert_eq!(overview_layer.primitives.len(), 1);
        let RenderPrimitive::Circle(mark) = &overview_layer.primitives[0] else {
            panic!("overview construction marker should be circular");
        };
        assert!(mark.radius >= ROVER_OVERVIEW_RADIUS * 0.5);
        assert!(mark.radius < ROVER_OVERVIEW_RADIUS);
    }

    #[test]
    fn laser_damages_and_destroys_rover_then_restarts_construction() {
        let mut state = init_rover_world(123);
        let planet = largest_rover_planet(&state);
        deploy_rover_on_next_step(&mut state, planet, 0);
        let rover_id = state.rovers[0].id;
        let snapshot = state
            .physics
            .rover_snapshot(&state.rovers[0])
            .expect("deployed rover should have physics");
        let radial = (snapshot.chassis.position - state.planets[planet].position).normalized();
        let origin = snapshot.chassis.position + radial * 20.0;
        let beam = LaserBeamState {
            head: origin,
            tail: origin - radial * 40.0,
            direction: -radial,
        };
        state.ships[1].laser_beam = Some(beam);
        let initial_life = state.rovers[0].life;

        let hits = resolve_laser_hits(&mut state, &[]);

        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].target, LaserTarget::Rover(rover_id));
        assert!(hits[0].damage > 0.0);
        assert_close(state.rovers[0].life, initial_life - hits[0].damage);
        assert!(!state.rovers[0].dead);

        state.rovers[0].life = hits[0].damage * 0.5;
        state.ships[1].laser_beam = Some(beam);
        let hits = resolve_laser_hits(&mut state, &[]);
        assert_eq!(hits[0].target, LaserTarget::Rover(rover_id));
        assert!(state.rovers[0].dead);

        handle_rover_deaths(&mut state);

        assert!(state.rovers.is_empty());
        assert_eq!(state.debris.len(), 6);
        assert!(state.debris.iter().all(|debris| {
            debris.kind == DebrisKind::Fragment
                && debris.owner_id == Some(0)
                && debris.spawn_tick == state.tick
        }));
        assert_eq!(state.rover_builds[planet].owner_id, Some(0));
        assert_eq!(state.rover_builds[planet].progress, 0.0);

        step(&mut state, &[]);
        assert!(state.rovers.is_empty());
        assert!(state.rover_builds[planet].progress > 0.0);
        state.rover_builds[planet].progress = 1.0;
        step(&mut state, &[]);

        assert_eq!(state.rovers.len(), 1);
        assert_eq!(state.rovers[0].id, rover_id);
        assert_eq!(state.rovers[0].life, ROVER_LIFE_MAX);
        assert!(!state.rovers[0].dead);
    }

    #[test]
    fn a_shell_contact_without_a_shot_charges_nothing() {
        let mut state = init_rover_world(123);
        let planet = largest_rover_planet(&state);
        deploy_rover_on_next_step(&mut state, planet, 0);
        let rover = state.rovers[0];
        let rover_position = state
            .physics
            .rover_snapshot(&rover)
            .expect("deployed rover should have physics")
            .chassis
            .position;
        state.debris.push(DebrisState::new_shell(
            1,
            state.tick.saturating_sub(1),
            rover_position + Vec2::X * 20.0,
            -Vec2::X * CANNON_SHELL_SPEED,
            0.0,
        ));
        // The shell has a body, but no shot carries it.
        let _ = reconcile_physics(&mut state, 1.0 / 60.0);
        let shell = state.debris[0].physics_id;
        assert_ne!(shell, 0);
        assert!(!state.debris[0].shot);
        let ship_life = state.ships[0].life;
        let contact = |a| MechanicalContact {
            a,
            b: MechanicalEntity::Debris(shell),
            point: Some(rover_position),
            normal: Vec2::X,
            impulse_magnitude: 2_000.0,
            closing_speed: 100.0,
            started: true,
        };
        let masses = DebrisMasses::before_damage(&state.debris);

        resolve_physics_collisions(
            &mut state,
            &[
                contact(MechanicalEntity::Rover(rover.id)),
                contact(MechanicalEntity::Ship(0)),
            ],
            &BTreeSet::new(),
            &masses,
        );

        // A shell's hit is its shot's, so however hard the contact pushes, it
        // costs nothing and records nothing.
        assert!(state.rover_debris_collisions.is_empty());
        assert!(state.ship_debris_collisions.is_empty());
        assert_eq!(state.rovers[0].life, rover.life);
        assert_eq!(state.ships[0].life, ship_life);
        assert_eq!(state.debris[0].life, 1.0);
    }

    #[test]
    fn a_shot_that_charges_a_ship_nothing_still_sparks_as_a_shell_did() {
        let mut state = init_rover_world(123);
        let ship_position = state.ships[1].position;
        let mut shell = DebrisState::new_shell(
            0,
            state.tick.saturating_sub(1),
            ship_position + Vec2::X * 20.0,
            -Vec2::X * CANNON_SHELL_SPEED,
            0.0,
        );
        shell.inertial_mass = Some(weapons::ROUND_MASS);
        state.debris.push(shell);
        let _ = reconcile_physics(&mut state, 1.0 / 60.0);
        let shell = state.debris[0].physics_id;
        // The shot stopped on ship 1 uncharged, as protection or a pod outside
        // a match would leave it.
        state.shot_hits.insert(
            shell,
            shots::ShotHit {
                target: MechanicalEntity::Ship(1),
                health: 0.0,
            },
        );
        let impulse = 30.0;
        let speed = impact_speed(impulse, state.ships[1].mass(), Some(state.debris[0].mass()));
        let life = state.ships[1].life;
        let particles = state.particles.len();
        let masses = DebrisMasses::before_damage(&state.debris);

        resolve_physics_collisions(
            &mut state,
            &[MechanicalContact {
                a: MechanicalEntity::Ship(1),
                b: MechanicalEntity::Debris(shell),
                point: Some(ship_position),
                normal: Vec2::X,
                impulse_magnitude: impulse,
                closing_speed: 100.0,
                started: true,
            }],
            &BTreeSet::new(),
            &masses,
        );

        // The hit costs nothing and still counts, and its sparks are the old
        // shell's: its damage was a tenth of the impact speed.
        assert_eq!(state.ships[1].life, life);
        assert!(state.ship_debris_collisions.iter().any(|c| c.ship == 1));
        assert_eq!(
            state.particles.len() - particles,
            (speed * 0.1 * 10.0).ceil() as usize
        );
    }

    #[test]
    fn debris_sparks_on_a_body_only_when_it_strikes_it() {
        let mut state = init_rover_world(123);
        let planet = largest_rover_planet(&state);
        let surface = state.planets[planet].position + Vec2::X * state.planets[planet].radius;
        state.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            surface + Vec2::X * 10.0,
            Vec2::ZERO,
            2.0,
            ASTEROID_DAMAGE_SCALAR,
            Color::DIM_GREY,
        ));
        let _ = reconcile_physics(&mut state, 1.0 / 60.0);
        let rock = state.debris[0].physics_id;
        assert_ne!(rock, 0);
        state.particles.clear();
        let masses = DebrisMasses::before_damage(&state.debris);
        let sparks = |started: bool, closing_speed: f32| {
            let mut state = state.clone();
            resolve_physics_collisions(
                &mut state,
                &[MechanicalContact {
                    a: MechanicalEntity::Body(BodyId::Planet(planet)),
                    b: MechanicalEntity::Debris(rock),
                    point: Some(surface),
                    normal: Vec2::X,
                    // As hard as a lasting contact pushed an asteroid sunk
                    // into a planet in a bot match.
                    impulse_magnitude: 2_400.0,
                    closing_speed,
                    started,
                }],
                &BTreeSet::new(),
                &masses,
            );
            assert_eq!(state.debris_body_collisions.len(), 1);
            state.particles.len()
        };

        // A strike at 25 m/s sparks as 1.5 damage, five particles a point,
        // rounded up.
        assert_eq!(sparks(true, 25.0), 8);
        // A contact that starts without closing, or that goes on, makes none,
        // however hard its impulse.
        assert_eq!(sparks(true, 0.0), 0);
        assert_eq!(sparks(false, 0.0), 0);
        assert_eq!(sparks(false, 25.0), 0);
    }

    #[test]
    fn an_asteroid_broken_earlier_in_the_step_strikes_a_rover_as_hard_as_a_whole_one() {
        let mut state = init_rover_world(123);
        let planet = largest_rover_planet(&state);
        deploy_rover_on_next_step(&mut state, planet, 0);
        let rover = state.rovers[0];
        let rover_position = state
            .physics
            .rover_snapshot(&rover)
            .expect("deployed rover should have physics")
            .chassis
            .position;
        state.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            rover_position + Vec2::X * 20.0,
            -Vec2::X * 100.0,
            5.0,
            ASTEROID_DAMAGE_SCALAR,
            Color::DIM_GREY,
        ));
        let _ = reconcile_physics(&mut state, 1.0 / 60.0);
        let rock = state.debris[0].physics_id;
        let rover_mass = state.physics.rover_total_mass(&rover).unwrap();
        let rock_mass = state.debris[0].mass();
        // About what a 100 u/s strike that bounces straight back gives.
        let impulse = 2.0 * 100.0 * rover_mass * rock_mass / (rover_mass + rock_mass);
        let masses = DebrisMasses::before_damage(&state.debris);
        let strike = |mut state: SpacewarsState| {
            resolve_physics_collisions(
                &mut state,
                &[MechanicalContact {
                    a: MechanicalEntity::Rover(rover.id),
                    b: MechanicalEntity::Debris(rock),
                    point: Some(rover_position),
                    normal: Vec2::X,
                    impulse_magnitude: impulse,
                    closing_speed: 100.0,
                    started: true,
                }],
                &BTreeSet::new(),
                &masses,
            );
            state.rovers[0].life
        };
        let whole = strike(state.clone());
        assert!(whole < rover.life);
        // As a beam that breaks the rock earlier in the step would.
        let fatal = state.debris[0].life_max;
        damage_debris(&mut state, 0, fatal, -Vec2::X, 0x1A5E_0000);
        assert!(state.debris[0].dead);
        assert_eq!(strike(state), whole);
    }

    #[test]
    fn armed_shell_reaches_rover_through_rapier_contact_pipeline() {
        let mut state = init_rover_world(123);
        let planet = largest_rover_planet(&state);
        deploy_rover_on_next_step(&mut state, planet, 0);
        let rover = state.rovers[0];
        let snapshot = state
            .physics
            .rover_snapshot(&rover)
            .expect("deployed rover should have physics");
        let radial = (snapshot.chassis.position - state.planets[planet].position).normalized();
        state.debris.push(DebrisState::new_shell(
            1,
            state.tick.saturating_sub(1),
            snapshot.chassis.position + radial * 12.0,
            -radial * CANNON_SHELL_SPEED,
            0.0,
        ));

        let mut collision = None;
        for _ in 0..6 {
            step(&mut state, &[]);
            if let Some(hit) = state.rover_debris_collisions.first().copied() {
                collision = Some(hit);
                break;
            }
        }

        assert_eq!(
            collision,
            Some(RoverDebrisCollision {
                rover: rover.id,
                debris: 0,
            })
        );
        assert!(
            state.rovers.is_empty(),
            "a direct cannon hit should be lethal"
        );
        assert_eq!(state.rover_builds[planet].progress, 0.0);
    }

    #[test]
    fn rover_has_detailed_player_rendering_and_simplified_overview_mark() {
        let mut state = init_rover_world(123);
        let planet = largest_rover_planet(&state);
        deploy_rover_on_next_step(&mut state, planet, 0);
        let owner_color = render_color(state.players[0].color);

        let player_frame = SpacewarsScenario::render_frame(&state);
        let rover_layer = player_frame
            .layers
            .iter()
            .find(|layer| layer.z == ROVER_LAYER)
            .expect("player view should render the rover");
        assert_eq!(rover_layer.primitives.len(), 9);
        assert_eq!(
            rover_layer
                .primitives
                .iter()
                .filter(|primitive| matches!(primitive, RenderPrimitive::Circle(_)))
                .count(),
            2
        );
        assert_eq!(
            rover_layer
                .primitives
                .iter()
                .filter(|primitive| matches!(primitive, RenderPrimitive::Line(_)))
                .count(),
            6
        );
        assert_eq!(
            rover_layer
                .primitives
                .iter()
                .filter(|primitive| matches!(primitive, RenderPrimitive::Polygon(_)))
                .count(),
            1
        );

        let overview = render_overview_state(&state, 0, 0.75);
        let overview_layer = overview
            .layers
            .iter()
            .find(|layer| layer.z == ROVER_LAYER)
            .expect("overview should retain a rover mark");
        assert_eq!(overview_layer.primitives.len(), 1);
        let RenderPrimitive::Circle(mark) = &overview_layer.primitives[0] else {
            panic!("overview rover should be a simple circular mark");
        };
        assert_eq!(mark.radius, ROVER_OVERVIEW_RADIUS);
        assert_eq!(mark.fill, Some(Fill::new(owner_color)));
        assert_eq!(mark.stroke, Some(Stroke::new(RenderColor::WHITE, 0.75)));
    }

    #[test]
    fn ship_observation_uses_actor_local_coordinates_and_typed_identity() {
        let mut config = SpacewarsConfig::deathmatch();
        config.asteroid_probability_per_sec = 0.0;
        let state = SpacewarsScenario::init(config, 19);

        let p1 = SpacewarsScenario::observe_ship(
            &state,
            PlayerId::PLAYER_1,
            ShipSensorProfile::FullMapRadar,
        )
        .unwrap();
        let p2 = SpacewarsScenario::observe_ship(
            &state,
            PlayerId::PLAYER_2,
            ShipSensorProfile::FullMapRadar,
        )
        .unwrap();

        assert_eq!(p1.actor, PlayerId::PLAYER_1);
        assert_eq!(p1.own_ship.id, PlayerId::PLAYER_1);
        assert_eq!(p1.opponent.unwrap().id, PlayerId::PLAYER_2);
        assert_vec_close(p1.opponent.unwrap().local_position, Vec2::new(0.0, 50.0));
        assert_vec_close(p2.opponent.unwrap().local_position, Vec2::new(0.0, -50.0));
        assert_eq!(p1.own_ship.local_velocity, Vec2::ZERO);
        assert_eq!(p1.sensor_profile, ShipSensorProfile::FullMapRadar);
    }

    #[test]
    fn ship_observation_bounds_and_deterministically_orders_tactical_hazards() {
        let mut config = SpacewarsConfig::deathmatch();
        config.asteroid_probability_per_sec = 0.0;
        let mut state = SpacewarsScenario::init(config, 23);
        let origin = state.ships[0].position;
        state.debris = (0..(SHIP_SENSOR_MAX_HAZARDS + 12))
            .map(|index| {
                let mut debris = DebrisState::new(
                    DebrisKind::Asteroid,
                    origin + Vec2::new(0.0, (index + 1) as f32),
                    Vec2::ZERO,
                    1.0,
                    ASTEROID_DAMAGE_SCALAR,
                    Color::DIM_GREY,
                );
                debris.physics_id = 10_000 - index as u64;
                debris
            })
            .collect();

        let observation = SpacewarsScenario::observe_ship(
            &state,
            PlayerId::PLAYER_1,
            ShipSensorProfile::FullMapRadar,
        )
        .unwrap();

        assert_eq!(observation.hazards.len(), SHIP_SENSOR_MAX_HAZARDS);
        assert!(observation.hazards.windows(2).all(|pair| {
            pair[0].local_position.length_squared() <= pair[1].local_position.length_squared()
        }));
        assert_eq!(observation.hazards[0].id.value(), 10_000);
        assert_eq!(
            observation.hazards.last().unwrap().id.value(),
            10_000 - (SHIP_SENSOR_MAX_HAZARDS - 1) as u64
        );
    }

    #[test]
    fn ship_observation_derives_a_rigidly_moving_spaceport_approach() {
        let mut state = init_default(29);
        state.planets[0].wrapper_angle = 0.73;
        state.planets[0].wrapper_omega = -0.41;
        let ship = &state.ships[0];
        let planet = &state.planets[0];
        let frame = ShipObservationFrame::new(ship);
        let clearance = 23.0;
        let world_outward = (spaceport_docking_anchor(planet) - planet.position).normalized();
        let world_position = planet.position + world_outward * (planet.radius + clearance);
        let expected_position = frame.position(world_position);
        let expected_velocity =
            frame.vector(planet_surface_velocity(planet, world_position) - ship.velocity);

        let observation = SpacewarsScenario::observe_ship(
            &state,
            PlayerId::PLAYER_1,
            ShipSensorProfile::FullMapRadar,
        )
        .unwrap();
        let approach = observation.planets[0].spaceport_approach(clearance);

        assert_vec_close(approach.local_position, expected_position);
        assert_vec_close(approach.local_velocity, expected_velocity);
        assert_vec_close(
            approach.local_outward,
            frame.vector(world_outward).normalized(),
        );
        assert_close(
            (approach.local_position - observation.planets[0].local_position).length(),
            planet.radius + clearance,
        );

        let local_outward = Vec2::new(-0.6, 0.8);
        let holding = observation.planets[0].moving_surface_approach(local_outward, clearance);
        let world_outward =
            (frame.right * local_outward.x + frame.forward * local_outward.y).normalized();
        let world_position = planet.position + world_outward * (planet.radius + clearance);
        assert_vec_close(holding.local_position, frame.position(world_position));
        assert_vec_close(
            holding.local_velocity,
            frame.vector(planet_surface_velocity(planet, world_position) - ship.velocity),
        );
    }

    #[test]
    fn ship_observation_v1_round_trips_as_a_standalone_payload() {
        let state = SpacewarsScenario::init(SpacewarsConfig::default(), 37);
        let observation = SpacewarsScenario::observe_ship(
            &state,
            PlayerId::PLAYER_1,
            ShipSensorProfile::FullMapRadar,
        )
        .unwrap();

        let bytes = bincode::serialize(&observation).unwrap();
        let replay: ShipObservationV1 = bincode::deserialize(&bytes).unwrap();

        assert_eq!(replay, observation);
    }
}
