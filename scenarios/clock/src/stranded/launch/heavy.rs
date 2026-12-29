//! Elevated Tier-2 Field Foundry & crewed heavy launch complex
//! (`HeavyPadLaunch`), two-stage physical starship escape out the top of the
//! Clock (`BoosterBurn` -> `StageSeparation` -> `StarshipClimb`), persistent
//! floor monument (`HeavyMonument`), and the retro-braked orbital
//! `RecoveryDrop` that answers a living Clock's Tier-1 beacon rocket
//! (`rockets_launched >= 1`).
//!
//! All heavy hardware is 100% canonical `engine-rapier` + shared Spacewars
//! foundry physics:
//! - `ClockFoundry` (`1.70 m x 0.20 m` crucible hearth bolted to the elevated
//!   trestle via a `HULL` anchor; smelts real `75.0 kg` alloy ingots with
//!   `-30%` suit energy drain and real `current_cuboid_is_clear` bed checks)
//! - `CrawlerSled` (`130 kg` open-throat steel table with curved runners)
//! - `ThrusterSpec::HEAVY` (`135 kg` dry, `14.4 kN`, `2.00 m` exhaust length)
//! - Foundry-forged `TankSpec::HEAVY` (`45 kg` dry, `150 kg` propellant
//!   capacity, `50 kg/s`), fueled by two `75.0 kg` evergreen timber blocks
//! - Foundry-forged `StarshipCore` (`45 kg`, `0.44 m x 0.44 m` square-symmetric
//!   `PayloadStage` bolted atop `HeavyTank` via `Job::PayloadClamp`)
//! - Autonomous `ClockFoundryDriver` + canonical `CrewLauncher` + `CrewedFlight`
//!   + real `FixedJoint` crew harness bolted to `StarshipCore`.
//!
//! Under Clock's uniform `18 m/s^2` gravity, the `3.0 s` Stage-1 heavy booster
//! burn carries the `625.7 -> 475.7 kg` stack to `~33 m` altitude at `+25 m/s`
//! (into the Clock digits). At tank burnout, the pilot releases `core_clamp`
//! with a momentum-conserving separation kick (`-2.5 m/s` on the spent `180 kg`
//! Stage-1 booster + empty tank, `+1.52 m/s` on the `295.7 kg` crewed
//! `StarshipCore`). The spent Stage-1 hull arcs back down onto the Clock floor
//! (`HeavyMonument`) while the forged `StarshipCore` unfolds its seat-colored
//! delta wings and lights its Spacewars-spec `45.0 m/s^2` main drive straight
//! out the top of 4:3, 5:3, and 16:9 Clock frames.

