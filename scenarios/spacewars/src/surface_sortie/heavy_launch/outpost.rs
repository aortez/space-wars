//! Multi-planet forward Field Foundry outposts and landed-ship field service
//! for Spacewars Planetary Start (`Settings -> Start: Planetary`).
//!
//! Answers *"what can the spaceling do tomorrow because of what it built
//! today?"* across an entire multi-planet solar system without violating One
//! World Scale or physical honesty:
//!
//! 1. **Landed starship field service & hull repair:** Any friendly
//!    `ShipForm::Ship` that lands within [`FOUNDRY_REPAIR_RANGE`] (`24 m`) of
//!    an anchored friendly `FieldFoundry` (homeworld or forward outpost) on a
//!    non-hostile planet restocks its single onboard Forward Foundry Kit and
//!    repairs hull armor at [`FOUNDRY_REPAIR_RATE`] (`6 HP/s`), or
//!    [`FOUNDRY_BASE_REPAIR_RATE`] (`12 HP/s`) when an operational friendly
//!    `Base` on that planet supplies real base energy (`0.5` energy/HP).
//!    Cratering or unbolting the foundry immediately cuts service.
//! 2. **Forward Field Foundry Outposts (`ForwardOutpost`):** Once a seat has
//!    achieved spaceflight (`boarded_once`) and claimed another planet, a pilot
//!    on foot beside its landed starship (with `outpost_kit_loaded == true`)
//!    can hold `J / RB` for [`OUTPOST_DEPLOY_SECONDS`] (`1.5 s`) over dry solid
//!    bedrock clear of bases and water to unpack and bolt a real `FieldFoundry`
//!    hearth onto that planet. Using the planet's natural golden `ORE` vein,
//!    the pilot can smelt a `130 m` anti-air [`DefenseTurret`], an overhead
//!    `140 HP` [`FoundryCanopy`], or `+25` [`FoundryRecipe::MineralIngot`] base
//!    minerals—and unlock `2x` (`4 s`) ship rebuilds and forward hull repairs
//!    right on the contested frontier.
//! 3. **Canonical autonomous builder (`ForwardOutpostBuilder`):** Drives a
//!    spaceling on foot using ordinary `SurfaceSortieAction` +
//!    `SurfaceMiningAction` inputs to deploy a forward foundry, quarry a real
//!    `75 kg` golden `ORE` boulder, smelt a forward `DefenseTurret`, carry it
//!    onto solid bedrock, and drive its `HULL` anchor.

use super::super::foundry::{
    FOUNDRY_HALF, FOUNDRY_MINERAL_INGOT_UNITS, FOUNDRY_REACH_RANGE, FOUNDRY_X, FieldFoundry,
    FoundryObservation, FoundryRecipe,
};
use super::defense::{self, CanopyObservation, DefenseTurret, FoundryCanopy, TurretObservation};
use super::*;
use crate::bases;
use engine_material::{Beam, Connection, HULL};
use engine_rapier::{
    spaceling::joinery::TimberPeg,
    tree::LooseWood,
    world::{CollisionGroups, ConnectionSpec, JointId, JointRole, PhysicsId},
};

/// Maximum distance from an anchored friendly `FieldFoundry` hearth within
/// which a landed friendly starship receives field hull repair and restocks
/// its Forward Foundry Kit.
pub const FOUNDRY_REPAIR_RANGE: f32 = 24.0;
/// Standalone anchored `FieldFoundry` hull repair rate (HP/s, `6%/s`).
pub const FOUNDRY_REPAIR_RATE: f32 = 6.0;
/// Base-energy-boosted anchored `FieldFoundry` hull repair rate (HP/s, `12%/s`).
pub const FOUNDRY_BASE_REPAIR_RATE: f32 = 12.0;
/// Base energy debited per restored ship hull HP when boosted by a live Base.
pub const BASE_REPAIR_ENERGY_PER_HP: f64 = 0.5;
/// Maximum distance from a landed starship to unpack its Forward Foundry Kit.
pub const OUTPOST_SHIP_RANGE: f32 = 16.0;
/// Hold time (`J / RB`) to unpack and bedrock-bolt a Forward Field Foundry.
pub const OUTPOST_DEPLOY_SECONDS: f32 = 1.5;
/// Maximum total forward outposts across a multi-planet match.
pub const MAX_FORWARD_OUTPOSTS: usize = 8;
/// Maximum total `75 kg` golden `ORE` boulders calvable per forward outpost.
const MAX_TOTAL_OUTPOST_ORE: u32 = 24;
/// Deterministic `PhysicsId` base for forward outposts (`45_000..45_255`).
const FORWARD_OUTPOST_ID_BASE: u64 = 45_000;
const FORWARD_OUTPOST_ID_STRIDE: u64 = 32;

/// Non-colliding physics entity ID block for one deployed [`ForwardOutpost`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OutpostSiteIds {
    pub(crate) foundry: PhysicsId,
    pub(crate) foundry_canopy: PhysicsId,
    pub(crate) defense_turret: PhysicsId,
    pub(crate) ore_boulder_base: u64,
}

impl OutpostSiteIds {
    pub(crate) fn for_slot(slot: usize) -> Self {
        let base = FORWARD_OUTPOST_ID_BASE + (slot as u64) * FORWARD_OUTPOST_ID_STRIDE;
        Self {
            foundry: PhysicsId::new(base),
            foundry_canopy: PhysicsId::new(base + 1),
            defense_turret: PhysicsId::new(base + 2),
            ore_boulder_base: base + 4,
        }
    }
}

/// Read-only status of live landed-starship field service at a friendly
/// anchored `FieldFoundry`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct FieldRepairObservation {
    pub active: bool,
    pub planet: usize,
    pub foundry_position: Vec2,
    pub ship_position: Vec2,
    pub rate_per_second: f32,
    pub base_boosted: bool,
    pub health: f32,
    pub max_health: f32,
    pub restored_this_step: f32,
    pub kit_loaded: bool,
}

/// Read-only status of unpacking a Forward Field Foundry on a claimed planet.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ForwardOutpostDeployObservation {
    pub eligible: bool,
    pub can_deploy: bool,
    pub deploying: bool,
    pub progress: f32,
    pub kit_loaded: bool,
    pub planet: Option<usize>,
    pub preview_origin: Option<Vec2>,
    pub preview_up: Option<Vec2>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked_reason: Option<&'static str>,
}

/// Read-only snapshot of one deployed [`ForwardOutpost`] for HUD, minimap,
/// and world rendering.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ForwardOutpostObservation {
    pub owner: usize,
    pub planet: usize,
    pub slot: usize,
    pub pad_origin: Vec2,
    pub pad_up: Vec2,
    pub foundry: FoundryObservation,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub canopy: Option<CanopyObservation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turret: Option<TurretObservation>,
    pub ore_cells_mined: u32,
    pub ore_boulders_live: usize,
    pub base_operational: bool,
    pub base_waiting_minerals: bool,
    pub stronghold: bool,
}

/// One live player- or bot-deployed Forward Field Foundry complex on a claimed
/// non-home planet in a Spacewars Planetary Start match.
#[derive(Debug, Clone)]
pub(crate) struct ForwardOutpost {
    pub(crate) owner: usize,
    pub(crate) planet: usize,
    pub(crate) slot: usize,
    pub(crate) ids: OutpostSiteIds,
    pub(crate) surface_radius: f32,
    pub(crate) pad_local_origin: Vec2,
    pub(crate) pad_local_up: Vec2,
    /// Horizontal offset from hearth center (`±1.42 m`) on intact bedrock right
    /// outside the `FoundryCanopy` eave for anchoring a cast `DefenseTurret`.
    pub(crate) turret_offset_x: f32,
    pub(crate) foundry: FieldFoundry,
    pub(crate) canopy: Option<FoundryCanopy>,
    pub(crate) turret: Option<DefenseTurret>,
    pub(crate) feedstock: Vec<LooseWood>,
    pub(crate) ore_boulders: std::collections::BTreeSet<PhysicsId>,
    pub(crate) mined_ore_cells: u32,
    pub(crate) total_ore_cells_mined: u32,
    pub(crate) ore_spawned_total: u32,
}

impl ForwardOutpost {
    pub(crate) fn pad_pose(&self, frame: motion::SurfaceFrame) -> (Vec2, Vec2, Vec2) {
        let up = self.pad_local_up.rotate_radians(frame.angle).normalized();
        let right = Vec2::new(up.y, -up.x);
        let origin = frame.position + self.pad_local_origin.rotate_radians(frame.angle);
        (origin, up, right)
    }

    pub(crate) fn active_recipe(
        &self,
        world: &PhysicsWorld,
        base_needs_minerals: bool,
    ) -> Option<FoundryRecipe> {
        if let Some(selected) = self.foundry.selected_recipe
            && matches!(
                selected,
                FoundryRecipe::DefenseTurret
                    | FoundryRecipe::FoundryCanopy
                    | FoundryRecipe::MineralIngot
            )
        {
            return Some(selected);
        }
        if self
            .turret
            .as_ref()
            .is_none_or(|t| world.motion(t.body.body).is_none())
        {
            return Some(FoundryRecipe::DefenseTurret);
        }
        if self
            .canopy
            .as_ref()
            .is_none_or(|c| world.motion(c.body.body).is_none())
        {
            return Some(FoundryRecipe::FoundryCanopy);
        }
        base_needs_minerals.then_some(FoundryRecipe::MineralIngot)
    }

    pub(crate) fn turret_anchor_world(&self, frame: motion::SurfaceFrame) -> Vec2 {
        let (pad_origin, pad_up, pad_right) = self.pad_pose(frame);
        let hearth_surface = pad_origin + pad_right * FOUNDRY_X;
        let dx = self.turret_offset_x;
        let drop = (dx * dx) / (2.0 * self.surface_radius.max(10.0));
        hearth_surface + pad_right * dx + pad_up * (-drop + defense::TURRET_HALF.y)
    }

    pub(crate) fn observe(
        &self,
        physics: &physics::SpacewarsPhysics,
        salvage_ingots: &std::collections::BTreeMap<PhysicsId, super::super::salvage::SalvageIngot>,
        frame: motion::SurfaceFrame,
        base_operational: bool,
        base_needs_minerals: bool,
        base_waiting_minerals: bool,
    ) -> Option<ForwardOutpostObservation> {
        let world = &physics.world;
        let pad_pose = self.pad_pose(frame);
        let active_recipe = self.active_recipe(world, base_needs_minerals);
        let deck_half = Vec2::new(1.55, 0.12);
        let foundry = self.foundry.observe(
            world,
            &self.feedstock,
            &self.ore_boulders,
            salvage_ingots,
            active_recipe,
            Some(pad_pose),
            deck_half,
        )?;
        let canopy = self
            .canopy
            .as_ref()
            .and_then(|c| c.observe(world, foundry.anchored));
        let mut turret = self.turret.as_ref().and_then(|t| {
            t.observe(
                physics,
                self.planet,
                frame,
                self.ids.foundry,
                Some(pad_pose),
                self.surface_radius,
            )
        });
        if let Some(t) = turret.as_mut()
            && !t.anchored
        {
            t.anchor_target = Some(self.turret_anchor_world(frame));
        }
        let stronghold = foundry.anchored
            && turret.is_some_and(|t| t.anchored)
            && canopy.is_some_and(|c| c.anchored);
        Some(ForwardOutpostObservation {
            owner: self.owner,
            planet: self.planet,
            slot: self.slot,
            pad_origin: pad_pose.0,
            pad_up: pad_pose.1,
            foundry,
            canopy,
            turret,
            ore_cells_mined: self.total_ore_cells_mined,
            ore_boulders_live: self.feedstock.len(),
            base_operational,
            base_waiting_minerals,
            stronghold,
        })
    }
}

#[derive(Debug, Clone, Copy)]
struct DeployPlacement {
    planet: usize,
    hearth_surface: Vec2,
    pad_up: Vec2,
    pad_right: Vec2,
    shoe_drops: [f32; 2],
    support_collider: ColliderId,
    turret_offset_x: f32,
}

/// Pure terrain-grid radial scan along `local_up` returning the outermost solid
/// surface radius `(r, coord)` without depending on Rapier query freshness.
fn terrain_surface_along(
    terrain: &crate::terrain::PlanetTerrain,
    planet_radius: f32,
    local_up: Vec2,
) -> Option<(f32, engine_terrain::CellCoord)> {
    let top_r = planet_radius * 1.18 + 2.0;
    let bot_r = (planet_radius * 0.55).max(2.0);
    let mut r = top_r;
    while r >= bot_r {
        if let Some(coord) = terrain.field.local_to_cell(local_up * r)
            && terrain
                .field
                .cell(coord)
                .is_some_and(|cell| cell.material != engine_terrain::MaterialId::VOID)
        {
            return Some((r, coord));
        }
        r -= 0.45;
    }
    None
}

