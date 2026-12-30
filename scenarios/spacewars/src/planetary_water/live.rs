//! Live Spacewars gameplay integration for planetary polar oceans and
//! multi-gravity ballistic droplets (Milestone 2 of #1044).
//!
//! Opt-in per planet via [`SpacewarsState::enable_planet_water`]: when
//! `SpacewarsState.planetary_water` is `None`, existing Spacewars matches and
//! deterministic AI baselines execute zero water code and remain bit-identical.

use std::collections::BTreeSet;
use std::f64::consts::{PI, TAU};

use engine_common::{
    Action, Camera2, RenderColor, RenderFrame, RenderPolygon, RenderPrimitive, RenderText,
    Scenario, TextAnchor,
};
use engine_core::{Color, SpacewarsConfig, Vec2};
use engine_gravity::{GravityId, GravityParticipant};
use engine_rapier::spaceling::swimming as spaceling_swim;
use engine_rapier::world::{BodyId as PhysicsBodyId, PhysicsId};
use engine_terrain::{Brush, EditMode, TerrainEdit};
use engine_water::planetary::{
    PlanetPose, PlanetWaterSpec, PlanetaryBodyQuery, PlanetaryWaterConfig, PlanetaryWaterError,
    PlanetaryWaterWorld, SplashImpulse, annular_volume,
};

use super::{draw_water, sample_terrain_bed_radii, step_with_spacewars_gravity};
use crate::{
    BODY_BOUNDS_RADIUS_SCALE, DebrisKind, DebrisState, GRAVITY, PLANET_LAYER, PlanetState,
    RenderOptions, ShipForm, SpacewarsScenario, SpacewarsState, SunState, direction_from_rotation,
    physics, player_camera, refresh_player_planet_counts, render_point,
    render_state_with_camera_and_viewport, surface_mass, surface_sortie,
};

const WATER_FIXTURE_ACTION: u32 = 101;
const SHIP_WATER_RADIUS: f32 = 3.8;
const POD_WATER_RADIUS: f32 = 0.9;
const TANK_CHASSIS_WATER_RADIUS: f32 = 1.35;
const TANK_WHEEL_WATER_RADIUS: f32 = 0.45;
const WOOD_WATER_RADIUS: f32 = 0.6;
const WATER_WORLD_BASE_LAYER: i32 = PLANET_LAYER + 2;
const MAX_WATER_VOLUME: f64 = 1.0e12;
const ENTRY_SPLASH_TRIGGER_SUBMERGED: f64 = 0.08;
const ENTRY_SPLASH_REARM_SUBMERGED: f64 = 0.05;

/// Summary diagnostics for live planetary water in a Spacewars world.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PlanetaryWaterDiagnostics {
    pub planets: usize,
    pub droplets: usize,
    /// Surface, droplets, vapor, clouds and soil combined, in liquid-equivalent m².
    pub total_volume: f64,
    pub surface_volume: f64,
    pub droplet_volume: f64,
    pub vapor_volume: f64,
    pub cloud_volume: f64,
    pub soil_volume: f64,
    /// Cumulative bound water used by roots and returned to the air.
    pub transpiration: f64,
    /// Cumulative amount released by clouds since the match began.
    pub rainfall: f64,
    pub inter_body_transfers: u64,
    pub droplets_landed: u64,
    pub entry_splashes: u64,
    pub crater_syncs: u64,
    pub immersed_bodies: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct WaterPlanetSlot {
    pub planet_index: usize,
    pub water_index: usize,
    pub terrain_hash: Option<u64>,
    pub columns: usize,
    pub min_core_radius: f64,
    pub(super) cloud: Option<super::rain::Cloud>,
}

// Per metre of exposed soil, up to 120 mm stored and 40 mm/s absorbed.
pub(crate) const SOIL_DEPTH: f64 = 0.12;
const INFILTRATION_M_S: f64 = 0.04;

impl WaterPlanetSlot {
    pub(super) fn sync_bed(
        &self,
        water: &mut PlanetaryWaterWorld,
        field: &engine_terrain::Terrain,
    ) -> Vec<f64> {
        let mut soil = Vec::new();
        let bed = super::sample_bed(field, self.columns, self.min_core_radius, |col| {
            soil.push(col)
        });
        water
            .update_bed_radii(self.water_index, &bed)
            .expect("sampled terrain");
        if self.cloud.is_some() {
            water
                .set_soil_columns(self.water_index, &soil)
                .expect("sampled columns");
        }
        bed
    }
}

#[derive(Debug, Clone)]
pub(crate) struct SpacewarsWater {
    pub world: PlanetaryWaterWorld,
    pub slots: Vec<WaterPlanetSlot>,
    pub evaporation: Option<super::evaporation::Evaporation>,
    pub(super) schools: Option<Vec<super::fish::School>>,
    /// Live body keys that have already consumed their entry splash and must
    /// emerge below [`ENTRY_SPLASH_REARM_SUBMERGED`] before splashing again.
    pub splash_disarmed: BTreeSet<u64>,
    pub water_fixture: bool,
    pub follow_ship: bool,
    pub previous_controls: [bool; 2],
    pub entry_splashes: u64,
    pub crater_syncs: u64,
    pub last_immersed_bodies: usize,
}

impl SpacewarsWater {
    pub(crate) fn diagnostics(&self) -> PlanetaryWaterDiagnostics {
        let ledger = self.world.ledger();
        PlanetaryWaterDiagnostics {
            planets: self.world.planets().len(),
            droplets: self.world.droplets().len(),
            total_volume: ledger.total_volume,
            surface_volume: ledger.planet_volume,
            droplet_volume: ledger.droplet_volume,
            vapor_volume: ledger.vapor_volume,
            cloud_volume: ledger.cloud_volume,
            soil_volume: ledger.soil_volume,
            transpiration: ledger.transpiration,
            rainfall: ledger.rainfall,
            inter_body_transfers: ledger.inter_body_transfers,
            droplets_landed: ledger.droplets_landed,
            entry_splashes: self.entry_splashes,
            crater_syncs: self.crater_syncs,
            immersed_bodies: self.last_immersed_bodies,
        }
    }
}

/// Edge-triggered controls for the interactive `spacewars-water` fixture:
/// `splash` launches a multi-gravity moon-to-planet splash; `view` toggles
/// between the two-body orbital overview and the follow-ship close-up camera.
pub fn water_fixture_controls(splash: bool, view: bool) -> Action {
    Action::scenario(
        WATER_FIXTURE_ACTION,
        vec![1, u8::from(splash), u8::from(view)],
    )
}

#[inline]
fn wrap_angle_delta(a: f64, b: f64) -> f64 {
    let mut d = (a - b).rem_euclid(TAU);
    if d > PI {
        d -= TAU;
    }
    d
}

fn fallback_planet_velocity(planet: &PlanetState, sun: Option<SunState>) -> Vec2 {
    if sun.is_some() && planet.orbit_radius > 0.0 && planet.orbit_omega != 0.0 {
        let orbit_offset = Vec2::from_radians(planet.orbit_angle) * planet.orbit_radius;
        orbit_offset.rotate_radians(core::f32::consts::FRAC_PI_2) * planet.orbit_omega
    } else {
        Vec2::ZERO
    }
}

/// Reads a planet's current completed pose from Rapier (falling back to
/// `PlanetState` when no Rapier body exists yet).
fn completed_planet_pose(state: &SpacewarsState, planet_index: usize) -> PlanetPose {
    let planet = state.planets[planet_index];
    let body = state.physics.planet_body(planet_index);
    if let Some(motion) = state.physics.world.motion(body) {
        let origin_vel = state
            .physics
            .world
            .velocity_at_point(body, motion.position)
            .unwrap_or(motion.linear_velocity);
        let velocity = if origin_vel.length_squared() > 1e-12 {
            origin_vel
        } else {
            fallback_planet_velocity(&planet, state.sun)
        };
        let omega = if motion.angular_velocity.abs() > 1e-9 {
            f64::from(motion.angular_velocity)
        } else {
            f64::from(planet.wrapper_omega)
        };
        PlanetPose {
            center: motion.position,
            velocity,
            angle: f64::from(motion.angle),
            omega,
        }
    } else {
        PlanetPose {
            center: planet.position,
            velocity: fallback_planet_velocity(&planet, state.sun),
            angle: f64::from(planet.wrapper_angle),
            omega: f64::from(planet.wrapper_omega),
        }
    }
}

