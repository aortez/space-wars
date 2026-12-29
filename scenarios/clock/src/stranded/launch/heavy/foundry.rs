//! Physically honest Field Foundry & autonomous alloy fabrication controller
//! for Clock's Act II crewed heavy launch complex.
//!
//! Shares exact physical parameters and constraints with Spacewars'
//! `FieldFoundry`:
//! - The `1.70 m x 0.20 m` crucible hearth must be structurally bolted
//!   (`1.0 s`, `HULL` connection) onto `HEAVY_LEFT_TRESTLE` while the trestle
//!   remains anchored to `ARENA_FLOOR`; breaking either anchor halts smelting
//!   without spending suit energy or ore.
//! - Smelting consumes a steady `75.0 kg` alloy ingot staged on the hearth
//!   (`output_mass = 45.0 kg <= 75.0 kg` input, remainder slag), drains real
//!   suit energy (`0.45 / s` over `1.5 s` -> `-30%` net grounded energy), and
//!   verifies the casting bed above the hearth via `current_cuboid_is_clear`.
//! - Casts both the dry `45.0 kg` `TankSpec::HEAVY` propellant tank and the
//!   square-symmetric `45.0 kg` `StarshipCore` (`PayloadStage`), airlifting
//!   each onto the cantilevered gantry deck with canonical `Carry::over_ledge`
//!   and mounting the core atop the fueled tank via canonical
//!   `Fastening::work_heavy_launch` (`Job::PayloadClamp`).

use super::*;
use engine_material::{Beam, Connection, HULL};
use engine_rapier::{
    navigation::NavigationGoal,
    spaceling::{
        SpacelingAssembly, SpacelingControl, SpacelingSnapshot,
        jetpack::Carry,
        joinery::{HeavyLaunchPad, heavy_launch::SLED_DECK_HEIGHT},
    },
    thruster::{PropellantTank, TankSpec, Thruster, ThrusterSpec},
    tree::{DRAG, LooseWood},
    world::{
        BodyId, BodyKind, BodySpec, ColliderId, ColliderMassProperties, ColliderRole, ColliderSpec,
        CollisionGroups, ConnectionSpec, JointId, JointRole, PhysicsId, PhysicsWorld,
    },
};
use std::f32::consts::FRAC_PI_2;

pub(crate) const CLOCK_FOUNDRY: PhysicsId =
    PhysicsId::new(canonical::STRANDED_HEAVY_LAUNCH.start + 10);
pub(crate) const CLOCK_ORE_INGOTS: [PhysicsId; 3] = [
    PhysicsId::new(canonical::STRANDED_HEAVY_LAUNCH.start + 11),
    PhysicsId::new(canonical::STRANDED_HEAVY_LAUNCH.start + 12),
    PhysicsId::new(canonical::STRANDED_HEAVY_LAUNCH.start + 15),
];
pub(crate) const CLOCK_STARSHIP_CORE: PhysicsId =
    PhysicsId::new(canonical::STRANDED_HEAVY_LAUNCH.start + 13);
pub(crate) const CLOCK_FOUNDRY_CANOPY: PhysicsId =
    PhysicsId::new(canonical::STRANDED_HEAVY_LAUNCH.start + 14);

/// Center X of the Field Foundry hearth relative to `pad_x`.
/// Leaves a `0.86 m` clear sky bay (`[-5.20, -4.34]`) between the hearth and
/// the cantilevered gantry deck overhang so the pilot can smelt safely clear
/// of both the casting bed and the overhang.
pub(crate) const CLOCK_FOUNDRY_X: f32 = -6.05;
pub(crate) const CLOCK_FOUNDRY_HALF: Vec2 = Vec2::new(0.85, 0.10);
pub(crate) const CLOCK_ORE_HALF: Vec2 = Vec2::splat(0.25);
pub(crate) const CLOCK_ORE_XS: [f32; 3] = [-7.30, -7.95, -8.60];

/// Overhead alloy blast canopy (`2.20 m x 0.22 m`, `72.0 kg`), bolted `4.65 m`
/// above `ClockFoundry` (matching Spacewars `FoundryCanopy` dimensions & mass
/// with extra vertical clearance above Clock's tall `1.48 m` gantry airlift arc).
pub(crate) const CANOPY_HALF: Vec2 = Vec2::new(1.10, 0.11);
pub(crate) const CANOPY_MASS: f32 = 0.072;
pub(crate) const CANOPY_ELEVATION: f32 = 4.65;

/// Forged upper-stage starship core capsule (`0.44 m x 0.44 m`, `45.0 kg`),
/// identical in size, mass, and 4-way flat-face clamp symmetry to Spacewars
/// Planetary Start.
pub(crate) const STARSHIP_CORE_HALF: Vec2 = Vec2::splat(0.22);
pub(crate) const STARSHIP_CORE_MASS: f32 = 0.045;

pub(crate) const FOUNDRY_ANCHOR_SECONDS: f32 = 1.0;
pub(crate) const FOUNDRY_SMELT_SECONDS: f32 = 1.5;
pub(crate) const FOUNDRY_INDUCTION_DRAIN_PER_SEC: f32 = 0.45;
pub(crate) const FOUNDRY_MIN_SUIT_ENERGY: f32 = 0.15;
pub(crate) const FOUNDRY_HOPPER_RANGE: f32 = 1.15;
pub(crate) const FOUNDRY_REACH_RANGE: f32 = 2.15;

const STAGE_TICKS_LIMIT: u32 = 30 * FIXED_HZ;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClockFoundryRecipe {
    Canopy,
    HeavyTank,
    StarshipCore,
}

impl ClockFoundryRecipe {
    pub(crate) const fn output_mass(self) -> f32 {
        match self {
            Self::Canopy => CANOPY_MASS,
            Self::HeavyTank => TankSpec::HEAVY.dry_mass,
            Self::StarshipCore => STARSHIP_CORE_MASS,
        }
    }
}

/// Forged `72.0 kg` solid alloy blast canopy structurally bolted `3.90 m`
/// above `ClockFoundry`, physically deflecting Falling bars and shielding the
/// hearth during Rain while leaving `3.79 m` headroom for `Carry::over_ledge`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ClockCanopy {
    pub(crate) body: LooseWood,
    pub(crate) joint: JointId,
}

impl ClockCanopy {
    pub(crate) fn insert(
        world: &mut PhysicsWorld,
        hearth_body: BodyId,
        position: Vec2,
        angle: f32,
    ) -> Option<Self> {
        let joint = JointId::new(CLOCK_FOUNDRY_CANOPY, JointRole::PRIMARY);
        let _ = world.remove_connection(joint);
        world.remove_entity(CLOCK_FOUNDRY_CANOPY);

        let body = body_of(CLOCK_FOUNDRY_CANOPY);
        let collider_id = ColliderId::new(CLOCK_FOUNDRY_CANOPY, ColliderRole::PRIMARY, 0);
        let mut collider = ColliderSpec::cuboid(collider_id, CANOPY_HALF.x, CANOPY_HALF.y);
        let hx = CANOPY_HALF.x;
        let hy = CANOPY_HALF.y;
        collider.mass_properties = Some(ColliderMassProperties {
            center: Vec2::ZERO,
            mass: CANOPY_MASS,
            inertia: CANOPY_MASS * (hx * hx + hy * hy) / 3.0,
        });
        collider.friction = 0.65;
        collider.restitution = 0.0;
        let spec = BodySpec {
            position,
            angle,
            linear_damping: DRAG,
            angular_damping: DRAG,
            ccd_enabled: true,
            additional_solver_iterations: 12,
            ..Default::default()
        };
        if !world.insert_body(body, spec, &[collider]) {
            return None;
        }
        let hearth_pose = world.motion(hearth_body)?;
        if world
            .insert_connection(
                joint,
                ConnectionSpec {
                    root_body: hearth_body,
                    body,
                    root: hearth_pose.position + Vec2::Y * CLOCK_FOUNDRY_HALF.y,
                    axis: Vec2::Y,
                    connection: Connection::new(HULL, Beam::new(1.20, 1.20, 0.45))
                        .expect("valid Clock foundry canopy stanchion beam"),
                    bends: false,
                },
            )
            .is_err()
        {
            world.remove_entity(CLOCK_FOUNDRY_CANOPY);
            return None;
        }
        Some(Self {
            body: LooseWood {
                body,
                half: CANOPY_HALF,
                rounded: false,
            },
            joint,
        })
    }

    pub(crate) fn anchored(&self, world: &PhysicsWorld, foundry_anchored: bool) -> bool {
        foundry_anchored
            && world.contains_body(self.body.body)
            && world
                .connection(self.joint)
                .is_some_and(|c| c.failure.is_none() && c.body == self.body.body)
            && world
                .motion(self.body.body)
                .is_some_and(|m| m.angle.abs() < 0.20)
    }

    /// True while `feet` stand safely inside this anchored blast canopy's eaves.
    pub(crate) fn covers(&self, world: &PhysicsWorld, foundry_anchored: bool, feet: Vec2) -> bool {
        if !self.anchored(world, foundry_anchored) {
            return false;
        }
        let Some(pose) = world.motion(self.body.body) else {
            return false;
        };
        let roof_bottom = pose.position.y - CANOPY_HALF.y;
        (feet.x - pose.position.x).abs() <= CANOPY_HALF.x - 0.18
            && feet.y < roof_bottom - 0.50
            && feet.y >= pose.position.y - CANOPY_ELEVATION - 1.20
    }
}