impl SurfaceSortieState {
    /// Ensure a non-homeworld planet in a Planetary Start match has a natural
    /// exposed dry golden `ORE` (`MaterialId(2)`) deposit clear of seeded lakes
    /// so any orbital pilot who claims the planet can mine it honestly without
    /// altering terrain geometry or `removed_cells`.
    pub(super) fn ensure_planetary_ore_deposit(&mut self, planet_index: usize) {
        let Some(planet) = self.world.planets.get(planet_index).copied() else {
            return;
        };
        let frame = self.planet_frame(planet_index);
        let mut existing_seam_local = None;
        if let Some(terrain) = self.world.terrain.planets.get(&planet_index) {
            // Require a genuine wide contiguous dry ORE vein (>= 12 exposed
            // cells across a ~16 m shelf) so even if a planetary Base spawns
            // beside the flag, rich exposed ORE stays within a few meters.
            for step in 0..72usize {
                let theta = (step as f32) * core::f32::consts::TAU / 72.0;
                let up = Vec2::new(libm::cosf(theta), libm::sinf(theta));
                let right = Vec2::new(up.y, -up.x);
                let mut cluster = 0usize;
                for xi in -9_i32..=9_i32 {
                    let x = (xi as f32) * 0.85;
                    let sample_up = (up * planet.radius + right * x).normalized();
                    let local_up = sample_up.rotate_radians(-frame.angle);
                    let Some((hit_r, coord)) =
                        terrain_surface_along(terrain, planet.radius, local_up)
                    else {
                        continue;
                    };
                    let hit_world = frame.position + sample_up * hit_r;
                    if self.world.is_world_point_wet(planet_index, hit_world, 0.35) {
                        continue;
                    }
                    if terrain
                        .field
                        .cell(coord)
                        .is_some_and(|cell| cell.material == crate::terrain::ORE)
                    {
                        cluster += 1;
                    }
                }
                if cluster >= 12 {
                    let local_up = up.rotate_radians(-frame.angle);
                    existing_seam_local = Some(libm::atan2f(local_up.y, local_up.x));
                    break;
                }
            }
        }
        if let Some(local_theta) = existing_seam_local {
            self.world
                .terrain
                .planetary_ore_seams
                .retain(|(p, _)| *p != planet_index);
            self.world
                .terrain
                .planetary_ore_seams
                .push((planet_index, local_theta));
            return;
        }
        // Pick the best dry solid shelf around the planet and enrich a natural
        // ~9 m golden ORE seam into existing bedrock cells.
        let mut chosen_up = None;
        if let Some(terrain) = self.world.terrain.planets.get(&planet_index) {
            for allow_water in [false, true] {
                for step in 0..72usize {
                    let theta = (step as f32) * core::f32::consts::TAU / 72.0;
                    let up = Vec2::new(libm::cosf(theta), libm::sinf(theta));
                    let right = Vec2::new(up.y, -up.x);
                    let mut ok = true;
                    for x in [-4.5_f32, -2.5, 0.0, 2.5, 4.5] {
                        let sample_up = (up * planet.radius + right * x).normalized();
                        let local_up = sample_up.rotate_radians(-frame.angle);
                        let Some((hit_r, _)) =
                            terrain_surface_along(terrain, planet.radius, local_up)
                        else {
                            ok = false;
                            break;
                        };
                        let hit_world = frame.position + sample_up * hit_r;
                        if !allow_water
                            && self.world.is_world_point_wet(planet_index, hit_world, 0.45)
                        {
                            ok = false;
                            break;
                        }
                    }
                    if ok {
                        chosen_up = Some(up);
                        break;
                    }
                }
                if chosen_up.is_some() {
                    break;
                }
            }
        }
        let Some(pad_up) = chosen_up else {
            return;
        };
        let right = Vec2::new(pad_up.y, -pad_up.x);
        let mut vein_coords = Vec::new();
        if let Some(terrain) = self.world.terrain.planets.get(&planet_index) {
            for xi in 0..=32usize {
                let x = -8.0 + (xi as f32) * (16.0 / 32.0);
                let sample_up = (pad_up * planet.radius + right * x).normalized();
                let sample_local_up = sample_up.rotate_radians(-frame.angle);
                let Some((hit_r, _)) =
                    terrain_surface_along(terrain, planet.radius, sample_local_up)
                else {
                    continue;
                };
                for d in 0..=5usize {
                    let sample = sample_local_up * (hit_r - 0.15 - (d as f32) * 0.65);
                    if let Some(coord) = terrain.field.local_to_cell(sample)
                        && terrain
                            .field
                            .cell(coord)
                            .is_some_and(|cell| cell.material != engine_terrain::MaterialId::VOID)
                    {
                        vein_coords.push(coord);
                    }
                }
            }
        }
        if !vein_coords.is_empty()
            && let Some(planet_terrain) = self.world.terrain.planets.get_mut(&planet_index)
        {
            let _ = planet_terrain
                .field
                .replace_material(&vein_coords, crate::terrain::ORE);
            crate::terrain::refresh_planet_terrain(&mut self.world, planet_index);
            let local_up = pad_up.rotate_radians(-frame.angle);
            let local_theta = libm::atan2f(local_up.y, local_up.x);
            self.world
                .terrain
                .planetary_ore_seams
                .retain(|(p, _)| *p != planet_index);
            self.world
                .terrain
                .planetary_ore_seams
                .push((planet_index, local_theta));
        }
    }