/// Reads a planet's pre-step pose at `t` together with the exact kinematic
/// velocity over `[t, t + dt]` toward the scheduled end-of-step `PlanetState`.
fn pre_step_planet_pose(state: &SpacewarsState, planet_index: usize, dt: f32) -> PlanetPose {
    let planet = state.planets[planet_index];
    let body = state.physics.planet_body(planet_index);
    if let Some(motion) = state.physics.world.motion(body) {
        let disp = planet.position - motion.position;
        let angle_delta =
            wrap_angle_delta(f64::from(planet.wrapper_angle), f64::from(motion.angle));
        let velocity = if disp.length_squared() > 1e-12 {
            disp / dt
        } else {
            state
                .physics
                .world
                .velocity_at_point(body, motion.position)
                .filter(|v| v.length_squared() > 1e-12)
                .unwrap_or_else(|| fallback_planet_velocity(&planet, state.sun))
        };
        let omega = if angle_delta.abs() > 1e-12 {
            angle_delta / f64::from(dt)
        } else if motion.angular_velocity.abs() > 1e-9 {
            f64::from(motion.angular_velocity)
        } else {
            f64::from(planet.wrapper_omega)
        };
        PlanetPose {
            center: motion.position,
            velocity,
            angle: f64::from(motion.angle),
            omega,
        }
    } else {
        completed_planet_pose(state, planet_index)
    }
}

fn planet_columns_for_radius(radius: f32) -> usize {
    if radius >= 90.0 {
        256
    } else if radius >= 40.0 {
        128
    } else {
        64
    }
}

fn validate_target_surface(bed_r: f64, ocean_depth: f64) -> Result<f64, PlanetaryWaterError> {
    if !ocean_depth.is_finite() || ocean_depth <= 0.0 {
        return Err(PlanetaryWaterError::InvalidAmount);
    }
    let target_surface = bed_r + ocean_depth;
    let max_area = annular_volume(0.0, target_surface, TAU);
    if !target_surface.is_finite() || !max_area.is_finite() || max_area > MAX_WATER_VOLUME {
        return Err(PlanetaryWaterError::InvalidAmount);
    }
    Ok(target_surface)
}

impl SpacewarsState {
    /// Opts `planet_index` into a dry planetary water shell (zero initial liquid)
    /// synchronized with its destructible terrain bed, ready for basin/lake fills
    /// via [`Self::fill_planet_water_arc`]. Idempotent and atomic on error.
    pub fn enable_planet_water_empty(
        &mut self,
        planet_index: usize,
    ) -> Result<usize, PlanetaryWaterError> {
        let Some(&planet) = self.planets.get(planet_index) else {
            return Err(PlanetaryWaterError::InvalidIndex);
        };
        if !planet.radius.is_finite() || planet.radius <= 0.0 || !planet.mass.is_finite() {
            return Err(PlanetaryWaterError::InvalidPlanet);
        }

        if let Some(water) = &self.planetary_water
            && let Some(slot) = water
                .slots
                .iter()
                .find(|slot| slot.planet_index == planet_index)
        {
            return Ok(slot.water_index);
        }

        // Separate solid bed/fill radius (`BODY_BOUNDS_RADIUS_SCALE * radius`)
        // from the uniform-sphere gravity reference radius (`planet.radius`) so
        // water gravity matches Spacewars' live `spherical_source` everywhere,
        // including inside flooded craters.
        let gravity_ref_r = f64::from(planet.radius);
        let bed_r = f64::from(planet.radius * BODY_BOUNDS_RADIUS_SCALE);
        let columns = planet_columns_for_radius(planet.radius);
        let min_core = (bed_r * 0.1).max(2.0).min(gravity_ref_r);
        let fixed_dt = f64::from(self.config.delta_time()).max(1e-6);
        let surface_gravity = ((f64::from(GRAVITY) / fixed_dt) * f64::from(planet.mass)
            / (gravity_ref_r * gravity_ref_r))
            .max(0.1);

        let (bed_radius, terrain_hash) =
            if let Some(terrain) = self.terrain.planets.get(&planet_index) {
                (
                    sample_terrain_bed_radii(&terrain.field, columns, min_core),
                    Some(terrain.hash),
                )
            } else {
                (vec![bed_r; columns], None)
            };

        let spec = PlanetWaterSpec {
            pose: completed_planet_pose(self, planet_index),
            bed_radius,
            reference_radius: gravity_ref_r,
            surface_gravity,
            min_bed_radius: min_core,
        };
        if !spec.valid() {
            return Err(PlanetaryWaterError::InvalidPlanet);
        }

        if let Some(water) = &mut self.planetary_water {
            let water_index = water.world.add_planet(spec)?;
            water.slots.push(WaterPlanetSlot {
                planet_index,
                water_index,
                terrain_hash,
                columns,
                min_core_radius: min_core,
                cloud: None,
            });
            Ok(water_index)
        } else {
            let world = PlanetaryWaterWorld::new(PlanetaryWaterConfig::default(), vec![spec])?;
            self.planetary_water = Some(Box::new(SpacewarsWater {
                world,
                slots: vec![WaterPlanetSlot {
                    planet_index,
                    water_index: 0,
                    terrain_hash,
                    columns,
                    min_core_radius: min_core,
                    cloud: None,
                }],
                evaporation: None,
                schools: None,
                splash_disarmed: BTreeSet::new(),
                water_fixture: false,
                follow_ship: false,
                previous_controls: [false; 2],
                entry_splashes: 0,
                crater_syncs: 0,
                last_immersed_bodies: 0,
            }));
            Ok(0)
        }
    }

    /// Opts `planet_index` into a live planetary polar ocean filled to
    /// `ocean_depth` meters above its solid surface radius, returning the added
    /// unit-depth liquid volume (m²).
    ///
    /// Idempotent: calling `enable_planet_water` again on an already-enabled
    /// planet returns `Ok(0.0)` without mutating or refilling its ocean (use
    /// [`Self::refill_planet_water`] to top up an existing ocean explicitly).
    /// Errors are atomic and never leave an empty water system installed.
    pub fn enable_planet_water(
        &mut self,
        planet_index: usize,
        ocean_depth: f64,
    ) -> Result<f64, PlanetaryWaterError> {
        let Some(&planet) = self.planets.get(planet_index) else {
            return Err(PlanetaryWaterError::InvalidIndex);
        };
        if !planet.radius.is_finite() || planet.radius <= 0.0 || !planet.mass.is_finite() {
            return Err(PlanetaryWaterError::InvalidPlanet);
        }

        let bed_r = f64::from(planet.radius * BODY_BOUNDS_RADIUS_SCALE);
        let target_surface = validate_target_surface(bed_r, ocean_depth)?;

        if let Some(water) = &self.planetary_water
            && water
                .slots
                .iter()
                .any(|slot| slot.planet_index == planet_index)
        {
            return Ok(0.0);
        }

        let water_index = self.enable_planet_water_empty(planet_index)?;
        self.planetary_water
            .as_deref_mut()
            .expect("installed by enable_planet_water_empty")
            .world
            .fill_to_surface_radius(water_index, target_surface)
    }

    /// Fills an angular lake/sea arc on an already-enabled planet up to
    /// `target_surface_radius` (in planet-local meters), returning volume added.
    pub fn fill_planet_water_arc(
        &mut self,
        planet_index: usize,
        center_angle: f64,
        half_arc: f64,
        target_surface_radius: f64,
    ) -> Result<f64, PlanetaryWaterError> {
        let Some(water) = &mut self.planetary_water else {
            return Err(PlanetaryWaterError::InvalidIndex);
        };
        let Some(slot) = water
            .slots
            .iter()
            .find(|slot| slot.planet_index == planet_index)
        else {
            return Err(PlanetaryWaterError::InvalidIndex);
        };
        water.world.fill_arc_to_surface_radius(
            slot.water_index,
            center_angle,
            half_arc,
            target_surface_radius,
        )
    }

    /// Flood-fills the single connected recessed basin around `center_angle`
    /// below `target_surface_radius`, clamping below the enclosing dry rims so
    /// the lake starts in exact hydrostatic equilibrium.
    pub fn fill_planet_connected_basin(
        &mut self,
        planet_index: usize,
        center_angle: f64,
        target_surface_radius: f64,
    ) -> Result<f64, PlanetaryWaterError> {
        let Some(water) = &mut self.planetary_water else {
            return Err(PlanetaryWaterError::InvalidIndex);
        };
        let Some(slot) = water
            .slots
            .iter()
            .find(|slot| slot.planet_index == planet_index)
        else {
            return Err(PlanetaryWaterError::InvalidIndex);
        };
        water.world.fill_connected_basin_to_radius(
            slot.water_index,
            center_angle,
            target_surface_radius,
        )
    }