pub(crate) struct ClockFoundry {
    pub(crate) hearth: LooseWood,
    pub(crate) pin: JointId,
    pub(crate) ever_anchored: bool,
    pub(crate) anchoring_elapsed: f32,
    pub(crate) smelt_elapsed: f32,
    pub(crate) smelt_ingot: Option<PhysicsId>,
    pub(crate) smelt_recipe: Option<ClockFoundryRecipe>,
    pub(crate) hand: Option<Vec2>,
    pub(crate) casts_completed: u8,
    pub(crate) cast_flash_ticks: u8,
}

impl ClockFoundry {
    pub(crate) fn insert(world: &mut PhysicsWorld, pad_x: f32, deck_y: f32) -> Option<Self> {
        let hearth = insert_timber(
            world,
            CLOCK_FOUNDRY,
            CLOCK_FOUNDRY_HALF,
            Vec2::new(pad_x + CLOCK_FOUNDRY_X, deck_y + CLOCK_FOUNDRY_HALF.y),
            0.0,
            12,
        )?;
        world.set_damping(hearth.body, DRAG, DRAG);
        Some(Self::from_existing(
            hearth,
            JointId::new(CLOCK_FOUNDRY, JointRole::PRIMARY),
            false,
        ))
    }

    pub(crate) fn from_existing(hearth: LooseWood, pin: JointId, anchored: bool) -> Self {
        Self {
            hearth,
            pin,
            ever_anchored: anchored,
            anchoring_elapsed: 0.0,
            smelt_elapsed: 0.0,
            smelt_ingot: None,
            smelt_recipe: None,
            hand: None,
            casts_completed: 0,
            cast_flash_ticks: 0,
        }
    }

    pub(crate) fn tick_flash(&mut self) {
        self.cast_flash_ticks = self.cast_flash_ticks.saturating_sub(1);
    }

    pub(crate) fn reset_work(&mut self) {
        self.anchoring_elapsed = 0.0;
        self.smelt_elapsed = 0.0;
        self.smelt_ingot = None;
        self.smelt_recipe = None;
        self.hand = None;
    }