    /// Honestly scout a dry, gentle-slope bedrock landing spot on `planet`
    /// right next to either an existing friendly `ForwardOutpost` (for repair
    /// or turret completion) or the planet's live natural golden `ORE` seam.
    pub(crate) fn outpost_landing_spot(
        &self,
        planet: usize,
        player: usize,
    ) -> Option<(Vec2, Vec2)> {
        let planet_state = self.world.planets.get(planet).copied()?;
        let terrain = self.world.terrain.planets.get(&planet)?;
        let frame = self.planet_frame(planet);
        let world = &self.world.physics.world;
        let refined_radius = |local_up: Vec2| -> Option<f32> {
            let (mut lo, _) = terrain_surface_along(terrain, planet_state.radius, local_up)?;
            let mut hi = lo + 0.45;
            for _ in 0..4 {
                let mid = 0.5 * (lo + hi);
                if terrain
                    .field
                    .local_to_cell(local_up * mid)
                    .and_then(|c| terrain.field.cell(c))
                    .is_some_and(|cell| cell.material != engine_terrain::MaterialId::VOID)
                {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            Some(lo)
        };
        let base_clear = |pos: Vec2, margin: f32| {
            self.base(planet)
                .is_none_or(|b| b.motion.position.distance_to(pos) >= bases::WIDTH * 0.5 + margin)
        };
        let spot_ok = |center_up: Vec2, arc_offset: f32, base_margin: f32, max_slope_drop: f32| {
            let right = Vec2::new(center_up.y, -center_up.x);
            let sample_up = (center_up * planet_state.radius + right * arc_offset).normalized();
            let local_up = sample_up.rotate_radians(-frame.angle);
            let hit_r = refined_radius(local_up)?;
            let pos = frame.position + sample_up * hit_r;
            if self.world.is_world_point_wet(planet, pos, 0.35) || !base_clear(pos, base_margin) {
                return None;
            }
            // Verify clear of hostile forward outposts.
            if self.world.terrain.forward_outposts.iter().any(|o| {
                o.planet == planet
                    && !self.world.same_side(o.owner, player)
                    && world
                        .motion(o.foundry.hearth.timber.body)
                        .is_some_and(|m| m.position.distance_to(pos) < 6.0)
            }) {
                return None;
            }
            let s_right = Vec2::new(sample_up.y, -sample_up.x);
            let left_up = (sample_up * hit_r - s_right * 1.4).normalized();
            let right_up = (sample_up * hit_r + s_right * 1.4).normalized();
            let lr = refined_radius(left_up.rotate_radians(-frame.angle))?;
            let rr = refined_radius(right_up.rotate_radians(-frame.angle))?;
            if (lr - hit_r).abs() > max_slope_drop || (rr - hit_r).abs() > max_slope_drop {
                return None;
            }
            // Verify the entire starship footprint, both ±8 m exit hatches, and
            // ±4 m touchdown margin sit over dry, non-cliff solid ground.
            for hatch_dx in [-12.5_f32, -9.0, -5.0, 5.0, 9.0, 12.5] {
                let hatch_up = (sample_up * hit_r + s_right * hatch_dx).normalized();
                let hatch_r = refined_radius(hatch_up.rotate_radians(-frame.angle))?;
                let hatch_pos = frame.position + hatch_up * hatch_r;
                if self.world.is_world_point_wet(planet, hatch_pos, 0.55)
                    || (hatch_r - hit_r).abs() > 2.2
                {
                    return None;
                }
            }
            Some((pos, sample_up))
        };

        // 1. Existing friendly ForwardOutpost on this planet: land cleanly beside its hearth.
        if let Some(outpost) = self
            .world
            .terrain
            .forward_outposts
            .iter()
            .find(|o| o.planet == planet && self.world.same_side(o.owner, player))
        {
            let hearth_pos = world.motion(outpost.foundry.hearth.timber.body)?.position;
            let hearth_up = (hearth_pos - frame.position).normalized();
            for offset in [4.5_f32, -4.5, 6.5, -6.5, 8.5, -8.5, 3.2, -3.2] {
                if let Some(spot) = spot_ok(hearth_up, offset, 3.2, 0.90) {
                    return Some(spot);
                }
            }
            let right = Vec2::new(hearth_up.y, -hearth_up.x);
            let fallback_up = (hearth_up * planet_state.radius + right * 4.5).normalized();
            let hit_r = refined_radius(fallback_up.rotate_radians(-frame.angle))?;
            return Some((frame.position + fallback_up * hit_r, fallback_up));
        }

        // 2. Fresh colonization planet: use cached dry golden ORE seam bearing
        //    (verifying live exposed dry ORE cells remain before committing!).
        let seam_up = if let Some(&(_, local_theta)) = self
            .world
            .terrain
            .planetary_ore_seams
            .iter()
            .find(|(p, _)| *p == planet)
        {
            let world_theta = local_theta + frame.angle;
            Vec2::new(libm::cosf(world_theta), libm::sinf(world_theta))
        } else {
            let ore_world = self.nearest_ore_cell_on_planet(planet, frame.position)?;
            (ore_world - frame.position).normalized()
        };

        let seam_right = Vec2::new(seam_up.y, -seam_up.x);
        let mut live_ore_cells = 0usize;
        for xi in -10_i32..=10_i32 {
            let x = (xi as f32) * 0.9;
            let sample_up = (seam_up * planet_state.radius + seam_right * x).normalized();
            let local_up = sample_up.rotate_radians(-frame.angle);
            let Some((hit_r, _)) = terrain_surface_along(terrain, planet_state.radius, local_up)
            else {
                continue;
            };
            let world_pos = frame.position + sample_up * hit_r;
            if self.world.is_world_point_wet(planet, world_pos, 0.35) {
                continue;
            }
            let has_ore = (0..=3usize).any(|depth| {
                let sample = local_up * (hit_r - (depth as f32) * 0.45);
                terrain
                    .field
                    .local_to_cell(sample)
                    .and_then(|c| terrain.field.cell(c))
                    .is_some_and(|cell| cell.material == crate::terrain::ORE)
            });
            if has_ore {
                live_ore_cells += 1;
            }
        }
        if live_ore_cells < 3 {
            // Cached seam may have been flooded or mined out; fall back to any
            // other surviving dry ORE vein on the planet.
            if let Some(ore_world) = self.nearest_ore_cell_on_planet(planet, frame.position) {
                let alt_up = (ore_world - frame.position).normalized();
                for max_slope in [0.85_f32, 1.50] {
                    for offset in [4.5_f32, -4.5, 7.5, -7.5, 0.0, 11.0, -11.0] {
                        if let Some(spot) = spot_ok(alt_up, offset, 4.2, max_slope) {
                            return Some(spot);
                        }
                    }
                }
            }
            return None;
        }

        for max_slope in [0.85_f32, 1.50] {
            for offset in [
                5.0_f32, -5.0, 9.0, -9.0, 0.0, 13.0, -13.0, 17.0, -17.0, 22.0, -22.0,
            ] {
                if let Some(spot) = spot_ok(seam_up, offset, 4.2, max_slope) {
                    return Some(spot);
                }
            }
        }
        None
    }

    /// Resume or create an autonomous `ForwardOutpostBuilder` for `player` on
    /// `planet` when `player` is on foot with a live starship parked nearby.
    pub fn forward_outpost_controller_for(
        &self,
        player: usize,
        planet: usize,
    ) -> Option<ForwardOutpostBuilder> {
        if !self.is_planetary_start() || player >= self.pilots.len() {
            return None;
        }
        let pilot = &self.pilots[player];
        if !pilot.on_foot() {
            return None;
        }
        let ship = self.world.ships.get(pilot.vehicle.0)?;
        if ship.dead || ship.form != ShipForm::Ship {
            return None;
        }
        Some(ForwardOutpostBuilder::for_colonization(player, planet))
    }

    /// Compute one 60 Hz ordinary action packet from `ForwardOutpostBuilder`.
    pub fn forward_outpost_actions(
        &self,
        builder: &mut ForwardOutpostBuilder,
    ) -> Option<Vec<Action>> {
        builder.actions(self)
    }

    /// Nearest friendly anchored `FieldFoundry` hearth position on `planet`
    /// within `max_range` of `ship_pos` (checking both homeworld launch pads
    /// and deployed `ForwardOutpost` complexes), plus whether that foundry is
    /// established enough to restock a ship's Forward Foundry Kit (homeworld
    /// foundries always qualify; forward outposts qualify once they have
    /// smelted at least one structure locally).
    fn nearest_friendly_anchored_foundry(
        &self,
        planet: usize,
        player: usize,
        ship_pos: Vec2,
        max_range: f32,
    ) -> Option<(Vec2, bool)> {
        let world = &self.world.physics.world;
        let mut best: Option<(f32, Vec2, bool)> = None;
        for heavy in &self.world.terrain.heavy_launches {
            if heavy.planet != planet || !self.world.same_side(heavy.owner, player) {
                continue;
            }
            let Some(foundry) = heavy.foundry.as_ref() else {
                continue;
            };
            if !foundry.anchored(world) {
                continue;
            }
            let Some(pose) = world.motion(foundry.hearth.timber.body) else {
                continue;
            };
            let dist = pose.position.distance_to(ship_pos);
            if dist <= max_range && best.is_none_or(|(d, _, _)| dist < d) {
                best = Some((dist, pose.position, true));
            }
        }
        for outpost in &self.world.terrain.forward_outposts {
            if outpost.planet != planet || !self.world.same_side(outpost.owner, player) {
                continue;
            }
            if !outpost.foundry.anchored(world) {
                continue;
            }
            let Some(pose) = world.motion(outpost.foundry.hearth.timber.body) else {
                continue;
            };
            let dist = pose.position.distance_to(ship_pos);
            let can_restock = outpost.foundry.casts_completed > 0;
            if dist <= max_range && best.is_none_or(|(d, _, _)| dist < d) {
                best = Some((dist, pose.position, can_restock));
            }
        }
        best.map(|(_, pos, can_restock)| (pos, can_restock))
    }

    /// Whether `player`'s side already has any live `FieldFoundry` (homeworld
    /// or forward outpost) on `planet`.
    pub fn has_any_friendly_foundry_on(&self, planet: usize, player: usize) -> bool {
        self.world.terrain.heavy_launches.iter().any(|h| {
            h.planet == planet && self.world.same_side(h.owner, player) && h.foundry.is_some()
        }) || self
            .world
            .terrain
            .forward_outposts
            .iter()
            .any(|o| o.planet == planet && self.world.same_side(o.owner, player))
    }

    /// Advance landed-starship field repair and Forward Foundry Kit restocking
    /// at every anchored friendly `FieldFoundry` (homeworld or forward outpost).
    /// No-op outside Planetary Start matches.
    pub(in super::super) fn step_foundry_field_service(&mut self, dt: Duration) {
        for pilot in &mut self.pilots {
            pilot.field_repair = None;
        }
        if !self.is_planetary_start() || self.match_outcome().is_some() {
            return;
        }
        let dt_secs = dt.as_secs_f32();
        let dt_f64 = dt.as_secs_f64();
        let seat_count = self.player_count();

        for player in 0..seat_count {
            let (vehicle_idx, owner, landing_planet, landed) = {
                let pilot = &self.pilots[player];
                (
                    pilot.vehicle.0,
                    pilot.owner,
                    pilot.landing.planet,
                    pilot.landing.phase == LandingPhase::Landed,
                )
            };
            let Some(planet) = landing_planet else {
                continue;
            };
            if !landed {
                continue;
            }
            let (ship_alive, ship_pos, ship_life, ship_life_max) = {
                let ship = &self.world.ships[vehicle_idx];
                let pos = self
                    .world
                    .physics
                    .world
                    .motion(self.world.physics.ship_body(vehicle_idx))
                    .map_or(ship.position + SHIP_PIVOT, |m| m.position);
                (
                    !ship.dead && ship.form == ShipForm::Ship,
                    pos,
                    ship.life,
                    ship.life_max,
                )
            };
            if !ship_alive {
                continue;
            }
            // Refuse service on a planet currently claimed by a hostile side.
            if self
                .committed_owner(planet)
                .is_some_and(|claimer| !self.world.same_side(claimer.index(), player))
            {
                continue;
            }
            let Some((foundry_pos, can_restock_kit)) = self.nearest_friendly_anchored_foundry(
                planet,
                player,
                ship_pos,
                FOUNDRY_REPAIR_RANGE,
            ) else {
                continue;
            };

            // Visiting an established friendly anchored Field Foundry restocks
            // the ship's single onboard Forward Foundry Kit.
            if can_restock_kit {
                self.pilots[player].outpost_kit_loaded = true;
            }
            let kit_loaded = self.pilots[player].outpost_kit_loaded;

            let missing = (ship_life_max - ship_life).max(0.0);
            if missing <= 1e-4 {
                self.pilots[player].field_repair = Some(FieldRepairObservation {
                    active: false,
                    planet,
                    foundry_position: foundry_pos,
                    ship_position: ship_pos,
                    rate_per_second: 0.0,
                    base_boosted: false,
                    health: ship_life,
                    max_health: ship_life_max,
                    restored_this_step: 0.0,
                    kit_loaded,
                });
                continue;
            }

            // If the planet has an operational friendly Base with energy, draw
            // real energy from its ledger to boost repair speed from 6 -> 12 HP/s.
            let mut restored = 0.0_f32;
            let mut base_boosted = false;
            let mut rate = FOUNDRY_REPAIR_RATE;
            if let Some(project) = self.base_project(planet)
                && self.base_operational_for(project, owner)
                && let Some(base_id) = project.id
            {
                let boosted_hp =
                    f64::from(missing).min(f64::from(FOUNDRY_BASE_REPAIR_RATE) * dt_f64);
                let energy_req = boosted_hp * BASE_REPAIR_ENERGY_PER_HP;
                if let Some(paid) = self.operational_ledger(base_id, owner).and_then(|ledger| {
                    ledger.debit(crate::bases::stores::Resource::Energy, energy_req)
                }) && paid > 1e-9
                {
                    restored = (paid / BASE_REPAIR_ENERGY_PER_HP) as f32;
                    base_boosted = true;
                    rate = FOUNDRY_BASE_REPAIR_RATE;
                }
            }
            if !base_boosted {
                restored = missing.min(FOUNDRY_REPAIR_RATE * dt_secs);
            }
            let new_life = (ship_life + restored).min(ship_life_max);
            self.world.ships[vehicle_idx].life = new_life;
            self.pilots[player].field_repair = Some(FieldRepairObservation {
                active: restored > 0.0,
                planet,
                foundry_position: foundry_pos,
                ship_position: ship_pos,
                rate_per_second: rate,
                base_boosted,
                health: new_life,
                max_health: ship_life_max,
                restored_this_step: new_life - ship_life,
                kit_loaded,
            });
        }
    }

    /// Evaluate whether `player` can currently unpack their landed ship's
    /// Forward Foundry Kit onto dry bedrock on this planet. Read-only.
    fn evaluate_forward_outpost_deploy(
        &self,
        player: usize,
    ) -> (ForwardOutpostDeployObservation, Option<DeployPlacement>) {
        let pilot = &self.pilots[player];
        let kit_loaded = pilot.outpost_kit_loaded;
        let progress = (pilot.outpost_deploy_elapsed / OUTPOST_DEPLOY_SECONDS).clamp(0.0, 1.0);
        let empty = |eligible: bool, planet: Option<usize>, reason: Option<&'static str>| {
            (
                ForwardOutpostDeployObservation {
                    eligible,
                    can_deploy: false,
                    deploying: false,
                    progress: if eligible { progress } else { 0.0 },
                    kit_loaded,
                    planet,
                    preview_origin: None,
                    preview_up: None,
                    blocked_reason: reason,
                },
                None,
            )
        };
        if !self.is_planetary_start()
            || !self
                .world
                .terrain
                .heavy_launch(player)
                .is_some_and(|h| h.boarded_once)
        {
            return empty(false, None, None);
        }
        let Some(suit) = self.spaceling_snapshot(player) else {
            return empty(false, None, None);
        };
        let Some(planet) = suit
            .support
            .and_then(|s| physics::planet_surface_support_index(s.collider))
            .filter(|&p| p < self.world.planets.len())
        else {
            return empty(false, None, None);
        };
        // Only offer forward deployment on planets that do NOT already have a
        // friendly Field Foundry.
        if self.has_any_friendly_foundry_on(planet, player) {
            return empty(false, Some(planet), None);
        }
        // Must have claimed the planet for pilot's side.
        if !self
            .committed_owner(planet)
            .is_some_and(|o| self.world.same_side(o.index(), player))
        {
            return empty(false, Some(planet), None);
        }
        // Check landed friendly starship nearby.
        let ship = &self.world.ships[pilot.vehicle.0];
        let ship_landed_here = !ship.dead
            && ship.form == ShipForm::Ship
            && pilot.landing.phase == LandingPhase::Landed
            && pilot.landing.planet == Some(planet);
        if !ship_landed_here {
            return empty(false, Some(planet), None);
        }
        let ship_pos = self
            .world
            .physics
            .world
            .motion(self.world.physics.ship_body(pilot.vehicle.0))
            .map_or(ship.position + SHIP_PIVOT, |m| m.position);
        if suit.motion.position.distance_to(ship_pos) > OUTPOST_SHIP_RANGE {
            return empty(false, Some(planet), None);
        }
        if !kit_loaded {
            return empty(
                true,
                Some(planet),
                Some("visit home foundry to restock kit"),
            );
        }
        if self.world.terrain.forward_outposts.len() >= MAX_FORWARD_OUTPOSTS {
            return empty(true, Some(planet), Some("outpost limit reached"));
        }
        if !suit.grounded() || suit.needs_get_up() {
            return empty(true, Some(planet), Some("stand upright to deploy"));
        }
        if suit.relative_speed.abs() > 0.30 {
            return empty(true, Some(planet), Some("stand still to deploy"));
        }
        if pilot
            .body()
            .and_then(|b| b.grip(&self.world.physics.world))
            .is_some()
        {
            return empty(true, Some(planet), Some("release grip to deploy"));
        }

        let frame = self.planet_frame(planet);
        let suit_up = (suit.motion.position - frame.position).normalized();
        let suit_right = Vec2::new(suit_up.y, -suit_up.x);
        let dir_pref = if pilot.facing >= 0.0 { 1.0 } else { -1.0 };
        let base_obs = self.base(planet);

        let mut last_reason = "need flat dry bedrock";
        let mut preview: Option<(Vec2, Vec2)> = None;
        for sign in [dir_pref, -dir_pref] {
            for offset in [1.95_f32, 2.45_f32, 1.55_f32] {
                let probe_center = suit.motion.position + suit_right * (sign * offset);
                let up = (probe_center - frame.position).normalized();
                let right = Vec2::new(up.y, -up.x);
                let ray = |dx: f32| {
                    self.world.physics.material_ground_ray(
                        planet,
                        probe_center + right * dx + up * 1.6,
                        -up,
                        4.2,
                    )
                };
                let (Some(hc), Some(hl), Some(hr)) = (ray(0.0), ray(-0.55), ray(0.55)) else {
                    last_reason = "need solid bedrock underfoot";
                    continue;
                };
                if preview.is_none() {
                    preview = Some((hc.point, up));
                }
                if hc.normal.dot(up) < 0.78 || hl.normal.dot(up) < 0.72 || hr.normal.dot(up) < 0.72
                {
                    last_reason = "ground too steep for foundry";
                    continue;
                }
                if self.world.is_world_point_wet(planet, hc.point, 0.35)
                    || self.world.is_world_point_wet(planet, hl.point, 0.35)
                    || self.world.is_world_point_wet(planet, hr.point, 0.35)
                {
                    last_reason = "move away from water";
                    continue;
                }
                let center_r = (hc.point - frame.position).dot(up);
                let left_r = (hl.point - frame.position).dot(up);
                let right_r = (hr.point - frame.position).dot(up);
                let drop_l = (center_r - left_r).clamp(-0.20, 0.50);
                let drop_r = (center_r - right_r).clamp(-0.20, 0.50);
                if (left_r - right_r).abs() > 0.38 {
                    last_reason = "ground too uneven for foundry";
                    continue;
                }
                let hearth_surface = frame.position + up * center_r;
                if let Some(base) = base_obs
                    && hearth_surface.distance_to(base.motion.position) < bases::WIDTH * 0.5 + 2.2
                {
                    last_reason = "too close to base";
                    continue;
                }
                let hearth_center = hearth_surface + up * SILL_HALF_Y;
                let angle = rotation_for_direction(up);
                let clear = self.world.physics.world.current_cuboid_is_clear(
                    hearth_center + up * 0.14,
                    angle,
                    Vec2::new(FOUNDRY_HALF.x - 0.04, FOUNDRY_HALF.y + 0.10),
                    CollisionGroups::ALL,
                    &[],
                );
                if !clear {
                    last_reason = "placement space blocked";
                    continue;
                }
                // Pick intact dry rock apron (±2.15 m preferred so the turret
                // sits clear of the 2.20 m overhead FoundryCanopy eave with a
                // wide unobstructed anti-air sky arc, falling back to ±1.55 m).
                let turret_offset_x = [-2.15_f32, 2.15_f32, -1.55_f32, 1.55_f32]
                    .into_iter()
                    .find(|&tx| {
                        self.world
                            .physics
                            .material_ground_ray(
                                planet,
                                hearth_surface + right * tx + up * 1.6,
                                -up,
                                4.5,
                            )
                            .is_some_and(|h| !self.world.is_world_point_wet(planet, h.point, 0.35))
                    })
                    .unwrap_or(-1.55);
                let placement = DeployPlacement {
                    planet,
                    hearth_surface,
                    pad_up: up,
                    pad_right: right,
                    shoe_drops: [drop_l.max(0.0), drop_r.max(0.0)],
                    support_collider: hc.collider,
                    turret_offset_x,
                };
                return (
                    ForwardOutpostDeployObservation {
                        eligible: true,
                        can_deploy: true,
                        deploying: pilot.outpost_deploy_elapsed > 0.0,
                        progress,
                        kit_loaded: true,
                        planet: Some(planet),
                        preview_origin: Some(hearth_surface),
                        preview_up: Some(up),
                        blocked_reason: None,
                    },
                    Some(placement),
                );
            }
        }
        (
            ForwardOutpostDeployObservation {
                eligible: true,
                can_deploy: false,
                deploying: false,
                progress: 0.0,
                kit_loaded: true,
                planet: Some(planet),
                preview_origin: preview.map(|(p, _)| p),
                preview_up: preview.map(|(_, u)| u),
                blocked_reason: Some(last_reason),
            },
            None,
        )
    }

    pub fn field_repair_observation(&self, player: usize) -> Option<FieldRepairObservation> {
        self.pilots.get(player)?.field_repair
    }

    pub fn forward_outpost_deploy_observation(
        &self,
        player: usize,
    ) -> Option<ForwardOutpostDeployObservation> {
        let (obs, _) = self.evaluate_forward_outpost_deploy(player);
        obs.eligible.then_some(obs)
    }

    pub fn forward_outpost_observations(&self) -> Vec<ForwardOutpostObservation> {
        if self.world.terrain.forward_outposts.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(self.world.terrain.forward_outposts.len());
        for outpost in &self.world.terrain.forward_outposts {
            let Some(owner_pilot) = self.pilots.get(outpost.owner) else {
                continue;
            };
            let frame = self.planet_frame(outpost.planet);
            let owner_id = owner_pilot.owner;
            let base_operational = self
                .base_project(outpost.planet)
                .is_some_and(|p| self.base_operational_for(p, owner_id));
            let base_needs_minerals = self.base_needs_minerals_for(outpost.planet, owner_id);
            let base_waiting_minerals =
                self.base_waiting_for_minerals_for(outpost.planet, owner_id);
            if let Some(obs) = outpost.observe(
                &self.world.physics,
                &self.world.terrain.salvage.ingots,
                frame,
                base_operational,
                base_needs_minerals,
                base_waiting_minerals,
            ) {
                out.push(obs);
            }
        }
        out
    }

    /// Handle unpacking a Forward Field Foundry (`J / RB`, `1.5 s`) and
    /// working any deployed [`ForwardOutpost`] on the pilot's current planet.
    pub(in super::super) fn control_forward_outposts(&mut self, player: usize, dt: f32) {
        if !self.is_planetary_start() {
            return;
        }
        // Tick flashes once per step when seat 0 runs.
        if player == 0 {
            for outpost in &mut self.world.terrain.forward_outposts {
                outpost.foundry.tick_flash();
                if let Some(canopy) = outpost.canopy.as_mut() {
                    canopy.tick_flash();
                }
                if let Some(turret) = outpost.turret.as_mut() {
                    turret.tick_flash();
                }
            }
        }

        let fasten_held = self.pilots[player].wing_input && self.pilots[player].controls_armed;

        // 1. Check Forward Field Foundry deployment from landed starship kit.
        let (_, placement) = self.evaluate_forward_outpost_deploy(player);
        if let Some(place) = placement
            && fasten_held
        {
            self.pilots[player].outpost_deploy_elapsed += dt;
            if self.pilots[player].outpost_deploy_elapsed >= OUTPOST_DEPLOY_SECONDS {
                self.pilots[player].outpost_deploy_elapsed = 0.0;
                if self.spawn_forward_outpost(player, place) {
                    self.pilots[player].outpost_kit_loaded = false;
                }
            }
            return;
        } else {
            self.pilots[player].outpost_deploy_elapsed = 0.0;
        }

        // 2. Work any friendly ForwardOutpost on the planet where the pilot stands.
        let Some(suit) = self.spaceling_snapshot(player) else {
            return;
        };
        let Some(planet_index) = suit
            .support
            .and_then(|s| {
                physics::planet_surface_support_index(s.collider)
                    .or_else(|| {
                        self.world
                            .terrain
                            .forward_outposts
                            .iter()
                            .find(|o| {
                                s.collider.entity == o.ids.foundry
                                    || s.collider.entity == o.ids.defense_turret
                            })
                            .map(|o| o.planet)
                    })
                    .or(Some(self.pilots[player].planet))
            })
            .filter(|&p| p < self.world.planets.len())
        else {
            return;
        };
        let Some(outpost_idx) = self
            .world
            .terrain
            .forward_outposts
            .iter()
            .position(|o| o.planet == planet_index && self.world.same_side(o.owner, player))
        else {
            return;
        };

        if !fasten_held {
            let outpost = &mut self.world.terrain.forward_outposts[outpost_idx];
            outpost.foundry.reset_work();
            if let Some(turret) = outpost.turret.as_mut() {
                turret.reset_work();
            }
            return;
        }

        let owner_id = self.pilots[player].owner;
        let base_operational = self
            .base_project(planet_index)
            .is_some_and(|p| self.base_operational_for(p, owner_id));
        let base_needs_minerals = self.base_needs_minerals_for(planet_index, owner_id);
        let planet_body = self.world.physics.planet_body(planet_index);
        let frame = self.planet_frame(planet_index);
        let deck_half = Vec2::new(1.55, 0.12);

        let Some(body) = self.pilots[player].body_mut() else {
            return;
        };
        let physics = &mut self.world.physics;
        let terrain_wood = &mut self.world.terrain.wood;
        let salvage = &mut self.world.terrain.salvage;
        let outpost = &mut self.world.terrain.forward_outposts[outpost_idx];

        // 2a. Anchor unbolted DefenseTurret on surviving solid bedrock.
        if let Some(turret) = outpost.turret.as_mut()
            && !turret.anchored(&physics.world)
        {
            if turret.step_anchor(
                physics,
                body,
                planet_index,
                planet_body,
                frame,
                outpost.ids.foundry,
                true,
                dt,
            ) {
                outpost.foundry.reset_work();
                return;
            }
        } else if let Some(turret) = outpost.turret.as_mut() {
            turret.reset_work();
        }

        // 2b. Re-anchor cratered hearth or smelt DefenseTurret / FoundryCanopy / MineralIngot.
        let (pad_origin, pad_up, pad_right) = outpost.pad_pose(frame);
        let active_recipe = outpost
            .active_recipe(&physics.world, base_needs_minerals)
            .filter(|&r| r != FoundryRecipe::MineralIngot || base_operational);
        let (handled, cast) = outpost.foundry.step_control(
            physics,
            body,
            planet_index,
            planet_body,
            &outpost.feedstock,
            &outpost.ore_boulders,
            &salvage.ingots,
            active_recipe,
            pad_origin,
            pad_up,
            pad_right,
            deck_half,
            true,
            dt,
        );
        if let Some(req) = cast {
            for id in req.consumed.ids().into_iter().flatten() {
                physics.world.remove_entity(id);
                terrain_wood.remove(&id);
                outpost.ore_boulders.remove(&id);
                outpost.feedstock.retain(|p| p.body.entity != id);
                salvage.remove_entity(id);
            }
            let ids = outpost.ids;
            match req.recipe {
                FoundryRecipe::DefenseTurret => {
                    let turret_pin = JointId::new(ids.defense_turret, JointRole::PRIMARY);
                    if outpost.turret.is_some() {
                        let _ = physics.world.remove_connection(turret_pin);
                        physics.world.remove_entity(ids.defense_turret);
                        terrain_wood.remove(&ids.defense_turret);
                        outpost.turret = None;
                    }
                    if let Some(turret_body) = insert_gantry_part_into(
                        &mut physics.world,
                        terrain_wood,
                        ids.defense_turret,
                        defense::TURRET_HALF,
                        SCRATCH_GANTRY_PART_MASS,
                        0.85,
                        req.position,
                        req.angle,
                        frame,
                    ) {
                        outpost.turret = Some(DefenseTurret::new(turret_body, turret_pin));
                    }
                }
                FoundryRecipe::FoundryCanopy => {
                    let canopy_joint = JointId::new(ids.foundry_canopy, JointRole::PRIMARY);
                    if outpost.canopy.is_some() {
                        let _ = physics.world.remove_connection(canopy_joint);
                        physics.world.remove_entity(ids.foundry_canopy);
                        terrain_wood.remove(&ids.foundry_canopy);
                        outpost.canopy = None;
                    }
                    if let Some(canopy_body) = insert_gantry_part_into(
                        &mut physics.world,
                        terrain_wood,
                        ids.foundry_canopy,
                        defense::CANOPY_HALF,
                        SCRATCH_GANTRY_PART_MASS,
                        0.65,
                        req.position,
                        req.angle,
                        frame,
                    ) && let Some(hearth_pose) =
                        physics.world.motion(outpost.foundry.hearth.timber.body)
                    {
                        let _ = physics.world.insert_connection(
                            canopy_joint,
                            ConnectionSpec {
                                root_body: outpost.foundry.hearth.timber.body,
                                body: canopy_body.body,
                                root: hearth_pose.position + pad_up * FOUNDRY_HALF.y,
                                axis: pad_up,
                                connection: Connection::new(HULL, Beam::new(1.20, 1.20, 0.45))
                                    .expect("valid forward foundry canopy stanchion beam"),
                                bends: false,
                            },
                        );
                        outpost.canopy = Some(FoundryCanopy::new(canopy_body, canopy_joint));
                    }
                }
                FoundryRecipe::MineralIngot => {
                    if base_operational
                        && let Some(base) = physics.bases.live.get_mut(&planet_index)
                    {
                        let credited = base.stores.credit_minerals(FOUNDRY_MINERAL_INGOT_UNITS);
                        outpost.foundry.minerals_smelted += credited;
                    }
                }
                _ => {}
            }
            outpost.foundry.selected_recipe = None;
            physics.material_queries_dirty = true;
        }
        if !handled {
            outpost.foundry.reset_work();
        }
    }

    fn spawn_forward_outpost(&mut self, player: usize, place: DeployPlacement) -> bool {
        let slot = self.world.terrain.forward_outposts.len();
        if slot >= MAX_FORWARD_OUTPOSTS {
            return false;
        }
        let ids = OutpostSiteIds::for_slot(slot);
        let frame = self.planet_frame(place.planet);
        let pad_angle = rotation_for_direction(place.pad_up);
        let hearth_pos = place.hearth_surface + place.pad_up * SILL_HALF_Y;
        let Some(hearth) = insert_cribbed_sill(
            self,
            ids.foundry,
            FOUNDRY_HALF,
            hearth_pos,
            pad_angle,
            frame,
            &[(-0.55, place.shoe_drops[0]), (0.55, place.shoe_drops[1])],
        ) else {
            return false;
        };
        let foot = JointId::new(ids.foundry, JointRole::PRIMARY);
        let planet_body = self.world.physics.planet_body(place.planet);
        let orbiting = self
            .world
            .physics
            .world
            .motion(planet_body)
            .is_some_and(|m| m.linear_velocity.length_squared() > 1e-4);
        let beam_width = if orbiting { 0.85 } else { 0.45 };
        if self
            .world
            .physics
            .world
            .insert_connection(
                foot,
                ConnectionSpec {
                    root_body: planet_body,
                    body: hearth.body,
                    root: place.hearth_surface,
                    axis: place.pad_up,
                    connection: Connection::new(HULL, Beam::new(beam_width, beam_width, SILL_TOP))
                        .expect("valid forward foundry anchor beam"),
                    bends: false,
                },
            )
            .is_err()
        {
            self.world.physics.world.remove_entity(ids.foundry);
            self.world.terrain.wood.remove(&ids.foundry);
            return false;
        }
        // Choose virtual `pad_origin` so `pad_origin + pad_right * FOUNDRY_X == hearth_surface`,
        // letting all canonical FieldFoundry casting/rendering helpers apply verbatim.
        let pad_origin_world = place.hearth_surface - place.pad_right * FOUNDRY_X;
        let pad_local_origin = (pad_origin_world - frame.position).rotate_radians(-frame.angle);
        let pad_local_up = place.pad_up.rotate_radians(-frame.angle).normalized();
        let surface_radius = self.world.planets[place.planet].radius * BODY_BOUNDS_RADIUS_SCALE;
        let foundry = FieldFoundry::new(
            TimberPeg {
                timber: hearth,
                support: place.support_collider,
                foot,
            },
            [FOUNDRY_X - 0.55, FOUNDRY_X + 0.55],
        );
        self.world.terrain.forward_outposts.push(ForwardOutpost {
            owner: player,
            planet: place.planet,
            slot,
            ids,
            surface_radius,
            pad_local_origin,
            pad_local_up,
            turret_offset_x: place.turret_offset_x,
            foundry,
            canopy: None,
            turret: None,
            feedstock: Vec::new(),
            ore_boulders: std::collections::BTreeSet::new(),
            mined_ore_cells: 0,
            total_ore_cells_mined: 0,
            ore_spawned_total: 0,
        });
        self.world.physics.material_queries_dirty = true;
        true
    }

    /// Cycle the active casting recipe on whichever friendly `ForwardOutpost`
    /// sits on the planet `player` is currently standing on (`DefenseTurret ->
    /// FoundryCanopy -> MineralIngot`).
    pub(super) fn cycle_forward_outpost_recipe_for(
        &mut self,
        player: usize,
    ) -> Option<FoundryRecipe> {
        let suit = self.spaceling_snapshot(player)?;
        let owner_id = self.pilots.get(player)?.owner;
        let support_planet = self.pilot_support_planet(player);
        let mut target_idx = None;
        for (idx, outpost) in self.world.terrain.forward_outposts.iter().enumerate() {
            if !self.world.same_side(outpost.owner, player) {
                continue;
            }
            let same_planet = support_planet == Some(outpost.planet);
            let near = self
                .world
                .physics
                .world
                .motion(outpost.foundry.hearth.timber.body)
                .is_some_and(|m| {
                    suit.motion.position.distance_to(m.position) <= FOUNDRY_REACH_RANGE
                });
            if near || same_planet {
                target_idx = Some(idx);
                break;
            }
        }
        let idx = target_idx?;
        let planet = self.world.terrain.forward_outposts[idx].planet;
        let base_needs_minerals = self.base_needs_minerals_for(planet, owner_id);
        let world = &self.world.physics.world;
        let outpost = &mut self.world.terrain.forward_outposts[idx];
        let fallback = outpost
            .active_recipe(world, base_needs_minerals)
            .unwrap_or(FoundryRecipe::DefenseTurret);
        Some(outpost.foundry.cycle_outpost_recipe(fallback))
    }

    /// Calve real `75 kg` golden `ORE` boulders whenever mining edits excavate
    /// natural golden `ORE` cells on a planet with a deployed [`ForwardOutpost`].
    pub(super) fn spawn_mined_outpost_ore(
        &mut self,
        sites: &[(PhysicsId, engine_terrain::CellCoord, u32)],
    ) {
        if sites.is_empty() || self.world.terrain.forward_outposts.is_empty() {
            return;
        }
        let mut to_spawn = Vec::new();
        for (outpost_idx, outpost) in self.world.terrain.forward_outposts.iter_mut().enumerate() {
            let planet_entity = physics::planet_entity(outpost.planet);
            let mut spawned_here = 0usize;
            for &(body, center, cells) in sites {
                if body != planet_entity {
                    continue;
                }
                outpost.mined_ore_cells = outpost.mined_ore_cells.saturating_add(cells);
                outpost.total_ore_cells_mined = outpost.total_ore_cells_mined.saturating_add(cells);
                while outpost.mined_ore_cells >= ORE_CELLS_PER_BOULDER
                    && outpost.feedstock.len() + spawned_here < MAX_LIVE_ISRU_ORE
                    && outpost.ore_spawned_total + (spawned_here as u32) < MAX_TOTAL_OUTPOST_ORE
                {
                    outpost.mined_ore_cells -= ORE_CELLS_PER_BOULDER;
                    spawned_here += 1;
                    to_spawn.push((outpost_idx, outpost.planet, center));
                }
            }
        }
        for (outpost_idx, planet_index, center) in to_spawn {
            let frame = self.planet_frame(planet_index);
            let Some(cell_local) = self
                .world
                .terrain
                .planets
                .get(&planet_index)
                .map(|p| p.field.cell_center(center))
            else {
                continue;
            };
            let cell_world = frame.position + cell_local.rotate_radians(frame.angle);
            let local_up = (cell_world - frame.position).normalized();
            let angle = rotation_for_direction(local_up);
            let clear_half = Vec2::splat(ORE_BOULDER_HALF + 0.03);
            let mut spawn_pos = cell_world + local_up * 0.55;
            for step in 0..14 {
                let candidate = cell_world + local_up * (0.55 + (step as f32) * 0.25);
                if self.world.physics.world.current_cuboid_is_clear(
                    candidate,
                    angle,
                    clear_half,
                    CollisionGroups::ALL,
                    &[],
                ) {
                    spawn_pos = candidate;
                    break;
                }
            }
            let (base, seq) = {
                let outpost = &self.world.terrain.forward_outposts[outpost_idx];
                (outpost.ids.ore_boulder_base, outpost.ore_spawned_total)
            };
            let id = PhysicsId::new(base + u64::from(seq));
            let vel = motion::point_velocity(frame, spawn_pos) + local_up * 1.4;
            if let Some(piece) =
                insert_ore_boulder(self, id, spawn_pos, angle, vel, frame.angular_velocity)
            {
                let outpost = &mut self.world.terrain.forward_outposts[outpost_idx];
                outpost.ore_spawned_total += 1;
                outpost.feedstock.push(piece);
                outpost.ore_boulders.insert(id);
                self.world.physics.material_queries_dirty = true;
            }
        }
    }

    /// Find the closest exposed natural golden `ORE` cell on `planet` near
    /// `reference_world` for forward-outpost mining (pure terrain-grid scan,
    /// valid even when Rapier queries are dirty).
    pub fn nearest_ore_cell_on_planet(&self, planet: usize, reference_world: Vec2) -> Option<Vec2> {
        let terrain = self.world.terrain.planets.get(&planet)?;
        let planet_state = self.world.planets.get(planet)?;
        let surface_radius = planet_state.radius * BODY_BOUNDS_RADIUS_SCALE;
        let frame = self.planet_frame(planet);
        let ref_up = (reference_world - frame.position).normalized();
        let ref_r = (reference_world - frame.position).length();
        let ref_angle = libm::atan2f(ref_up.y, ref_up.x);
        let flag_up = self
            .claim_observation(planet, 0)
            .and_then(|c| c.flag)
            .map(|f| (f.position - frame.position).normalized());
        let base_up = self
            .base(planet)
            .map(|b| (b.motion.position - frame.position).normalized());
        let landed_ship_ups: [Option<Vec2>; MAX_SPACEWARS_SEATS] = std::array::from_fn(|seat| {
            let pilot = self.pilots.get(seat)?;
            if pilot.planet != planet
                || pilot.landing.phase != LandingPhase::Landed
                || self.world.ships.get(pilot.vehicle.0).is_none_or(|s| s.dead)
            {
                return None;
            }
            let pos = self
                .world
                .physics
                .world
                .motion(self.world.physics.ship_body(pilot.vehicle.0))?
                .position;
            Some((pos - frame.position).normalized())
        });
        let arc_dist_between =
            |a: Vec2, b: Vec2| libm::atan2f(a.x * b.y - a.y * b.x, a.dot(b)).abs() * surface_radius;
        let mut best: Option<(f32, Vec2)> = None;

        let check_bearing = |theta: f32, arc_dist: f32, best: &mut Option<(f32, Vec2)>| {
            let up = Vec2::new(libm::cosf(theta), libm::sinf(theta));
            // Protect the full vertical bedrock column beneath any friendly or
            // hostile ForwardOutpost hearth, anchored DefenseTurret, live
            // planet claim Flag, landed starship, or planetary Base so mining
            // never undermines footings or aims through steel structures at
            // buried ore below.
            if self.world.terrain.forward_outposts.iter().any(|o| {
                o.planet == planet
                    && (self
                        .world
                        .physics
                        .world
                        .motion(o.foundry.hearth.timber.body)
                        .is_some_and(|m| {
                            let f_up = (m.position - frame.position).normalized();
                            arc_dist_between(f_up, up) < 2.2
                        })
                        || o.turret.as_ref().is_some_and(|t| {
                            t.anchored(&self.world.physics.world)
                                && self
                                    .world
                                    .physics
                                    .world
                                    .motion(t.body.body)
                                    .is_some_and(|m| {
                                        let t_up = (m.position - frame.position).normalized();
                                        arc_dist_between(t_up, up) < 1.8
                                    })
                        }))
            }) || flag_up.is_some_and(|f_up| arc_dist_between(f_up, up) < 2.5)
                || base_up.is_some_and(|b_up| arc_dist_between(b_up, up) < bases::WIDTH * 0.5 + 1.8)
                || landed_ship_ups
                    .iter()
                    .flatten()
                    .any(|&s_up| arc_dist_between(s_up, up) < 2.6)
            {
                return;
            }
            let local_up = up.rotate_radians(-frame.angle);
            let Some((hit_r, _)) = terrain_surface_along(terrain, planet_state.radius, local_up)
            else {
                return;
            };
            let pit_depth = (ref_r - hit_r).max(0.0);
            for depth in 0..=2usize {
                let sample_local = local_up * (hit_r - 0.10 - (depth as f32) * 0.55);
                let Some(coord) = terrain.field.local_to_cell(sample_local) else {
                    continue;
                };
                if !terrain
                    .field
                    .cell(coord)
                    .is_some_and(|cell| cell.material == crate::terrain::ORE)
                {
                    continue;
                }
                let cell_local = terrain.field.cell_center(coord);
                let world_pos = frame.position + cell_local.rotate_radians(frame.angle);
                if self.world.is_world_point_wet(planet, world_pos, 0.30) {
                    continue;
                }
                // Prefer shallow surface bench quarrying across the wide ORE
                // shelf rather than tunneling straight down into an overhang
                // or crossing a parked starship hull between hearth and ore.
                let signed_arc = |a: Vec2, b: Vec2| {
                    libm::atan2f(a.x * b.y - a.y * b.x, a.dot(b)) * surface_radius
                };
                let ref_to_up = signed_arc(ref_up, up);
                let ship_in_path = landed_ship_ups.iter().flatten().any(|&s_up| {
                    let ref_to_ship = signed_arc(ref_up, s_up);
                    ref_to_up.abs() > 0.5
                        && ref_to_ship.signum() == ref_to_up.signum()
                        && ref_to_ship.abs() < ref_to_up.abs() + 2.0
                });
                let ship_penalty = if ship_in_path { 120.0 } else { 0.0 };
                let score = arc_dist + (depth as f32) * 16.0 + pit_depth * 18.0 + ship_penalty;
                if best.is_none_or(|(b, _)| score < b) {
                    *best = Some((score, world_pos));
                }
                break;
            }
        };

        // 1. When an outpost already stands on `planet`, scan finely at 0.70 m
        // spacing within ±18 m of `reference_world` so adjacent exposed ORE
        // cells beside the hearth are mined first. When prospecting a fresh
        // planet with no outpost yet, jump straight to the rich-vein scan so
        // stray 1-cell surface flecks never lure a site away from the real seam.
        let step_rad = (0.70 / surface_radius.max(12.0)).clamp(0.003, 0.04);
        let has_outpost = self
            .world
            .terrain
            .forward_outposts
            .iter()
            .any(|o| o.planet == planet);
        if has_outpost {
            for i in -26_i32..=26_i32 {
                let delta = (i as f32) * step_rad;
                check_bearing(ref_angle + delta, delta.abs() * surface_radius, &mut best);
            }
            if best.is_some() {
                return best.map(|(_, pos)| pos);
            }
        }

        // 2. Full-planet coarse scan fallback when prospecting a fresh world:
        // strongly prefer rich multi-cell ORE veins over isolated 1-cell flecks.
        for step in 0..144usize {
            let delta_theta = if step == 0 {
                0.0
            } else {
                let k = step.div_ceil(2) as f32;
                let sign = if step % 2 == 1 { 1.0 } else { -1.0 };
                sign * k * (core::f32::consts::TAU / 144.0)
            };
            let theta = ref_angle + delta_theta;
            let mut local_count = 0usize;
            for adj in -8_i32..=8_i32 {
                let adj_theta = theta + (adj as f32) * step_rad * 1.25;
                let up = Vec2::new(libm::cosf(adj_theta), libm::sinf(adj_theta));
                let local_up = up.rotate_radians(-frame.angle);
                if let Some((hit_r, coord)) =
                    terrain_surface_along(terrain, planet_state.radius, local_up)
                    && terrain
                        .field
                        .cell(coord)
                        .is_some_and(|cell| cell.material == crate::terrain::ORE)
                    && !self
                        .world
                        .is_world_point_wet(planet, frame.position + up * hit_r, 0.35)
                {
                    local_count += 1;
                }
            }
            let vein_penalty = if local_count >= 10 {
                0.0
            } else if local_count >= 5 {
                200.0
            } else {
                500.0
            };
            check_bearing(
                theta,
                delta_theta.abs() * surface_radius + vein_penalty,
                &mut best,
            );
        }
        best.map(|(_, pos)| pos)
    }
}

/// Maximum surface duration (`135 s`) for an autonomous forward outpost build,
/// stronghold upgrade, and base mineral smelting sortie before returning to the
/// parked starship.
const MAX_OUTPOST_SURFACE_TICKS: u32 = 135 * 60;
/// Latest elapsed surface time (`92 s`) at which a colonization builder will
/// start mining/smelting the optional overhead `FoundryCanopy` upgrade.
const CANOPY_TIME_CUTOFF: u32 = 92 * 60;
/// Latest elapsed surface time (`112 s`) at which a colonization builder will
/// start mining/smelting a `+25` `MineralIngot` for a mineral-short Base.
const MINERAL_TIME_CUTOFF: u32 = 112 * 60;
/// Maximum `+25` mineral ingots (`+50` minerals = one full defending tank) a
/// single autonomous outpost sortie smelts before returning to orbit.
const MAX_INGOTS_PER_SORTIE: u32 = 2;
/// Maximum search duration (`12 s`) to walk near the parked starship looking
/// for dry clear bedrock before aborting back to the ship.
const MAX_DEPLOY_SEARCH_TICKS: u16 = 12 * 60;
/// Close-in hostile starship distance (`130 m`) that triggers an emergency
/// scramble back to the parked starship while an outpost turret is not yet armed.
const EMERGENCY_HOSTILE_RANGE: f32 = 130.0;
/// Tighter hostile distance (`95 m`) that breaks off optional canopy/mineral
/// upgrades even when an armed `DefenseTurret` is already firing flak.
const EMERGENCY_UPGRADE_HOSTILE_RANGE: f32 = 95.0;

/// Canonical autonomous stages for establishing, arming, hardening, and
/// operating a forward Field Foundry outpost on a claimed planet using
/// ordinary controls.
/// Maximum range from an outpost's Field Foundry hearth within which
/// `ForwardOutpostBuilder` actively harvests battlefield wrecks / salvaged
/// alloy ingots before quarrying fresh planetary ore.
const OUTPOST_SALVAGE_RANGE: f32 = 18.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ForwardOutpostStage {
    DeployFoundry,
    SalvageWreck,
    MineOre,
    HaulOre,
    SmeltTurret,
    DeployTurret,
    SmeltCanopy,
    SmeltMinerals,
    BoardShip,
    Done,
}

/// Physically honest surface controller that drives a spaceling on foot on a
/// claimed planet beside its landed starship to deploy a Forward Field
/// Foundry, mine natural golden `ORE`, smelt and bolt a `130 m`
/// `DefenseTurret`, smelt an overhead `140 HP` `FoundryCanopy` stronghold
/// roof, refine `+25` `MineralIngot` batches when the planet's operational
/// friendly `Base` is waiting on minerals for defending tanks, and (when
/// configured via [`ForwardOutpostBuilder::for_colonization`]) walk back and
/// re-board its starship.
#[derive(Debug, Clone)]
pub struct ForwardOutpostBuilder {
    pub player: usize,
    pub planet: usize,
    pub stage: ForwardOutpostStage,
    reboard_when_done: bool,
    build_canopy: bool,
    smelt_minerals: bool,
    skip_canopy: bool,
    canopy_blocked_ticks: u16,
    initial_minerals_smelted: Option<f64>,
    aborting: bool,
    elapsed_ticks: u32,
    ungrounded_ticks: u16,
    deploy_search_ticks: u16,
    search_dir: f32,
    toggle_cooldown: u8,
    recipe_cycle_cooldown: u8,
    hop_ticks: u8,
    carry: Option<engine_rapier::spaceling::jetpack::Carry>,
    carry_settled_ticks: u8,
    stuck_ticks: u16,
    last_x: f32,
    mine_stall_ticks: u16,
    last_ore_mined: u32,
    grip_attempts: u8,
}

impl ForwardOutpostBuilder {
    /// Construct a surface outpost builder that finishes on foot once the
    /// forward stronghold (`DefenseTurret` + `FoundryCanopy`, plus base
    /// `MineralIngot` supply if needed) is complete.
    pub fn new(player: usize, planet: usize) -> Self {
        Self {
            player,
            planet,
            stage: ForwardOutpostStage::DeployFoundry,
            reboard_when_done: false,
            build_canopy: true,
            smelt_minerals: true,
            skip_canopy: false,
            canopy_blocked_ticks: 0,
            initial_minerals_smelted: None,
            aborting: false,
            elapsed_ticks: 0,
            ungrounded_ticks: 0,
            deploy_search_ticks: 0,
            search_dir: 1.0,
            toggle_cooldown: 0,
            recipe_cycle_cooldown: 0,
            hop_ticks: 0,
            carry: None,
            carry_settled_ticks: 0,
            stuck_ticks: 0,
            last_x: 0.0,
            mine_stall_ticks: 0,
            last_ore_mined: 0,
            grip_attempts: 0,
        }
    }

