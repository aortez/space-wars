//! Unified C3 ship observation (`ship_polar_v2`), control encoding
//! (`ship_controls_v1`), and lightweight headless training episode
//! (`ShipEpisode`) sharing ordinary Spacewars physics (`FlightControlMode::Learned`).
use super::*;
use crate::weapons;
use combat::SurfaceWeaponAction;
use engine_common::brain_controls::{BodyProfile, ShipControls};
use engine_rapier::world::{
    BodyId as PhysicsBodyId,
    polar::{
        PolarFilter, PolarProfile, PolarSensor,
        policy::{
            ACCELERATION_SCALE, CREATURE_OBJECT_WIDTH, CREATURE_SELF_FEATURES, CreatureObservation,
            DISTANCE_SCALE, OBJECT_CAPACITY, ObjectExtent, ObjectKind, Observer, POLAR_CELL_COUNT,
            PolicyGeometry, PolicyMotion, SHIP_EXTRA_FEATURES, SPEED_SCALE, TIME_SCALE,
            stamp_polar_hazards_from_objects,
        },
    },
};
use flight::FlightControlMode;
use flight_environment::{FLIGHT_BODY_LENGTH, FLIGHT_DT};
use pilot::MaterialFlightStart;
use serde::{Deserialize, Serialize};

/// Fine-scale window (`3` ship body lengths = `24 m`) for `goal_near_x/y`,
/// matching the near-target approach precision channel used on Clock Crow.
pub const SHIP_GOAL_NEAR_METERS: f32 = 3.0 * FLIGHT_BODY_LENGTH;
/// Fine-scale velocity window (`1` ship body length/s = `8 m/s`) for
/// `goal_vel_near_x/y`, measured relative to the ship's body origin velocity
/// (`nav_goal_velocity - flight.ship.velocity`) to match arrival dwell and
/// physical braking even while spinning.
pub const SHIP_GOAL_VEL_NEAR_MPS: f32 = FLIGHT_BODY_LENGTH;

/// Approximate open-wing ship hull width in meters (`body_width / body_length`).
const SHIP_HULL_WIDTH_METERS: f32 = 5.0;
/// Exponential per-tick decay factor for `took_hit_recently` (~0.3 s half-life at 60 Hz).
const HIT_RECENCY_DECAY: f32 = 0.96;

/// Default arrival tolerances for non-landing flight waypoints (`want_land = false`).
pub const DEFAULT_ARRIVAL_RADIUS: f32 = 4.0;
pub const DEFAULT_ARRIVAL_SPEED: f32 = 1.5;
pub const DEFAULT_ARRIVAL_SPIN: f32 = 0.35;
pub const DEFAULT_DWELL_TICKS: u32 = 30;
/// Consecutive `LandingPhase::Landed` ticks required to confirm a clean touchdown.
pub const DEFAULT_LANDING_SETTLE_TICKS: u32 = 30;

/// Independent combat target supplied by the planner or training tier when
/// `weapons_free` is active.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ShipFireTarget {
    pub position: Vec2,
    pub velocity: Vec2,
    pub health_fraction: f32,
}

/// Executive orders supplied above the unified C3 ship brain: navigation
/// (`has_nav_goal`, `want_land`) and combat (`weapons_free`, `fire_target`)
/// are orthogonal so the ship can transit, land, dogfight, or escort seamlessly.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ShipOrders {
    pub has_nav_goal: bool,
    pub nav_goal: Vec2,
    pub nav_goal_velocity: Vec2,
    pub want_land: bool,
    pub weapons_free: bool,
    pub fire_target: Option<ShipFireTarget>,
}

/// Per-tick host context passed into [`SurfaceSortieState::observe_ship_into`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ShipObservationContext {
    pub orders: ShipOrders,
    pub remaining_seconds: f32,
    pub settle_progress: f32,
    pub took_hit_recently: f32,
    pub previous_controls: ShipControls,
}

/// Translates `ship_controls_v1` into the four ordinary Spacewars actions for
/// `player` (`SurfaceSortieAction` must precede `SurfaceFlightAction` because
/// `SurfaceSortieAction` clears the analog override before `SurfaceFlightAction`
/// applies continuous throttle/brake).
pub fn encode_ship_controls(player: PlayerId, controls: ShipControls) -> [Action; 4] {
    [
        SurfaceSortieAction {
            horizontal: controls.turn(),
            primary_held: controls.thrust_milli > 0,
            interact_held: false,
            brake_held: controls.brake_milli > 0,
            claim_held: false,
        }
        .encode(player),
        SurfaceFlightAction {
            thrust: controls.thrust(),
            brake: controls.brake(),
        }
        .encode(player),
        SurfaceWingAction {
            closed: controls.wings,
        }
        .encode(player),
        SurfaceWeaponAction {
            laser: controls.laser,
            cannon: controls.cannon,
        }
        .encode(player),
    ]
}

fn finite_vec2(v: Vec2) -> bool {
    v.x.is_finite() && v.y.is_finite()
}

fn all_finite(values: &[f32]) -> bool {
    values.iter().all(|v| v.is_finite())
}