    /// Snaps every planetary water slot's start and end pose to the planet's
    /// current Rapier/orbital pose without creating a step-motion splash. Call
    /// after shifting planet orbits at tick 0 (e.g. Planetary Start corridor
    /// widening) before any tick-0 dry-site or evergreen water queries run.
    pub(crate) fn snap_planet_water_poses(&mut self) {
        let Some(water) = self.planetary_water.as_deref() else {
            return;
        };
        let updates: Vec<(usize, PlanetPose)> = water
            .slots
            .iter()
            .map(|slot| {
                (
                    slot.water_index,
                    completed_planet_pose(self, slot.planet_index),
                )
            })
            .collect();
        if let Some(water) = self.planetary_water.as_deref_mut() {
            for (water_index, pose) in updates {
                let _ = water.world.snap_planet_pose(water_index, pose);
            }
        }
    }

    /// Synchronizes an already-enabled planet's water bed and terrain hash
    /// silently after world-generation terrain carving (no crater splash or
    /// crater-sync diagnostic bump).
    pub(crate) fn sync_planet_bed_silently(&mut self, planet_index: usize) {
        let Some(terrain) = self.terrain.planets.get(&planet_index) else {
            return;
        };
        let Some(water) = self.planetary_water.as_deref_mut() else {
            return;
        };
        let Some(slot) = water
            .slots
            .iter_mut()
            .find(|slot| slot.planet_index == planet_index)
        else {
            return;
        };
        slot.sync_bed(&mut water.world, &terrain.field);
        slot.terrain_hash = Some(terrain.hash);
    }

    /// Returns true if `world_point` lies on or beneath standing water on
    /// `planet_index` (with vertical freeboard `margin` in meters). Returns
    /// `false` immediately when planetary water is disabled.
    pub fn is_world_point_wet(&self, planet_index: usize, world_point: Vec2, margin: f32) -> bool {
        let Some(water) = self.planetary_water.as_deref() else {
            return false;
        };
        let Some(slot) = water
            .slots
            .iter()
            .find(|slot| slot.planet_index == planet_index)
        else {
            return false;
        };
        let Some((_bed, surface, depth)) = water
            .world
            .planet_column_at_world(slot.water_index, world_point)
        else {
            return false;
        };
        if depth <= 0.05 {
            return false;
        }
        let pose = water.world.planets()[slot.water_index].pose();
        let (r, _) = pose.world_to_local_polar(world_point);
        r <= surface + f64::from(margin.max(0.0))
    }

    /// Returns true if `world_point` is submerged inside any planetary ocean or lake.
    pub fn is_point_submerged(&self, world_point: Vec2) -> bool {
        self.planetary_water
            .as_deref()
            .is_some_and(|water| water.world.is_point_submerged(world_point))
    }

    /// Tops up an already-enabled planet ocean to at least `ocean_depth` meters
    /// above its nominal solid surface radius, returning the volume added (m²).
    pub fn refill_planet_water(
        &mut self,
        planet_index: usize,
        ocean_depth: f64,
    ) -> Result<f64, PlanetaryWaterError> {
        let Some(&planet) = self.planets.get(planet_index) else {
            return Err(PlanetaryWaterError::InvalidIndex);
        };
        let bed_r = f64::from(planet.radius * BODY_BOUNDS_RADIUS_SCALE);
        let target_surface = validate_target_surface(bed_r, ocean_depth)?;
        let Some(water) = &mut self.planetary_water else {
            return Err(PlanetaryWaterError::InvalidIndex);
        };
        let Some(slot) = water
            .slots
            .iter()
            .find(|slot| slot.planet_index == planet_index)
        else {
            return Err(PlanetaryWaterError::InvalidIndex);
        };
        water
            .world
            .fill_to_surface_radius(slot.water_index, target_surface)
    }

    pub fn planetary_water(&self) -> Option<&PlanetaryWaterWorld> {
        self.planetary_water.as_deref().map(|w| &w.world)
    }

    pub fn planetary_water_mut(&mut self) -> Option<&mut PlanetaryWaterWorld> {
        self.planetary_water.as_deref_mut().map(|w| &mut w.world)
    }

    pub fn planetary_water_diagnostics(&self) -> Option<PlanetaryWaterDiagnostics> {
        self.planetary_water
            .as_deref()
            .map(SpacewarsWater::diagnostics)
    }

    pub fn is_water_fixture(&self) -> bool {
        self.planetary_water
            .as_deref()
            .is_some_and(|water| water.water_fixture)
    }
}

pub(crate) fn apply_fixture_controls(state: &mut SpacewarsState, actions: &[Action]) {
    let Some(water) = state.planetary_water.as_deref_mut() else {
        return;
    };
    if !water.water_fixture {
        return;
    }
    let mut trigger_moon_splash = false;
    for action in actions {
        let Action::Scenario {
            kind: WATER_FIXTURE_ACTION,
            payload,
        } = action
        else {
            continue;
        };
        let [1, splash @ 0..=1, view @ 0..=1] = payload.as_slice() else {
            continue;
        };
        let controls = [*splash != 0, *view != 0];
        if controls[0] && !water.previous_controls[0] {
            trigger_moon_splash = true;
        }
        if controls[1] && !water.previous_controls[1] {
            water.follow_ship = !water.follow_ship;
        }
        water.previous_controls = controls;
    }

    if trigger_moon_splash && water.slots.len() >= 2 {
        // Compute local angle on Moon 1 facing Planet 0 in the moon's live
        // rotating frame so droplets always arc directly toward Planet 0.
        let p0 = state.planets[water.slots[0].planet_index].position;
        let p1 = state.planets[water.slots[1].planet_index];
        let to_planet = p0 - p1.position;
        let world_angle = libm::atan2(f64::from(to_planet.y), f64::from(to_planet.x));
        let local_angle = (world_angle - f64::from(p1.wrapper_angle)).rem_euclid(TAU);
        let moon_water_idx = water.slots[1].water_index;
        let _ = water.world.kick_splash(
            moon_water_idx,
            SplashImpulse {
                local_angle,
                half_arc: 0.45,
                eject_fraction: 0.55,
                radial_speed: 25.0,
                tangential_spread: 2.5,
                max_drops: 10,
            },
        );
        water.entry_splashes += 1;
    }
}

/// Identifies separate contiguous periodic arcs of carved columns (`old - new > 0.5`)
/// so simultaneous craters on different parts of a planet each kick their own
/// local splash instead of averaging into untouched terrain.
fn carved_arc_splashes(old_bed: &[f64], new_bed: &[f64], dtheta: f64) -> Vec<SplashImpulse> {
    let n = old_bed.len().min(new_bed.len());
    if n == 0 {
        return Vec::new();
    }
    let drops: Vec<f64> = (0..n)
        .map(|col| (old_bed[col] - new_bed[col]).max(0.0))
        .collect();
    let carved: Vec<bool> = drops.iter().map(|&d| d > 0.5).collect();
    if !carved.iter().any(|&c| c) {
        return Vec::new();
    }

    let mut runs: Vec<(usize, usize)> = Vec::new();
    if carved.iter().all(|&c| c) {
        runs.push((0, n));
    } else {
        let first_clean = carved.iter().position(|&c| !c).unwrap();
        let mut offset = 0usize;
        while offset < n {
            let idx = (first_clean + offset) % n;
            if !carved[idx] {
                offset += 1;
                continue;
            }
            let start = idx;
            let mut len = 0usize;
            while offset < n && carved[(first_clean + offset) % n] {
                len += 1;
                offset += 1;
            }
            runs.push((start, len));
        }
    }

    runs.into_iter()
        .map(|(start, len)| {
            let mut sum_cos = 0.0_f64;
            let mut sum_sin = 0.0_f64;
            let mut max_drop = 0.0_f64;
            for k in 0..len {
                let col = (start + k) % n;
                let drop = drops[col];
                let theta = (col as f64 + 0.5) * dtheta;
                sum_cos += libm::cos(theta) * drop;
                sum_sin += libm::sin(theta) * drop;
                max_drop = max_drop.max(drop);
            }
            let crater_angle = libm::atan2(sum_sin, sum_cos).rem_euclid(TAU);
            SplashImpulse {
                local_angle: crater_angle,
                half_arc: (len as f64 * dtheta * 0.65).clamp(0.12, 0.45),
                eject_fraction: (0.14 + max_drop * 0.018).clamp(0.14, 0.42),
                radial_speed: (10.0 + max_drop * 1.0).clamp(10.0, 24.0),
                tangential_spread: 4.5,
                max_drops: 6,
            }
        })
        .collect()
}

/// Craters and fast entries use the same one-shot alarm. A refused or dry
/// splash cannot disturb the school.
fn kick_splash(
    world: &mut PlanetaryWaterWorld,
    schools: Option<&mut [super::fish::School]>,
    index: usize,
    impulse: SplashImpulse,
) -> bool {
    if !world
        .kick_splash(index, impulse)
        .is_ok_and(|volume| volume > 0.)
    {
        return false;
    }
    if let Some(school) = schools.and_then(|all| all.iter_mut().find(|s| s.water_index == index)) {
        school.splash(
            &world.planets()[index],
            impulse.local_angle,
            impulse.half_arc,
        );
    }
    true
}

