//! Reusable, physically honest Field Foundry / Induction Smelter for planetary
//! hardware fabrication.
//!
//! Designed to serve both the standalone `spacewars-foundry` trial and future
//! "Spaceling Planetary" match starts:
//! - Must be bolted into surviving solid planetary bedrock (`J / RB`, `1.0 s`)
//!   before smelting; cratering beneath its footing releases the `HULL` anchor
//!   via canonical terrain release and halts fabrication.
//! - Consumes real `75.0 kg` mined golden `ORE` boulders staged on the hearth
//!   (`output_mass <= input_mass`, remainder slag) while drawing real induction
//!   power from the spaceling's unified suit energy pool (`1.5 s` per cast).
//! - Verifies the casting bed above the hearth is physically unobstructed via
//!   `current_cuboid_is_clear` before completing any pour.

use super::heavy_launch::{
    SCRATCH_PIER_HALF, SILL_TOP,
    defense::{CANOPY_ELEVATION, CANOPY_HALF, TURRET_HALF},
};
use super::*;
use engine_material::{Beam, Connection, HULL};
use engine_rapier::{
    spaceling::joinery::TimberPeg,
    thruster::TankSpec,
    tree::LooseWood,
    world::{BodyId, BodyKind, CollisionGroups, ConnectionSpec, PhysicsId, PhysicsWorld},
};

pub(crate) const FOUNDRY: PhysicsId = PhysicsId::new(44_010);
pub(crate) const FOUNDRY_HALF: Vec2 = Vec2::new(0.85, 0.10);
pub(crate) const FOUNDRY_X: f32 = -5.50;
/// Forged upper-stage spacecraft core half-extents (`0.44 m × 0.44 m`, 45 kg).
/// Square symmetry prevents sideways snagging during field airlift and seats
/// squarely inside the 0.56 m HeavyTank top flange.
pub(crate) const STARSHIP_CORE_HALF: Vec2 = Vec2::splat(0.22);
pub(crate) const FOUNDRY_ANCHOR_SECONDS: f32 = 1.0;
pub(crate) const FOUNDRY_SMELT_SECONDS: f32 = 1.5;
/// Induction power draw from the suit's unified energy pool during smelting
/// (`0.45 / s` vs `0.25 / s` grounded recharge -> net `-0.20 / s`, `-30%` over
/// a `1.5 s` cast).
pub(crate) const FOUNDRY_INDUCTION_DRAIN_PER_SEC: f32 = 0.45;
pub(crate) const FOUNDRY_MIN_SUIT_ENERGY: f32 = 0.15;
pub(crate) const FOUNDRY_HOPPER_RANGE: f32 = 1.15;
pub(crate) const FOUNDRY_REACH_RANGE: f32 = 2.15;
/// Base mineral units refined from a single 75 kg golden `ORE` boulder
/// (`50%` of a defending Spacewars tank's 50-mineral build cost).
pub(crate) const FOUNDRY_MINERAL_INGOT_UNITS: u32 = 25;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FoundryRecipe {
    FrontPier,
    RearPier,
    TrussDeck,
    HeavyTank,
    StarshipCore,
    FoundryCanopy,
    DefenseTurret,
    MineralIngot,
}

impl FoundryRecipe {
    pub const fn all() -> [Self; 8] {
        [
            Self::FrontPier,
            Self::RearPier,
            Self::TrussDeck,
            Self::HeavyTank,
            Self::StarshipCore,
            Self::FoundryCanopy,
            Self::DefenseTurret,
            Self::MineralIngot,
        ]
    }

    pub const fn next(self) -> Self {
        self.next_for(true)
    }

    pub const fn next_for(self, combat: bool) -> Self {
        match self {
            Self::FrontPier => Self::RearPier,
            Self::RearPier => Self::TrussDeck,
            Self::TrussDeck => Self::HeavyTank,
            Self::HeavyTank => Self::StarshipCore,
            Self::StarshipCore => {
                if combat {
                    Self::FoundryCanopy
                } else {
                    Self::MineralIngot
                }
            }
            Self::FoundryCanopy => Self::DefenseTurret,
            Self::DefenseTurret => Self::MineralIngot,
            Self::MineralIngot => Self::FrontPier,
        }
    }

    /// Required input ore boulder mass in tonnes (`75.0 kg`).
    pub const fn input_mass(self) -> f32 {
        0.075
    }