    /// Construct a full autonomous colonization builder for orbital bots:
    /// after fortifying and upgrading the outpost (or on threat/abort), walks
    /// back to the parked starship and taps `interact_held` to re-board cleanly.
    pub fn for_colonization(player: usize, planet: usize) -> Self {
        Self::new(player, planet).with_reboard(true)
    }

    pub fn with_reboard(mut self, reboard: bool) -> Self {
        self.reboard_when_done = reboard;
        self
    }

    pub fn with_canopy(mut self, enabled: bool) -> Self {
        self.build_canopy = enabled;
        self
    }

    pub fn with_mineral_smelting(mut self, enabled: bool) -> Self {
        self.smelt_minerals = enabled;
        self
    }

    pub fn stage(&self) -> ForwardOutpostStage {
        self.stage
    }

    pub fn is_done(&self) -> bool {
        self.stage == ForwardOutpostStage::Done
    }

    /// Compute one 60 Hz ordinary action packet using the same movement,
    /// grip, tool, mining, recipe-cycle, and boarding controls a human uses.
    pub fn actions(&mut self, state: &SurfaceSortieState) -> Option<Vec<Action>> {
        let pilot = state.pilots.get(self.player)?;
        let owner = pilot.owner;
        let pack = |action: SurfaceSortieAction, tool: bool, mine: SurfaceMiningAction| {
            let mut out = action.with_launch(owner, tool, false).to_vec();
            out.push(mine.encode(owner));
            out
        };
        if !pilot.controls_armed {
            return Some(pack(
                SurfaceSortieAction::default(),
                false,
                SurfaceMiningAction::default(),
            ));
        }
        let (action, fasten, mining) = self.step(state);
        Some(pack(action, fasten, mining))
    }