/// Phase 1a (before gravity & on-foot spaceling controls): aligns each ocean to
/// its planet's completed pre-step pose `t` (with exact kinematic velocity
/// toward `t + dt`), syncs newly committed terrain craters, and updates each
/// on-foot spaceling's unified swimming immersion state so underwater jetpack
/// suppression and surface liftoff stay synchronized on the exact tick.
pub(crate) fn sync_pre_step_water(
    state: &mut SpacewarsState,
    pilots: &mut [surface_sortie::SurfacePilot],
    dt: f32,
) {
    if state.planetary_water.is_none() || !dt.is_finite() || dt <= 0.0 {
        for pilot in pilots {
            if let Some(body) = pilot.body_mut() {
                body.update_water_immersion(None, dt);
            }
        }
        return;
    }

    let mut water = state
        .planetary_water
        .take()
        .expect("checked planetary_water.is_some()");

    // 1. Snap water poses to the exact completed pre-step planet pose `t`
    //    (matching every Rapier body before `physics.step`) and sync terrain.
    for slot in &mut water.slots {
        if slot.planet_index >= state.planets.len() {
            continue;
        }
        let pose_t = pre_step_planet_pose(state, slot.planet_index, dt);
        let _ = water.world.snap_planet_pose(slot.water_index, pose_t);

        if let Some(terrain) = state.terrain.planets.get(&slot.planet_index)
            && slot.terrain_hash != Some(terrain.hash)
        {
            let had_terrain = slot.terrain_hash.is_some();
            let old_bed = water.world.planets()[slot.water_index].bed_radii().to_vec();
            let new_bed = slot.sync_bed(&mut water.world, &terrain.field);

            // Only emit crater splashes and count crater syncs for actual
            // excavation on an already-attached terrain planet; attaching
            // terrain after water is silent bed synchronization.
            if had_terrain {
                let dtheta = TAU / slot.columns as f64;
                let splashes = carved_arc_splashes(&old_bed, &new_bed, dtheta);
                if !splashes.is_empty() {
                    for impulse in splashes {
                        kick_splash(
                            &mut water.world,
                            water.schools.as_deref_mut(),
                            slot.water_index,
                            impulse,
                        );
                    }
                    water.crater_syncs += 1;
                }
            }
            slot.terrain_hash = Some(terrain.hash);
        }
    }

    // 2. Feed pre-step immersion and visor submersion into every on-foot
    //    spaceling before `apply_control_with_queries` runs.
    for pilot in pilots {
        let Some(body) = pilot.body_mut() else {
            continue;
        };
        let Some(motion) = state.physics.world.motion(body.body()) else {
            body.update_water_immersion(None, dt);
            continue;
        };
        let Some(center) = state.physics.world.center_of_mass(body.body()) else {
            body.update_water_immersion(None, dt);
            continue;
        };
        let spec = body.spec();
        let radius = spaceling_swim::equivalent_water_radius(spec);
        let imm = water.world.immersion(PlanetaryBodyQuery {
            center,
            radius,
            velocity: motion.linear_velocity,
            angular_velocity: motion.angular_velocity,
        });
        // Always sample visor submersion independently of the buoyancy disk
        // (the visor sits 0.30 m from center while the equivalent disk radius
        // is 0.2825 m, and uneven shoreline columns can submerge the visor
        // even when the disk has zero overlap).
        let visor = spaceling_swim::visor_position(spec, motion);
        let visor_info = water.world.submerged_point_info(visor);
        if let Some(index) = imm.planet
            && imm.submerged_area > 1e-9
        {
            for school in water
                .schools
                .iter_mut()
                .flatten()
                .filter(|s| s.water_index == index)
            {
                school.swimmer(
                    &water.world.planets()[index],
                    center,
                    radius,
                    (motion.linear_velocity - imm.water_velocity).length(),
                );
            }
            body.update_water_immersion(
                Some(spaceling_swim::SwimSample {
                    up: imm.radial_up,
                    submerged_fraction: imm.submerged_fraction as f32,
                    visor_submerged: visor_info.is_some(),
                    water_velocity: imm.water_velocity,
                }),
                dt,
            );
        } else if let Some((up, water_velocity)) = visor_info {
            body.update_water_immersion(
                Some(spaceling_swim::SwimSample {
                    up,
                    submerged_fraction: 0.0,
                    visor_submerged: true,
                    water_velocity,
                }),
                dt,
            );
        } else {
            body.update_water_immersion(None, dt);
        }
    }

    state.planetary_water = Some(water);
}

/// Phase 1b (after `apply_world_gravity` clears forces, before `physics.step`):
/// queries immersion against Rapier bodies at pose `t`, applies stability-
/// clamped buoyancy/drag/torque forces, applies active spaceling swimming
/// strokes, and fires hysteresis-armed water-entry splashes.
pub(crate) fn apply_forces_before_physics(
    state: &mut SpacewarsState,
    pilots: &[surface_sortie::SurfacePilot],
    dt: f32,
) {
    if state.planetary_water.is_none() || !dt.is_finite() || dt <= 0.0 {
        return;
    }

    let mut water = state
        .planetary_water
        .take()
        .expect("checked planetary_water.is_some()");

    // Apply radial buoyancy, stability-clamped drag, and hysteresis-armed
    // water-entry splashes to live Rapier bodies at their consistent pose `t`.
    let mut actors: Vec<(u64, PhysicsBodyId, f32, bool)> = Vec::new();
    for (idx, ship) in state.ships.iter().enumerate() {
        if ship.dead || state.physics.ship_is_constrained(idx) {
            continue;
        }
        let entity = physics::ship_entity(idx);
        let radius = match ship.form {
            ShipForm::Ship => SHIP_WATER_RADIUS,
            ShipForm::EscapePod => POD_WATER_RADIUS,
        };
        actors.push((entity.value(), physics::primary_body(entity), radius, false));
    }

    for (idx, &body) in state.physics.tanks.bodies().iter().enumerate() {
        let radius = if idx % 3 == 0 {
            TANK_CHASSIS_WATER_RADIUS
        } else {
            TANK_WHEEL_WATER_RADIUS
        };
        let key = body.entity.value() ^ ((body.role.value() as u64) << 40);
        actors.push((key, body, radius, false));
    }

    for pilot in pilots {
        let Some(body) = pilot.body() else {
            continue;
        };
        let entity = surface_sortie::pilot_physics_id(pilot.owner);
        actors.push((
            entity.value(),
            body.body(),
            spaceling_swim::equivalent_water_radius(body.spec()),
            false,
        ));
    }

    for debris in &state.debris {
        if debris.dead || debris.physics_id == 0 {
            continue;
        }
        let entity = PhysicsId::new(debris.physics_id);
        let is_shell = debris.kind == DebrisKind::Shell;
        actors.push((
            entity.value(),
            physics::primary_body(entity),
            debris.radius.max(0.25),
            is_shell,
        ));
    }

    for (&id, fragment) in &state.terrain.fragments {
        let cell = f64::from(fragment.terrain.cell_size());
        let cells: u64 = fragment
            .geometry
            .chunks()
            .iter()
            .map(|chunk| chunk.material_cells())
            .sum();
        let area = cells as f64 * cell * cell;
        let radius = (area / PI).sqrt().max(0.5) as f32;
        actors.push((id, fragment.assembly.body(), radius, false));
    }

    for (&entity, wood) in &state.terrain.wood {
        actors.push((entity.value(), wood.body, WOOD_WATER_RADIUS, false));
    }
    for body in state.terrain.evergreens.branch_bodies(&state.physics.world) {
        actors.push((body.entity.value(), body, WOOD_WATER_RADIUS, false));
    }

    let mut seen_disarmed: BTreeSet<u64> = BTreeSet::new();
    let mut queued_splashes: Vec<(usize, SplashImpulse)> = Vec::new();
    water.last_immersed_bodies = 0;

    for (key, body, radius, is_shell) in actors {
        let Some(motion) = state.physics.world.motion(body) else {
            continue;
        };
        let Some(center) = state.physics.world.center_of_mass(body) else {
            continue;
        };
        let Some(mass) = state.physics.world.body_mass(body) else {
            continue;
        };
        if mass <= 0.0 || !mass.is_finite() {
            continue;
        }

        let imm = water.world.immersion(PlanetaryBodyQuery {
            center,
            radius,
            velocity: motion.linear_velocity,
            angular_velocity: motion.angular_velocity,
        });
        let Some(water_planet_idx) = imm.planet else {
            continue;
        };
        if imm.submerged_area <= 1e-9 {
            continue;
        }

        water.last_immersed_bodies += 1;

        // Stability-clamp explicit drag so light hulls can never overshoot or
        // reverse relative velocity in one fixed timestep.
        let mut drag = imm.drag_force;
        let rel_v = motion.linear_velocity - imm.water_velocity;
        let max_drag_mag = (0.85 * rel_v.length() * mass / dt).max(0.0);
        let drag_mag = drag.length();
        if drag_mag > max_drag_mag && drag_mag > 1e-6 {
            drag *= max_drag_mag / drag_mag;
        }
        let force = if is_shell {
            drag * 0.25
        } else {
            imm.buoyancy_force + drag
        };
        state.physics.world.apply_force(body, force, true);

        if !is_shell
            && let Some(inertia) = state.physics.world.dynamic_body_inertia(body)
            && inertia > 0.0
        {
            let planet_omega = water.world.planets()[water_planet_idx].pose().omega as f32;
            let rel_omega = (motion.angular_velocity - planet_omega).abs();
            let max_torque = (0.85 * rel_omega * inertia / dt).max(0.0);
            let torque = imm.drag_torque.clamp(-max_torque, max_torque);
            state.physics.world.apply_torque(body, torque, true);
        }

        // Hysteresis entry splash: stay armed across the [0.05, 0.08) band,
        // consume on crossing >= 0.08, and re-arm once below 0.05.
        let was_disarmed = water.splash_disarmed.contains(&key);
        if imm.submerged_fraction < ENTRY_SPLASH_REARM_SUBMERGED {
            // Dry/barely touching: stays armed (not added to `seen_disarmed`).
        } else if !was_disarmed && imm.submerged_fraction >= ENTRY_SPLASH_TRIGGER_SUBMERGED {
            seen_disarmed.insert(key);
            let inward_speed = -(motion.linear_velocity - imm.water_velocity).dot(imm.radial_up);
            if inward_speed > 3.5 {
                let planet = &water.world.planets()[water_planet_idx];
                let (_, local_angle) = planet.pose().world_to_local_polar(center);
                let ref_r = planet.reference_radius().max(10.0);
                let half_arc = (f64::from(radius) * 1.4 / ref_r).clamp(0.06, 0.30);
                let eject_fraction =
                    (f64::from(inward_speed) * 0.012 * (f64::from(radius) / 2.0).clamp(0.4, 1.5))
                        .clamp(0.08, 0.38);
                let radial_speed = (f64::from(inward_speed) * 0.55).clamp(4.0, 22.0);
                let max_drops = if is_shell {
                    3
                } else {
                    (radius.round() as usize + 2).clamp(2, 6)
                };
                queued_splashes.push((
                    water_planet_idx,
                    SplashImpulse {
                        local_angle,
                        half_arc,
                        eject_fraction,
                        radial_speed,
                        tangential_spread: (radial_speed * 0.3).min(6.0),
                        max_drops,
                    },
                ));
            }
        } else if was_disarmed {
            seen_disarmed.insert(key);
        }
    }

    water.splash_disarmed = seen_disarmed;

    // Apply unified swimming strokes (kick + lateral paddle) for active swimmers.
    for pilot in pilots {
        if let Some(body) = pilot.body() {
            body.apply_swim_forces(&mut state.physics.world, pilot.control);
        }
    }

    for (water_planet_idx, impulse) in queued_splashes {
        if kick_splash(
            &mut water.world,
            water.schools.as_deref_mut(),
            water_planet_idx,
            impulse,
        ) {
            water.entry_splashes += 1;
        }
    }

    state.planetary_water = Some(water);
}