impl SurfaceSortieState {
    /// Cached immutable polar sensor sized to the canonical 8.0 m Spacewars ship.
    pub fn ship_creature_sensor_shared(&self) -> Result<std::sync::Arc<PolarSensor>, &'static str> {
        PolarSensor::shared_for_body_length(FLIGHT_BODY_LENGTH)
    }

    /// Natural live flight/combat orders for `player` in Spacewars surface
    /// scenarios: engages the nearest alive enemy ship when combat is enabled,
    /// otherwise approaches the nearest unowned planet (or nearest planet) to land.
    pub fn ship_live_orders(&self, player: usize) -> Option<ShipOrders> {
        let flight = self.free_flight_observation(player)?;
        if !flight.alive
            || !flight.available
            || flight.form != ShipForm::Ship
            || !flight.flight.enabled
            || flight.location != PilotLocation::Aboard(flight.vehicle)
        {
            return None;
        }
        let own_owner = self.pilots.get(player)?.owner.index();
        let ship_pos = flight.ship.position;

        if self.combat_enabled() {
            let mut best_enemy: Option<(f32, ShipFireTarget)> = None;
            for (other_idx, other_pilot) in self.pilots.iter().enumerate() {
                if other_idx == player || other_pilot.owner.index() == own_owner {
                    continue;
                }
                let Some(other_ship) = self.world.ships.get(other_pilot.vehicle.0) else {
                    continue;
                };
                if other_ship.dead || other_ship.form != ShipForm::Ship {
                    continue;
                }
                let other_body = self.world.physics.ship_body(other_pilot.vehicle.0);
                let Some(pos) = self.world.physics.world.center_of_mass(other_body) else {
                    continue;
                };
                let vel = self
                    .world
                    .physics
                    .world
                    .motion(other_body)
                    .map_or(other_ship.velocity, |m| m.linear_velocity);
                let dist_sq = (pos - ship_pos).length_squared();
                let health_fraction = if other_ship.life_max > 0.0 {
                    (other_ship.life / other_ship.life_max).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                if best_enemy.is_none_or(|(best_d, _)| dist_sq < best_d) {
                    best_enemy = Some((
                        dist_sq,
                        ShipFireTarget {
                            position: pos,
                            velocity: vel,
                            health_fraction,
                        },
                    ));
                }
            }
            if let Some((_, target)) = best_enemy {
                return Some(ShipOrders {
                    has_nav_goal: false,
                    nav_goal: Vec2::ZERO,
                    nav_goal_velocity: Vec2::ZERO,
                    want_land: false,
                    weapons_free: true,
                    fire_target: Some(target),
                });
            }
        }

        let target_planet = self
            .world
            .planets
            .iter()
            .filter(|p| p.owner_id != Some(own_owner))
            .min_by(|a, b| {
                (a.position - ship_pos)
                    .length_squared()
                    .total_cmp(&(b.position - ship_pos).length_squared())
            })
            .or_else(|| {
                self.world.planets.iter().min_by(|a, b| {
                    (a.position - ship_pos)
                        .length_squared()
                        .total_cmp(&(b.position - ship_pos).length_squared())
                })
            });

        if let Some(planet) = target_planet {
            let dir = {
                let d = ship_pos - planet.position;
                if d.length_squared() > 1e-4 {
                    d.normalized()
                } else {
                    Vec2::Y
                }
            };
            let goal = planet.position + dir * (planet.radius * BODY_BOUNDS_RADIUS_SCALE + 6.0);
            let goal_vel = planet_surface_velocity(planet, goal);
            return Some(ShipOrders {
                has_nav_goal: true,
                nav_goal: goal,
                nav_goal_velocity: goal_vel,
                want_land: true,
                weapons_free: false,
                fire_target: None,
            });
        }

        Some(ShipOrders::default())
    }

    /// Emits a `ship_polar_v2` observation for `player`'s live Spacewars ship
    /// using [`Self::ship_live_orders`] and [`Self::observe_ship_into`].
    pub fn ship_creature_observation_into(
        &self,
        player: usize,
        sensor: &PolarSensor,
        previous_controls: ShipControls,
        took_hit_recently: f32,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let orders = self
            .ship_live_orders(player)
            .ok_or("ship orders unavailable")?;
        self.ship_creature_observation_with_orders_into(
            player,
            sensor,
            orders,
            previous_controls,
            took_hit_recently,
            out,
        )
    }

    /// Emits a `ship_polar_v2` observation for `player`'s live Spacewars ship
    /// with caller-supplied executive [`ShipOrders`] (e.g. a leased
    /// `DirectorGoal`).
    pub fn ship_creature_observation_with_orders_into(
        &self,
        player: usize,
        sensor: &PolarSensor,
        orders: ShipOrders,
        previous_controls: ShipControls,
        took_hit_recently: f32,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let settle_progress = self.free_flight_observation(player).map_or(0.0, |f| {
            if orders.want_land && f.landing.phase == LandingPhase::Landed {
                1.0
            } else {
                0.0
            }
        });
        let context = ShipObservationContext {
            orders,
            remaining_seconds: 30.0,
            settle_progress,
            took_hit_recently,
            previous_controls,
        };
        self.observe_ship_into(player, sensor, context, out)
    }

    /// Fills `out` with a `ship_polar_v2` [`CreatureObservation`] in the ship's
    /// body-relative frame (nose = `+y`, starboard = `+x`), reusing the shared
    /// `PolarSensor::shared_for_body_length(8.0)` geometry and local scale.
    pub fn observe_ship_into(
        &self,
        player: usize,
        sensor: &PolarSensor,
        context: ShipObservationContext,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        if self.world.physics.material_queries_dirty {
            return Err("ship geometry is not synchronized");
        }
        if !context.remaining_seconds.is_finite()
            || context.remaining_seconds < 0.0
            || !context.settle_progress.is_finite()
            || !context.took_hit_recently.is_finite()
            || !finite_vec2(context.orders.nav_goal)
            || !finite_vec2(context.orders.nav_goal_velocity)
        {
            return Err("invalid ship observation context");
        }
        if let Some(target) = context.orders.fire_target
            && (!finite_vec2(target.position)
                || !finite_vec2(target.velocity)
                || !target.health_fraction.is_finite())
        {
            return Err("invalid ship fire target");
        }
        let flight = self
            .free_flight_observation(player)
            .ok_or("ship state unavailable")?;
        if !flight.alive
            || !flight.available
            || flight.form != ShipForm::Ship
            || !flight.flight.enabled
            || flight.location != PilotLocation::Aboard(flight.vehicle)
        {
            return Err("ship is not in active flight form");
        }
        let world = &self.world.physics.world;
        let body = self.world.physics.ship_body(flight.vehicle.0);
        let com = world.center_of_mass(body).ok_or("missing ship COM")?;
        let velocity = world
            .motion(body)
            .ok_or("missing ship motion")?
            .linear_velocity;
        let ship = &self.world.ships[flight.vehicle.0];
        let health_max = ship.life_max;
        let world_radius = self.world.config.universe_radius as f32;
        if !health_max.is_finite()
            || health_max <= 0.0
            || !world_radius.is_finite()
            || world_radius <= 0.0
        {
            return Err("invalid ship normalization scale");
        }
        let observer = Observer {
            origin: flight.ship.position,
            origin_velocity: flight.ship.velocity,
            angle: flight.ship.angle,
            body_length: FLIGHT_BODY_LENGTH,
        };
        observer.observe_into(
            world,
            sensor,
            PolarFilter {
                excluded: &[body.entity],
                ..Default::default()
            },
            &mut out.geometry,
        )?;

        let orders = context.orders;
        let (goal_pos, goal_vel) = if orders.has_nav_goal {
            (orders.nav_goal, orders.nav_goal_velocity)
        } else {
            (com, velocity)
        };
        let shared = observer.motion_inputs(PolicyMotion {
            goal: goal_pos,
            goal_velocity: goal_vel,
            center: com,
            center_velocity: velocity,
            spin: flight.ship.spin,
            gravity: flight.gravity,
            frame_velocity: flight.frame_velocity,
            frame_spin: flight.planet_motion.spin,
        });

        let armament = ship.weapon_supply();
        let limits = flight.flight.limits;
        let accel_scale = ACCELERATION_SCALE * FLIGHT_BODY_LENGTH;
        let speed_scale = SPEED_SCALE * FLIGHT_BODY_LENGTH;
        let health_fraction = (flight.health / health_max).clamp(0.0, 1.0);
        let grounded =
            flight.landing.supported_feet > 0 || flight.landing.phase == LandingPhase::Landed;
        let energy_fraction = armament.map_or(1.0, |w| (w.energy_percent / 100.0).clamp(0.0, 1.0));

        let mut self_goal = [0.0_f32; CREATURE_SELF_FEATURES.len()];
        self_goal[..shared.len()].copy_from_slice(&shared);
        self_goal[shared.len()..].copy_from_slice(&[
            context.remaining_seconds / TIME_SCALE,
            health_fraction,
            f32::from(grounded),
            energy_fraction,
            SHIP_HULL_WIDTH_METERS / FLIGHT_BODY_LENGTH,
            1.0, // body_height / body_length
            limits.cruise_speed / speed_scale,
            limits.thrust_acceleration / accel_scale,
            flight.gravity.length() / accel_scale,
            1.0, // can_run: ships support swept wings
            f32::from(armament.is_some()),
            context.previous_controls.turn(),
            context.previous_controls.thrust(),
            context.previous_controls.brake(),
            f32::from(context.previous_controls.wings),
        ]);

        let goal_near = if orders.has_nav_goal {
            let local = observer.local(orders.nav_goal - com) / SHIP_GOAL_NEAR_METERS;
            Vec2::new(local.x.clamp(-1.0, 1.0), local.y.clamp(-1.0, 1.0))
        } else {
            Vec2::ZERO
        };
        let goal_vel_near = if orders.has_nav_goal {
            let local = observer.local(orders.nav_goal_velocity - flight.ship.velocity)
                / SHIP_GOAL_VEL_NEAR_MPS;
            Vec2::new(local.x.clamp(-1.0, 1.0), local.y.clamp(-1.0, 1.0))
        } else {
            Vec2::ZERO
        };
        let supported_feet_fraction = (flight.landing.supported_feet.min(2) as f32) * 0.5;
        let solar_exposure = self
            .solar_exposure(player)
            .map_or(0.0, |s| s.intensity.clamp(0.0, 1.0));
        let (rounds_loaded_fraction, reload_progress, laser_recharging) = match armament {
            Some(w) => {
                let loaded = f32::from(w.rounds_loaded) / weapons::ROUND_CAPACITY as f32;
                let reload = w.reload_progress.unwrap_or(
                    if w.rounds_loaded as usize >= weapons::ROUND_CAPACITY {
                        1.0
                    } else {
                        0.0
                    },
                );
                (
                    loaded.clamp(0.0, 1.0),
                    reload.clamp(0.0, 1.0),
                    f32::from(w.laser_recharging),
                )
            }
            None => (0.0, 0.0, 0.0),
        };
        let (fire_pos, fire_rel_vel, fire_health) = match (orders.weapons_free, orders.fire_target)
        {
            (true, Some(target)) => (
                observer.displacement(target.position - com),
                observer.speed(target.velocity - velocity),
                target.health_fraction.clamp(0.0, 1.0),
            ),
            _ => (Vec2::ZERO, Vec2::ZERO, 0.0),
        };

        let ship_extras: [f32; SHIP_EXTRA_FEATURES.len()] = [
            goal_near.x,
            goal_near.y,
            flight.flight.sweep.clamp(0.0, 1.0),
            supported_feet_fraction,
            context.settle_progress.clamp(0.0, 1.0),
            solar_exposure,
            rounds_loaded_fraction,
            reload_progress,
            laser_recharging,
            f32::from(context.previous_controls.cannon),
            f32::from(context.previous_controls.laser),
            context.took_hit_recently.clamp(0.0, 1.0),
            f32::from(orders.has_nav_goal),
            f32::from(orders.want_land),
            f32::from(orders.weapons_free),
            fire_pos.x,
            fire_pos.y,
            fire_rel_vel.x,
            fire_rel_vel.y,
            fire_health,
            goal_vel_near.x,
            goal_vel_near.y,
        ];

        encode_ship_objects(
            self,
            player,
            &flight,
            observer,
            world_radius,
            &mut out.objects,
            &mut out.object_sources,
        )?;
        stamp_polar_hazards_from_objects(&out.objects, &mut out.geometry.hazard_cells);

        out.self_goal = self_goal;
        out.crow_extras = [0.0; _];
        out.tank_extras = [0.0; _];
        out.spaceling_extras = [0.0; _];
        out.ship_extras = ship_extras;

        if !(all_finite(&out.self_goal)
            && all_finite(&out.ship_extras)
            && all_finite(out.geometry.cells.as_flattened())
            && (out.geometry.hazard_cells.is_empty()
                || (out.geometry.hazard_cells.len() == POLAR_CELL_COUNT
                    && all_finite(&out.geometry.hazard_cells)))
            && all_finite(out.geometry.rays.as_flattened())
            && all_finite(&out.geometry.nearest)
            && all_finite(out.objects.as_flattened()))
        {
            return Err("non-finite ship observation");
        }
        Ok(())
    }
}