use super::*;
use crate::evergreen::{Cut, Evergreen, PrunableBranch};
use engine_common::{ClockCrewLaunch, ClockCrewLaunchStage};
use engine_material::{Beam, Connection, HULL};
use engine_rapier::{
    navigation::NavigationGoal,
    spaceling::{
        jetpack::Carry,
        joinery::{
            CrawlerSled, CrewedFlight, HeavyLaunchPad, PayloadStage,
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
    tree::{Crosscut, DRAG, LooseWood},
    world::{
        BodyMotion, BodySpec, ColliderId, ColliderMassProperties, ColliderRole, ConnectionSpec,
        JointId, JointRole,
    },
};
use std::f32::consts::FRAC_PI_2;

pub(crate) mod foundry;
pub(crate) use foundry::{
    CANOPY_ELEVATION, CANOPY_HALF, CLOCK_FOUNDRY, CLOCK_FOUNDRY_HALF, CLOCK_FOUNDRY_X,
    CLOCK_ORE_HALF, CLOCK_ORE_INGOTS, CLOCK_ORE_XS, CLOCK_STARSHIP_CORE, ClockCanopy, ClockFoundry,
    ClockFoundryDriver, ClockFoundryRecipe, FoundryPhase, STARSHIP_CORE_HALF, STARSHIP_CORE_MASS,
    insert_starship_core,
};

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
/// `75.0 kg` alloy ingot torch-cut out of Spaceling #1's returned `135.0 kg`
/// spent Stage-1 `HeavyBooster` on the Clock floor.
pub(crate) const SALVAGED_INGOT: PhysicsId =
    PhysicsId::new(canonical::STRANDED_HEAVY_LAUNCH.start + 16);
/// `60.0 kg` charred nozzle/casing remnant left on the Clock floor after
/// stripping `75.0 kg` of reusable alloy (`75 + 60 = 135 kg` conserved).
pub(crate) const BOOSTER_SCRAP: PhysicsId =
    PhysicsId::new(canonical::STRANDED_HEAVY_LAUNCH.start + 17);

/// Height of the heavy rail sills above `layout.floor_y`
/// (`2.20 m > ThrusterSpec::HEAVY.exhaust_length = 2.00 m`).
pub(crate) const HEAVY_DECK_TOP: f32 = 2.20;
pub(crate) const HEAVY_SILL_HALF_Y: f32 = 0.10;
const HEAVY_VENT_HALF: f32 = 0.21;
/// Left span covers the cantilevered gantry, open smelt bay, Field Foundry
/// hearth (`-6.05 m`), and three staged `75 kg` alloy ingots (`-7.30`, `-7.95`, `-8.60`).
const HEAVY_LEFT_OUTER: f32 = 9.10;
const HEAVY_RIGHT_OUTER: f32 = 2.81;
const HEAVY_LEFT_HALF_X: f32 = (HEAVY_LEFT_OUTER - HEAVY_VENT_HALF) * 0.5;
const HEAVY_RIGHT_HALF_X: f32 = (HEAVY_RIGHT_OUTER - HEAVY_VENT_HALF) * 0.5;
const HEAVY_LEFT_CENTER_X: f32 = -HEAVY_VENT_HALF - HEAVY_LEFT_HALF_X;
const HEAVY_RIGHT_CENTER_X: f32 = HEAVY_VENT_HALF + HEAVY_RIGHT_HALF_X;
const HEAVY_PIER_HALF: Vec2 = Vec2::new(0.25, (HEAVY_DECK_TOP - 2.0 * HEAVY_SILL_HALF_Y) * 0.5);
const HEAVY_LEFT_INNER_LEG_X: f32 = -0.75;
const HEAVY_LEFT_MID_LEG_X: f32 = -3.45;
const HEAVY_LEFT_FOUNDRY_LEG_X: f32 = -6.05;
const HEAVY_LEFT_OUTER_LEG_X: f32 = -8.55;
const HEAVY_RIGHT_INNER_LEG_X: f32 = 0.75;
const HEAVY_RIGHT_OUTER_LEG_X: f32 = 2.30;
const GANTRY_PIER_HEIGHT: f32 = 0.56;
const SLED_START_X: f32 = 0.95;
/// Starting pilot offset atop the unanchored Field Foundry hearth.
pub(crate) const HEAVY_START_OFFSET_X: f32 = CLOCK_FOUNDRY_X;
/// Quiet calm ticks after a living Clock's Tier-1 beacon rocket departs before
/// an orbital recovery drop descends to unlock Stage-2 foundry + starship escape.
pub(crate) const BEACON_RESPONSE_DELAY: u64 = 20 * SECOND;
/// Quiet calm ticks a newly stranded spaceling spends on a Clock with an
/// intact standing `HeavyMonument` before calling in a compact orbital
/// resupply pod to recommission the existing spaceport.
pub(crate) const MONUMENT_SURVEY_DELAY: u64 = 15 * SECOND;
/// Open right-trestle apron offset (`+1.65 m` past pad centerline, well clear
/// of the locked `CrawlerSled` centered at `0.0 m`) where an orbital resupply
/// capsule touches down on an existing standing spaceport.
const RESUPPLY_APRON_OFFSET_X: f32 = 1.65;
/// Half-extents of the retro-braked orbital supply capsule (`0.50 m x 0.36 m`).
pub(crate) const RECOVERY_POD_HALF: Vec2 = Vec2::new(0.25, 0.18);
const RECOVERY_POD_MASS: f32 = 0.18;
/// Real Spacewars starship main engine acceleration (`landing::THRUST_ACCELERATION`).
const STARSHIP_THRUST_ACCEL: f32 = 45.0;
/// Stage-1 separation kick imparted downward to the spent `180 kg` lower stage
/// (`m/s`), balanced by an equal-and-opposite upward impulse on the crewed core.
const STAGE_SEPARATION_DV: f32 = 2.5;

/// Hold duration (seconds) to physically re-bolt a sheared heavy trestle
/// floor anchor back into `ARENA_FLOOR`.
const TRESTLE_REPAIR_SECONDS: f32 = 1.0;
/// Hold duration (seconds) to physically unbolt a spent Stage-1 `HeavyTank`
/// from its returned booster before airlifting it back to the spaceport.
const UNCLAMP_SECONDS: f32 = 1.0;
/// Hold duration (seconds) to torch-cut a reusable `75.0 kg` alloy ingot out
/// of the returned `135.0 kg` spent Stage-1 `HeavyBooster` hull.
const BOOSTER_CUT_SECONDS: f32 = 1.5;
/// Real suit energy drain rate (`1/s`) while torch-cutting a spent booster
/// hull (matches `ClockFoundry`'s induction smelting draw).
const BOOSTER_CUT_DRAIN_PER_SEC: f32 = foundry::FOUNDRY_INDUCTION_DRAIN_PER_SEC;
/// Half-extents of the leftover `60.0 kg` charred Stage-1 nozzle remnant.
const BOOSTER_SCRAP_HALF: Vec2 = Vec2::new(0.24, 0.20);
/// Exact remaining mass (`135 kg - 75 kg = 60 kg`) of the cut booster remnant.
const BOOSTER_SCRAP_MASS: f32 = ThrusterSpec::HEAVY.mass - 0.075;
/// Hold duration (seconds) to handsaw a `75.0 kg` heavy-fuel block from a
/// fallen Clock `Evergreen` branch segment (`Evergreen::split_log`).
const TIMBER_CUT_SECONDS: f32 = 1.0;
/// Mass bounds (`t`) for a local `Evergreen` timber block that fills exactly
/// half (`75.0 kg`) of `TankSpec::HEAVY`'s `150.0 kg` propellant capacity.
const FUEL_BLOCK_MIN_MASS: f32 = 0.074;
const FUEL_BLOCK_MAX_MASS: f32 = 0.076;
/// Maximum quiet ticks spent attempting each tank/booster salvage leg before
/// honestly giving up and letting orbital resupply cover the missing hardware.
const SALVAGE_TIMEOUT_TICKS: u64 = 95 * SECOND;
/// Maximum quiet ticks per local `Evergreen` fuel-block harvest leg (allows a
/// full cross-Clock floor relay from an opposite-bank grove).
const TIMBER_SALVAGE_TIMEOUT_TICKS: u64 = 150 * SECOND;

#[derive(Clone, Copy, Debug)]
pub(crate) enum HarvestTimber {
    /// Already-cut `75.0 kg` loose `Evergreen` offcut ready to grip & carry.
    Offcut(LooseWood),
    /// Detached fallen `Evergreen` branch segment ready to crosscut into a
    /// `75.0 kg` fuel block via `Evergreen::split_log`.
    FallenLog { body: BodyId, cut: Crosscut },
    /// Hinged outer leaf-tip `Evergreen` branch (either on a fallen
    /// multi-segment bough on `ARENA_FLOOR` or on a standing established crown)
    /// ready to prune at its base hinge via `Evergreen::prune_branch`.
    PruneBranch(PrunableBranch),
}

#[derive(Default)]
pub(crate) struct MonumentSalvage {
    pub(crate) unclamp_elapsed: f32,
    pub(crate) cut_elapsed: f32,
    pub(crate) hand: Option<Vec2>,
    pub(crate) carry: Option<Carry>,
    pub(crate) carry_target: Option<Vec2>,
    pub(crate) carry_lip_x: f32,
    pub(crate) carry_lip_boost: f32,
    pub(crate) carry_cleared: bool,
    pub(crate) carry_airborne_ticks: u32,
    pub(crate) grip_cooldown: u8,
    pub(crate) elapsed_ticks: u64,
    pub(crate) abandoned: bool,
    pub(crate) booster_elapsed_ticks: u64,
    pub(crate) booster_abandoned: bool,
    pub(crate) timber_cut_target: Option<BodyId>,
    /// `Some(Some(cut))` for a crosscut via `Evergreen::split_log`;
    /// `Some(None)` for a base-hinge pruning cut via `Evergreen::prune_branch`.
    pub(crate) timber_cut_kind: Option<Option<Crosscut>>,
    pub(crate) timber_cut_elapsed: f32,
    pub(crate) timber_cut_hand: Option<Vec2>,
    pub(crate) pending_timber_cut: Option<(BodyId, Option<Crosscut>)>,
    pub(crate) pruned_falling: Option<(BodyId, u64)>,
    pub(crate) pruning_climb: bool,
    pub(crate) prunes_done: u8,
    pub(crate) walk_stall_ticks: u16,
    pub(crate) active_timber: Option<LooseWood>,
    pub(crate) timber_elapsed_ticks: u64,
    pub(crate) timber_abandoned: bool,
}

impl MonumentSalvage {
    pub(crate) fn reset_transient(&mut self) {
        self.unclamp_elapsed = 0.0;
        self.cut_elapsed = 0.0;
        self.hand = None;
        self.carry = None;
        self.carry_target = None;
        self.carry_lip_boost = 0.0;
        self.carry_cleared = false;
        self.carry_airborne_ticks = 0;
        self.pruning_climb = false;
        self.walk_stall_ticks = 0;
        self.reset_timber_cut();
    }

    pub(crate) fn reset_timber_cut(&mut self) {
        self.timber_cut_target = None;
        self.timber_cut_kind = None;
        self.timber_cut_elapsed = 0.0;
        self.timber_cut_hand = None;
        self.pending_timber_cut = None;
    }

    pub(crate) fn cutting(&self) -> bool {
        self.cut_elapsed > 0.0
    }

    pub(crate) fn timber_cut(&self) -> Option<(BodyId, Vec2, f32, Option<Crosscut>)> {
        let log = self.timber_cut_target?;
        let hand = self.timber_cut_hand?;
        let cut = self.timber_cut_kind?;
        let progress = (self.timber_cut_elapsed / TIMBER_CUT_SECONDS).clamp(0.0, 1.0);
        Some((log, hand, progress, cut))
    }

    pub(crate) fn progress(&self) -> f32 {
        if self.cut_elapsed > 0.0 {
            (self.cut_elapsed / BOOSTER_CUT_SECONDS).clamp(0.0, 1.0)
        } else {
            (self.unclamp_elapsed / UNCLAMP_SECONDS).clamp(0.0, 1.0)
        }
    }
}

/// Local `(offset, half_extents)` parts of `HEAVY_LEFT_TRESTLE` relative to its
/// body origin at `(pad_x + HEAVY_LEFT_CENTER_X, floor_y)`.
pub(crate) const HEAVY_LEFT_PARTS: [(Vec2, Vec2); 5] = [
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
            HEAVY_LEFT_MID_LEG_X - HEAVY_LEFT_CENTER_X,
            HEAVY_PIER_HALF.y,
        ),
        HEAVY_PIER_HALF,
    ),
    (
        Vec2::new(
            HEAVY_LEFT_FOUNDRY_LEG_X - HEAVY_LEFT_CENTER_X,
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

/// Pick a clear closed-slab floor site for the `11.3 m` wide heavy foundry &
/// launch complex where both trestle bents bolt onto the same static floor
/// body, clear of the center drain, evergreen trunks, and any excluded sites
/// (e.g. a standing Tier-1 trestle or workshop mill).
pub(crate) fn choose_heavy_pad_x(
    layout: Layout,
    grove: &[crate::evergreen::Evergreen],
    world: &PhysicsWorld,
    avoid_xs: &[f32],
) -> Option<f32> {
    let candidates = [
        -18.0_f32, 22.0, 30.0, -26.0, 38.0, -34.0, 46.0, -42.0, 52.0, -48.0,
    ];
    let min_x = layout.bounds_min.x + layout.frame_width + HEAVY_LEFT_OUTER + 1.2;
    let max_x = layout.bounds_max.x - layout.frame_width - HEAVY_RIGHT_OUTER - 1.2;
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
        let left_edge = x - HEAVY_LEFT_OUTER;
        let right_edge = x + HEAVY_RIGHT_OUTER;
        // Keep the entire heavy trestle span outside the center drain.
        if left_edge < drain + 1.0 && right_edge > -(drain + 1.0) {
            continue;
        }
        // Keep the heavy trestle clear of any Evergreen's 7 m crown radius plus
        // flight clearance (matching `default_pad_x`'s 8.5 m clearance).
        if tree_xs
            .iter()
            .any(|&tx| tx > left_edge - 8.5 && tx < right_edge + 8.5)
        {
            continue;
        }
        if avoid_xs
            .iter()
            .any(|&ax| ax > left_edge - 4.5 && ax < right_edge + 4.5)
        {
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
    StarshipClimb,
    Escaped,
}

/// Active elevated Tier-2 Field Foundry + crewed heavy launch complex and
/// two-stage starship escape state owned by a stranded spaceling while it
/// smelts, assembles, launches, and climbs out the top of the Clock.
pub(crate) struct HeavyPadLaunch {
    pub(crate) pad_x: f32,
    pub(crate) deck_y: f32,
    pub(crate) trestles: [BodyId; 2],
    pub(crate) trestle_pins: [JointId; 2],
    pub(crate) foundry: ClockFoundry,
    /// Overhead `72 kg` alloy blast roof bolted `3.90 m` above `ClockFoundry` (`None` until cast).
    pub(crate) canopy: Option<ClockCanopy>,
    pub(crate) ore_ingots: Vec<LooseWood>,
    pub(crate) pier: LooseWood,
    pub(crate) pier_joint: JointId,
    pub(crate) deck_joint: JointId,
    pub(crate) pad: HeavyLaunchPad,
    pub(crate) booster: Thruster,
    /// Forged on `CLOCK_FOUNDRY` from the 1st `75 kg` alloy ingot (`None` until cast).
    pub(crate) tank: Option<PropellantTank>,
    /// Forged on `CLOCK_FOUNDRY` from the 2nd `75 kg` alloy ingot (`None` until cast).
    pub(crate) starship_core: Option<LooseWood>,
    pub(crate) feedstock: Vec<LooseWood>,
    /// Leftover `60.0 kg` charred nozzle remnant from a prior flight's spent
    /// Stage-1 booster kept visibly live on the Clock floor.
    pub(crate) booster_scrap: Option<LooseWood>,
    pub(crate) flight: Option<CrewedFlight>,
    pub(crate) foundry_driver: ClockFoundryDriver,
    pub(crate) launcher: CrewLauncher,
    pub(crate) tool: Fastening,
    pub(crate) ascent: HeavyAscent,
    pub(crate) paused: bool,
    pub(crate) firing: bool,
    pub(crate) foundry_anchored: bool,
    pub(crate) canopy_mounted: bool,
    pub(crate) core_mounted: bool,
    pub(crate) harnessed: bool,
    pub(crate) fired: u64,
    pub(crate) origin_y: f32,
    pub(crate) height: f32,
    pub(crate) apogee: f32,
    pub(crate) departed_stage: bool,
    /// Prior crewed launches completed from this physical spaceport complex
    /// before the current pilot recommissioned it.
    pub(crate) launches_completed: u32,
}

/// Persistent Field Foundry & heavy launch monument retained by `Scene` after
/// the spaceling leaves the Clock in its forged starship (`Gone::EscapedByRocket`):
/// keeps the elevated timber trestle, anchored Field Foundry, cantilevered
/// gantry, locked crawler sled, and returning/settled spent Stage-1 heavy
/// booster & empty tank physically live and rendered on the Clock floor.
pub(crate) struct HeavyMonument {
    pub(crate) pad_x: f32,
    pub(crate) deck_y: f32,
    pub(crate) trestles: [BodyId; 2],
    pub(crate) trestle_pins: [JointId; 2],
    pub(crate) foundry: LooseWood,
    pub(crate) foundry_pin: JointId,
    pub(crate) canopy: Option<ClockCanopy>,
    pub(crate) ore_ingots: Vec<LooseWood>,
    pub(crate) pier: LooseWood,
    pub(crate) pier_joint: JointId,
    pub(crate) gantry_deck: LooseWood,
    pub(crate) deck_joint: JointId,
    pub(crate) sled: CrawlerSled,
    pub(crate) sled_lock: JointId,
    pub(crate) clamp: JointId,
    pub(crate) booster: Thruster,
    pub(crate) tank: Option<PropellantTank>,
    pub(crate) feedstock: Vec<LooseWood>,
    /// `75.0 kg` alloy ingot cut out of the returned `135.0 kg` Stage-1 booster.
    pub(crate) salvaged_ingot: Option<LooseWood>,
    /// `60.0 kg` spent nozzle scrap left behind on `ARENA_FLOOR` after cutting.
    pub(crate) booster_scrap: Option<LooseWood>,
    /// Up to two local `75.0 kg` Clock `Evergreen` timber blocks physically
    /// harvested and staged on `gantry_deck` to fuel the next heavy flight.
    pub(crate) salvaged_feedstock: Vec<LooseWood>,
    pub(crate) stage_removed: bool,
    pub(crate) launches_completed: u32,
    /// Active floor-anchor field repair progress (`0.0..TRESTLE_REPAIR_SECONDS`).
    pub(crate) repair_elapsed: f32,
    pub(crate) repair_bent: Option<usize>,
    pub(crate) repair_hand: Option<Vec2>,
    /// Usable interior Clock floor X bounds (`[min_x, max_x]`) kept up to date
    /// by `HeavyMonument::step` so salvageability checks stay honest on resize.
    pub(crate) floor_span: [f32; 2],
    /// Live Stage-1 `HeavyTank` salvage tool and `Carry::over_ledge` state.
    pub(crate) salvage: MonumentSalvage,
}

impl HeavyMonument {
    pub(crate) fn floor_y(&self) -> f32 {
        self.deck_y - HEAVY_DECK_TOP
    }

    pub(crate) fn gantry_top(&self) -> f32 {
        self.deck_y + SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x - 0.002
    }

    pub(crate) fn reset_repair(&mut self) {
        self.repair_elapsed = 0.0;
        self.repair_bent = None;
        self.repair_hand = None;
    }

    pub(crate) fn reset_salvage(&mut self) {
        self.salvage.reset_transient();
    }

    pub(crate) fn tank_clamped(&self, world: &PhysicsWorld) -> bool {
        self.tank.as_ref().is_some_and(|tank| {
            world.connection(self.clamp).is_some_and(|c| {
                c.failure.is_none() && c.root_body == tank.body() && c.body == self.booster.body()
            })
        })
    }

    /// True once Spaceling #1's returned empty `45 kg` `HeavyTank` has been
    /// unbolted from its spent booster and staged upright in the clear right
    /// loading bay of `gantry_deck` (in front of the `HEAVY_FEEDSTOCK` slots).
    pub(crate) fn tank_salvaged(&self, world: &PhysicsWorld) -> bool {
        if self.stage_removed || self.tank_clamped(world) {
            return false;
        }
        let Some(tank) = &self.tank else {
            return false;
        };
        if !world.contains_body(tank.body()) || tank.fuel() > 1e-4 {
            return false;
        }
        let Some(pose) = world.motion(tank.body()) else {
            return false;
        };
        let loc = pose.position - Vec2::new(self.pad_x, self.deck_y);
        let gantry_local_y = SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x - 0.002;
        let in_gantry_bay = loc.x >= -1.80
            && loc.x <= -0.80
            && loc.y >= gantry_local_y + 0.14
            && loc.y <= gantry_local_y + 0.32;
        let settled_upright = libm::sinf(pose.angle).abs() >= 0.98
            && pose.linear_velocity.length() <= 0.15
            && pose.angular_velocity.abs() <= 0.30;
        in_gantry_bay && settled_upright
    }

    /// True while the prior flight's spent Stage-1 hull is still descending
    /// back down toward the Clock floor after Stage-1 separation.
    pub(crate) fn stage_returning(&self, world: &PhysicsWorld, layout: Layout) -> bool {
        if self.stage_removed {
            return false;
        }
        let tank_falling = !self.salvage.abandoned
            && !self.tank_salvaged(world)
            && self.tank.as_ref().is_some_and(|tank| {
                world.contains_body(tank.body())
                    && tank.fuel() <= 1e-4
                    && world.motion(tank.body()).is_some_and(|pose| {
                        pose.position.y <= layout.bounds_max.y + DEPARTURE_MARGIN
                            && (pose.position.y > self.gantry_top() + 1.50
                                || (self.tank_clamped(world)
                                    && pose.linear_velocity.length() > 0.35))
                    })
            });
        let booster_falling = !self.salvage.booster_abandoned
            && self.salvaged_ingot.is_none()
            && world.contains_body(self.booster.body())
            && world.motion(self.booster.body()).is_some_and(|pose| {
                pose.position.y <= layout.bounds_max.y + DEPARTURE_MARGIN
                    && (pose.position.y > self.gantry_top() + 1.50
                        || pose.linear_velocity.length() > 0.35)
            });
        tank_falling || booster_falling
    }

    /// True once a `75.0 kg` alloy ingot cut from Spaceling #1's spent Stage-1
    /// `HeavyBooster` has been carried onto the left foundry apron and settled
    /// ready for `ClockFoundryDriver`.
    pub(crate) fn ingot_salvaged(&self, world: &PhysicsWorld) -> bool {
        let Some(ingot) = self.salvaged_ingot else {
            return false;
        };
        if !world.contains_body(ingot.body)
            || world.joints_on(ingot.body).next().is_some()
            || !world.body_mass(ingot.body).is_some_and(|m| m >= 0.0749)
        {
            return false;
        }
        let Some(pose) = world.motion(ingot.body) else {
            return false;
        };
        let loc = pose.position - Vec2::new(self.pad_x, self.deck_y);
        loc.x >= -8.95
            && loc.x <= -7.75
            && loc.y >= 0.10
            && loc.y <= 0.45
            && pose.linear_velocity.length() <= 0.18
            && pose.angular_velocity.abs() <= 0.35
    }

    /// True when Spaceling #1's returned spent Stage-1 `HeavyBooster` (or its
    /// freshly cut `75.0 kg` alloy ingot en route to the foundry apron) is
    /// physically intact inside usable Clock floor bounds and ready to recycle.
    pub(crate) fn booster_salvageable(&self, world: &PhysicsWorld) -> bool {
        if self.stage_removed
            || self.salvage.booster_abandoned
            || !self.intact(world)
            || self.ingot_salvaged(world)
        {
            return false;
        }
        let min_x = self.floor_span[0] + 0.40;
        let max_x = self.floor_span[1] - 0.40;
        let floor_y = self.floor_y();
        if let Some(ingot) = self.salvaged_ingot {
            if !world.contains_body(ingot.body)
                || !world.body_mass(ingot.body).is_some_and(|m| m >= 0.0749)
            {
                return false;
            }
            let Some(pose) = world.motion(ingot.body) else {
                return false;
            };
            return pose.position.x >= min_x
                && pose.position.x <= max_x
                && pose.position.y >= floor_y - 0.20
                && pose.position.y <= self.gantry_top() + 5.5;
        }
        if !world.contains_body(self.booster.body())
            || !world
                .body_mass(self.booster.body())
                .is_some_and(|m| m >= 0.075)
        {
            return false;
        }
        let Some(pose) = world.motion(self.booster.body()) else {
            return false;
        };
        pose.position.x >= min_x
            && pose.position.x <= max_x
            && pose.position.y >= floor_y - 0.20
            && pose.position.y <= self.gantry_top() + 1.50
            && pose.linear_velocity.length() <= 0.35
    }

    /// Advance physical `1.5 s` torch-cutting of Spaceling #1's spent `135 kg`
    /// `HeavyBooster` into a real `75.0 kg` alloy ingot (`SALVAGED_INGOT`) plus
    /// a `60.0 kg` charred nozzle remnant (`BOOSTER_SCRAP`), draining real suit
    /// energy at `BOOSTER_CUT_DRAIN_PER_SEC`. Returns `true` once cut.
    pub(crate) fn step_cut_booster(
        &mut self,
        world: &mut PhysicsWorld,
        pilot: &mut SpacelingAssembly,
        suit: SpacelingSnapshot,
        half_h: f32,
        holding: bool,
        dt: f32,
    ) -> bool {
        if self.salvaged_ingot.is_some() {
            self.salvage.cut_elapsed = 0.0;
            self.salvage.hand = None;
            return true;
        }
        if self.tank_clamped(world)
            || !world.contains_body(self.booster.body())
            || !world
                .body_mass(self.booster.body())
                .is_some_and(|m| m >= 0.075)
            || !suit.grounded()
            || suit.needs_get_up()
            || suit.relative_speed.abs() > 0.20
            || holding
            || pilot.energy() < foundry::FOUNDRY_MIN_SUIT_ENERGY
        {
            self.salvage.cut_elapsed = 0.0;
            self.salvage.hand = None;
            return false;
        }
        let Some(booster_pose) = world.motion(self.booster.body()) else {
            self.salvage.cut_elapsed = 0.0;
            self.salvage.hand = None;
            return false;
        };
        let feet_y = suit.motion.position.y - half_h;
        if (suit.motion.position.x - booster_pose.position.x).abs() > 1.25
            || (feet_y - self.floor_y()).abs() > 4.2
        {
            self.salvage.cut_elapsed = 0.0;
            self.salvage.hand = None;
            return false;
        }
        self.salvage.unclamp_elapsed = 0.0;
        self.salvage.cut_elapsed += dt;
        let next_energy = (pilot.energy() - BOOSTER_CUT_DRAIN_PER_SEC * dt).max(0.0);
        let _ = pilot.equip_jetpack(next_energy);
        self.salvage.hand = Some(booster_pose.position + Vec2::Y * 0.08);
        if self.salvage.cut_elapsed >= BOOSTER_CUT_SECONDS {
            let min_x = self.floor_span[0] + 0.45;
            let max_x = self.floor_span[1] - 0.45;
            let base_y = (booster_pose.position.y - ThrusterSpec::HEAVY.half.x).max(self.floor_y());
            let pilot_side = if suit.motion.position.x >= booster_pose.position.x {
                1.0_f32
            } else {
                -1.0_f32
            };
            let mut ingot_x = (booster_pose.position.x + pilot_side * 0.16).clamp(min_x, max_x);
            let mut scrap_x = (booster_pose.position.x - pilot_side * 0.44).clamp(min_x, max_x);
            if (ingot_x - scrap_x).abs() < 0.56 {
                ingot_x = (booster_pose.position.x - pilot_side * 0.16).clamp(min_x, max_x);
                scrap_x = (booster_pose.position.x + pilot_side * 0.44).clamp(min_x, max_x);
            }

            // Remove the spent 135 kg booster and materialize exact conserved
            // mass: 75.0 kg reusable alloy ingot + 60.0 kg charred nozzle scrap.
            world.remove_connection(self.clamp);
            world.remove_entity(self.booster.body().entity);
            world.remove_entity(SALVAGED_INGOT);
            world.remove_entity(BOOSTER_SCRAP);

            let scrap_body = body_of(BOOSTER_SCRAP);
            let scrap_col_id = ColliderId::new(BOOSTER_SCRAP, ColliderRole::PRIMARY, 0);
            let mut scrap_col =
                ColliderSpec::cuboid(scrap_col_id, BOOSTER_SCRAP_HALF.x, BOOSTER_SCRAP_HALF.y);
            let shx = BOOSTER_SCRAP_HALF.x;
            let shy = BOOSTER_SCRAP_HALF.y;
            scrap_col.mass_properties = Some(ColliderMassProperties {
                center: Vec2::ZERO,
                mass: BOOSTER_SCRAP_MASS,
                inertia: BOOSTER_SCRAP_MASS * (shx * shx + shy * shy) / 3.0,
            });
            scrap_col.friction = 0.75;
            scrap_col.restitution = 0.0;
            let scrap_spec = BodySpec {
                position: Vec2::new(scrap_x, base_y + BOOSTER_SCRAP_HALF.y),
                angle: 0.0,
                linear_damping: DRAG,
                angular_damping: DRAG,
                ccd_enabled: true,
                additional_solver_iterations: 8,
                ..Default::default()
            };
            if world.insert_body(scrap_body, scrap_spec, &[scrap_col]) {
                self.booster_scrap = Some(LooseWood {
                    body: scrap_body,
                    half: BOOSTER_SCRAP_HALF,
                    rounded: false,
                });
            }
            if let Some(ingot) = insert_timber(
                world,
                SALVAGED_INGOT,
                CLOCK_ORE_HALF,
                Vec2::new(ingot_x, base_y + CLOCK_ORE_HALF.y),
                0.0,
                8,
            ) {
                world.set_damping(ingot.body, DRAG, DRAG);
                self.salvaged_ingot = Some(ingot);
            }
            self.salvage.cut_elapsed = 0.0;
            self.salvage.hand = None;
            return self.salvaged_ingot.is_some();
        }
        false
    }

    /// True when the prior flight's returned empty `HeavyTank` is physically
    /// intact inside usable Clock floor bounds and ready to be unbolted/carried
    /// onto the spaceport loading bay.
    pub(crate) fn tank_salvageable(&self, world: &PhysicsWorld) -> bool {
        if self.stage_removed
            || self.salvage.abandoned
            || !self.intact(world)
            || self.tank_salvaged(world)
        {
            return false;
        }
        let Some(tank) = &self.tank else {
            return false;
        };
        if !world.contains_body(tank.body()) || tank.fuel() > 1e-4 {
            return false;
        }
        let Some(pose) = world.motion(tank.body()) else {
            return false;
        };
        let min_x = self.floor_span[0] + 0.40;
        let max_x = self.floor_span[1] - 0.40;
        let floor_y = self.floor_y();
        let in_bounds = pose.position.x >= min_x
            && pose.position.x <= max_x
            && pose.position.y >= floor_y - 0.20
            && pose.position.y <= self.gantry_top() + 5.5;
        let settled_if_clamped = !self.tank_clamped(world)
            || (pose.position.y <= self.gantry_top() + 1.50
                && pose.linear_velocity.length() <= 0.35);
        in_bounds && settled_if_clamped
    }

    /// Advance physical `1.0 s` unbolting of `self.clamp` between the spent
    /// Stage-1 booster and its empty `HeavyTank`. Returns `true` once detached.
    pub(crate) fn step_unclamp_tank(
        &mut self,
        world: &mut PhysicsWorld,
        suit: SpacelingSnapshot,
        half_h: f32,
        holding: bool,
        dt: f32,
    ) -> bool {
        if !self.tank_clamped(world) {
            self.salvage.unclamp_elapsed = 0.0;
            self.salvage.hand = None;
            return true;
        }
        let Some(tank) = &self.tank else {
            self.reset_salvage();
            return false;
        };
        let (Some(booster_pose), Some(tank_pose)) =
            (world.motion(self.booster.body()), world.motion(tank.body()))
        else {
            self.reset_salvage();
            return false;
        };
        if !suit.grounded() || suit.needs_get_up() || suit.relative_speed.abs() > 0.20 || holding {
            self.salvage.unclamp_elapsed = 0.0;
            self.salvage.hand = None;
            return false;
        }
        let seam = (booster_pose.position + tank_pose.position) * 0.5;
        let feet_y = suit.motion.position.y - half_h;
        if (suit.motion.position.x - seam.x).abs() > 1.45 || (feet_y - self.floor_y()).abs() > 4.2 {
            self.salvage.unclamp_elapsed = 0.0;
            self.salvage.hand = None;
            return false;
        }
        self.salvage.unclamp_elapsed += dt;
        self.salvage.hand = Some(seam);
        if self.salvage.unclamp_elapsed >= UNCLAMP_SECONDS {
            world.remove_connection(self.clamp);
            world.set_damping(tank.body(), DRAG, DRAG);
            self.salvage.unclamp_elapsed = 0.0;
            self.salvage.hand = None;
            return !self.tank_clamped(world);
        }
        false
    }

    pub(crate) fn repair_progress(&self) -> f32 {
        (self.repair_elapsed / TRESTLE_REPAIR_SECONDS).clamp(0.0, 1.0)
    }

    fn expected_trestle_x(&self, bent: usize) -> f32 {
        if bent == 0 {
            self.pad_x + HEAVY_LEFT_CENTER_X
        } else {
            self.pad_x + HEAVY_RIGHT_CENTER_X
        }
    }

    pub(crate) fn repair_stand_spot(&self, bent: usize) -> Vec2 {
        let x = if bent == 0 {
            self.pad_x - HEAVY_LEFT_OUTER - 0.30
        } else {
            self.pad_x + HEAVY_RIGHT_OUTER + 0.35
        };
        Vec2::new(x, self.floor_y())
    }

    fn repair_leg_foot(&self, bent: usize) -> Vec2 {
        let x = if bent == 0 {
            self.pad_x + HEAVY_LEFT_OUTER_LEG_X - HEAVY_PIER_HALF.x
        } else {
            self.pad_x + HEAVY_RIGHT_OUTER_LEG_X + HEAVY_PIER_HALF.x
        };
        Vec2::new(x, self.floor_y() + 0.16)
    }

    pub(crate) fn trestle_rooted(&self, world: &PhysicsWorld, bent: usize) -> bool {
        let Some(&trestle) = self.trestles.get(bent) else {
            return false;
        };
        let pin = self.trestle_pins[bent];
        world.contains_body(trestle)
            && ClockFoundry::trestle_rooted(world, trestle)
            && world
                .connection(pin)
                .is_some_and(|c| c.failure.is_none() && c.body == trestle)
    }

    pub(crate) fn trestles_rooted(&self, world: &PhysicsWorld) -> bool {
        (0..self.trestles.len()).all(|bent| self.trestle_rooted(world, bent))
    }

    /// True when trestle `bent` lost its floor pin (`!trestle_rooted`) yet
    /// remains upright, settled, aligned, and seated squarely on a solid
    /// `ARENA_FLOOR` slab where a pilot can honestly re-drive its `HULL` anchor.
    pub(crate) fn trestle_repairable(&self, world: &PhysicsWorld, bent: usize) -> bool {
        if bent >= self.trestles.len() || self.trestle_rooted(world, bent) {
            return false;
        }
        let trestle = self.trestles[bent];
        let Some(pose) = world.motion(trestle) else {
            return false;
        };
        let floor_y = self.floor_y();
        let upright = libm::cosf(pose.angle) >= 0.985;
        let seated = (pose.position.y - floor_y).abs() <= 0.12
            && (pose.position.x - self.expected_trestle_x(bent)).abs() <= 0.25;
        let steady = pose.linear_velocity.length() <= 0.20 && pose.angular_velocity.abs() <= 0.35;
        upright && seated && steady && find_floor_body(world, pose.position.x, floor_y).is_some()
    }

    /// True when the monument lost one or both trestle floor pins while its
    /// bents, gantry, and supporting `ARENA_FLOOR` slab remain upright and
    /// structurally salvageable via on-foot field bolting.
    pub(crate) fn repairable_trestles(&self, world: &PhysicsWorld) -> bool {
        if self.trestles_rooted(world) || !self.gantry_intact(world) {
            return false;
        }
        let floor_y = self.floor_y();
        let mut common_floor: Option<BodyId> = None;
        for bent in 0..self.trestles.len() {
            if !self.trestle_rooted(world, bent) && !self.trestle_repairable(world, bent) {
                return false;
            }
            let Some(pose) = world.motion(self.trestles[bent]) else {
                return false;
            };
            let Some((floor_body, _)) = find_floor_body(world, pose.position.x, floor_y) else {
                return false;
            };
            if let Some(prev) = common_floor {
                if prev != floor_body {
                    return false;
                }
            } else {
                common_floor = Some(floor_body);
            }
        }
        common_floor.is_some()
    }

    pub(crate) fn next_repairable_bent(&self, world: &PhysicsWorld, from_x: f32) -> Option<usize> {
        if !self.repairable_trestles(world) {
            return None;
        }
        if let Some(bent) = self.repair_bent
            && self.trestle_repairable(world, bent)
        {
            return Some(bent);
        }
        (0..self.trestles.len())
            .filter(|&bent| self.trestle_repairable(world, bent))
            .min_by(|&a, &b| {
                let da = (self.repair_stand_spot(a).x - from_x).abs();
                let db = (self.repair_stand_spot(b).x - from_x).abs();
                da.total_cmp(&db)
            })
    }

    /// Advance physical `1.0 s` floor-anchor re-bolting on unbolted trestle
    /// `bent` while the pilot stands steady on `ARENA_FLOOR` right beside its
    /// outer pier leg. Returns `true` the tick the `HULL` floor connection snaps
    /// cleanly back into place.
    pub(crate) fn step_repair_trestle(
        &mut self,
        world: &mut PhysicsWorld,
        bent: usize,
        suit: SpacelingSnapshot,
        half_h: f32,
        holding: bool,
        dt: f32,
    ) -> bool {
        if self.trestle_rooted(world, bent) {
            self.reset_repair();
            return true;
        }
        if !self.repairable_trestles(world)
            || !self.trestle_repairable(world, bent)
            || !suit.grounded()
            || suit.needs_get_up()
            || suit.relative_speed.abs() > 0.20
            || holding
        {
            self.reset_repair();
            return false;
        }
        let stand = self.repair_stand_spot(bent);
        let feet_x = suit.motion.position.x;
        let feet_y = suit.motion.position.y - half_h;
        if (feet_x - stand.x).abs() > 0.75 || (feet_y - stand.y).abs() > 0.45 {
            self.reset_repair();
            return false;
        }
        if self.repair_bent != Some(bent) {
            self.repair_bent = Some(bent);
            self.repair_elapsed = 0.0;
        }
        self.repair_elapsed += dt;
        self.repair_hand = Some(self.repair_leg_foot(bent));
        if self.repair_elapsed >= TRESTLE_REPAIR_SECONDS {
            let trestle = self.trestles[bent];
            let pin = self.trestle_pins[bent];
            let Some(pose) = world.motion(trestle) else {
                self.reset_repair();
                return false;
            };
            let Some((floor_body, floor_hit)) =
                find_floor_body(world, pose.position.x, self.floor_y())
            else {
                self.reset_repair();
                return false;
            };
            if world.connection(pin).is_some() {
                world.remove_connection(pin);
            }
            let _ = world.insert_connection(
                pin,
                ConnectionSpec {
                    root_body: floor_body,
                    body: trestle,
                    root: floor_hit,
                    axis: Vec2::Y,
                    connection: Connection::new(HULL, Beam::new(0.55, 0.55, HEAVY_DECK_TOP))
                        .expect("valid heavy trestle floor beam"),
                    bends: false,
                },
            );
            self.reset_repair();
            return self.trestle_rooted(world, bent);
        }
        false
    }

    pub(crate) fn gantry_intact(&self, world: &PhysicsWorld) -> bool {
        let joints_ok = world
            .connection(self.pier_joint)
            .is_some_and(|c| c.failure.is_none() && c.body == self.pier.body)
            && world
                .connection(self.deck_joint)
                .is_some_and(|c| c.failure.is_none() && c.body == self.gantry_deck.body);
        let bodies_ok = world.contains_body(self.pier.body)
            && world.contains_body(self.gantry_deck.body)
            && world.contains_body(self.foundry.body)
            && world.contains_body(self.sled.body());
        let level_ok = world
            .motion(self.gantry_deck.body)
            .is_some_and(|m| m.angle.abs() < 0.15)
            && world
                .motion(self.foundry.body)
                .is_some_and(|m| m.angle.abs() < 0.15);
        joints_ok && bodies_ok && level_ok
    }

    /// True while both floor-bolted trestles and the cantilevered gantry +
    /// foundry hearth remain structurally intact and ready to recommission.
    pub(crate) fn intact(&self, world: &PhysicsWorld) -> bool {
        self.trestles_rooted(world) && self.gantry_intact(world)
    }

    pub(crate) fn foundry_anchored(&self, world: &PhysicsWorld) -> bool {
        self.trestles_rooted(world)
            && world.connection(self.foundry_pin).is_some_and(|c| {
                c.failure.is_none()
                    && c.root_body == self.trestles[0]
                    && c.body == self.foundry.body
            })
    }

    pub(crate) fn canopy_intact(&self, world: &PhysicsWorld) -> bool {
        let foundry_ok = self.foundry_anchored(world);
        self.canopy
            .is_some_and(|canopy| canopy.anchored(world, foundry_ok))
    }

    pub(crate) fn sled_locked(&self, world: &PhysicsWorld) -> bool {
        world
            .connection(self.sled_lock)
            .is_some_and(|c| c.failure.is_none() && c.body == self.sled.body())
    }

    pub(crate) fn timber_cut(&self) -> Option<(BodyId, Vec2, f32, Option<Crosscut>)> {
        self.salvage.timber_cut()
    }

    /// True once a local `75.0 kg` Clock `Evergreen` fuel block is resting
    /// steadily inside the left feedstock bay of `gantry_deck` (`[-3.88, -2.35]`),
    /// clear of any staged `HeavyTank`.
    pub(crate) fn feedstock_block_staged(&self, world: &PhysicsWorld, piece: LooseWood) -> bool {
        if !world.contains_body(piece.body)
            || world.body_kind(piece.body) != Some(BodyKind::Dynamic)
            || world.joints_on(piece.body).next().is_some()
        {
            return false;
        }
        let Some(mass) = world.body_mass(piece.body) else {
            return false;
        };
        if !(FUEL_BLOCK_MIN_MASS..=FUEL_BLOCK_MAX_MASS).contains(&mass) {
            return false;
        }
        let Some(pose) = world.motion(piece.body) else {
            return false;
        };
        let loc = pose.position - Vec2::new(self.pad_x, self.deck_y);
        let gantry_local_y = SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x - 0.002;
        let in_feed_bay = loc.x >= -3.88
            && loc.x <= -2.25
            && loc.y >= gantry_local_y + 0.08
            && loc.y <= gantry_local_y + 0.44;
        let steady = pose.linear_velocity.length() <= 0.18 && pose.angular_velocity.abs() <= 0.35;
        let clear_of_tank = !self.tank.as_ref().is_some_and(|t| {
            world.motion(t.body()).is_some_and(|tm| {
                tm.position.y >= self.gantry_top() - 0.15
                    && (tm.position.x - pose.position.x).abs() < 0.56
            })
        });
        in_feed_bay && steady && clear_of_tank
    }

    pub(crate) fn staged_feedstock_count(&self, world: &PhysicsWorld) -> usize {
        self.salvaged_feedstock
            .iter()
            .filter(|&&piece| self.feedstock_block_staged(world, piece))
            .count()
            .min(2)
    }

    pub(crate) fn next_feedstock_slot_x(&self, world: &PhysicsWorld, from_right: bool) -> f32 {
        let slots = if from_right {
            [-3.56_f32, -2.80, -2.40]
        } else {
            [-2.48_f32, -3.32, -3.56]
        };
        slots
            .into_iter()
            .find(|&sx| {
                self.salvaged_feedstock.iter().all(|&p| {
                    !self.feedstock_block_staged(world, p)
                        || world
                            .motion(p.body)
                            .is_none_or(|m| ((m.position.x - self.pad_x) - sx).abs() >= 0.58)
                })
            })
            .unwrap_or(slots[0])
    }

    fn timber_piece_usable(&self, world: &PhysicsWorld, piece: LooseWood, allow_air: bool) -> bool {
        if !world.contains_body(piece.body)
            || world.body_kind(piece.body) != Some(BodyKind::Dynamic)
            || world.joints_on(piece.body).next().is_some()
            || self
                .salvaged_feedstock
                .iter()
                .any(|p| p.body == piece.body && self.feedstock_block_staged(world, *p))
            || piece.half.x > 0.36
            || piece.half.y > 0.36
        {
            return false;
        }
        let Some(mass) = world.body_mass(piece.body) else {
            return false;
        };
        if !(FUEL_BLOCK_MIN_MASS..=FUEL_BLOCK_MAX_MASS).contains(&mass) {
            return false;
        }
        let Some(pose) = world.motion(piece.body) else {
            return false;
        };
        let min_x = self.floor_span[0] + 0.40;
        let max_x = self.floor_span[1] - 0.40;
        let floor_y = self.floor_y();
        let pit_left = self.pad_x + HEAVY_LEFT_OUTER_LEG_X + HEAVY_PIER_HALF.x;
        let pit_right = self.pad_x + HEAVY_RIGHT_OUTER_LEG_X - HEAVY_PIER_HALF.x;
        let under_trestle = pose.position.x > pit_left
            && pose.position.x < pit_right
            && pose.position.y < self.deck_y - 0.20;
        if under_trestle {
            return false;
        }
        let max_y = if allow_air {
            self.gantry_top() + 5.5
        } else {
            self.gantry_top() + 1.50
        };
        pose.position.x >= min_x
            && pose.position.x <= max_x
            && pose.position.y >= floor_y - 0.20
            && pose.position.y <= max_y
            && (allow_air || pose.linear_velocity.length() <= 0.35)
    }

    /// Find the next harvestable `75.0 kg` local Clock `Evergreen` timber
    /// source (preferring an already-cut loose offcut before sawing a fresh
    /// fallen branch segment).
    pub(crate) fn next_harvestable_timber(
        &self,
        world: &PhysicsWorld,
        grove: &[Evergreen],
        from_x: f32,
    ) -> Option<HarvestTimber> {
        if self.salvage.timber_abandoned
            || !self.intact(world)
            || self.staged_feedstock_count(world) >= 2
        {
            return None;
        }
        if let Some(piece) = self.salvage.active_timber
            && self.timber_piece_usable(world, piece, true)
        {
            return Some(HarvestTimber::Offcut(piece));
        }

        let trunk_between = |x: f32| {
            grove.iter().any(|tree| {
                world.motion(tree.ball()).is_some_and(|m| {
                    (m.position.x - x) * (self.pad_x - m.position.x) > 0.0
                        && (m.position.x - x).abs() > 1.0
                        && (self.pad_x - m.position.x).abs() > 1.0
                })
            })
        };

        let mut best_offcut: Option<(f32, LooseWood)> = None;
        for tree in grove {
            for &piece in tree.offcuts() {
                if !self.timber_piece_usable(world, piece, false) {
                    continue;
                }
                let Some(pose) = world.motion(piece.body) else {
                    continue;
                };
                if trunk_between(pose.position.x) {
                    continue;
                }
                let dist = (pose.position.x - from_x).abs();
                if best_offcut.is_none_or(|(best, _)| dist < best) {
                    best_offcut = Some((dist, piece));
                }
            }
        }
        if let Some((_, piece)) = best_offcut {
            return Some(HarvestTimber::Offcut(piece));
        }

        let min_x = self.floor_span[0] + 0.45;
        let max_x = self.floor_span[1] - 0.45;
        let floor_y = self.floor_y();
        let pit_left = self.pad_x + HEAVY_LEFT_OUTER_LEG_X + HEAVY_PIER_HALF.x;
        let pit_right = self.pad_x + HEAVY_RIGHT_OUTER_LEG_X - HEAVY_PIER_HALF.x;
        let mut best_log: Option<(f32, BodyId, Crosscut)> = None;
        for tree in grove {
            for body in tree.loose_segments(world) {
                let Some(pose) = world.motion(body) else {
                    continue;
                };
                if pose.position.x < min_x
                    || pose.position.x > max_x
                    || pose.position.y < floor_y - 0.20
                    || pose.position.y > floor_y + 1.40
                    || pose.linear_velocity.length() > 0.35
                    || pose.angular_velocity.abs() > 0.40
                    || trunk_between(pose.position.x)
                {
                    continue;
                }
                let under_trestle = pose.position.x > pit_left
                    && pose.position.x < pit_right
                    && pose.position.y < self.deck_y - 0.20;
                if under_trestle {
                    continue;
                }
                let cut = [Crosscut::Half, Crosscut::Quarter]
                    .into_iter()
                    .find(|&choice| {
                        tree.offcut(world, body, Cut::Log(choice))
                            .is_some_and(|base| {
                                (FUEL_BLOCK_MIN_MASS..=FUEL_BLOCK_MAX_MASS)
                                    .contains(&base.mass.mass)
                                    && base.length <= 0.75
                                    && base.width <= 0.75
                            })
                    });
                let Some(cut) = cut else {
                    continue;
                };
                let dist = (pose.position.x - from_x).abs();
                if best_log.is_none_or(|(best, _, _)| dist < best) {
                    best_log = Some((dist, body, cut));
                }
            }
        }
        if let Some((_, body, cut)) = best_log {
            return Some(HarvestTimber::FallenLog { body, cut });
        }

        // Next prefer storm/battle-snapped multi-segment boughs already lying
        // on `ARENA_FLOOR` before pruning outer tips off a standing crown.
        let mut best_fallen_bough: Option<(f32, PrunableBranch)> = None;
        let mut best_standing_tip: Option<(f32, PrunableBranch)> = None;
        for tree in grove {
            for branch in tree.prunable_branches(world, FUEL_BLOCK_MIN_MASS, FUEL_BLOCK_MAX_MASS) {
                if branch.position.x < min_x
                    || branch.position.x > max_x
                    || branch.hinge_pos.x < min_x
                    || branch.hinge_pos.x > max_x
                    || trunk_between(branch.position.x)
                    || trunk_between(branch.parent_top.x)
                {
                    continue;
                }
                let under_trestle = branch.position.x > pit_left
                    && branch.position.x < pit_right
                    && branch.position.y < self.deck_y - 0.20;
                if under_trestle {
                    continue;
                }
                if !branch.standing {
                    if branch.position.y < floor_y - 0.20 || branch.position.y > floor_y + 1.60 {
                        continue;
                    }
                    let dist = (branch.hinge_pos.x - from_x).abs();
                    if best_fallen_bough.is_none_or(|(best, _)| dist < best) {
                        best_fallen_bough = Some((dist, branch));
                    }
                } else {
                    let rise = branch.parent_top.y - floor_y;
                    if !(1.50..=7.50).contains(&rise) {
                        continue;
                    }
                    // Prefer lowest reachable bough tier first, breaking ties
                    // toward square `Crosscut::Half` blocks and proximity.
                    let score = rise * 10.0
                        + if branch.square_half { 0.0 } else { 2.0 }
                        + (branch.position.x - from_x).abs() * 0.02;
                    if best_standing_tip.is_none_or(|(best, _)| score < best) {
                        best_standing_tip = Some((score, branch));
                    }
                }
            }
        }
        if let Some((_, branch)) = best_fallen_bough {
            return Some(HarvestTimber::PruneBranch(branch));
        }
        best_standing_tip.map(|(_, branch)| HarvestTimber::PruneBranch(branch))
    }

    pub(crate) fn has_falling_pruned_timber(&self, world: &PhysicsWorld) -> bool {
        if self.salvage.timber_abandoned
            || !self.intact(world)
            || self.staged_feedstock_count(world) >= 2
        {
            return false;
        }
        let Some((body, wait)) = self.salvage.pruned_falling else {
            return false;
        };
        if wait >= 8 * SECOND || !world.contains_body(body) {
            return false;
        }
        let min_x = self.floor_span[0] + 0.30;
        let max_x = self.floor_span[1] - 0.30;
        world.motion(body).is_some_and(|pose| {
            pose.position.x >= min_x
                && pose.position.x <= max_x
                && pose.position.y >= self.floor_y() - 0.30
        })
    }

    pub(crate) fn timber_salvageable(&self, world: &PhysicsWorld, grove: &[Evergreen]) -> bool {
        self.has_falling_pruned_timber(world)
            || self
                .next_harvestable_timber(world, grove, self.pad_x)
                .is_some()
    }

    /// True if `collider` is a local `Evergreen` timber block currently being
    /// carried by the pilot for monument feedstock harvesting.
    pub(crate) fn is_harvest_timber_collider(
        &self,
        world: &PhysicsWorld,
        grove: &[Evergreen],
        collider: ColliderId,
    ) -> Option<LooseWood> {
        if let Some(piece) = self.salvage.active_timber
            && piece.body.entity == collider.entity
            && world.contains_body(piece.body)
        {
            return Some(piece);
        }
        for tree in grove {
            for &piece in tree.offcuts() {
                if piece.body.entity == collider.entity
                    && self.timber_piece_usable(world, piece, true)
                {
                    return Some(piece);
                }
            }
        }
        None
    }

    /// Advance physical `1.0 s` handsaw crosscutting on a settled fallen
    /// `Evergreen` branch segment. Flags `pending_timber_cut` at `1.0 s` so
    /// `finish_timber_cut` splits the real tree branch via `Evergreen::split_log`.
    pub(crate) fn step_saw_timber(
        &mut self,
        world: &PhysicsWorld,
        log: BodyId,
        cut: Crosscut,
        suit: SpacelingSnapshot,
        half_h: f32,
        holding: bool,
        dt: f32,
    ) -> bool {
        if !world.contains_body(log)
            || !suit.grounded()
            || suit.needs_get_up()
            || suit.relative_speed.abs() > 0.20
            || holding
        {
            self.salvage.reset_timber_cut();
            return false;
        }
        let Some(pose) = world.motion(log) else {
            self.salvage.reset_timber_cut();
            return false;
        };
        let feet_y = suit.motion.position.y - half_h;
        if (suit.motion.position.x - pose.position.x).abs() > 1.35
            || (feet_y - self.floor_y()).abs() > 2.0
            || pose.linear_velocity.length() > 0.35
        {
            self.salvage.reset_timber_cut();
            return false;
        }
        if self.salvage.timber_cut_target != Some(log)
            || self.salvage.timber_cut_kind != Some(Some(cut))
        {
            self.salvage.timber_cut_target = Some(log);
            self.salvage.timber_cut_kind = Some(Some(cut));
            self.salvage.timber_cut_elapsed = 0.0;
        }
        self.salvage.timber_cut_elapsed += dt;
        let hand_side = if suit.motion.position.x >= pose.position.x {
            -1.0_f32
        } else {
            1.0_f32
        };
        self.salvage.timber_cut_hand =
            Some(suit.motion.position + Vec2::new(0.32 * hand_side, 0.04));
        if self.salvage.timber_cut_elapsed >= TIMBER_CUT_SECONDS {
            self.salvage.pending_timber_cut = Some((log, Some(cut)));
            return true;
        }
        false
    }

    /// Advance physical `1.0 s` handsaw pruning at the base hinge of an outer
    /// leaf-tip `Evergreen` branch (either perched on its parent bough in a
    /// standing crown or standing beside a fallen multi-segment bough on
    /// `ARENA_FLOOR`). Flags `pending_timber_cut` at `1.0 s` so
    /// `finish_timber_cut` detaches it via canonical `Evergreen::prune_branch`.
    pub(crate) fn step_prune_timber(
        &mut self,
        world: &PhysicsWorld,
        branch: PrunableBranch,
        suit: SpacelingSnapshot,
        holding: bool,
        dt: f32,
    ) -> bool {
        if !world.contains_body(branch.body)
            || !suit.grounded()
            || suit.needs_get_up()
            || suit.relative_speed.abs() > 0.25
            || holding
            || suit
                .support
                .is_some_and(|s| s.collider.entity == branch.body.entity)
        {
            self.salvage.reset_timber_cut();
            return false;
        }
        let Some(pose) = world.motion(branch.body) else {
            self.salvage.reset_timber_cut();
            return false;
        };
        if (suit.motion.position - branch.hinge_pos).length() > 1.55
            || pose.linear_velocity.length() > 0.35
        {
            self.salvage.reset_timber_cut();
            return false;
        }
        if self.salvage.timber_cut_target != Some(branch.body)
            || self.salvage.timber_cut_kind != Some(None)
        {
            self.salvage.timber_cut_target = Some(branch.body);
            self.salvage.timber_cut_kind = Some(None);
            self.salvage.timber_cut_elapsed = 0.0;
        }
        self.salvage.timber_cut_elapsed += dt;
        let hand_side = if suit.motion.position.x >= branch.hinge_pos.x {
            -1.0_f32
        } else {
            1.0_f32
        };
        self.salvage.timber_cut_hand =
            Some(suit.motion.position + Vec2::new(0.30 * hand_side, 0.02));
        if self.salvage.timber_cut_elapsed >= TIMBER_CUT_SECONDS {
            self.salvage.pending_timber_cut = Some((branch.body, None));
            return true;
        }
        false
    }

    /// Commit any completed `1.0 s` handsaw cut via canonical
    /// `Evergreen::split_log` (crosscutting a loose log) or
    /// `Evergreen::prune_branch` (detaching a leaf-tip branch at its hinge).
    pub(crate) fn finish_timber_cut(
        &mut self,
        world: &mut PhysicsWorld,
        grove: &mut [Evergreen],
    ) -> bool {
        let Some((log, cut)) = self.salvage.pending_timber_cut.take() else {
            return false;
        };
        self.salvage.reset_timber_cut();
        if let Some(cut) = cut {
            let piece = grove
                .iter_mut()
                .find_map(|tree| tree.split_log(world, log, Cut::Log(cut)));
            if let Some(piece) = piece {
                self.salvage.active_timber = Some(piece);
                true
            } else {
                false
            }
        } else {
            let pruned = grove.iter_mut().any(|tree| tree.prune_branch(world, log));
            if pruned {
                if world
                    .motion(log)
                    .is_some_and(|pose| pose.position.y > self.floor_y() + 1.40)
                {
                    self.salvage.pruned_falling = Some((log, 0));
                    if self.salvage.prunes_done < 2 {
                        self.salvage.prunes_done += 1;
                        self.salvage.timber_elapsed_ticks = 0;
                    }
                }
                self.salvage.pruning_climb = false;
            }
            pruned
        }
    }

    pub(crate) fn diagnostics(
        &self,
        world: &PhysicsWorld,
        grove: &[Evergreen],
    ) -> engine_common::ClockSpaceportMonument {
        engine_common::ClockSpaceportMonument {
            pad_x_milli: (self.pad_x * 1000.0).round() as i32,
            launches_completed: self.launches_completed,
            intact: self.intact(world),
            repairable: self.repairable_trestles(world),
            foundry_anchored: self.foundry_anchored(world),
            canopy_intact: self.canopy_intact(world),
            sled_locked: self.sled_locked(world),
            tank_salvageable: self.tank_salvageable(world),
            tank_salvaged: self.tank_salvaged(world),
            booster_salvageable: self.booster_salvageable(world),
            ingot_salvaged: self.ingot_salvaged(world),
            timber_salvageable: self.timber_salvageable(world, grove),
            timber_salvaged: self.staged_feedstock_count(world) as u8,
        }
    }

    pub(crate) fn step(&mut self, world: &mut PhysicsWorld, layout: Layout) {
        self.floor_span = [
            layout.bounds_min.x + layout.frame_width,
            layout.bounds_max.x - layout.frame_width,
        ];
        if self.stage_removed {
            return;
        }
        if world.contains_body(self.booster.body()) {
            world.clear_body_forces(self.booster.body());
        }
        if let Some(tank) = &self.tank
            && world.contains_body(tank.body())
        {
            world.clear_body_forces(tank.body());
        }
        if let Some(pose) = world.motion(self.booster.body())
            && pose.position.y > layout.bounds_max.y + DEPARTURE_MARGIN
        {
            world.remove_connection(self.clamp);
            world.remove_entity(self.booster.body().entity);
            if let Some(tank) = &self.tank {
                world.remove_entity(tank.body().entity);
            }
            self.stage_removed = true;
        }
    }
}

/// What cargo an orbital retro-braked supply pod is delivering to the Clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RecoveryDropKind {
    /// Initial Act I -> Act II delivery unpacking a full elevated heavy
    /// trestle, Field Foundry, and dry flight hardware on a clear bank.
    InitialHeavyKit,
    /// Lightweight orbital resupply capsule touching down on an existing
    /// standing `HeavyMonument`'s right trestle apron with only expendable
    /// flight hardware (fresh dry booster, required alloy ingots, two timber blocks).
    SpaceportResupply,
}

/// Retro-braked orbital supply capsule that descends into a living Clock after
/// a stranded spaceling launches its Tier-1 beacon rocket (or surveys a
/// standing `HeavyMonument`), delivering hardware onto the target pad.
pub(crate) struct RecoveryDrop {
    pub(crate) body: BodyId,
    pub(crate) kind: RecoveryDropKind,
    pub(crate) pad_x: f32,
    pub(crate) target_x: f32,
    pub(crate) target_y: f32,
    pub(crate) firing: bool,
    pub(crate) landed_ticks: u64,
}

impl RecoveryDrop {
    pub(crate) fn insert(world: &mut PhysicsWorld, layout: Layout, pad_x: f32) -> Option<Self> {
        Self::insert_targeted(
            world,
            layout,
            RecoveryDropKind::InitialHeavyKit,
            pad_x,
            pad_x,
            layout.floor_y,
        )
    }

    pub(crate) fn insert_resupply(
        world: &mut PhysicsWorld,
        layout: Layout,
        pad_x: f32,
        deck_y: f32,
    ) -> Option<Self> {
        Self::insert_targeted(
            world,
            layout,
            RecoveryDropKind::SpaceportResupply,
            pad_x,
            pad_x + RESUPPLY_APRON_OFFSET_X,
            deck_y,
        )
    }

    fn insert_targeted(
        world: &mut PhysicsWorld,
        layout: Layout,
        kind: RecoveryDropKind,
        pad_x: f32,
        target_x: f32,
        target_y: f32,
    ) -> Option<Self> {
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
        let start = Vec2::new(target_x, layout.bounds_max.y - 1.5);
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
            kind,
            pad_x,
            target_x,
            target_y,
            firing: true,
            landed_ticks: 0,
        })
    }

    pub(crate) fn drive_retro(&mut self, world: &mut PhysicsWorld, _layout: Layout) {
        let Some(pose) = world.motion(self.body) else {
            self.firing = false;
            return;
        };
        let height = (pose.position.y - (self.target_y + RECOVERY_POD_HALF.y)).max(0.0);
        if height <= 0.12 && pose.linear_velocity.y.abs() <= 0.8 {
            self.firing = false;
            return;
        }
        let g = -world.gravity().y;
        let desired_vy = -(0.6 + height * 0.45).min(14.0);
        let ay = (g + (desired_vy - pose.linear_velocity.y) * 5.0).clamp(0.0, g * 2.8);
        let ax = ((self.target_x - pose.position.x) * 2.5 - pose.linear_velocity.x * 2.0)
            .clamp(-10.0, 10.0);
        let force = Vec2::new(ax, ay) * RECOVERY_POD_MASS;
        world.apply_force(self.body, force, true);
        let torque = (-pose.angle * 3.0 - pose.angular_velocity * 1.5) * RECOVERY_POD_MASS;
        world.apply_torque(self.body, torque, true);
        self.firing = ay > g * 0.2;
    }

    pub(crate) fn post_step(
        &mut self,
        world: &mut PhysicsWorld,
        _layout: Layout,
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
        let height = pose.position.y - (self.target_y + RECOVERY_POD_HALF.y);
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
    /// Build the elevated `2.20 m` heavy launch & foundry trestle, unanchored
    /// Field Foundry hearth, two `75 kg` alloy ingots (to forge `HeavyTank` and
    /// `StarshipCore`), cantilevered gantry deck with two `75 kg` timber fuel
    /// blocks, `130 kg` `CrawlerSled`, and dry `135 kg` heavy booster.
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

        let foundry = ClockFoundry::insert(world, pad_x, deck_y)?;

        // Three 75.0 kg golden alloy/ore ingots staged on the left foundry apron
        // (forging the overhead FoundryCanopy, HeavyTank, and StarshipCore).
        let mut ore_ingots = Vec::with_capacity(CLOCK_ORE_INGOTS.len());
        for (id, offset_x) in CLOCK_ORE_INGOTS.into_iter().zip(CLOCK_ORE_XS) {
            let ingot = insert_timber(
                world,
                id,
                CLOCK_ORE_HALF,
                Vec2::new(pad_x + offset_x, deck_y + CLOCK_ORE_HALF.y),
                0.0,
                8,
            )?;
            world.set_damping(ingot.body, DRAG, DRAG);
            ore_ingots.push(ingot);
        }

        // Cantilevered gantry platform matching `CrewLauncher`'s exact geometry.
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

        // Two 75.0 kg evergreen-density timber fuel blocks staged on the left
        // half of the cantilevered gantry deck, leaving `[-2.65, -0.64]` open
        // for the foundry-forged HeavyTank airlift.
        let mut feedstock = Vec::with_capacity(2);
        for (id, offset_x) in HEAVY_FEEDSTOCK.into_iter().zip([-2.90_f32, -3.55]) {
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
            foundry,
            canopy: None,
            ore_ingots,
            pier,
            pier_joint,
            deck_joint,
            pad,
            booster,
            tank: None,
            starship_core: None,
            feedstock,
            booster_scrap: None,
            flight: None,
            foundry_driver: ClockFoundryDriver::default(),
            launcher: CrewLauncher::default(),
            tool: Fastening::default(),
            ascent: HeavyAscent::OnPad,
            paused: false,
            firing: false,
            foundry_anchored: false,
            canopy_mounted: false,
            core_mounted: false,
            harnessed: false,
            fired: 0,
            origin_y: booster_y,
            height: 0.0,
            apogee: 0.0,
            departed_stage: false,
            launches_completed: 0,
        })
    }

    /// Recommission an intact standing `HeavyMonument` left behind by an
    /// earlier spaceling who escaped by rocket: reuses the exact physical
    /// trestles, `ClockFoundry` (skipping `AnchorFoundry` when its `HULL`
    /// pin is still intact, or honestly re-anchoring if a storm broke it),
    /// cantilevered gantry, `CrawlerSled` (skipping `RollSled`/`LockSled`
    /// when its lock is still intact), and any salvaged `HeavyTank` carried
    /// back onto `gantry_deck`, loading only fresh expendable flight
    /// consumables (dry `HeavyBooster`, 1-3 `75 kg` ingots as needed, two
    /// `75 kg` timber fuel blocks).
    pub(crate) fn recommission_monument(
        monument: HeavyMonument,
        world: &mut PhysicsWorld,
        pilot_entity: PhysicsId,
    ) -> Option<Self> {
        if !monument.intact(world) {
            return None;
        }
        let was_anchored = monument.foundry_anchored(world);
        let tank_was_salvaged = monument.tank_salvaged(world);
        let ingot_was_salvaged = monument.ingot_salvaged(world);
        let staged_feedstock: Vec<LooseWood> = monument
            .salvaged_feedstock
            .iter()
            .copied()
            .filter(|&piece| monument.feedstock_block_staged(world, piece))
            .take(2)
            .collect();
        let canopy = if monument.canopy_intact(world) {
            monument.canopy
        } else {
            if let Some(broken) = monument.canopy {
                let _ = world.remove_connection(broken.joint);
                world.remove_entity(broken.body.body.entity);
            }
            None
        };
        let sled_pose = world.motion(monument.sled.body())?;
        let pad_x = monument.pad_x;
        let deck_y = monument.deck_y;
        let gantry_top_y = deck_y + SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x - 0.002;

        // Clear spent Stage-1 booster (if uncut) and leftover consumables;
        // preserve every surviving structural body/joint, Spaceling #1's
        // salvaged `HeavyTank`, any booster-stripped `75 kg` alloy ingot staged
        // on the left foundry apron, and the `60 kg` charred nozzle scrap.
        world.remove_connection(monument.clamp);
        world.remove_entity(monument.booster.body().entity);
        let salvaged_tank = if tank_was_salvaged {
            if let Some(ref tank) = monument.tank {
                world.set_damping(tank.body(), DRAG, DRAG);
                world.clear_body_forces(tank.body());
            }
            monument.tank
        } else {
            if let Some(old_tank) = monument.tank {
                world.remove_entity(old_tank.body().entity);
            }
            None
        };
        let salvaged_ingot = if ingot_was_salvaged {
            if let Some(ingot) = monument.salvaged_ingot {
                world.set_damping(ingot.body, DRAG, DRAG);
                world.clear_body_forces(ingot.body);
            }
            monument.salvaged_ingot
        } else {
            if let Some(old_ingot) = monument.salvaged_ingot {
                world.remove_entity(old_ingot.body.entity);
            }
            None
        };
        let booster_scrap = monument
            .booster_scrap
            .filter(|scrap| world.contains_body(scrap.body));
        world.remove_entity(CLOCK_STARSHIP_CORE);
        for old_ingot in &monument.ore_ingots {
            world.remove_entity(old_ingot.body.entity);
        }
        for old_block in &monument.feedstock {
            if !monument
                .salvaged_feedstock
                .iter()
                .any(|kept| kept.body == old_block.body)
            {
                world.remove_entity(old_block.body.entity);
            }
        }

        let booster_y = deck_y + SLED_DECK_HEIGHT + ThrusterSpec::HEAVY.half.x;
        let booster = Thruster::insert_with_spec(
            world,
            HEAVY_BOOSTER,
            BodyMotion {
                position: Vec2::new(sled_pose.position.x, booster_y),
                angle: FRAC_PI_2,
                linear_velocity: Vec2::ZERO,
                angular_velocity: 0.0,
            },
            ThrusterSpec::HEAVY,
            0.0,
        )?;

        // Pack only the orbital alloy ingots actually still needed: 1 for
        // StarshipCore, plus 1 if the blast canopy broke, plus 1 if no salvaged
        // HeavyTank was staged, minus 1 if a `75 kg` alloy ingot was already
        // torch-cut from Spaceling #1's spent booster and staged on the apron!
        let total_needed = usize::from(canopy.is_none()) + usize::from(salvaged_tank.is_none()) + 1;
        let mut ore_ingots = Vec::with_capacity(total_needed);
        let mut occupied_xs = Vec::with_capacity(total_needed + 1);
        if let Some(ingot) = salvaged_ingot {
            if let Some(pose) = world.motion(ingot.body) {
                occupied_xs.push(pose.position.x - pad_x);
            }
            ore_ingots.push(ingot);
        }
        if let Some(pilot_pose) = world.motion(body_of(pilot_entity)) {
            let px = pilot_pose.position.x - pad_x;
            let py = pilot_pose.position.y - deck_y;
            if (-9.10..=-6.80).contains(&px) && (-0.20..=1.20).contains(&py) {
                occupied_xs.push(px);
            }
        }
        let extra_ingots = total_needed.saturating_sub(ore_ingots.len());
        let mut next_id = CLOCK_ORE_INGOTS.iter();
        for _ in 0..extra_ingots {
            let Some(&id) = next_id.next() else {
                break;
            };
            let offset_x = CLOCK_ORE_XS
                .iter()
                .copied()
                .find(|&x| occupied_xs.iter().all(|&occ| (x - occ).abs() >= 0.58))
                .or_else(|| {
                    CLOCK_ORE_XS.iter().copied().max_by(|&a, &b| {
                        let da = occupied_xs
                            .iter()
                            .map(|&occ| (a - occ).abs())
                            .fold(f32::INFINITY, f32::min);
                        let db = occupied_xs
                            .iter()
                            .map(|&occ| (b - occ).abs())
                            .fold(f32::INFINITY, f32::min);
                        da.total_cmp(&db)
                    })
                })
                .unwrap_or(CLOCK_ORE_XS[0]);
            let ingot = insert_timber(
                world,
                id,
                CLOCK_ORE_HALF,
                Vec2::new(pad_x + offset_x, deck_y + CLOCK_ORE_HALF.y),
                0.0,
                8,
            )?;
            world.set_damping(ingot.body, DRAG, DRAG);
            occupied_xs.push(offset_x);
            ore_ingots.push(ingot);
        }

        // Preserve up to two locally harvested `75.0 kg` Clock `Evergreen`
        // timber blocks staged on `gantry_deck`, and pack only the remaining
        // orbital timber blocks needed to reach `150.0 kg` full propellant.
        let mut feedstock = Vec::with_capacity(2);
        let mut feed_occupied_xs = Vec::with_capacity(3);
        for piece in staged_feedstock {
            world.set_damping(piece.body, DRAG, DRAG);
            world.clear_body_forces(piece.body);
            if let Some(pose) = world.motion(piece.body) {
                feed_occupied_xs.push(pose.position.x - pad_x);
            }
            feedstock.push(piece);
        }
        if let Some(pilot_pose) = world.motion(body_of(pilot_entity)) {
            let px = pilot_pose.position.x - pad_x;
            let py = pilot_pose.position.y - deck_y;
            if (-4.05..=-2.20).contains(&px) && (py >= gantry_top_y - deck_y - 0.20) {
                feed_occupied_xs.push(px);
            }
        }
        let extra_feedstock = 2_usize.saturating_sub(feedstock.len());
        let feed_slots = [-2.90_f32, -3.55];
        let mut next_feed_id = HEAVY_FEEDSTOCK.into_iter();
        for _ in 0..extra_feedstock {
            let Some(id) = next_feed_id.next() else {
                break;
            };
            let offset_x = feed_slots
                .iter()
                .copied()
                .find(|&x| feed_occupied_xs.iter().all(|&occ| (x - occ).abs() >= 0.56))
                .or_else(|| {
                    feed_slots.iter().copied().max_by(|&a, &b| {
                        let da = feed_occupied_xs
                            .iter()
                            .map(|&occ| (a - occ).abs())
                            .fold(f32::INFINITY, f32::min);
                        let db = feed_occupied_xs
                            .iter()
                            .map(|&occ| (b - occ).abs())
                            .fold(f32::INFINITY, f32::min);
                        da.total_cmp(&db)
                    })
                })
                .unwrap_or(feed_slots[0]);
            let block = insert_timber(
                world,
                id,
                Vec2::splat(0.25),
                Vec2::new(pad_x + offset_x, gantry_top_y + 0.25),
                0.0,
                8,
            )?;
            world.set_damping(block.body, DRAG, DRAG);
            feed_occupied_xs.push(offset_x);
            feedstock.push(block);
        }

        let foundry =
            ClockFoundry::from_existing(monument.foundry, monument.foundry_pin, was_anchored);
        let pad = HeavyLaunchPad {
            sled: monument.sled,
            sled_support: deck_collider(HEAVY_RIGHT_TRESTLE),
            sled_lock: monument.sled_lock,
            gantry_deck: monument.gantry_deck,
            clamp: JointId::new(HEAVY_BOOSTER, JointRole::PRIMARY),
            harness: JointId::new(pilot_entity, JointRole::new(31)),
            payload: None,
        };

        Some(Self {
            pad_x,
            deck_y,
            trestles: monument.trestles,
            trestle_pins: monument.trestle_pins,
            foundry,
            canopy,
            ore_ingots,
            pier: monument.pier,
            pier_joint: monument.pier_joint,
            deck_joint: monument.deck_joint,
            pad,
            booster,
            tank: salvaged_tank,
            starship_core: None,
            feedstock,
            booster_scrap,
            flight: None,
            foundry_driver: ClockFoundryDriver::default(),
            launcher: CrewLauncher::default(),
            tool: Fastening::default(),
            ascent: HeavyAscent::OnPad,
            paused: true,
            firing: false,
            foundry_anchored: was_anchored,
            canopy_mounted: canopy.is_some(),
            core_mounted: false,
            harnessed: false,
            fired: 0,
            origin_y: booster_y,
            height: 0.0,
            apogee: 0.0,
            departed_stage: false,
            launches_completed: monument.launches_completed,
        })
    }

    pub(crate) fn canopy_intact(&self, world: &PhysicsWorld) -> bool {
        let foundry_ok = self.foundry.anchored(world, self.trestles[0]);
        self.canopy
            .is_some_and(|canopy| canopy.anchored(world, foundry_ok))
    }

    pub(crate) fn canopy_covers(&self, world: &PhysicsWorld, feet: Vec2) -> bool {
        let foundry_ok = self.foundry.anchored(world, self.trestles[0]);
        self.canopy
            .is_some_and(|canopy| canopy.covers(world, foundry_ok, feet))
    }

    pub(crate) fn is_stopped(&self) -> bool {
        self.ascent == HeavyAscent::OnPad
            && (self.foundry_driver.phase == FoundryPhase::Stopped
                || (matches!(
                    self.foundry_driver.phase,
                    FoundryPhase::HandedOffToCrew | FoundryPhase::ReadyForBoard
                ) && self.launcher.stage() == CrewLaunchStage::Stopped))
    }

    pub(crate) fn view(&self) -> Option<CrewLaunchView<'_>> {
        let tank = self.tank.as_ref()?;
        Some(CrewLaunchView {
            pad: self.pad,
            booster: &self.booster,
            tank,
            feedstock: &self.feedstock,
            airborne: self.flight.is_some(),
        })
    }

    pub(crate) fn diagnostics(&self) -> ClockCrewLaunch {
        let stage = match self.ascent {
            HeavyAscent::OnPad => match self.foundry_driver.phase {
                FoundryPhase::AnchorFoundry => ClockCrewLaunchStage::AnchorFoundry,
                FoundryPhase::FetchOreCanopy => ClockCrewLaunchStage::FetchOreCanopy,
                FoundryPhase::SmeltCanopy => ClockCrewLaunchStage::SmeltCanopy,
                FoundryPhase::FetchOreTank => ClockCrewLaunchStage::FetchOreTank,
                FoundryPhase::SmeltTank => ClockCrewLaunchStage::SmeltTank,
                FoundryPhase::AirliftTank => ClockCrewLaunchStage::AirliftTank,
                FoundryPhase::FetchOreCore => ClockCrewLaunchStage::FetchOreCore,
                FoundryPhase::SmeltCore => ClockCrewLaunchStage::SmeltCore,
                FoundryPhase::AirliftCore => ClockCrewLaunchStage::AirliftCore,
                FoundryPhase::MountCore => ClockCrewLaunchStage::MountCore,
                FoundryPhase::Stopped => ClockCrewLaunchStage::Stopped,
                FoundryPhase::HandedOffToCrew | FoundryPhase::ReadyForBoard => {
                    map_crew_stage(self.launcher.stage())
                }
            },
            HeavyAscent::BoosterBurn => ClockCrewLaunchStage::BoosterBurn,
            HeavyAscent::StageSeparation => ClockCrewLaunchStage::StageSeparation,
            HeavyAscent::StarshipClimb => ClockCrewLaunchStage::StarshipClimb,
            HeavyAscent::Escaped => ClockCrewLaunchStage::Escaped,
        };
        let fuel_grams = self.tank.as_ref().map_or(0, |t| {
            (t.fuel() * 1_000_000.0).round().clamp(0.0, 999_999.0) as u32
        });
        ClockCrewLaunch {
            stage,
            foundry_anchored: self.foundry_anchored,
            canopy_mounted: self.canopy_mounted,
            casts_completed: self.foundry.casts_completed,
            core_mounted: self.core_mounted,
            fuel_grams,
            firing: self.firing,
            harnessed: self.harnessed,
            airborne: self.flight.is_some(),
            separated: matches!(
                self.ascent,
                HeavyAscent::StageSeparation | HeavyAscent::StarshipClimb | HeavyAscent::Escaped
            ),
            height_milli: (self.height * 1000.0).round() as i32,
            apogee_milli: (self.apogee * 1000.0).round() as i32,
            escaped: self.ascent == HeavyAscent::Escaped,
        }
    }

    pub(crate) fn can_grip(
        &self,
        sled_locked: bool,
        mounted: bool,
        core_mounted: bool,
        collider: ColliderId,
    ) -> bool {
        if self.flight.is_some() {
            return false;
        }
        (!sled_locked && self.pad.sled.is_handle(collider))
            || (!mounted && self.tank.as_ref().is_some_and(|t| collider == t.collider()))
            || (!core_mounted
                && self
                    .starship_core
                    .is_some_and(|c| c.body.entity == collider.entity))
            || self
                .ore_ingots
                .iter()
                .any(|piece| piece.body.entity == collider.entity)
            || self
                .feedstock
                .iter()
                .any(|piece| piece.body.entity == collider.entity)
    }

    pub(in crate::stranded) fn on_complex(&self, suit: SpacelingSnapshot) -> bool {
        let Some(support) = suit.support else {
            return false;
        };
        let entity = support.collider.entity;
        entity == HEAVY_LEFT_TRESTLE
            || entity == HEAVY_RIGHT_TRESTLE
            || entity == CLOCK_FOUNDRY
            || entity == HEAVY_GANTRY_PIER
            || entity == HEAVY_GANTRY_DECK
            || entity == HEAVY_SLED
            || entity == HEAVY_BOOSTER
            || entity == HEAVY_TANK
            || entity == CLOCK_STARSHIP_CORE
            || self.ore_ingots.iter().any(|p| p.body.entity == entity)
            || self.feedstock.iter().any(|p| p.body.entity == entity)
    }

    pub(in crate::stranded) fn near_complex(&self, feet: Vec2) -> bool {
        feet.x >= self.pad_x - HEAVY_LEFT_OUTER - 0.50
            && feet.x <= self.pad_x + HEAVY_RIGHT_OUTER + 0.50
            && feet.y >= self.deck_y - 0.35
            && feet.y <= self.deck_y + CANOPY_ELEVATION + 1.0
    }

    fn revisit_spot(&self, world: &PhysicsWorld) -> Vec2 {
        let gantry_top = self.deck_y + SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x;
        let foundry_top = self.deck_y + 2.0 * CLOCK_FOUNDRY_HALF.y;
        let canopy_up = self.canopy_intact(world);
        // Never target directly beneath a mounted overhead blast canopy; land
        // on the open gantry deck instead and step down smoothly onto the hearth.
        let foundry_entry = if canopy_up {
            Vec2::new(self.pad_x - 1.55, gantry_top)
        } else {
            Vec2::new(self.pad_x + CLOCK_FOUNDRY_X, foundry_top)
        };
        if !self.foundry.anchored(world, self.trestles[0]) || self.tank.is_none() {
            return foundry_entry;
        }
        let tank = self.tank.as_ref().expect("checked tank");
        let tank_mounted = self.pad.mounted(world, &self.booster, tank);
        let tank_on_gantry = world.motion(tank.body()).is_some_and(|m| {
            m.position.y >= gantry_top - 0.20 && m.position.x >= self.pad_x - 4.25
        });
        if !tank_mounted && !tank_on_gantry {
            return foundry_entry;
        }
        if !self.pad.sled_locked(world) {
            return Vec2::new(self.pad_x + 1.88, self.deck_y);
        }
        if !tank_mounted && tank_on_gantry {
            let tx = world
                .motion(tank.body())
                .map_or(self.pad_x - 1.60, |m| m.position.x);
            let land_x = if tx >= self.pad_x - 1.90 {
                (tx - 0.56).clamp(self.pad_x - 2.30, self.pad_x - 1.10)
            } else {
                (tx + 0.72).clamp(self.pad_x - 2.30, self.pad_x - 0.90)
            };
            return Vec2::new(land_x, gantry_top);
        }
        let needs_core_smelt =
            tank_mounted && tank.remaining_capacity() <= 1e-4 && self.starship_core.is_none();
        if needs_core_smelt {
            return foundry_entry;
        }
        Vec2::new(self.pad_x - 1.55, gantry_top)
    }

    /// Pause assembly cleanly on a Clock event without losing anchored foundry,
    /// forged hardware, locked sled, clamped tank, or pressed propellant mass.
    /// Once ignited, ascent never pauses.
    pub(crate) fn pause(&mut self, world: &mut PhysicsWorld, spaceling: &mut SpacelingAssembly) {
        if self.flight.is_some() {
            return;
        }
        spaceling.release_grip(world);
        self.tool = Fastening::default();
        self.foundry.reset_work();
        self.foundry_driver.reset_transient();
        self.paused = true;
    }

    /// Pre-step Stage-1 heavy booster ignition/burn and Stage-2 unfolded
    /// `StarshipCore` Spacewars-spec main engine thrust (`45.0 m/s^2`).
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
        if self.ascent == HeavyAscent::StarshipClimb {
            let Some(core) = self.starship_core else {
                self.firing = false;
                return;
            };
            let (Some(core_pose), Some(pilot_pose)) =
                (world.motion(core.body), world.motion(pilot.body()))
            else {
                self.firing = false;
                return;
            };
            // Verify the pilot's real structural harness to StarshipCore is
            // still intact before lighting the Stage-2 starship drive.
            let harnessed_to_core = pilot.harness(world) == Some(self.pad.harness)
                && world.connection(self.pad.harness).is_some_and(|c| {
                    c.failure.is_none() && c.root_body == core.body && c.body == pilot.body()
                });
            if !harnessed_to_core {
                self.firing = false;
                return;
            }
            let m_core = world.body_mass(core.body).unwrap_or(STARSHIP_CORE_MASS);
            let m_pilot = world.body_mass(pilot.body()).unwrap_or(0.2507);
            // Use the upright pilot's skyward frame (`pilot_pose.angle`, always
            // near 0.0 regardless of the square-symmetric core's 90°/180° bolt
            // orientation) and apply thrust through the combined vehicle CoM.
            let sky_angle = pilot_pose.angle;
            // In 2D right-handed coords, `Vec2::Y.rotate_radians(+theta)` tilts
            // LEFT (`-x`), so positive x-error (`core.x > pad_x`) commands a
            // positive (leftward) tilt to cancel Stage-1 drift and exit cleanly
            // through the top of 4:3, 5:3, and 16:9 frames (`cos(0.55)*45 = 38.4 m/s^2 > 18`).
            let target_tilt = ((core_pose.position.x - self.pad_x) * 0.025
                + core_pose.linear_velocity.x * 0.055)
                .clamp(-0.55, 0.55);
            let thrust_dir = Vec2::Y.rotate_radians(sky_angle);
            world.apply_force(
                core.body,
                thrust_dir * (m_core * STARSHIP_THRUST_ACCEL),
                true,
            );
            world.apply_force(
                pilot.body(),
                thrust_dir * (m_pilot * STARSHIP_THRUST_ACCEL),
                true,
            );
            let i_core = world.dynamic_body_inertia(core.body).unwrap_or(0.002);
            let i_pilot = world.dynamic_body_inertia(pilot.body()).unwrap_or(0.02);
            // Critically damped attitude stabilization scaled by true body
            // rotational inertia (`omega_n = 8 rad/s`, `kd * dt = 0.27 << 2`).
            let accel_alpha = (target_tilt - sky_angle) * 64.0 - pilot_pose.angular_velocity * 16.0;
            world.apply_torque(core.body, accel_alpha * i_core, true);
            world.apply_torque(pilot.body(), accel_alpha * i_pilot, true);
            self.firing = true;
            self.fired += 1;
            return;
        }

        let burned = if let Some(flight) = &self.flight {
            if self.ascent == HeavyAscent::BoosterBurn && self.firing {
                if let Some(tank) = &mut self.tank {
                    flight.fire(world, &mut self.booster, tank, 0.0, DT) > 0.0
                } else {
                    false
                }
            } else {
                false
            }
        } else if around.quiet_floor()
            && self.foundry_driver.phase == FoundryPhase::ReadyForBoard
            && self.launcher.fire_held()
        {
            if let Some(tank) = &mut self.tank {
                self.flight = self
                    .pad
                    .ignite(pilot, world, &mut self.booster, tank, 0.0, DT);
                if self.flight.is_some() {
                    if let Some(pose) = world.motion(pilot.body()) {
                        self.origin_y = pose.position.y;
                    }
                    world.set_damping(self.booster.body(), 0.0, 0.0);
                    world.set_damping(tank.body(), 0.0, 0.0);
                    if let Some(core) = self.starship_core {
                        world.set_damping(core.body, 0.0, 0.0);
                    }
                    self.ascent = HeavyAscent::BoosterBurn;
                }
                self.flight.is_some()
            } else {
                false
            }
        } else {
            false
        };
        self.firing = burned;
        if burned {
            self.fired += 1;
        }
    }

    /// Clear thrust forces after the physics step, track altitude & exhaust
    /// puffs, and return `true` the tick the crewed `StarshipCore` clears the
    /// top of the Clock frame into space.
    pub(crate) fn post_step(
        &mut self,
        pilot: &mut SpacelingAssembly,
        world: &mut PhysicsWorld,
        layout: Layout,
        puffs: &mut Vec<Puff>,
        age: u64,
    ) -> bool {
        self.foundry.tick_flash();
        if world.contains_body(self.booster.body()) {
            world.clear_body_forces(self.booster.body());
        }
        if let Some(tank) = &self.tank
            && world.contains_body(tank.body())
        {
            world.clear_body_forces(tank.body());
        }
        if let Some(core) = self.starship_core
            && world.contains_body(core.body)
        {
            world.clear_body_forces(core.body);
        }
        if self.ascent == HeavyAscent::StarshipClimb && world.contains_body(pilot.body()) {
            world.clear_body_forces(pilot.body());
        }
        self.foundry_anchored = self.foundry.anchored(world, self.trestles[0]);
        self.canopy_mounted = self.canopy_intact(world);
        self.core_mounted = self.starship_core.is_some()
            && self
                .tank
                .as_ref()
                .is_some_and(|t| self.pad.payload_mounted(world, t));
        self.harnessed = self
            .tank
            .as_ref()
            .is_some_and(|t| self.pad.harnessed(pilot, world, t));
        if let Some(pose) = world.motion(pilot.body()) {
            let h = pose.position.y - self.origin_y;
            self.height = h;
            if h > self.apogee {
                self.apogee = h;
            }
            if self.flight.is_some() && pose.position.y > layout.bounds_max.y + DEPARTURE_MARGIN {
                pilot.detach_harness(world);
                if let Some(core) = self.starship_core.take() {
                    if let Some(stage) = self.pad.payload.take() {
                        world.remove_connection(stage.clamp);
                    }
                    world.remove_entity(core.body.entity);
                }
                self.harnessed = false;
                self.firing = false;
                self.ascent = HeavyAscent::Escaped;
                return true;
            }
        }
        if self.ascent == HeavyAscent::StarshipClimb
            && self.firing
            && age.is_multiple_of(2)
            && let Some(core) = self.starship_core
            && let Some(pose) = world.motion(core.body)
        {
            let up = Vec2::Y.rotate_radians(pose.angle);
            puffs.push(Puff {
                point: pose.position - up * (STARSHIP_CORE_HALF.y + 0.30),
                tick: age,
            });
        }
        if let Some(pose) = world.motion(self.booster.body()) {
            if self.ascent == HeavyAscent::BoosterBurn && self.firing && age.is_multiple_of(2) {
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
                if let Some(tank) = &self.tank {
                    world.remove_entity(tank.body().entity);
                }
                self.departed_stage = true;
            }
        }
        false
    }

    pub(crate) fn into_monument(self, layout: Layout) -> HeavyMonument {
        HeavyMonument {
            pad_x: self.pad_x,
            deck_y: self.deck_y,
            trestles: self.trestles,
            trestle_pins: self.trestle_pins,
            foundry: self.foundry.hearth,
            foundry_pin: self.foundry.pin,
            canopy: self.canopy,
            ore_ingots: self.ore_ingots,
            pier: self.pier,
            pier_joint: self.pier_joint,
            gantry_deck: self.pad.gantry_deck,
            deck_joint: self.deck_joint,
            sled: self.pad.sled,
            sled_lock: self.pad.sled_lock,
            clamp: self.pad.clamp,
            booster: self.booster,
            tank: self.tank,
            feedstock: self.feedstock,
            salvaged_ingot: None,
            booster_scrap: self.booster_scrap,
            salvaged_feedstock: Vec::new(),
            stage_removed: self.departed_stage,
            launches_completed: self.launches_completed.saturating_add(1),
            repair_elapsed: 0.0,
            repair_bent: None,
            repair_hand: None,
            floor_span: [
                layout.bounds_min.x + layout.frame_width,
                layout.bounds_max.x - layout.frame_width,
            ],
            salvage: MonumentSalvage::default(),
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

    /// If the pilot is standing on `ARENA_FLOOR` tucked immediately beside the
    /// left or right heavy trestle sill overhang, take a short step outward
    /// before taking off upward toward or across the elevated trestle.
    fn step_clear_of_trestle_sill(
        &mut self,
        suit: SpacelingSnapshot,
        pad_x: f32,
        floor_y: f32,
        target_x: f32,
    ) -> bool {
        if !suit.grounded() || suit.needs_get_up() || (self.feet.y - floor_y).abs() > 0.45 {
            return false;
        }
        let pad_left = pad_x - HEAVY_LEFT_OUTER;
        let pad_right = pad_x + HEAVY_RIGHT_OUTER;
        let min_bound = self.layout.bounds_min.x + self.layout.frame_width + 0.45;
        let max_bound = self.layout.bounds_max.x - self.layout.frame_width - 0.45;
        let step_dx = if self.feet.x <= pad_left && target_x > pad_left {
            let clear_x = (pad_left - 0.85).max(min_bound);
            (clear_x - self.feet.x < -0.10).then_some(clear_x - self.feet.x)
        } else if self.feet.x >= pad_right && target_x < pad_right {
            let clear_x = (pad_right + 0.85).min(max_bound);
            (clear_x - self.feet.x > 0.10).then_some(clear_x - self.feet.x)
        } else {
            None
        };
        let Some(step_dx) = step_dx else {
            return false;
        };
        let walk = (step_dx * 2.2).clamp(-0.55, 0.55);
        self.facing = walk.signum();
        if self.phase != Phase::Walking {
            self.enter(Phase::Walking);
        }
        self.control = SpacelingControl {
            walk,
            jump_held: false,
        };
        self.place = Place::Floor(self.feet);
        true
    }

    /// Walk or fly to any unbolted-yet-upright heavy trestle bent on a standing
    /// `HeavyMonument` and physically drive its `1.0 s` `HULL` floor anchor
    /// back into `ARENA_FLOOR` before calling `SpaceportResupply`.
    pub(in crate::stranded) fn tend_monument_repair(
        &mut self,
        world: &mut PhysicsWorld,
        suit: SpacelingSnapshot,
        around: Surroundings<'_>,
        monument: &mut HeavyMonument,
    ) -> bool {
        if self.heavy_launch.is_some() || self.launch.is_some() || self.launch_prep.is_some() {
            return false;
        }
        if !around.quiet_floor() {
            monument.reset_repair();
            return false;
        }
        let Some(bent) = monument.next_repairable_bent(world, self.feet.x) else {
            monument.reset_repair();
            return false;
        };
        let spot = monument.repair_stand_spot(bent);
        let dx = spot.x - self.feet.x;
        let dy = (self.feet.y - spot.y).abs();

        // 1. Standing right beside the unbolted pier footing on ARENA_FLOOR.
        if dx.abs() <= 0.65 && dy <= 0.45 && suit.grounded() && !suit.needs_get_up() {
            if self.spaceling.grip(world).is_some() {
                self.spaceling.release_grip(world);
                monument.reset_repair();
                return true;
            }
            if dx.abs() > 0.16 {
                monument.reset_repair();
                let walk = (dx * 2.2).clamp(-0.45, 0.45);
                self.facing = walk.signum();
                self.control = SpacelingControl {
                    walk,
                    jump_held: false,
                };
                if self.phase != Phase::Walking {
                    self.enter(Phase::Walking);
                }
                self.place = Place::Floor(self.feet);
                return true;
            }
            let want_facing = if bent == 0 { 1.0 } else { -1.0 };
            if self.facing * want_facing < 0.0 {
                monument.reset_repair();
                self.facing = want_facing;
                self.control = SpacelingControl {
                    walk: 0.12 * want_facing,
                    jump_held: false,
                };
                if self.phase != Phase::Walking {
                    self.enter(Phase::Walking);
                }
                self.place = Place::Floor(self.feet);
                return true;
            }
            if suit.relative_speed.abs() > 0.16 {
                monument.reset_repair();
                self.control = SpacelingControl::default();
                if self.phase != Phase::Standing {
                    self.enter(Phase::Standing);
                }
                self.place = Place::Floor(self.feet);
                return true;
            }
            monument.step_repair_trestle(
                world,
                bent,
                suit,
                self.spaceling.spec().half_height(),
                false,
                DT,
            );
            self.control = SpacelingControl::default();
            if self.phase != Phase::Standing {
                self.enter(Phase::Standing);
            }
            self.place = Place::Floor(self.feet);
            return true;
        }

        // 2. Walk directly along open floor on the same outer side of the monument.
        monument.reset_repair();
        let outer_clear = dy <= 0.45
            && suit.grounded()
            && !suit.needs_get_up()
            && dx.abs() <= 6.0
            && ((bent == 0 && self.feet.x <= monument.pad_x - HEAVY_LEFT_OUTER - 0.10)
                || (bent == 1 && self.feet.x >= monument.pad_x + HEAVY_RIGHT_OUTER + 0.10));
        if outer_clear {
            self.spaceling.release_grip(world);
            let walk = (dx * 1.8).clamp(-0.55, 0.55);
            if walk != 0.0 {
                self.facing = walk.signum();
            }
            self.control = SpacelingControl {
                walk,
                jump_held: false,
            };
            if self.phase != Phase::Walking {
                self.enter(Phase::Walking);
            }
            self.place = Place::Floor(self.feet);
            return true;
        }

        // 3. Otherwise fly cleanly to the pier footing (or an open intermediate
        //    waypoint across the Clock floor or gantry deck). Step clear of the
        //    trestle sill overhang before taking off upward across the complex.
        if suit.grounded() && !suit.needs_get_up() {
            self.spaceling.release_grip(world);
            let pad_left = monument.pad_x - HEAVY_LEFT_OUTER;
            let pad_right = monument.pad_x + HEAVY_RIGHT_OUTER;
            let crossing_pad = (self.feet.x <= pad_left && spot.x >= pad_right)
                || (self.feet.x >= pad_right && spot.x <= pad_left);
            if crossing_pad
                && self.step_clear_of_trestle_sill(suit, monument.pad_x, monument.floor_y(), spot.x)
            {
                return true;
            }
            if self.spaceling.energy() >= 0.85 {
                let gantry_top =
                    monument.deck_y + SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x;
                let gantry_hop = Vec2::new(monument.pad_x - 1.55, gantry_top);
                let destination = if crossing_pad && self.reachable(world, gantry_hop) {
                    gantry_hop
                } else if !crossing_pad && self.reachable(world, spot) {
                    spot
                } else if self.reachable(world, gantry_hop)
                    && (self.feet.x - gantry_hop.x).abs() > 1.2
                {
                    gantry_hop
                } else {
                    let pad_min = pad_left - 0.8;
                    let pad_max = pad_right + 0.8;
                    let mid_x = (self.feet.x + spot.x) * 0.5;
                    let drain = self.layout.drain_half_width() + 1.2;
                    let mut safe_x = if mid_x.abs() < drain {
                        drain * (spot.x - self.feet.x).signum()
                    } else {
                        mid_x
                    };
                    if safe_x > pad_min && safe_x < pad_max {
                        let right_clear = pad_max + 0.4;
                        let left_clear = pad_min - 0.4;
                        let min_bound = self.layout.bounds_min.x + self.layout.frame_width + 1.2;
                        let max_bound = self.layout.bounds_max.x - self.layout.frame_width - 1.2;
                        safe_x = if (self.feet.x - right_clear).abs()
                            <= (self.feet.x - left_clear).abs()
                            && right_clear <= max_bound
                            && right_clear.abs() >= drain
                        {
                            right_clear
                        } else if left_clear >= min_bound && left_clear.abs() >= drain {
                            left_clear
                        } else {
                            right_clear.clamp(min_bound, max_bound)
                        };
                    }
                    Vec2::new(safe_x, self.layout.floor_y)
                };
                self.fly(Place::Floor(destination));
                return true;
            }
            // Recharge in place rather than wandering away from a repairable monument.
            self.control = SpacelingControl::default();
            if self.phase != Phase::Standing {
                self.enter(Phase::Standing);
            }
            return true;
        }
        false
    }

    /// Walk or fly to Spaceling #1's returned spent Stage-1 wreckage on the
    /// Clock floor, physically unbolt `monument.clamp` (`1.0 s`) and carry the
    /// empty `45 kg` `HeavyTank` upright onto `gantry_deck`, then return to
    /// torch-cut a `75 kg` alloy ingot (`SALVAGED_INGOT`) from the spent
    /// `135 kg` `HeavyBooster` and carry it onto the left foundry apron before
    /// `SpaceportResupply` is dispatched.
    pub(in crate::stranded) fn tend_monument_salvage(
        &mut self,
        world: &mut PhysicsWorld,
        suit: SpacelingSnapshot,
        around: Surroundings<'_>,
        monument: &mut HeavyMonument,
    ) -> bool {
        if self.heavy_launch.is_some() || self.launch.is_some() || self.launch_prep.is_some() {
            return false;
        }
        monument.salvage.grip_cooldown = monument.salvage.grip_cooldown.saturating_sub(1);
        if !around.quiet_floor() || !monument.intact(world) {
            monument.reset_salvage();
            return false;
        }
        let tank_info = monument.tank.as_ref().map(|t| (t.body(), t.collider()));
        let holding_tank = tank_info.is_some_and(|(_, col)| {
            self.spaceling
                .grip(world)
                .is_some_and(|g| g.collider == col)
        });
        let holding_ingot = monument.salvaged_ingot.is_some_and(|ingot| {
            self.spaceling
                .grip(world)
                .is_some_and(|g| g.collider.entity == ingot.body.entity)
        });
        let held_timber = self
            .spaceling
            .grip(world)
            .and_then(|g| monument.is_harvest_timber_collider(world, around.grove, g.collider));
        if !holding_tank
            && !holding_ingot
            && held_timber.is_none()
            && monument.stage_returning(world, self.layout)
        {
            monument.reset_salvage();
            return false;
        }
        if !holding_tank
            && (holding_ingot || held_timber.is_some() || !monument.tank_salvageable(world))
        {
            if holding_ingot || (held_timber.is_none() && monument.booster_salvageable(world)) {
                return self.tend_monument_booster_salvage(world, suit, monument, holding_ingot);
            }
            if held_timber.is_some() || monument.timber_salvageable(world, around.grove) {
                return self.tend_monument_timber_salvage(
                    world,
                    suit,
                    around.grove,
                    monument,
                    held_timber,
                );
            }
            monument.reset_salvage();
            // If standing inside the orbital ingot drop slots (`[-8.10, -6.85]`)
            // to the right of any staged `SALVAGED_INGOT`, step right onto
            // `ClockFoundry` (`-6.05`) so orbital ingots never spawn on the suit
            // (never walking right INTO a `SALVAGED_INGOT` sitting ahead of us!).
            let ingot_to_right = monument.salvaged_ingot.is_some_and(|ingot| {
                world
                    .motion(ingot.body)
                    .is_some_and(|m| m.position.x > self.feet.x - 0.15)
            });
            let in_ingot_drop_zone = suit.grounded()
                && !suit.needs_get_up()
                && !ingot_to_right
                && suit
                    .support
                    .is_some_and(|s| s.collider.entity == HEAVY_LEFT_TRESTLE)
                && self.feet.x >= monument.pad_x - 8.15
                && self.feet.x <= monument.pad_x - 6.85;
            if in_ingot_drop_zone {
                let step_up = self.feet.x >= monument.pad_x - 7.35
                    && self.feet.y < monument.deck_y + 2.0 * CLOCK_FOUNDRY_HALF.y - 0.02;
                self.facing = 1.0;
                if self.phase != Phase::Walking {
                    self.enter(Phase::Walking);
                }
                self.control = SpacelingControl {
                    walk: 0.48,
                    jump_held: step_up,
                };
                self.place = Place::Floor(self.feet);
                return true;
            }
            // Wait calmly on the spaceport or clear outer floor while
            // SpaceportResupply descends so idle wandering never drops
            // into the sealed exhaust pit underneath the trestle.
            let on_spaceport = suit.grounded()
                && !suit.needs_get_up()
                && suit.support.is_some_and(|s| {
                    let e = s.collider.entity;
                    e == HEAVY_GANTRY_DECK
                        || e == HEAVY_LEFT_TRESTLE
                        || e == CLOCK_FOUNDRY
                        || e == HEAVY_RIGHT_TRESTLE
                        || e == HEAVY_SLED
                });
            let on_clear_outer_floor = suit.grounded()
                && !suit.needs_get_up()
                && (self.feet.y - monument.floor_y()).abs() <= 0.45
                && (self.feet.x <= monument.pad_x - HEAVY_LEFT_OUTER - 0.40
                    || self.feet.x >= monument.pad_x + HEAVY_RIGHT_OUTER + 0.40);
            if on_spaceport || on_clear_outer_floor {
                if self.phase != Phase::Standing {
                    self.enter(Phase::Standing);
                }
                self.control = SpacelingControl::default();
                self.place = Place::Floor(self.feet);
                return true;
            }
            return false;
        }
        let Some((tank_body, tank_collider)) = tank_info else {
            monument.reset_salvage();
            return false;
        };
        let Some(tank_pose) = world.motion(tank_body) else {
            monument.reset_salvage();
            return false;
        };

        monument.salvage.elapsed_ticks += 1;
        if monument.salvage.elapsed_ticks > SALVAGE_TIMEOUT_TICKS {
            if holding_tank {
                self.spaceling.release_grip(world);
            }
            monument.reset_salvage();
            monument.salvage.abandoned = true;
            return false;
        }

        let floor_y = monument.floor_y();
        let deck_y = monument.deck_y;
        let gantry_top = monument.gantry_top();
        let gantry_local_y = SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x - 0.002;
        let half_h = self.spaceling.spec().half_height();
        let pad_left = monument.pad_x - HEAVY_LEFT_OUTER;
        let pad_right = monument.pad_x + HEAVY_RIGHT_OUTER;

        // 1. Holding the unbolted 45 kg HeavyTank: carry it back onto the
        //    clear right loading bay of `gantry_deck` and stage it upright.
        if holding_tank {
            monument.salvage.unclamp_elapsed = 0.0;
            monument.salvage.hand = None;
            let loc = tank_pose.position - Vec2::new(monument.pad_x, deck_y);
            let on_deck = suit
                .support
                .is_some_and(|s| s.collider.entity == HEAVY_GANTRY_DECK);
            let on_right_trestle = suit.support.is_some_and(|s| {
                s.collider.entity == HEAVY_RIGHT_TRESTLE || s.collider.entity == HEAVY_SLED
            });
            let on_left_trestle = suit.support.is_some_and(|s| {
                s.collider.entity == HEAVY_LEFT_TRESTLE || s.collider.entity == CLOCK_FOUNDRY
            });
            let over_gantry_tip = on_deck
                || (!suit.grounded()
                    && monument.salvage.carry.is_none()
                    && self.feet.x >= monument.pad_x - 4.05
                    && self.feet.x <= monument.pad_x - 0.55
                    && self.feet.y >= gantry_top - 0.10
                    && self.feet.y <= gantry_top + 1.05);
            let in_gantry_bay = over_gantry_tip
                && loc.x >= -3.85
                && loc.x <= -0.65
                && loc.y >= gantry_local_y - 0.15;

            if in_gantry_bay {
                monument.salvage.carry = None;
                monument.salvage.carry_target = None;
                monument.salvage.carry_airborne_ticks = 0;
                let upright_sin = libm::sinf(tank_pose.angle).abs();
                if upright_sin >= 0.92 {
                    if on_deck && loc.x > -1.05 {
                        if self.phase != Phase::Walking {
                            self.enter(Phase::Walking);
                        }
                        self.control = SpacelingControl {
                            walk: -0.28,
                            jump_held: false,
                        };
                    } else if on_deck && loc.x < -1.60 && self.feet.x < monument.pad_x - 0.95 {
                        let walk = if tank_pose.linear_velocity.x < 0.40 {
                            0.24
                        } else {
                            0.0
                        };
                        if self.phase != Phase::Walking {
                            self.enter(Phase::Walking);
                        }
                        self.control = SpacelingControl {
                            walk,
                            jump_held: false,
                        };
                    } else {
                        // Hold steady until boots are planted on `gantry_deck`
                        // and tank velocity decays, then release cleanly inside
                        // `[-1.72, -1.05]` (well clear of `-2.65` feedstock and
                        // `-0.284` right lip so `CrewLauncher::GripTank` stands
                        // flat on open deck).
                        if on_deck
                            && monument.salvage.grip_cooldown == 0
                            && suit.relative_speed.abs() <= 0.20
                            && tank_pose.linear_velocity.length() <= 0.30
                        {
                            self.spaceling.release_grip(world);
                            monument.salvage.grip_cooldown = 36;
                        }
                        if self.phase != Phase::Standing {
                            self.enter(Phase::Standing);
                        }
                        self.control = SpacelingControl::default();
                    }
                } else if upright_sin >= 0.84
                    && loc.x >= -3.55
                    && loc.x <= -0.95
                    && loc.y <= gantry_local_y + 0.95
                    && self.feet.y <= gantry_top + 1.05
                    && monument.salvage.grip_cooldown == 0
                {
                    // Rotated decisively past 57 deg (well past the 40.6 deg
                    // corner equilibrium) on `gantry_deck`: release grip now so
                    // gravity snaps the tank flat onto its wide 0.56 m base.
                    self.spaceling.release_grip(world);
                    monument.salvage.grip_cooldown = 36;
                    if self.phase != Phase::Standing {
                        self.enter(Phase::Standing);
                    }
                    self.control = SpacelingControl::default();
                } else if suit.motion.position.x > tank_pose.position.x {
                    // Never tip-pull RIGHT toward the `-0.284` exhaust-pit cliff!
                    // Release cleanly on `gantry_deck` so section 2 hops over
                    // to the tank's LEFT side and tips it safely INLAND (`-1.0`).
                    if on_deck && monument.salvage.grip_cooldown == 0 {
                        self.spaceling.release_grip(world);
                        monument.salvage.grip_cooldown = 20;
                    }
                    if self.phase != Phase::Standing {
                        self.enter(Phase::Standing);
                    }
                    self.control = SpacelingControl::default();
                } else if on_deck && loc.x < -1.62 {
                    // Gently push the sideways tank rightward to `-1.60` (capped
                    // by velocity so it never slides past the `-0.284` right lip!)
                    // so an inland leftward tip-pull has ample safe deck to the left.
                    let walk = if tank_pose.linear_velocity.x < 0.45 {
                        0.24
                    } else {
                        0.0
                    };
                    if self.phase != Phase::Walking {
                        self.enter(Phase::Walking);
                    }
                    self.control = SpacelingControl {
                        walk,
                        jump_held: false,
                    };
                } else {
                    // Standing LEFT of a sideways tank (`loc.x >= -1.50`):
                    // lift its top-left corner ~0.55 m and pull INLAND (`-1.0`)
                    // so it rotates cleanly past 57 deg onto its `0.56 m` base.
                    let phase = monument.salvage.elapsed_ticks % 48;
                    let jump_held = phase < 6
                        && self.feet.y < gantry_top + 0.55
                        && self.spaceling.energy() >= 0.25;
                    let walk = if phase < 18 { -0.70 } else { 0.0 };
                    if self.phase != Phase::Walking {
                        self.enter(Phase::Walking);
                    }
                    self.control = SpacelingControl { walk, jump_held };
                }
                self.place = Place::Floor(self.feet);
                return true;
            }

            // Continue active Carry hop until it launches, flies, and lands back
            // down cleanly on a surface.
            if let (Some(carry), Some(target)) = (
                monument.salvage.carry.as_mut(),
                monument.salvage.carry_target,
            ) {
                if carry.launched() {
                    monument.salvage.carry_airborne_ticks += 1;
                    let moving_left = target.x < monument.salvage.carry_lip_x;
                    let past_lip = if moving_left {
                        self.feet.x <= monument.salvage.carry_lip_x
                    } else {
                        self.feet.x >= monument.salvage.carry_lip_x
                    };
                    if past_lip && suit.motion.position.y >= target.y + 0.15 {
                        monument.salvage.carry_cleared = true;
                    }
                }
                let landed_after_flight = monument.salvage.carry_airborne_ticks >= 25
                    && suit.grounded()
                    && ((suit.motion.position.x - target.x).abs() <= 0.85
                        || monument.salvage.carry_airborne_ticks >= 140);
                if landed_after_flight || monument.salvage.carry_airborne_ticks >= 260 {
                    monument.salvage.carry = None;
                    monument.salvage.carry_target = None;
                    monument.salvage.carry_lip_boost = 0.0;
                    monument.salvage.carry_cleared = false;
                    monument.salvage.carry_airborne_ticks = 0;
                    self.control = SpacelingControl::default();
                    if self.phase != Phase::Standing {
                        self.enter(Phase::Standing);
                    }
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                let goal_y = if monument.salvage.carry_cleared {
                    target.y
                } else {
                    target.y + monument.salvage.carry_lip_boost
                };
                if let Some(pack) = self.spaceling.jetpack() {
                    let ctrl = carry.control(
                        &suit,
                        pack,
                        NavigationGoal {
                            id: 0,
                            position: Vec2::new(target.x, goal_y),
                            velocity: Vec2::ZERO,
                            arrival: None,
                            deadline_ticks: None,
                        },
                        DT,
                    );
                    let next_phase = if carry.launched() || ctrl.walk != 0.0 || ctrl.jump_held {
                        Phase::Walking
                    } else {
                        Phase::Standing
                    };
                    if self.phase != next_phase {
                        self.enter(next_phase);
                    }
                    self.control = ctrl;
                    self.place = Place::Floor(self.feet);
                    return true;
                }
            }

            if !suit.grounded() || suit.needs_get_up() {
                self.control = SpacelingControl::default();
                self.place = Place::Floor(self.feet);
                return true;
            }

            // Grounded while holding HeavyTank: pick the next physical walk or
            // Carry relay step into the loading bay.
            if on_deck {
                let walk = if loc.x > -1.05 {
                    -0.28
                } else if loc.x < -2.00 {
                    0.25
                } else {
                    0.0
                };
                let next_phase = if walk == 0.0 {
                    Phase::Standing
                } else {
                    Phase::Walking
                };
                if self.phase != next_phase {
                    self.enter(next_phase);
                }
                self.control = SpacelingControl {
                    walk,
                    jump_held: false,
                };
                self.place = Place::Floor(self.feet);
                return true;
            }

            if on_right_trestle {
                if tank_pose.position.x > suit.motion.position.x + 0.08 {
                    if tank_pose.position.x > pad_right - 1.15
                        && self.feet.x > monument.pad_x + 0.65
                    {
                        if self.phase != Phase::Walking {
                            self.enter(Phase::Walking);
                        }
                        self.control = SpacelingControl {
                            walk: -0.32,
                            jump_held: false,
                        };
                        self.place = Place::Floor(self.feet);
                        return true;
                    }
                    if monument.salvage.grip_cooldown == 0 {
                        self.spaceling.release_grip(world);
                        monument.salvage.grip_cooldown = 16;
                    }
                    self.control = SpacelingControl::default();
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                if self.feet.x < monument.pad_x + 0.90 {
                    if self.phase != Phase::Walking {
                        self.enter(Phase::Walking);
                    }
                    self.control = SpacelingControl {
                        walk: 0.35,
                        jump_held: false,
                    };
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                let target = Vec2::new(monument.pad_x - 1.60, gantry_top + half_h);
                let approach = (monument.pad_x + 1.05 - target.x).max(2.2);
                monument.salvage.carry = Some(Carry::over_ledge(approach));
                monument.salvage.carry_target = Some(target);
                monument.salvage.carry_lip_x = monument.pad_x - 1.05;
                monument.salvage.carry_lip_boost = 0.42;
                monument.salvage.carry_cleared = false;
                monument.salvage.carry_airborne_ticks = 0;
                self.place = Place::Floor(self.feet);
                return true;
            }

            if on_left_trestle {
                if tank_pose.position.x < suit.motion.position.x - 0.08
                    && monument.salvage.grip_cooldown == 0
                {
                    self.spaceling.release_grip(world);
                    monument.salvage.grip_cooldown = 16;
                    self.control = SpacelingControl::default();
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                if self.feet.x < monument.pad_x - 6.65 {
                    let target = Vec2::new(
                        monument.pad_x - 5.55,
                        deck_y + 2.0 * CLOCK_FOUNDRY_HALF.y + half_h,
                    );
                    monument.salvage.carry = Some(Carry::default());
                    monument.salvage.carry_target = Some(target);
                    monument.salvage.carry_lip_x = monument.pad_x - 6.60;
                    monument.salvage.carry_lip_boost = 0.25;
                    monument.salvage.carry_cleared = false;
                    monument.salvage.carry_airborne_ticks = 0;
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                if self.feet.x > monument.pad_x - 5.25 {
                    if self.phase != Phase::Walking {
                        self.enter(Phase::Walking);
                    }
                    self.control = SpacelingControl {
                        walk: -0.35,
                        jump_held: false,
                    };
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                // Lift straight from ClockFoundry (`-5.55`) onto the empty
                // right loading bay of `gantry_deck` (`-1.75`), identical to
                // `AirliftTank`, before `SpaceportResupply` spawns fuel blocks.
                let target = Vec2::new(monument.pad_x - 1.75, gantry_top + half_h);
                let approach = (self.feet.x.min(monument.pad_x - 5.35) - target.x).min(-1.0);
                monument.salvage.carry = Some(Carry::over_ledge(approach));
                monument.salvage.carry_target = Some(target);
                monument.salvage.carry_lip_x = monument.pad_x - 2.65;
                monument.salvage.carry_lip_boost = 0.25;
                monument.salvage.carry_cleared = false;
                monument.salvage.carry_airborne_ticks = 0;
                self.place = Place::Floor(self.feet);
                return true;
            }

            // Carrying HeavyTank on ARENA_FLOOR: relay toward the nearer
            // elevated trestle wing and lift cleanly up onto its deck.
            let on_right_floor = self.feet.x >= monument.pad_x;
            let wrong_hand = if on_right_floor {
                tank_pose.position.x > suit.motion.position.x + 0.08
            } else {
                tank_pose.position.x < suit.motion.position.x - 0.08
            };
            let tucked_against_sill = if on_right_floor {
                self.feet.x < pad_right + 1.60
            } else {
                self.feet.x > pad_left - 1.60
            };
            if wrong_hand && !tucked_against_sill && monument.salvage.grip_cooldown == 0 {
                self.spaceling.release_grip(world);
                monument.salvage.grip_cooldown = 16;
                self.control = SpacelingControl::default();
                self.place = Place::Floor(self.feet);
                return true;
            }
            let drain = self.layout.drain_half_width() + 1.2;
            if on_right_floor {
                // Step or hop back clear of the right trestle sill overhang so
                // the held 45 kg tank rises in 100% open sky (if `wrong_hand`,
                // hop cleanly over any adjacent spent booster to clear floor!).
                if self.feet.x < pad_right + 1.60 {
                    if wrong_hand {
                        let target = Vec2::new(pad_right + 2.35, floor_y + half_h);
                        monument.salvage.carry = Some(Carry::default());
                        monument.salvage.carry_target = Some(target);
                        monument.salvage.carry_lip_x = target.x;
                        monument.salvage.carry_lip_boost = 0.0;
                        monument.salvage.carry_cleared = false;
                        monument.salvage.carry_airborne_ticks = 0;
                    } else {
                        if self.phase != Phase::Walking {
                            self.enter(Phase::Walking);
                        }
                        self.control = SpacelingControl {
                            walk: 0.35,
                            jump_held: false,
                        };
                    }
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                let trestle_target = Vec2::new(monument.pad_x + 1.15, deck_y + half_h);
                if self.feet.x <= pad_right + 4.8 {
                    let approach = (pad_right + 1.45 - trestle_target.x).max(2.4);
                    monument.salvage.carry = Some(Carry::over_ledge(approach));
                    monument.salvage.carry_target = Some(trestle_target);
                    monument.salvage.carry_lip_x = pad_right - 0.55;
                    monument.salvage.carry_lip_boost = 0.45;
                } else {
                    let mut hop_x = (self.feet.x - 4.5).max(pad_right + 2.0);
                    if hop_x.abs() < drain {
                        hop_x = (-drain).max(pad_right + 2.0);
                    }
                    let target = Vec2::new(hop_x, floor_y + half_h);
                    monument.salvage.carry = Some(Carry::default());
                    monument.salvage.carry_target = Some(target);
                    monument.salvage.carry_lip_x = hop_x;
                    monument.salvage.carry_lip_boost = 0.0;
                }
            } else {
                // Step or hop back clear of the left trestle sill overhang before climbing.
                if self.feet.x > pad_left - 1.60 {
                    if wrong_hand {
                        let target = Vec2::new(pad_left - 2.35, floor_y + half_h);
                        monument.salvage.carry = Some(Carry::default());
                        monument.salvage.carry_target = Some(target);
                        monument.salvage.carry_lip_x = target.x;
                        monument.salvage.carry_lip_boost = 0.0;
                        monument.salvage.carry_cleared = false;
                        monument.salvage.carry_airborne_ticks = 0;
                    } else {
                        if self.phase != Phase::Walking {
                            self.enter(Phase::Walking);
                        }
                        self.control = SpacelingControl {
                            walk: -0.35,
                            jump_held: false,
                        };
                    }
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                let trestle_target = Vec2::new(monument.pad_x - 7.55, deck_y + half_h);
                if self.feet.x >= pad_left - 4.8 {
                    let approach = (pad_left - 1.45 - trestle_target.x).min(-2.4);
                    monument.salvage.carry = Some(Carry::over_ledge(approach));
                    monument.salvage.carry_target = Some(trestle_target);
                    monument.salvage.carry_lip_x = pad_left + 0.55;
                    monument.salvage.carry_lip_boost = 0.45;
                } else {
                    let mut hop_x = (self.feet.x + 4.5).min(pad_left - 2.0);
                    if hop_x.abs() < drain {
                        hop_x = drain.min(pad_left - 2.0);
                    }
                    let target = Vec2::new(hop_x, floor_y + half_h);
                    monument.salvage.carry = Some(Carry::default());
                    monument.salvage.carry_target = Some(target);
                    monument.salvage.carry_lip_x = hop_x;
                    monument.salvage.carry_lip_boost = 0.0;
                }
            }
            monument.salvage.carry_cleared = false;
            monument.salvage.carry_airborne_ticks = 0;
            self.place = Place::Floor(self.feet);
            return true;
        }

        // 2. Not holding HeavyTank: approach its outward face, unbolt
        //    `monument.clamp` (1.0 s) if still attached, and grip the tank.
        monument.salvage.carry = None;
        monument.salvage.carry_target = None;
        // If the unbolted tank is ALREADY upright inside the gantry loading bay
        // and simply finishing its slap-down settle, stand clear instead of
        // walking or flying into it!
        let tank_loc = tank_pose.position - Vec2::new(monument.pad_x, deck_y);
        let tank_sin = libm::sinf(tank_pose.angle).abs();
        let settling_in_bay = !monument.tank_clamped(world)
            && tank_loc.x >= -3.80
            && tank_loc.x <= -0.80
            && tank_loc.y >= gantry_local_y - 0.15
            && tank_loc.y <= gantry_local_y + 0.95
            && ((tank_loc.x >= -1.80 && tank_sin >= 0.85)
                || (tank_sin >= 0.82
                    && (tank_pose.linear_velocity.length() > 0.12
                        || tank_pose.angular_velocity.abs() > 0.25)));
        if settling_in_bay {
            if self.phase != Phase::Standing {
                self.enter(Phase::Standing);
            }
            self.control = SpacelingControl::default();
            self.place = Place::Floor(self.feet);
            return true;
        }
        let on_deck = suit
            .support
            .is_some_and(|s| s.collider.entity == HEAVY_GANTRY_DECK);
        let stand_y = if tank_pose.position.y >= gantry_top - 0.15 {
            gantry_top
        } else if tank_pose.position.y >= deck_y - 0.15 {
            deck_y
        } else {
            floor_y
        };
        let outward = if stand_y >= gantry_top - 0.05 {
            // Always grip a gantry-deck tank from its LEFT (inland) side so
            // pushing right, pulling left, and tipping sideways upright ALL
            // keep the pilot safely away from the `-0.284` exhaust-pit cliff.
            -1.0_f32
        } else if tank_pose.position.x >= monument.pad_x {
            1.0_f32
        } else {
            -1.0_f32
        };
        let (min_x, max_x) = if stand_y >= gantry_top - 0.05 {
            (monument.pad_x - 3.95, monument.pad_x - 0.85)
        } else if stand_y >= deck_y - 0.05 {
            if tank_pose.position.x >= monument.pad_x {
                (monument.pad_x + 0.55, pad_right - 0.35)
            } else {
                (pad_left + 0.35, monument.pad_x - 0.55)
            }
        } else {
            let floor_min = monument.floor_span[0] + 0.45;
            let floor_max = monument.floor_span[1] - 0.45;
            if tank_pose.position.x <= pad_left {
                (floor_min, (pad_left - 0.15).max(floor_min))
            } else if tank_pose.position.x >= pad_right {
                ((pad_right + 0.15).min(floor_max), floor_max)
            } else {
                (floor_min, floor_max)
            }
        };
        let clamped_now = monument.tank_clamped(world);
        let stand_offset = if clamped_now { 0.72 } else { 0.62 };
        let mut prefer_x = tank_pose.position.x + outward * stand_offset;
        let mut flipped_side = false;
        if let Some(bp) = world.motion(monument.booster.body())
            && (bp.position.x - tank_pose.position.x) * outward > 0.30
            && (prefer_x - bp.position.x).abs() < 0.65
            && (bp.position.y - stand_y).abs() < 0.55
        {
            if clamped_now {
                // Booster lies directly on the outward side of the clamped tank:
                // stand clear beyond the booster's far end (within the 1.45 m
                // seam reach) so `self.fly()` lands on open floor.
                let beyond = bp.position.x + outward * 0.68;
                if beyond >= min_x && beyond <= max_x {
                    prefer_x = beyond;
                }
            } else {
                // Once unclamped, approach from the unobstructed opposite face
                // of HeavyTank so the unmovable 135 kg booster doesn't block grip.
                flipped_side = true;
            }
        }
        let (stand_x, want_facing) = if !flipped_side && prefer_x >= min_x && prefer_x <= max_x {
            (prefer_x, -outward)
        } else {
            (
                (tank_pose.position.x - outward * stand_offset).clamp(min_x, max_x),
                outward,
            )
        };
        let spot = Vec2::new(stand_x, stand_y);
        let dx = spot.x - self.feet.x;
        let dy = (self.feet.y - spot.y).abs();

        if dx.abs() <= 0.65 && dy <= 0.45 && suit.grounded() && !suit.needs_get_up() {
            if self.spaceling.grip(world).is_some() {
                self.spaceling.release_grip(world);
                monument.salvage.unclamp_elapsed = 0.0;
                monument.salvage.hand = None;
                return true;
            }
            let clamped = monument.tank_clamped(world);
            let close_enough = dx.abs() <= 0.18
                || (!clamped
                    && self
                        .spaceling
                        .grip_target(world, want_facing, |id| id == tank_collider)
                        .is_some());
            if !close_enough {
                monument.salvage.unclamp_elapsed = 0.0;
                monument.salvage.hand = None;
                let walk = (dx * 2.2).clamp(-0.45, 0.45);
                self.facing = walk.signum();
                self.control = SpacelingControl {
                    walk,
                    jump_held: false,
                };
                if self.phase != Phase::Walking {
                    self.enter(Phase::Walking);
                }
                self.place = Place::Floor(self.feet);
                return true;
            }
            if self.facing * want_facing < 0.0 {
                monument.salvage.unclamp_elapsed = 0.0;
                monument.salvage.hand = None;
                self.facing = want_facing;
                self.control = SpacelingControl {
                    walk: 0.12 * want_facing,
                    jump_held: false,
                };
                if self.phase != Phase::Walking {
                    self.enter(Phase::Walking);
                }
                self.place = Place::Floor(self.feet);
                return true;
            }
            if suit.relative_speed.abs() > 0.16 {
                monument.salvage.unclamp_elapsed = 0.0;
                monument.salvage.hand = None;
                self.control = SpacelingControl::default();
                if self.phase != Phase::Standing {
                    self.enter(Phase::Standing);
                }
                self.place = Place::Floor(self.feet);
                return true;
            }
            if clamped {
                monument.step_unclamp_tank(world, suit, half_h, false, DT);
                self.control = SpacelingControl::default();
                if self.phase != Phase::Standing {
                    self.enter(Phase::Standing);
                }
                self.place = Place::Floor(self.feet);
                return true;
            }
            if monument.salvage.grip_cooldown == 0
                && self
                    .spaceling
                    .grip_target(world, self.facing, |id| id == tank_collider)
                    .is_some()
            {
                self.spaceling
                    .control_grip(world, &mut self.facing, 0.0, true, |id| id == tank_collider);
                monument.salvage.grip_cooldown = 14;
                self.control = SpacelingControl::default();
                if self.phase != Phase::Standing {
                    self.enter(Phase::Standing);
                }
                self.place = Place::Floor(self.feet);
                return true;
            }
            // Gently nudge closer if just outside hand reach.
            if self.phase != Phase::Walking {
                self.enter(Phase::Walking);
            }
            self.control = SpacelingControl {
                walk: 0.20 * want_facing,
                jump_held: false,
            };
            self.place = Place::Floor(self.feet);
            return true;
        }

        // Navigate across open floor or via jetpack hop to the salvage stand spot.
        monument.salvage.unclamp_elapsed = 0.0;
        monument.salvage.hand = None;
        let same_side_of_tank =
            (self.feet.x - tank_pose.position.x) * (spot.x - tank_pose.position.x) >= 0.0;
        let on_tank = suit
            .support
            .is_some_and(|s| s.collider.entity == HEAVY_TANK);
        let past_tank_clearance = if spot.x < tank_pose.position.x {
            self.feet.x <= tank_pose.position.x - 0.52
        } else {
            self.feet.x >= tank_pose.position.x + 0.52
        };
        let on_or_above_deck = stand_y >= gantry_top - 0.05
            && self.feet.x >= monument.pad_x - 4.15
            && self.feet.x <= monument.pad_x - 0.35
            && self.feet.y >= gantry_top - 0.15
            && self.feet.y <= gantry_top + 2.20
            && !suit.needs_get_up();
        if on_or_above_deck
            && (on_tank || !same_side_of_tank || (!suit.grounded() && !past_tank_clearance))
        {
            // Hop cleanly OVER the tank on `gantry_deck` instead of letting
            // low-altitude `Flight` bulldoze it horizontally across the deck.
            self.spaceling.release_grip(world);
            let dir = (spot.x - tank_pose.position.x).signum();
            let clear_height = self.feet.y >= gantry_top + 0.75;
            let walk = if clear_height { 0.80 * dir } else { 0.0 };
            let jump_held = self.feet.y < gantry_top + 0.92;
            if self.phase != Phase::Walking {
                self.enter(Phase::Walking);
            }
            self.control = SpacelingControl { walk, jump_held };
            self.place = Place::Floor(self.feet);
            return true;
        }
        if on_or_above_deck && !suit.grounded() {
            self.control = SpacelingControl::default();
            self.place = Place::Floor(self.feet);
            return true;
        }
        let near_floor_tank = stand_y < deck_y - 0.05
            && self.phase != Phase::Flying
            && (self.feet.x - tank_pose.position.x).abs() <= 2.40
            && self.feet.y >= floor_y - 0.20
            && self.feet.y <= floor_y + 2.20
            && !suit.needs_get_up();
        let on_tank_or_booster = on_tank
            || suit
                .support
                .is_some_and(|s| s.collider.entity == HEAVY_BOOSTER);
        if near_floor_tank
            && (on_tank_or_booster
                || !same_side_of_tank
                || (!suit.grounded() && !past_tank_clearance))
        {
            self.spaceling.release_grip(world);
            let dir = (spot.x - tank_pose.position.x).signum();
            if on_tank_or_booster {
                if self.phase != Phase::Walking {
                    self.enter(Phase::Walking);
                }
                self.control = SpacelingControl {
                    walk: 0.55 * dir,
                    jump_held: false,
                };
                self.place = Place::Floor(self.feet);
                return true;
            }
            if suit.grounded() && self.spaceling.energy() < 0.45 {
                if self.phase != Phase::Standing {
                    self.enter(Phase::Standing);
                }
                self.control = SpacelingControl::default();
                self.place = Place::Floor(self.feet);
                return true;
            }
            let top_y = (tank_pose.position.y + 0.45).max(floor_y + 0.60);
            let clear_height = self.feet.y >= top_y + 0.25;
            let walk = if clear_height { 0.75 * dir } else { 0.0 };
            let jump_held = if suit.grounded() {
                (monument.salvage.elapsed_ticks % 16) < 10
            } else {
                self.feet.y < top_y + 0.42
            };
            if self.phase != Phase::Walking {
                self.enter(Phase::Walking);
            }
            self.control = SpacelingControl { walk, jump_held };
            self.place = Place::Floor(self.feet);
            return true;
        }
        if near_floor_tank && !suit.grounded() {
            self.control = SpacelingControl::default();
            self.place = Place::Floor(self.feet);
            return true;
        }
        let outer_clear = dy <= 0.45
            && suit.grounded()
            && !suit.needs_get_up()
            && dx.abs() <= 6.0
            && same_side_of_tank
            && ((on_deck && stand_y >= gantry_top - 0.05)
                || (spot.x <= pad_left - 0.10 && self.feet.x <= pad_left - 0.10)
                || (spot.x >= pad_right + 0.10 && self.feet.x >= pad_right + 0.10));
        if outer_clear {
            self.spaceling.release_grip(world);
            let walk = (dx * 1.8).clamp(-0.55, 0.55);
            if walk != 0.0 {
                self.facing = walk.signum();
            }
            if self.phase != Phase::Walking {
                self.enter(Phase::Walking);
            }
            self.control = SpacelingControl {
                walk,
                jump_held: false,
            };
            self.place = Place::Floor(self.feet);
            return true;
        }

        if suit.grounded() && !suit.needs_get_up() {
            self.spaceling.release_grip(world);
            if self.step_clear_of_trestle_sill(suit, monument.pad_x, floor_y, spot.x) {
                return true;
            }
            let crossing_pad = (self.feet.x <= pad_left && spot.x >= pad_right)
                || (self.feet.x >= pad_right && spot.x <= pad_left);
            if self.spaceling.energy() >= 0.85 {
                let gantry_hop = Vec2::new(monument.pad_x - 1.55, gantry_top);
                let destination = if crossing_pad && self.reachable(world, gantry_hop) {
                    gantry_hop
                } else if !crossing_pad && self.reachable(world, spot) {
                    spot
                } else if self.reachable(world, gantry_hop)
                    && (self.feet.x - gantry_hop.x).abs() > 1.2
                    && (spot.x - gantry_hop.x).abs() < (spot.x - self.feet.x).abs()
                {
                    gantry_hop
                } else {
                    let pad_min = pad_left - 0.8;
                    let pad_max = pad_right + 0.8;
                    let mid_x = (self.feet.x + spot.x) * 0.5;
                    let drain = self.layout.drain_half_width() + 1.2;
                    let mut safe_x = if mid_x.abs() < drain {
                        drain * (spot.x - self.feet.x).signum()
                    } else {
                        mid_x
                    };
                    if safe_x > pad_min && safe_x < pad_max {
                        let right_clear = pad_max + 0.4;
                        let left_clear = pad_min - 0.4;
                        let min_bound = self.layout.bounds_min.x + self.layout.frame_width + 1.2;
                        let max_bound = self.layout.bounds_max.x - self.layout.frame_width - 1.2;
                        safe_x = if (self.feet.x - right_clear).abs()
                            <= (self.feet.x - left_clear).abs()
                            && right_clear <= max_bound
                            && right_clear.abs() >= drain
                        {
                            right_clear
                        } else if left_clear >= min_bound && left_clear.abs() >= drain {
                            left_clear
                        } else {
                            right_clear.clamp(min_bound, max_bound)
                        };
                    }
                    Vec2::new(safe_x, self.layout.floor_y)
                };
                self.fly(Place::Floor(destination));
                return true;
            }
            self.control = SpacelingControl::default();
            if self.phase != Phase::Standing {
                self.enter(Phase::Standing);
            }
            return true;
        }
        false
    }

    /// Phase B of Stage-1 monument salvage: once `HeavyTank` is staged (or lost),
    /// return to Spaceling #1's spent `135 kg` `HeavyBooster`, torch-cut a real
    /// `75 kg` alloy ingot (`SALVAGED_INGOT`, leaving `60 kg` `BOOSTER_SCRAP`),
    /// and carry the ingot onto the left foundry apron (`[-8.85, -7.05]`).
    fn tend_monument_booster_salvage(
        &mut self,
        world: &mut PhysicsWorld,
        suit: SpacelingSnapshot,
        monument: &mut HeavyMonument,
        holding_ingot: bool,
    ) -> bool {
        monument.salvage.unclamp_elapsed = 0.0;
        monument.salvage.booster_elapsed_ticks += 1;
        if monument.salvage.booster_elapsed_ticks > SALVAGE_TIMEOUT_TICKS {
            if holding_ingot {
                self.spaceling.release_grip(world);
            }
            monument.reset_salvage();
            monument.salvage.booster_abandoned = true;
            return false;
        }

        let floor_y = monument.floor_y();
        let deck_y = monument.deck_y;
        let gantry_top = monument.gantry_top();
        let half_h = self.spaceling.spec().half_height();
        let pad_left = monument.pad_x - HEAVY_LEFT_OUTER;
        let pad_right = monument.pad_x + HEAVY_RIGHT_OUTER;

        // 1. Holding the 75 kg `SALVAGED_INGOT`: carry it onto the left foundry
        //    apron (`loc.x in [-8.85, -7.05]`, `y = deck_y`) and release cleanly.
        if holding_ingot {
            monument.salvage.cut_elapsed = 0.0;
            monument.salvage.hand = None;
            let Some(ingot) = monument.salvaged_ingot else {
                self.spaceling.release_grip(world);
                monument.reset_salvage();
                return false;
            };
            let Some(ingot_pose) = world.motion(ingot.body) else {
                self.spaceling.release_grip(world);
                monument.reset_salvage();
                return false;
            };
            let loc = ingot_pose.position - Vec2::new(monument.pad_x, deck_y);
            let on_left_trestle = suit
                .support
                .is_some_and(|s| s.collider.entity == HEAVY_LEFT_TRESTLE);
            let on_foundry = suit
                .support
                .is_some_and(|s| s.collider.entity == CLOCK_FOUNDRY);
            let on_deck = suit
                .support
                .is_some_and(|s| s.collider.entity == HEAVY_GANTRY_DECK);
            let on_right_trestle = suit.support.is_some_and(|s| {
                s.collider.entity == HEAVY_RIGHT_TRESTLE || s.collider.entity == HEAVY_SLED
            });

            // Reached the left foundry apron: stage in the far-left slot
            // `[-8.85, -8.25]` so `-7.30` and `-7.95` stay wide open for any
            // orbital ingots needed if the blast canopy or tank was lost.
            if on_left_trestle && loc.x >= -8.85 && loc.x <= -8.25 && loc.y <= 0.55 {
                monument.salvage.carry = None;
                monument.salvage.carry_target = None;
                monument.salvage.carry_airborne_ticks = 0;
                if monument.salvage.grip_cooldown == 0
                    && suit.relative_speed.abs() <= 0.20
                    && ingot_pose.linear_velocity.length() <= 0.30
                {
                    self.spaceling.release_grip(world);
                    monument.salvage.grip_cooldown = 36;
                }
                if self.phase != Phase::Standing {
                    self.enter(Phase::Standing);
                }
                self.control = SpacelingControl::default();
                self.place = Place::Floor(self.feet);
                return true;
            }

            // Continue any active 75 kg Carry hop until landed cleanly.
            if self.step_heavy_block_carry(suit, monument, SALVAGED_INGOT, ingot_pose, false) {
                return true;
            }

            if !suit.grounded() || suit.needs_get_up() {
                self.control = SpacelingControl::default();
                self.place = Place::Floor(self.feet);
                return true;
            }
            // Wait for a full jetpack charge before launching any new 75 kg
            // `Carry::over_ledge` lift so heavy hops never run dry mid-arc.
            let needs_carry_charge = !on_foundry
                && (!on_deck
                    || monument.tank.as_ref().is_some_and(|t| {
                        world.motion(t.body()).is_some_and(|m| {
                            let tloc = m.position - Vec2::new(monument.pad_x, deck_y);
                            tloc.y >= SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x - 0.15
                                && loc.x > tloc.x - 0.25
                        })
                    }))
                && !(on_left_trestle && (loc.x < -8.80 || (loc.x <= -7.00 && loc.x > -8.25)));
            if needs_carry_charge && self.spaceling.energy() < 0.95 {
                if self.phase != Phase::Standing {
                    self.enter(Phase::Standing);
                }
                self.control = SpacelingControl::default();
                self.place = Place::Floor(self.feet);
                return true;
            }

            // Grounded on ClockFoundry hearth: walk smoothly LEFT onto the left apron.
            if on_foundry {
                if ingot_pose.position.x > suit.motion.position.x + 0.08
                    && monument.salvage.grip_cooldown == 0
                {
                    self.spaceling.release_grip(world);
                    monument.salvage.grip_cooldown = 16;
                    self.control = SpacelingControl::default();
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                if self.phase != Phase::Walking {
                    self.enter(Phase::Walking);
                }
                self.control = SpacelingControl {
                    walk: -0.35,
                    jump_held: false,
                };
                self.place = Place::Floor(self.feet);
                return true;
            }

            // Grounded on HEAVY_LEFT_TRESTLE: either walk further left onto the
            // open `[-8.85, -7.85]` apron bay, nudge right off the far-left edge,
            // or hop up the 0.20 m step onto ClockFoundry from the right bay.
            if on_left_trestle {
                if loc.x < -8.80 {
                    if self.phase != Phase::Walking {
                        self.enter(Phase::Walking);
                    }
                    self.control = SpacelingControl {
                        walk: 0.28,
                        jump_held: false,
                    };
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                if loc.x <= -7.00 && loc.x > -8.25 {
                    if self.phase != Phase::Walking {
                        self.enter(Phase::Walking);
                    }
                    self.control = SpacelingControl {
                        walk: -0.32,
                        jump_held: false,
                    };
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                if ingot_pose.position.x > suit.motion.position.x + 0.08
                    && monument.salvage.grip_cooldown == 0
                {
                    self.spaceling.release_grip(world);
                    monument.salvage.grip_cooldown = 16;
                    self.control = SpacelingControl::default();
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                let target = Vec2::new(
                    monument.pad_x - 6.15,
                    deck_y + 2.0 * CLOCK_FOUNDRY_HALF.y + half_h,
                );
                let approach = (self.feet.x - target.x).max(0.95);
                monument.salvage.carry = Some(Carry::over_ledge(approach));
                monument.salvage.carry_target = Some(target);
                monument.salvage.carry_lip_x = monument.pad_x - 5.20;
                monument.salvage.carry_lip_boost = 0.20;
                monument.salvage.carry_cleared = false;
                monument.salvage.carry_airborne_ticks = 0;
                self.place = Place::Floor(self.feet);
                return true;
            }

            // Grounded on HEAVY_GANTRY_DECK: walk LEFT off the `-3.984` lip
            // straight down onto HEAVY_LEFT_TRESTLE (`-4.55`) — pulling or
            // pushing from either side without disturbing any staged HeavyTank.
            if on_deck {
                let tank_blocking_left = monument.tank.as_ref().is_some_and(|t| {
                    world.motion(t.body()).is_some_and(|m| {
                        let tloc = m.position - Vec2::new(monument.pad_x, deck_y);
                        tloc.y >= SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x - 0.15
                            && loc.x > tloc.x - 0.25
                    })
                });
                if tank_blocking_left {
                    if ingot_pose.position.x > suit.motion.position.x + 0.08
                        && monument.salvage.grip_cooldown == 0
                    {
                        self.spaceling.release_grip(world);
                        monument.salvage.grip_cooldown = 16;
                        self.control = SpacelingControl::default();
                        self.place = Place::Floor(self.feet);
                        return true;
                    }
                    let target = Vec2::new(monument.pad_x - 3.35, gantry_top + half_h);
                    let approach = (self.feet.x - target.x).max(1.2);
                    monument.salvage.carry = Some(Carry::over_ledge(approach));
                    monument.salvage.carry_target = Some(target);
                    monument.salvage.carry_lip_x = monument.pad_x - 2.40;
                    monument.salvage.carry_lip_boost = 0.75;
                    monument.salvage.carry_cleared = false;
                    monument.salvage.carry_airborne_ticks = 0;
                } else {
                    if self.phase != Phase::Walking {
                        self.enter(Phase::Walking);
                    }
                    self.control = SpacelingControl {
                        walk: -0.40,
                        jump_held: false,
                    };
                }
                self.place = Place::Floor(self.feet);
                return true;
            }

            // Grounded on HEAVY_RIGHT_TRESTLE / HEAVY_SLED: fly cleanly OVER
            // any staged HeavyTank onto the empty left half of `gantry_deck`.
            if on_right_trestle {
                if ingot_pose.position.x > suit.motion.position.x + 0.08 {
                    if ingot_pose.position.x > pad_right - 1.15
                        && self.feet.x > monument.pad_x + 0.65
                    {
                        if self.phase != Phase::Walking {
                            self.enter(Phase::Walking);
                        }
                        self.control = SpacelingControl {
                            walk: -0.32,
                            jump_held: false,
                        };
                        self.place = Place::Floor(self.feet);
                        return true;
                    }
                    if monument.salvage.grip_cooldown == 0 {
                        self.spaceling.release_grip(world);
                        monument.salvage.grip_cooldown = 16;
                    }
                    self.control = SpacelingControl::default();
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                if self.feet.x < monument.pad_x + 0.90 {
                    if self.phase != Phase::Walking {
                        self.enter(Phase::Walking);
                    }
                    self.control = SpacelingControl {
                        walk: 0.35,
                        jump_held: false,
                    };
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                let tank_on_bay = monument.tank_salvaged(world);
                let target = Vec2::new(
                    monument.pad_x - if tank_on_bay { 3.30 } else { 2.40 },
                    gantry_top + half_h,
                );
                let climb_x = self.feet.x.max(monument.pad_x + 0.90);
                let approach = (climb_x - target.x).max(3.2);
                monument.salvage.carry = Some(Carry::over_ledge(approach));
                monument.salvage.carry_target = Some(target);
                monument.salvage.carry_lip_x =
                    monument.pad_x - if tank_on_bay { 2.40 } else { 1.05 };
                monument.salvage.carry_lip_boost = if tank_on_bay { 0.85 } else { 0.55 };
                monument.salvage.carry_cleared = false;
                monument.salvage.carry_airborne_ticks = 0;
                self.place = Place::Floor(self.feet);
                return true;
            }

            // Carrying 75 kg SALVAGED_INGOT on ARENA_FLOOR: relay toward the
            // nearer elevated trestle wing and lift cleanly up onto its deck.
            let on_right_floor = self.feet.x >= monument.pad_x;
            let wrong_hand = if on_right_floor {
                ingot_pose.position.x > suit.motion.position.x + 0.08
            } else {
                ingot_pose.position.x < suit.motion.position.x - 0.08
            };
            if wrong_hand && monument.salvage.grip_cooldown == 0 {
                self.spaceling.release_grip(world);
                monument.salvage.grip_cooldown = 16;
                self.control = SpacelingControl::default();
                self.place = Place::Floor(self.feet);
                return true;
            }
            let drain = self.layout.drain_half_width() + 1.2;
            if on_right_floor {
                if self.feet.x < pad_right + 1.65 {
                    let target = Vec2::new(pad_right + 2.05, floor_y + half_h);
                    monument.salvage.carry = Some(Carry::default());
                    monument.salvage.carry_target = Some(target);
                    monument.salvage.carry_lip_x = target.x;
                    monument.salvage.carry_lip_boost = 0.0;
                    monument.salvage.carry_cleared = false;
                    monument.salvage.carry_airborne_ticks = 0;
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                let trestle_target = Vec2::new(monument.pad_x + 1.45, deck_y + half_h);
                if self.feet.x <= pad_right + 2.55 {
                    let climb_x = self.feet.x.max(pad_right + 1.95);
                    let approach = (climb_x - trestle_target.x).max(2.6);
                    monument.salvage.carry = Some(Carry::over_ledge(approach));
                    monument.salvage.carry_target = Some(trestle_target);
                    monument.salvage.carry_lip_x = pad_right - 0.55;
                    monument.salvage.carry_lip_boost = 0.70;
                } else {
                    let mut hop_x = (self.feet.x - 3.6).max(pad_right + 1.95);
                    if hop_x.abs() < drain {
                        hop_x = (-drain).max(pad_right + 1.95);
                    }
                    let target = Vec2::new(hop_x, floor_y + half_h);
                    monument.salvage.carry = Some(Carry::default());
                    monument.salvage.carry_target = Some(target);
                    monument.salvage.carry_lip_x = hop_x;
                    monument.salvage.carry_lip_boost = 0.0;
                }
            } else {
                if self.feet.x > pad_left - 1.65 {
                    let target = Vec2::new(pad_left - 2.05, floor_y + half_h);
                    monument.salvage.carry = Some(Carry::default());
                    monument.salvage.carry_target = Some(target);
                    monument.salvage.carry_lip_x = target.x;
                    monument.salvage.carry_lip_boost = 0.0;
                    monument.salvage.carry_cleared = false;
                    monument.salvage.carry_airborne_ticks = 0;
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                let apron_target = Vec2::new(monument.pad_x - 8.45, deck_y + half_h);
                if self.feet.x >= pad_left - 2.55 {
                    let climb_x = self.feet.x.min(pad_left - 2.05);
                    let approach = (climb_x - apron_target.x).min(-2.6);
                    monument.salvage.carry = Some(Carry::over_ledge(approach));
                    monument.salvage.carry_target = Some(apron_target);
                    monument.salvage.carry_lip_x = pad_left + 0.55;
                    monument.salvage.carry_lip_boost = 0.70;
                } else {
                    let mut hop_x = (self.feet.x + 3.6).min(pad_left - 1.95);
                    if hop_x.abs() < drain {
                        hop_x = drain.min(pad_left - 1.95);
                    }
                    let target = Vec2::new(hop_x, floor_y + half_h);
                    monument.salvage.carry = Some(Carry::default());
                    monument.salvage.carry_target = Some(target);
                    monument.salvage.carry_lip_x = hop_x;
                    monument.salvage.carry_lip_boost = 0.0;
                }
            }
            monument.salvage.carry_cleared = false;
            monument.salvage.carry_airborne_ticks = 0;
            self.place = Place::Floor(self.feet);
            return true;
        }

        // 2. Not holding SALVAGED_INGOT: either cut the spent 135 kg HeavyBooster
        //    into `SALVAGED_INGOT + BOOSTER_SCRAP` or approach & grip `SALVAGED_INGOT`.
        monument.salvage.carry = None;
        monument.salvage.carry_target = None;
        let cutting_phase = monument.salvaged_ingot.is_none();
        let target_pose = if cutting_phase {
            let Some(pose) = world.motion(monument.booster.body()) else {
                monument.reset_salvage();
                return false;
            };
            pose
        } else {
            let ingot = monument.salvaged_ingot.expect("checked ingot");
            let Some(pose) = world.motion(ingot.body) else {
                monument.reset_salvage();
                return false;
            };
            let loc = pose.position - Vec2::new(monument.pad_x, deck_y);
            if loc.x >= -8.95
                && loc.x <= -7.75
                && loc.y >= 0.10
                && loc.y <= 0.45
                && (pose.linear_velocity.length() > 0.18 || pose.angular_velocity.abs() > 0.35)
            {
                // Already resting cleanly on the left foundry apron — let it settle.
                if self.phase != Phase::Standing {
                    self.enter(Phase::Standing);
                }
                self.control = SpacelingControl::default();
                self.place = Place::Floor(self.feet);
                return true;
            }
            pose
        };

        let stand_y = if target_pose.position.y >= gantry_top - 0.15 {
            gantry_top
        } else if target_pose.position.y >= deck_y + SLED_DECK_HEIGHT - 0.12
            && (target_pose.position.x - monument.pad_x).abs() <= SLED_OUTER_HALF + 0.25
        {
            deck_y + SLED_DECK_HEIGHT
        } else if target_pose.position.y >= deck_y - 0.15 {
            let loc_x = target_pose.position.x - monument.pad_x;
            if (loc_x - CLOCK_FOUNDRY_X).abs() <= CLOCK_FOUNDRY_HALF.x + 0.15 {
                deck_y + 2.0 * CLOCK_FOUNDRY_HALF.y
            } else {
                deck_y
            }
        } else {
            floor_y
        };
        let on_trestle_or_deck = stand_y >= deck_y - 0.05;
        let deck_tank_x = (stand_y >= gantry_top - 0.05)
            .then(|| {
                monument.tank.as_ref().and_then(|t| {
                    let m = world.motion(t.body())?;
                    (m.position.y >= gantry_top - 0.15).then_some(m.position.x)
                })
            })
            .flatten();
        let outward = if on_trestle_or_deck {
            // On gantry_deck, ClockFoundry, or right trestle: prefer the RIGHT
            // side of the ingot to push it LEFT toward the apron, UNLESS a
            // staged HeavyTank occupies the right side — then pull from LEFT!
            let loc_x = target_pose.position.x - monument.pad_x;
            let right_blocked_by_tank =
                deck_tank_x.is_some_and(|tx| (target_pose.position.x + 0.58 - tx).abs() < 0.78);
            if loc_x < -8.80 || right_blocked_by_tank {
                -1.0_f32
            } else {
                1.0_f32
            }
        } else if target_pose.position.x >= monument.pad_x {
            1.0_f32
        } else {
            -1.0_f32
        };
        let (min_x, max_x) = if stand_y >= gantry_top - 0.05 {
            (monument.pad_x - 3.90, monument.pad_x - 0.80)
        } else if stand_y >= deck_y - 0.05 {
            if target_pose.position.x >= monument.pad_x - 2.0 {
                (monument.pad_x - 0.35, pad_right - 0.35)
            } else {
                (pad_left + 0.35, monument.pad_x - 4.15)
            }
        } else {
            let floor_min = monument.floor_span[0] + 0.45;
            let floor_max = monument.floor_span[1] - 0.45;
            if target_pose.position.x <= pad_left {
                (floor_min, (pad_left - 0.15).max(floor_min))
            } else if target_pose.position.x >= pad_right {
                ((pad_right + 0.15).min(floor_max), floor_max)
            } else {
                (floor_min, floor_max)
            }
        };
        let stand_offset = if cutting_phase { 0.74 } else { 0.58 };
        let prefer_x = target_pose.position.x + outward * stand_offset;
        let (stand_x, want_facing) = if prefer_x >= min_x && prefer_x <= max_x {
            (prefer_x, -outward)
        } else {
            (
                (target_pose.position.x - outward * stand_offset).clamp(min_x, max_x),
                outward,
            )
        };
        let spot = Vec2::new(stand_x, stand_y);
        let dx = spot.x - self.feet.x;
        let dy = (self.feet.y - spot.y).abs();
        let ingot_collider = monument
            .salvaged_ingot
            .map(|i| ColliderId::new(i.body.entity, ColliderRole::PRIMARY, 0));

        if dx.abs() <= 0.65 && dy <= 0.45 && suit.grounded() && !suit.needs_get_up() {
            if self.spaceling.grip(world).is_some() {
                self.spaceling.release_grip(world);
                monument.salvage.cut_elapsed = 0.0;
                monument.salvage.hand = None;
                return true;
            }
            let close_enough = dx.abs() <= 0.18
                || (!cutting_phase
                    && ingot_collider.is_some_and(|col| {
                        self.spaceling
                            .grip_target(world, want_facing, |id| id == col)
                            .is_some()
                    }));
            if !close_enough {
                monument.salvage.cut_elapsed = 0.0;
                monument.salvage.hand = None;
                let walk = (dx * 2.2).clamp(-0.45, 0.45);
                self.facing = walk.signum();
                if self.phase != Phase::Walking {
                    self.enter(Phase::Walking);
                }
                self.control = SpacelingControl {
                    walk,
                    jump_held: false,
                };
                self.place = Place::Floor(self.feet);
                return true;
            }
            if self.facing * want_facing < 0.0 {
                monument.salvage.cut_elapsed = 0.0;
                monument.salvage.hand = None;
                self.facing = want_facing;
                if self.phase != Phase::Walking {
                    self.enter(Phase::Walking);
                }
                self.control = SpacelingControl {
                    walk: 0.12 * want_facing,
                    jump_held: false,
                };
                self.place = Place::Floor(self.feet);
                return true;
            }
            let max_speed = if cutting_phase { 0.16 } else { 0.35 };
            if suit.relative_speed.abs() > max_speed {
                monument.salvage.cut_elapsed = 0.0;
                monument.salvage.hand = None;
                if self.phase != Phase::Standing {
                    self.enter(Phase::Standing);
                }
                self.control = SpacelingControl::default();
                self.place = Place::Floor(self.feet);
                return true;
            }
            if cutting_phase {
                // Wait for sufficient battery before starting a fresh 1.5 s cut
                // so the induction torch finishes in one continuous burn.
                if monument.salvage.cut_elapsed == 0.0 && self.spaceling.energy() < 0.65 {
                    if self.phase != Phase::Standing {
                        self.enter(Phase::Standing);
                    }
                    self.control = SpacelingControl::default();
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                monument.step_cut_booster(world, &mut self.spaceling, suit, half_h, false, DT);
                if self.phase != Phase::Standing {
                    self.enter(Phase::Standing);
                }
                self.control = SpacelingControl::default();
                self.place = Place::Floor(self.feet);
                return true;
            }
            if let Some(col) = ingot_collider
                && monument.salvage.grip_cooldown == 0
                && self
                    .spaceling
                    .grip_target(world, self.facing, |id| id == col)
                    .is_some()
            {
                self.spaceling
                    .control_grip(world, &mut self.facing, 0.0, true, |id| id == col);
                monument.salvage.grip_cooldown = 14;
                if self.phase != Phase::Standing {
                    self.enter(Phase::Standing);
                }
                self.control = SpacelingControl::default();
                self.place = Place::Floor(self.feet);
                return true;
            }
            if self.phase != Phase::Walking {
                self.enter(Phase::Walking);
            }
            self.control = SpacelingControl {
                walk: 0.20 * want_facing,
                jump_held: false,
            };
            self.place = Place::Floor(self.feet);
            return true;
        }

        // Navigate across deck, trestle, or ARENA_FLOOR to the booster/ingot spot.
        monument.salvage.cut_elapsed = 0.0;
        monument.salvage.hand = None;
        let same_side =
            (self.feet.x - target_pose.position.x) * (spot.x - target_pose.position.x) >= 0.0;
        let on_ingot = ingot_collider.is_some_and(|col| {
            suit.support
                .is_some_and(|s| s.collider.entity == col.entity)
        }) || suit
            .support
            .is_some_and(|s| s.collider.entity == HEAVY_TANK);
        let past_ingot = if spot.x < target_pose.position.x {
            self.feet.x <= target_pose.position.x - 0.50
        } else {
            self.feet.x >= target_pose.position.x + 0.50
        };
        let near_target_hop = (on_trestle_or_deck
            && self.feet.x >= pad_left - 0.20
            && self.feet.x <= pad_right + 0.20
            || (!on_trestle_or_deck && (self.feet.x - target_pose.position.x).abs() <= 2.20))
            && self.feet.y >= stand_y - 0.20
            && self.feet.y <= stand_y + 2.20
            && !suit.needs_get_up();
        if near_target_hop && (on_ingot || !same_side || (!suit.grounded() && !past_ingot)) {
            self.spaceling.release_grip(world);
            let dir = (spot.x - target_pose.position.x).signum();
            if on_ingot {
                // Standing right on top of the ingot/tank: walk cleanly off its
                // side instead of holding `jump_held` against a grounded latch.
                if self.phase != Phase::Walking {
                    self.enter(Phase::Walking);
                }
                self.control = SpacelingControl {
                    walk: 0.55 * dir,
                    jump_held: false,
                };
                self.place = Place::Floor(self.feet);
                return true;
            }
            if suit.grounded() && self.spaceling.energy() < 0.45 {
                if self.phase != Phase::Standing {
                    self.enter(Phase::Standing);
                }
                self.control = SpacelingControl::default();
                self.place = Place::Floor(self.feet);
                return true;
            }
            let top_y = (target_pose.position.y + CLOCK_ORE_HALF.y).max(stand_y + 0.50);
            let clear_height = self.feet.y >= top_y + 0.22;
            let walk = if clear_height { 0.75 * dir } else { 0.0 };
            // Pulse `jump_held` while grounded so `SpacelingAssembly` always
            // gets a clean rising edge after any touchdown.
            let jump_held = if suit.grounded() {
                (monument.salvage.booster_elapsed_ticks % 16) < 10
            } else {
                self.feet.y < top_y + 0.38
            };
            if self.phase != Phase::Walking {
                self.enter(Phase::Walking);
            }
            self.control = SpacelingControl { walk, jump_held };
            self.place = Place::Floor(self.feet);
            return true;
        }
        if near_target_hop && !suit.grounded() {
            self.control = SpacelingControl::default();
            self.place = Place::Floor(self.feet);
            return true;
        }

        let clear_walk = dy <= 0.45
            && suit.grounded()
            && !suit.needs_get_up()
            && dx.abs() <= 6.0
            && same_side
            && (on_trestle_or_deck
                || ((spot.x <= pad_left - 0.10 && self.feet.x <= pad_left - 0.10)
                    || (spot.x >= pad_right + 0.10 && self.feet.x >= pad_right + 0.10)));
        if clear_walk {
            self.spaceling.release_grip(world);
            let walk = (dx * 1.8).clamp(-0.55, 0.55);
            if walk != 0.0 {
                self.facing = walk.signum();
            }
            if self.phase != Phase::Walking {
                self.enter(Phase::Walking);
            }
            self.control = SpacelingControl {
                walk,
                jump_held: false,
            };
            self.place = Place::Floor(self.feet);
            return true;
        }

        if suit.grounded() && !suit.needs_get_up() {
            self.spaceling.release_grip(world);
            if self.step_clear_of_trestle_sill(suit, monument.pad_x, floor_y, spot.x) {
                return true;
            }
            let crossing_pad = (self.feet.x <= pad_left && spot.x >= pad_right)
                || (self.feet.x >= pad_right && spot.x <= pad_left);
            if self.spaceling.energy() >= 0.85 {
                let gantry_hop = Vec2::new(monument.pad_x - 3.15, gantry_top);
                let right_hop = Vec2::new(monument.pad_x + 1.55, deck_y);
                let destination = if crossing_pad && self.reachable(world, gantry_hop) {
                    gantry_hop
                } else if !crossing_pad && self.reachable(world, spot) {
                    spot
                } else if self.feet.y >= deck_y - 0.15
                    && spot.x >= pad_right
                    && self.feet.x < monument.pad_x + 0.60
                    && self.reachable(world, right_hop)
                {
                    right_hop
                } else if self.reachable(world, gantry_hop)
                    && (self.feet.x - gantry_hop.x).abs() > 1.2
                    && (spot.x - gantry_hop.x).abs() < (spot.x - self.feet.x).abs()
                {
                    gantry_hop
                } else {
                    let pad_min = pad_left - 0.8;
                    let pad_max = pad_right + 0.8;
                    let mid_x = (self.feet.x + spot.x) * 0.5;
                    let drain = self.layout.drain_half_width() + 1.2;
                    let mut safe_x = if mid_x.abs() < drain {
                        drain * (spot.x - self.feet.x).signum()
                    } else {
                        mid_x
                    };
                    if safe_x > pad_min && safe_x < pad_max {
                        let right_clear = pad_max + 0.4;
                        let left_clear = pad_min - 0.4;
                        let min_bound = self.layout.bounds_min.x + self.layout.frame_width + 1.2;
                        let max_bound = self.layout.bounds_max.x - self.layout.frame_width - 1.2;
                        safe_x = if (self.feet.x - right_clear).abs()
                            <= (self.feet.x - left_clear).abs()
                            && right_clear <= max_bound
                            && right_clear.abs() >= drain
                        {
                            right_clear
                        } else if left_clear >= min_bound && left_clear.abs() >= drain {
                            left_clear
                        } else {
                            right_clear.clamp(min_bound, max_bound)
                        };
                    }
                    Vec2::new(safe_x, self.layout.floor_y)
                };
                self.fly(Place::Floor(destination));
                return true;
            }
            self.control = SpacelingControl::default();
            if self.phase != Phase::Standing {
                self.enter(Phase::Standing);
            }
            return true;
        }
        false
    }

    /// Drive an active `Carry` hop for a `75.0 kg` (`0.50 m x 0.50 m`) block
    /// (`SALVAGED_INGOT` or a harvested `Evergreen` fuel block) with crane-lift
    /// takeoff clearance, smooth vertical hysteresis, inverted-pendulum lean
    /// stabilization, and boot-graze rising-edge suppression.
    fn step_heavy_block_carry(
        &mut self,
        suit: SpacelingSnapshot,
        monument: &mut HeavyMonument,
        load_entity: PhysicsId,
        load_pose: BodyMotion,
        fast_floor_relay: bool,
    ) -> bool {
        let (Some(carry), Some(target)) = (
            monument.salvage.carry.as_mut(),
            monument.salvage.carry_target,
        ) else {
            return false;
        };
        let standing_on_load = suit
            .support
            .is_some_and(|s| s.collider.entity == load_entity);
        let grounded_real = suit.grounded() && !standing_on_load;
        if carry.launched() {
            monument.salvage.carry_airborne_ticks += 1;
            let moving_left = target.x < monument.salvage.carry_lip_x;
            let past_lip = if moving_left {
                self.feet.x <= monument.salvage.carry_lip_x
            } else {
                self.feet.x >= monument.salvage.carry_lip_x
            };
            if past_lip && suit.motion.position.y >= target.y + 0.15 {
                monument.salvage.carry_cleared = true;
            }
        }
        let landed_after_flight = monument.salvage.carry_airborne_ticks >= 25
            && grounded_real
            && ((suit.motion.position.x - target.x).abs() <= 0.95
                || (fast_floor_relay
                    && monument.salvage.carry_airborne_ticks >= 35
                    && suit.relative_speed.abs() <= 0.25)
                || monument.salvage.carry_airborne_ticks >= 140);
        if landed_after_flight || monument.salvage.carry_airborne_ticks >= 260 {
            monument.salvage.carry = None;
            monument.salvage.carry_target = None;
            monument.salvage.carry_lip_boost = 0.0;
            monument.salvage.carry_cleared = false;
            monument.salvage.carry_airborne_ticks = 0;
            self.control = SpacelingControl::default();
            if self.phase != Phase::Standing {
                self.enter(Phase::Standing);
            }
            self.place = Place::Floor(self.feet);
            return true;
        }
        let goal_y = if monument.salvage.carry_cleared {
            target.y
        } else {
            target.y + monument.salvage.carry_lip_boost
        };
        let Some(pack) = self.spaceling.jetpack() else {
            return false;
        };
        let mut carry_suit = suit;
        if carry.launched() && standing_on_load {
            carry_suit.support = None;
        }
        let mut ctrl = carry.control(
            &carry_suit,
            pack,
            NavigationGoal {
                id: 0,
                position: Vec2::new(target.x, goal_y),
                velocity: Vec2::ZERO,
                arrival: None,
                deadline_ticks: None,
            },
            DT,
        );
        if carry.launched() {
            // 1. Crane-lift clearance: during the first 0.25 s of a 75 kg lift,
            //    avoid accelerating sideways over the trailing block before it
            //    leaves the floor.
            if monument.salvage.carry_airborne_ticks <= 16 {
                let toward_load = (load_pose.position.x - suit.motion.position.x).signum();
                if ctrl.walk * toward_load > 0.0 {
                    ctrl.walk = 0.0;
                }
            }
            // 2. Smooth vertical hysteresis: prevent 60 Hz `jump_held` chatter
            //    from generating a mid-air rising edge if the swinging block
            //    grazes the boots.
            if monument.salvage.carry_airborne_ticks >= 6 {
                let across = (target.x - suit.motion.position.x).abs();
                let desired_y = if monument.salvage.carry_cleared {
                    target.y + across.min(0.55)
                } else if monument.salvage.carry_lip_boost > 0.0 {
                    target.y + (monument.salvage.carry_lip_boost + 0.85).min(1.70)
                } else {
                    target.y + across.min(if fast_floor_relay { 1.55 } else { 1.05 })
                };
                let climb = suit.motion.linear_velocity.y;
                let target_vy = ((desired_y - suit.motion.position.y) * 2.2).clamp(-1.6, 2.8);
                ctrl.jump_held = if self.control.jump_held {
                    climb < target_vy + 0.55
                } else {
                    climb < target_vy - 0.35
                };
            }
            // 3. Inverted-pendulum lean trim: when carrying a 75 kg block on
            //    one side, leaning past 45 deg triggers `needs_get_up()` and
            //    aborts flight; steering gently in the direction of tilt keeps
            //    the suit upright.
            ctrl.walk = (ctrl.walk - suit.motion.angle * 0.65).clamp(-1.0, 1.0);
            // 4. Never fire a fresh `jump_pressed` edge while the swinging
            //    75 kg block touches the boots — hold the prior `jump_held`
            //    state and slip laterally clear.
            if standing_on_load {
                ctrl.jump_held = self.control.jump_held;
                ctrl.walk = if suit.motion.position.x >= load_pose.position.x {
                    0.20
                } else {
                    -0.20
                };
            }
        }
        let next_phase = if carry.launched() || ctrl.walk != 0.0 || ctrl.jump_held {
            Phase::Walking
        } else {
            Phase::Standing
        };
        if self.phase != next_phase {
            self.enter(next_phase);
        }
        self.control = ctrl;
        self.place = Place::Floor(self.feet);
        true
    }

    /// Drive an active canonical `Carry` flight for a `75.0 kg` `Evergreen`
    /// timber block held on the trailing hand (matching `engine-rapier`'s
    /// `carrying_a_half_log` physics: pure `Carry::control` with continuous
    /// full-thrust climb and natural trailing-pendulum stability for both
    /// `0.50 x 0.50 m` squares and `0.25 x 0.71 m` planks).
    fn step_timber_carry(
        &mut self,
        suit: SpacelingSnapshot,
        monument: &mut HeavyMonument,
        load_entity: PhysicsId,
        load_pose: BodyMotion,
    ) -> bool {
        let (Some(carry), Some(target)) = (
            monument.salvage.carry.as_mut(),
            monument.salvage.carry_target,
        ) else {
            return false;
        };
        let standing_on_load = suit
            .support
            .is_some_and(|s| s.collider.entity == load_entity);
        let grounded_real = suit.grounded() && !standing_on_load;
        if carry.launched() {
            monument.salvage.carry_airborne_ticks += 1;
            let moving_left = target.x < monument.salvage.carry_lip_x;
            let past_lip = if moving_left {
                self.feet.x <= monument.salvage.carry_lip_x
            } else {
                self.feet.x >= monument.salvage.carry_lip_x
            };
            if past_lip && suit.motion.position.y >= target.y + 0.15 {
                monument.salvage.carry_cleared = true;
            }
        }
        let landed_after_flight = monument.salvage.carry_airborne_ticks >= 20
            && grounded_real
            && ((suit.motion.position.x - target.x).abs() <= 0.95
                || (monument.salvage.carry_airborne_ticks >= 30
                    && suit.relative_speed.abs() <= 0.30)
                || monument.salvage.carry_airborne_ticks >= 120);
        if landed_after_flight || monument.salvage.carry_airborne_ticks >= 240 {
            monument.salvage.carry = None;
            monument.salvage.carry_target = None;
            monument.salvage.carry_lip_boost = 0.0;
            monument.salvage.carry_cleared = false;
            monument.salvage.carry_airborne_ticks = 0;
            self.control = SpacelingControl::default();
            if self.phase != Phase::Standing {
                self.enter(Phase::Standing);
            }
            self.place = Place::Floor(self.feet);
            return true;
        }
        let goal_y = if monument.salvage.carry_cleared {
            target.y
        } else {
            target.y + monument.salvage.carry_lip_boost
        };
        let Some(pack) = self.spaceling.jetpack() else {
            return false;
        };
        let mut carry_suit = suit;
        if carry.launched() && standing_on_load {
            carry_suit.support = None;
        }
        let mut ctrl = carry.control(
            &carry_suit,
            pack,
            NavigationGoal {
                id: 0,
                position: Vec2::new(target.x, goal_y),
                velocity: Vec2::ZERO,
                arrival: None,
                deadline_ticks: None,
            },
            DT,
        );
        if carry.launched() {
            // Slung-load attitude protection: when continuous full thrust keeps
            // the 75 kg grip saturated long enough to roll the suit past ~35 deg
            // and still rotating outward, pause vertical thrust for a few ticks
            // so the grip unloads and airborne balance arrests the roll before
            // reaching the 45 deg (`0.785 rad`) `needs_get_up()` threshold.
            let angle = suit.motion.angle;
            let spin = suit.motion.angular_velocity;
            if suit.motion.linear_velocity.y > -0.5
                && ((angle.abs() > 0.62 && angle * spin > 0.0) || angle.abs() > 0.72)
            {
                ctrl.jump_held = false;
            }
            if standing_on_load {
                ctrl.jump_held = self.control.jump_held;
                ctrl.walk = if suit.motion.position.x >= load_pose.position.x {
                    0.20
                } else {
                    -0.20
                };
            }
        }
        let next_phase = if carry.launched() || ctrl.walk != 0.0 || ctrl.jump_held {
            Phase::Walking
        } else {
            Phase::Standing
        };
        if self.phase != next_phase {
            self.enter(next_phase);
        }
        self.control = ctrl;
        self.place = Place::Floor(self.feet);
        true
    }

    /// Phase C of monument prep: harvest up to two local `75.0 kg` fuel blocks
    /// from fallen Clock `Evergreen` branches (`Evergreen::split_log`) or loose
    /// offcuts and carry them onto `gantry_deck`'s left feedstock bay before
    /// `SpaceportResupply` is dispatched.
    fn tend_monument_timber_salvage(
        &mut self,
        world: &mut PhysicsWorld,
        suit: SpacelingSnapshot,
        grove: &[Evergreen],
        monument: &mut HeavyMonument,
        held_timber: Option<LooseWood>,
    ) -> bool {
        monument.salvage.unclamp_elapsed = 0.0;
        monument.salvage.cut_elapsed = 0.0;
        monument.salvage.hand = None;

        // Claim any active harvested timber block that has now settled cleanly
        // inside `gantry_deck`'s left feedstock bay.
        if held_timber.is_none()
            && let Some(active) = monument.salvage.active_timber
            && monument.feedstock_block_staged(world, active)
        {
            if !monument
                .salvaged_feedstock
                .iter()
                .any(|p| p.body == active.body)
            {
                monument.salvaged_feedstock.push(active);
            }
            monument.salvage.active_timber = None;
            monument.salvage.timber_elapsed_ticks = 0;
            monument.salvage.reset_transient();
            if monument.staged_feedstock_count(world) >= 2
                || !monument.timber_salvageable(world, grove)
            {
                return false;
            }
        }

        monument.salvage.timber_elapsed_ticks += 1;
        if monument.salvage.timber_elapsed_ticks > TIMBER_SALVAGE_TIMEOUT_TICKS {
            if held_timber.is_some() {
                self.spaceling.release_grip(world);
            }
            monument.reset_salvage();
            monument.salvage.active_timber = None;
            monument.salvage.timber_abandoned = true;
            return false;
        }

        let floor_y = monument.floor_y();
        let deck_y = monument.deck_y;
        let gantry_top = monument.gantry_top();
        let gantry_local_y = SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x - 0.002;
        let half_h = self.spaceling.spec().half_height();
        let pad_left = monument.pad_x - HEAVY_LEFT_OUTER;
        let pad_right = monument.pad_x + HEAVY_RIGHT_OUTER;

        // 1. Holding a 75 kg `Evergreen` timber block: relay it onto
        //    `gantry_deck`'s left feedstock bay (`[-3.75, -2.55]`) and release.
        if let Some(timber) = held_timber {
            monument.salvage.reset_timber_cut();
            monument.salvage.active_timber = Some(timber);
            let Some(timber_pose) = world.motion(timber.body) else {
                self.spaceling.release_grip(world);
                monument.reset_salvage();
                monument.salvage.active_timber = None;
                return false;
            };
            let loc = timber_pose.position - Vec2::new(monument.pad_x, deck_y);
            let on_deck = suit
                .support
                .is_some_and(|s| s.collider.entity == HEAVY_GANTRY_DECK);
            let on_right_trestle = suit.support.is_some_and(|s| {
                s.collider.entity == HEAVY_RIGHT_TRESTLE || s.collider.entity == HEAVY_SLED
            });
            let on_foundry = suit
                .support
                .is_some_and(|s| s.collider.entity == CLOCK_FOUNDRY);
            let on_left_trestle = suit
                .support
                .is_some_and(|s| s.collider.entity == HEAVY_LEFT_TRESTLE);

            let from_right = timber_pose.position.x < suit.motion.position.x;
            let slot_x = monument.next_feedstock_slot_x(world, from_right);
            let clear_of_staged = monument.salvaged_feedstock.iter().all(|&p| {
                p.body == timber.body
                    || !monument.feedstock_block_staged(world, p)
                    || world
                        .motion(p.body)
                        .is_none_or(|m| (m.position.x - timber_pose.position.x).abs() >= 0.58)
            });
            let block_reach = timber.half.x.max(timber.half.y);
            let clear_of_tank = !monument.tank.as_ref().is_some_and(|t| {
                world.motion(t.body()).is_some_and(|tm| {
                    tm.position.y >= gantry_top - 0.15
                        && (tm.position.x - timber_pose.position.x).abs() < 0.56
                })
            });

            // Reached an open feedstock slot on `gantry_deck`: settle and release!
            let max_feed_x = if block_reach > 0.30 { -2.60 } else { -2.28 };
            if on_deck
                && loc.x >= -3.65
                && loc.x <= max_feed_x
                && loc.y >= gantry_local_y - 0.15
                && clear_of_staged
                && clear_of_tank
                && (loc.x - slot_x).abs() <= 0.24
            {
                monument.salvage.carry = None;
                monument.salvage.carry_target = None;
                monument.salvage.carry_airborne_ticks = 0;
                if monument.salvage.grip_cooldown == 0
                    && suit.relative_speed.abs() <= 0.20
                    && timber_pose.linear_velocity.length() <= 0.30
                {
                    self.spaceling.release_grip(world);
                    monument.salvage.grip_cooldown = 36;
                }
                if self.phase != Phase::Standing {
                    self.enter(Phase::Standing);
                }
                self.control = SpacelingControl::default();
                self.place = Place::Floor(self.feet);
                return true;
            }

            // Continue active 75 kg trailing-hand Carry flight.
            if self.step_timber_carry(suit, monument, timber.body.entity, timber_pose) {
                return true;
            }

            if !suit.grounded() || suit.needs_get_up() {
                self.control = SpacelingControl::default();
                self.place = Place::Floor(self.feet);
                return true;
            }

            let tank_blocking_on_deck = on_deck
                && monument.tank.as_ref().is_some_and(|t| {
                    world.motion(t.body()).is_some_and(|m| {
                        let tloc = m.position - Vec2::new(monument.pad_x, deck_y);
                        tloc.y >= gantry_local_y - 0.15 && loc.x > tloc.x - 0.30
                    })
                });
            let staged_blocking_on_deck = on_deck
                && monument.salvaged_feedstock.iter().any(|&p| {
                    p.body != timber.body
                        && monument.feedstock_block_staged(world, p)
                        && world.motion(p.body).is_some_and(|m| {
                            let sx = m.position.x - monument.pad_x;
                            (sx - loc.x) * (slot_x - loc.x) > 0.0
                                && (sx - loc.x).abs() < (slot_x - loc.x).abs() + 0.45
                        })
                });
            let standing_on_timber = suit
                .support
                .is_some_and(|s| s.collider.entity == timber.body.entity);
            if standing_on_timber && monument.salvage.grip_cooldown == 0 {
                self.spaceling.release_grip(world);
                monument.salvage.grip_cooldown = 16;
                self.control = SpacelingControl::default();
                self.place = Place::Floor(self.feet);
                return true;
            }
            let scrap_behind_left = monument.booster_scrap.is_some_and(|scrap| {
                world.motion(scrap.body).is_some_and(|m| {
                    (m.position.y - floor_y).abs() <= 0.70
                        && m.position.x < self.feet.x
                        && self.feet.x - m.position.x < 1.15
                })
            });
            let scrap_behind_right = monument.booster_scrap.is_some_and(|scrap| {
                world.motion(scrap.body).is_some_and(|m| {
                    (m.position.y - floor_y).abs() <= 0.70
                        && m.position.x > self.feet.x
                        && m.position.x - self.feet.x < 1.15
                })
            });
            let on_right_floor_now = self.feet.x >= monument.pad_x;
            // Hold the 75 kg timber block on the trailing hand (left hand when
            // flying right, right hand when flying left) so `Carry` matches
            // `engine-rapier`'s trailing-pendulum lift physics.
            let wrong_hand_now = if on_right_floor_now {
                timber_pose.position.x < suit.motion.position.x - 0.08
            } else {
                timber_pose.position.x > suit.motion.position.x + 0.08
            };
            let opposite_face_x =
                timber_pose.position.x + if on_right_floor_now { -0.58 } else { 0.58 };
            let opposite_face_blocked = !on_deck
                && !on_foundry
                && !on_left_trestle
                && !on_right_trestle
                && wrong_hand_now
                && ((!on_right_floor_now && opposite_face_x > pad_left - 0.25)
                    || (on_right_floor_now && opposite_face_x < pad_right + 0.25)
                    || grove.iter().any(|tree| {
                        tree.loose_segments(world).any(|seg| {
                            seg.entity != timber.body.entity
                                && world.motion(seg).is_some_and(|m| {
                                    (m.position.y - floor_y).abs() <= 0.85
                                        && (m.position.x - opposite_face_x).abs() < 0.78
                                })
                        })
                    })
                    || monument.booster_scrap.is_some_and(|scrap| {
                        world.motion(scrap.body).is_some_and(|m| {
                            (m.position.y - floor_y).abs() <= 0.70
                                && (m.position.x - opposite_face_x).abs() < 0.68
                        })
                    }));
            let walking_clear_of_sill = !on_deck
                && !on_foundry
                && !on_left_trestle
                && !on_right_trestle
                && ((self.feet.x < monument.pad_x
                    && self.feet.x > pad_left - 1.85
                    && !scrap_behind_left)
                    || (self.feet.x >= monument.pad_x
                        && self.feet.x < pad_right + 1.85
                        && !scrap_behind_right));
            let dragging_out_of_gantry_overhang = on_left_trestle
                && self.feet.x >= monument.pad_x - 6.05
                && timber_pose.position.x > suit.motion.position.x + 0.08
                && timber_pose.position.x > monument.pad_x - 4.45;
            let needs_carry_charge = !walking_clear_of_sill
                && !dragging_out_of_gantry_overhang
                && (!on_foundry
                    || timber_pose.position.x > monument.pad_x - 5.15
                    || (timber_pose.position.x < suit.motion.position.x - 0.08
                        && self.feet.x >= monument.pad_x - 5.65
                        && self.feet.x <= monument.pad_x - 5.15))
                && (!on_deck || tank_blocking_on_deck || staged_blocking_on_deck)
                && !(on_left_trestle
                    && self.feet.x < monument.pad_x - 6.05
                    && self.feet.x > monument.pad_x - 7.22);
            if needs_carry_charge && self.spaceling.energy() < 0.95 {
                if self.phase != Phase::Standing {
                    self.enter(Phase::Standing);
                }
                self.control = SpacelingControl::default();
                self.place = Place::Floor(self.feet);
                return true;
            }

            // On `gantry_deck`: hop over `HeavyTank` or an already-staged block
            // if it sits between us and our open slot, else walk gently into slot.
            if on_deck {
                if tank_blocking_on_deck {
                    if timber_pose.position.x > suit.motion.position.x + 0.08
                        && monument.salvage.grip_cooldown == 0
                    {
                        self.spaceling.release_grip(world);
                        monument.salvage.grip_cooldown = 16;
                        self.control = SpacelingControl::default();
                        self.place = Place::Floor(self.feet);
                        return true;
                    }
                    let hop_slot = monument.next_feedstock_slot_x(world, true);
                    let target = Vec2::new(monument.pad_x + hop_slot + 0.52, gantry_top + half_h);
                    let climb_x = self.feet.x.max(monument.pad_x - 0.95);
                    let approach = (climb_x - target.x).max(1.2);
                    monument.salvage.carry = Some(Carry::over_ledge(approach));
                    monument.salvage.carry_target = Some(target);
                    monument.salvage.carry_lip_x = monument.pad_x - 2.10;
                    monument.salvage.carry_lip_boost = 0.78;
                    monument.salvage.carry_cleared = false;
                    monument.salvage.carry_airborne_ticks = 0;
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                if staged_blocking_on_deck {
                    let pilot_offset = if slot_x < loc.x { 0.52 } else { -0.52 };
                    let target_x = (monument.pad_x + slot_x + pilot_offset)
                        .clamp(monument.pad_x - 3.85, monument.pad_x - 2.15);
                    let target = Vec2::new(target_x, gantry_top + half_h);
                    monument.salvage.carry = Some(Carry::default());
                    monument.salvage.carry_target = Some(target);
                    monument.salvage.carry_lip_x = target.x;
                    monument.salvage.carry_lip_boost = 0.0;
                    monument.salvage.carry_cleared = false;
                    monument.salvage.carry_airborne_ticks = 0;
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                let err = slot_x - loc.x;
                let mut walk = (err * 1.4).clamp(-0.32, 0.32);
                let tank_close_right = monument.tank.as_ref().is_some_and(|t| {
                    world.motion(t.body()).is_some_and(|tm| {
                        tm.position.y >= gantry_top - 0.15
                            && tm.position.x > timber_pose.position.x
                            && tm.position.x - timber_pose.position.x < 0.72
                    })
                });
                if walk > 0.0 && tank_close_right {
                    walk = 0.0;
                }
                if self.phase != Phase::Walking {
                    self.enter(Phase::Walking);
                }
                self.control = SpacelingControl {
                    walk,
                    jump_held: false,
                };
                self.place = Place::Floor(self.feet);
                return true;
            }

            // On `HEAVY_RIGHT_TRESTLE` / `HEAVY_SLED`: carry with the block on
            // the trailing (right) hand over `HeavyTank` into the open left
            // feedstock slot (`-2.78` then `-3.42`).
            if on_right_trestle {
                if timber_pose.position.x < suit.motion.position.x - 0.08 {
                    if monument.salvage.grip_cooldown == 0 {
                        self.spaceling.release_grip(world);
                        monument.salvage.grip_cooldown = 16;
                    }
                    self.control = SpacelingControl::default();
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                if self.feet.x < monument.pad_x + 0.90 {
                    if self.phase != Phase::Walking {
                        self.enter(Phase::Walking);
                    }
                    self.control = SpacelingControl {
                        walk: 0.35,
                        jump_held: false,
                    };
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                let tank_on_bay = monument.tank_salvaged(world);
                let hop_slot = monument.next_feedstock_slot_x(world, false);
                let land_x = (monument.pad_x + hop_slot - 0.52).max(monument.pad_x - 3.85);
                let target = Vec2::new(land_x, gantry_top + half_h);
                monument.salvage.carry = Some(Carry::default());
                monument.salvage.carry_target = Some(target);
                monument.salvage.carry_lip_x =
                    monument.pad_x - if tank_on_bay { 2.10 } else { 1.05 };
                monument.salvage.carry_lip_boost = if tank_on_bay { 0.45 } else { 0.15 };
                monument.salvage.carry_cleared = false;
                monument.salvage.carry_airborne_ticks = 0;
                self.place = Place::Floor(self.feet);
                return true;
            }

            // On `CLOCK_FOUNDRY`: lift directly from `-5.45` with the block
            // trailing on the left hand straight onto `gantry_deck`.
            if on_foundry {
                if timber_pose.position.x > suit.motion.position.x + 0.08 {
                    if timber_pose.position.x > monument.pad_x - 5.15 {
                        // Block is still down in the `[-5.20, -4.00]` bay right
                        // of the hearth: hoist it left onto the hearth center
                        // on the trailing right hand instead of dropping it back.
                        let target = Vec2::new(
                            monument.pad_x - 6.30,
                            deck_y + 2.0 * CLOCK_FOUNDRY_HALF.y + half_h,
                        );
                        monument.salvage.carry = Some(Carry::default());
                        monument.salvage.carry_target = Some(target);
                        monument.salvage.carry_lip_x = monument.pad_x - 5.40;
                        monument.salvage.carry_lip_boost = 0.45;
                        monument.salvage.carry_cleared = false;
                        monument.salvage.carry_airborne_ticks = 0;
                        self.place = Place::Floor(self.feet);
                        return true;
                    }
                    if timber_pose.position.x > monument.pad_x - 5.80
                        && self.feet.x > monument.pad_x - 6.55
                    {
                        // Pull a block resting near the right edge of the hearth
                        // back to the hearth center so there is room to stand to
                        // its right on `ClockFoundry` for the trailing-hand lift.
                        if self.phase != Phase::Walking {
                            self.enter(Phase::Walking);
                        }
                        self.control = SpacelingControl {
                            walk: -0.35,
                            jump_held: false,
                        };
                        self.place = Place::Floor(self.feet);
                        return true;
                    }
                    if self.feet.x < monument.pad_x - 5.90
                        && timber_pose.position.x < monument.pad_x - 6.35
                    {
                        if self.phase != Phase::Walking {
                            self.enter(Phase::Walking);
                        }
                        self.control = SpacelingControl {
                            walk: 0.35,
                            jump_held: false,
                        };
                        self.place = Place::Floor(self.feet);
                        return true;
                    }
                    if monument.salvage.grip_cooldown == 0 {
                        self.spaceling.release_grip(world);
                        monument.salvage.grip_cooldown = 16;
                    }
                    self.control = SpacelingControl::default();
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                if self.feet.x < monument.pad_x - 5.65 {
                    if self.phase != Phase::Walking {
                        self.enter(Phase::Walking);
                    }
                    self.control = SpacelingControl {
                        walk: 0.35,
                        jump_held: false,
                    };
                } else if self.feet.x > monument.pad_x - 5.25 {
                    if self.phase != Phase::Walking {
                        self.enter(Phase::Walking);
                    }
                    self.control = SpacelingControl {
                        walk: -0.30,
                        jump_held: false,
                    };
                } else {
                    let hop_slot = monument.next_feedstock_slot_x(world, true);
                    let has_staged = monument.staged_feedstock_count(world) >= 1;
                    let tank_max_x = monument
                        .tank
                        .as_ref()
                        .and_then(|t| world.motion(t.body()))
                        .filter(|m| m.position.y >= gantry_top - 0.15)
                        .map_or(monument.pad_x - 2.02, |m| {
                            (m.position.x - 0.58).min(monument.pad_x - 2.02)
                        });
                    let land_x = (monument.pad_x + hop_slot + if has_staged { 0.64 } else { 0.52 })
                        .clamp(monument.pad_x - 3.05, tank_max_x.max(monument.pad_x - 2.35));
                    let target = Vec2::new(land_x, gantry_top + half_h);
                    monument.salvage.carry = Some(Carry::default());
                    monument.salvage.carry_target = Some(target);
                    monument.salvage.carry_lip_x = if has_staged {
                        (land_x - 0.15).max(monument.pad_x - 2.50)
                    } else {
                        monument.pad_x - 3.45
                    };
                    monument.salvage.carry_lip_boost = if has_staged { 0.75 } else { 0.55 };
                    monument.salvage.carry_cleared = false;
                    monument.salvage.carry_airborne_ticks = 0;
                }
                self.place = Place::Floor(self.feet);
                return true;
            }

            // On `HEAVY_LEFT_TRESTLE`: step up onto `ClockFoundry` (either from
            // the left apron or from the narrow bay beside `gantry_deck`'s
            // overhang) so the final lift to `gantry_deck` always clears the
            // `-3.984` deck lip with the trailing block.
            if on_left_trestle {
                let right_of_foundry = self.feet.x >= monument.pad_x - 6.05;
                let wrong_trestle_hand = if right_of_foundry {
                    // Flying LEFT onto `ClockFoundry`: trailing hand is RIGHT.
                    timber_pose.position.x < suit.motion.position.x - 0.08
                } else {
                    // Flying RIGHT onto `ClockFoundry`: trailing hand is LEFT.
                    timber_pose.position.x > suit.motion.position.x + 0.08
                };
                if wrong_trestle_hand && monument.salvage.grip_cooldown == 0 {
                    self.spaceling.release_grip(world);
                    monument.salvage.grip_cooldown = 16;
                    self.control = SpacelingControl::default();
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                // Drag a block tucked beneath `gantry_deck`'s `-3.984` overhang
                // cleanly left on foot before hopping up onto `ClockFoundry`.
                if dragging_out_of_gantry_overhang {
                    if self.phase != Phase::Walking {
                        self.enter(Phase::Walking);
                    }
                    self.control = SpacelingControl {
                        walk: -0.35,
                        jump_held: false,
                    };
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                // Step clear of `ClockFoundry`'s `-6.90` left wall so wall
                // contact jitter never keeps `Carry`'s steady timer from firing.
                if !right_of_foundry && self.feet.x > monument.pad_x - 7.22 {
                    if self.phase != Phase::Walking {
                        self.enter(Phase::Walking);
                    }
                    self.control = SpacelingControl {
                        walk: -0.30,
                        jump_held: false,
                    };
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                let target = Vec2::new(
                    monument.pad_x - if right_of_foundry { 6.25 } else { 5.50 },
                    deck_y + 2.0 * CLOCK_FOUNDRY_HALF.y + half_h,
                );
                monument.salvage.carry = Some(Carry::default());
                monument.salvage.carry_target = Some(target);
                monument.salvage.carry_lip_x = if right_of_foundry {
                    monument.pad_x - 5.35
                } else {
                    monument.pad_x - 6.55
                };
                monument.salvage.carry_lip_boost = if right_of_foundry { 0.45 } else { 0.20 };
                monument.salvage.carry_cleared = false;
                monument.salvage.carry_airborne_ticks = 0;
                self.place = Place::Floor(self.feet);
                return true;
            }

            // Carrying 75 kg `Evergreen` block on `ARENA_FLOOR`: relay toward
            // the nearer elevated trestle wing on the trailing hand and lift
            // cleanly up onto its deck via canonical `Carry::default()`.
            let on_right_floor = self.feet.x >= monument.pad_x;
            let wrong_hand = if on_right_floor {
                timber_pose.position.x < suit.motion.position.x - 0.08
            } else {
                timber_pose.position.x > suit.motion.position.x + 0.08
            };
            if wrong_hand && opposite_face_blocked {
                let under_overhang = (!on_right_floor && timber_pose.position.x > pad_left - 0.55)
                    || (on_right_floor && timber_pose.position.x < pad_right + 0.55);
                if under_overhang {
                    // Block is tucked underneath the trestle overhang: drag it
                    // cleanly out on foot instead of jumping up into the sill.
                    let pull_dir = if on_right_floor { 1.0_f32 } else { -1.0_f32 };
                    if self.phase != Phase::Walking {
                        self.enter(Phase::Walking);
                    }
                    self.control = SpacelingControl {
                        walk: 0.45 * pull_dir,
                        jump_held: false,
                    };
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                // Near the trestle sill (scrap/overhang clutter), hop outward
                // on the trailing hand into open floor; out under the Evergreen
                // crown, hop toward the spaceport away from the tree trunk.
                let near_sill = if on_right_floor {
                    self.feet.x <= pad_right + 4.0
                } else {
                    self.feet.x >= pad_left - 4.0
                };
                let hop_dir = match (on_right_floor, near_sill) {
                    (true, true) | (false, false) => 1.0_f32,
                    (true, false) | (false, true) => -1.0_f32,
                };
                let min_bound = self.layout.bounds_min.x + self.layout.frame_width + 1.2;
                let max_bound = self.layout.bounds_max.x - self.layout.frame_width - 1.2;
                let mut hop_x = (self.feet.x + hop_dir * 2.4).clamp(min_bound, max_bound);
                if !near_sill {
                    if !on_right_floor {
                        hop_x = hop_x.min(pad_left - 2.05);
                    } else {
                        hop_x = hop_x.max(pad_right + 2.05);
                    }
                }
                if (hop_x - self.feet.x).abs() < 1.0 {
                    hop_x = (self.feet.x - hop_dir * 2.4).clamp(min_bound, max_bound);
                }
                let target = Vec2::new(hop_x, floor_y + half_h);
                monument.salvage.carry = Some(Carry::default());
                monument.salvage.carry_target = Some(target);
                monument.salvage.carry_lip_x = target.x;
                monument.salvage.carry_lip_boost = 0.0;
                monument.salvage.carry_cleared = false;
                monument.salvage.carry_airborne_ticks = 0;
                self.place = Place::Floor(self.feet);
                return true;
            }
            if wrong_hand && monument.salvage.grip_cooldown == 0 {
                self.spaceling.release_grip(world);
                monument.salvage.grip_cooldown = 16;
                self.control = SpacelingControl::default();
                self.place = Place::Floor(self.feet);
                return true;
            }
            let drain = self.layout.drain_half_width() + 1.2;
            if on_right_floor {
                if self.feet.x < pad_right + 1.55 {
                    if scrap_behind_right {
                        let hop_x = monument
                            .booster_scrap
                            .and_then(|s| world.motion(s.body))
                            .map_or(pad_right + 2.00, |m| {
                                (m.position.x + 1.05).max(pad_right + 1.80)
                            });
                        let target = Vec2::new(hop_x, floor_y + half_h);
                        monument.salvage.carry = Some(Carry::default());
                        monument.salvage.carry_target = Some(target);
                        monument.salvage.carry_lip_x = target.x;
                        monument.salvage.carry_lip_boost = 0.0;
                        monument.salvage.carry_cleared = false;
                        monument.salvage.carry_airborne_ticks = 0;
                    } else {
                        if self.phase != Phase::Walking {
                            self.enter(Phase::Walking);
                        }
                        self.control = SpacelingControl {
                            walk: 0.45,
                            jump_held: false,
                        };
                    }
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                let trestle_target = Vec2::new(monument.pad_x + 1.25, deck_y + half_h);
                if self.feet.x <= pad_right + 2.60 {
                    monument.salvage.carry = Some(Carry::default());
                    monument.salvage.carry_target = Some(trestle_target);
                    monument.salvage.carry_lip_x = pad_right - 0.55;
                    monument.salvage.carry_lip_boost = 0.20;
                } else {
                    let mut hop_x = (self.feet.x - 5.5).max(pad_right + 1.85);
                    if hop_x.abs() < drain {
                        hop_x = (-drain).max(pad_right + 1.85);
                    }
                    let target = Vec2::new(hop_x, floor_y + half_h);
                    monument.salvage.carry = Some(Carry::default());
                    monument.salvage.carry_target = Some(target);
                    monument.salvage.carry_lip_x = hop_x;
                    monument.salvage.carry_lip_boost = 0.0;
                }
            } else {
                if self.feet.x > pad_left - 1.85 {
                    if scrap_behind_left {
                        let hop_x = monument
                            .booster_scrap
                            .and_then(|s| world.motion(s.body))
                            .map_or(pad_left - 2.20, |m| {
                                (m.position.x - 1.05).min(pad_left - 2.05)
                            });
                        let target = Vec2::new(hop_x, floor_y + half_h);
                        monument.salvage.carry = Some(Carry::default());
                        monument.salvage.carry_target = Some(target);
                        monument.salvage.carry_lip_x = target.x;
                        monument.salvage.carry_lip_boost = 0.0;
                        monument.salvage.carry_cleared = false;
                        monument.salvage.carry_airborne_ticks = 0;
                    } else {
                        if self.phase != Phase::Walking {
                            self.enter(Phase::Walking);
                        }
                        self.control = SpacelingControl {
                            walk: -0.45,
                            jump_held: false,
                        };
                    }
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                // Trailing-hand `Carry::default()` climbs cleanly over any
                // staged `SALVAGED_INGOT` (`[-8.85, -8.25]`) onto open
                // `HEAVY_LEFT_TRESTLE` (`-7.15`, trailing block at `-7.70`).
                let apron_target = Vec2::new(monument.pad_x - 7.15, deck_y + half_h);
                if self.feet.x >= pad_left - 2.75 {
                    monument.salvage.carry = Some(Carry::default());
                    monument.salvage.carry_target = Some(apron_target);
                    monument.salvage.carry_lip_x = pad_left + 1.65;
                    monument.salvage.carry_lip_boost = if monument.ingot_salvaged(world) {
                        0.85
                    } else {
                        0.25
                    };
                } else {
                    let mut hop_x = (self.feet.x + 5.5).min(pad_left - 2.05);
                    if hop_x.abs() < drain {
                        hop_x = drain.min(pad_left - 2.05);
                    }
                    let target = Vec2::new(hop_x, floor_y + half_h);
                    monument.salvage.carry = Some(Carry::default());
                    monument.salvage.carry_target = Some(target);
                    monument.salvage.carry_lip_x = hop_x;
                    monument.salvage.carry_lip_boost = 0.0;
                }
            }
            monument.salvage.carry_cleared = false;
            monument.salvage.carry_airborne_ticks = 0;
            self.place = Place::Floor(self.feet);
            return true;
        }

        // 2. Empty-handed: wait for any just-pruned standing branch to finish
        //    tumbling down to `ARENA_FLOOR`, otherwise pick the next harvestable
        //    offcut, fallen log, fallen multi-segment bough, or standing tip.
        monument.salvage.carry = None;
        monument.salvage.carry_target = None;
        if let Some((falling_body, wait_ticks)) = monument.salvage.pruned_falling {
            let still_valid = monument.has_falling_pruned_timber(world);
            let settled_free = world.motion(falling_body).is_some_and(|pose| {
                grove
                    .iter()
                    .any(|t| t.loose_segments(world).any(|b| b == falling_body))
                    && pose.position.y <= floor_y + 1.40
                    && pose.linear_velocity.length() <= 0.35
                    && pose.angular_velocity.abs() <= 0.40
            });
            if !still_valid || settled_free {
                monument.salvage.pruned_falling = None;
            } else {
                monument.salvage.pruned_falling = Some((falling_body, wait_ticks + 1));
                monument.salvage.reset_timber_cut();
                monument.salvage.pruning_climb = false;
                if let Some(pose) = world.motion(falling_body) {
                    let pad_dir = if pose.position.x < monument.pad_x {
                        1.0_f32
                    } else {
                        -1.0_f32
                    };
                    if self.feet.y > floor_y + 0.90 {
                        if suit.grounded() && !suit.needs_get_up() {
                            // Step cleanly off the cut end of the parent bough
                            // back down toward `ARENA_FLOOR`.
                            self.facing = pad_dir;
                            if self.phase != Phase::Walking {
                                self.enter(Phase::Walking);
                            }
                            self.control = SpacelingControl {
                                walk: pad_dir * 0.50,
                                jump_held: false,
                            };
                        } else {
                            // Gentle jetpack brake on descent so boots land upright.
                            let brake =
                                suit.motion.linear_velocity.y < -4.2 && self.feet.y < floor_y + 2.4;
                            self.control = SpacelingControl {
                                walk: pad_dir * 0.25,
                                jump_held: brake,
                            };
                        }
                    } else {
                        if self.phase != Phase::Standing {
                            self.enter(Phase::Standing);
                        }
                        self.control = SpacelingControl::default();
                    }
                    self.place = Place::Floor(self.feet);
                    return true;
                }
            }
        }

        let Some(candidate) = monument.next_harvestable_timber(world, grove, self.feet.x) else {
            monument.salvage.reset_timber_cut();
            monument.salvage.pruning_climb = false;
            return false;
        };
        if let HarvestTimber::PruneBranch(branch) = candidate {
            return self.tend_monument_timber_prune(world, suit, grove, monument, branch);
        }
        monument.salvage.pruning_climb = false;
        let (target_pose, sawing_log, timber_collider) = match candidate {
            HarvestTimber::PruneBranch(_) => unreachable!("handled above"),
            HarvestTimber::FallenLog { body, cut } => {
                let Some(pose) = world.motion(body) else {
                    monument.salvage.reset_timber_cut();
                    return false;
                };
                (pose, Some((body, cut)), None)
            }
            HarvestTimber::Offcut(piece) => {
                monument.salvage.active_timber = Some(piece);
                let Some(pose) = world.motion(piece.body) else {
                    monument.salvage.active_timber = None;
                    return false;
                };
                let loc = pose.position - Vec2::new(monument.pad_x, deck_y);
                let in_feed_bay = loc.x >= -3.88
                    && loc.x <= -2.25
                    && loc.y >= gantry_local_y + 0.08
                    && loc.y <= gantry_local_y + 0.46;
                if in_feed_bay {
                    // Already resting inside `gantry_deck`'s feedstock bay — wait for settle.
                    if self.phase != Phase::Standing {
                        self.enter(Phase::Standing);
                    }
                    self.control = SpacelingControl::default();
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                (
                    pose,
                    None,
                    Some(ColliderId::new(piece.body.entity, ColliderRole::PRIMARY, 0)),
                )
            }
        };

        let stand_y = if target_pose.position.y >= gantry_top - 0.15
            && target_pose.position.x >= monument.pad_x - 6.95
        {
            gantry_top
        } else if target_pose.position.y >= deck_y + SLED_DECK_HEIGHT - 0.12
            && (target_pose.position.x - monument.pad_x).abs() <= SLED_OUTER_HALF + 0.25
        {
            deck_y + SLED_DECK_HEIGHT
        } else if target_pose.position.y >= deck_y - 0.15 {
            let loc_x = target_pose.position.x - monument.pad_x;
            if (loc_x - CLOCK_FOUNDRY_X).abs() <= CLOCK_FOUNDRY_HALF.x + 0.15 {
                deck_y + 2.0 * CLOCK_FOUNDRY_HALF.y
            } else {
                deck_y
            }
        } else {
            floor_y
        };
        let on_trestle_or_deck = stand_y >= deck_y - 0.05;
        let deck_tank_x = (stand_y >= gantry_top - 0.05)
            .then(|| {
                monument.tank.as_ref().and_then(|t| {
                    let m = world.motion(t.body())?;
                    (m.position.y >= gantry_top - 0.15).then_some(m.position.x)
                })
            })
            .flatten();
        let outward = if on_trestle_or_deck {
            let loc_x = target_pose.position.x - monument.pad_x;
            if stand_y >= gantry_top - 0.05 {
                let right_blocked =
                    deck_tank_x.is_some_and(|tx| (target_pose.position.x + 0.58 - tx).abs() < 0.78);
                if right_blocked { -1.0_f32 } else { 1.0_f32 }
            } else if loc_x >= -2.0 || (stand_y < deck_y + 0.20 && loc_x >= -5.20) {
                -1.0_f32
            } else {
                1.0_f32
            }
        } else {
            // Stand on the spaceport-facing open side of a fallen branch or
            // offcut (away from the `Evergreen` trunk, and placing the carried
            // block on the trailing hand for `Carry`).
            if target_pose.position.x >= monument.pad_x {
                -1.0_f32
            } else {
                1.0_f32
            }
        };
        let (min_x, max_x) = if stand_y >= gantry_top - 0.05 {
            (monument.pad_x - 3.90, monument.pad_x - 0.80)
        } else if stand_y >= deck_y + CLOCK_FOUNDRY_HALF.y
            && (target_pose.position.x - (monument.pad_x + CLOCK_FOUNDRY_X)).abs()
                <= CLOCK_FOUNDRY_HALF.x + 0.15
        {
            (monument.pad_x - 6.80, monument.pad_x - 5.26)
        } else if stand_y >= deck_y - 0.05 {
            if target_pose.position.x >= monument.pad_x - 2.0 {
                (monument.pad_x - 0.35, pad_right - 0.35)
            } else {
                (pad_left + 0.35, monument.pad_x - 4.15)
            }
        } else {
            let floor_min = monument.floor_span[0] + 0.45;
            let floor_max = monument.floor_span[1] - 0.45;
            if target_pose.position.x < monument.pad_x {
                (floor_min, (pad_left - 0.15).max(floor_min))
            } else {
                ((pad_right + 0.15).min(floor_max), floor_max)
            }
        };
        let stand_offset = if sawing_log.is_some() { 0.80 } else { 0.58 };
        let prefer_x = target_pose.position.x + outward * stand_offset;
        let target_entity = timber_collider
            .map(|c| c.entity)
            .or_else(|| sawing_log.map(|(log, _)| log.entity));
        let trunk_blocks = |x: f32| {
            (!on_trestle_or_deck
                && (grove.iter().any(|tree| {
                    world
                        .motion(tree.ball())
                        .is_some_and(|m| (m.position.x - x).abs() < 0.85)
                        || tree.loose_segments(world).any(|seg| {
                            Some(seg.entity) != target_entity
                                && world.motion(seg).is_some_and(|m| {
                                    (m.position.y - floor_y).abs() <= 0.85
                                        && (m.position.x - x).abs() < 0.72
                                })
                        })
                }) || monument.booster_scrap.is_some_and(|scrap| {
                    world.motion(scrap.body).is_some_and(|m| {
                        (m.position.y - floor_y).abs() <= 0.70 && (m.position.x - x).abs() < 0.65
                    })
                })))
                || (on_trestle_or_deck
                    && monument.salvaged_ingot.is_some_and(|ingot| {
                        world.motion(ingot.body).is_some_and(|m| {
                            m.position.y >= deck_y - 0.15 && (m.position.x - x).abs() < 0.44
                        })
                    }))
        };
        let obstacle_top_y = |x: f32| -> f32 {
            let mut top = floor_y;
            if on_trestle_or_deck {
                return top;
            }
            for tree in grove {
                for seg in tree.loose_segments(world) {
                    if Some(seg.entity) != target_entity
                        && let Some((lo, hi)) = world.body_solid_bounds(seg)
                        && hi.x > x - 0.35
                        && lo.x < x + 0.35
                        && lo.y < floor_y + 0.85
                    {
                        top = top.max(hi.y);
                    }
                }
            }
            if let Some(scrap) = monument.booster_scrap
                && let Some((lo, hi)) = world.body_solid_bounds(scrap.body)
                && hi.x > x - 0.30
                && lo.x < x + 0.30
                && lo.y < floor_y + 0.70
            {
                top = top.max(hi.y);
            }
            top
        };
        let alt_x = target_pose.position.x - outward * stand_offset;
        let stand_x = if prefer_x >= min_x && prefer_x <= max_x && !trunk_blocks(prefer_x) {
            prefer_x
        } else if alt_x >= min_x && alt_x <= max_x && !trunk_blocks(alt_x) {
            alt_x
        } else if alt_x >= min_x
            && alt_x <= max_x
            && (prefer_x < min_x
                || prefer_x > max_x
                || (!on_trestle_or_deck && obstacle_top_y(alt_x) + 0.05 < obstacle_top_y(prefer_x)))
        {
            alt_x
        } else {
            prefer_x.clamp(min_x, max_x)
        };
        let want_facing = if target_pose.position.x >= stand_x {
            1.0_f32
        } else {
            -1.0_f32
        };
        let spot = Vec2::new(stand_x, stand_y);
        let dx = spot.x - self.feet.x;
        let dy = (self.feet.y - spot.y).abs();

        let dy_ok = dy <= 0.45 || (dy <= 0.62 && !on_trestle_or_deck);
        let standing_on_target =
            target_entity.is_some_and(|e| suit.support.is_some_and(|s| s.collider.entity == e));
        // If an offcut is perched atop a fallen remnant log (on the floor) or
        // atop `SALVAGED_INGOT` (on the trestle), a small hop raises the suit's
        // chest clear of the obstacle so the hand sightline reaches the
        // offcut's clean side face directly.
        if !suit.grounded()
            && !suit.needs_get_up()
            && !standing_on_target
            && target_pose.position.y > stand_y + 0.48
            && dx.abs() <= 0.85
            && monument.salvage.grip_cooldown == 0
            && let Some(col) = timber_collider
            && self
                .spaceling
                .grip_target(world, want_facing, |id| id == col)
                .is_some()
        {
            self.facing = want_facing;
            self.spaceling
                .control_grip(world, &mut self.facing, 0.0, true, |id| id == col);
            monument.salvage.grip_cooldown = 14;
            self.control = SpacelingControl::default();
            self.place = Place::Floor(self.feet);
            return true;
        }
        if dx.abs() <= 0.65
            && dy_ok
            && !standing_on_target
            && suit.grounded()
            && !suit.needs_get_up()
        {
            if self.spaceling.grip(world).is_some() {
                self.spaceling.release_grip(world);
                monument.salvage.reset_timber_cut();
                return true;
            }
            let close_enough = dx.abs() <= 0.18
                || (sawing_log.is_some()
                    && (self.feet.x - target_pose.position.x).abs() <= 1.20
                    && (self.feet.x - target_pose.position.x) * (spot.x - target_pose.position.x)
                        > 0.0)
                || (sawing_log.is_none()
                    && timber_collider.is_some_and(|col| {
                        self.spaceling
                            .grip_target(world, want_facing, |id| id == col)
                            .is_some()
                    }));
            if !close_enough {
                monument.salvage.reset_timber_cut();
                let walk = (dx * 2.2).clamp(-0.45, 0.45);
                if !on_trestle_or_deck
                    && suit.grounded()
                    && walk.abs() >= 0.20
                    && suit.relative_speed.abs() < 0.08
                {
                    monument.salvage.walk_stall_ticks =
                        monument.salvage.walk_stall_ticks.saturating_add(1);
                } else {
                    monument.salvage.walk_stall_ticks = 0;
                }
                let blocked_floor = !on_trestle_or_deck
                    && monument.salvage.walk_stall_ticks >= 18
                    && self.spaceling.energy() >= 0.35;
                self.facing = walk.signum();
                if self.phase != Phase::Walking {
                    self.enter(Phase::Walking);
                }
                self.control = SpacelingControl {
                    walk,
                    jump_held: blocked_floor && (self.age % 24) < 8,
                };
                self.place = Place::Floor(self.feet);
                return true;
            }
            if self.facing * want_facing < 0.0 {
                monument.salvage.reset_timber_cut();
                self.facing = want_facing;
                if self.phase != Phase::Walking {
                    self.enter(Phase::Walking);
                }
                self.control = SpacelingControl {
                    walk: 0.12 * want_facing,
                    jump_held: false,
                };
                self.place = Place::Floor(self.feet);
                return true;
            }
            let max_speed = if sawing_log.is_some() { 0.16 } else { 0.35 };
            if suit.relative_speed.abs() > max_speed {
                monument.salvage.reset_timber_cut();
                if self.phase != Phase::Standing {
                    self.enter(Phase::Standing);
                }
                self.control = SpacelingControl::default();
                self.place = Place::Floor(self.feet);
                return true;
            }
            if let Some((log, cut)) = sawing_log {
                monument.step_saw_timber(world, log, cut, suit, half_h, false, DT);
                if self.phase != Phase::Standing {
                    self.enter(Phase::Standing);
                }
                self.control = SpacelingControl::default();
                self.place = Place::Floor(self.feet);
                return true;
            }
            if let Some(col) = timber_collider
                && monument.salvage.grip_cooldown == 0
                && self
                    .spaceling
                    .grip_target(world, self.facing, |id| id == col)
                    .is_some()
            {
                self.spaceling
                    .control_grip(world, &mut self.facing, 0.0, true, |id| id == col);
                monument.salvage.grip_cooldown = 14;
                if self.phase != Phase::Standing {
                    self.enter(Phase::Standing);
                }
                self.control = SpacelingControl::default();
                self.place = Place::Floor(self.feet);
                return true;
            }
            let can_perched_hop = !on_trestle_or_deck || target_pose.position.y > stand_y + 0.48;
            if can_perched_hop && suit.grounded() && suit.relative_speed.abs() < 0.08 {
                monument.salvage.walk_stall_ticks =
                    monument.salvage.walk_stall_ticks.saturating_add(1);
            } else if suit.grounded() {
                monument.salvage.walk_stall_ticks = 0;
            }
            let perched_hop = can_perched_hop
                && monument.salvage.walk_stall_ticks >= 18
                && self.spaceling.energy() >= 0.35;
            if self.phase != Phase::Walking {
                self.enter(Phase::Walking);
            }
            self.control = SpacelingControl {
                walk: (if perched_hop { 0.35 } else { 0.20 }) * want_facing,
                jump_held: perched_hop && (self.age % 24) < 8,
            };
            self.place = Place::Floor(self.feet);
            return true;
        }

        // If we are perched up on a standing Evergreen bough while our target
        // offcut or fallen log is down on ARENA_FLOOR, step off the outer end
        // of the bough to drop cleanly down to the floor.
        if !on_trestle_or_deck
            && self.feet.y > floor_y + 1.0
            && suit.grounded()
            && !suit.needs_get_up()
            && suit
                .support
                .is_some_and(|s| canonical::EVERGREEN.contains(&s.collider.entity.value()))
        {
            monument.salvage.reset_timber_cut();
            self.spaceling.release_grip(world);
            let pad_dir = if self.feet.x < monument.pad_x {
                1.0_f32
            } else {
                -1.0_f32
            };
            self.facing = pad_dir;
            self.flight = None;
            if self.phase != Phase::Walking {
                self.enter(Phase::Walking);
            }
            self.control = SpacelingControl {
                walk: pad_dir * 0.50,
                jump_held: false,
            };
            self.place = Place::Floor(self.feet);
            return true;
        }

        // Navigate across deck, trestle, or ARENA_FLOOR to the timber target.
        monument.salvage.reset_timber_cut();
        let same_side =
            (self.feet.x - target_pose.position.x) * (spot.x - target_pose.position.x) >= 0.0;
        let on_target_or_obstacle = timber_collider.is_some_and(|col| {
            suit.support
                .is_some_and(|s| s.collider.entity == col.entity)
        }) || sawing_log.is_some_and(|(log, _)| {
            suit.support
                .is_some_and(|s| s.collider.entity == log.entity)
        }) || suit
            .support
            .is_some_and(|s| s.collider.entity == HEAVY_TANK)
            || monument.salvaged_ingot.is_some_and(|ingot| {
                suit.support
                    .is_some_and(|s| s.collider.entity == ingot.body.entity)
            })
            || monument.booster_scrap.is_some_and(|scrap| {
                suit.support
                    .is_some_and(|s| s.collider.entity == scrap.body.entity)
            })
            || (!on_trestle_or_deck
                && suit
                    .support
                    .is_some_and(|s| canonical::EVERGREEN.contains(&s.collider.entity.value())));
        let past_target = if spot.x < target_pose.position.x {
            self.feet.x <= target_pose.position.x - 0.55
        } else {
            self.feet.x >= target_pose.position.x + 0.55
        };
        let near_target_hop = self.phase != Phase::Flying
            && (on_trestle_or_deck
                && self.feet.x >= pad_left - 0.20
                && self.feet.x <= pad_right + 0.20
                || (!on_trestle_or_deck && (self.feet.x - target_pose.position.x).abs() <= 2.40))
            && self.feet.y >= stand_y - 0.20
            && self.feet.y <= stand_y + 2.20
            && !suit.needs_get_up();
        if near_target_hop
            && (on_target_or_obstacle || !same_side || (!suit.grounded() && !past_target))
        {
            self.spaceling.release_grip(world);
            let dir = (spot.x - target_pose.position.x).signum();
            let on_target_itself =
                target_entity.is_some_and(|e| suit.support.is_some_and(|s| s.collider.entity == e));
            if on_target_or_obstacle {
                let step_dir = if on_target_itself {
                    dir
                } else {
                    let toward_spot = (spot.x - self.feet.x).signum();
                    if toward_spot == 0.0 { dir } else { toward_spot }
                };
                if self.phase != Phase::Walking {
                    self.enter(Phase::Walking);
                }
                self.control = SpacelingControl {
                    walk: 0.55 * step_dir,
                    jump_held: false,
                };
                self.place = Place::Floor(self.feet);
                return true;
            }
            if suit.grounded() && self.spaceling.energy() < 0.45 {
                if self.phase != Phase::Standing {
                    self.enter(Phase::Standing);
                }
                self.control = SpacelingControl::default();
                self.place = Place::Floor(self.feet);
                return true;
            }
            let top_y = (target_pose.position.y + CLOCK_ORE_HALF.y).max(stand_y + 0.55);
            let clear_height = self.feet.y >= top_y + 0.24;
            let walk = if clear_height { 0.75 * dir } else { 0.0 };
            let jump_held = if suit.grounded() {
                (monument.salvage.timber_elapsed_ticks % 16) < 10
            } else {
                self.feet.y < top_y + 0.42
            };
            if self.phase != Phase::Walking {
                self.enter(Phase::Walking);
            }
            self.control = SpacelingControl { walk, jump_held };
            self.place = Place::Floor(self.feet);
            return true;
        }
        if near_target_hop && !suit.grounded() {
            let hopping_obstacle = !on_trestle_or_deck
                && same_side
                && past_target
                && monument.salvage.walk_stall_ticks >= 18;
            let walk = if hopping_obstacle {
                0.65 * dx.signum()
            } else if same_side && past_target {
                (dx * 1.4).clamp(-0.45, 0.45)
            } else {
                0.0
            };
            let jump_held = hopping_obstacle && self.feet.y < floor_y + 0.95;
            self.control = SpacelingControl { walk, jump_held };
            self.place = Place::Floor(self.feet);
            return true;
        }

        let on_foundry = suit
            .support
            .is_some_and(|s| s.collider.entity == CLOCK_FOUNDRY);
        let max_walk = if on_trestle_or_deck { 6.0 } else { 8.5 };
        let clear_walk = dy <= 0.65
            && (suit.grounded()
                || (on_trestle_or_deck
                    && self.feet.y >= deck_y - 0.10
                    && self.feet.y <= deck_y + 1.10))
            && !suit.needs_get_up()
            && dx.abs() <= max_walk
            && same_side
            && (on_trestle_or_deck
                || (suit.grounded()
                    && ((spot.x <= pad_left - 0.10 && self.feet.x <= pad_left - 0.10)
                        || (spot.x >= pad_right + 0.10 && self.feet.x >= pad_right + 0.10))));
        if clear_walk {
            self.spaceling.release_grip(world);
            let walk = (dx * 1.8).clamp(-0.55, 0.55);
            if walk != 0.0 {
                self.facing = walk.signum();
            }
            if !on_trestle_or_deck
                && suit.grounded()
                && walk.abs() >= 0.20
                && suit.relative_speed.abs() < 0.08
            {
                monument.salvage.walk_stall_ticks =
                    monument.salvage.walk_stall_ticks.saturating_add(1);
            } else if suit.grounded() {
                monument.salvage.walk_stall_ticks = 0;
            }
            let step_up = on_trestle_or_deck
                && !on_foundry
                && self.feet.y < deck_y + 2.0 * CLOCK_FOUNDRY_HALF.y - 0.02
                && ((walk > 0.0
                    && self.feet.x >= monument.pad_x - 7.45
                    && self.feet.x <= monument.pad_x - 6.75)
                    || (walk < 0.0
                        && self.feet.x >= monument.pad_x - 5.35
                        && self.feet.x <= monument.pad_x - 4.75));
            let ingot_ahead = on_trestle_or_deck
                && monument.salvaged_ingot.is_some_and(|ingot| {
                    world.motion(ingot.body).is_some_and(|m| {
                        let ahead = (m.position.x - self.feet.x) * walk.signum();
                        ahead > 0.12
                            && ahead < 0.85
                            && self.feet.y < m.position.y + CLOCK_ORE_HALF.y + 0.12
                    })
                });
            let blocked_floor = !on_trestle_or_deck && monument.salvage.walk_stall_ticks >= 18;
            let want_hop = step_up || ingot_ahead || blocked_floor;
            if suit.grounded() && want_hop && self.spaceling.energy() < 0.35 {
                if self.phase != Phase::Standing {
                    self.enter(Phase::Standing);
                }
                self.control = SpacelingControl::default();
                self.place = Place::Floor(self.feet);
                return true;
            }
            if self.phase != Phase::Walking {
                self.enter(Phase::Walking);
            }
            self.control = SpacelingControl {
                walk,
                jump_held: if suit.grounded() {
                    want_hop && (self.age % 20) < 8
                } else {
                    want_hop
                },
            };
            self.place = Place::Floor(self.feet);
            return true;
        }

        self.fly_toward_floor_timber_spot(
            world, suit, grove, monument, spot, floor_y, deck_y, gantry_top, pad_left, pad_right,
        )
    }

    /// Approach and prune an outer leaf-tip `Evergreen` branch at its base
    /// hinge: either standing on `ARENA_FLOOR` beside a fallen multi-segment
    /// bough, or climbing smoothly through open sky onto its sturdy parent
    /// bough in a standing Clock `Evergreen` crown.
    fn tend_monument_timber_prune(
        &mut self,
        world: &mut PhysicsWorld,
        suit: SpacelingSnapshot,
        grove: &[Evergreen],
        monument: &mut HeavyMonument,
        branch: PrunableBranch,
    ) -> bool {
        let floor_y = monument.floor_y();
        let deck_y = monument.deck_y;
        let gantry_top = monument.gantry_top();
        let pad_left = monument.pad_x - HEAVY_LEFT_OUTER;
        let pad_right = monument.pad_x + HEAVY_RIGHT_OUTER;
        let floor_min = monument.floor_span[0] + 0.45;
        let floor_max = monument.floor_span[1] - 0.45;
        let pad_dir = if branch.position.x < monument.pad_x {
            1.0_f32
        } else {
            -1.0_f32
        };

        if !branch.standing {
            // Fallen multi-segment bough lying on `ARENA_FLOOR`: stand on the
            // spaceport-facing side of its hinge and saw it apart on foot.
            monument.salvage.pruning_climb = false;
            let stand_x = (branch.hinge_pos.x + pad_dir * 0.72).clamp(floor_min, floor_max);
            let want_facing = (branch.hinge_pos.x - stand_x).signum();
            let spot = Vec2::new(stand_x, floor_y);
            let dx = spot.x - self.feet.x;
            let dy = (self.feet.y - spot.y).abs();
            let on_branch = suit.support.is_some_and(|s| {
                s.collider.entity == branch.body.entity || s.collider.entity == branch.parent.entity
            });

            if on_branch && suit.grounded() && !suit.needs_get_up() {
                monument.salvage.reset_timber_cut();
                self.spaceling.release_grip(world);
                self.facing = pad_dir;
                if self.phase != Phase::Walking {
                    self.enter(Phase::Walking);
                }
                self.control = SpacelingControl {
                    walk: pad_dir * 0.50,
                    jump_held: false,
                };
                self.place = Place::Floor(self.feet);
                return true;
            }

            if dx.abs() <= 0.70 && dy <= 0.45 && suit.grounded() && !suit.needs_get_up() {
                if self.spaceling.grip(world).is_some() {
                    self.spaceling.release_grip(world);
                    monument.salvage.reset_timber_cut();
                    return true;
                }
                let in_reach = (suit.motion.position - branch.hinge_pos).length() <= 1.35;
                if dx.abs() > 0.22 && !in_reach {
                    monument.salvage.reset_timber_cut();
                    let walk = (dx * 2.2).clamp(-0.45, 0.45);
                    if walk.abs() >= 0.20 && suit.relative_speed.abs() < 0.08 {
                        monument.salvage.walk_stall_ticks =
                            monument.salvage.walk_stall_ticks.saturating_add(1);
                    } else {
                        monument.salvage.walk_stall_ticks = 0;
                    }
                    let blocked =
                        monument.salvage.walk_stall_ticks >= 18 && self.spaceling.energy() >= 0.35;
                    self.facing = walk.signum();
                    if self.phase != Phase::Walking {
                        self.enter(Phase::Walking);
                    }
                    self.control = SpacelingControl {
                        walk,
                        jump_held: blocked && (self.age % 24) < 8,
                    };
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                if self.facing * want_facing < 0.0 {
                    monument.salvage.reset_timber_cut();
                    self.facing = want_facing;
                    if self.phase != Phase::Walking {
                        self.enter(Phase::Walking);
                    }
                    self.control = SpacelingControl {
                        walk: 0.12 * want_facing,
                        jump_held: false,
                    };
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                if suit.relative_speed.abs() > 0.20 {
                    monument.salvage.reset_timber_cut();
                    if self.phase != Phase::Standing {
                        self.enter(Phase::Standing);
                    }
                    self.control = SpacelingControl::default();
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                monument.step_prune_timber(world, branch, suit, false, DT);
                if self.phase != Phase::Standing {
                    self.enter(Phase::Standing);
                }
                self.control = SpacelingControl::default();
                self.place = Place::Floor(self.feet);
                return true;
            }

            monument.salvage.reset_timber_cut();
            if dy <= 0.55
                && suit.grounded()
                && !suit.needs_get_up()
                && dx.abs() <= 8.5
                && ((spot.x <= pad_left - 0.10 && self.feet.x <= pad_left - 0.10)
                    || (spot.x >= pad_right + 0.10 && self.feet.x >= pad_right + 0.10))
            {
                self.spaceling.release_grip(world);
                let walk = (dx * 1.8).clamp(-0.55, 0.55);
                if walk != 0.0 {
                    self.facing = walk.signum();
                }
                if walk.abs() >= 0.20 && suit.relative_speed.abs() < 0.08 {
                    monument.salvage.walk_stall_ticks =
                        monument.salvage.walk_stall_ticks.saturating_add(1);
                } else {
                    monument.salvage.walk_stall_ticks = 0;
                }
                let blocked =
                    monument.salvage.walk_stall_ticks >= 18 && self.spaceling.energy() >= 0.35;
                if self.phase != Phase::Walking {
                    self.enter(Phase::Walking);
                }
                self.control = SpacelingControl {
                    walk,
                    jump_held: blocked && (self.age % 20) < 8,
                };
                self.place = Place::Floor(self.feet);
                return true;
            }
            return self.fly_toward_floor_timber_spot(
                world, suit, grove, monument, spot, floor_y, deck_y, gantry_top, pad_left,
                pad_right,
            );
        }

        // Standing crown outer leaf tip: perch cleanly on `branch.parent`, face
        // outward toward `branch.hinge_pos`, and saw the hinge free so the tip
        // drops straight down to `ARENA_FLOOR`.
        let stand_spot = branch.parent_top;
        let want_facing = (branch.hinge_pos.x - stand_spot.x).signum();
        let approach_x = (branch.position.x + pad_dir * 1.65).clamp(floor_min, floor_max);
        let dx = stand_spot.x - self.feet.x;
        let dy = (self.feet.y - stand_spot.y).abs();
        let on_cut_branch = suit
            .support
            .is_some_and(|s| s.collider.entity == branch.body.entity);
        let on_parent = suit
            .support
            .is_some_and(|s| s.collider.entity == branch.parent.entity);

        // 1. Landed on the outer tip we're about to cut: walk inward onto parent.
        if on_cut_branch && suit.grounded() && !suit.needs_get_up() {
            monument.salvage.pruning_climb = false;
            monument.salvage.reset_timber_cut();
            self.spaceling.release_grip(world);
            let dir = (stand_spot.x - self.feet.x).signum();
            self.facing = dir;
            if self.phase != Phase::Walking {
                self.enter(Phase::Walking);
            }
            self.control = SpacelingControl {
                walk: dir * 0.45,
                jump_held: false,
            };
            self.place = Place::Floor(self.feet);
            return true;
        }

        // 2. Perched on the parent bough right beside the base hinge: saw!
        if (on_parent || (dx.abs() <= 0.55 && dy <= 0.45))
            && !on_cut_branch
            && suit.grounded()
            && !suit.needs_get_up()
        {
            monument.salvage.pruning_climb = false;
            if self.spaceling.grip(world).is_some() {
                self.spaceling.release_grip(world);
                monument.salvage.reset_timber_cut();
                return true;
            }
            if dx.abs() > 0.24 {
                monument.salvage.reset_timber_cut();
                let walk = (dx * 2.0).clamp(-0.35, 0.35);
                self.facing = walk.signum();
                if self.phase != Phase::Walking {
                    self.enter(Phase::Walking);
                }
                self.control = SpacelingControl {
                    walk,
                    jump_held: false,
                };
                self.place = Place::Floor(self.feet);
                return true;
            }
            if self.facing * want_facing < 0.0 {
                monument.salvage.reset_timber_cut();
                self.facing = want_facing;
                if self.phase != Phase::Walking {
                    self.enter(Phase::Walking);
                }
                self.control = SpacelingControl {
                    walk: 0.12 * want_facing,
                    jump_held: false,
                };
                self.place = Place::Floor(self.feet);
                return true;
            }
            if suit.relative_speed.abs() > 0.24 {
                monument.salvage.reset_timber_cut();
                if self.phase != Phase::Standing {
                    self.enter(Phase::Standing);
                }
                self.control = SpacelingControl::default();
                self.place = Place::Floor(self.feet);
                return true;
            }
            monument.step_prune_timber(world, branch, suit, false, DT);
            if self.phase != Phase::Standing {
                self.enter(Phase::Standing);
            }
            self.control = SpacelingControl::default();
            self.place = Place::Floor(self.feet);
            return true;
        }

        // 3. Controlled vertical-then-lateral tier-corridor climb from open sky
        //    at `approach_x` right onto `branch.parent` (never overshooting up
        //    into the next bough tier above).
        monument.salvage.reset_timber_cut();
        let near_approach = (self.feet.x - approach_x).abs() <= 1.25
            && (self.feet.y - floor_y).abs() <= 0.55
            && suit.grounded()
            && !suit.needs_get_up();
        if self.phase != Phase::Flying && (monument.salvage.pruning_climb || near_approach) {
            self.spaceling.release_grip(world);
            if suit.needs_get_up() {
                monument.salvage.pruning_climb = false;
                return false;
            }
            if suit.grounded() {
                if (self.feet.y - stand_spot.y).abs() <= 0.55
                    && (self.feet.x - stand_spot.x).abs() <= 1.65
                {
                    // Touched down on a neighboring bough segment in the same tier:
                    // walk horizontally onto `parent`.
                    monument.salvage.pruning_climb = false;
                    let walk = ((stand_spot.x - self.feet.x) * 1.8).clamp(-0.45, 0.45);
                    if walk != 0.0 {
                        self.facing = walk.signum();
                    }
                    if self.phase != Phase::Walking {
                        self.enter(Phase::Walking);
                    }
                    self.control = SpacelingControl {
                        walk,
                        jump_held: false,
                    };
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                if (self.feet.x - approach_x).abs() > 1.35 {
                    monument.salvage.pruning_climb = false;
                } else if self.spaceling.energy() < 0.85 {
                    if self.phase != Phase::Standing {
                        self.enter(Phase::Standing);
                    }
                    self.control = SpacelingControl::default();
                    self.place = Place::Floor(self.feet);
                    return true;
                } else {
                    monument.salvage.pruning_climb = true;
                    if self.phase != Phase::Walking {
                        self.enter(Phase::Walking);
                    }
                    self.control = SpacelingControl {
                        walk: ((approach_x - self.feet.x) * 0.8).clamp(-0.25, 0.25),
                        jump_held: (self.age % 14) < 8,
                    };
                    self.place = Place::Floor(self.feet);
                    return true;
                }
            } else {
                let clear_y = branch.parent_top.y.max(branch.branch_top_y) + 0.16;
                if (self.feet.x - stand_spot.x).abs() <= 0.32 && self.feet.y >= stand_spot.y - 0.05
                {
                    // Centered right above `parent` — cut thrust and settle gently.
                    let walk = ((stand_spot.x - self.feet.x) * 1.2).clamp(-0.35, 0.35);
                    if self.phase != Phase::Walking {
                        self.enter(Phase::Walking);
                    }
                    self.control = SpacelingControl {
                        walk,
                        jump_held: false,
                    };
                    self.place = Place::Floor(self.feet);
                    return true;
                }
                let cleared_bough = self.feet.y >= clear_y - 0.08;
                let target_x = if cleared_bough {
                    stand_spot.x
                } else {
                    approach_x
                };
                let walk = ((target_x - self.feet.x) * 0.95).clamp(-0.68, 0.68);
                let desired_y = clear_y + 0.08;
                let target_vy = ((desired_y - self.feet.y) * 2.6).clamp(-1.4, 2.8);
                let climb = suit.motion.linear_velocity.y;
                let jump_held = if self.control.jump_held {
                    climb < target_vy + 0.45
                } else {
                    climb < target_vy - 0.25
                };
                if self.phase != Phase::Walking {
                    self.enter(Phase::Walking);
                }
                self.control = SpacelingControl { walk, jump_held };
                self.place = Place::Floor(self.feet);
                return true;
            }
        }

        // 4. Not yet at `approach_x`: walk or floor-hop across `ARENA_FLOOR` to
        //    the open-sky staging point just outside the bough tip.
        let approach_spot = Vec2::new(approach_x, floor_y);
        let adx = approach_spot.x - self.feet.x;
        let ady = (self.feet.y - floor_y).abs();
        if ady <= 0.55
            && suit.grounded()
            && !suit.needs_get_up()
            && adx.abs() <= 6.0
            && ((approach_spot.x <= pad_left - 0.10 && self.feet.x <= pad_left - 0.10)
                || (approach_spot.x >= pad_right + 0.10 && self.feet.x >= pad_right + 0.10))
        {
            self.spaceling.release_grip(world);
            let walk = (adx * 1.8).clamp(-0.55, 0.55);
            if walk != 0.0 {
                self.facing = walk.signum();
            }
            if walk.abs() >= 0.20 && suit.relative_speed.abs() < 0.08 {
                monument.salvage.walk_stall_ticks =
                    monument.salvage.walk_stall_ticks.saturating_add(1);
            } else {
                monument.salvage.walk_stall_ticks = 0;
            }
            let blocked =
                monument.salvage.walk_stall_ticks >= 18 && self.spaceling.energy() >= 0.35;
            if self.phase != Phase::Walking {
                self.enter(Phase::Walking);
            }
            self.control = SpacelingControl {
                walk,
                jump_held: blocked && (self.age % 20) < 8,
            };
            self.place = Place::Floor(self.feet);
            return true;
        }
        self.fly_toward_floor_timber_spot(
            world,
            suit,
            grove,
            monument,
            approach_spot,
            floor_y,
            deck_y,
            gantry_top,
            pad_left,
            pad_right,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn fly_toward_floor_timber_spot(
        &mut self,
        world: &mut PhysicsWorld,
        suit: SpacelingSnapshot,
        grove: &[Evergreen],
        monument: &HeavyMonument,
        spot: Vec2,
        floor_y: f32,
        deck_y: f32,
        gantry_top: f32,
        pad_left: f32,
        pad_right: f32,
    ) -> bool {
        if suit.grounded() && !suit.needs_get_up() {
            self.spaceling.release_grip(world);
            if self.step_clear_of_trestle_sill(suit, monument.pad_x, floor_y, spot.x) {
                return true;
            }
            // Never launch a parabolic jetpack arc directly beneath a standing
            // Evergreen crown — land at the open-sky drip-line on the
            // spaceport-facing side first and walk under the boughs on foot.
            let min_bound = self.layout.bounds_min.x + self.layout.frame_width + 1.2;
            let max_bound = self.layout.bounds_max.x - self.layout.frame_width - 1.2;
            let mut fly_spot = spot;
            if (spot.y - floor_y).abs() <= 0.30 {
                for tree in grove {
                    if let Some(m) = world.motion(tree.ball())
                        && (spot.x - m.position.x).abs() < 6.8
                    {
                        let open_side = if monument.pad_x >= m.position.x {
                            1.0_f32
                        } else {
                            -1.0_f32
                        };
                        let drip_x = (m.position.x + open_side * 7.2).clamp(min_bound, max_bound);
                        if (self.feet.x - drip_x).abs() > 1.0 {
                            fly_spot = Vec2::new(drip_x, floor_y);
                        }
                        break;
                    }
                }
            }
            let crossing_pad = (self.feet.x <= pad_left && fly_spot.x >= pad_right)
                || (self.feet.x >= pad_right && fly_spot.x <= pad_left);
            if self.spaceling.energy() >= 0.85 {
                let gantry_hop = Vec2::new(monument.pad_x - 3.15, gantry_top);
                let right_hop = Vec2::new(monument.pad_x + 1.55, deck_y);
                let destination = if crossing_pad && self.reachable(world, gantry_hop) {
                    gantry_hop
                } else if !crossing_pad && self.reachable(world, fly_spot) {
                    fly_spot
                } else if self.feet.y >= deck_y - 0.15
                    && fly_spot.x >= pad_right
                    && self.feet.x < monument.pad_x + 0.60
                    && self.reachable(world, right_hop)
                {
                    right_hop
                } else {
                    let pad_min = pad_left - 0.8;
                    let pad_max = pad_right + 0.8;
                    let drain = self.layout.drain_half_width() + 1.2;
                    let mut step_x = (self.feet.x + (fly_spot.x - self.feet.x).clamp(-10.0, 10.0))
                        .clamp(min_bound, max_bound);
                    if step_x.abs() < drain {
                        step_x = (drain * (fly_spot.x - self.feet.x).signum())
                            .clamp(min_bound, max_bound);
                    }
                    if step_x > pad_min && step_x < pad_max {
                        let right_clear = pad_max + 0.4;
                        let left_clear = pad_min - 0.4;
                        step_x = if (self.feet.x - right_clear).abs()
                            <= (self.feet.x - left_clear).abs()
                            && right_clear <= max_bound
                            && right_clear.abs() >= drain
                        {
                            right_clear
                        } else if left_clear >= min_bound && left_clear.abs() >= drain {
                            left_clear
                        } else {
                            right_clear.clamp(min_bound, max_bound)
                        };
                    }
                    Vec2::new(step_x, self.layout.floor_y)
                };
                self.fly(Place::Floor(destination));
                return true;
            }
            self.control = SpacelingControl::default();
            if self.phase != Phase::Standing {
                self.enter(Phase::Standing);
            }
            return true;
        }
        false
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
                && (heavy.foundry_driver.phase == FoundryPhase::Stopped
                    || (matches!(
                        heavy.foundry_driver.phase,
                        FoundryPhase::HandedOffToCrew | FoundryPhase::ReadyForBoard
                    ) && heavy.launcher.stage() == CrewLaunchStage::Stopped)))
        {
            self.heavy_launch = Some(heavy);
            return false;
        }

        // Active two-stage ascent: Stage-1 heavy booster burn -> real
        // `core_clamp` separation at tank burnout -> Stage-2 unfolded
        // `StarshipCore` climb straight out the top of the Clock.
        if heavy.flight.is_some() {
            match heavy.ascent {
                HeavyAscent::BoosterBurn => {
                    let fuel = heavy.tank.as_ref().map_or(0.0, PropellantTank::fuel);
                    if fuel <= 1e-4 || !heavy.firing {
                        // Stage-1 MECO / burnout: release `core_clamp` while
                        // keeping the pilot's structural crew harness bolted to
                        // `StarshipCore`, and impart a momentum-conserving
                        // separation kick (`-2.5 m/s` lower stage / `+1.52 m/s`
                        // crewed upper stage).
                        heavy.firing = false;
                        if let Some(stage) = heavy.pad.payload {
                            world.remove_connection(stage.clamp);
                        }
                        let m_lower = world
                            .body_mass(heavy.booster.body())
                            .unwrap_or(ThrusterSpec::HEAVY.mass)
                            + heavy
                                .tank
                                .as_ref()
                                .and_then(|t| world.body_mass(t.body()))
                                .unwrap_or(TankSpec::HEAVY.dry_mass);
                        let m_upper = heavy
                            .starship_core
                            .and_then(|c| world.body_mass(c.body))
                            .unwrap_or(STARSHIP_CORE_MASS)
                            + world.body_mass(self.spaceling.body()).unwrap_or(0.2507);
                        let upper_dv = (m_lower * STAGE_SEPARATION_DV / m_upper.max(0.05)).min(3.5);

                        if let Some(m) = world.motion(heavy.booster.body()) {
                            world.set_velocity(
                                heavy.booster.body(),
                                m.linear_velocity - Vec2::Y * STAGE_SEPARATION_DV,
                                m.angular_velocity - 0.22,
                                true,
                            );
                            world.set_damping(heavy.booster.body(), DRAG, DRAG);
                        }
                        if let Some(tank) = &heavy.tank
                            && let Some(m) = world.motion(tank.body())
                        {
                            world.set_velocity(
                                tank.body(),
                                m.linear_velocity - Vec2::Y * STAGE_SEPARATION_DV,
                                m.angular_velocity - 0.22,
                                true,
                            );
                            world.set_damping(tank.body(), DRAG, DRAG);
                        }
                        if let Some(core) = heavy.starship_core
                            && let Some(m) = world.motion(core.body)
                        {
                            world.set_velocity(
                                core.body,
                                m.linear_velocity + Vec2::Y * upper_dv,
                                m.angular_velocity,
                                true,
                            );
                        }
                        if let Some(m) = world.motion(self.spaceling.body()) {
                            world.set_velocity(
                                self.spaceling.body(),
                                m.linear_velocity + Vec2::Y * upper_dv,
                                m.angular_velocity,
                                true,
                            );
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
                    heavy.ascent = HeavyAscent::StarshipClimb;
                    if self.phase != Phase::Standing {
                        self.enter(Phase::Standing);
                    }
                    self.control = SpacelingControl::default();
                }
                HeavyAscent::StarshipClimb => {
                    if self.phase != Phase::Standing {
                        self.enter(Phase::Standing);
                    }
                    self.control = SpacelingControl::default();
                }
                HeavyAscent::OnPad | HeavyAscent::Escaped => {}
            }
            self.heavy_launch = Some(heavy);
            return true;
        }

        if !around.quiet_floor() {
            heavy.pause(world, &mut self.spaceling);
            if (around.raining() || around.bars_falling())
                && heavy.canopy_intact(world)
                && (heavy.on_complex(suit) || heavy.near_complex(self.feet))
                && !suit.needs_get_up()
            {
                let target_x = heavy.pad_x + CLOCK_FOUNDRY_X;
                let err = target_x - self.feet.x;
                let on_deck = suit
                    .support
                    .is_some_and(|s| s.collider.entity == HEAVY_GANTRY_DECK);
                let sheltered = heavy.canopy_covers(world, self.feet) && err.abs() <= 0.45;
                if sheltered {
                    self.control = SpacelingControl::default();
                    let next_phase = if around.raining() {
                        Phase::Sheltering
                    } else {
                        Phase::Standing
                    };
                    if self.phase != next_phase {
                        self.enter(next_phase);
                    }
                } else {
                    let walk = if on_deck {
                        -0.58
                    } else {
                        (err * 2.0).clamp(-0.55, 0.55)
                    };
                    let brake = !suit.grounded() && suit.motion.linear_velocity.y < -2.2;
                    let on_foundry = suit
                        .support
                        .is_some_and(|s| s.collider.entity == CLOCK_FOUNDRY);
                    let step_up = !on_foundry
                        && !on_deck
                        && (self.feet.x - target_x).abs() < 1.25
                        && self.feet.y < heavy.deck_y + 2.0 * CLOCK_FOUNDRY_HALF.y - 0.02;
                    self.control = SpacelingControl {
                        walk,
                        jump_held: brake || step_up,
                    };
                    if walk != 0.0 {
                        self.facing = walk.signum();
                    }
                    if self.phase != Phase::Walking {
                        self.enter(Phase::Walking);
                    }
                }
                self.place = Place::Floor(self.feet);
                self.heavy_launch = Some(heavy);
                return true;
            }
            self.heavy_launch = Some(heavy);
            return false;
        }

        let needs_deck_fly = heavy.launches_completed > 0
            && self.phase != Phase::Flying
            && self.spaceling.grip(world).is_none()
            && (heavy.paused
                || (heavy.foundry_driver.phase == FoundryPhase::HandedOffToCrew
                    && self.feet.x < heavy.pad_x - 3.95))
            && (heavy.on_complex(suit) || (!suit.grounded() && self.feet.y >= heavy.deck_y - 0.15))
            && heavy.pad.sled_locked(world)
            && heavy.foundry.anchored(world, heavy.trestles[0])
            && heavy.canopy_intact(world)
            && heavy.tank.as_ref().is_some_and(|t| {
                !heavy.pad.mounted(world, &heavy.booster, t)
                    && world.motion(t.body()).is_some_and(|m| {
                        m.position.y
                            >= heavy.deck_y + SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x
                                - 0.20
                            && m.position.x >= heavy.pad_x - 4.25
                    })
            })
            && (self.feet.x < heavy.pad_x - 2.50 || !suit.grounded());

        if heavy.paused
            || needs_deck_fly
            || (!heavy.on_complex(suit) && suit.grounded() && !suit.needs_get_up())
        {
            if !needs_deck_fly && heavy.on_complex(suit) && suit.grounded() && !suit.needs_get_up()
            {
                heavy.ore_ingots.retain(|p| world.contains_body(p.body));
                heavy.feedstock.retain(|p| world.contains_body(p.body));
                let canopy_intact = heavy.canopy_intact(world);
                heavy.foundry_driver.resume(
                    world,
                    heavy.pad_x,
                    heavy.deck_y,
                    heavy.trestles[0],
                    heavy.pad,
                    &heavy.foundry,
                    canopy_intact,
                    &heavy.booster,
                    heavy.tank.as_ref(),
                    heavy.starship_core,
                    &heavy.ore_ingots,
                    &heavy.feedstock,
                );
                if matches!(
                    heavy.foundry_driver.phase,
                    FoundryPhase::HandedOffToCrew | FoundryPhase::ReadyForBoard
                ) && let Some(view) = heavy.view()
                {
                    heavy.launcher = CrewLauncher::resume(view, &self.spaceling, world);
                }
                heavy.paused = false;
            } else {
                heavy.paused = true;
                self.spaceling.release_grip(world);
                heavy.tool = Fastening::default();
                heavy.foundry.reset_work();
                if needs_deck_fly && !suit.needs_get_up() && self.feet.x >= heavy.pad_x - 4.85 {
                    // Hop cleanly OVER both `0.50 m` HEAVY_FEEDSTOCK blocks
                    // (`-3.55`, `-2.90`) straight into the open pocket left of
                    // the salvaged HeavyTank (`revisit_spot`), never letting
                    // low-altitude `Flight` push a fuel block into the tank.
                    let spot = heavy.revisit_spot(world);
                    let gantry_top =
                        heavy.deck_y + SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x;
                    if suit.grounded() && self.spaceling.energy() < 0.70 {
                        if self.phase != Phase::Standing {
                            self.enter(Phase::Standing);
                        }
                        self.control = SpacelingControl::default();
                        self.place = Place::Floor(self.feet);
                        self.heavy_launch = Some(heavy);
                        return true;
                    }
                    let clear_height = self.feet.y >= gantry_top + 0.72;
                    let walk = if clear_height && self.feet.x < spot.x - 0.10 {
                        0.62
                    } else if !suit.grounded() && self.feet.x > spot.x + 0.08 {
                        -0.30
                    } else {
                        0.0
                    };
                    let jump_held = if suit.grounded() {
                        (self.age % 16) < 10
                    } else {
                        self.feet.y < gantry_top + 0.90 && self.feet.x < spot.x - 0.20
                    };
                    self.facing = 1.0;
                    if self.phase != Phase::Walking {
                        self.enter(Phase::Walking);
                    }
                    self.control = SpacelingControl { walk, jump_held };
                    self.place = Place::Floor(self.feet);
                    self.heavy_launch = Some(heavy);
                    return true;
                }
                // Step clear from beneath the overhead ClockCanopy into the
                // `[-4.85, -4.00]` sky bay before hopping over feedstock,
                // hopping cleanly over any staged alloy ingot ahead of us
                // (keeping forward `walk` active through the airborne hop!).
                if needs_deck_fly && !suit.needs_get_up() && self.feet.x < heavy.pad_x - 4.75 {
                    let on_foundry = suit
                        .support
                        .is_some_and(|s| s.collider.entity == CLOCK_FOUNDRY);
                    let on_ingot = heavy.ore_ingots.iter().any(|piece| {
                        suit.support
                            .is_some_and(|s| s.collider.entity == piece.body.entity)
                    });
                    let ingot_ahead = !on_ingot
                        && heavy.ore_ingots.iter().any(|piece| {
                            world.motion(piece.body).is_some_and(|m| {
                                m.position.x > self.feet.x + 0.12
                                    && m.position.x < self.feet.x + 0.85
                                    && self.feet.y < m.position.y + CLOCK_ORE_HALF.y + 0.12
                            })
                        });
                    let step_up = !on_foundry
                        && !on_ingot
                        && self.feet.x >= heavy.pad_x - 7.35
                        && self.feet.x < heavy.pad_x - 6.75
                        && self.feet.y < heavy.deck_y + 2.0 * CLOCK_FOUNDRY_HALF.y - 0.02;
                    let want_hop = step_up || ingot_ahead;
                    if suit.grounded() && want_hop && self.spaceling.energy() < 0.35 {
                        if self.phase != Phase::Standing {
                            self.enter(Phase::Standing);
                        }
                        self.control = SpacelingControl::default();
                        self.place = Place::Floor(self.feet);
                        self.heavy_launch = Some(heavy);
                        return true;
                    }
                    self.facing = 1.0;
                    if self.phase != Phase::Walking {
                        self.enter(Phase::Walking);
                    }
                    self.control = SpacelingControl {
                        walk: 0.48,
                        jump_held: if suit.grounded() {
                            want_hop && (self.age % 20) < 8
                        } else {
                            want_hop
                        },
                    };
                    self.place = Place::Floor(self.feet);
                    self.heavy_launch = Some(heavy);
                    return true;
                }
                if suit.grounded() && !suit.needs_get_up() {
                    let spot = heavy.revisit_spot(world);
                    if self.step_clear_of_trestle_sill(
                        suit,
                        heavy.pad_x,
                        heavy.deck_y - HEAVY_DECK_TOP,
                        spot.x,
                    ) {
                        self.heavy_launch = Some(heavy);
                        return true;
                    }
                    if self.spaceling.energy() >= 0.85 {
                        let destination = if self.reachable(world, spot) {
                            spot
                        } else {
                            let mid_x = (self.feet.x + spot.x) * 0.5;
                            let drain = self.layout.drain_half_width() + 1.2;
                            let mut safe_x = if mid_x.abs() < drain {
                                drain * (spot.x - self.feet.x).signum()
                            } else {
                                mid_x
                            };
                            let pad_min = heavy.pad_x - HEAVY_LEFT_OUTER - 0.8;
                            let pad_max = heavy.pad_x + HEAVY_RIGHT_OUTER + 0.8;
                            if safe_x > pad_min && safe_x < pad_max {
                                let right_clear = pad_max + 0.4;
                                let left_clear = pad_min - 0.4;
                                let min_bound =
                                    self.layout.bounds_min.x + self.layout.frame_width + 1.2;
                                let max_bound =
                                    self.layout.bounds_max.x - self.layout.frame_width - 1.2;
                                safe_x = if (self.feet.x - right_clear).abs()
                                    <= (self.feet.x - left_clear).abs()
                                    && right_clear <= max_bound
                                    && right_clear.abs() >= drain
                                {
                                    right_clear
                                } else if left_clear >= min_bound && left_clear.abs() >= drain {
                                    left_clear
                                } else {
                                    right_clear.clamp(min_bound, max_bound)
                                };
                            }
                            Vec2::new(safe_x, self.layout.floor_y)
                        };
                        self.fly(Place::Floor(destination));
                        self.heavy_launch = Some(heavy);
                        return true;
                    }
                }
                self.heavy_launch = Some(heavy);
                return false;
            }
        }

        heavy.ore_ingots.retain(|p| world.contains_body(p.body));
        heavy.feedstock.retain(|p| world.contains_body(p.body));

        // Intercept canonical CrewLauncher right after both 75 kg timber blocks
        // are pressed so the pilot returns to the Field Foundry to smelt and
        // mount the 45 kg StarshipCore before boarding!
        if heavy.foundry_driver.phase == FoundryPhase::HandedOffToCrew
            && heavy.starship_core.is_none()
            && let Some(tank) = &heavy.tank
            && heavy.pad.mounted(world, &heavy.booster, tank)
            && tank.remaining_capacity() <= 1e-4
        {
            self.spaceling.release_grip(world);
            heavy.tool = Fastening::default();
            heavy.foundry_driver.enter(FoundryPhase::FetchOreCore);
        }

        // Phase A/C: Field Foundry anchoring, ore feeding, induction smelting,
        // hardware airlift, and StarshipCore mounting.
        if !matches!(
            heavy.foundry_driver.phase,
            FoundryPhase::HandedOffToCrew | FoundryPhase::ReadyForBoard
        ) {
            let canopy_intact = heavy.canopy_intact(world);
            let step = heavy.foundry_driver.step(
                world,
                &self.spaceling,
                suit,
                self.facing,
                heavy.pad_x,
                heavy.deck_y,
                heavy.trestles[0],
                heavy.pad,
                &heavy.foundry,
                canopy_intact,
                heavy.tank.as_ref(),
                heavy.starship_core,
                &heavy.ore_ingots,
                &heavy.feedstock,
            );
            if heavy.foundry_driver.phase == FoundryPhase::Stopped {
                self.spaceling.release_grip(world);
                heavy.tool = Fastening::default();
                heavy.foundry.reset_work();
                self.pause_on_floor();
                self.heavy_launch = Some(heavy);
                return false;
            }
            if matches!(
                heavy.foundry_driver.phase,
                FoundryPhase::HandedOffToCrew | FoundryPhase::ReadyForBoard
            ) && let Some(view) = heavy.view()
            {
                heavy.launcher = CrewLauncher::resume(view, &self.spaceling, world);
            }
            if let Some(want) = step.want_facing {
                self.facing = want;
            }
            let sled_locked = heavy.pad.sled_locked(world);
            let mounted = heavy
                .tank
                .as_ref()
                .is_some_and(|t| heavy.pad.mounted(world, &heavy.booster, t));
            let core_mounted = heavy.starship_core.is_some()
                && heavy
                    .tank
                    .as_ref()
                    .is_some_and(|t| heavy.pad.payload_mounted(world, t));
            let grip_ok = |c: ColliderId| heavy.can_grip(sled_locked, mounted, core_mounted, c);
            self.spaceling.control_grip(
                world,
                &mut self.facing,
                step.control.walk,
                step.toggle_grip,
                grip_ok,
            );
            let phase = if step.control.walk == 0.0 {
                Phase::Standing
            } else {
                Phase::Walking
            };
            if self.phase != phase {
                self.enter(phase);
            }
            self.control = step.control;
            self.place = Place::Floor(self.feet);

            if step.anchor_tool {
                let holding = self.spaceling.grip(world).is_some();
                let anchored = heavy.foundry.step_anchor(
                    world,
                    heavy.trestles[0],
                    suit,
                    holding,
                    heavy.pad_x,
                    heavy.deck_y,
                    DT,
                );
                if anchored {
                    let next = if ClockFoundryDriver::needs_canopy(
                        heavy.canopy_intact(world),
                        heavy.tank.as_ref(),
                        heavy.starship_core,
                        &heavy.ore_ingots,
                    ) {
                        FoundryPhase::FetchOreCanopy
                    } else {
                        FoundryPhase::FetchOreTank
                    };
                    heavy.foundry_driver.enter(next);
                }
            } else if let Some(recipe) = step.smelt_recipe {
                if let Some((idx, ingot_id, pos, angle)) = heavy.foundry.step_smelt(
                    world,
                    heavy.trestles[0],
                    &mut self.spaceling,
                    suit,
                    &heavy.ore_ingots,
                    recipe,
                    heavy.pad_x,
                    heavy.deck_y,
                    DT,
                ) {
                    world.remove_entity(ingot_id);
                    if idx < heavy.ore_ingots.len() {
                        heavy.ore_ingots.remove(idx);
                    }
                    match recipe {
                        ClockFoundryRecipe::Canopy => {
                            if let Some(canopy) =
                                ClockCanopy::insert(world, heavy.foundry.hearth.body, pos, angle)
                            {
                                heavy.canopy = Some(canopy);
                                heavy.canopy_mounted = true;
                                heavy.foundry_driver.enter(FoundryPhase::FetchOreTank);
                            } else {
                                heavy.foundry_driver.enter(FoundryPhase::Stopped);
                            }
                        }
                        ClockFoundryRecipe::HeavyTank => {
                            heavy.tank = PropellantTank::insert_with_spec(
                                world,
                                HEAVY_TANK,
                                BodyMotion {
                                    position: pos,
                                    angle,
                                    linear_velocity: Vec2::ZERO,
                                    angular_velocity: 0.0,
                                },
                                TankSpec::HEAVY,
                                0.0,
                            );
                            heavy.foundry_driver.enter(FoundryPhase::AirliftTank);
                        }
                        ClockFoundryRecipe::StarshipCore => {
                            if let Some(core) = insert_starship_core(world, pos, angle) {
                                heavy.starship_core = Some(core);
                                heavy.pad.payload = Some(PayloadStage {
                                    body: core,
                                    clamp: JointId::new(CLOCK_STARSHIP_CORE, JointRole::PRIMARY),
                                });
                                heavy.foundry_driver.enter(FoundryPhase::AirliftCore);
                            } else {
                                heavy.foundry_driver.enter(FoundryPhase::Stopped);
                            }
                        }
                    }
                }
            } else {
                heavy.foundry.reset_work();
            }

            if step.pad_tool
                && let Some(tank) = &mut heavy.tank
            {
                let pad = heavy.pad;
                let _ = heavy.tool.work_heavy_launch(
                    pad,
                    &heavy.booster,
                    tank,
                    &heavy.feedstock,
                    &mut self.spaceling,
                    world,
                    self.facing,
                    true,
                    DT,
                );
                if heavy.pad.payload_mounted(world, tank) {
                    heavy.foundry_driver.enter(FoundryPhase::ReadyForBoard);
                    if let Some(view) = heavy.view() {
                        heavy.launcher = CrewLauncher::resume(view, &self.spaceling, world);
                    }
                }
            } else {
                heavy.tool = Fastening::default();
            }

            heavy.foundry_anchored = heavy.foundry.anchored(world, heavy.trestles[0]);
            heavy.canopy_mounted = heavy.canopy_intact(world);
            heavy.core_mounted = heavy.starship_core.is_some()
                && heavy
                    .tank
                    .as_ref()
                    .is_some_and(|t| heavy.pad.payload_mounted(world, t));
            heavy.harnessed = heavy
                .tank
                .as_ref()
                .is_some_and(|t| heavy.pad.harnessed(&self.spaceling, world, t));
            self.heavy_launch = Some(heavy);
            return true;
        }

        // Phase B/D: Canonical `CrewLauncher` handles sled roll/lock, clamping
        // the forged HeavyTank, pressing both 75 kg timber blocks, and (after
        // StarshipCore is bolted) boarding StarshipCore, latching the harness,
        // and firing the 14.4 kN Stage-1 booster.
        let Some(view) = heavy.view() else {
            heavy.foundry_driver.enter(FoundryPhase::FetchOreTank);
            self.heavy_launch = Some(heavy);
            return true;
        };
        let mut launcher = heavy.launcher;
        let action = launcher.decide(view, &self.spaceling, world, self.facing, DT);
        heavy.launcher = launcher;
        if heavy.launcher.stage() == CrewLaunchStage::Stopped {
            self.spaceling.release_grip(world);
            heavy.tool = Fastening::default();
            self.pause_on_floor();
            self.heavy_launch = Some(heavy);
            return false;
        }
        let sled_locked = heavy.pad.sled_locked(world);
        let mounted = heavy
            .tank
            .as_ref()
            .is_some_and(|t| heavy.pad.mounted(world, &heavy.booster, t));
        let core_mounted = heavy.starship_core.is_some()
            && heavy
                .tank
                .as_ref()
                .is_some_and(|t| heavy.pad.payload_mounted(world, t));
        let grip_ok = |c: ColliderId| heavy.can_grip(sled_locked, mounted, core_mounted, c);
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
        if let Some(tank) = &mut heavy.tank
            && let Some(consumed) = heavy.tool.work_heavy_launch(
                pad,
                &heavy.booster,
                tank,
                &heavy.feedstock,
                &mut self.spaceling,
                world,
                self.facing,
                tool_held,
                DT,
            )
        {
            heavy.feedstock.retain(|p| p.body.entity != consumed);
        }
        heavy.harnessed = heavy
            .tank
            .as_ref()
            .is_some_and(|t| heavy.pad.harnessed(&self.spaceling, world, t));
        self.heavy_launch = Some(heavy);
        true
    }
}

impl crate::ClockState {
    /// Whether this Clock run was started in the opt-in `clock-crewed-launch`
    /// Field Foundry + crewed starship escape scene.
    pub fn is_crewed_launch_preview(&self) -> bool {
        self.stranded.crewed_launch_preview
    }

    /// Admit a stranded spaceling onto an elevated `2.20 m` Field Foundry &
    /// heavy launch trestle on the Clock floor so it anchors the Field Foundry,
    /// smelts a `45 kg` heavy propellant tank from a `75 kg` alloy ingot,
    /// rolls the `135 kg` heavy booster over the blast shaft, clamps and fuels
    /// the tank with two `75 kg` timber blocks, smelts and mounts a `45 kg`
    /// `StarshipCore` (`PayloadStage`), boards & harnesses atop the core, fires
    /// the `14.4 kN` Stage-1 booster, separates at burnout, and rockets out the
    /// top of the Clock in its forged starship.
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
            .ensure_resident(crate::arena::Owner::Stranded, layout);
        let fitted = self.arena.floor_layout(layout);
        self.arena
            .bind_floor(self.active_event.as_ref(), self.floor.geometry(fitted));
        let world = self
            .arena
            .held_mut(crate::arena::Owner::Stranded)
            .expect("Stranded claim keeps a world");
        let Some(pad_x) = choose_heavy_pad_x(layout, &self.grove, world, &[]) else {
            if self.stranded.monument.is_none() {
                self.arena.release(crate::arena::Owner::Stranded);
            }
            return false;
        };
        let pilot_entity = PhysicsId::new(canonical::STRANDED.start);
        let Some(heavy) = HeavyPadLaunch::insert(world, layout, pad_x, pilot_entity) else {
            if self.stranded.monument.is_none() {
                self.arena.release(crate::arena::Owner::Stranded);
            }
            return false;
        };
        let feet = Vec2::new(
            pad_x + HEAVY_START_OFFSET_X,
            heavy.deck_y + 2.0 * CLOCK_FOUNDRY_HALF.y,
        );
        let position = feet + Vec2::Y * spec(1.0).half_height();
        let strand = Strand {
            slot: 0,
            motion: BodyMotion {
                position,
                angle: 0.0,
                linear_velocity: Vec2::ZERO,
                angular_velocity: 0.0,
            },
            facing: 1.0,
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