/// Phase 2 (immediately after `state.physics.step(dt)`): advances planetary
/// oceans and multi-gravity ballistic droplets smoothly from the pre-step pose
/// `t` to Rapier's actual completed post-step pose `t + dt`, preserving
/// continuous swept capture and keeping rendered oceans aligned with terrain.
pub(crate) fn advance_after_physics(state: &mut SpacewarsState, dt: f32) {
    if state.planetary_water.is_none() || !dt.is_finite() || dt <= 0.0 {
        return;
    }

    let mut water = state
        .planetary_water
        .take()
        .expect("checked planetary_water.is_some()");

    for slot in &water.slots {
        if slot.planet_index >= state.planets.len() {
            continue;
        }
        let pose_end = completed_planet_pose(state, slot.planet_index);
        let _ = water.world.set_planet_pose(slot.water_index, pose_end);
        if let Some(front) = state.local_storm(slot.planet_index) {
            water
                .world
                .drive_surface_wind(slot.water_index, f64::from(dt), |angle| {
                    front.gust_at(angle as f32)
                })
                .expect("registered ocean and finite step");
        }
    }

    // Build post-step gravity sources matching Rapier's completed planet
    // positions so droplets accelerate cleanly toward the live planet bodies.
    let mut sources = Vec::with_capacity(usize::from(state.sun.is_some()) + state.planets.len());
    if let Some(sun) = state.sun {
        sources.push(GravityParticipant::direct_source(
            GravityId::new(1),
            sun.position,
            sun.mass,
        ));
    }
    for (index, planet) in state.planets.iter().enumerate() {
        let pos = state
            .physics
            .world
            .motion(state.physics.planet_body(index))
            .map_or(planet.position, |m| m.position);
        let id = GravityId::new(index as u64 + 2);
        if state.terrain.planets.contains_key(&index) {
            sources.push(GravityParticipant::spherical_source(
                id,
                pos,
                planet.mass,
                planet.radius,
            ));
        } else {
            sources.push(GravityParticipant::direct_source(id, pos, planet.mass));
        }
    }

    step_with_spacewars_gravity(
        &mut water.world,
        f64::from(dt),
        &sources,
        state.config.delta_time(),
    );

    if let Some(evaporation) = &mut water.evaporation {
        for slot in &water.slots {
            if slot.cloud.is_some() {
                water
                    .world
                    .infiltrate(
                        slot.water_index,
                        SOIL_DEPTH,
                        INFILTRATION_M_S * f64::from(dt),
                    )
                    .expect("registered planet and finite step");
            }
        }
        evaporation.advance(state, &mut water.world, &mut water.slots, f64::from(dt));
        for slot in &mut water.slots {
            if let Some(cloud) = &mut slot.cloud
                && !state.atmosphere_profiles().is_empty()
            {
                cloud.advance(
                    &mut water.world,
                    slot.water_index,
                    state.wind_m_s(slot.planet_index),
                    state.local_storm(slot.planet_index),
                    f64::from(dt),
                );
            }
        }
    }
    for school in water.schools.iter_mut().flatten() {
        school.advance(
            &water.world.planets()[school.water_index],
            state.local_storm(school.planet),
            dt,
        );
    }
    state.planetary_water = Some(water);
}

pub(crate) fn render_in_world_with_viewport(
    state: &SpacewarsState,
    camera: Camera2,
    viewport_height: f32,
    frame: &mut RenderFrame,
) {
    render_in_world_on_layer(
        state,
        camera,
        viewport_height,
        WATER_WORLD_BASE_LAYER,
        None,
        frame,
    );
}

pub(crate) fn render_in_world_on_layer(
    state: &SpacewarsState,
    camera: Camera2,
    viewport_height: f32,
    base_layer: i32,
    view: Option<engine_common::RenderRect>,
    frame: &mut RenderFrame,
) {
    let Some(water) = state.planetary_water.as_deref() else {
        return;
    };
    if !state.atmosphere_profiles().is_empty() {
        for slot in &water.slots {
            if let Some(cloud) = &slot.cloud {
                cloud.draw(&water.world.planets()[slot.water_index], frame);
            }
        }
    }
    draw_water(
        &water.world,
        camera.height,
        viewport_height,
        base_layer,
        !state.terrain.planets.is_empty() && !water.water_fixture,
        frame,
    );
    for school in water.schools.iter().flatten() {
        school.draw(&water.world.planets()[school.water_index], view, frame);
    }
}