fn encode_ship_objects(
    state: &SurfaceSortieState,
    player: usize,
    flight: &free_flight::FreeFlightObservation,
    observer: Observer,
    world_radius: f32,
    objects: &mut [[f32; CREATURE_OBJECT_WIDTH]; OBJECT_CAPACITY],
    sources: &mut [Option<PhysicsBodyId>; OBJECT_CAPACITY],
) -> Result<(), &'static str> {
    const OBJECT_MOTION_START: usize = 1 + ObjectKind::ClockExit as usize;

    let world = &state.world.physics.world;
    let own = state.world.physics.ship_body(flight.vehicle.0).entity;
    let own_owner = state.pilots.get(player).map(|p| p.owner.index());
    let active =
        (!state.world.planets.is_empty()).then(|| state.world.physics.planet_body(flight.planet));
    let solar = state.solar_hazard();
    let distance_scale = DISTANCE_SCALE * FLIGHT_BODY_LENGTH;

    let mut candidates = Vec::with_capacity(OBJECT_CAPACITY + 8);
    for record in world.motions().filter(|r| r.id.entity != own) {
        let radius = world.body_solid_radius(record.id);
        let (kind, bound, hazard_radius, hazard_enabled) =
            match physics::classify_entity(record.id.entity) {
                Some(physics::MechanicalEntity::Body(BodyId::Planet(index))) => {
                    let fallback = state.world.planets.get(index).map_or(0.0, |p| p.radius);
                    (ObjectKind::Planet, radius.unwrap_or(fallback), 0.0, false)
                }
                Some(physics::MechanicalEntity::Body(BodyId::Sun)) => {
                    let Some(radius) = radius else {
                        continue;
                    };
                    let (hr, enabled) =
                        solar.map_or((0.0, false), |s| (s.heat_radius, s.heat_radius > s.radius));
                    (ObjectKind::Sun, radius, hr, enabled)
                }
                Some(physics::MechanicalEntity::World) => {
                    if radius.is_none() {
                        continue;
                    }
                    (ObjectKind::EnclosingEdge, world_radius, 0.0, false)
                }
                Some(physics::MechanicalEntity::Debris(physics_id)) => {
                    let Some(radius) = radius else {
                        continue;
                    };
                    let is_enemy_shell = state.world.debris.iter().any(|d| {
                        !d.dead
                            && d.physics_id == physics_id
                            && d.kind == DebrisKind::Shell
                            && d.owner_id != own_owner
                    });
                    if is_enemy_shell {
                        (ObjectKind::OtherSolid, radius, radius.max(2.0), true)
                    } else {
                        (ObjectKind::OtherSolid, radius, 0.0, false)
                    }
                }
                _ => match radius {
                    Some(radius) => (ObjectKind::OtherSolid, radius, 0.0, false),
                    None => continue,
                },
            };
        let clearance = (record.motion.position - observer.origin).length() - bound;
        candidates.push((
            kind,
            clearance,
            bound,
            hazard_radius,
            hazard_enabled,
            record,
        ));
    }
    // Keep global landmarks (planets, sun, arena boundary) first, then live
    // enemy shells ahead of passive solids, breaking ties by clearance then
    // stable BodyId.
    candidates.sort_by(|a, b| {
        (a.0 == ObjectKind::OtherSolid)
            .cmp(&(b.0 == ObjectKind::OtherSolid))
            .then_with(|| (!a.4).cmp(&(!b.4)))
            .then_with(|| a.1.total_cmp(&b.1))
            .then_with(|| a.5.id.cmp(&b.5.id))
    });

    objects.fill([0.0; CREATURE_OBJECT_WIDTH]);
    sources.fill(None);
    for (index, (kind, _, bound, hazard_radius, hazard_enabled, record)) in
        candidates.into_iter().take(OBJECT_CAPACITY).enumerate()
    {
        let row = &mut objects[index];
        row[0] = 1.0;
        row[kind as usize] = 1.0;
        row[OBJECT_MOTION_START..].copy_from_slice(&observer.object_inputs(
            world,
            record,
            ObjectExtent {
                distance_scale,
                radius: bound,
                hazard_radius,
                hazard_enabled,
                active_frame: active.is_some_and(|a| record.id == a),
            },
        )?);
        sources[index] = Some(record.id);
    }
    Ok(())
}

