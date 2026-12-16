//! Live Spacewars gameplay integration for planetary polar oceans and
//! multi-gravity ballistic droplets (Milestone 2 of #1044).
//!
//! Opt-in per planet via [`SpacewarsState::enable_planet_water`]: when
//! `SpacewarsState.planetary_water` is `None`, existing Spacewars matches and
//! deterministic AI baselines execute zero water code and remain bit-identical.

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{PI, TAU};

use engine_common::{
    Action, Camera2, RenderColor, RenderFrame, RenderPolygon, RenderPrimitive, RenderText,
    Scenario, TextAnchor,
};
use engine_core::{Color, SpacewarsConfig, Vec2};
use engine_rapier::world::{BodyId as PhysicsBodyId, PhysicsId};
use engine_terrain::{Brush, EditMode, TerrainEdit};
use engine_water::planetary::{
    PlanetPose, PlanetWaterSpec, PlanetaryBodyQuery, PlanetaryWaterConfig, PlanetaryWaterError,
    PlanetaryWaterWorld, SplashImpulse,
};

use super::{
    render_planetary_water_on_layer, sample_terrain_bed_radii, step_with_spacewars_gravity,
};
use crate::{
    BODY_BOUNDS_RADIUS_SCALE, DebrisKind, DebrisState, GRAVITY, PLANET_LAYER, PlanetState,
    RenderOptions, RoverBuildState, ShipForm, SpacewarsScenario, SpacewarsState, SunState,
    direction_from_rotation, physics, player_camera, refresh_player_planet_counts, render_point,
    render_state_with_camera, surface_mass, surface_sortie,
};

const WATER_FIXTURE_ACTION: u32 = 101;
const SHIP_WATER_RADIUS: f32 = 3.8;
const POD_WATER_RADIUS: f32 = 0.9;
const TANK_CHASSIS_WATER_RADIUS: f32 = 1.35;
const TANK_WHEEL_WATER_RADIUS: f32 = 0.45;
const ROVER_CHASSIS_WATER_RADIUS: f32 = 1.0;
const ROVER_WHEEL_WATER_RADIUS: f32 = 0.4;
const SPACELING_WATER_RADIUS: f32 = 0.45;
const WOOD_WATER_RADIUS: f32 = 0.6;
const WATER_WORLD_BASE_LAYER: i32 = PLANET_LAYER + 2;

/// Summary diagnostics for live planetary water in a Spacewars world.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PlanetaryWaterDiagnostics {
    pub planets: usize,
    pub droplets: usize,
    pub total_volume: f64,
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
}