impl SpacewarsScenario {
    /// Initializes an interactive Spacewars planetary water world at true
    /// Spacewars meter/tonne/second scale (`SURFACE_GRAVITY = 18 m/s²`):
    /// - Planet 0: 60 m destructible ocean world (`18 m/s²`, 6 m global ocean)
    /// - Planet 1: 22 m destructible water moon (`18 m/s²`, 2.5 m ocean)
    /// - Player 1 ship positioned above the north ocean ready to fly, carve
    ///   craters with cannon, splash down and float, or fly to the water moon
    /// - One buoyant (gold) and one dense (crimson) asteroid poised to splash
    ///   down and demonstrate radial floating vs sinking immediately
    pub fn init_water_fixture(seed: u64) -> SpacewarsState {
        let config = SpacewarsConfig {
            universe_radius: 500,
            use_planets: false,
            asteroid_probability_per_sec: 0.0,
            use_starfield: true,
            player_view_heights: [220.0; 2],
            ..SpacewarsConfig::default()
        };
        let mut state = Self::init(config, seed);
        let planet_center = Vec2::new(450.0, 500.0);
        let moon_center = Vec2::new(625.0, 500.0);

        state.planets = vec![
            PlanetState {
                position: planet_center,
                radius: 60.0,
                mass: surface_mass(60.0),
                color: Color::rgb(0.26, 0.34, 0.42),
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
                wrapper_omega: 0.02,
            },
            PlanetState {
                position: moon_center,
                radius: 22.0,
                mass: surface_mass(22.0),
                color: Color::rgb(0.45, 0.48, 0.54),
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
                wrapper_omega: -0.04,
            },
        ];

        // Player 1 hovers above Planet 0's north ocean, nose aimed down-right
        // toward the ocean & moon so cannon fire immediately carves craters.
        state.ships[0].position = planet_center + Vec2::new(-18.0, 82.0);
        state.ships[0].rotation_radians = 2.65;
        state.ships[0].direction = direction_from_rotation(state.ships[0].rotation_radians);
        // Park Player 2 well away so Player 1 has an open sandbox.
        state.ships[1].position = Vec2::new(140.0, 500.0);

        // Two demo hulls poised just above the western ocean: buoyant amber
        // (density ~0.44 t/m²) floats at the waterline; dense crimson (~2.24
        // t/m²) plunges and sinks to bedrock.
        let mut buoyant = DebrisState::new(
            DebrisKind::Asteroid,
            planet_center + Vec2::new(-52.0, 52.0),
            Vec2::ZERO,
            3.2,
            0.0,
            Color::rgb(0.96, 0.78, 0.26),
        );
        buoyant.inertial_mass = Some(14.0);
        buoyant.life = 1_000.0;
        buoyant.life_max = 1_000.0;

        let mut dense = DebrisState::new(
            DebrisKind::Asteroid,
            planet_center + Vec2::new(-64.0, 32.0),
            Vec2::ZERO,
            1.6,
            0.0,
            Color::rgb(0.86, 0.34, 0.30),
        );
        dense.inertial_mass = Some(18.0);
        dense.life = 1_000.0;
        dense.life_max = 1_000.0;

        state.debris.push(buoyant);
        state.debris.push(dense);

        state.physics = physics::SpacewarsPhysics::new(500.0, &state.ships, None, &state.planets);
        state.terrain.legacy_services = false;
        state.enable_planet_terrain(0).expect("water world terrain");
        state.enable_planet_terrain(1).expect("water moon terrain");

        // Pre-carve a scenic coastal bay on Planet 0's north-east shore before
        // flooding so ocean depth varies naturally across the coastline.
        if let Some(field) = state.planet_terrain(0)
            && let Some(center) = field.local_to_cell(Vec2::new(34.0, 48.0))
        {
            let _ = state.queue_planet_edit(
                0,
                TerrainEdit {
                    brush: Brush::Circle { center, radius: 10 },
                    mode: EditMode::Remove,
                },
            );
            crate::terrain::commit(&mut state);
        }

        state
            .enable_planet_water(0, 6.0)
            .expect("enable main ocean");
        state
            .enable_planet_water(1, 2.5)
            .expect("enable moon ocean");
        if let Some(water) = state.planetary_water.as_deref_mut() {
            water.water_fixture = true;
        }
        refresh_player_planet_counts(&mut state);
        state
    }

    pub fn render_water_fixture(state: &SpacewarsState) -> RenderFrame {
        Self::render_water_fixture_for_viewport(state, 800.0, 480.0)
    }