/// World archetype used by [`ShipEpisode`] for fast single-planet training,
/// 1v1 combat duels, and multi-planet arena transfers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShipArenaKind {
    /// Genuine planetless open space at Spacewars world scale (T0 flight).
    OpenFlight,
    /// Single destructible material planet with real gravity and spin (T1/T2).
    PlanetTerrain,
    /// Two combat-armed ships around a destructible material planet (T3/T4).
    DuelCombat,
    /// Full multi-planet arena with sun and orbiting planets (transfer benchmark).
    ArenaTransfer,
}

/// Configuration for one headless [`ShipEpisode`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShipEpisodeConfig {
    pub seed: u64,
    pub arena: ShipArenaKind,
    pub start: MaterialFlightStart,
    pub opponent_start: Option<MaterialFlightStart>,
    pub orders: ShipOrders,
    pub max_ticks: u32,
    /// Require zero hull damage during arrival/landing; if true, taking
    /// collision damage ends the episode immediately as [`ShipEpisodeOutcome::Crashed`].
    pub fail_on_damage: bool,
}

impl ShipEpisodeConfig {
    pub fn open_flight(seed: u64, start: MaterialFlightStart, goal_offset: Vec2) -> Self {
        Self {
            seed,
            arena: ShipArenaKind::OpenFlight,
            start,
            opponent_start: None,
            orders: ShipOrders {
                has_nav_goal: true,
                nav_goal: goal_offset, // resolved relative to initial COM on construction
                nav_goal_velocity: Vec2::ZERO,
                want_land: false,
                weapons_free: false,
                fire_target: None,
            },
            max_ticks: 1200,
            fail_on_damage: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShipEpisodeOutcome {
    Arrived,
    Landed,
    EnemyDestroyed,
    Crashed,
    ShipLost,
    OutOfBounds,
    Timeout,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct ShipEpisodeMetrics {
    pub ticks: u32,
    pub settle_ticks: u32,
    pub shells_fired: u64,
    pub laser_ticks: u32,
    pub cannon_hits: u64,
    pub laser_hit_ticks: u64,
    pub damage_taken: f32,
    pub enemy_damage_dealt: f32,
    pub best_goal_distance: f32,
    pub final_goal_distance: f32,
    pub outcome: Option<ShipEpisodeOutcome>,
}

struct SeatTracker {
    previous_controls: ShipControls,
    initial_health: f32,
    last_health: f32,
    took_hit_recently: f32,
}

/// Headless Spacewars ship training episode executing real physics at 60 Hz
/// under `FlightControlMode::Learned`.
pub struct ShipEpisode {
    state: SurfaceSortieState,
    config: ShipEpisodeConfig,
    orders: ShipOrders,
    seats: Vec<SeatTracker>,
    metrics: ShipEpisodeMetrics,
}

impl ShipEpisode {
    pub fn new(config: ShipEpisodeConfig) -> Result<Self, &'static str> {
        if config.max_ticks == 0 {
            return Err("ship episode max_ticks must be positive");
        }
        let mut state = match config.arena {
            ShipArenaKind::OpenFlight => {
                let mut s = SurfaceSortieScenario::init_open_space_flight(
                    config.seed,
                    1,
                    &[(PlayerId::PLAYER_1, config.start)],
                );
                s.enable_pilot_combat();
                s
            }
            ShipArenaKind::PlanetTerrain => {
                let mut s = SurfaceSortieScenario::init_material_flight(
                    config.seed,
                    1,
                    &[(PlayerId::PLAYER_1, config.start)],
                );
                s.enable_pilot_combat();
                s
            }
            ShipArenaKind::DuelCombat => {
                let opp = config.opponent_start.unwrap_or(MaterialFlightStart {
                    bearing: config.start.bearing + 0.9,
                    altitude: config.start.altitude,
                    radial_speed: 0.0,
                    lateral_speed: 0.0,
                    heading_offset: 0.0,
                });
                SurfaceSortieScenario::init_material_combat_flight(
                    config.seed,
                    &[
                        (PlayerId::PLAYER_1, config.start),
                        (PlayerId::PLAYER_2, opp),
                    ],
                )
            }
            ShipArenaKind::ArenaTransfer => SurfaceSortieScenario::init_material_arena(config.seed),
        };

        let seat_count = state.player_count();
        for seat in 0..seat_count {
            state.set_flight_control_mode(seat, FlightControlMode::Learned);
            state.pilots[seat].recovery = None;
        }
        if config.arena != ShipArenaKind::ArenaTransfer {
            state.claims.clear();
            state.outposts.clear();
        }

        // One neutral setup tick arms controls and synchronizes the material BVH.
        SurfaceSortieScenario::step(&mut state, &[], FLIGHT_DT);

        let initial_com = state
            .free_flight_observation(0)
            .map(|f| f.ship.position)
            .ok_or("missing primary ship after setup")?;

        let mut orders = config.orders;
        if config.arena == ShipArenaKind::OpenFlight && orders.has_nav_goal {
            // In OpenFlight config, `nav_goal` starts as an offset from initial ship pose.
            orders.nav_goal += initial_com;
        }

        let mut seats = Vec::with_capacity(seat_count);
        for seat in 0..seat_count {
            let health = state
                .free_flight_observation(seat)
                .map_or(100.0, |f| f.health);
            seats.push(SeatTracker {
                previous_controls: ShipControls::default(),
                initial_health: health,
                last_health: health,
                took_hit_recently: 0.0,
            });
        }

        let initial_dist = if orders.has_nav_goal {
            initial_com.distance_to(orders.nav_goal)
        } else {
            0.0
        };
        let mut episode = Self {
            state,
            config,
            orders,
            seats,
            metrics: ShipEpisodeMetrics {
                best_goal_distance: initial_dist,
                final_goal_distance: initial_dist,
                ..Default::default()
            },
        };
        episode.refresh_fire_target();
        Ok(episode)
    }

    pub const fn body_profile(&self) -> BodyProfile<'static> {
        BodyProfile::ship()
    }

    pub fn state(&self) -> &SurfaceSortieState {
        &self.state
    }

    pub fn metrics(&self) -> ShipEpisodeMetrics {
        self.metrics
    }

    pub fn outcome(&self) -> Option<ShipEpisodeOutcome> {
        self.metrics.outcome
    }

    pub fn orders(&self) -> ShipOrders {
        self.orders
    }

    pub fn set_orders(&mut self, orders: ShipOrders) {
        self.orders = orders;
    }

    /// Runs `iterations` profiled polar sensor observations for `seat`,
    /// accumulating exact per-stage timings into [`PolarProfile`].
    pub fn profile_polar(
        &self,
        seat: usize,
        sensor: &PolarSensor,
        force_zero_angle: bool,
        iterations: usize,
    ) -> Result<PolarProfile, &'static str> {
        let flight = self
            .state
            .free_flight_observation(seat)
            .ok_or("ship state unavailable")?;
        let body = self.state.world.physics.ship_body(flight.vehicle.0);
        let observer = Observer {
            origin: flight.ship.position,
            origin_velocity: flight.ship.velocity,
            angle: if force_zero_angle {
                0.0
            } else {
                flight.ship.angle
            },
            body_length: FLIGHT_BODY_LENGTH,
        };
        let mut geom = PolicyGeometry::default();
        let mut prof = PolarProfile::default();
        for _ in 0..iterations {
            sensor.observe_policy_profiled_into(
                &self.state.world.physics.world,
                observer,
                PolarFilter {
                    excluded: &[body.entity],
                    ..Default::default()
                },
                &mut geom,
                &mut prof,
            )?;
        }
        Ok(prof)
    }

    /// Fills `out` with the `ship_polar_v2` observation for `seat` (`0` = primary,
    /// `1` = opponent in duel/arena modes).
    pub fn observe_into(
        &self,
        seat: usize,
        sensor: &PolarSensor,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let tracker = self.seats.get(seat).ok_or("invalid ship seat")?;
        let remaining_ticks = self.config.max_ticks.saturating_sub(self.metrics.ticks);
        let orders = if seat == 0 {
            self.orders
        } else {
            self.opponent_orders(seat)
        };
        let settle_target = if orders.want_land {
            DEFAULT_LANDING_SETTLE_TICKS
        } else {
            DEFAULT_DWELL_TICKS
        };
        let settle_progress = if seat == 0 {
            (self.metrics.settle_ticks as f32 / settle_target as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.state.observe_ship_into(
            seat,
            sensor,
            ShipObservationContext {
                orders,
                remaining_seconds: remaining_ticks as f32 * FLIGHT_DT.as_secs_f32(),
                settle_progress,
                took_hit_recently: tracker.took_hit_recently,
                previous_controls: tracker.previous_controls,
            },
            out,
        )
    }

    fn opponent_orders(&self, seat: usize) -> ShipOrders {
        let mut orders = ShipOrders {
            has_nav_goal: false,
            nav_goal: Vec2::ZERO,
            nav_goal_velocity: Vec2::ZERO,
            want_land: false,
            weapons_free: self.config.arena == ShipArenaKind::DuelCombat,
            fire_target: None,
        };
        if orders.weapons_free
            && seat != 0
            && let Some(primary) = self.state.free_flight_observation(0)
            && primary.alive
            && primary.form == ShipForm::Ship
        {
            let max = self.state.world.ships[primary.vehicle.0].life_max.max(1.0);
            orders.fire_target = Some(ShipFireTarget {
                position: primary.ship.position,
                velocity: primary.ship.velocity,
                health_fraction: (primary.health / max).clamp(0.0, 1.0),
            });
        }
        orders
    }

    fn refresh_fire_target(&mut self) {
        if !self.orders.weapons_free || self.seats.len() < 2 {
            return;
        }
        self.orders.fire_target = self
            .state
            .free_flight_observation(1)
            .filter(|opp| opp.alive && opp.form == ShipForm::Ship)
            .map(|opp| {
                let max = self.state.world.ships[opp.vehicle.0].life_max.max(1.0);
                ShipFireTarget {
                    position: opp.ship.position,
                    velocity: opp.ship.velocity,
                    health_fraction: (opp.health / max).clamp(0.0, 1.0),
                }
            });
    }

    /// Advances the episode by one 60 Hz physics tick.
    pub fn step(
        &mut self,
        primary: ShipControls,
        opponent: Option<ShipControls>,
    ) -> Option<ShipEpisodeOutcome> {
        if self.metrics.outcome.is_some() {
            return self.metrics.outcome;
        }
        let mut actions = Vec::with_capacity(8);
        actions.extend(encode_ship_controls(PlayerId::PLAYER_1, primary));
        self.seats[0].previous_controls = primary;
        if primary.laser {
            self.metrics.laser_ticks += 1;
        }
        if self.seats.len() > 1 {
            let opp = opponent.unwrap_or_default();
            actions.extend(encode_ship_controls(PlayerId::PLAYER_2, opp));
            self.seats[1].previous_controls = opp;
        }

        SurfaceSortieScenario::step(&mut self.state, &actions, FLIGHT_DT);
        self.metrics.ticks += 1;

        for (seat, tracker) in self.seats.iter_mut().enumerate() {
            tracker.took_hit_recently *= HIT_RECENCY_DECAY;
            let health = self
                .state
                .free_flight_observation(seat)
                .map_or(0.0, |f| f.health);
            if health + 1e-4 < tracker.last_health {
                tracker.took_hit_recently = 1.0;
            }
            tracker.last_health = health;
        }

        let telemetry = self.state.combat_telemetry(0);
        self.metrics.shells_fired = telemetry.shells_fired;
        self.metrics.cannon_hits = telemetry.cannon_hits;
        self.metrics.laser_hit_ticks = telemetry.laser_hit_ticks;
        self.metrics.damage_taken =
            (self.seats[0].initial_health - self.seats[0].last_health).max(0.0);
        if self.seats.len() > 1 {
            self.metrics.enemy_damage_dealt =
                (self.seats[1].initial_health - self.seats[1].last_health).max(0.0);
        }

        self.refresh_fire_target();
        self.evaluate_outcome()
    }

    fn evaluate_outcome(&mut self) -> Option<ShipEpisodeOutcome> {
        let Some(flight) = self.state.free_flight_observation(0) else {
            self.metrics.outcome = Some(ShipEpisodeOutcome::ShipLost);
            return self.metrics.outcome;
        };
        if !flight.alive || flight.form != ShipForm::Ship {
            self.metrics.outcome = Some(ShipEpisodeOutcome::ShipLost);
            return self.metrics.outcome;
        }
        let universe_radius = self.state.world.config.universe_radius as f32;
        let body = self.state.world.physics.ship_body(flight.vehicle.0);
        let com = self
            .state
            .world
            .physics
            .world
            .center_of_mass(body)
            .unwrap_or(flight.ship.position);
        if com.distance_to(Vec2::splat(universe_radius)) > universe_radius {
            self.metrics.outcome = Some(ShipEpisodeOutcome::OutOfBounds);
            return self.metrics.outcome;
        }
        if self.config.fail_on_damage && self.metrics.damage_taken > 1e-3 {
            self.metrics.outcome = Some(ShipEpisodeOutcome::Crashed);
            return self.metrics.outcome;
        }

        if self.orders.has_nav_goal {
            let dist = com.distance_to(self.orders.nav_goal);
            let rel_speed = (flight.ship.velocity - self.orders.nav_goal_velocity).length();
            self.metrics.final_goal_distance = dist;
            self.metrics.best_goal_distance = self.metrics.best_goal_distance.min(dist);

            if self.orders.want_land {
                if flight.landing.phase == LandingPhase::Landed
                    && dist <= DEFAULT_ARRIVAL_RADIUS * 3.0
                {
                    self.metrics.settle_ticks += 1;
                    if self.metrics.settle_ticks >= DEFAULT_LANDING_SETTLE_TICKS {
                        self.metrics.outcome = Some(ShipEpisodeOutcome::Landed);
                        return self.metrics.outcome;
                    }
                } else {
                    self.metrics.settle_ticks = 0;
                }
            } else if dist <= DEFAULT_ARRIVAL_RADIUS
                && rel_speed <= DEFAULT_ARRIVAL_SPEED
                && flight.ship.spin.abs() <= DEFAULT_ARRIVAL_SPIN
            {
                self.metrics.settle_ticks += 1;
                if self.metrics.settle_ticks >= DEFAULT_DWELL_TICKS {
                    self.metrics.outcome = Some(ShipEpisodeOutcome::Arrived);
                    return self.metrics.outcome;
                }
            } else {
                self.metrics.settle_ticks = 0;
            }
        }

        if self.orders.weapons_free && self.seats.len() > 1 {
            let enemy_alive = self
                .state
                .free_flight_observation(1)
                .is_some_and(|opp| opp.alive && opp.form == ShipForm::Ship);
            if !enemy_alive {
                self.metrics.outcome = Some(ShipEpisodeOutcome::EnemyDestroyed);
                return self.metrics.outcome;
            }
        }

        if self.metrics.ticks >= self.config.max_ticks {
            self.metrics.outcome = Some(ShipEpisodeOutcome::Timeout);
        }
        self.metrics.outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start_at(bearing: f32, altitude: f32) -> MaterialFlightStart {
        MaterialFlightStart {
            bearing,
            altitude,
            radial_speed: 0.0,
            lateral_speed: 0.0,
            heading_offset: 0.0,
        }
    }

    #[test]
    fn observe_ship_into_populates_body_frame_swept_wings_and_combat_orders() {
        let sensor = PolarSensor::shared_for_body_length(FLIGHT_BODY_LENGTH).unwrap();
        let config = ShipEpisodeConfig {
            seed: 42,
            arena: ShipArenaKind::DuelCombat,
            start: start_at(-0.4, 90.0),
            opponent_start: Some(start_at(0.4, 90.0)),
            orders: ShipOrders {
                has_nav_goal: true,
                nav_goal: Vec2::new(20.0, 120.0),
                nav_goal_velocity: Vec2::ZERO,
                want_land: true,
                weapons_free: true,
                fire_target: None,
            },
            max_ticks: 300,
            fail_on_damage: false,
        };
        let mut ep = ShipEpisode::new(config).unwrap();
        let mut obs = CreatureObservation::default();
        ep.observe_into(0, &sensor, &mut obs).unwrap();

        // Executive order flags and opponent combat target are populated.
        assert_eq!(obs.ship_extras[12], 1.0); // has_nav_goal
        assert_eq!(obs.ship_extras[13], 1.0); // want_land
        assert_eq!(obs.ship_extras[14], 1.0); // weapons_free
        assert!(obs.ship_extras[19] > 0.99); // fire_target_health
        assert!(obs.ship_extras[6] > 0.99); // rounds_loaded_fraction (2/2)

        // Objects include Planet, EnclosingEdge, and OtherSolid (opponent ship).
        assert!(
            obs.objects
                .iter()
                .any(|r| r[0] > 0.5 && r[ObjectKind::Planet as usize] > 0.5)
        );
        assert!(
            obs.objects
                .iter()
                .any(|r| r[0] > 0.5 && r[ObjectKind::EnclosingEdge as usize] > 0.5)
        );
        assert!(
            obs.objects
                .iter()
                .any(|r| r[0] > 0.5 && r[ObjectKind::OtherSolid as usize] > 0.5)
        );

        // Sweeping wings and firing cannon/laser all work under ship_controls_v1
        // without rejecting swept-wing observations.
        let controls = ShipControls {
            turn_milli: 250,
            thrust_milli: 600,
            brake_milli: 0,
            wings: true,
            cannon: true,
            laser: true,
        };
        for _ in 0..12 {
            ep.step(controls, None);
        }
        ep.observe_into(0, &sensor, &mut obs).unwrap();
        assert!(obs.ship_extras[2] > 0.0, "expected wing sweep to increase");
        assert!(
            ep.metrics().shells_fired >= 1,
            "expected cannon round fired"
        );
        assert_eq!(ep.metrics().laser_ticks, 12);
        assert_eq!(obs.ship_extras[9], 1.0); // previous_cannon
        assert_eq!(obs.ship_extras[10], 1.0); // previous_laser
    }

    #[test]
    fn open_flight_episode_is_deterministic_and_honors_analog_controls() {
        let sensor = PolarSensor::shared_for_body_length(FLIGHT_BODY_LENGTH).unwrap();
        let config = ShipEpisodeConfig::open_flight(7, start_at(0.0, 90.0), Vec2::new(0.0, 50.0));

        let mut ep_a = ShipEpisode::new(config).unwrap();
        let mut ep_b = ShipEpisode::new(config).unwrap();
        let thrust = ShipControls {
            turn_milli: 0,
            thrust_milli: 500,
            brake_milli: 0,
            wings: false,
            cannon: false,
            laser: false,
        };
        let mut obs_a = CreatureObservation::default();
        let mut obs_b = CreatureObservation::default();
        for _ in 0..40 {
            ep_a.step(thrust, None);
            ep_b.step(thrust, None);
        }
        ep_a.observe_into(0, &sensor, &mut obs_a).unwrap();
        ep_b.observe_into(0, &sensor, &mut obs_b).unwrap();
        assert_eq!(obs_a, obs_b);
        assert_eq!(ep_a.metrics(), ep_b.metrics());
        assert!(
            ep_a.metrics().final_goal_distance < 49.0,
            "expected analog half-thrust to close toward +y goal, dist={}",
            ep_a.metrics().final_goal_distance
        );
        assert_eq!(ep_a.metrics().shells_fired, 0);
    }

    #[test]
    fn ship_live_orders_keeps_combat_orthogonal_and_flags_enemy_shells_as_hazards() {
        let sensor = PolarSensor::shared_for_body_length(FLIGHT_BODY_LENGTH).unwrap();
        let config = ShipEpisodeConfig {
            seed: 17,
            arena: ShipArenaKind::DuelCombat,
            start: start_at(-0.35, 85.0),
            opponent_start: Some(start_at(0.35, 85.0)),
            orders: ShipOrders {
                weapons_free: true,
                ..Default::default()
            },
            max_ticks: 120,
            fail_on_damage: false,
        };
        let mut ep = ShipEpisode::new(config).unwrap();

        let live = ep
            .state
            .ship_live_orders(0)
            .expect("combat ship live orders");
        assert!(
            !live.has_nav_goal && live.weapons_free && live.fire_target.is_some(),
            "live pure combat orders must keep nav_goal orthogonal from fire_target"
        );

        let opp_fire = ShipControls {
            cannon: true,
            ..Default::default()
        };
        for _ in 0..4 {
            ep.step(ShipControls::default(), Some(opp_fire));
        }

        let mut obs0 = CreatureObservation::default();
        let mut obs1 = CreatureObservation::default();
        ep.observe_into(0, &sensor, &mut obs0).unwrap();
        ep.observe_into(1, &sensor, &mut obs1).unwrap();

        const HAZARD_RADIUS_COL: usize = 1 + ObjectKind::ClockExit as usize + 8;
        const HAZARD_ENABLED_COL: usize = 1 + ObjectKind::ClockExit as usize + 9;
        let p0_sees_enemy_shell = obs0.objects.iter().any(|r| {
            r[0] > 0.5
                && r[ObjectKind::OtherSolid as usize] > 0.5
                && r[HAZARD_ENABLED_COL] > 0.5
                && r[HAZARD_RADIUS_COL] > 0.0
        });
        let p1_sees_own_shell_as_hazard = obs1.objects.iter().any(|r| {
            r[0] > 0.5 && r[ObjectKind::OtherSolid as usize] > 0.5 && r[HAZARD_ENABLED_COL] > 0.5
        });
        assert!(
            p0_sees_enemy_shell,
            "primary ship must observe opponent's live cannon shell with hazard_enabled=1"
        );
        assert!(
            obs0.geometry.hazard_cells.iter().any(|&h| h > 0.0),
            "opponent's live cannon shell must also stamp into the spatial polar hazard channel"
        );
        assert!(
            !p1_sees_own_shell_as_hazard,
            "firing ship must not mark its own shell as an incoming hazard"
        );
    }

    #[test]
    fn goal_vel_near_uses_origin_velocity_matches_arrival_frame_and_zeroes_without_nav_goal() {
        let sensor = PolarSensor::shared_for_body_length(FLIGHT_BODY_LENGTH).unwrap();
        let goal_vel = Vec2::new(2.4, -1.6);
        let config = ShipEpisodeConfig {
            seed: 23,
            arena: ShipArenaKind::OpenFlight,
            start: start_at(0.0, 90.0),
            opponent_start: None,
            orders: ShipOrders {
                has_nav_goal: true,
                nav_goal: Vec2::new(0.0, 120.0),
                nav_goal_velocity: goal_vel,
                want_land: false,
                weapons_free: false,
                fire_target: None,
            },
            max_ticks: 120,
            fail_on_damage: false,
        };
        let mut ep = ShipEpisode::new(config).unwrap();
        // Induce spin so ship origin velocity differs meaningfully from COM velocity.
        let spin_ctrl = ShipControls {
            turn_milli: -1000,
            wings: true,
            ..Default::default()
        };
        for _ in 0..20 {
            ep.step(spin_ctrl, None);
        }
        let mut obs = CreatureObservation::default();
        ep.observe_into(0, &sensor, &mut obs).unwrap();
        let flight = ep.state.free_flight_observation(0).unwrap();
        let body = ep.state.world.physics.ship_body(flight.vehicle.0);
        let com_vel = ep
            .state
            .world
            .physics
            .world
            .motion(body)
            .unwrap()
            .linear_velocity;
        assert!(
            (flight.ship.velocity - com_vel).length() > 0.05,
            "spinning ship must exercise distinct origin vs COM velocity"
        );
        let expected_local = (goal_vel - flight.ship.velocity).rotate_radians(-flight.ship.angle)
            / SHIP_GOAL_VEL_NEAR_MPS;
        assert!(
            (obs.ship_extras[20] - expected_local.x.clamp(-1.0, 1.0)).abs() < 1e-4
                && (obs.ship_extras[21] - expected_local.y.clamp(-1.0, 1.0)).abs() < 1e-4,
            "goal_vel_near must match origin-frame relative velocity: got ({}, {}) expected ({}, {})",
            obs.ship_extras[20],
            obs.ship_extras[21],
            expected_local.x,
            expected_local.y
        );

        // Large relative speeds clamp cleanly to [-1, 1], and !has_nav_goal zeroes both slots.
        let mut clamped_obs = CreatureObservation::default();
        ep.state
            .ship_creature_observation_with_orders_into(
                0,
                &sensor,
                ShipOrders {
                    has_nav_goal: true,
                    nav_goal: Vec2::new(0.0, 120.0),
                    nav_goal_velocity: Vec2::new(50.0, -50.0),
                    ..Default::default()
                },
                ShipControls::default(),
                0.0,
                &mut clamped_obs,
            )
            .unwrap();
        assert!(
            clamped_obs.ship_extras[20].abs() <= 1.0
                && clamped_obs.ship_extras[21].abs() <= 1.0
                && (clamped_obs.ship_extras[20].abs() > 0.99
                    || clamped_obs.ship_extras[21].abs() > 0.99)
        );
        let mut combat_obs = CreatureObservation::default();
        ep.state
            .ship_creature_observation_with_orders_into(
                0,
                &sensor,
                ShipOrders {
                    has_nav_goal: false,
                    nav_goal_velocity: goal_vel,
                    weapons_free: true,
                    ..Default::default()
                },
                ShipControls::default(),
                0.0,
                &mut combat_obs,
            )
            .unwrap();
        assert_eq!(combat_obs.ship_extras[20], 0.0);
        assert_eq!(combat_obs.ship_extras[21], 0.0);
    }
}