    /// Drive an active multi-tick jetpack ledge hop: tick 0 taps jump to leave
    /// the ground, ticks 1..=5 coast so `engine-rapier`'s `jetpack.armed` latch
    /// engages cleanly, and the remaining ticks fire jetpack lift first
    /// vertically and then gliding in `dir`.
    fn step_jetpack_hop(&mut self, dir: f32, total: u8) -> SurfaceSortieAction {
        let mut action = SurfaceSortieAction::default();
        let rem = self.hop_ticks;
        let elapsed = total.saturating_sub(rem);
        self.hop_ticks = rem.saturating_sub(1);
        let climb_end = if total >= 30 { 16 } else { 10 };
        if elapsed == 0 {
            action.primary_held = true;
            action.horizontal = 0.0;
        } else if elapsed <= 5 {
            action.primary_held = false;
            action.horizontal = 0.0;
        } else {
            action.primary_held = true;
            action.horizontal = if elapsed <= climb_end { 0.0 } else { dir };
        }
        action
    }

    /// Walk along the curved surface toward `dx`, firing a controlled jetpack
    /// hop whenever net horizontal progress stalls (including oscillating
    /// inside a sloped mine pit where single-tick `|dx - last_x|` stays nonzero).
    fn walk_or_hop_toward(
        &mut self,
        dx: f32,
        walk_speed: f32,
        hop_speed: f32,
        hop_ticks: u8,
        suit: &engine_rapier::spaceling::SpacelingSnapshot,
        jetpack_charge: f32,
    ) -> SurfaceSortieAction {
        let dir = dx.signum();
        if self.hop_ticks > 0 {
            return self.step_jetpack_hop(dir * hop_speed, hop_ticks);
        }
        let mut action = SurfaceSortieAction {
            horizontal: dir * walk_speed,
            ..Default::default()
        };
        if self.stuck_ticks == 0 || dx.abs() + 0.18 < self.last_x.abs() {
            self.last_x = dx;
            self.stuck_ticks = 1;
        } else {
            self.stuck_ticks = self.stuck_ticks.saturating_add(1);
        }
        if self.stuck_ticks > 26
            && (suit.grounded() || self.stuck_ticks > 40)
            && jetpack_charge >= 0.45
        {
            self.hop_ticks = hop_ticks;
            self.stuck_ticks = 0;
            action = self.step_jetpack_hop(dir * hop_speed, hop_ticks);
        }
        action
    }

