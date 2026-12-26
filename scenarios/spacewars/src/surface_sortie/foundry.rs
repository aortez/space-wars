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

use super::heavy_launch::{SCRATCH_PIER_HALF, SILL_TOP};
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
pub(crate) const FOUNDRY_ANCHOR_SECONDS: f32 = 1.0;
pub(crate) const FOUNDRY_SMELT_SECONDS: f32 = 1.5;
/// Induction power draw from the suit's unified energy pool during smelting
/// (`0.45 / s` vs `0.25 / s` grounded recharge -> net `-0.20 / s`, `-30%` over
/// a `1.5 s` cast).
pub(crate) const FOUNDRY_INDUCTION_DRAIN_PER_SEC: f32 = 0.45;
pub(crate) const FOUNDRY_MIN_SUIT_ENERGY: f32 = 0.15;
pub(crate) const FOUNDRY_HOPPER_RANGE: f32 = 1.15;
pub(crate) const FOUNDRY_REACH_RANGE: f32 = 2.15;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FoundryRecipe {
    FrontPier,
    RearPier,
    TrussDeck,
    HeavyTank,
}

impl FoundryRecipe {
    pub const fn all() -> [Self; 4] {
        [
            Self::FrontPier,
            Self::RearPier,
            Self::TrussDeck,
            Self::HeavyTank,
        ]
    }

    pub const fn next(self) -> Self {
        match self {
            Self::FrontPier => Self::RearPier,
            Self::RearPier => Self::TrussDeck,
            Self::TrussDeck => Self::HeavyTank,
            Self::HeavyTank => Self::FrontPier,
        }
    }

    /// Required input ore boulder mass in tonnes (`75.0 kg`).
    pub const fn input_mass(self) -> f32 {
        0.075
    }

    /// Cast hardware mass in tonnes (strictly `<= input_mass`, remainder slag).
    pub const fn output_mass(self) -> f32 {
        match self {
            Self::FrontPier | Self::RearPier | Self::TrussDeck => 0.072,
            Self::HeavyTank => TankSpec::HEAVY.dry_mass,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::FrontPier => "Front crib pier (72 kg)",
            Self::RearPier => "Rear crib pier (72 kg)",
            Self::TrussDeck => "3.1 m alloy truss deck (72 kg)",
            Self::HeavyTank => "Heavy propellant tank (45 kg)",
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
    pub cast_flash: f32,
    pub hand: Option<Vec2>,
    pub anchor_target: Option<Vec2>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct CastRequest {
    pub boulder_index: usize,
    pub boulder_id: PhysicsId,
    pub recipe: FoundryRecipe,
    pub position: Vec2,
    pub angle: f32,
}

#[derive(Debug, Clone)]
pub(crate) struct FieldFoundry {
    pub(crate) hearth: TimberPeg,
    pub(crate) shoe_xs: [f32; 2],
    pub(crate) selected_recipe: Option<FoundryRecipe>,
    pub(crate) anchoring_elapsed: f32,
    pub(crate) smelt_elapsed: f32,
    pub(crate) smelt_boulder: Option<PhysicsId>,
    pub(crate) smelt_recipe: Option<FoundryRecipe>,
    pub(crate) hand: Option<Vec2>,
    pub(crate) casts_completed: u32,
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
            smelt_boulder: None,
            smelt_recipe: None,
            hand: None,
            casts_completed: 0,
            cast_flash_ticks: 0,
        }
    }

    pub(crate) fn anchored(&self, world: &PhysicsWorld) -> bool {
        self.hearth.anchored(world)
    }

    pub(crate) fn reset_work(&mut self) {
        self.anchoring_elapsed = 0.0;
        self.smelt_elapsed = 0.0;
        self.smelt_boulder = None;
        self.smelt_recipe = None;
        self.hand = None;
    }

    pub(crate) fn tick_flash(&mut self) {
        self.cast_flash_ticks = self.cast_flash_ticks.saturating_sub(1);
    }

    pub(crate) fn cycle_recipe(&mut self, fallback: FoundryRecipe) -> FoundryRecipe {
        let next = self.selected_recipe.unwrap_or(fallback).next();
        self.selected_recipe = Some(next);
        self.smelt_elapsed = 0.0;
        self.smelt_boulder = None;
        self.smelt_recipe = None;
        next
    }

    /// World position, orientation angle, and half-extents of a freshly cast
    /// part resting directly atop the foundry hearth slab.
    pub(crate) fn casting_geometry(
        recipe: FoundryRecipe,
        pad_origin: Vec2,
        pad_up: Vec2,
        pad_right: Vec2,
        deck_half: Vec2,
    ) -> (Vec2, f32, Vec2) {
        let pad_angle = rotation_for_direction(pad_up);
        let upright_angle = libm::atan2f(pad_up.y, pad_up.x);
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
        }
    }