#[derive(Debug, Clone)]
pub(crate) struct SpacewarsWater {
    pub world: PlanetaryWaterWorld,
    pub slots: Vec<WaterPlanetSlot>,
    pub body_submerged: BTreeMap<u64, f64>,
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

fn live_planet_pose(planet: &PlanetState, sun: Option<SunState>) -> PlanetPose {
    let velocity = if sun.is_some() && planet.orbit_radius > 0.0 && planet.orbit_omega != 0.0 {
        let orbit_offset = Vec2::from_radians(planet.orbit_angle) * planet.orbit_radius;
        orbit_offset.rotate_radians(core::f32::consts::FRAC_PI_2) * planet.orbit_omega
    } else {
        Vec2::ZERO
    };
    PlanetPose {
        center: planet.position,
        velocity,
        angle: f64::from(planet.wrapper_angle),
        omega: f64::from(planet.wrapper_omega),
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

impl SpacewarsState {
    /// Opts `planet_index` into a live planetary polar ocean filled to
    /// `ocean_depth` meters above its nominal surface radius, returning the
    /// added unit-depth liquid volume (m²).
    ///
    /// Works on both destructible material-terrain planets (syncing live
    /// craters and crust breaches automatically) and smooth circular planets.
    pub fn enable_planet_water(
        &mut self,
        planet_index: usize,
        ocean_depth: f64,
    ) -> Result<f64, PlanetaryWaterError> {
        if !ocean_depth.is_finite() || ocean_depth <= 0.0 {
            return Err(PlanetaryWaterError::InvalidAmount);
        }
        let Some(&planet) = self.planets.get(planet_index) else {
            return Err(PlanetaryWaterError::InvalidIndex);
        };

        let ref_r = f64::from(planet.radius * BODY_BOUNDS_RADIUS_SCALE);
        let target_surface = ref_r + ocean_depth;

        if let Some(water) = &mut self.planetary_water
            && let Some(slot) = water
                .slots
                .iter()
                .find(|slot| slot.planet_index == planet_index)
        {
            return water
                .world
                .fill_to_surface_radius(slot.water_index, target_surface);
        }

        let columns = planet_columns_for_radius(planet.radius);
        let min_core = (ref_r * 0.1).max(2.0).min(ref_r);
        let fixed_dt = f64::from(self.config.delta_time()).max(1e-6);
        let surface_gravity =
            ((f64::from(GRAVITY) / fixed_dt) * f64::from(planet.mass) / (ref_r * ref_r)).max(0.1);

        let (bed_radius, terrain_hash) =
            if let Some(terrain) = self.terrain.planets.get(&planet_index) {
                (
                    sample_terrain_bed_radii(&terrain.field, columns, min_core),
                    Some(terrain.hash),
                )
            } else {
                (vec![ref_r; columns], None)
            };

        let spec = PlanetWaterSpec {
            pose: live_planet_pose(&planet, self.sun),
            bed_radius,
            reference_radius: ref_r,
            surface_gravity,
            min_bed_radius: min_core,
        };

        let water = match &mut self.planetary_water {
            Some(existing) => existing,
            None => {
                let world = PlanetaryWaterWorld::new(PlanetaryWaterConfig::default(), Vec::new())?;
                self.planetary_water.insert(SpacewarsWater {
                    world,
                    slots: Vec::new(),
                    body_submerged: BTreeMap::new(),
                    water_fixture: false,
                    follow_ship: false,
                    previous_controls: [false; 2],
                    entry_splashes: 0,
                    crater_syncs: 0,
                    last_immersed_bodies: 0,
                })
            }
        };

        let water_index = water.world.add_planet(spec)?;
        let added = water
            .world
            .fill_to_surface_radius(water_index, target_surface)?;
        water.slots.push(WaterPlanetSlot {
            planet_index,
            water_index,
            terrain_hash,
            columns,
            min_core_radius: min_core,
        });
        Ok(added)
    }

    pub fn planetary_water(&self) -> Option<&PlanetaryWaterWorld> {
        self.planetary_water.as_ref().map(|w| &w.world)
    }

    pub fn planetary_water_mut(&mut self) -> Option<&mut PlanetaryWaterWorld> {
        self.planetary_water.as_mut().map(|w| &mut w.world)
    }

    pub fn planetary_water_diagnostics(&self) -> Option<PlanetaryWaterDiagnostics> {
        self.planetary_water
            .as_ref()
            .map(SpacewarsWater::diagnostics)
    }

    pub fn is_water_fixture(&self) -> bool {
        self.planetary_water
            .as_ref()
            .is_some_and(|water| water.water_fixture)
    }
}

pub(crate) fn apply_fixture_controls(state: &mut SpacewarsState, actions: &[Action]) {
    let Some(water) = &mut state.planetary_water else {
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
        let world_angle = f64::from(to_planet.y).atan2(f64::from(to_planet.x));
        let local_angle = (world_angle - f64::from(p1.wrapper_angle)).rem_euclid(TAU);
        let moon_water_idx = water.slots[1].water_index;
        let _ = water.world.kick_splash(
            moon_water_idx,
            SplashImpulse {
                local_angle,
                half_arc: 0.45,
                eject_fraction: 0.55,
                radial_speed: 22.0,
                tangential_spread: 2.5,
                max_drops: 10,
            },
        );
        water.entry_splashes += 1;
    }
}

/// Synchronizes live planet poses and destructible terrain craters, advances
/// polar oceans and multi-gravity droplets under live Spacewars gravity, and
/// applies radial buoyancy, drag, and water-entry splashes to live Rapier bodies.
pub(crate) fn step_and_apply_forces(
    state: &mut SpacewarsState,
    pilots: &[surface_sortie::SurfacePilot],
    dt: f32,
    passive_pilots: bool,
) {
    if state.planetary_water.is_none() || !dt.is_finite() || dt <= 0.0 {
        return;
    }

    let mut water = state
        .planetary_water
        .take()
        .expect("checked planetary_water.is_some()");

    // 1. Sync live planet poses and any destructible terrain edits/craters.
    for slot in &mut water.slots {
        let Some(&planet) = state.planets.get(slot.planet_index) else {
            continue;
        };
        let mut pose = live_planet_pose(&planet, state.sun);
        if !pilots.is_empty()
            && !passive_pilots
            && let Some(motion) = state
                .physics
                .world
                .motion(state.physics.planet_body(slot.planet_index))
        {
            pose.center = motion.position;
            pose.angle = f64::from(motion.angle);
        }
        let _ = water.world.set_planet_pose(slot.water_index, pose);

        if let Some(terrain) = state.terrain.planets.get(&slot.planet_index)
            && slot.terrain_hash != Some(terrain.hash)
        {
            let old_bed = water.world.planets()[slot.water_index].bed_radii().to_vec();
            let new_bed =
                sample_terrain_bed_radii(&terrain.field, slot.columns, slot.min_core_radius);

            // Locate the carved crater center & depth for an accompanying blast splash.
            let dtheta = TAU / slot.columns as f64;
            let mut sum_cos = 0.0_f64;
            let mut sum_sin = 0.0_f64;
            let mut max_drop = 0.0_f64;
            let mut carved_cols = 0usize;
            for (col, (&old_r, &new_r)) in old_bed.iter().zip(new_bed.iter()).enumerate() {
                let drop = old_r - new_r;
                if drop > 0.5 {
                    let theta = (col as f64 + 0.5) * dtheta;
                    sum_cos += theta.cos() * drop;
                    sum_sin += theta.sin() * drop;
                    max_drop = max_drop.max(drop);
                    carved_cols += 1;
                }
            }

            let _ = water.world.update_bed_radii(slot.water_index, &new_bed);
            if carved_cols > 0 {
                let crater_angle = sum_sin.atan2(sum_cos).rem_euclid(TAU);
                let _ = water.world.kick_splash(
                    slot.water_index,
                    SplashImpulse {
                        local_angle: crater_angle,
                        half_arc: (carved_cols as f64 * dtheta * 0.65).clamp(0.12, 0.45),
                        eject_fraction: (0.14 + max_drop * 0.018).clamp(0.14, 0.42),
                        radial_speed: (10.0 + max_drop * 1.0).clamp(10.0, 24.0),
                        tangential_spread: 4.5,
                        max_drops: 6,
                    },
                );
            }
            slot.terrain_hash = Some(terrain.hash);
            water.crater_syncs += 1;
        }
    }

    // 2. Step polar oceans and multi-gravity ballistic droplets using the live
    //    Spacewars gravity sources already assembled by `apply_world_gravity`.
    let source_count = (usize::from(state.sun.is_some()) + state.planets.len())
        .min(state.gravity_participants.len());
    let sources = &state.gravity_participants[..source_count];
    step_with_spacewars_gravity(
        &mut water.world,
        f64::from(dt),
        sources,
        state.config.delta_time(),
    );

    // 3. Apply radial buoyancy, stability-clamped drag, and water-entry splash
    //    kicks to live Rapier bodies (ships, tanks, rovers, pilots, debris,
    //    detached terrain fragments, and loose wood).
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

    for rover in &state.rovers {
        if let Some(bodies) = state.physics.rover_bodies(rover) {
            for (idx, body) in bodies.into_iter().enumerate() {
                let radius = if idx == 0 {
                    ROVER_CHASSIS_WATER_RADIUS
                } else {
                    ROVER_WHEEL_WATER_RADIUS
                };
                let key = body.entity.value() ^ ((body.role.value() as u64) << 40);
                actors.push((key, body, radius, false));
            }
        }
    }

    for pilot in pilots {
        if pilot.aboard_ship() {
            continue;
        }
        let entity = surface_sortie::pilot_physics_id(pilot.owner);
        actors.push((
            entity.value(),
            physics::primary_body(entity),
            SPACELING_WATER_RADIUS,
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

    let mut seen_wet: BTreeSet<u64> = BTreeSet::new();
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

        seen_wet.insert(key);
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

        // Trigger a volume-conserving splash when a dry body plunges into the
        // ocean at speed.
        let prev_sub = water.body_submerged.get(&key).copied().unwrap_or(0.0);
        if prev_sub < 0.05 && imm.submerged_fraction >= 0.08 {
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
        }
        water.body_submerged.insert(key, imm.submerged_fraction);
    }

    water.body_submerged.retain(|key, _| seen_wet.contains(key));

    for (water_planet_idx, impulse) in queued_splashes {
        if let Ok(ejected) = water.world.kick_splash(water_planet_idx, impulse)
            && ejected > 0.0
        {
            water.entry_splashes += 1;
        }
    }

    state.planetary_water = Some(water);
}

pub(crate) fn render_in_world(state: &SpacewarsState, camera: Camera2, frame: &mut RenderFrame) {
    render_in_world_on_layer(state, camera, 480.0, WATER_WORLD_BASE_LAYER, frame);
}

pub(crate) fn render_in_world_on_layer(
    state: &SpacewarsState,
    camera: Camera2,
    viewport_height: f32,
    base_layer: i32,
    frame: &mut RenderFrame,
) {
    let Some(water) = &state.planetary_water else {
        return;
    };
    render_planetary_water_on_layer(
        &water.world,
        camera.height,
        viewport_height,
        base_layer,
        frame,
    );
}

impl SpacewarsScenario {
    /// Initializes an interactive Spacewars planetary water world at true
    /// Spacewars meter/tonne/second scale (`SURFACE_GRAVITY = 18 m/s²`):
    /// - Planet 0: 60 m destructible ocean world (`18 m/s²`, 6 m global ocean)
    /// - Planet 1: 22 m destructible water moon (`~6.3 m/s²`, 2.5 m ocean)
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
                mass: surface_mass(22.0) * 0.35,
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
        state.rover_builds = vec![
            RoverBuildState {
                owner_id: Some(0),
                progress: 0.0,
            },
            RoverBuildState {
                owner_id: None,
                progress: 0.0,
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
        if let Some(water) = &mut state.planetary_water {
            water.water_fixture = true;
        }
        refresh_player_planet_counts(&mut state);
        state
    }

    pub fn render_water_fixture(state: &SpacewarsState) -> RenderFrame {
        let follow = state
            .planetary_water
            .as_ref()
            .is_some_and(|w| w.follow_ship);
        let camera = if follow {
            player_camera(state, 0)
        } else {
            let center = if state.planets.len() >= 2 {
                (state.planets[0].position + state.planets[1].position) * 0.5
                    + Vec2::new(-18.0, 0.0)
            } else {
                state
                    .planets
                    .first()
                    .map_or(Vec2::new(500.0, 500.0), |p| p.position)
            };
            Camera2::new(render_point(center), 255.0)
        };

        let mut frame = render_state_with_camera(state, camera, RenderOptions::player());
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
            20.0,
            RenderColor::WHITE,
        );
        text(
            &mut frame,
            0.402,
            "Cannon: K / Y (carve craters)   Laser: Space / B   Turn: A/D   Thrust: W   Brake: S"
                .into(),
            12.5,
            RenderColor::WHITE,
        );
        text(
            &mut frame,
            -0.402,
            "T / X: moon splash   V / L: orbital/ship view   U/I: zoom   Esc: pause".into(),
            12.5,
            RenderColor::WHITE,
        );
        let diag = state.planetary_water_diagnostics().unwrap_or_default();
        text(
            &mut frame,
            -0.458,
            format!(
                "Hull {:.0}%   Droplets {}   Transfers {}   Splashes {}   Craters {}   Vol {:.0} m²",
                100.0 * state.ships[0].life / state.ships[0].life_max.max(1.0),
                diag.droplets,
                diag.inter_body_transfers,
                diag.entry_splashes,
                diag.crater_syncs,
                diag.total_volume,
            ),
            12.5,
            RenderColor::rgb(0.45, 0.88, 1.0),
        );
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const STEP_DT: Duration = Duration::from_nanos(16_666_667);

    #[test]
    fn water_fixture_conserves_volume_through_crater_sync_buoyancy_and_moon_transfer() {
        let mut state = SpacewarsScenario::init_water_fixture(42);
        let initial_vol = state.planetary_water().unwrap().total_volume();
        assert!(initial_vol > 1_000.0);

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
        assert!(
            diag.entry_splashes >= 2,
            "expected moon splash + debris splashdown: {diag:?}"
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

        // Both orbital and follow-ship views render cleanly with finite coords.
        let orbital = SpacewarsScenario::render_water_fixture(&state);
        assert!(orbital.layers.iter().any(|l| l.z == WATER_WORLD_BASE_LAYER));
        let toggle_view = [water_fixture_controls(false, true)];
        SpacewarsScenario::step(&mut state, &toggle_view, STEP_DT);
        let closeup = SpacewarsScenario::render_water_fixture(&state);
        assert!(closeup.layers.iter().any(|l| l.z == WATER_WORLD_BASE_LAYER));
        assert_ne!(orbital.camera, closeup.camera);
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