    fn walk_and_board_ship(
        &mut self,
        state: &SurfaceSortieState,
        suit: &engine_rapier::spaceling::SpacelingSnapshot,
        frame: motion::SurfaceFrame,
        suit_up: Vec2,
        held_entity: Option<PhysicsId>,
    ) -> (SurfaceSortieAction, bool, SurfaceMiningAction) {
        let mut action = SurfaceSortieAction::default();
        self.stage = ForwardOutpostStage::BoardShip;
        if held_entity.is_some() {
            if self.toggle_cooldown == 0 {
                action.brake_held = true;
                self.toggle_cooldown = 10;
            }
            return (action, false, SurfaceMiningAction::default());
        }
        let Some(pilot) = state.pilots.get(self.player) else {
            self.stage = ForwardOutpostStage::Done;
            return (action, false, SurfaceMiningAction::default());
        };
        let Some(ship) = state.world.ships.get(pilot.vehicle.0) else {
            self.stage = ForwardOutpostStage::Done;
            return (action, false, SurfaceMiningAction::default());
        };
        if ship.dead || ship.form != ShipForm::Ship {
            self.stage = ForwardOutpostStage::Done;
            return (action, false, SurfaceMiningAction::default());
        }
        if state.ship_readiness(self.player) == TransferResult::Ready {
            if self.toggle_cooldown == 0 {
                action.interact_held = true;
                self.toggle_cooldown = 14;
            }
            return (action, false, SurfaceMiningAction::default());
        }
        // Target the nearest clear boarding hatch entrance reported by
        // `boarding_access` (the exact spot `ship_readiness` checks), falling
        // back to the ship's live Rapier body position.
        let ship_pos = state
            .world
            .physics
            .world
            .motion(state.world.physics.ship_body(pilot.vehicle.0))
            .map_or(ship.position + SHIP_PIVOT, |m| m.position);
        let target_pos = state
            .boarding_access(self.player)
            .into_iter()
            .flatten()
            .map(|(pt, _)| pt)
            .min_by(|a, b| {
                a.distance_to(suit.motion.position)
                    .total_cmp(&b.distance_to(suit.motion.position))
            })
            .unwrap_or(ship_pos);

        // Once inside the hatch boarding circle on planet ground, hold still so
        // relative speed settles below `SETTLED_SPEED` and `ship_readiness`
        // flips to `Ready`.
        let ship_body_id = state.world.physics.ship_body(pilot.vehicle.0).entity;
        let on_ship = suit
            .support
            .is_some_and(|s| s.collider.entity == ship_body_id);
        let on_planet = suit.support.is_some_and(|s| {
            physics::is_planet_surface_support(s.collider, state.pilots[self.player].planet)
        });
        if on_planet && suit.motion.position.distance_to(target_pos) <= BOARDING_RANGE * 0.85 {
            self.hop_ticks = 0;
            self.stuck_ticks = 0;
            return (action, false, SurfaceMiningAction::default());
        }

        let target_up = (target_pos - frame.position).normalized();
        let radius = (target_pos - frame.position).length().max(12.0);
        let arc_angle = libm::atan2f(
            suit_up.x * target_up.y - suit_up.y * target_up.x,
            suit_up.dot(target_up),
        );
        // Clockwise (+suit_right) is negative CCW angle.
        let dx = -arc_angle * radius;
        if on_ship {
            // Step cleanly off the starship hull toward the nearest hatch side.
            action.horizontal = if dx.abs() > 0.05 {
                dx.signum() * 0.85
            } else {
                0.85
            };
            return (action, false, SurfaceMiningAction::default());
        }
        if dx.abs() > 0.25 {
            // Proportional slowdown as we near the hatch so the pilot walks
            // smoothly into the 3 m boarding envelope without overshooting.
            action.horizontal = (dx * 0.45).clamp(-0.90, 0.90);
        }
        let jetpack_charge = pilot
            .body()
            .and_then(|b| b.jetpack())
            .map_or(1.0, |j| j.charge);
        if self.hop_ticks > 0 {
            if suit.motion.position.distance_to(target_pos) <= BOARDING_RANGE {
                self.hop_ticks = 0;
                action.horizontal = 0.0;
                return (action, false, SurfaceMiningAction::default());
            }
            action.primary_held = true;
            action.horizontal = if self.hop_ticks > 12 {
                0.0
            } else {
                dx.signum() * 0.65
            };
            self.hop_ticks -= 1;
            return (action, false, SurfaceMiningAction::default());
        }
        if (dx - self.last_x).abs() < 0.01 {
            self.stuck_ticks = self.stuck_ticks.saturating_add(1);
        } else {
            self.stuck_ticks = 0;
        }
        self.last_x = dx;
        // If floating in shoreline water OR wedged in a concave mine pit where
        // boots lose flat ground support (`!suit.grounded()` while stationary
        // near surface level), pulse a brief controlled jetpack lift to climb
        // out cleanly toward the ship hatch.
        if !suit.grounded() {
            self.ungrounded_ticks = self.ungrounded_ticks.saturating_add(1);
            let suit_r = (suit.motion.position - frame.position).length();
            let in_water = state.world.is_point_submerged(suit.motion.position)
                || state
                    .world
                    .is_world_point_wet(self.planet, suit.motion.position, 1.2);
            if self.ungrounded_ticks > 25
                && (in_water || self.stuck_ticks > 16)
                && suit_r < radius + 3.0
                && jetpack_charge >= 0.25
            {
                action.horizontal = dx.signum() * 0.85;
                action.primary_held = self.ungrounded_ticks % 30 < 8;
            }
            return (action, false, SurfaceMiningAction::default());
        }
        self.ungrounded_ticks = 0;
        let stuck_limit = if dx.abs() < 3.5 { 36 } else { 18 };
        if self.stuck_ticks > stuck_limit && jetpack_charge >= 0.45 {
            self.hop_ticks = 18;
            self.stuck_ticks = 0;
            action.primary_held = true;
            action.horizontal = 0.0;
        }
        (action, false, SurfaceMiningAction::default())
    }