    pub fn render_water_fixture_for_viewport(
        state: &SpacewarsState,
        viewport_width: f32,
        viewport_height: f32,
    ) -> RenderFrame {
        let vp_w = if viewport_width.is_finite() && viewport_width > 1.0 {
            viewport_width
        } else {
            800.0
        };
        let vp_h = if viewport_height.is_finite() && viewport_height > 1.0 {
            viewport_height
        } else {
            480.0
        };
        let aspect = (vp_w / vp_h).clamp(0.25, 4.0);
        let follow = state
            .planetary_water
            .as_deref()
            .is_some_and(|w| w.follow_ship);
        let camera = if follow {
            player_camera(state, 0)
        } else {
            // Fit both oceans, the ship, and both demo asteroids into the
            // active viewport aspect (portrait or landscape) with room for
            // top/bottom HUD banners.
            let mut min_x = f32::INFINITY;
            let mut max_x = f32::NEG_INFINITY;
            let mut min_y = f32::INFINITY;
            let mut max_y = f32::NEG_INFINITY;
            if let Some(water) = state.planetary_water.as_deref() {
                for slot in &water.slots {
                    let planet = &water.world.planets()[slot.water_index];
                    let c = planet.pose().center;
                    let r = (0..planet.columns())
                        .map(|col| planet.surface_radius_at(col))
                        .fold(planet.reference_radius(), f64::max)
                        as f32;
                    min_x = min_x.min(c.x - r);
                    max_x = max_x.max(c.x + r);
                    min_y = min_y.min(c.y - r);
                    max_y = max_y.max(c.y + r);
                }
            }
            if !min_x.is_finite() {
                min_x = 384.0;
                max_x = 652.0;
                min_y = 434.0;
                max_y = 588.0;
            }
            // Include the north launch altitude above Planet 0 so Player 1
            // starts well clear of the top HUD band in both orientations.
            if let Some(p0) = state.planets.first() {
                max_y = max_y.max(p0.position.y + p0.radius + 30.0);
            }
            let center = Vec2::new(0.5 * (min_x + max_x), 0.5 * (min_y + max_y));
            let span_w = (max_x - min_x) + 34.0;
            let span_h = (max_y - min_y) + 20.0;
            // HUD bars occupy ~27% of vertical viewport height.
            let height_for_vertical = span_h / 0.70;
            let height_for_horizontal = span_w / aspect;
            let height = height_for_vertical.max(height_for_horizontal).max(255.0);
            Camera2::new(render_point(center), height)
        };

        let options = RenderOptions {
            show_ship_labels: false,
            ..RenderOptions::player()
        };
        let mut frame = render_state_with_camera_and_viewport(state, camera, vp_h, options);
        let center = Vec2::new(camera.center.x, camera.center.y);
        for (bottom, top) in [(0.36, 0.5), (-0.5, -0.37)] {
            let color = RenderColor::rgba(0.015, 0.025, 0.04, 0.92);
            frame.push_primitive(
                20,
                RenderPrimitive::Polygon(RenderPolygon::filled(
                    [(-4.0, bottom), (4.0, bottom), (4.0, top), (-4.0, top)]
                        .map(|(x, y)| render_point(center + Vec2::new(x, y) * camera.height))
                        .to_vec(),
                    color,
                )),
            );
        }
        let compact = vp_w < 600.0;
        let title_size = if compact { 15.0 } else { 20.0 };
        let body_size = if compact { 10.5 } else { 12.5 };
        let text = |frame: &mut RenderFrame, y: f32, message: String, size, color| {
            frame.push_primitive(
                21,
                RenderPrimitive::Text(RenderText {
                    position: render_point(center + Vec2::new(0.0, y * camera.height)),
                    text: message,
                    color,
                    size,
                    anchor: TextAnchor::Center,
                }),
            );
        };
        text(
            &mut frame,
            0.455,
            "SPACEWARS PLANETARY WATER".into(),
            title_size,
            RenderColor::WHITE,
        );
        let top_help = if compact {
            "K/West: Cannon  Space/South: Laser  W/S/A/D: Fly"
        } else {
            "Cannon: K / West   Laser: Space / South   Turn: A/D   Thrust: W / RT   Brake: S / LT"
        };
        text(
            &mut frame,
            0.402,
            top_help.into(),
            body_size,
            RenderColor::WHITE,
        );
        let bottom_help = if compact {
            "T/North: Splash  V/LB: View  U/I: Zoom  Esc: Pause"
        } else {
            "T / North: Moon Splash   V / LB: Orbital/Ship View   U/I: Zoom   Esc / Start: Pause"
        };
        text(
            &mut frame,
            -0.402,
            bottom_help.into(),
            body_size,
            RenderColor::WHITE,
        );
        let diag = state.planetary_water_diagnostics().unwrap_or_default();
        text(
            &mut frame,
            -0.458,
            format!(
                "Hull {:.0}%  Drops {}  Transfers {}  Splashes {}  Craters {}  Vol {:.0} m²",
                100.0 * state.ships[0].life / state.ships[0].life_max.max(1.0),
                diag.droplets,
                diag.inter_body_transfers,
                diag.entry_splashes,
                diag.crater_syncs,
                diag.total_volume,
            ),
            body_size,
            RenderColor::rgb(0.45, 0.88, 1.0),
        );
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::planetary_water::spacewars_gravity_config;
    use std::time::Duration;

    const STEP_DT: Duration = Duration::from_nanos(16_666_667);

    #[test]
    fn water_fixture_conserves_volume_through_crater_sync_buoyancy_and_moon_transfer() {
        let mut state = SpacewarsScenario::init_water_fixture(42);
        let initial_vol = state.planetary_water().unwrap().total_volume();
        assert!(initial_vol > 1_000.0);

        // Verify both Planet 0 and Moon 1 use standard 18 m/s² surface gravity
        // (no undocumented gravity exception).
        assert_eq!(state.planets[0].mass, surface_mass(60.0));
        assert_eq!(state.planets[1].mass, surface_mass(22.0));

        // Trigger a moon-to-planet splash via fixture controls on tick 1.
        let trigger = [water_fixture_controls(true, false)];
        SpacewarsScenario::step(&mut state, &trigger, STEP_DT);
        let release = [water_fixture_controls(false, false)];
        SpacewarsScenario::step(&mut state, &release, STEP_DT);

        // Queue a live crater edit on Planet 0's north shore to exercise live
        // Terrain -> PlanetaryWaterWorld bed sync + blast splash.
        let crater_cell = state
            .planet_terrain(0)
            .unwrap()
            .local_to_cell(Vec2::new(0.0, 56.0))
            .unwrap();
        state
            .queue_planet_edit(
                0,
                TerrainEdit {
                    brush: Brush::Circle {
                        center: crater_cell,
                        radius: 8,
                    },
                    mode: EditMode::Remove,
                },
            )
            .unwrap();

        for _ in 0..420 {
            SpacewarsScenario::step(&mut state, &[], STEP_DT);
        }

        let diag = state.planetary_water_diagnostics().unwrap();
        assert!(
            (diag.total_volume - initial_vol).abs() < 1e-4,
            "live Spacewars water volume drifted: {} vs {initial_vol}",
            diag.total_volume
        );
        assert!(
            diag.crater_syncs >= 1,
            "expected live terrain crater sync: {diag:?}"
        );
        // Moon trigger + buoyant amber asteroid + dense crimson asteroid + Player 1 ship.
        assert!(
            diag.entry_splashes >= 3,
            "expected moon splash plus both asteroids splashing: {diag:?}"
        );
        assert!(
            diag.inter_body_transfers > 0,
            "expected moon-to-planet droplet transfer under live Spacewars gravity: {diag:?}"
        );

        // Buoyant amber asteroid (index 0) floats higher than dense crimson
        // asteroid (index 1), which sinks to bedrock on Planet 0.
        let p0 = state.planets[0].position;
        let buoyant_r = (state.debris[0].position - p0).length();
        let dense_r = (state.debris[1].position - p0).length();
        assert!(
            buoyant_r > dense_r + 1.5,
            "expected buoyant asteroid to float above dense asteroid: buoyant_r={buoyant_r:.2} dense_r={dense_r:.2}"
        );
        assert!(
            buoyant_r > 62.5 && buoyant_r < 68.5,
            "buoyant asteroid did not float near waterline: r={buoyant_r:.2}"
        );
        assert!(
            dense_r < 63.0,
            "dense asteroid did not sink toward bedrock: r={dense_r:.2}"
        );

        // Both orbital (landscape + portrait) and follow-ship views render cleanly.
        let landscape = SpacewarsScenario::render_water_fixture_for_viewport(&state, 800.0, 480.0);
        let portrait = SpacewarsScenario::render_water_fixture_for_viewport(&state, 480.0, 800.0);
        assert!(
            landscape
                .layers
                .iter()
                .any(|l| l.z == WATER_WORLD_BASE_LAYER)
        );
        assert!(
            portrait
                .layers
                .iter()
                .any(|l| l.z == WATER_WORLD_BASE_LAYER)
        );
        assert!(
            portrait.camera.height > landscape.camera.height,
            "portrait camera should zoom out to fit both planets horizontally"
        );
        let toggle_view = [water_fixture_controls(false, true)];
        SpacewarsScenario::step(&mut state, &toggle_view, STEP_DT);
        let closeup = SpacewarsScenario::render_water_fixture(&state);
        assert!(closeup.layers.iter().any(|l| l.z == WATER_WORLD_BASE_LAYER));
        assert_ne!(landscape.camera, closeup.camera);
    }

    #[test]
    fn orbiting_planet_water_forces_align_with_comoving_bodies_and_post_step_pose() {
        let mut state = SpacewarsScenario::init(SpacewarsConfig::default(), 0);
        // Step on a non-gravity debris tick (`tick % 5 != 0`) so only water
        // forces can act on the co-moving test asteroids during this step.
        state.tick = 1;
        let planet_idx = 2.min(state.planets.len() - 1);
        let ocean_depth = 6.0_f64;
        state
            .enable_planet_water(planet_idx, ocean_depth)
            .expect("enable water on orbiting planet");

        let planet = state.planets[planet_idx];
        let vel = fallback_planet_velocity(&planet, state.sun);
        assert!(vel.length() > 5.0, "expected orbiting planet velocity");
        let dir = vel.normalized();
        let surf_r = (planet.radius * BODY_BOUNDS_RADIUS_SCALE) + ocean_depth as f32;

        // Leading asteroid 0.10 m CLEAR of the ocean ahead of planet motion;
        // trailing asteroid 0.40 m SUBMERGED behind planet motion.
        let r_ast = 1.0_f32;
        state.debris.clear();
        state.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            planet.position + dir * (surf_r + r_ast + 0.10),
            vel,
            r_ast,
            0.0,
            Color::WHITE,
        ));
        state.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            planet.position - dir * (surf_r + r_ast - 0.40),
            vel,
            r_ast,
            0.0,
            Color::WHITE,
        ));

        // Step one tick: leading asteroid must NOT receive spurious immersion,
        // while trailing asteroid MUST receive outward buoyancy, and post-step
        // ocean center must match Rapier's completed planet pose to < 1e-4 m.
        SpacewarsScenario::step(&mut state, &[], STEP_DT);

        let post_motion = state
            .physics
            .world
            .motion(state.physics.planet_body(planet_idx))
            .unwrap();
        let water_pose = state.planetary_water().unwrap().planets()[0].pose();
        assert!(
            (water_pose.center - post_motion.position).length() < 1e-4,
            "post-step ocean pose {:?} disagreed with Rapier planet {:?}",
            water_pose.center,
            post_motion.position
        );

        let lead_imm = state
            .planetary_water()
            .unwrap()
            .immersion(PlanetaryBodyQuery {
                center: state.debris[0].position,
                radius: r_ast,
                velocity: state.debris[0].velocity,
                angular_velocity: 0.0,
            });
        let trail_imm = state
            .planetary_water()
            .unwrap()
            .immersion(PlanetaryBodyQuery {
                center: state.debris[1].position,
                radius: r_ast,
                velocity: state.debris[1].velocity,
                angular_velocity: 0.0,
            });
        assert_eq!(
            lead_imm.submerged_fraction, 0.0,
            "co-moving leading asteroid falsely immersed: {lead_imm:?}"
        );
        assert!(
            trail_imm.submerged_fraction > 0.05,
            "co-moving trailing asteroid missed immersion: {trail_imm:?}"
        );
        assert!(
            (state.debris[0].velocity - vel).length() < 1e-3,
            "leading co-moving asteroid got spurious velocity kick: {:?} vs {:?}",
            state.debris[0].velocity,
            vel
        );
        let trail_outward_dv = (state.debris[1].velocity - vel).dot(-dir);
        assert!(
            trail_outward_dv > 0.1,
            "trailing co-moving asteroid missed outward buoyancy impulse: dv={trail_outward_dv}"
        );

        // Verify active Surface Sortie Orbit & sunless Translating presets keep
        // post-step ocean pose and translation velocity aligned with Rapier.
        for preset in [
            surface_sortie::SurfaceMotionPreset::Orbit,
            surface_sortie::SurfaceMotionPreset::Translating,
        ] {
            let mut sortie = surface_sortie::SurfaceSortieScenario::init(preset, 0);
            sortie
                .world
                .enable_planet_water(0, 6.0)
                .expect("enable sortie planet water");
            for _ in 0..5 {
                surface_sortie::SurfaceSortieScenario::step(&mut sortie, &[], STEP_DT);
            }
            let planet_motion = sortie
                .world
                .physics
                .world
                .motion(sortie.world.physics.planet_body(0))
                .unwrap();
            let pose = sortie.world.planetary_water().unwrap().planets()[0].pose();
            assert!(
                (pose.center - planet_motion.position).length() < 1e-4,
                "{preset:?} post-step ocean pose {:?} disagreed with Rapier {:?}",
                pose.center,
                planet_motion.position
            );
            if preset == surface_sortie::SurfaceMotionPreset::Translating {
                let rapier_origin_vel = sortie
                    .world
                    .physics
                    .world
                    .velocity_at_point(sortie.world.physics.planet_body(0), planet_motion.position)
                    .unwrap();
                assert!(
                    (pose.velocity - rapier_origin_vel).length() < 1e-4
                        && (pose.velocity - Vec2::new(3.0, 0.0)).length() < 0.02,
                    "sunless translating planet lost velocity: {:?} (rapier {:?})",
                    pose.velocity,
                    rapier_origin_vel
                );
            }
        }
    }

    #[test]
    fn fast_water_entry_across_hysteresis_band_triggers_splash_for_each_body() {
        // 1. Isolated fast 22 m/s entry crossing [5%, 8%) in one step triggers
        //    exactly 1 splash while entering and stays disarmed until seabed impact.
        let mut fast = SpacewarsScenario::init_water_fixture(42);
        fast.debris.truncate(1);
        let p0 = fast.planets[0].position;
        let surf_r = fast.planets[0].radius * BODY_BOUNDS_RADIUS_SCALE + 6.0;
        let r_ast = 3.2_f32;
        fast.debris[0].position = p0 + Vec2::new(0.0, surf_r + r_ast + 0.6);
        fast.debris[0].velocity = Vec2::new(0.0, -22.0);
        fast.ships[0].position = p0 + Vec2::new(0.0, 220.0);
        fast.physics = physics::SpacewarsPhysics::new(500.0, &fast.ships, None, &fast.planets);
        fast.enable_planet_terrain(0).unwrap();

        for _ in 0..8 {
            SpacewarsScenario::step(&mut fast, &[], STEP_DT);
        }
        let fast_diag = fast.planetary_water_diagnostics().unwrap();
        assert_eq!(
            fast.debris.len(),
            1,
            "asteroid should not have shattered yet"
        );
        assert_eq!(fast_diag.immersed_bodies, 1);
        assert_eq!(
            fast_diag.entry_splashes, 1,
            "expected isolated fast 22 m/s body to trigger exactly 1 entry splash: {fast_diag:?}"
        );

        // 2. Each fixture asteroid tested independently triggers its own splash
        //    (neither can pass silently across the [5%, 8%) hysteresis band).
        for keep_idx in 0..2 {
            let mut single = SpacewarsScenario::init_water_fixture(42);
            let asteroid = single.debris[keep_idx].clone();
            single.debris = vec![asteroid];
            single.ships[0].position = p0 + Vec2::new(0.0, 220.0);
            single.physics =
                physics::SpacewarsPhysics::new(500.0, &single.ships, None, &single.planets);
            single.enable_planet_terrain(0).unwrap();

            for _ in 0..60 {
                SpacewarsScenario::step(&mut single, &[], STEP_DT);
            }
            let diag = single.planetary_water_diagnostics().unwrap();
            assert!(
                diag.entry_splashes >= 1,
                "fixture asteroid {keep_idx} crossed surface without triggering splash: {diag:?}"
            );
        }
    }

    #[test]
    fn simultaneous_craters_splash_only_carved_arcs_and_initial_terrain_attach_is_silent() {
        // 1. Enabling water BEFORE terrain must not trigger phantom splashes.
        let mut attach_state = SpacewarsScenario::init(SpacewarsConfig::default(), 7);
        attach_state.enable_planet_water(0, 6.0).unwrap();
        attach_state.enable_planet_terrain(0).unwrap();
        SpacewarsScenario::step(&mut attach_state, &[], STEP_DT);
        let attach_diag = attach_state.planetary_water_diagnostics().unwrap();
        assert_eq!(attach_diag.crater_syncs, 0);
        assert_eq!(attach_diag.droplets, 0);

        // 2. Two simultaneous craters at 0° and 90° must kick splashes at 0°
        //    and 90°, leaving untouched 45° terrain water untouched.
        let mut state = SpacewarsScenario::init_water_fixture(42);
        state.debris.clear();
        state.ships[0].position = Vec2::new(150.0, 500.0);
        state.physics = physics::SpacewarsPhysics::new(500.0, &state.ships, None, &state.planets);
        state.enable_planet_terrain(0).unwrap();
        state.enable_planet_terrain(1).unwrap();
        SpacewarsScenario::step(&mut state, &[], STEP_DT);

        let c_east = state
            .planet_terrain(0)
            .unwrap()
            .local_to_cell(Vec2::new(56.0, 0.0))
            .unwrap();
        let c_north = state
            .planet_terrain(0)
            .unwrap()
            .local_to_cell(Vec2::new(0.0, 56.0))
            .unwrap();
        state
            .queue_planet_edit(
                0,
                TerrainEdit {
                    brush: Brush::Circle {
                        center: c_east,
                        radius: 8,
                    },
                    mode: EditMode::Remove,
                },
            )
            .unwrap();
        state
            .queue_planet_edit(
                0,
                TerrainEdit {
                    brush: Brush::Circle {
                        center: c_north,
                        radius: 8,
                    },
                    mode: EditMode::Remove,
                },
            )
            .unwrap();

        let col_45 = state.planetary_water().unwrap().planets()[0].angle_to_column(PI * 0.25);
        let vol_45_before = state.planetary_water().unwrap().planets()[0].volumes()[col_45];

        SpacewarsScenario::step(&mut state, &[], STEP_DT);
        let vol_45_after = state.planetary_water().unwrap().planets()[0].volumes()[col_45];
        assert!(
            (vol_45_after - vol_45_before).abs() < 0.5,
            "untouched 45° column lost water from simultaneous 0°+90° craters: {vol_45_before} -> {vol_45_after}"
        );
        assert!(
            state.planetary_water().unwrap().droplets().len() >= 8,
            "expected droplets from both simultaneous craters"
        );
    }

    #[test]
    fn water_gravity_matches_live_terrain_uniform_sphere_inside_crater() {
        let state = SpacewarsScenario::init_water_fixture(42);
        let p0 = state.planets[0];
        let water_p0 = &state.planetary_water().unwrap().planets()[0];
        assert!((water_p0.reference_radius() - f64::from(p0.radius)).abs() < 1e-9);

        let probe_r = 50.0_f32;
        let sources = [GravityParticipant::spherical_source(
            GravityId::new(1),
            p0.position,
            p0.mass,
            p0.radius,
        )];
        let live_g = engine_gravity::sample_acceleration(
            p0.position + Vec2::new(probe_r, 0.0),
            &sources,
            spacewars_gravity_config(state.config.delta_time()),
        )
        .length();
        let water_g = (water_p0.surface_gravity()
            * (f64::from(probe_r) / water_p0.reference_radius())) as f32;
        assert!(
            (live_g - water_g).abs() < 1e-3,
            "water gravity {water_g} disagreed with live terrain gravity {live_g} at r={probe_r}"
        );
    }

    #[test]
    fn enable_planet_water_is_idempotent_and_rejects_invalid_inputs_atomically() {
        let mut state = SpacewarsScenario::init(SpacewarsConfig::default(), 7);
        assert_eq!(
            state.enable_planet_water(0, f64::MAX),
            Err(PlanetaryWaterError::InvalidAmount)
        );
        assert!(
            state.planetary_water().is_none(),
            "failed enable_planet_water left empty water state installed"
        );
        assert_eq!(
            state.enable_planet_water(999, 5.0),
            Err(PlanetaryWaterError::InvalidIndex)
        );
        assert!(state.planetary_water().is_none());

        let added = state.enable_planet_water(0, 6.0).unwrap();
        assert!(added > 0.0);
        // Kick a splash so ocean volume drops while droplets fly; repeating
        // enable_planet_water must remain a no-op rather than refilling.
        state
            .planetary_water_mut()
            .unwrap()
            .kick_splash(
                0,
                SplashImpulse {
                    local_angle: 0.0,
                    half_arc: 0.3,
                    eject_fraction: 0.4,
                    radial_speed: 12.0,
                    tangential_spread: 2.0,
                    max_drops: 4,
                },
            )
            .unwrap();
        assert_eq!(state.enable_planet_water(0, 6.0).unwrap(), 0.0);
        // Explicit refill tops up the missing ocean volume.
        assert!(state.refill_planet_water(0, 6.0).unwrap() > 0.0);
    }

    #[test]
    fn non_water_spacewars_worlds_remain_unaffected() {
        let mut state = SpacewarsScenario::init(SpacewarsConfig::default(), 7);
        assert!(state.planetary_water().is_none());
        assert!(state.planetary_water_diagnostics().is_none());
        for _ in 0..30 {
            SpacewarsScenario::step(&mut state, &[], STEP_DT);
        }
        assert!(state.planetary_water().is_none());
    }
}