    pub(crate) fn progress(&self) -> f32 {
        if self.anchoring_elapsed > 0.0 {
            (self.anchoring_elapsed / FOUNDRY_ANCHOR_SECONDS).clamp(0.0, 1.0)
        } else if self.smelt_elapsed > 0.0 {
            (self.smelt_elapsed / FOUNDRY_SMELT_SECONDS).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    pub(crate) fn smelting(&self) -> bool {
        self.smelt_elapsed > 0.0
    }

    pub(crate) fn trestle_rooted(world: &PhysicsWorld, left_trestle: BodyId) -> bool {
        let mut current = left_trestle;
        for _ in 0..8 {
            if world.body_kind(current) != Some(BodyKind::Dynamic) {
                return true;
            }
            let next = world
                .joints_on(current)
                .filter_map(|id| world.connection(id))
                .find(|c| c.failure.is_none() && c.body == current)
                .map(|c| c.root_body);
            let Some(parent) = next else {
                return false;
            };
            if parent == current {
                return false;
            }
            current = parent;
        }
        false
    }

    pub(crate) fn anchored(&self, world: &PhysicsWorld, left_trestle: BodyId) -> bool {
        Self::trestle_rooted(world, left_trestle)
            && world.connection(self.pin).is_some_and(|c| {
                c.failure.is_none() && c.root_body == left_trestle && c.body == self.hearth.body
            })
    }

    pub(crate) fn pin_broken(&self, world: &PhysicsWorld, left_trestle: BodyId) -> bool {
        !Self::trestle_rooted(world, left_trestle)
            || (self.ever_anchored && !self.anchored(world, left_trestle))
    }

    pub(crate) fn casting_geometry(
        recipe: ClockFoundryRecipe,
        pad_x: f32,
        deck_y: f32,
    ) -> (Vec2, f32, Vec2) {
        let hearth_top = deck_y + 2.0 * CLOCK_FOUNDRY_HALF.y;
        match recipe {
            ClockFoundryRecipe::Canopy => (
                Vec2::new(pad_x + CLOCK_FOUNDRY_X, hearth_top + CANOPY_ELEVATION),
                0.0,
                CANOPY_HALF,
            ),
            ClockFoundryRecipe::HeavyTank => (
                Vec2::new(
                    pad_x + CLOCK_FOUNDRY_X,
                    hearth_top + TankSpec::HEAVY.half.x + 0.015,
                ),
                FRAC_PI_2,
                TankSpec::HEAVY.half,
            ),
            ClockFoundryRecipe::StarshipCore => (
                Vec2::new(
                    pad_x + CLOCK_FOUNDRY_X,
                    hearth_top + STARSHIP_CORE_HALF.y + 0.015,
                ),
                0.0,
                STARSHIP_CORE_HALF,
            ),
        }
    }

    pub(crate) fn casting_bed_clear(
        world: &PhysicsWorld,
        recipe: ClockFoundryRecipe,
        ingot: Option<PhysicsId>,
        pad_x: f32,
        deck_y: f32,
    ) -> bool {
        let (pos, angle, half) = Self::casting_geometry(recipe, pad_x, deck_y);
        let shrink = Vec2::new((half.x - 0.012).max(0.05), (half.y - 0.012).max(0.05));
        if let Some(id) = ingot {
            world.current_cuboid_is_clear(
                pos,
                angle,
                shrink,
                CollisionGroups::ALL,
                &[CLOCK_FOUNDRY, id],
            )
        } else {
            world.current_cuboid_is_clear(
                pos,
                angle,
                shrink,
                CollisionGroups::ALL,
                &[CLOCK_FOUNDRY],
            )
        }
    }

    pub(crate) fn hopper_ingot(
        &self,
        world: &PhysicsWorld,
        ore_ingots: &[LooseWood],
        min_mass: f32,
    ) -> Option<(usize, PhysicsId, Vec2)> {
        let hearth_pose = world.motion(self.hearth.body)?;
        let crucible = hearth_pose.position + Vec2::Y * (CLOCK_FOUNDRY_HALF.y + 0.22);
        let mut best: Option<(usize, PhysicsId, f32, Vec2)> = None;
        for (index, piece) in ore_ingots.iter().enumerate() {
            let entity = piece.body.entity;
            if world.body_kind(piece.body) != Some(BodyKind::Dynamic)
                || world.joints_on(piece.body).next().is_some()
            {
                continue;
            }
            let Some(pose) = world.motion(piece.body) else {
                continue;
            };
            let Some(mass) = world.body_mass(piece.body) else {
                continue;
            };
            if !mass.is_finite() || mass + 1e-5 < min_mass {
                continue;
            }
            if (pose.linear_velocity - hearth_pose.linear_velocity).length() > 0.22
                || (pose.angular_velocity - hearth_pose.angular_velocity).abs() > 0.65
            {
                continue;
            }
            let dist = pose.position.distance_to(crucible);
            if dist > FOUNDRY_HOPPER_RANGE {
                continue;
            }
            if best.is_none_or(|(_, best_id, best_dist, _)| {
                dist < best_dist - 1e-5 || ((dist - best_dist).abs() <= 1e-5 && entity < best_id)
            }) {
                best = Some((index, entity, dist, pose.position));
            }
        }
        best.map(|(i, id, _, pos)| (i, id, pos))
    }

    pub(crate) fn step_anchor(
        &mut self,
        world: &mut PhysicsWorld,
        left_trestle: BodyId,
        suit: SpacelingSnapshot,
        holding: bool,
        pad_x: f32,
        deck_y: f32,
        dt: f32,
    ) -> bool {
        if self.anchored(world, left_trestle) {
            self.reset_work();
            return true;
        }
        if !Self::trestle_rooted(world, left_trestle)
            || !suit.grounded()
            || suit.needs_get_up()
            || suit.relative_speed.abs() > 0.20
            || holding
        {
            self.reset_work();
            return false;
        }
        let Some(hearth_pose) = world.motion(self.hearth.body) else {
            self.reset_work();
            return false;
        };
        if libm::cosf(hearth_pose.angle) < 0.985 {
            self.reset_work();
            return false;
        }
        let on_hearth = suit
            .support
            .is_some_and(|s| s.collider.entity == CLOCK_FOUNDRY);
        if !on_hearth && suit.motion.position.distance_to(hearth_pose.position) > 1.45 {
            self.reset_work();
            return false;
        }
        self.smelt_elapsed = 0.0;
        self.smelt_ingot = None;
        self.smelt_recipe = None;
        self.anchoring_elapsed += dt;
        self.hand = Some(suit.motion.position - Vec2::Y * 0.35);
        if self.anchoring_elapsed >= FOUNDRY_ANCHOR_SECONDS {
            if world
                .connection(self.pin)
                .is_some_and(|c| c.failure.is_some())
            {
                world.remove_connection(self.pin);
            }
            let root = Vec2::new(pad_x + CLOCK_FOUNDRY_X, deck_y);
            if world
                .insert_connection(
                    self.pin,
                    ConnectionSpec {
                        root_body: left_trestle,
                        body: self.hearth.body,
                        root,
                        axis: Vec2::Y,
                        connection: Connection::new(
                            HULL,
                            Beam::new(0.45, 0.45, 2.0 * CLOCK_FOUNDRY_HALF.y),
                        )
                        .expect("valid Clock foundry anchor beam"),
                        bends: false,
                    },
                )
                .is_ok()
            {
                self.ever_anchored = true;
            }
            self.reset_work();
            return self.anchored(world, left_trestle);
        }
        false
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step_smelt(
        &mut self,
        world: &mut PhysicsWorld,
        left_trestle: BodyId,
        pilot: &mut SpacelingAssembly,
        suit: SpacelingSnapshot,
        ore_ingots: &[LooseWood],
        recipe: ClockFoundryRecipe,
        pad_x: f32,
        deck_y: f32,
        dt: f32,
    ) -> Option<(usize, PhysicsId, Vec2, f32)> {
        if !self.anchored(world, left_trestle)
            || !suit.grounded()
            || suit.needs_get_up()
            || suit.relative_speed.abs() > 0.20
            || pilot.grip(world).is_some()
            || pilot.energy() < FOUNDRY_MIN_SUIT_ENERGY
        {
            self.reset_work();
            return None;
        }
        let Some(hearth_pose) = world.motion(self.hearth.body) else {
            self.reset_work();
            return None;
        };
        if suit.motion.position.distance_to(hearth_pose.position) > FOUNDRY_REACH_RANGE {
            self.reset_work();
            return None;
        }
        let Some((ingot_index, ingot_id, _)) =
            self.hopper_ingot(world, ore_ingots, recipe.output_mass())
        else {
            self.reset_work();
            return None;
        };
        if !Self::casting_bed_clear(world, recipe, Some(ingot_id), pad_x, deck_y) {
            self.reset_work();
            return None;
        }
        if self.smelt_ingot != Some(ingot_id) || self.smelt_recipe != Some(recipe) {
            self.smelt_ingot = Some(ingot_id);
            self.smelt_recipe = Some(recipe);
            self.smelt_elapsed = 0.0;
        }
        self.smelt_elapsed += dt;
        let next_energy = (pilot.energy() - FOUNDRY_INDUCTION_DRAIN_PER_SEC * dt).max(0.0);
        let _ = pilot.equip_jetpack(next_energy);
        self.hand = Some(hearth_pose.position + Vec2::Y * (CLOCK_FOUNDRY_HALF.y + 0.24));
        if self.smelt_elapsed >= FOUNDRY_SMELT_SECONDS {
            let (pos, angle, _) = Self::casting_geometry(recipe, pad_x, deck_y);
            self.reset_work();
            self.casts_completed = self.casts_completed.saturating_add(1);
            self.cast_flash_ticks = 30;
            return Some((ingot_index, ingot_id, pos, angle));
        }
        None
    }
}

pub(crate) fn insert_starship_core(
    world: &mut PhysicsWorld,
    position: Vec2,
    angle: f32,
) -> Option<LooseWood> {
    let body = body_of(CLOCK_STARSHIP_CORE);
    let collider_id = ColliderId::new(CLOCK_STARSHIP_CORE, ColliderRole::PRIMARY, 0);
    let mut collider =
        ColliderSpec::cuboid(collider_id, STARSHIP_CORE_HALF.x, STARSHIP_CORE_HALF.y);
    let hx = STARSHIP_CORE_HALF.x;
    let hy = STARSHIP_CORE_HALF.y;
    collider.mass_properties = Some(ColliderMassProperties {
        center: Vec2::ZERO,
        mass: STARSHIP_CORE_MASS,
        inertia: STARSHIP_CORE_MASS * (hx * hx + hy * hy) / 3.0,
    });
    collider.friction = 0.7;
    collider.restitution = 0.0;
    let spec = BodySpec {
        position,
        angle,
        linear_damping: DRAG,
        angular_damping: DRAG,
        ccd_enabled: true,
        additional_solver_iterations: 12,
        ..Default::default()
    };
    world
        .insert_body(body, spec, &[collider])
        .then_some(LooseWood {
            body,
            half: STARSHIP_CORE_HALF,
            rounded: false,
        })
}

fn solid(wood: LooseWood) -> ColliderId {
    ColliderId::new(wood.body.entity, ColliderRole::PRIMARY, 0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FoundryPhase {
    AnchorFoundry,
    FetchOreCanopy,
    SmeltCanopy,
    FetchOreTank,
    SmeltTank,
    AirliftTank,
    HandedOffToCrew,
    FetchOreCore,
    SmeltCore,
    AirliftCore,
    MountCore,
    ReadyForBoard,
    Stopped,
}

#[derive(Clone, Copy, Debug)]
struct CarryHop {
    carry: Carry,
    target_x: f32,
    base_y: f32,
    lip_x: f32,
    lip_boost: f32,
    cleared: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FoundryStep {
    pub(crate) control: SpacelingControl,
    pub(crate) toggle_grip: bool,
    pub(crate) want_facing: Option<f32>,
    pub(crate) anchor_tool: bool,
    pub(crate) smelt_recipe: Option<ClockFoundryRecipe>,
    pub(crate) pad_tool: bool,
}

pub(crate) struct ClockFoundryDriver {
    pub(crate) phase: FoundryPhase,
    stage_ticks: u32,
    prev_jump: bool,
    grip_cooldown: u8,
    carry: Option<CarryHop>,
}

impl Default for ClockFoundryDriver {
    fn default() -> Self {
        Self {
            phase: FoundryPhase::AnchorFoundry,
            stage_ticks: 0,
            prev_jump: false,
            grip_cooldown: 0,
            carry: None,
        }
    }
}

impl ClockFoundryDriver {
    pub(crate) fn enter(&mut self, next: FoundryPhase) {
        self.phase = next;
        self.stage_ticks = 0;
        self.prev_jump = false;
        self.carry = None;
    }

    pub(crate) fn reset_transient(&mut self) {
        self.prev_jump = false;
        self.carry = None;
    }

    fn jump_if(&mut self, want: bool, grounded: bool) -> bool {
        let out = want && !(grounded && self.prev_jump);
        self.prev_jump = out;
        out
    }

    /// Walk leftward off the cantilevered gantry deck down to the foundry
    /// apron, hopping cleanly over any live `0.50 m` timber fuel blocks still
    /// resting on `gantry_deck`.
    fn step_left_off_gantry(
        &mut self,
        world: &PhysicsWorld,
        origin: Vec2,
        feedstock: &[LooseWood],
        tank: Option<&PropellantTank>,
        here: Vec2,
        vy: f32,
        half_h: f32,
        gantry_top: f32,
        grounded: bool,
    ) -> FoundryStep {
        let block_ahead = feedstock.iter().any(|piece| {
            world.motion(piece.body).is_some_and(|m| {
                let loc = m.position - origin;
                loc.y >= gantry_top - 0.10
                    && here.x > loc.x - 0.35
                    && here.x < loc.x + 0.72
                    && here.y < loc.y + 0.45 + half_h
            })
        });
        let tank_ahead = tank.is_some_and(|t| {
            world.motion(t.body()).is_some_and(|m| {
                let loc = m.position - origin;
                loc.y >= gantry_top - 0.10
                    && here.x > loc.x - 0.35
                    && here.x < loc.x + 0.88
                    && here.y < loc.y + 0.56 + half_h
            })
        });
        let brake = !grounded && here.x < -4.35 && vy < -2.2;
        FoundryStep {
            control: SpacelingControl {
                walk: -0.58,
                jump_held: self.jump_if(block_ahead || tank_ahead || brake, grounded),
            },
            ..Default::default()
        }
    }

    pub(crate) fn needs_canopy(
        canopy_intact: bool,
        tank: Option<&PropellantTank>,
        starship_core: Option<LooseWood>,
        ore_ingots: &[LooseWood],
    ) -> bool {
        let flight_ingots = usize::from(tank.is_none()) + usize::from(starship_core.is_none());
        !canopy_intact && ore_ingots.len() > flight_ingots
    }

    /// Inspect live pad/foundry state and resume cleanly after any Clock event
    /// interruption without losing cast hardware, mounted tank, or fuel.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn resume(
        &mut self,
        world: &PhysicsWorld,
        pad_x: f32,
        deck_y: f32,
        left_trestle: BodyId,
        pad: HeavyLaunchPad,
        foundry: &ClockFoundry,
        canopy_intact: bool,
        booster: &Thruster,
        tank: Option<&PropellantTank>,
        starship_core: Option<LooseWood>,
        ore_ingots: &[LooseWood],
        feedstock: &[LooseWood],
    ) {
        self.reset_transient();
        let gantry_top = SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x - 0.002;
        if !pad.pad_intact(world) || foundry.pin_broken(world, left_trestle) {
            self.enter(FoundryPhase::Stopped);
            return;
        }
        if !foundry.anchored(world, left_trestle) {
            self.enter(FoundryPhase::AnchorFoundry);
            return;
        }
        if Self::needs_canopy(canopy_intact, tank, starship_core, ore_ingots) {
            if foundry
                .hopper_ingot(world, ore_ingots, ClockFoundryRecipe::Canopy.output_mass())
                .is_some()
            {
                self.enter(FoundryPhase::SmeltCanopy);
            } else {
                self.enter(FoundryPhase::FetchOreCanopy);
            }
            return;
        }
        let Some(tank) = tank else {
            if foundry
                .hopper_ingot(
                    world,
                    ore_ingots,
                    ClockFoundryRecipe::HeavyTank.output_mass(),
                )
                .is_some()
            {
                self.enter(FoundryPhase::SmeltTank);
            } else {
                self.enter(FoundryPhase::FetchOreTank);
            }
            return;
        };
        let mounted = pad.mounted(world, booster, tank);
        let tank_on_gantry = world.motion(tank.body()).is_some_and(|m| {
            let loc = m.position - Vec2::new(pad_x, deck_y);
            loc.x >= -4.25 && loc.x <= -0.50 && loc.y >= gantry_top - 0.15
        });
        if !mounted && !tank_on_gantry {
            self.enter(FoundryPhase::AirliftTank);
            return;
        }
        let has_fuel_work = tank.remaining_capacity() > 1e-4
            && feedstock.iter().any(|p| {
                world.body_kind(p.body) == Some(BodyKind::Dynamic)
                    && world.joints_on(p.body).next().is_none()
            });
        if !mounted || has_fuel_work {
            self.enter(FoundryPhase::HandedOffToCrew);
            return;
        }
        let Some(core) = starship_core else {
            if foundry
                .hopper_ingot(
                    world,
                    ore_ingots,
                    ClockFoundryRecipe::StarshipCore.output_mass(),
                )
                .is_some()
            {
                self.enter(FoundryPhase::SmeltCore);
            } else {
                self.enter(FoundryPhase::FetchOreCore);
            }
            return;
        };
        if !pad.payload_mounted(world, tank) {
            let core_below_gantry = world.motion(core.body).is_some_and(|m| {
                let loc = m.position - Vec2::new(pad_x, deck_y);
                loc.x < -4.25 && loc.y < gantry_top - 0.15
            });
            if core_below_gantry {
                self.enter(FoundryPhase::AirliftCore);
            } else {
                self.enter(FoundryPhase::MountCore);
            }
            return;
        }
        self.enter(FoundryPhase::ReadyForBoard);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step(
        &mut self,
        world: &PhysicsWorld,
        pilot: &SpacelingAssembly,
        suit: SpacelingSnapshot,
        facing: f32,
        pad_x: f32,
        deck_y: f32,
        left_trestle: BodyId,
        pad: HeavyLaunchPad,
        foundry: &ClockFoundry,
        canopy_intact: bool,
        tank: Option<&PropellantTank>,
        starship_core: Option<LooseWood>,
        ore_ingots: &[LooseWood],
        feedstock: &[LooseWood],
    ) -> FoundryStep {
        let origin = Vec2::new(pad_x, deck_y);
        let here = suit.motion.position - origin;
        let vy = suit.motion.linear_velocity.y;
        let half_h = pilot.spec().half_height();
        let energy = pilot.energy();
        let holding = pilot.grip(world);
        let gantry_top = SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x - 0.002;
        let hearth_top = 2.0 * CLOCK_FOUNDRY_HALF.y;
        let on_foundry = suit
            .support
            .is_some_and(|s| s.collider.entity == CLOCK_FOUNDRY);
        let on_deck = suit
            .support
            .is_some_and(|s| s.collider == solid(pad.gantry_deck));

        self.stage_ticks = self.stage_ticks.saturating_add(1);
        self.grip_cooldown = self.grip_cooldown.saturating_sub(1);

        if !pad.pad_intact(world) || foundry.pin_broken(world, left_trestle) {
            self.enter(FoundryPhase::Stopped);
            return FoundryStep::default();
        }
        if suit.needs_get_up() {
            return FoundryStep {
                control: SpacelingControl {
                    walk: 0.0,
                    jump_held: self.stage_ticks % 18 < 6,
                },
                toggle_grip: holding.is_some(),
                ..Default::default()
            };
        }
        if self.stage_ticks > STAGE_TICKS_LIMIT {
            self.enter(FoundryPhase::Stopped);
            return FoundryStep::default();
        }

        match self.phase {
            FoundryPhase::AnchorFoundry => {
                if foundry.anchored(world, left_trestle) {
                    let next = if Self::needs_canopy(canopy_intact, tank, starship_core, ore_ingots)
                    {
                        FoundryPhase::FetchOreCanopy
                    } else {
                        FoundryPhase::FetchOreTank
                    };
                    self.enter(next);
                    return FoundryStep::default();
                }
                if holding.is_some() {
                    return self.release_grip();
                }
                if on_deck || (here.x > -4.45 && here.y > 0.55) {
                    return self.step_left_off_gantry(
                        world,
                        origin,
                        feedstock,
                        tank,
                        here,
                        vy,
                        half_h,
                        gantry_top,
                        suit.grounded(),
                    );
                }
                let err = CLOCK_FOUNDRY_X - here.x;
                if !on_foundry || err.abs() > 0.50 {
                    let step_up = !on_foundry
                        && here.y < hearth_top + half_h + 0.14
                        && here.x > CLOCK_FOUNDRY_X - 1.25
                        && here.x < CLOCK_FOUNDRY_X + 1.25;
                    let brake = !suit.grounded() && vy < -2.2;
                    return FoundryStep {
                        control: SpacelingControl {
                            walk: (err * 2.0).clamp(-0.55, 0.55),
                            jump_held: self.jump_if(step_up || brake, suit.grounded()),
                        },
                        ..Default::default()
                    };
                }
                if suit.relative_speed.abs() > 0.16 {
                    return FoundryStep::default();
                }
                FoundryStep {
                    anchor_tool: true,
                    ..Default::default()
                }
            }

            FoundryPhase::FetchOreCanopy
            | FoundryPhase::FetchOreTank
            | FoundryPhase::FetchOreCore => {
                let recipe = match self.phase {
                    FoundryPhase::FetchOreCanopy => ClockFoundryRecipe::Canopy,
                    FoundryPhase::FetchOreTank => ClockFoundryRecipe::HeavyTank,
                    _ => ClockFoundryRecipe::StarshipCore,
                };
                if recipe == ClockFoundryRecipe::Canopy && canopy_intact {
                    self.enter(FoundryPhase::FetchOreTank);
                    return FoundryStep::default();
                }
                if recipe == ClockFoundryRecipe::HeavyTank && tank.is_some() {
                    self.enter(FoundryPhase::AirliftTank);
                    return FoundryStep::default();
                }
                if recipe == ClockFoundryRecipe::StarshipCore && starship_core.is_some() {
                    self.enter(FoundryPhase::AirliftCore);
                    return FoundryStep::default();
                }
                if foundry
                    .hopper_ingot(world, ore_ingots, recipe.output_mass())
                    .is_some()
                    && holding.is_none()
                {
                    self.enter(match recipe {
                        ClockFoundryRecipe::Canopy => FoundryPhase::SmeltCanopy,
                        ClockFoundryRecipe::HeavyTank => FoundryPhase::SmeltTank,
                        ClockFoundryRecipe::StarshipCore => FoundryPhase::SmeltCore,
                    });
                    return FoundryStep::default();
                }

                // Step down from the cantilevered gantry deck onto the foundry
                // apron (hopping over any staged timber fuel blocks if needed).
                if holding.is_none() && (on_deck || (here.x > -4.45 && here.y > 0.55)) {
                    return self.step_left_off_gantry(
                        world,
                        origin,
                        feedstock,
                        tank,
                        here,
                        vy,
                        half_h,
                        gantry_top,
                        suit.grounded(),
                    );
                }

                if let Some(g) = holding {
                    let is_ore = ore_ingots.iter().any(|p| solid(*p) == g.collider);
                    if !is_ore {
                        return self.release_grip();
                    }
                    let Some(ingot_body) = world.collider_body(g.collider) else {
                        return self.release_grip();
                    };
                    let Some(ingot_pose) = world.motion(ingot_body) else {
                        return self.release_grip();
                    };
                    let ingot_loc = ingot_pose.position - origin;
                    let ingot_vx = ingot_pose.linear_velocity.x;
                    if ingot_loc.x >= CLOCK_FOUNDRY_X - 0.55
                        && ingot_loc.x <= CLOCK_FOUNDRY_X + 0.55
                        && ingot_loc.y >= hearth_top + CLOCK_ORE_HALF.y - 0.04
                        && ingot_vx.abs() <= 0.35
                        && self.grip_cooldown == 0
                    {
                        self.enter(match recipe {
                            ClockFoundryRecipe::Canopy => FoundryPhase::SmeltCanopy,
                            ClockFoundryRecipe::HeavyTank => FoundryPhase::SmeltTank,
                            ClockFoundryRecipe::StarshipCore => FoundryPhase::SmeltCore,
                        });
                        return self.release_grip();
                    }
                    let hop = self.carry.get_or_insert_with(|| CarryHop {
                        carry: Carry::over_ledge(-0.85),
                        target_x: CLOCK_FOUNDRY_X + 0.35,
                        base_y: hearth_top + half_h,
                        lip_x: CLOCK_FOUNDRY_X - 0.80,
                        lip_boost: 0.0,
                        cleared: false,
                    });
                    if ingot_loc.x >= CLOCK_FOUNDRY_X - 0.65
                        && ingot_loc.y >= hearth_top + CLOCK_ORE_HALF.y + 0.02
                    {
                        hop.cleared = true;
                    }
                    let target_y = if hop.cleared {
                        hop.base_y
                    } else {
                        hop.base_y + hop.lip_boost
                    };
                    let goal_pos = origin + Vec2::new(hop.target_x, target_y);
                    let Some(pack) = pilot.jetpack() else {
                        return FoundryStep::default();
                    };
                    let ctrl = hop.carry.control(
                        &suit,
                        pack,
                        NavigationGoal {
                            id: 0,
                            position: goal_pos,
                            velocity: Vec2::ZERO,
                            arrival: None,
                            deadline_ticks: None,
                        },
                        DT,
                    );
                    if suit.grounded() && hop.carry.launched() && self.stage_ticks % 25 == 0 {
                        self.carry = None;
                    }
                    return FoundryStep {
                        control: ctrl,
                        ..Default::default()
                    };
                }

                // Pick the rightmost remaining alloy ingot on the left apron.
                let Some((ingot, ingot_loc)) = ore_ingots
                    .iter()
                    .filter_map(|&piece| {
                        let pose = world.motion(piece.body)?;
                        Some((piece, pose.position - origin))
                    })
                    .max_by(|(_, a), (_, b)| a.x.total_cmp(&b.x))
                else {
                    self.enter(FoundryPhase::Stopped);
                    return FoundryStep::default();
                };
                let ingot_collider = solid(ingot);
                let approach_x = ingot_loc.x + 0.56;
                let err = approach_x - here.x;
                if err.abs() > 0.14 {
                    let step_up = !on_foundry
                        && here.y < hearth_top + half_h + 0.12
                        && ((err > 0.0
                            && here.x > CLOCK_FOUNDRY_X - 1.25
                            && here.x < CLOCK_FOUNDRY_X - 0.50)
                            || (err < 0.0
                                && here.x > CLOCK_FOUNDRY_X + 0.50
                                && here.x < CLOCK_FOUNDRY_X + 1.25));
                    let tank_ahead = tank.is_some_and(|t| {
                        world.motion(t.body()).is_some_and(|m| {
                            let loc = m.position - origin;
                            loc.y < gantry_top - 0.10
                                && here.y < loc.y + 0.56 + half_h
                                && ((err < 0.0 && here.x > loc.x - 0.25 && here.x < loc.x + 0.85)
                                    || (err > 0.0
                                        && here.x < loc.x + 0.25
                                        && here.x > loc.x - 0.85))
                        })
                    });
                    let ingot_ahead = ore_ingots.iter().any(|p| {
                        world.motion(p.body).is_some_and(|m| {
                            let loc = m.position - origin;
                            here.y < loc.y + CLOCK_ORE_HALF.y + half_h + 0.12
                                && err > 0.0
                                && here.x < loc.x + 0.25
                                && here.x > loc.x - 0.85
                        })
                    });
                    let brake = !suit.grounded() && vy < -2.2;
                    return FoundryStep {
                        control: SpacelingControl {
                            walk: (err * 2.2).clamp(-0.52, 0.52),
                            jump_held: self.jump_if(
                                step_up || tank_ahead || ingot_ahead || brake,
                                suit.grounded(),
                            ),
                        },
                        ..Default::default()
                    };
                }
                if facing > 0.0 {
                    return FoundryStep {
                        control: SpacelingControl {
                            walk: -0.14,
                            jump_held: false,
                        },
                        ..Default::default()
                    };
                }
                if pilot
                    .grip_target(world, facing, |id| id == ingot_collider)
                    .is_some()
                    && self.grip_cooldown == 0
                {
                    self.grip_cooldown = 14;
                    self.carry = None;
                    return FoundryStep {
                        toggle_grip: true,
                        ..Default::default()
                    };
                }
                FoundryStep {
                    control: SpacelingControl {
                        walk: -0.20,
                        jump_held: false,
                    },
                    ..Default::default()
                }
            }

            FoundryPhase::SmeltCanopy | FoundryPhase::SmeltTank | FoundryPhase::SmeltCore => {
                let recipe = match self.phase {
                    FoundryPhase::SmeltCanopy => ClockFoundryRecipe::Canopy,
                    FoundryPhase::SmeltTank => ClockFoundryRecipe::HeavyTank,
                    _ => ClockFoundryRecipe::StarshipCore,
                };
                if recipe == ClockFoundryRecipe::Canopy && canopy_intact {
                    self.enter(FoundryPhase::FetchOreTank);
                    return FoundryStep::default();
                }
                if recipe == ClockFoundryRecipe::HeavyTank && tank.is_some() {
                    self.enter(FoundryPhase::AirliftTank);
                    return FoundryStep::default();
                }
                if recipe == ClockFoundryRecipe::StarshipCore && starship_core.is_some() {
                    self.enter(FoundryPhase::AirliftCore);
                    return FoundryStep::default();
                }
                if holding.is_some() {
                    return self.release_grip();
                }
                if foundry
                    .hopper_ingot(world, ore_ingots, recipe.output_mass())
                    .is_none()
                {
                    self.enter(match recipe {
                        ClockFoundryRecipe::Canopy => FoundryPhase::FetchOreCanopy,
                        ClockFoundryRecipe::HeavyTank => FoundryPhase::FetchOreTank,
                        ClockFoundryRecipe::StarshipCore => FoundryPhase::FetchOreCore,
                    });
                    return FoundryStep::default();
                }
                if on_deck || (here.x > -4.45 && here.y > 0.55) {
                    return self.step_left_off_gantry(
                        world,
                        origin,
                        feedstock,
                        tank,
                        here,
                        vy,
                        half_h,
                        gantry_top,
                        suit.grounded(),
                    );
                }
                // Stand in the open 0.86 m bay between CLOCK_FOUNDRY (`-5.20`)
                // and HEAVY_GANTRY_DECK (`-4.34`) facing left toward the hearth.
                let stand_x = -4.77;
                let in_band = if foundry.smelting() {
                    (-5.02..=-4.50).contains(&here.x)
                } else {
                    (-4.95..=-4.58).contains(&here.x)
                };
                if !suit.grounded() || !in_band {
                    let brake = !suit.grounded() && vy < -2.2;
                    return FoundryStep {
                        control: SpacelingControl {
                            walk: ((stand_x - here.x) * 2.2).clamp(-0.48, 0.48),
                            jump_held: self.jump_if(brake, suit.grounded()),
                        },
                        ..Default::default()
                    };
                }
                if facing > 0.0 {
                    return FoundryStep {
                        control: SpacelingControl {
                            walk: -0.14,
                            jump_held: false,
                        },
                        ..Default::default()
                    };
                }
                if suit.relative_speed.abs() > 0.16 {
                    return FoundryStep::default();
                }
                // Wait for comfortable suit charge before initiating the 1.5 s
                // induction pour (`-30%` net energy) so smelting finishes cleanly.
                if !foundry.smelting() && energy < 0.45 {
                    return FoundryStep::default();
                }
                FoundryStep {
                    smelt_recipe: Some(recipe),
                    ..Default::default()
                }
            }

            FoundryPhase::AirliftTank => {
                let Some(tank) = tank else {
                    self.enter(FoundryPhase::FetchOreTank);
                    return FoundryStep::default();
                };
                let Some(tank_pose) = world.motion(tank.body()) else {
                    self.enter(FoundryPhase::Stopped);
                    return FoundryStep::default();
                };
                let tank_loc = tank_pose.position - origin;
                let tank_on_gantry =
                    tank_loc.x >= -2.55 && tank_loc.x <= -0.68 && tank_loc.y >= gantry_top - 0.15;

                // After setting HeavyTank down on the open right half of
                // gantry_deck, climb cleanly over HeavyTank (0.80 m tall!) and
                // the parked HeavyBooster to land on HEAVY_RIGHT_TRESTLE (`+1.88`)
                // so CrewLauncher starts right beside CrawlerSled without
                // nudging HeavyTank off the gantry lip.
                if tank_on_gantry && holding.is_none() {
                    if pad.sled_locked(world) {
                        // When reusing an already-locked CrawlerSled, wait a
                        // fraction of a second for the freshly set-down 45 kg
                        // tank to settle dead upright before CrewLauncher
                        // pushes it across the gantry gap onto HeavyBooster.
                        let settled_upright = libm::sinf(tank_pose.angle).abs() >= 0.995
                            && tank_pose.angular_velocity.abs() <= 0.15
                            && tank_pose.linear_velocity.length() <= 0.15;
                        if settled_upright {
                            self.enter(FoundryPhase::HandedOffToCrew);
                        }
                        return FoundryStep::default();
                    }
                    if suit.grounded() && here.x >= 1.55 && here.y < 0.55 {
                        self.enter(FoundryPhase::HandedOffToCrew);
                        return FoundryStep::default();
                    }
                    if suit.grounded() && on_deck && energy < 0.80 {
                        return FoundryStep::default();
                    }
                    let tank_clear_y = gantry_top + 2.0 * TankSpec::HEAVY.half.x + 0.35 + half_h;
                    let climbing_tank = here.x > tank_loc.x - 0.85
                        && here.x < tank_loc.x + 0.40
                        && here.y < tank_clear_y - 0.15;
                    let over_tank = here.x > tank_loc.x - 0.85 && here.x < tank_loc.x + 0.55;
                    let over_booster = here.x >= tank_loc.x + 0.55 && here.x < 1.65;
                    let need_lift = (over_tank && here.y < tank_clear_y)
                        || (over_booster && here.y < gantry_top + half_h + 0.55)
                        || (!suit.grounded() && here.x >= 1.55 && vy < -2.2);
                    return FoundryStep {
                        control: SpacelingControl {
                            walk: if climbing_tank {
                                0.0
                            } else if here.x < 1.88 {
                                0.62
                            } else {
                                -0.25
                            },
                            jump_held: self.jump_if(need_lift, suit.grounded()),
                        },
                        ..Default::default()
                    };
                }

                let tank_collider = tank.collider();
                if let Some(g) = holding {
                    if g.collider != tank_collider {
                        return self.release_grip();
                    }
                    if on_deck && tank_loc.x >= -2.45 && tank_loc.x <= -0.82 {
                        let upright = libm::sinf(tank_pose.angle).abs() >= 0.94
                            && tank_pose.angular_velocity.abs() <= 0.6;
                        if suit.relative_speed.abs() <= 0.20
                            && tank_pose.linear_velocity.x.abs() <= 0.20
                            && upright
                        {
                            self.carry = None;
                            return self.release_grip();
                        }
                        let tank_sin = libm::sinf(tank_pose.angle).abs();
                        if !upright
                            && self.stage_ticks > 420
                            && tank_loc.x >= -2.55
                            && tank_loc.x <= -0.75
                        {
                            // If a grazed feedstock corner left the freshly
                            // airlifted tank sideways on the gantry deck past
                            // normal settle time, tip it gently inland past
                            // 57 deg and release so gravity seats it flat upright.
                            if tank_sin >= 0.84 {
                                self.carry = None;
                                return self.release_grip();
                            }
                            let phase = self.stage_ticks % 48;
                            let jump_held =
                                phase < 6 && here.y < gantry_top + half_h + 0.55 && energy >= 0.25;
                            let pull = if tank_loc.x > -1.65 { -0.30 } else { 0.30 };
                            return FoundryStep {
                                control: SpacelingControl {
                                    walk: if phase < 18 { pull } else { 0.0 },
                                    jump_held,
                                },
                                ..Default::default()
                            };
                        }
                        // Brake gently on the gantry deck so HeavyTank settles
                        // dead upright before release and never overshoots `-0.64`.
                        return FoundryStep {
                            control: SpacelingControl {
                                walk: if tank_loc.x > -1.25 { -0.22 } else { 0.0 },
                                jump_held: false,
                            },
                            ..Default::default()
                        };
                    }
                    // Walk right along CLOCK_FOUNDRY to `-5.55` (keeping the
                    // held HeavyTank's right wall cleanly clear of the `-4.34`
                    // gantry deck overhang!) before launching Carry::over_ledge
                    // cleanly over both timber blocks onto `[-2.65, -0.64]`.
                    if self.carry.is_none() && here.x < -5.65 {
                        return FoundryStep {
                            control: SpacelingControl {
                                walk: 0.42,
                                jump_held: false,
                            },
                            ..Default::default()
                        };
                    }
                    let hop = self.carry.get_or_insert_with(|| {
                        let tx = -2.10;
                        let launch_x = here.x.min(-5.35);
                        CarryHop {
                            carry: Carry::over_ledge((launch_x - tx).min(-1.0)),
                            target_x: tx,
                            base_y: gantry_top + half_h,
                            lip_x: -2.65,
                            lip_boost: 0.25,
                            cleared: false,
                        }
                    });
                    if here.x >= hop.lip_x && here.y >= hop.base_y + 0.35 {
                        hop.cleared = true;
                    }
                    let target_y = if hop.cleared {
                        hop.base_y
                    } else {
                        hop.base_y + hop.lip_boost
                    };
                    let goal_pos = origin + Vec2::new(hop.target_x, target_y);
                    let Some(pack) = pilot.jetpack() else {
                        return FoundryStep::default();
                    };
                    let ctrl = hop.carry.control(
                        &suit,
                        pack,
                        NavigationGoal {
                            id: 0,
                            position: goal_pos,
                            velocity: Vec2::ZERO,
                            arrival: None,
                            deadline_ticks: None,
                        },
                        DT,
                    );
                    if suit.grounded()
                        && !on_deck
                        && hop.carry.launched()
                        && self.stage_ticks % 25 == 0
                    {
                        self.carry = None;
                    }
                    return FoundryStep {
                        control: ctrl,
                        ..Default::default()
                    };
                }

                // Walk/hop left over the freshly cast HeavyTank cleanly past
                // its `-0.28 m` left wall to `tank_loc.x - 0.58` on CLOCK_FOUNDRY,
                // face right, and grip it cleanly without clipping the top corner.
                let approach_x = tank_loc.x - 0.58;
                if here.x > tank_loc.x - 0.55 && here.x < tank_loc.x + 1.85 {
                    if suit.grounded() && here.x > tank_loc.x + 0.55 && energy < 0.65 {
                        return FoundryStep::default();
                    }
                    let climbing = here.x > tank_loc.x + 0.30
                        && here.y < tank_loc.y + TankSpec::HEAVY.half.x + 0.45 + half_h;
                    let need_lift = here.y < tank_loc.y + TankSpec::HEAVY.half.x + 0.65 + half_h;
                    return FoundryStep {
                        control: SpacelingControl {
                            walk: if climbing { 0.0 } else { -0.50 },
                            jump_held: self.jump_if(need_lift, suit.grounded()),
                        },
                        ..Default::default()
                    };
                }
                let err = approach_x - here.x;
                if err.abs() > 0.14 {
                    let step_up = !on_foundry
                        && err > 0.0
                        && here.x > CLOCK_FOUNDRY_X - 1.25
                        && here.x < CLOCK_FOUNDRY_X - 0.45
                        && here.y < hearth_top + half_h + 0.12;
                    return FoundryStep {
                        control: SpacelingControl {
                            walk: (err * 2.2).clamp(-0.48, 0.48),
                            jump_held: self.jump_if(step_up, suit.grounded()),
                        },
                        ..Default::default()
                    };
                }
                if facing < 0.0 {
                    return FoundryStep {
                        control: SpacelingControl {
                            walk: 0.14,
                            jump_held: false,
                        },
                        ..Default::default()
                    };
                }
                if pilot
                    .grip_target(world, facing, |id| id == tank_collider)
                    .is_some()
                    && self.grip_cooldown == 0
                {
                    self.grip_cooldown = 14;
                    self.carry = None;
                    return FoundryStep {
                        toggle_grip: true,
                        ..Default::default()
                    };
                }
                let step_up = !on_foundry
                    && here.x > CLOCK_FOUNDRY_X - 1.25
                    && here.x < CLOCK_FOUNDRY_X - 0.45
                    && here.y < hearth_top + half_h + 0.12;
                FoundryStep {
                    control: SpacelingControl {
                        walk: if step_up { 0.30 } else { 0.22 },
                        jump_held: self.jump_if(step_up, suit.grounded()),
                    },
                    ..Default::default()
                }
            }

            FoundryPhase::AirliftCore => {
                let Some(core) = starship_core else {
                    self.enter(FoundryPhase::FetchOreCore);
                    return FoundryStep::default();
                };
                let Some(core_pose) = world.motion(core.body) else {
                    self.enter(FoundryPhase::Stopped);
                    return FoundryStep::default();
                };
                let core_loc = core_pose.position - origin;
                if core_loc.x >= -4.25
                    && core_loc.x <= -0.60
                    && core_loc.y >= gantry_top - 0.15
                    && holding.is_none()
                {
                    self.enter(FoundryPhase::MountCore);
                    return FoundryStep::default();
                }
                let core_collider = solid(core);
                if let Some(g) = holding {
                    if g.collider != core_collider {
                        return self.release_grip();
                    }
                    if on_deck
                        && core_loc.x >= -3.45
                        && core_loc.x <= -0.60
                        && suit.relative_speed.abs() <= 0.30
                    {
                        self.enter(FoundryPhase::MountCore);
                        return self.release_grip();
                    }
                    if self.carry.is_none() && here.x < -5.60 {
                        return FoundryStep {
                            control: SpacelingControl {
                                walk: 0.42,
                                jump_held: false,
                            },
                            ..Default::default()
                        };
                    }
                    let hop = self.carry.get_or_insert_with(|| {
                        let tx = -2.15;
                        let launch_x = here.x.min(-5.30);
                        CarryHop {
                            carry: Carry::over_ledge((launch_x - tx).min(-1.0)),
                            target_x: tx,
                            base_y: gantry_top + half_h,
                            lip_x: -4.25,
                            lip_boost: 0.15,
                            cleared: false,
                        }
                    });
                    if here.x >= hop.lip_x || here.y >= hop.base_y + 0.42 {
                        hop.cleared = true;
                    }
                    let target_y = if hop.cleared {
                        hop.base_y
                    } else {
                        hop.base_y + hop.lip_boost
                    };
                    let goal_pos = origin + Vec2::new(hop.target_x, target_y);
                    let Some(pack) = pilot.jetpack() else {
                        return FoundryStep::default();
                    };
                    let ctrl = hop.carry.control(
                        &suit,
                        pack,
                        NavigationGoal {
                            id: 0,
                            position: goal_pos,
                            velocity: Vec2::ZERO,
                            arrival: None,
                            deadline_ticks: None,
                        },
                        DT,
                    );
                    if suit.grounded()
                        && !on_deck
                        && hop.carry.launched()
                        && self.stage_ticks % 25 == 0
                    {
                        self.carry = None;
                    }
                    return FoundryStep {
                        control: ctrl,
                        ..Default::default()
                    };
                }

                // Approach the freshly cast 45 kg StarshipCore cleanly past its
                // `-0.22 m` left wall to `core_loc.x - 0.52` on CLOCK_FOUNDRY
                // (clamped onto the hearth top if the cast core slid left).
                let hearth_left = CLOCK_FOUNDRY_X - CLOCK_FOUNDRY_HALF.x;
                let approach_x = (core_loc.x - 0.52).max(hearth_left + 0.14);
                let hop_left_min = (core_loc.x - 0.46).max(hearth_left + 0.22);
                if here.x > hop_left_min && here.x < core_loc.x + 1.65 {
                    if suit.grounded() && here.x > core_loc.x + 0.45 && energy < 0.65 {
                        return FoundryStep::default();
                    }
                    let climbing =
                        here.x > core_loc.x + 0.30 && here.y < core_loc.y + 0.65 + half_h;
                    let need_lift = here.y < core_loc.y + 0.85 + half_h;
                    return FoundryStep {
                        control: SpacelingControl {
                            walk: if climbing { 0.0 } else { -0.48 },
                            jump_held: self.jump_if(need_lift, suit.grounded()),
                        },
                        ..Default::default()
                    };
                }
                let err = approach_x - here.x;
                if err.abs() > 0.14 {
                    let step_up = !on_foundry
                        && err > 0.0
                        && here.x > CLOCK_FOUNDRY_X - 1.25
                        && here.x < CLOCK_FOUNDRY_X - 0.45
                        && here.y < hearth_top + half_h + 0.12;
                    return FoundryStep {
                        control: SpacelingControl {
                            walk: (err * 2.2).clamp(-0.48, 0.48),
                            jump_held: self.jump_if(step_up, suit.grounded()),
                        },
                        ..Default::default()
                    };
                }
                if facing < 0.0 {
                    return FoundryStep {
                        control: SpacelingControl {
                            walk: 0.14,
                            jump_held: false,
                        },
                        ..Default::default()
                    };
                }
                if pilot
                    .grip_target(world, facing, |id| id == core_collider)
                    .is_some()
                    && self.grip_cooldown == 0
                {
                    self.grip_cooldown = 14;
                    self.carry = None;
                    return FoundryStep {
                        toggle_grip: true,
                        ..Default::default()
                    };
                }
                let step_up = !on_foundry
                    && here.x > CLOCK_FOUNDRY_X - 1.25
                    && here.x < CLOCK_FOUNDRY_X - 0.45
                    && here.y < hearth_top + half_h + 0.12;
                FoundryStep {
                    control: SpacelingControl {
                        walk: if step_up { 0.30 } else { 0.22 },
                        jump_held: self.jump_if(step_up, suit.grounded()),
                    },
                    ..Default::default()
                }
            }

            FoundryPhase::MountCore => {
                let (Some(tank), Some(core)) = (tank, starship_core) else {
                    self.enter(FoundryPhase::Stopped);
                    return FoundryStep::default();
                };
                if pad.payload_mounted(world, tank) {
                    self.enter(FoundryPhase::ReadyForBoard);
                    return FoundryStep::default();
                }
                let (Some(core_pose), Some(tank_pose)) =
                    (world.motion(core.body), world.motion(tank.body()))
                else {
                    self.enter(FoundryPhase::Stopped);
                    return FoundryStep::default();
                };
                let core_collider = solid(core);
                let core_loc = core_pose.position - origin;
                let tank_loc = tank_pose.position - origin;
                let tank_x = tank_loc.x;
                let tank_half_up = if libm::sinf(tank_pose.angle).abs() >= 0.5 {
                    TankSpec::HEAVY.half.x
                } else {
                    TankSpec::HEAVY.half.y
                };
                let tank_top_y = tank_loc.y + tank_half_up;
                let core_seated_y = tank_top_y + STARSHIP_CORE_HALF.y;
                let core_flat = libm::cosf(core_pose.angle).abs() >= 0.96
                    || libm::sinf(core_pose.angle).abs() >= 0.96;
                let core_centered = (core_loc.x - tank_x).abs() <= 0.055
                    && (core_loc.y - core_seated_y).abs() <= 0.05
                    && core_flat;

                // 1. Seated flush atop HeavyTank: stand on right lip of empty
                //    gantry deck facing right and bolt core_clamp via Fastening.
                if core_centered {
                    if holding.is_some() {
                        return self.release_grip();
                    }
                    let stand_x = -0.64;
                    let err = stand_x - here.x;
                    if !on_deck {
                        let climbing = here.y < gantry_top + half_h + 0.12;
                        return FoundryStep {
                            control: SpacelingControl {
                                walk: (err * 1.8).clamp(-0.45, 0.45),
                                jump_held: self.jump_if(climbing, suit.grounded()),
                            },
                            ..Default::default()
                        };
                    }
                    if err.abs() > 0.14 {
                        return FoundryStep {
                            control: SpacelingControl {
                                walk: (err * 2.2).clamp(-0.35, 0.35),
                                jump_held: false,
                            },
                            ..Default::default()
                        };
                    }
                    if facing < 0.0 {
                        return FoundryStep {
                            control: SpacelingControl {
                                walk: 0.14,
                                jump_held: false,
                            },
                            ..Default::default()
                        };
                    }
                    if suit.relative_speed.abs() > 0.14 {
                        return FoundryStep::default();
                    }
                    return FoundryStep {
                        pad_tool: true,
                        ..Default::default()
                    };
                }

                // 2. Fell back down to foundry apron -> release & return to AirliftCore.
                if core_loc.x < -4.25 && core_loc.y < gantry_top - 0.15 && core_loc.y >= -0.45 {
                    if holding.is_some() {
                        return self.release_grip();
                    }
                    self.enter(FoundryPhase::AirliftCore);
                    return FoundryStep::default();
                }
                // 2b. Fell off the elevated trestle completely onto ARENA_FLOOR
                //     -> halt honestly rather than looping off the trestle rim.
                if core_loc.y < -0.45 || core_loc.x > 3.15 || core_loc.x < -9.40 {
                    if holding.is_some() {
                        return self.release_grip();
                    }
                    self.enter(FoundryPhase::Stopped);
                    return FoundryStep::default();
                }

                // 3. Holding StarshipCore: walk near HeavyTank on empty gantry
                //    deck, lift cleanly via Carry::over_ledge, center, and drop.
                if let Some(g) = holding {
                    if g.collider != core_collider {
                        return self.release_grip();
                    }
                    if on_deck && self.carry.is_none() && here.x < tank_x - 1.25 {
                        return FoundryStep {
                            control: SpacelingControl {
                                walk: 0.42,
                                jump_held: false,
                            },
                            ..Default::default()
                        };
                    }
                    let dx = tank_x - core_loc.x;
                    if dx.abs() <= 0.04
                        && core_loc.y >= core_seated_y - 0.02
                        && core_loc.y <= core_seated_y + 0.18
                        && core_pose.linear_velocity.x.abs() <= 0.25
                        && self.grip_cooldown == 0
                    {
                        return self.release_grip();
                    }
                    // If holding StarshipCore on HEAVY_RIGHT_TRESTLE (`here.x > tank_x + 0.35`),
                    // pull it inward if gripped from the left near the outer rim, then
                    // Carry it leftward up onto HeavyTank's flat top flange.
                    if here.x > tank_x + 0.35 {
                        if core_loc.x > here.x + 0.05 {
                            if core_loc.x > 1.75 && here.x > tank_x + 0.85 {
                                self.carry = None;
                                return FoundryStep {
                                    control: SpacelingControl {
                                        walk: -0.35,
                                        jump_held: false,
                                    },
                                    ..Default::default()
                                };
                            }
                            return self.release_grip();
                        }
                        let load_offset = (here.x - core_loc.x).clamp(0.22, 0.56);
                        let hop = self.carry.get_or_insert_with(|| {
                            let tx = (tank_x + load_offset).clamp(0.30, 0.92);
                            let launch_x = here.x.max(0.85);
                            CarryHop {
                                carry: Carry::over_ledge((launch_x - tx).max(0.45)),
                                target_x: tx,
                                base_y: core_seated_y + 0.34,
                                lip_x: tank_x + 0.56,
                                lip_boost: 0.32,
                                cleared: false,
                            }
                        });
                        if core_loc.y >= core_seated_y + 0.18 || here.x <= hop.lip_x {
                            hop.cleared = true;
                        }
                        let target_x = if hop.cleared {
                            (tank_x + load_offset).clamp(0.30, 0.92)
                        } else {
                            hop.target_x
                        };
                        let target_y = if hop.cleared {
                            if dx.abs() <= 0.12 {
                                core_seated_y + 0.14
                            } else {
                                hop.base_y
                            }
                        } else {
                            hop.base_y + hop.lip_boost
                        };
                        let goal_pos = origin + Vec2::new(target_x, target_y);
                        let Some(pack) = pilot.jetpack() else {
                            return FoundryStep::default();
                        };
                        let ctrl = hop.carry.control(
                            &suit,
                            pack,
                            NavigationGoal {
                                id: 0,
                                position: goal_pos,
                                velocity: Vec2::ZERO,
                                arrival: None,
                                deadline_ticks: None,
                            },
                            DT,
                        );
                        if suit.grounded() && hop.carry.launched() && self.stage_ticks % 25 == 0 {
                            self.carry = None;
                        }
                        return FoundryStep {
                            control: ctrl,
                            ..Default::default()
                        };
                    }
                    // If somehow holding StarshipCore behind our back on the left
                    // side while grounded (on gantry_deck or atop HeavyTank),
                    // release it (dragging it away from the `-3.98` left lip
                    // first if needed) so we can hop around to its left face
                    // and lift cleanly forward.
                    if suit.grounded() && core_loc.x < here.x - 0.20 {
                        if core_loc.x > -3.40 && self.grip_cooldown == 0 {
                            self.carry = None;
                            return self.release_grip();
                        }
                        self.carry = None;
                        return FoundryStep {
                            control: SpacelingControl {
                                walk: 0.42,
                                jump_held: false,
                            },
                            ..Default::default()
                        };
                    }
                    let load_offset = (core_loc.x - here.x).clamp(0.22, 0.56);
                    let hop = self.carry.get_or_insert_with(|| {
                        let tx = (tank_x - load_offset).clamp(-0.92, -0.34);
                        let launch_x = here.x.min(-0.85);
                        CarryHop {
                            carry: Carry::over_ledge((launch_x - tx).min(-0.40)),
                            target_x: tx,
                            base_y: core_seated_y + 0.34,
                            lip_x: tank_x - 0.56,
                            lip_boost: 0.32,
                            cleared: false,
                        }
                    });
                    if core_loc.y >= core_seated_y + 0.18 || here.x >= hop.lip_x {
                        hop.cleared = true;
                    }
                    let target_x = if hop.cleared {
                        (tank_x - load_offset).clamp(-0.92, -0.30)
                    } else {
                        hop.target_x
                    };
                    let target_y = if hop.cleared {
                        if dx.abs() <= 0.12 {
                            core_seated_y + 0.14
                        } else {
                            hop.base_y
                        }
                    } else {
                        hop.base_y + hop.lip_boost
                    };
                    let goal_pos = origin + Vec2::new(target_x, target_y);
                    let Some(pack) = pilot.jetpack() else {
                        return FoundryStep::default();
                    };
                    let ctrl = hop.carry.control(
                        &suit,
                        pack,
                        NavigationGoal {
                            id: 0,
                            position: goal_pos,
                            velocity: Vec2::ZERO,
                            arrival: None,
                            deadline_ticks: None,
                        },
                        DT,
                    );
                    if suit.grounded() && hop.carry.launched() && self.stage_ticks % 25 == 0 {
                        self.carry = None;
                    }
                    return FoundryStep {
                        control: ctrl,
                        ..Default::default()
                    };
                }

                // 4. Not holding StarshipCore: step off if standing on it, then
                //    approach and grip it cleanly.
                if suit.support.is_some_and(|s| s.collider == core_collider) {
                    let step_dir = if core_loc.x < -2.40 { 1.0 } else { -1.0 };
                    return FoundryStep {
                        control: SpacelingControl {
                            walk: 0.45 * step_dir,
                            jump_held: false,
                        },
                        ..Default::default()
                    };
                }
                if !on_deck && core_loc.x <= -0.25 && core_loc.y >= gantry_top {
                    let target_x = (core_loc.x - 0.50).clamp(-3.40, -0.75);
                    let err = target_x - here.x;
                    let need_lift = here.y < gantry_top + half_h + 0.22;
                    return FoundryStep {
                        control: SpacelingControl {
                            walk: (err * 1.8).clamp(-0.50, 0.50),
                            jump_held: self.jump_if(need_lift, suit.grounded()),
                        },
                        ..Default::default()
                    };
                }
                let on_tank_top =
                    core_loc.y >= tank_top_y - 0.04 && (core_loc.x - tank_x).abs() < 0.45;
                let near_right_rim = core_loc.x > 1.95 && core_loc.y >= -0.25;
                let approach_side = if core_loc.x > tank_x + 0.25 && !near_right_rim {
                    1.0
                } else {
                    -1.0
                };
                let approach_x = if near_right_rim {
                    (core_loc.x - 0.52).clamp(0.90, 2.15)
                } else {
                    (core_loc.x + approach_side * 0.52).clamp(-3.55, 2.45)
                };
                let want_facing = -approach_side;
                let err = approach_x - here.x;
                let wrong_side_right =
                    core_loc.x > tank_x + 0.25 && !near_right_rim && here.x < core_loc.x;
                let wrong_side_left =
                    (core_loc.x <= tank_x + 0.25 && core_loc.x > -3.45 && here.x > core_loc.x)
                        || (near_right_rim && here.x > core_loc.x);
                if !wrong_side_right
                    && !wrong_side_left
                    && pilot
                        .grip_target(world, facing, |id| id == core_collider)
                        .is_some()
                    && self.grip_cooldown == 0
                {
                    self.grip_cooldown = 14;
                    self.carry = None;
                    return FoundryStep {
                        toggle_grip: true,
                        ..Default::default()
                    };
                }
                if wrong_side_left {
                    if suit.grounded() && energy < 0.45 {
                        return FoundryStep::default();
                    }
                    let clear_y = core_loc.y + STARSHIP_CORE_HALF.y + 0.45 + half_h;
                    let hop_over = here.x > core_loc.x - 0.30 && here.y < clear_y;
                    return FoundryStep {
                        control: SpacelingControl {
                            walk: -0.52,
                            jump_held: self.jump_if(hop_over, suit.grounded()),
                        },
                        ..Default::default()
                    };
                }
                if on_tank_top && err.abs() <= 0.30 {
                    let need_hop = here.y < core_loc.y + 0.05;
                    return FoundryStep {
                        control: SpacelingControl {
                            walk: (err * 1.8).clamp(-0.35, 0.35),
                            jump_held: self.jump_if(need_hop, suit.grounded()),
                        },
                        want_facing: Some(want_facing),
                        ..Default::default()
                    };
                }
                // If StarshipCore bounced over onto HEAVY_RIGHT_TRESTLE while
                // the pilot is still on the gantry deck or left of it, hop
                // cleanly over HeavyTank (and over StarshipCore unless it sits
                // near the right rim, where we land on its left to drag it back).
                let need_right_hop = core_loc.x > tank_x + 0.30
                    && (here.x < tank_x + 0.65 || (!near_right_rim && here.x < core_loc.x + 0.20));
                if need_right_hop {
                    if suit.grounded() && on_deck && energy < 0.70 {
                        return FoundryStep::default();
                    }
                    let clear_y = tank_top_y.max(core_loc.y + STARSHIP_CORE_HALF.y) + 0.45 + half_h;
                    let climbing = here.x > tank_x - 0.65 && here.y < clear_y - 0.15;
                    let need_lift = here.y < clear_y;
                    return FoundryStep {
                        control: SpacelingControl {
                            walk: if climbing { 0.0 } else { 0.52 },
                            jump_held: self.jump_if(need_lift, suit.grounded()),
                        },
                        ..Default::default()
                    };
                }
                if err.abs() > 0.14 {
                    return FoundryStep {
                        control: SpacelingControl {
                            walk: (err * 2.2).clamp(-0.48, 0.48),
                            jump_held: false,
                        },
                        ..Default::default()
                    };
                }
                if facing * want_facing < 0.0 {
                    return FoundryStep {
                        control: SpacelingControl {
                            walk: 0.14 * want_facing,
                            jump_held: false,
                        },
                        ..Default::default()
                    };
                }
                FoundryStep {
                    control: SpacelingControl {
                        walk: 0.22 * want_facing,
                        jump_held: false,
                    },
                    ..Default::default()
                }
            }

            FoundryPhase::HandedOffToCrew | FoundryPhase::ReadyForBoard | FoundryPhase::Stopped => {
                FoundryStep::default()
            }
        }
    }

    fn release_grip(&mut self) -> FoundryStep {
        if self.grip_cooldown == 0 {
            self.grip_cooldown = 14;
            self.carry = None;
            FoundryStep {
                toggle_grip: true,
                ..Default::default()
            }
        } else {
            FoundryStep::default()
        }
    }
}