    /// Verify that the physical volume where the cast part will appear is free
    /// of obstructions (excluding only the hearth itself and the consumed ore
    /// boulder — never excluding the pilot or previously cast hardware).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn casting_bed_clear(
        world: &PhysicsWorld,
        foundry_id: PhysicsId,
        recipe: FoundryRecipe,
        boulder: Option<PhysicsId>,
        pad_origin: Vec2,
        pad_up: Vec2,
        pad_right: Vec2,
        deck_half: Vec2,
    ) -> bool {
        let (pos, angle, half) =
            Self::casting_geometry(recipe, pad_origin, pad_up, pad_right, deck_half);
        let shrink = Vec2::new((half.x - 0.012).max(0.05), (half.y - 0.012).max(0.05));
        if let Some(id) = boulder {
            world.current_cuboid_is_clear(
                pos,
                angle,
                shrink,
                CollisionGroups::ALL,
                &[foundry_id, id],
            )
        } else {
            world.current_cuboid_is_clear(pos, angle, shrink, CollisionGroups::ALL, &[foundry_id])
        }
    }

    /// Find the closest eligible dynamic unjointed `75 kg` mined ore boulder
    /// staged steady on or right beside the foundry crucible hearth.
    pub(crate) fn hopper_ore_boulder(
        &self,
        world: &PhysicsWorld,
        feedstock: &[LooseWood],
        ore_boulders: &std::collections::BTreeSet<PhysicsId>,
        min_mass: f32,
        pad_up: Vec2,
    ) -> Option<(usize, PhysicsId, Vec2)> {
        let hearth_pose = world.motion(self.hearth.timber.body)?;
        let crucible = hearth_pose.position + pad_up * (FOUNDRY_HALF.y + 0.22);
        let mut best: Option<(usize, PhysicsId, f32, Vec2)> = None;
        for (index, piece) in feedstock.iter().enumerate() {
            let entity = piece.body.entity;
            if !ore_boulders.contains(&entity)
                || world.body_kind(piece.body) != Some(BodyKind::Dynamic)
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
            let Some(b_vel) = world.velocity_at_point(piece.body, pose.position) else {
                continue;
            };
            let Some(h_vel) = world.velocity_at_point(self.hearth.timber.body, pose.position)
            else {
                continue;
            };
            if (b_vel - h_vel).length() > 0.22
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

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn observe(
        &self,
        world: &PhysicsWorld,
        feedstock: &[LooseWood],
        ore_boulders: &std::collections::BTreeSet<PhysicsId>,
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
                let boulder = active_recipe.and_then(|recipe| {
                    self.hopper_ore_boulder(
                        world,
                        feedstock,
                        ore_boulders,
                        recipe.output_mass(),
                        pad_up,
                    )
                });
                let foundry_id = self.hearth.timber.body.entity;
                let clear = active_recipe.is_some_and(|recipe| {
                    Self::casting_bed_clear(
                        world,
                        foundry_id,
                        recipe,
                        boulder.map(|(_, id, _)| id),
                        pad_origin,
                        pad_up,
                        pad_right,
                        deck_half,
                    )
                });
                let target = (!anchored).then_some(pad_origin + pad_right * FOUNDRY_X);
                (boulder.is_some(), clear, target)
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
        active_recipe: Option<FoundryRecipe>,
        pad_origin: Vec2,
        pad_up: Vec2,
        pad_right: Vec2,
        deck_half: Vec2,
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
            // before allowing a structural HULL anchor bolt.
            let shoe_hits: [Option<_>; 2] = self.shoe_xs.map(|sx| {
                let probe = pad_origin + pad_right * sx + pad_up * 0.05;
                super::heavy_launch::bedrock_support_ray(
                    physics,
                    planet_index,
                    probe,
                    pad_up,
                    pad_right,
                    2.0,
                    1.25,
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
                2.0,
                1.25,
                Some(foundry_id),
            );
            if shoe_hits[0].is_none() || shoe_hits[1].is_none() || center_hit.is_none() {
                self.reset_work();
                return (false, None);
            }
            let hit = center_hit.unwrap();
            self.smelt_elapsed = 0.0;
            self.smelt_boulder = None;
            self.smelt_recipe = None;
            self.anchoring_elapsed += dt;
            self.hand = Some(suit.motion.position - pad_up * 0.35);
            if self.anchoring_elapsed >= FOUNDRY_ANCHOR_SECONDS {
                let foot = self.hearth.foot;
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
        let Some((boulder_index, boulder_id, _boulder_pos)) = self.hopper_ore_boulder(
            &physics.world,
            feedstock,
            ore_boulders,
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
            Some(boulder_id),
            pad_origin,
            pad_up,
            pad_right,
            deck_half,
        ) {
            self.reset_work();
            return (false, None);
        }

        if self.smelt_boulder != Some(boulder_id) || self.smelt_recipe != Some(recipe) {
            self.smelt_boulder = Some(boulder_id);
            self.smelt_recipe = Some(recipe);
            self.smelt_elapsed = 0.0;
        }
        self.smelt_elapsed += dt;
        // Real induction power draw from the suit's unified energy pool.
        let next_energy = (body.energy() - FOUNDRY_INDUCTION_DRAIN_PER_SEC * dt).max(0.0);
        let _ = body.equip_jetpack(next_energy);
        self.hand = Some(hearth_pose.position + pad_up * (FOUNDRY_HALF.y + 0.24));

        if self.smelt_elapsed >= FOUNDRY_SMELT_SECONDS {
            let (position, angle, _) =
                Self::casting_geometry(recipe, pad_origin, pad_up, pad_right, deck_half);
            self.reset_work();
            self.casts_completed = self.casts_completed.saturating_add(1);
            self.cast_flash_ticks = 30;
            return (
                true,
                Some(CastRequest {
                    boulder_index,
                    boulder_id,
                    recipe,
                    position,
                    angle,
                }),
            );
        }
        (true, None)
    }
}