    /// Cast hardware mass in tonnes (strictly `<= input_mass`, remainder slag).
    pub const fn output_mass(self) -> f32 {
        match self {
            Self::FrontPier
            | Self::RearPier
            | Self::TrussDeck
            | Self::FoundryCanopy
            | Self::DefenseTurret => 0.072,
            Self::HeavyTank | Self::StarshipCore => TankSpec::HEAVY.dry_mass,
            Self::MineralIngot => 0.025,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::FrontPier => "Front crib pier (72 kg)",
            Self::RearPier => "Rear crib pier (72 kg)",
            Self::TrussDeck => "3.1 m alloy truss deck (72 kg)",
            Self::HeavyTank => "Heavy propellant tank (45 kg)",
            Self::StarshipCore => "Starship core capsule (45 kg)",
            Self::FoundryCanopy => "Foundry blast canopy (72 kg)",
            Self::DefenseTurret => "Anti-air defense turret (72 kg)",
            Self::MineralIngot => "Base mineral ingot (+25 minerals)",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::FrontPier => "front pier",
            Self::RearPier => "rear pier",
            Self::TrussDeck => "truss deck",
            Self::HeavyTank => "heavy tank",
            Self::StarshipCore => "starship core",
            Self::FoundryCanopy => "foundry canopy",
            Self::DefenseTurret => "defense turret",
            Self::MineralIngot => "base minerals",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct FoundryObservation {
    pub position: Vec2,
    pub angle: f32,
    pub anchored: bool,
    pub anchoring: bool,
    pub smelting: bool,
    pub progress: f32,
    pub active_recipe: Option<FoundryRecipe>,
    pub ore_ready: bool,
    pub bed_clear: bool,
    pub casts_completed: u32,
    pub minerals_smelted: f64,
    pub cast_flash: f32,
    pub hand: Option<Vec2>,
    pub anchor_target: Option<Vec2>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HopperCharge {
    pub(crate) primary: PhysicsId,
    pub(crate) secondary: Option<PhysicsId>,
}

impl HopperCharge {
    pub(crate) fn ids(self) -> [Option<PhysicsId>; 2] {
        [Some(self.primary), self.secondary]
    }

    pub(crate) fn excluded_with(self, foundry_id: PhysicsId) -> ([PhysicsId; 3], usize) {
        if let Some(sec) = self.secondary {
            ([foundry_id, self.primary, sec], 3)
        } else {
            ([foundry_id, self.primary, foundry_id], 2)
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct CastRequest {
    pub(crate) consumed: HopperCharge,
    pub(crate) recipe: FoundryRecipe,
    pub(crate) position: Vec2,
    pub(crate) angle: f32,
}

#[derive(Debug, Clone)]
pub(crate) struct FieldFoundry {
    pub(crate) hearth: TimberPeg,
    pub(crate) shoe_xs: [f32; 2],
    pub(crate) selected_recipe: Option<FoundryRecipe>,
    pub(crate) anchoring_elapsed: f32,
    pub(crate) smelt_elapsed: f32,
    pub(crate) smelt_charge: Option<HopperCharge>,
    pub(crate) smelt_recipe: Option<FoundryRecipe>,
    pub(crate) hand: Option<Vec2>,
    pub(crate) casts_completed: u32,
    pub(crate) minerals_smelted: f64,
    pub(crate) cast_flash_ticks: u8,
}

impl FieldFoundry {
    pub(crate) fn new(hearth: TimberPeg, shoe_xs: [f32; 2]) -> Self {
        Self {
            hearth,
            shoe_xs,
            selected_recipe: None,
            anchoring_elapsed: 0.0,
            smelt_elapsed: 0.0,
            smelt_charge: None,
            smelt_recipe: None,
            hand: None,
            casts_completed: 0,
            minerals_smelted: 0.0,
            cast_flash_ticks: 0,
        }
    }

    pub(crate) fn anchored(&self, world: &PhysicsWorld) -> bool {
        self.hearth.anchored(world)
    }

    pub(crate) fn reset_work(&mut self) {
        self.anchoring_elapsed = 0.0;
        self.smelt_elapsed = 0.0;
        self.smelt_charge = None;
        self.smelt_recipe = None;
        self.hand = None;
    }

    pub(crate) fn tick_flash(&mut self) {
        self.cast_flash_ticks = self.cast_flash_ticks.saturating_sub(1);
    }

    pub(crate) fn cycle_recipe_for(
        &mut self,
        fallback: FoundryRecipe,
        combat: bool,
    ) -> FoundryRecipe {
        let next = self.selected_recipe.unwrap_or(fallback).next_for(combat);
        self.selected_recipe = Some(next);
        self.smelt_elapsed = 0.0;
        self.smelt_charge = None;
        self.smelt_recipe = None;
        next
    }

    pub(crate) fn cycle_outpost_recipe(&mut self, fallback: FoundryRecipe) -> FoundryRecipe {
        let cur = self.selected_recipe.unwrap_or(fallback);
        let next = match cur {
            FoundryRecipe::DefenseTurret => FoundryRecipe::FoundryCanopy,
            FoundryRecipe::FoundryCanopy => FoundryRecipe::MineralIngot,
            _ => FoundryRecipe::DefenseTurret,
        };
        self.selected_recipe = Some(next);
        self.smelt_elapsed = 0.0;
        self.smelt_charge = None;
        self.smelt_recipe = None;
        next
    }

    /// World position, orientation angle, and half-extents of a freshly cast
    /// part resting directly atop the foundry hearth slab.
    pub(crate) fn casting_geometry(
        recipe: FoundryRecipe,
        pad_origin: Vec2,
        shifted_hearth_top: Option<Vec2>,
        pad_up: Vec2,
        pad_right: Vec2,
        deck_half: Vec2,
    ) -> (Vec2, f32, Vec2) {
        let pad_angle = rotation_for_direction(pad_up);
        let upright_angle = libm::atan2f(pad_up.y, pad_up.x);
        if let Some(hearth_top) = shifted_hearth_top {
            return match recipe {
                FoundryRecipe::FrontPier | FoundryRecipe::RearPier => (
                    hearth_top + pad_up * (SCRATCH_PIER_HALF.y + 0.015),
                    pad_angle,
                    SCRATCH_PIER_HALF,
                ),
                FoundryRecipe::TrussDeck => (
                    hearth_top - pad_right * 0.55 + pad_up * (deck_half.y + 0.025),
                    pad_angle,
                    deck_half,
                ),
                FoundryRecipe::HeavyTank => (
                    hearth_top + pad_up * (TankSpec::HEAVY.half.x + 0.015),
                    upright_angle,
                    TankSpec::HEAVY.half,
                ),
                FoundryRecipe::StarshipCore => (
                    hearth_top + pad_up * (STARSHIP_CORE_HALF.y + 0.015),
                    pad_angle,
                    STARSHIP_CORE_HALF,
                ),
                FoundryRecipe::FoundryCanopy => (
                    hearth_top + pad_up * CANOPY_ELEVATION,
                    pad_angle,
                    CANOPY_HALF,
                ),
                FoundryRecipe::DefenseTurret => (
                    hearth_top + pad_up * (TURRET_HALF.y + 0.015),
                    pad_angle,
                    TURRET_HALF,
                ),
                FoundryRecipe::MineralIngot => {
                    (hearth_top + pad_up * 0.16, pad_angle, Vec2::new(0.20, 0.12))
                }
            };
        }
        match recipe {
            FoundryRecipe::FrontPier | FoundryRecipe::RearPier => (
                pad_origin
                    + pad_right * FOUNDRY_X
                    + pad_up * (SILL_TOP + SCRATCH_PIER_HALF.y + 0.015),
                pad_angle,
                SCRATCH_PIER_HALF,
            ),
            // Centered `-0.55 m` left of the hearth center (`-6.05 m`), so its
            // center of mass sits squarely atop the `[-6.35, -4.65]` hearth
            // while its right tip (`-4.50 m`) stays cleanly clear of `LEFT_SILL`
            // (`-4.31 m`) and the pilot standing on `LEFT_SILL` (`-4.05 m`).
            FoundryRecipe::TrussDeck => (
                pad_origin
                    + pad_right * (FOUNDRY_X - 0.55)
                    + pad_up * (SILL_TOP + deck_half.y + 0.025),
                pad_angle,
                deck_half,
            ),
            FoundryRecipe::HeavyTank => (
                pad_origin
                    + pad_right * FOUNDRY_X
                    + pad_up * (SILL_TOP + TankSpec::HEAVY.half.x + 0.015),
                upright_angle,
                TankSpec::HEAVY.half,
            ),
            FoundryRecipe::StarshipCore => (
                pad_origin
                    + pad_right * FOUNDRY_X
                    + pad_up * (SILL_TOP + STARSHIP_CORE_HALF.y + 0.015),
                pad_angle,
                STARSHIP_CORE_HALF,
            ),
            FoundryRecipe::FoundryCanopy => (
                pad_origin + pad_right * FOUNDRY_X + pad_up * (SILL_TOP + CANOPY_ELEVATION),
                pad_angle,
                CANOPY_HALF,
            ),
            FoundryRecipe::DefenseTurret => (
                pad_origin + pad_right * FOUNDRY_X + pad_up * (SILL_TOP + TURRET_HALF.y + 0.015),
                pad_angle,
                TURRET_HALF,
            ),
            FoundryRecipe::MineralIngot => (
                pad_origin + pad_right * FOUNDRY_X + pad_up * (SILL_TOP + 0.16),
                pad_angle,
                Vec2::new(0.20, 0.12),
            ),
        }
    }

    fn shifted_hearth_top(
        world: &PhysicsWorld,
        foundry_id: PhysicsId,
        pad_origin: Vec2,
        pad_up: Vec2,
        pad_right: Vec2,
    ) -> Option<Vec2> {
        let nominal = pad_origin + pad_right * FOUNDRY_X + pad_up * SILL_TOP;
        world
            .motion(physics::primary_body(foundry_id))
            .and_then(|m| {
                let live = m.position + pad_up * FOUNDRY_HALF.y;
                ((live - nominal).dot(pad_right).abs() > 0.35).then_some(live)
            })
    }

    /// Verify that the physical volume where the cast part will appear is free
    /// of obstructions (excluding only the hearth itself and the consumed
    /// feedstock pieces — never excluding the pilot or previously cast hardware).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn casting_bed_clear(
        world: &PhysicsWorld,
        foundry_id: PhysicsId,
        recipe: FoundryRecipe,
        charge: Option<HopperCharge>,
        pad_origin: Vec2,
        pad_up: Vec2,
        pad_right: Vec2,
        deck_half: Vec2,
    ) -> bool {
        if recipe == FoundryRecipe::MineralIngot {
            return true;
        }
        let shifted = Self::shifted_hearth_top(world, foundry_id, pad_origin, pad_up, pad_right);
        let (pos, angle, half) =
            Self::casting_geometry(recipe, pad_origin, shifted, pad_up, pad_right, deck_half);
        let shrink = Vec2::new((half.x - 0.012).max(0.05), (half.y - 0.012).max(0.05));
        if let Some(charge) = charge {
            let (buf, len) = charge.excluded_with(foundry_id);
            world.current_cuboid_is_clear(pos, angle, shrink, CollisionGroups::ALL, &buf[..len])
        } else {
            world.current_cuboid_is_clear(pos, angle, shrink, CollisionGroups::ALL, &[foundry_id])
        }
    }

    /// Find eligible dynamic unjointed feedstock (mined `75 kg` golden `ORE`
    /// boulders and/or torch-cut salvaged alloy ingots/plates) staged steady
    /// on or right beside the foundry crucible hearth with total mass at least
    /// `min_mass`. Prefers a single piece meeting `min_mass`, or combines two
    /// smaller salvaged plates (e.g. `2 × 45 kg = 90 kg >= 72 kg`) honestly.
    pub(crate) fn hopper_feedstock(
        &self,
        world: &PhysicsWorld,
        feedstock: &[LooseWood],
        ore_boulders: &std::collections::BTreeSet<PhysicsId>,
        salvage_ingots: &std::collections::BTreeMap<PhysicsId, super::salvage::SalvageIngot>,
        min_mass: f32,
        pad_up: Vec2,
    ) -> Option<HopperCharge> {
        let hearth_pose = world.motion(self.hearth.timber.body)?;
        let crucible = hearth_pose.position + pad_up * (FOUNDRY_HALF.y + 0.22);
        let mut eligible: Vec<(PhysicsId, f32, f32)> = Vec::new();
        let mut consider = |body: BodyId| {
            let entity = body.entity;
            if world.body_kind(body) != Some(BodyKind::Dynamic)
                || world.joints_on(body).next().is_some()
            {
                return;
            }
            let Some(pose) = world.motion(body) else {
                return;
            };
            let Some(mass) = world.body_mass(body) else {
                return;
            };
            if !mass.is_finite() || mass <= 0.0 {
                return;
            }
            let Some(b_vel) = world.velocity_at_point(body, pose.position) else {
                return;
            };
            let Some(h_vel) = world.velocity_at_point(self.hearth.timber.body, pose.position)
            else {
                return;
            };
            if (b_vel - h_vel).length() > 0.22
                || (pose.angular_velocity - hearth_pose.angular_velocity).abs() > 0.65
            {
                return;
            }
            let dist = pose.position.distance_to(crucible);
            if dist > FOUNDRY_HOPPER_RANGE {
                return;
            }
            eligible.push((entity, dist, mass));
        };

        for piece in feedstock {
            if ore_boulders.contains(&piece.body.entity) {
                consider(piece.body);
            }
        }
        for ingot in salvage_ingots.values() {
            consider(ingot.piece.body);
        }

        // Priority 1: single piece meeting `min_mass` (closest, deterministic ID tie-break).
        let mut best_single: Option<(PhysicsId, f32)> = None;
        for &(entity, dist, mass) in &eligible {
            if mass + 1e-5 < min_mass {
                continue;
            }
            if best_single.is_none_or(|(best_id, best_dist)| {
                dist < best_dist - 1e-5 || ((dist - best_dist).abs() <= 1e-5 && entity < best_id)
            }) {
                best_single = Some((entity, dist));
            }
        }
        if let Some((primary, _)) = best_single {
            return Some(HopperCharge {
                primary,
                secondary: None,
            });
        }

        // Priority 2: pair of staged pieces whose combined mass >= `min_mass`
        // (e.g. two 45 kg defense-wreck salvage plates smelting a 72 kg turret).
        let mut best_pair: Option<(PhysicsId, PhysicsId, f32)> = None;
        for i in 0..eligible.len() {
            for j in (i + 1)..eligible.len() {
                let (a_id, a_dist, a_mass) = eligible[i];
                let (b_id, b_dist, b_mass) = eligible[j];
                if a_id == b_id || a_mass + b_mass + 1e-5 < min_mass {
                    continue;
                }
                let (p, s) = if a_id < b_id {
                    (a_id, b_id)
                } else {
                    (b_id, a_id)
                };
                let sum_dist = a_dist + b_dist;
                if best_pair.is_none_or(|(bp, bs, bd)| {
                    sum_dist < bd - 1e-5 || ((sum_dist - bd).abs() <= 1e-5 && (p, s) < (bp, bs))
                }) {
                    best_pair = Some((p, s, sum_dist));
                }
            }
        }
        best_pair.map(|(primary, sec, _)| HopperCharge {
            primary,
            secondary: Some(sec),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn observe(
        &self,
        world: &PhysicsWorld,
        feedstock: &[LooseWood],
        ore_boulders: &std::collections::BTreeSet<PhysicsId>,
        salvage_ingots: &std::collections::BTreeMap<PhysicsId, super::salvage::SalvageIngot>,
        active_recipe: Option<FoundryRecipe>,
        pad_pose: Option<(Vec2, Vec2, Vec2)>,
        deck_half: Vec2,
    ) -> Option<FoundryObservation> {
        let pose = world.motion(self.hearth.timber.body)?;
        let anchored = self.anchored(world);
        let anchoring = !anchored && self.anchoring_elapsed > 0.0;
        let smelting = anchored && self.smelt_elapsed > 0.0;
        let progress = if anchoring {
            (self.anchoring_elapsed / FOUNDRY_ANCHOR_SECONDS).clamp(0.0, 1.0)
        } else if smelting {
            (self.smelt_elapsed / FOUNDRY_SMELT_SECONDS).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (ore_ready, bed_clear, anchor_target) =
            if let Some((pad_origin, pad_up, pad_right)) = pad_pose {
                let charge = active_recipe.and_then(|recipe| {
                    self.hopper_feedstock(
                        world,
                        feedstock,
                        ore_boulders,
                        salvage_ingots,
                        recipe.output_mass(),
                        pad_up,
                    )
                });
                let foundry_id = self.hearth.timber.body.entity;
                let clear = active_recipe.is_some_and(|recipe| {
                    Self::casting_bed_clear(
                        world, foundry_id, recipe, charge, pad_origin, pad_up, pad_right, deck_half,
                    )
                });
                let target = (!anchored).then_some(pad_origin + pad_right * FOUNDRY_X);
                (charge.is_some(), clear, target)
            } else {
                (false, false, None)
            };
        Some(FoundryObservation {
            position: pose.position,
            angle: pose.angle,
            anchored,
            anchoring,
            smelting,
            progress,
            active_recipe,
            ore_ready,
            bed_clear,
            casts_completed: self.casts_completed,
            minerals_smelted: self.minerals_smelted,
            cast_flash: f32::from(self.cast_flash_ticks) / 30.0,
            hand: self.hand,
            anchor_target,
        })
    }

    /// Advance either bedrock anchoring (`1.0 s`) or ore induction smelting
    /// (`1.5 s`, draining suit energy) while the pilot holds `J / RB` grounded,
    /// steady, and empty-handed. Returns `(handled, Option<CastRequest>)`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step_control(
        &mut self,
        physics: &mut physics::SpacewarsPhysics,
        body: &mut SpacelingAssembly,
        planet_index: usize,
        planet_body: BodyId,
        feedstock: &[LooseWood],
        ore_boulders: &std::collections::BTreeSet<PhysicsId>,
        salvage_ingots: &std::collections::BTreeMap<PhysicsId, super::salvage::SalvageIngot>,
        active_recipe: Option<FoundryRecipe>,
        pad_origin: Vec2,
        pad_up: Vec2,
        pad_right: Vec2,
        deck_half: Vec2,
        allow_repair: bool,
        dt: f32,
    ) -> (bool, Option<CastRequest>) {
        let foundry_id = self.hearth.timber.body.entity;
        let Some(suit) = body.snapshot(&physics.world) else {
            self.reset_work();
            return (false, None);
        };
        if !suit.grounded()
            || suit.needs_get_up()
            || suit.relative_speed.abs() > 0.20
            || body.grip(&physics.world).is_some()
        {
            self.reset_work();
            return (false, None);
        }
        let Some(hearth_pose) = physics.world.motion(self.hearth.timber.body) else {
            self.reset_work();
            return (false, None);
        };
        let dist = suit.motion.position.distance_to(hearth_pose.position);

        // Phase 1: Bolt the unanchored foundry hearth into surviving bedrock.
        if !self.anchored(&physics.world) {
            let on_hearth = suit
                .support
                .is_some_and(|s| s.collider.entity == foundry_id);
            if !on_hearth && dist > 1.45 {
                self.reset_work();
                return (false, None);
            }
            if Vec2::Y.rotate_radians(hearth_pose.angle).dot(pad_up) < 0.985 {
                self.reset_work();
                return (false, None);
            }
            // Verify solid surviving bedrock directly under BOTH cribbing shoes
            // before allowing a structural HULL anchor bolt. Under repair mode
            // (live combat), fall back to the hearth's actual resting footprint
            // if an orbital strike nudged it off its original mark.
            // On compact curved Planetary Start worlds (down to R ≈ 15 m),
            // cribbed foundry shoes at `FOUNDRY_X ± 0.55` (`-6.05 m`) naturally
            // drop up to `~1.4–2.2 m` below `pad_origin`; match
            // `insert_cribbed_sill`'s `2.20 m` shoe-drop envelope when
            // `allow_repair` (Planetary Start) is enabled while keeping
            // standalone `heavy_launch` tests at the exact `1.25 m` cap.
            let (ray_len, max_drop) = if allow_repair {
                (2.8, 2.25)
            } else {
                (2.0, 1.25)
            };
            let primary_hit = {
                let shoe_hits: [Option<_>; 2] = self.shoe_xs.map(|sx| {
                    let probe = pad_origin + pad_right * sx + pad_up * 0.05;
                    super::heavy_launch::bedrock_support_ray(
                        physics,
                        planet_index,
                        probe,
                        pad_up,
                        pad_right,
                        ray_len,
                        max_drop,
                        Some(foundry_id),
                    )
                });
                let center_probe = pad_origin + pad_right * FOUNDRY_X + pad_up * 0.05;
                let center_hit = super::heavy_launch::bedrock_support_ray(
                    physics,
                    planet_index,
                    center_probe,
                    pad_up,
                    pad_right,
                    ray_len,
                    max_drop,
                    Some(foundry_id),
                );
                if shoe_hits[0].is_some() && shoe_hits[1].is_some() {
                    center_hit
                } else {
                    None
                }
            };
            let hit = primary_hit.or_else(|| {
                if !allow_repair {
                    return None;
                }
                let center = hearth_pose.position - pad_up * FOUNDRY_HALF.y;
                let left = super::heavy_launch::bedrock_support_ray(
                    physics,
                    planet_index,
                    center - pad_right * 0.55 + pad_up * 0.05,
                    pad_up,
                    pad_right,
                    ray_len,
                    max_drop,
                    Some(foundry_id),
                );
                let right = super::heavy_launch::bedrock_support_ray(
                    physics,
                    planet_index,
                    center + pad_right * 0.55 + pad_up * 0.05,
                    pad_up,
                    pad_right,
                    ray_len,
                    max_drop,
                    Some(foundry_id),
                );
                if left.is_none() || right.is_none() {
                    return None;
                }
                super::heavy_launch::bedrock_support_ray(
                    physics,
                    planet_index,
                    center + pad_up * 0.05,
                    pad_up,
                    pad_right,
                    ray_len,
                    max_drop,
                    Some(foundry_id),
                )
            });
            let Some(hit) = hit else {
                self.reset_work();
                return (false, None);
            };
            self.smelt_elapsed = 0.0;
            self.smelt_charge = None;
            self.smelt_recipe = None;
            self.anchoring_elapsed += dt;
            self.hand = Some(suit.motion.position - pad_up * 0.35);
            if self.anchoring_elapsed >= FOUNDRY_ANCHOR_SECONDS {
                let foot = self.hearth.foot;
                if allow_repair
                    && physics
                        .world
                        .connection(foot)
                        .is_some_and(|c| c.failure.is_some())
                {
                    let _ = physics.world.remove_connection(foot);
                }
                let orbiting = physics
                    .world
                    .motion(planet_body)
                    .is_some_and(|m| m.linear_velocity.length_squared() > 1e-4);
                let beam_width = if orbiting { 0.85 } else { 0.45 };
                if physics
                    .world
                    .insert_connection(
                        foot,
                        ConnectionSpec {
                            root_body: planet_body,
                            body: self.hearth.timber.body,
                            root: hit.point,
                            axis: pad_up,
                            connection: Connection::new(
                                HULL,
                                Beam::new(beam_width, beam_width, SILL_TOP),
                            )
                            .expect("valid foundry anchor beam"),
                            bends: false,
                        },
                    )
                    .is_ok()
                {
                    self.hearth.support = hit.collider;
                }
                self.reset_work();
            }
            return (true, None);
        }

        // Phase 2: Anchored foundry smelting (`1.5 s` induction pour).
        self.anchoring_elapsed = 0.0;
        let Some(recipe) = active_recipe else {
            self.reset_work();
            return (false, None);
        };
        if dist > FOUNDRY_REACH_RANGE || body.energy() < FOUNDRY_MIN_SUIT_ENERGY {
            self.reset_work();
            return (false, None);
        }
        let Some(charge) = self.hopper_feedstock(
            &physics.world,
            feedstock,
            ore_boulders,
            salvage_ingots,
            recipe.output_mass(),
            pad_up,
        ) else {
            self.reset_work();
            return (false, None);
        };
        if !Self::casting_bed_clear(
            &physics.world,
            foundry_id,
            recipe,
            Some(charge),
            pad_origin,
            pad_up,
            pad_right,
            deck_half,
        ) {
            self.reset_work();
            return (false, None);
        }

        if self.smelt_charge != Some(charge) || self.smelt_recipe != Some(recipe) {
            self.smelt_charge = Some(charge);
            self.smelt_recipe = Some(recipe);
            self.smelt_elapsed = 0.0;
        }
        self.smelt_elapsed += dt;
        // Real induction power draw from the suit's unified energy pool.
        let next_energy = (body.energy() - FOUNDRY_INDUCTION_DRAIN_PER_SEC * dt).max(0.0);
        let _ = body.equip_jetpack(next_energy);
        self.hand = Some(hearth_pose.position + pad_up * (FOUNDRY_HALF.y + 0.24));

        if self.smelt_elapsed >= FOUNDRY_SMELT_SECONDS {
            let shifted =
                Self::shifted_hearth_top(&physics.world, foundry_id, pad_origin, pad_up, pad_right);
            let (position, angle, _) =
                Self::casting_geometry(recipe, pad_origin, shifted, pad_up, pad_right, deck_half);
            self.reset_work();
            self.casts_completed = self.casts_completed.saturating_add(1);
            self.cast_flash_ticks = 30;
            return (
                true,
                Some(CastRequest {
                    consumed: charge,
                    recipe,
                    position,
                    angle,
                }),
            );
        }
        (true, None)
    }
}