    /// Returns `(movement_action, fasten_wing_held, mining_action)` using
    /// ordinary Spacewars surface sortie controls.
    pub fn step(
        &mut self,
        state: &SurfaceSortieState,
    ) -> (SurfaceSortieAction, bool, SurfaceMiningAction) {
        let mut action = SurfaceSortieAction::default();
        let mut fasten_held = false;
        let mut mining = SurfaceMiningAction::default();
        self.elapsed_ticks = self.elapsed_ticks.saturating_add(1);
        self.toggle_cooldown = self.toggle_cooldown.saturating_sub(1);
        self.recipe_cycle_cooldown = self.recipe_cycle_cooldown.saturating_sub(1);

        let Some(pilot) = state.pilots.get(self.player) else {
            self.stage = ForwardOutpostStage::Done;
            return (action, fasten_held, mining);
        };
        if pilot.aboard_ship() {
            self.stage = ForwardOutpostStage::Done;
            return (action, fasten_held, mining);
        }
        if self.reboard_when_done {
            let ship_alive = state
                .world
                .ships
                .get(pilot.vehicle.0)
                .is_some_and(|s| !s.dead && s.form == ShipForm::Ship);
            if !ship_alive {
                self.stage = ForwardOutpostStage::Done;
                return (action, fasten_held, mining);
            }
        }
        let Some(suit) = state.spaceling_snapshot(self.player) else {
            return (action, fasten_held, mining);
        };
        if suit.needs_get_up() {
            self.hop_ticks = 0;
            self.carry = None;
            self.carry_settled_ticks = 0;
            action.primary_held = self.elapsed_ticks % 18 < 6;
            if suit.get_up_attempts >= 8
                && matches!(
                    suit.get_up_result,
                    engine_rapier::spaceling::SpacelingGetUpResult::NoSupport
                        | engine_rapier::spaceling::SpacelingGetUpResult::Blocked
                )
            {
                let dir = if (self.elapsed_ticks / 75).is_multiple_of(2) {
                    1.0
                } else {
                    -1.0
                };
                action.horizontal = 0.75 * dir;
            }
            return (action, fasten_held, mining);
        }

        let frame = state.planet_frame(self.planet);
        let suit_up = (suit.motion.position - frame.position).normalized();
        let suit_right = Vec2::new(suit_up.y, -suit_up.x);
        let jetpack_charge = pilot
            .body()
            .and_then(|b| b.jetpack())
            .map_or(1.0, |j| j.charge);
        let held_entity = pilot
            .body()
            .and_then(|b| b.grip(&state.world.physics.world))
            .map(|g| g.collider.entity);

        // If perched atop our own parked starship hull/wing during any surface
        // stage, step cleanly off onto surrounding planet bedrock first.
        let ship_body_id = state.world.physics.ship_body(pilot.vehicle.0).entity;
        if suit
            .support
            .is_some_and(|s| s.collider.entity == ship_body_id)
        {
            let ship_pos = state
                .world
                .physics
                .world
                .motion(state.world.physics.ship_body(pilot.vehicle.0))
                .map_or_else(
                    || {
                        state
                            .world
                            .ships
                            .get(pilot.vehicle.0)
                            .map_or(suit.motion.position, |s| s.position + SHIP_PIVOT)
                    },
                    |m| m.position,
                );
            let ship_up = (ship_pos - frame.position).normalized();
            let arc_from_ship = -libm::atan2f(
                ship_up.x * suit_up.y - ship_up.y * suit_up.x,
                ship_up.dot(suit_up),
            );
            action.horizontal = if arc_from_ship.abs() > 0.002 {
                arc_from_ship.signum() * 0.85
            } else {
                self.search_dir * 0.85
            };
            return (action, fasten_held, mining);
        }

        // Locate friendly ForwardOutpost on `self.planet`, if already deployed.
        let outpost = state
            .world
            .terrain
            .forward_outposts
            .iter()
            .find(|o| o.planet == self.planet && state.world.same_side(o.owner, self.player));

        // Autonomous safety/abort checks when flying a full colonization sortie.
        if self.reboard_when_done {
            let claim_lost = state
                .claim_observation(self.planet, self.player)
                .is_none_or(|c| {
                    !c.owner
                        .is_some_and(|o| state.world.same_side(o.index(), self.player))
                });
            let turret_armed = outpost.is_some_and(|o| {
                o.turret
                    .as_ref()
                    .is_some_and(|t| t.anchored(&state.world.physics.world))
            });
            let threat_range = if turret_armed {
                EMERGENCY_UPGRADE_HOSTILE_RANGE
            } else {
                EMERGENCY_HOSTILE_RANGE
            };
            let close_hostile = state.pilots.iter().enumerate().any(|(seat, other)| {
                seat != self.player
                    && !state.world.same_side(seat, self.player)
                    && other.aboard_ship()
                    && state.world.ships.get(other.vehicle.0).is_some_and(|s| {
                        !s.dead
                            && (s.position + SHIP_PIVOT).distance_to(suit.motion.position)
                                < threat_range
                    })
            });
            if self.aborting
                || claim_lost
                || close_hostile
                || self.elapsed_ticks >= MAX_OUTPOST_SURFACE_TICKS
            {
                self.aborting = true;
                return self.walk_and_board_ship(state, &suit, frame, suit_up, held_entity);
            }
        }

        let Some(outpost) = outpost else {
            self.stage = ForwardOutpostStage::DeployFoundry;
            let ship_body_id = state.world.physics.ship_body(pilot.vehicle.0).entity;
            let ship_pos = state
                .world
                .physics
                .world
                .motion(state.world.physics.ship_body(pilot.vehicle.0))
                .map_or_else(
                    || {
                        state
                            .world
                            .ships
                            .get(pilot.vehicle.0)
                            .map_or(suit.motion.position, |s| s.position + SHIP_PIVOT)
                    },
                    |m| m.position,
                );
            let ship_up = (ship_pos - frame.position).normalized();
            let ship_radius = (ship_pos - frame.position).length().max(12.0);
            let arc_from_ship = -libm::atan2f(
                ship_up.x * suit_up.y - ship_up.y * suit_up.x,
                ship_up.dot(suit_up),
            ) * ship_radius;

            // If perched atop our own parked starship hull/wing, step cleanly
            // off onto surrounding planet bedrock (away from the hull center).
            if suit
                .support
                .is_some_and(|s| s.collider.entity == ship_body_id)
            {
                let off_dir = if arc_from_ship.abs() > 0.1 {
                    arc_from_ship.signum()
                } else {
                    self.search_dir
                };
                action.horizontal = off_dir * 0.85;
                return (action, fasten_held, mining);
            }

            if !suit.grounded() {
                self.ungrounded_ticks = self.ungrounded_ticks.saturating_add(1);
                // Let gravity pull the spaceling cleanly onto bedrock after
                // stepping out of the hatch. Only pulse a tiny hop if physically
                // floating in water (`is_point_submerged`) and still low.
                let suit_r = (suit.motion.position - frame.position).length();
                if self.ungrounded_ticks > 25
                    && (state.world.is_point_submerged(suit.motion.position)
                        || state
                            .world
                            .is_world_point_wet(self.planet, suit.motion.position, 1.2))
                    && suit_r < ship_radius + 2.5
                {
                    let dir = if arc_from_ship.abs() > 7.0 {
                        -arc_from_ship.signum()
                    } else {
                        self.search_dir
                    };
                    action.horizontal = dir * 0.85;
                    action.primary_held = self.ungrounded_ticks % 36 < 6;
                }
                return (action, fasten_held, mining);
            }
            self.ungrounded_ticks = 0;
            if let Some(deploy) = state.forward_outpost_deploy_observation(self.player) {
                if deploy.can_deploy {
                    self.deploy_search_ticks = 0;
                    fasten_held = true;
                } else if deploy.kit_loaded {
                    self.deploy_search_ticks = self.deploy_search_ticks.saturating_add(1);
                    if self.reboard_when_done && self.deploy_search_ticks >= MAX_DEPLOY_SEARCH_TICKS
                    {
                        self.aborting = true;
                        return self.walk_and_board_ship(state, &suit, frame, suit_up, held_entity);
                    }
                    // If only waiting to settle still (`relative_speed > 0.30`), hold still!
                    if deploy.blocked_reason == Some("stand still to deploy")
                        || deploy.blocked_reason == Some("stand upright to deploy")
                    {
                        return (action, fasten_held, mining);
                    }
                    // Sweep cleanly within ±11 m of the parked starship so we
                    // clear any base/water/slope without leaving deploy range.
                    if arc_from_ship > 10.5 {
                        self.search_dir = -1.0;
                    } else if arc_from_ship < -10.5 {
                        self.search_dir = 1.0;
                    }
                    if (arc_from_ship - self.last_x).abs() < 0.01 {
                        self.stuck_ticks = self.stuck_ticks.saturating_add(1);
                    } else {
                        self.stuck_ticks = 0;
                    }
                    self.last_x = arc_from_ship;
                    if self.stuck_ticks > 16 {
                        action.primary_held = true;
                        if self.stuck_ticks > 48 {
                            self.stuck_ticks = 0;
                            self.search_dir = -self.search_dir;
                        }
                    }
                    action.horizontal = self.search_dir * 0.75;
                } else if self.reboard_when_done {
                    self.aborting = true;
                    return self.walk_and_board_ship(state, &suit, frame, suit_up, held_entity);
                }
            } else {
                // `forward_outpost_deploy_observation` is briefly None while
                // the spaceling steps off the ship hull onto planet ground;
                // steer back inside `OUTPOST_SHIP_RANGE` if too far, otherwise
                // step slightly clear of the ship hull.
                self.deploy_search_ticks = self.deploy_search_ticks.saturating_add(1);
                if self.reboard_when_done
                    && (!pilot.outpost_kit_loaded
                        || self.deploy_search_ticks >= MAX_DEPLOY_SEARCH_TICKS)
                {
                    self.aborting = true;
                    return self.walk_and_board_ship(state, &suit, frame, suit_up, held_entity);
                }
                let dir = if arc_from_ship.abs() > 12.0 {
                    -arc_from_ship.signum()
                } else {
                    self.search_dir
                };
                action.horizontal = dir * 0.65;
            }
            return (action, fasten_held, mining);
        };

        let world = &state.world.physics.world;
        let Some(hearth_pose) = world.motion(outpost.foundry.hearth.timber.body) else {
            return (action, fasten_held, mining);
        };
        let hearth_pos = hearth_pose.position;
        let (_, pad_up, pad_right) = outpost.pad_pose(frame);

        // Re-anchor hearth if cratered.
        if !outpost.foundry.anchored(world) {
            self.stage = ForwardOutpostStage::DeployFoundry;
            let h_up = (hearth_pos - frame.position).normalized();
            let arc_dx = -libm::atan2f(suit_up.x * h_up.y - suit_up.y * h_up.x, suit_up.dot(h_up))
                * outpost.surface_radius;
            let dist = suit.motion.position.distance_to(hearth_pos);
            if held_entity.is_some() && self.toggle_cooldown == 0 {
                action.brake_held = true;
                self.toggle_cooldown = 8;
            } else if dist > 1.55 || arc_dx.abs() > 0.95 {
                action.horizontal = arc_dx.signum() * 0.85;
                if (arc_dx - self.last_x).abs() < 0.01 {
                    self.stuck_ticks = self.stuck_ticks.saturating_add(1);
                } else {
                    self.stuck_ticks = 0;
                }
                self.last_x = arc_dx;
                if self.stuck_ticks > 15 {
                    action.primary_held = true;
                    if self.stuck_ticks > 50 {
                        self.stuck_ticks = 0;
                    }
                }
            } else {
                fasten_held = true;
            }
            return (action, fasten_held, mining);
        }

        // First priority: if a freshly cast or unbolted DefenseTurret sits on
        // the hearth or ground, carry it onto solid bedrock and bolt its anchor.
        if let Some(turret) = outpost.turret.as_ref()
            && !turret.anchored(world)
        {
            self.stage = ForwardOutpostStage::DeployTurret;
            let Some(t_pose) = world.motion(turret.body.body) else {
                return (action, fasten_held, mining);
            };
            let target = outpost.turret_anchor_world(frame);
            let on_foundry = world
                .surface_contacts(solid(turret.body))
                .any(|c| c.collider.entity == outpost.ids.foundry);
            if held_entity == Some(outpost.ids.defense_turret) {
                let to_target = (target - t_pose.position).dot(pad_right);
                let clear_of_hearth = (t_pose.position - hearth_pos).dot(pad_right).abs() >= 1.65;
                if (to_target.abs() <= 0.45 || clear_of_hearth) && !on_foundry {
                    if self.toggle_cooldown == 0 {
                        action.brake_held = true;
                        self.toggle_cooldown = 12;
                    }
                } else {
                    let dir = if to_target.abs() > 0.05 {
                        to_target.signum()
                    } else {
                        outpost.turret_offset_x.signum()
                    };
                    action.horizontal = dir * 0.9;
                    if suit.grounded() && self.hop_ticks == 0 {
                        self.hop_ticks = 18;
                    }
                    if self.hop_ticks > 0 {
                        action.primary_held = true;
                        self.hop_ticks -= 1;
                    }
                }
                return (action, fasten_held, mining);
            }
            if held_entity.is_some() {
                if self.toggle_cooldown == 0 {
                    action.brake_held = true;
                    self.toggle_cooldown = 8;
                }
                return (action, fasten_held, mining);
            }
            // If turret is off foundry and on bedrock, bolt it down.
            let t_up = (t_pose.position - frame.position).normalized();
            let t_right = Vec2::new(t_up.y, -t_up.x);
            let t_dist = suit.motion.position.distance_to(t_pose.position);
            let bedrock_ok = !on_foundry
                && DefenseTurret::flat_mount_offset(t_pose.angle, t_up).is_some()
                && bedrock_support_ray(
                    &state.world.physics,
                    self.planet,
                    t_pose.position,
                    t_up,
                    t_right,
                    1.40,
                    0.95,
                    Some(outpost.ids.defense_turret),
                )
                .is_some();
            if bedrock_ok {
                let reach = if turret.anchoring_elapsed > 0.0 {
                    defense::TURRET_REACH_RANGE - 0.10
                } else {
                    defense::TURRET_REACH_RANGE - 0.50
                };
                if t_dist > reach {
                    let dx = (t_pose.position - suit.motion.position).dot(suit_right);
                    action = self.walk_or_hop_toward(dx, 0.85, 0.70, 22, &suit, jetpack_charge);
                } else {
                    self.hop_ticks = 0;
                    self.stuck_ticks = 0;
                    if suit.relative_speed.abs() > 0.10 {
                        action.horizontal = (-suit.relative_speed * 1.4).clamp(-0.35, 0.35);
                    }
                    fasten_held = true;
                }
                return (action, fasten_held, mining);
            }
            // Otherwise walk/hop up onto the hearth beside the turret and grip it.
            let dx = (t_pose.position - suit.motion.position).dot(suit_right);
            if dx.abs() > 0.65 {
                action.horizontal = dx.signum() * 0.85;
                if (dx - self.last_x).abs() < 0.01 {
                    self.stuck_ticks = self.stuck_ticks.saturating_add(1);
                } else {
                    self.stuck_ticks = 0;
                }
                self.last_x = dx;
                if self.stuck_ticks > 14 {
                    action.primary_held = true;
                    if self.stuck_ticks > 32 {
                        self.stuck_ticks = 0;
                    }
                }
            } else if self.toggle_cooldown == 0 {
                action.horizontal = if dx.abs() > 0.05 {
                    dx.signum() * 0.25
                } else {
                    0.0
                };
                action.brake_held = true;
                self.toggle_cooldown = 10;
            }
            return (action, fasten_held, mining);
        }

        // Choose the next physical build/economy recipe for this outpost:
        // 1. Anti-air DefenseTurret (essential protection)
        // 2. Overhead 140 HP FoundryCanopy (hardens outpost into a stronghold)
        // 3. Base MineralIngot (+25 minerals) while an operational friendly
        //    Base on this planet is stalled waiting on minerals for a tank
        //    (capped at `MAX_INGOTS_PER_SORTIE` = +50 minerals per sortie).
        let initial_minerals = *self
            .initial_minerals_smelted
            .get_or_insert(outpost.foundry.minerals_smelted);
        let ingots_smelted = ((outpost.foundry.minerals_smelted - initial_minerals)
            / f64::from(FOUNDRY_MINERAL_INGOT_UNITS))
        .floor()
        .max(0.0) as u32;
        let turret_anchored = outpost.turret.as_ref().is_some_and(|t| t.anchored(world));
        let canopy_anchored = outpost
            .canopy
            .as_ref()
            .is_some_and(|c| c.anchored(world, true));
        let owner_id = pilot.owner;
        let base_needs_minerals = state.base_needs_minerals_for(self.planet, owner_id);
        let base_waiting_minerals = state.base_waiting_for_minerals_for(self.planet, owner_id);
        let crucible = hearth_pos + pad_up * (FOUNDRY_HALF.y + 0.22);
        let staged_salvage = state.staged_hopper_salvage_mass(crucible);
        let has_any_salvage = state
            .nearest_salvage_ingot_on_planet(
                self.planet,
                hearth_pos,
                Some(crucible),
                OUTPOST_SALVAGE_RANGE,
                0.025,
            )
            .is_some()
            || state
                .nearest_cuttable_salvage_on_planet(
                    self.planet,
                    hearth_pos,
                    OUTPOST_SALVAGE_RANGE,
                    0.025,
                )
                .is_some();
        let has_ore_or_boulder = !outpost.feedstock.is_empty()
            || has_any_salvage
            || staged_salvage >= 0.025
            || state
                .nearest_ore_cell_on_planet(self.planet, hearth_pos)
                .is_some();

        let target_recipe = if !turret_anchored {
            Some(FoundryRecipe::DefenseTurret)
        } else if self.build_canopy
            && !self.skip_canopy
            && !canopy_anchored
            && has_ore_or_boulder
            && (!self.reboard_when_done
                || self.elapsed_ticks < CANOPY_TIME_CUTOFF
                || !outpost.feedstock.is_empty()
                || has_any_salvage)
        {
            Some(FoundryRecipe::FoundryCanopy)
        } else if self.smelt_minerals
            && (base_waiting_minerals
                || (base_needs_minerals
                    && (!outpost.feedstock.is_empty()
                        || has_any_salvage
                        || staged_salvage >= 0.025)))
            && ingots_smelted < MAX_INGOTS_PER_SORTIE
            && has_ore_or_boulder
            && (!self.reboard_when_done
                || self.elapsed_ticks < MINERAL_TIME_CUTOFF
                || !outpost.feedstock.is_empty()
                || has_any_salvage)
        {
            Some(FoundryRecipe::MineralIngot)
        } else {
            None
        };

        let Some(target_recipe) = target_recipe else {
            if self.reboard_when_done {
                return self.walk_and_board_ship(state, &suit, frame, suit_up, held_entity);
            }
            self.stage = ForwardOutpostStage::Done;
            if held_entity.is_some() && self.toggle_cooldown == 0 {
                action.brake_held = true;
                self.toggle_cooldown = 8;
            }
            return (action, fasten_held, mining);
        };

        // Check if ore or salvaged alloy ingot(s) are already staged in the hopper for `target_recipe`.
        let hopper_charge = outpost.foundry.hopper_feedstock(
            world,
            &outpost.feedstock,
            &outpost.ore_boulders,
            &state.world.terrain.salvage.ingots,
            target_recipe.output_mass(),
            pad_up,
        );
        if let Some(charge) = hopper_charge {
            self.stage = match target_recipe {
                FoundryRecipe::DefenseTurret => ForwardOutpostStage::SmeltTurret,
                FoundryRecipe::FoundryCanopy => ForwardOutpostStage::SmeltCanopy,
                FoundryRecipe::MineralIngot => ForwardOutpostStage::SmeltMinerals,
                _ => ForwardOutpostStage::SmeltTurret,
            };
            if held_entity.is_some() {
                if self.toggle_cooldown == 0 {
                    action.brake_held = true;
                    self.toggle_cooldown = 10;
                }
                return (action, fasten_held, mining);
            }
            let dist = suit.motion.position.distance_to(hearth_pos);
            let along = (suit.motion.position - hearth_pos).dot(suit_right);
            // Cycle the active foundry mold via the ordinary `Y / T` recipe key
            // whenever the hearth currently points at a different recipe.
            if outpost.active_recipe(world, base_needs_minerals) != Some(target_recipe) {
                if dist > 1.75 {
                    let dx = (hearth_pos - suit.motion.position).dot(suit_right);
                    action = self.walk_or_hop_toward(dx, 0.85, 0.70, 20, &suit, jetpack_charge);
                } else if self.recipe_cycle_cooldown == 0 {
                    self.stuck_ticks = 0;
                    mining.cycle = true;
                    self.recipe_cycle_cooldown = 10;
                }
                return (action, fasten_held, mining);
            }
            let (pad_origin, _, _) = outpost.pad_pose(frame);
            let bed_clear = FieldFoundry::casting_bed_clear(
                world,
                outpost.ids.foundry,
                target_recipe,
                Some(charge),
                pad_origin,
                pad_up,
                pad_right,
                Vec2::new(1.55, 0.12),
            );
            let reach = super::super::foundry::FOUNDRY_REACH_RANGE - 0.05;
            if dist > reach {
                let dx = (hearth_pos - suit.motion.position).dot(suit_right);
                action = self.walk_or_hop_toward(dx, 0.85, 0.70, 20, &suit, jetpack_charge);
            } else if !bed_clear {
                let away = if along.abs() > 0.05 {
                    along.signum()
                } else {
                    -outpost.turret_offset_x.signum()
                };
                action.horizontal = away * 0.85;
                if target_recipe == FoundryRecipe::FoundryCanopy && along.abs() > 1.25 {
                    self.canopy_blocked_ticks = self.canopy_blocked_ticks.saturating_add(1);
                    if self.canopy_blocked_ticks > 150 {
                        // Parked ship wing or overhanging cliff blocks the 3.9 m
                        // canopy envelope; skip canopy cleanly rather than stall.
                        self.skip_canopy = true;
                        self.canopy_blocked_ticks = 0;
                    }
                }
            } else if outpost.foundry.smelt_elapsed > 0.0 || jetpack_charge >= 0.65 {
                // Ensure the suit's unified energy pool has enough charge to
                // finish the full 1.5 s induction pour without hitting the
                // low-energy cutoff and resetting in a 1-tick sawtooth loop.
                self.canopy_blocked_ticks = 0;
                if suit.relative_speed.abs() > 0.10 {
                    action.horizontal = (-suit.relative_speed * 1.4).clamp(-0.35, 0.35);
                }
                fasten_held = true;
            }
            return (action, fasten_held, mining);
        }

        // If a calved ore boulder OR a qualifying salvaged alloy ingot/plate
        // exists off the hearth, haul it onto the hearth hopper first.
        let min_needed = (target_recipe.output_mass() - staged_salvage).max(0.025);
        let haul_target = state
            .nearest_salvage_ingot_on_planet(
                self.planet,
                hearth_pos,
                Some(crucible),
                OUTPOST_SALVAGE_RANGE,
                min_needed,
            )
            .map(|(id, pos, _)| (id, pos))
            .or_else(|| {
                // If we hold a smaller salvage plate (45 kg) and another plate
                // or cuttable wreck can pair with it to reach 72 kg, stage it!
                let have_second_plate = state
                    .world
                    .terrain
                    .salvage
                    .ingots
                    .values()
                    .filter(|i| {
                        world.motion(i.piece.body).is_some_and(|m| {
                            m.position.distance_to(hearth_pos) <= OUTPOST_SALVAGE_RANGE
                        })
                    })
                    .count()
                    >= 2
                    || state
                        .nearest_cuttable_salvage_on_planet(
                            self.planet,
                            hearth_pos,
                            OUTPOST_SALVAGE_RANGE,
                            super::super::salvage::SALVAGE_PLATE_MASS,
                        )
                        .is_some();
                if staged_salvage <= 1e-4 && have_second_plate {
                    state
                        .nearest_salvage_ingot_on_planet(
                            self.planet,
                            hearth_pos,
                            Some(crucible),
                            OUTPOST_SALVAGE_RANGE,
                            super::super::salvage::SALVAGE_PLATE_MASS,
                        )
                        .map(|(id, pos, _)| (id, pos))
                } else {
                    None
                }
            })
            .or_else(|| {
                outpost.feedstock.iter().find_map(|piece| {
                    let p = world.motion(piece.body)?.position;
                    Some((piece.body.entity, p))
                })
            });
        if let Some((boulder_id, b_pos)) = haul_target {
            self.stage = ForwardOutpostStage::HaulOre;
            let hopper = hearth_pos + pad_up * (FOUNDRY_HALF.y + 0.28);
            let standing_on_boulder = suit
                .support
                .is_some_and(|s| s.collider.entity == boulder_id);
            if held_entity == Some(boulder_id) {
                if standing_on_boulder {
                    self.carry = None;
                    self.carry_settled_ticks = 0;
                    if self.toggle_cooldown == 0 {
                        action.brake_held = true;
                        self.toggle_cooldown = 12;
                    }
                    action.horizontal = -0.75;
                    return (action, fasten_held, mining);
                }
                let b_up = (b_pos - frame.position).normalized();
                let h_up = (hopper - frame.position).normalized();
                let arc_angle = libm::atan2f(b_up.x * h_up.y - b_up.y * h_up.x, b_up.dot(h_up));
                // Clockwise (+suit_right) is negative CCW angle.
                let to_hopper = -arc_angle * outpost.surface_radius;
                let along_hearth = (b_pos - hearth_pos).dot(pad_right).abs();
                let dist_hopper = b_pos.distance_to(hopper);
                if dist_hopper <= 0.85 && along_hearth <= 0.65 {
                    self.hop_ticks = 0;
                    self.carry = None;
                    self.carry_settled_ticks = 0;
                    if self.toggle_cooldown == 0 {
                        action.brake_held = true;
                        self.toggle_cooldown = 12;
                    }
                } else if let Some(pack) = pilot.body().and_then(|b| b.jetpack()) {
                    // Use canonical `engine_rapier::spaceling::jetpack::Carry`
                    // so takeoff taps jump, coasts 0.08 s to arm the jetpack
                    // without tearing the grip loose, climbs cleanly over any
                    // uphill slope or hearth lip, and brakes smoothly onto the
                    // crucible hopper!
                    let carry = self
                        .carry
                        .get_or_insert_with(engine_rapier::spaceling::jetpack::Carry::default);
                    if carry.launched() && suit.grounded() {
                        self.carry_settled_ticks = self.carry_settled_ticks.saturating_add(1);
                        if self.carry_settled_ticks > 24 {
                            // Landed short of the crucible: reset Carry for another hop.
                            *carry = engine_rapier::spaceling::jetpack::Carry::default();
                            self.carry_settled_ticks = 0;
                        }
                    } else {
                        self.carry_settled_ticks = 0;
                    }
                    let spec = SurfaceSortieState::spec();
                    // When near the hearth, compensate for lateral hand offset
                    // so a carried 75 kg ingot/boulder lands centered over the
                    // crucible rather than dangling off the near lip.
                    let hand_offset_x = if to_hopper.abs() < 2.2 {
                        (b_pos - suit.motion.position)
                            .dot(pad_right)
                            .clamp(-0.55, 0.55)
                    } else {
                        0.0
                    };
                    let goal_pos = hearth_pos - pad_right * hand_offset_x
                        + pad_up * (FOUNDRY_HALF.y + spec.half_height() + 0.06);
                    let goal_vel = motion::point_velocity(frame, goal_pos);
                    let ctrl = carry.control(
                        &suit,
                        pack,
                        engine_rapier::navigation::NavigationGoal {
                            id: 0,
                            position: goal_pos,
                            velocity: goal_vel,
                            arrival: None,
                            deadline_ticks: None,
                        },
                        1.0 / 60.0,
                    );
                    action.horizontal = ctrl.walk;
                    action.primary_held = ctrl.jump_held;
                    // On a sloped mine-pit floor, brace gently against surface
                    // slip so `Carry`'s steady-takeoff gate (`|v| <= 0.25`) can
                    // settle and launch cleanly.
                    if !carry.launched()
                        && suit.grounded()
                        && ctrl.walk == 0.0
                        && !ctrl.jump_held
                        && suit.relative_speed.abs() > 0.18
                    {
                        action.horizontal = (-suit.relative_speed * 1.5).clamp(-0.55, 0.55);
                    }
                } else {
                    action.horizontal = to_hopper.signum() * 0.85;
                }
                return (action, fasten_held, mining);
            }
            self.carry = None;
            self.carry_settled_ticks = 0;
            if held_entity.is_some() {
                self.hop_ticks = 0;
                if self.toggle_cooldown == 0 {
                    action.brake_held = true;
                    self.toggle_cooldown = 8;
                }
                return (action, fasten_held, mining);
            }
            let b_up = (b_pos - frame.position).normalized();
            let arc_angle =
                libm::atan2f(suit_up.x * b_up.y - suit_up.y * b_up.x, suit_up.dot(b_up));
            let dx = -arc_angle * outpost.surface_radius;
            let dist = suit.motion.position.distance_to(b_pos);
            let stand_side = if (self.grip_attempts / 3).is_multiple_of(2) {
                -1.0
            } else {
                1.0
            };
            let b_vel = world.motion(physics::primary_body(boulder_id)).map_or_else(
                || motion::point_velocity(frame, b_pos),
                |m| m.linear_velocity,
            );
            // Measure approach velocity relative to the target boulder in the
            // planet's local tangent frame rather than `suit.relative_speed`,
            // which falls back to absolute world velocity while airborne on an
            // orbiting planet.
            let rel_tangent_speed = (suit.motion.linear_velocity - b_vel).dot(suit_right);
            let dy = (b_pos - suit.motion.position).dot(suit_up);
            if standing_on_boulder || dist > 1.05 || dx.abs() > 0.72 || dx.abs() < 0.25 {
                if self.hop_ticks > 0 {
                    action = self.step_jetpack_hop(dx.signum() * 0.75, 22);
                    return (action, fasten_held, mining);
                }
                action.horizontal = if standing_on_boulder || dx.abs() < 0.25 {
                    stand_side * 0.75
                } else {
                    dx.signum() * 0.85
                };
                // Brake grounded runaway overspeed toward the boulder (above
                // normal 0.85 * 5.0 = 4.25 m/s walking speed, e.g. sprinting
                // downhill after a dropped carry) using boulder-relative
                // surface tangent velocity so orbital planet motion while
                // airborne never causes false reverse braking.
                if suit.grounded()
                    && !standing_on_boulder
                    && dist <= 1.40
                    && rel_tangent_speed * dx.signum() > 4.35
                {
                    action.horizontal = 0.0;
                }
                let moved = (dx - self.last_x).abs();
                if moved < 0.01 {
                    self.stuck_ticks = self.stuck_ticks.saturating_add(1);
                } else {
                    self.stuck_ticks = 0;
                }
                self.last_x = dx;
                if (self.stuck_ticks > 18 || (dy > 0.55 && dist > 1.05 && dist <= 2.2))
                    && suit.grounded()
                    && jetpack_charge >= 0.45
                {
                    self.hop_ticks = 22;
                    self.stuck_ticks = 0;
                    action = self.step_jetpack_hop(dx.signum() * 0.75, 22);
                }
            } else if self.toggle_cooldown == 0 {
                self.hop_ticks = 0;
                action.horizontal = if dx.abs() > 0.05 {
                    dx.signum() * 0.25
                } else {
                    stand_side * 0.35
                };
                action.brake_held = true;
                self.toggle_cooldown = 12;
                self.grip_attempts = self.grip_attempts.wrapping_add(1);
            }
            return (action, fasten_held, mining);
        }

        // If a cuttable battlefield wreck or spent HeavyBooster lies near the
        // outpost, walk over and plasma torch-cut an alloy ingot from it before
        // quarrying fresh planetary ore.
        let cut_min_yield = if staged_salvage + super::super::salvage::SALVAGE_PLATE_MASS + 1e-5
            >= target_recipe.output_mass()
        {
            super::super::salvage::SALVAGE_PLATE_MASS
        } else {
            min_needed
        };
        if let Some((_wreck_id, wreck_pos, _kind)) = state.nearest_cuttable_salvage_on_planet(
            self.planet,
            hearth_pos,
            OUTPOST_SALVAGE_RANGE,
            cut_min_yield,
        ) {
            self.stage = ForwardOutpostStage::SalvageWreck;
            self.carry = None;
            self.carry_settled_ticks = 0;
            if held_entity.is_some() {
                if self.toggle_cooldown == 0 {
                    action.brake_held = true;
                    self.toggle_cooldown = 10;
                }
                return (action, fasten_held, mining);
            }
            let w_up = (wreck_pos - frame.position).normalized();
            let arc_angle =
                libm::atan2f(suit_up.x * w_up.y - suit_up.y * w_up.x, suit_up.dot(w_up));
            let dx = -arc_angle * outpost.surface_radius;
            let dist = suit.motion.position.distance_to(wreck_pos);
            let cutting = state
                .salvage_observation(self.player)
                .is_some_and(|s| s.cutting);
            if dist > super::super::salvage::TORCH_REACH_RANGE - 0.35 && !cutting {
                if self.hop_ticks > 0 {
                    action = self.step_jetpack_hop(dx.signum() * 0.75, 22);
                    return (action, fasten_held, mining);
                }
                action.horizontal = dx.signum() * 0.85;
                if (dx - self.last_x).abs() < 0.01 {
                    self.stuck_ticks = self.stuck_ticks.saturating_add(1);
                } else {
                    self.stuck_ticks = 0;
                }
                self.last_x = dx;
                if self.stuck_ticks > 18 && suit.grounded() && jetpack_charge >= 0.45 {
                    self.hop_ticks = 22;
                    self.stuck_ticks = 0;
                    action = self.step_jetpack_hop(dx.signum() * 0.75, 22);
                }
            } else if suit.grounded()
                && suit.relative_speed.abs() <= 0.20
                && (cutting || jetpack_charge >= 0.72)
            {
                self.hop_ticks = 0;
                self.stuck_ticks = 0;
                fasten_held = true;
            }
            return (action, fasten_held, mining);
        }

        // Otherwise walk along the curved planet arc to nearest natural golden ORE vein and mine!
        self.stage = ForwardOutpostStage::MineOre;
        if held_entity.is_some() && self.toggle_cooldown == 0 {
            action.brake_held = true;
            self.toggle_cooldown = 8;
            return (action, fasten_held, mining);
        }
        if let Some(ore_world) = state.nearest_ore_cell_on_planet(self.planet, hearth_pos) {
            let origin = suit.motion.position + suit_up * 0.2;
            let rel = ore_world - origin;
            let ore_up = (ore_world - frame.position).normalized();
            let arc_dx = -libm::atan2f(
                suit_up.x * ore_up.y - suit_up.y * ore_up.x,
                suit_up.dot(ore_up),
            ) * outpost.surface_radius;
            let dist = rel.length();
            if outpost.total_ore_cells_mined != self.last_ore_mined {
                self.last_ore_mined = outpost.total_ore_cells_mined;
                self.mine_stall_ticks = 0;
            }
            if dist > 2.4 {
                if self.hop_ticks > 0 {
                    action = self.step_jetpack_hop(arc_dx.signum() * 0.85, 32);
                    return (action, fasten_held, mining);
                }
                action.horizontal = arc_dx.signum() * 0.95;
                if (arc_dx - self.last_x).abs() < 0.01 {
                    self.stuck_ticks = self.stuck_ticks.saturating_add(1);
                } else {
                    self.stuck_ticks = 0;
                }
                self.last_x = arc_dx;
                if self.stuck_ticks > 15 && suit.grounded() && jetpack_charge >= 0.65 {
                    self.hop_ticks = 32;
                    self.stuck_ticks = 0;
                    action = self.step_jetpack_hop(arc_dx.signum() * 0.85, 32);
                }
            } else {
                self.mine_stall_ticks = self.mine_stall_ticks.saturating_add(1);
                if self.mine_stall_ticks > 32 && self.mine_stall_ticks <= 56 {
                    // Reposition slightly along the rock lip if an edge or lip occludes the beam.
                    action.horizontal = if arc_dx >= 0.0 { -0.75 } else { 0.75 };
                    if self.mine_stall_ticks == 56 {
                        self.mine_stall_ticks = 0;
                    }
                } else {
                    mining.held = true;
                    mining.aim = rel.normalized();
                }
            }
        } else if self.reboard_when_done {
            // Natural golden ORE exhausted on this world; return cleanly to orbit.
            self.aborting = true;
            return self.walk_and_board_ship(state, &suit, frame, suit_up, held_entity);
        }
        (action, fasten_held, mining)
    }
}
