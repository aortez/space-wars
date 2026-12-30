//! Five-tier mirrored Spacewars Ship curriculum (`T0`–`T4`), scripted
//! `ship_controls_v1` feasibility reference, dual-seat neural self-play support,
//! and live Spacewars `RenderFrame` overlay for training and Brain Inspector.
use super::*;
use engine_common::{
    ClockDuckOutcome, RenderCircle, RenderColor, RenderFrame, RenderLine, RenderPoint,
    RenderPrimitive, SpacewarsShipCoursePattern, Stroke,
    brain_controls::{BodyProfile, ShipControls},
};
use engine_rapier::world::polar::{PolarSensor, policy::CreatureObservation};
use flight::FlightControlMode;
use flight_environment::{FLIGHT_BODY_LENGTH, FLIGHT_DT};
use pilot::MaterialFlightStart;
use serde::{Deserialize, Serialize};
use ship_episode::{
    DEFAULT_ARRIVAL_RADIUS, DEFAULT_ARRIVAL_SPEED, DEFAULT_ARRIVAL_SPIN, DEFAULT_DWELL_TICKS,
    DEFAULT_LANDING_SETTLE_TICKS, ShipFireTarget, ShipObservationContext, ShipOrders,
    encode_ship_controls,
};
use std::sync::Arc;

/// Episode budget per training visit (`20.0 s` at 60 Hz).
pub const VISIT_TICKS: u64 = 1200;

const HIT_RECENCY_DECAY: f32 = 0.96;
/// Smoothing factor for sustained in-zone stabilization shaping (`~10` ticks),
/// preventing 1-tick spin zero-crossings from farming stabilization credit.
const STABILIZE_EMA_ALPHA: f32 = 0.10;
const TERRAIN_ARRIVAL_RADIUS: f32 = 4.5;
const TERRAIN_ARRIVAL_SPEED: f32 = 1.8;
const TERRAIN_ARRIVAL_SPIN: f32 = 0.40;
const LANDING_PAD_RADIUS: f32 = 16.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShipCase {
    pub seed: u64,
    pub pattern: SpacewarsShipCoursePattern,
    pub entrance_right: bool,
    pub width: u16,
    pub height: u16,
}

impl ShipCase {
    pub fn seeded(seed: u64, pattern: SpacewarsShipCoursePattern, entrance_right: bool) -> Self {
        Self {
            seed,
            pattern,
            entrance_right,
            width: 800,
            height: 480,
        }
    }

    pub fn aspect_ratio(self) -> f32 {
        if self.height == 0 {
            800.0 / 480.0
        } else {
            f32::from(self.width) / f32::from(self.height)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShipDriver {
    External,
    Scripted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShipOpponentDriver {
    /// Scripted patrol target (T3) or combat fighter (T4).
    Scripted,
    /// Driven externally (neural peer or Hall-of-Fame champion in T4 self-play).
    External,
}

/// Shared progress record matching `DuckProgress` / `SpacelingProgress` fields.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ShipProgress {
    pub tick: u64,
    pub crossings: u32,
    pub crossing_milli: u32,
    pub cleared: u32,
    pub crossing_cleared: u32,
    pub gap_reached: bool,
    pub landings: u32,
    pub outcome: Option<ClockDuckOutcome>,
}

/// Per-tick kinematics and posture snapshot for Brain Inspector & replay overlays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShipTickSample {
    pub position: Vec2,
    pub velocity: Vec2,
    pub goal: Vec2,
    pub radius: f32,
    pub grounded: bool,
    pub wings_swept: bool,
    pub weapons_free: bool,
    pub want_land: bool,
}

#[derive(Debug, Clone, Copy)]
struct SplitMix64(u64);

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn unit(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }
}

/// Waypoint tracked either in world space (moving at constant velocity) or
/// pinned to a rotating planet surface frame.
#[derive(Debug, Clone, Copy)]
enum NavGoalTrack {
    None,
    World {
        start: Vec2,
        velocity: Vec2,
    },
    PlanetFrame {
        planet: usize,
        /// Offset from planet center in planet-local coordinates at `angle = 0`.
        local_offset: Vec2,
    },
}

impl NavGoalTrack {
    fn sample(self, state: &SurfaceSortieState, elapsed_secs: f32) -> Option<(Vec2, Vec2)> {
        match self {
            Self::None => None,
            Self::World { start, velocity } => Some((start + velocity * elapsed_secs, velocity)),
            Self::PlanetFrame {
                planet,
                local_offset,
            } => {
                let frame = motion::SurfaceFrame::read(&state.world.physics, planet);
                let pos = frame.position + local_offset.rotate_radians(frame.angle);
                let vel = motion::point_velocity(frame, pos);
                Some((pos, vel))
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TargetBehavior {
    None,
    /// T3 target: hovers/weaves around a planet-frame anchor without firing.
    PatrolUnarmed {
        weave: bool,
    },
    /// T4 fighter: pursues, avoids terrain, and fires rockets + laser.
    Fighter,
}

struct SeatState {
    previous_controls: ShipControls,
    initial_health: f32,
    last_health: f32,
    took_hit_recently: f32,
}

/// Full T0–T4 Spacewars Ship training episode with mirrored layouts, scripted
/// reference controller, neural self-play support, and live Spacewars rendering.
pub struct ShipTrainingEpisode {
    case: ShipCase,
    driver: ShipDriver,
    opponent_driver: ShipOpponentDriver,
    target_behavior: TargetBehavior,
    state: SurfaceSortieState,
    goal_track: NavGoalTrack,
    target_anchor: NavGoalTrack,
    orders: ShipOrders,
    fail_on_damage: bool,
    seats: Vec<SeatState>,
    tick: u64,
    settle_ticks: u32,
    best_settle_ticks: u32,
    initial_goal_distance: f32,
    best_goal_distance: f32,
    final_goal_distance: f32,
    stabilize_ema: f32,
    best_stabilize_ema: f32,
    unauthorized_shots: u64,
    unauthorized_laser_ticks: u32,
    combat_ticks: u32,
    combat_aim_sum: f32,
    combat_range_sum: f32,
    best_progress_milli: u32,
    outcome: Option<ClockDuckOutcome>,
    /// Cached smoothed camera center so replays never jitter frame-to-frame.
    camera_center: Vec2,
    camera_height: f32,
}

impl ShipTrainingEpisode {
    pub fn new(case: ShipCase, driver: ShipDriver) -> Result<Self, &'static str> {
        Self::new_with_opponent(case, driver, ShipOpponentDriver::Scripted)
    }

    pub fn new_with_opponent(
        case: ShipCase,
        driver: ShipDriver,
        opponent_driver: ShipOpponentDriver,
    ) -> Result<Self, &'static str> {
        let mut rng = SplitMix64::new(case.seed);
        let mirror = if case.entrance_right {
            -1.0_f32
        } else {
            1.0_f32
        };

        let mut grounded_pad_start: Option<(f32, f32, f32)> = None;
        let (mut state, fail_on_damage, want_land, weapons_free, target_behavior, goal_spec) =
            match case.pattern {
                SpacewarsShipCoursePattern::ShipFlight => {
                    let start = MaterialFlightStart {
                        bearing: mirror * rng.range(-0.45, 0.45),
                        altitude: rng.range(65.0, 115.0),
                        radial_speed: rng.range(-4.5, 4.5),
                        lateral_speed: mirror * rng.range(-5.5, 5.5),
                        heading_offset: mirror * rng.range(-1.4, 1.4),
                    };
                    let mut s = SurfaceSortieScenario::init_open_space_flight(
                        case.seed,
                        1,
                        &[(PlayerId::PLAYER_1, start)],
                    );
                    s.enable_pilot_combat();
                    let dist = rng.range(42.0, 115.0);
                    let local_angle = mirror * rng.range(-1.15, 1.15);
                    let moving = case.seed & 1 == 1;
                    let speed = if moving { rng.range(1.2, 3.6) } else { 0.0 };
                    let vel_angle = mirror * rng.range(-1.2, 1.2);
                    (
                        s,
                        true,
                        false,
                        false,
                        TargetBehavior::None,
                        GoalSpec::OpenOffset {
                            bearing: start.bearing,
                            dist,
                            local_angle,
                            speed,
                            vel_angle,
                        },
                    )
                }
                SpacewarsShipCoursePattern::ShipTerrain => {
                    let start = MaterialFlightStart {
                        bearing: mirror * rng.range(-0.45, -0.18),
                        altitude: rng.range(52.0, 88.0),
                        radial_speed: rng.range(-2.5, 2.5),
                        lateral_speed: mirror * rng.range(-3.0, 3.0),
                        heading_offset: mirror * rng.range(-0.65, 0.65),
                    };
                    let mut s = SurfaceSortieScenario::init_material_flight(
                        case.seed,
                        1,
                        &[(PlayerId::PLAYER_1, start)],
                    );
                    s.enable_pilot_combat();
                    s.world.planets[0].wrapper_omega = mirror * rng.range(0.014, 0.032);
                    let arc = mirror * rng.range(0.55, 1.15);
                    let goal_alt = rng.range(38.0, 84.0);
                    (
                        s,
                        true,
                        false,
                        false,
                        TargetBehavior::None,
                        GoalSpec::PlanetArc {
                            bearing: start.bearing + arc,
                            altitude: goal_alt,
                        },
                    )
                }
                SpacewarsShipCoursePattern::ShipLanding => {
                    let is_touchdown = case.seed.is_multiple_of(2);
                    if is_touchdown {
                        let pad_hint = mirror * rng.range(0.08, 0.42);
                        let start_offset = -mirror * rng.range(0.14, 0.30);
                        let start = MaterialFlightStart {
                            bearing: pad_hint + start_offset,
                            altitude: rng.range(42.0, 64.0),
                            radial_speed: rng.range(-2.0, 1.5),
                            lateral_speed: mirror * rng.range(-2.5, 2.5),
                            heading_offset: mirror * rng.range(-0.35, 0.35),
                        };
                        let mut s = SurfaceSortieScenario::init_material_flight(
                            case.seed,
                            1,
                            &[(PlayerId::PLAYER_1, start)],
                        );
                        s.enable_pilot_combat();
                        s.world.planets[0].wrapper_omega = mirror * rng.range(0.008, 0.020);
                        (
                            s,
                            true,
                            true,
                            false,
                            TargetBehavior::None,
                            GoalSpec::SurfacePad {
                                bearing_hint: pad_hint,
                            },
                        )
                    } else if (case.seed >> 1).is_multiple_of(2) {
                        // Grounded pad takeoff under full surface gravity to an ascent waypoint.
                        let pad_hint = mirror * rng.range(-0.35, 0.35);
                        let start = MaterialFlightStart {
                            bearing: pad_hint,
                            altitude: 50.0,
                            radial_speed: 0.0,
                            lateral_speed: 0.0,
                            heading_offset: 0.0,
                        };
                        let mut s = SurfaceSortieScenario::init_material_flight(
                            case.seed,
                            1,
                            &[(PlayerId::PLAYER_1, start)],
                        );
                        s.enable_pilot_combat();
                        s.world.planets[0].wrapper_omega = mirror * rng.range(0.010, 0.024);
                        let goal_offset = mirror * rng.range(-0.18, 0.28);
                        let goal_alt = rng.range(80.0, 102.0);
                        grounded_pad_start = Some((pad_hint, goal_offset, goal_alt));
                        (
                            s,
                            true,
                            false,
                            false,
                            TargetBehavior::None,
                            GoalSpec::PlanetArc {
                                bearing: pad_hint + goal_offset,
                                altitude: goal_alt,
                            },
                        )
                    } else {
                        // Low-altitude tilted lift-off recovery to an ascent waypoint.
                        let start = MaterialFlightStart {
                            bearing: mirror * rng.range(-0.35, 0.35),
                            altitude: rng.range(20.0, 30.0),
                            radial_speed: rng.range(-4.0, -1.5),
                            lateral_speed: mirror * rng.range(1.5, 4.5),
                            heading_offset: mirror * rng.range(0.42, 0.95),
                        };
                        let mut s = SurfaceSortieScenario::init_material_flight(
                            case.seed,
                            1,
                            &[(PlayerId::PLAYER_1, start)],
                        );
                        s.enable_pilot_combat();
                        s.world.planets[0].wrapper_omega = mirror * rng.range(0.010, 0.024);
                        let goal_bearing = start.bearing + mirror * rng.range(0.06, 0.28);
                        let goal_alt = rng.range(80.0, 102.0);
                        (
                            s,
                            true,
                            false,
                            false,
                            TargetBehavior::None,
                            GoalSpec::PlanetArc {
                                bearing: goal_bearing,
                                altitude: goal_alt,
                            },
                        )
                    }
                }
                SpacewarsShipCoursePattern::ShipGunnery => {
                    let start = MaterialFlightStart {
                        bearing: mirror * rng.range(-0.36, -0.14),
                        altitude: rng.range(60.0, 92.0),
                        radial_speed: rng.range(-2.0, 2.0),
                        lateral_speed: mirror * rng.range(-2.5, 2.5),
                        heading_offset: mirror * rng.range(-0.45, 0.45),
                    };
                    let opp = MaterialFlightStart {
                        bearing: start.bearing + mirror * rng.range(0.50, 0.85),
                        altitude: rng.range(60.0, 92.0),
                        radial_speed: 0.0,
                        lateral_speed: 0.0,
                        heading_offset: 0.0,
                    };
                    let mut s = SurfaceSortieScenario::init_material_combat_flight(
                        case.seed,
                        &[(PlayerId::PLAYER_1, start), (PlayerId::PLAYER_2, opp)],
                    );
                    s.world.planets[0].wrapper_omega = mirror * rng.range(0.010, 0.022);
                    let weave = case.seed & 1 == 1;
                    (
                        s,
                        false,
                        false,
                        true,
                        TargetBehavior::PatrolUnarmed { weave },
                        GoalSpec::CombatOnly,
                    )
                }
                SpacewarsShipCoursePattern::ShipDogfight => {
                    let half_sep = rng.range(0.36, 0.56);
                    let alt = rng.range(65.0, 96.0);
                    let start = MaterialFlightStart {
                        bearing: -mirror * half_sep,
                        altitude: alt,
                        radial_speed: 0.0,
                        lateral_speed: 0.0,
                        heading_offset: mirror * rng.range(-0.35, 0.35),
                    };
                    let opp = MaterialFlightStart {
                        bearing: mirror * half_sep,
                        altitude: alt,
                        radial_speed: 0.0,
                        lateral_speed: 0.0,
                        heading_offset: -mirror * rng.range(-0.35, 0.35),
                    };
                    let mut s = SurfaceSortieScenario::init_material_combat_flight(
                        case.seed,
                        &[(PlayerId::PLAYER_1, start), (PlayerId::PLAYER_2, opp)],
                    );
                    s.world.planets[0].wrapper_omega = mirror * rng.range(0.012, 0.025);
                    (
                        s,
                        false,
                        false,
                        true,
                        TargetBehavior::Fighter,
                        GoalSpec::CombatOnly,
                    )
                }
            };

        let seat_count = state.player_count();
        for seat in 0..seat_count {
            state.set_flight_control_mode(seat, FlightControlMode::Learned);
            state.pilots[seat].recovery = None;
        }
        state.claims.clear();
        state.outposts.clear();

        // One real neutral physics tick arms ordinary controls and refreshes BVH queries.
        SurfaceSortieScenario::step(&mut state, &[], FLIGHT_DT);

        let mut goal_spec = goal_spec;
        if let Some((pad_hint, goal_offset, goal_alt)) = grounded_pad_start {
            let frame = motion::SurfaceFrame::read(&state.world.physics, 0);
            let (pad_bearing, position, normal) = find_grounded_site(&state, 0, pad_hint, mirror);
            let velocity = motion::point_velocity(frame, position);
            let angle = rotation_for_direction(normal);
            let ship = &mut state.world.ships[0];
            ship.position = position - SHIP_PIVOT;
            ship.velocity = velocity;
            ship.rotation_radians = angle;
            ship.direction = normal;
            let body = state.world.physics.ship_body(0);
            let _ = state
                .world
                .physics
                .world
                .set_pose(body, position, angle, true);
            let _ = state.world.physics.world.set_velocity(
                body,
                velocity,
                frame.angular_velocity,
                true,
            );
            // Settle cleanly onto both rear feet before episode tick 0.
            for _ in 0..30 {
                SurfaceSortieScenario::step(&mut state, &[], FLIGHT_DT);
                if state
                    .free_flight_observation(0)
                    .is_some_and(|f| f.landing.phase == LandingPhase::Landed)
                {
                    break;
                }
            }
            if !state
                .free_flight_observation(0)
                .is_some_and(|f| f.landing.phase == LandingPhase::Landed)
            {
                return Err("grounded takeoff ship failed to settle onto landing pad");
            }
            goal_spec = GoalSpec::PlanetArc {
                bearing: pad_bearing + goal_offset,
                altitude: goal_alt,
            };
        }

        let primary_flight = state
            .free_flight_observation(0)
            .ok_or("missing primary ship after setup")?;
        let planet_frame = motion::SurfaceFrame::read(&state.world.physics, 0);

        let goal_track = match goal_spec {
            GoalSpec::CombatOnly => NavGoalTrack::None,
            GoalSpec::OpenOffset {
                bearing,
                dist,
                local_angle,
                speed,
                vel_angle,
            } => {
                let up = Vec2::Y.rotate_radians(bearing);
                let dir = up.rotate_radians(local_angle);
                let start_pos = primary_flight.ship.position + dir * dist;
                let vel = up.rotate_radians(vel_angle) * speed;
                NavGoalTrack::World {
                    start: start_pos,
                    velocity: vel,
                }
            }
            GoalSpec::PlanetArc { bearing, altitude } => {
                let world_pos = planet_frame.position
                    + Vec2::Y.rotate_radians(bearing) * (SURFACE_RADIUS + altitude);
                let local_offset =
                    (world_pos - planet_frame.position).rotate_radians(-planet_frame.angle);
                NavGoalTrack::PlanetFrame {
                    planet: 0,
                    local_offset,
                }
            }
            GoalSpec::SurfacePad { bearing_hint } => {
                let pad_world = find_landable_pad(&state, 0, bearing_hint, mirror);
                let local_offset =
                    (pad_world - planet_frame.position).rotate_radians(-planet_frame.angle);
                NavGoalTrack::PlanetFrame {
                    planet: 0,
                    local_offset,
                }
            }
        };

        let target_anchor = if seat_count > 1 {
            if let Some(opp_flight) = state.free_flight_observation(1) {
                let local_offset = (opp_flight.ship.position - planet_frame.position)
                    .rotate_radians(-planet_frame.angle);
                NavGoalTrack::PlanetFrame {
                    planet: 0,
                    local_offset,
                }
            } else {
                NavGoalTrack::None
            }
        } else {
            NavGoalTrack::None
        };

        let mut seats = Vec::with_capacity(seat_count);
        for seat in 0..seat_count {
            let health = state
                .free_flight_observation(seat)
                .map_or(100.0, |f| f.health);
            seats.push(SeatState {
                previous_controls: ShipControls::default(),
                initial_health: health,
                last_health: health,
                took_hit_recently: 0.0,
            });
        }

        let (has_nav_goal, nav_goal, nav_goal_velocity) = match goal_track.sample(&state, 0.0) {
            Some((pos, vel)) => (true, pos, vel),
            None => (false, Vec2::ZERO, Vec2::ZERO),
        };
        let orders = ShipOrders {
            has_nav_goal,
            nav_goal,
            nav_goal_velocity,
            want_land,
            weapons_free,
            fire_target: None,
        };
        let initial_dist = if has_nav_goal {
            primary_flight.ship.position.distance_to(nav_goal)
        } else if seat_count > 1 {
            state.free_flight_observation(1).map_or(100.0, |opp| {
                primary_flight.ship.position.distance_to(opp.ship.position)
            })
        } else {
            0.0
        };
        let focus = if has_nav_goal {
            (primary_flight.ship.position + nav_goal) * 0.5
        } else if let Some(opp) = state.free_flight_observation(1) {
            (primary_flight.ship.position + opp.ship.position) * 0.5
        } else {
            primary_flight.ship.position
        };

        let mut ep = Self {
            case,
            driver,
            opponent_driver,
            target_behavior,
            state,
            goal_track,
            target_anchor,
            orders,
            fail_on_damage,
            seats,
            tick: 0,
            settle_ticks: 0,
            best_settle_ticks: 0,
            initial_goal_distance: initial_dist.max(1.0),
            best_goal_distance: initial_dist,
            final_goal_distance: initial_dist,
            stabilize_ema: 0.0,
            best_stabilize_ema: 0.0,
            unauthorized_shots: 0,
            unauthorized_laser_ticks: 0,
            combat_ticks: 0,
            combat_aim_sum: 0.0,
            combat_range_sum: 0.0,
            best_progress_milli: 0,
            outcome: None,
            camera_center: focus,
            camera_height: 185.0,
        };
        ep.refresh_orders();
        Ok(ep)
    }

    pub const fn case(&self) -> ShipCase {
        self.case
    }

    pub const fn body_profile(&self) -> BodyProfile<'static> {
        BodyProfile::ship()
    }

    pub fn controls_active(&self) -> bool {
        self.outcome.is_none()
            && self
                .state
                .free_flight_observation(0)
                .is_some_and(|f| f.alive && f.controls_armed && f.form == ShipForm::Ship)
    }

    pub fn shared_sensor(&self) -> Result<Arc<PolarSensor>, &'static str> {
        PolarSensor::shared_for_body_length(FLIGHT_BODY_LENGTH)
    }

    pub fn observation_into(
        &self,
        sensor: &PolarSensor,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        self.observe_seat_into(0, sensor, out)
    }

    pub fn enemy_observation_into(
        &self,
        sensor: &PolarSensor,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        if self.seats.len() < 2 {
            return Err("ship episode has no opponent seat");
        }
        self.observe_seat_into(1, sensor, out)
    }

    fn observe_seat_into(
        &self,
        seat: usize,
        sensor: &PolarSensor,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let tracker = self.seats.get(seat).ok_or("invalid ship seat")?;
        let remaining_ticks = VISIT_TICKS.saturating_sub(self.tick);
        let orders = if seat == 0 {
            self.orders
        } else {
            self.opponent_orders()
        };
        let settle_target = if orders.want_land {
            DEFAULT_LANDING_SETTLE_TICKS
        } else {
            DEFAULT_DWELL_TICKS
        };
        let settle_progress = if seat == 0 {
            (self.settle_ticks as f32 / settle_target as f32).clamp(0.0, 1.0)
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

    fn opponent_orders(&self) -> ShipOrders {
        let weapons_free = self.target_behavior == TargetBehavior::Fighter;
        let fire_target = if weapons_free {
            self.state
                .free_flight_observation(0)
                .filter(|p| p.alive && p.form == ShipForm::Ship)
                .map(|p| {
                    let max = self.state.world.ships[p.vehicle.0].life_max.max(1.0);
                    ShipFireTarget {
                        position: p.ship.position,
                        velocity: p.ship.velocity,
                        health_fraction: (p.health / max).clamp(0.0, 1.0),
                    }
                })
        } else {
            None
        };
        ShipOrders {
            has_nav_goal: false,
            nav_goal: Vec2::ZERO,
            nav_goal_velocity: Vec2::ZERO,
            want_land: false,
            weapons_free,
            fire_target,
        }
    }

    pub fn step(&mut self, controls: ShipControls) -> ShipProgress {
        let primary = match self.driver {
            ShipDriver::External => controls,
            ShipDriver::Scripted => self.scripted_controls(0),
        };
        let opponent = if self.seats.len() > 1 {
            Some(self.scripted_opponent_controls())
        } else {
            None
        };
        self.step_internal(primary, opponent)
    }

    pub fn step_pair(&mut self, primary: ShipControls, opponent: ShipControls) -> ShipProgress {
        let own = match self.driver {
            ShipDriver::External => primary,
            ShipDriver::Scripted => self.scripted_controls(0),
        };
        let opp = match self.opponent_driver {
            ShipOpponentDriver::External => Some(opponent),
            ShipOpponentDriver::Scripted => Some(self.scripted_opponent_controls()),
        };
        self.step_internal(own, opp)
    }

    fn step_internal(
        &mut self,
        primary: ShipControls,
        opponent: Option<ShipControls>,
    ) -> ShipProgress {
        if self.outcome.is_some() {
            return self.progress();
        }
        let prev_shells = self.state.combat_telemetry(0).shells_fired;
        let mut actions = Vec::with_capacity(8);
        actions.extend(encode_ship_controls(PlayerId::PLAYER_1, primary));
        self.seats[0].previous_controls = primary;
        if !self.orders.weapons_free && primary.laser {
            self.unauthorized_laser_ticks += 1;
        }
        if self.seats.len() > 1 {
            let opp = opponent.unwrap_or_default();
            actions.extend(encode_ship_controls(PlayerId::PLAYER_2, opp));
            self.seats[1].previous_controls = opp;
        }

        SurfaceSortieScenario::step(&mut self.state, &actions, FLIGHT_DT);
        self.tick += 1;

        let new_shells = self.state.combat_telemetry(0).shells_fired;
        if !self.orders.weapons_free && new_shells > prev_shells {
            self.unauthorized_shots += new_shells - prev_shells;
        }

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

        self.refresh_orders();
        self.update_outcome_and_progress();
        self.update_camera();
        self.progress()
    }

    fn refresh_orders(&mut self) {
        let elapsed = self.tick as f32 * FLIGHT_DT.as_secs_f32();
        if let Some((pos, vel)) = self.goal_track.sample(&self.state, elapsed) {
            self.orders.has_nav_goal = true;
            self.orders.nav_goal = pos;
            self.orders.nav_goal_velocity = vel;
        }
        if self.orders.weapons_free && self.seats.len() > 1 {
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
        } else {
            self.orders.fire_target = None;
        }
    }

    fn disciplined(&self) -> bool {
        self.unauthorized_shots == 0 && self.unauthorized_laser_ticks == 0
    }

    fn update_outcome_and_progress(&mut self) {
        let Some(flight) = self.state.free_flight_observation(0) else {
            self.outcome = Some(ClockDuckOutcome::Fell);
            return;
        };
        if !flight.alive || flight.form != ShipForm::Ship {
            self.outcome = Some(ClockDuckOutcome::Fell);
            return;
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
            self.outcome = Some(ClockDuckOutcome::Fell);
            return;
        }
        let damage_taken = (self.seats[0].initial_health - self.seats[0].last_health).max(0.0);
        if self.fail_on_damage && damage_taken > 1e-3 {
            self.outcome = Some(ClockDuckOutcome::Fell);
            return;
        }

        if self.orders.has_nav_goal {
            let dist = com.distance_to(self.orders.nav_goal);
            let rel_speed = (flight.ship.velocity - self.orders.nav_goal_velocity).length();
            self.final_goal_distance = dist;
            self.best_goal_distance = self.best_goal_distance.min(dist);

            let (arr_r, arr_v, arr_s) =
                if self.case.pattern == SpacewarsShipCoursePattern::ShipFlight {
                    (
                        DEFAULT_ARRIVAL_RADIUS,
                        DEFAULT_ARRIVAL_SPEED,
                        DEFAULT_ARRIVAL_SPIN,
                    )
                } else {
                    (
                        TERRAIN_ARRIVAL_RADIUS,
                        TERRAIN_ARRIVAL_SPEED,
                        TERRAIN_ARRIVAL_SPIN,
                    )
                };

            if self.orders.want_land {
                if flight.landing.phase == LandingPhase::Landed && dist <= LANDING_PAD_RADIUS {
                    self.settle_ticks += 1;
                    self.best_settle_ticks = self.best_settle_ticks.max(self.settle_ticks);
                } else {
                    self.settle_ticks = 0;
                }
                if self.settle_ticks >= DEFAULT_LANDING_SETTLE_TICKS && self.disciplined() {
                    self.best_progress_milli = 1000;
                    self.outcome = Some(ClockDuckOutcome::Exited);
                    return;
                }
            } else {
                if dist <= arr_r && rel_speed <= arr_v && flight.ship.spin.abs() <= arr_s {
                    self.settle_ticks += 1;
                    self.best_settle_ticks = self.best_settle_ticks.max(self.settle_ticks);
                } else {
                    self.settle_ticks = 0;
                }
                if self.settle_ticks >= DEFAULT_DWELL_TICKS && self.disciplined() {
                    self.best_progress_milli = 1000;
                    self.outcome = Some(ClockDuckOutcome::Exited);
                    return;
                }
            }

            let inst_stabilize = if self.orders.want_land {
                let zone_r = LANDING_PAD_RADIUS + 12.0;
                if dist <= zone_r {
                    let prox = (1.0 - (dist - LANDING_PAD_RADIUS).max(0.0) / 12.0).clamp(0.0, 1.0);
                    let speed_match = (1.0 - (rel_speed - 1.2).max(0.0) / 10.0).clamp(0.0, 1.0);
                    let spin_match = (1.0
                        - (flight.landing.relative_spin.abs() - 0.15).max(0.0) / 0.85)
                        .clamp(0.0, 1.0);
                    let upright_match = (1.0
                        - (flight.landing.angle_degrees - 5.0).max(0.0) / 25.0)
                        .clamp(0.0, 1.0);
                    let wings_open = 1.0 - flight.flight.sweep.clamp(0.0, 1.0);
                    let attitude = upright_match * spin_match * speed_match;
                    let on_pad = f32::from(dist <= LANDING_PAD_RADIUS);
                    let one_foot = f32::from(flight.landing.supported_feet >= 1) * on_pad;
                    let two_feet = f32::from(flight.landing.supported_feet >= 2) * on_pad;
                    prox * (0.15 * speed_match
                        + 0.15 * upright_match * spin_match
                        + 0.10 * attitude * wings_open
                        + 0.20 * one_foot * upright_match * spin_match * wings_open
                        + 0.40 * two_feet * attitude * wings_open)
                } else {
                    0.0
                }
            } else {
                nav_stabilize_score(
                    self.case.pattern,
                    dist,
                    arr_r,
                    rel_speed,
                    arr_v,
                    flight.ship.spin.abs(),
                    arr_s,
                )
            };
            self.stabilize_ema += STABILIZE_EMA_ALPHA * (inst_stabilize - self.stabilize_ema);

            if self.disciplined() {
                self.best_stabilize_ema = self.best_stabilize_ema.max(self.stabilize_ema);
                let arr_r_eff = if self.orders.want_land {
                    LANDING_PAD_RADIUS
                } else {
                    arr_r
                };
                let approach = (1.0
                    - (self.best_goal_distance - arr_r_eff).max(0.0)
                        / (self.initial_goal_distance - arr_r_eff).max(1.0))
                .clamp(0.0, 1.0);
                let settle_target = if self.orders.want_land {
                    DEFAULT_LANDING_SETTLE_TICKS
                } else {
                    DEFAULT_DWELL_TICKS
                };
                let settle_frac =
                    (self.best_settle_ticks as f32 / settle_target as f32).clamp(0.0, 1.0);
                let milli =
                    ((approach * 0.55 + self.best_stabilize_ema * 0.25 + settle_frac * 0.20)
                        * 1000.0)
                        .round() as u32;
                self.best_progress_milli = self.best_progress_milli.max(milli.min(999));
            }
        } else if self.orders.weapons_free && self.seats.len() > 1 {
            let enemy = self.state.free_flight_observation(1);
            let enemy_alive = enemy
                .as_ref()
                .is_some_and(|e| e.alive && e.form == ShipForm::Ship);
            if !enemy_alive {
                self.best_progress_milli = 1000;
                self.outcome = Some(ClockDuckOutcome::Exited);
                return;
            }
            if let Some(opp) = enemy {
                const COMBAT_SHAPING_MIN_TICKS: u32 = 120;
                let dist = com.distance_to(opp.ship.position);
                self.final_goal_distance = dist;
                self.best_goal_distance = self.best_goal_distance.min(dist);
                let damage_frac = ((self.seats[1].initial_health - self.seats[1].last_health)
                    / self.seats[1].initial_health.max(1.0))
                .clamp(0.0, 1.0);
                // Sustained aim-in-cone and range alignment before hits/damage dominate;
                // averaging over combat ticks prevents blind spinning from farming max aim.
                let nose = Vec2::Y.rotate_radians(flight.ship.angle);
                let to_opp = (opp.ship.position - com).normalized();
                let aim_cone = ((nose.dot(to_opp) - 0.5) * 2.0).clamp(0.0, 1.0);
                let range_score = (1.0 - (dist - 55.0).abs() / 160.0).clamp(0.0, 1.0);
                self.combat_ticks = self.combat_ticks.saturating_add(1);
                self.combat_aim_sum += aim_cone;
                self.combat_range_sum += range_score;
                let denom = self.combat_ticks.max(COMBAT_SHAPING_MIN_TICKS) as f32;
                let mean_aim = self.combat_aim_sum / denom;
                let mean_range = self.combat_range_sum / denom;
                let pre_hit = (mean_aim * 0.14 + mean_range * 0.06).clamp(0.0, 0.20);
                let milli = ((damage_frac * 0.80 + pre_hit) * 1000.0).round() as u32;
                self.best_progress_milli = milli.min(999);
            }
        }

        if self.tick >= VISIT_TICKS {
            self.outcome = Some(ClockDuckOutcome::TimedOut);
        }
    }

    pub fn progress(&self) -> ShipProgress {
        if self.orders.has_nav_goal {
            let disciplined = self.disciplined();
            let arr_r_eff = if self.orders.want_land {
                LANDING_PAD_RADIUS
            } else if self.case.pattern == SpacewarsShipCoursePattern::ShipFlight {
                DEFAULT_ARRIVAL_RADIUS
            } else {
                TERRAIN_ARRIVAL_RADIUS
            };
            let approach = (1.0
                - (self.best_goal_distance - arr_r_eff).max(0.0)
                    / (self.initial_goal_distance - arr_r_eff).max(1.0))
            .clamp(0.0, 1.0);
            let near_radius = if self.orders.want_land {
                LANDING_PAD_RADIUS
            } else {
                12.0
            };
            let inner_radius = if self.orders.want_land {
                LANDING_PAD_RADIUS
            } else {
                TERRAIN_ARRIVAL_RADIUS
            };
            let mut milestones = 0u32;
            if disciplined {
                if approach >= 0.50 {
                    milestones += 1;
                }
                if self.best_goal_distance <= near_radius {
                    milestones += 1;
                }
                if self.best_settle_ticks > 0 {
                    milestones += 1;
                }
            }
            let cleared = u32::from(disciplined && self.best_goal_distance <= inner_radius);
            let landings = u32::from(
                disciplined
                    && self.orders.want_land
                    && self.best_settle_ticks >= DEFAULT_LANDING_SETTLE_TICKS,
            );
            ShipProgress {
                tick: self.tick,
                crossings: milestones,
                crossing_milli: if disciplined {
                    self.best_progress_milli
                } else {
                    0
                },
                cleared,
                crossing_cleared: u32::from(disciplined && self.best_settle_ticks > 0),
                gap_reached: disciplined && self.best_goal_distance <= near_radius,
                landings,
                outcome: self.outcome,
            }
        } else {
            // Combat tiers (T3 armed intercept / T4 dogfight).
            let telemetry = self.state.combat_telemetry(0);
            let damage_frac = if self.seats.len() > 1 {
                ((self.seats[1].initial_health - self.seats[1].last_health)
                    / self.seats[1].initial_health.max(1.0))
                .clamp(0.0, 1.0)
            } else {
                0.0
            };
            let damage_quarters = (damage_frac * 4.0).floor() as u32;
            let hits =
                (telemetry.cannon_hits + telemetry.laser_hit_ticks / 8).min(u32::MAX as u64) as u32;
            ShipProgress {
                tick: self.tick,
                crossings: damage_quarters.min(4),
                crossing_milli: self.best_progress_milli,
                cleared: hits,
                crossing_cleared: u32::from(hits > 0),
                gap_reached: hits > 0,
                landings: 0,
                outcome: self.outcome,
            }
        }
    }

    pub fn tick_sample(&self) -> Option<ShipTickSample> {
        let flight = self.state.free_flight_observation(0)?;
        let goal = if self.orders.has_nav_goal {
            self.orders.nav_goal
        } else if let Some(target) = self.orders.fire_target {
            target.position
        } else {
            flight.ship.position
        };
        Some(ShipTickSample {
            position: flight.ship.position,
            velocity: flight.ship.velocity,
            goal,
            radius: 4.0,
            grounded: flight.landing.supported_feet > 0
                || flight.landing.phase == LandingPhase::Landed,
            wings_swept: flight.flight.sweep > 0.5,
            weapons_free: self.orders.weapons_free,
            want_land: self.orders.want_land,
        })
    }

    fn update_camera(&mut self) {
        let Some(flight) = self.state.free_flight_observation(0) else {
            return;
        };
        let ship_pos = flight.ship.position;
        let focus_other = if self.orders.has_nav_goal {
            self.orders.nav_goal
        } else if let Some(target) = self.orders.fire_target {
            target.position
        } else {
            ship_pos
        };
        let desired_center = (ship_pos + focus_other) * 0.5;
        let span = ship_pos.distance_to(focus_other);
        let desired_height = (span * 1.45 + 75.0).clamp(155.0, 340.0);
        self.camera_center = self.camera_center + (desired_center - self.camera_center) * 0.12;
        self.camera_height += (desired_height - self.camera_height) * 0.08;
    }

    /// Renders the live Spacewars scene plus crisp goal/pad/target reticle
    /// overlays for training playback and `garden.local`.
    pub fn render_frame(&self) -> RenderFrame {
        let camera = Camera2::new(
            RenderPoint::new(self.camera_center.x, self.camera_center.y),
            self.camera_height,
        );
        let mut frame = super::render::frame_with_camera(&self.state, 0, camera, None);

        let ship_pos = self
            .state
            .free_flight_observation(0)
            .map(|f| f.ship.position);

        if self.orders.has_nav_goal {
            let g = self.orders.nav_goal;
            let gp = RenderPoint::new(g.x, g.y);
            if self.orders.want_land {
                let amber = RenderColor::rgba(1.0, 0.78, 0.20, 0.90);
                frame.push_primitive(
                    60,
                    RenderPrimitive::Circle(RenderCircle {
                        center: gp,
                        radius: LANDING_PAD_RADIUS,
                        fill: Some(engine_common::Fill::new(RenderColor::rgba(
                            1.0, 0.78, 0.20, 0.10,
                        ))),
                        stroke: Some(Stroke::new(amber, 1.4)),
                    }),
                );
                frame.push_primitive(
                    61,
                    RenderPrimitive::Circle(RenderCircle {
                        center: gp,
                        radius: 4.5,
                        fill: None,
                        stroke: Some(Stroke::new(amber, 1.8)),
                    }),
                );
            } else {
                let cyan = RenderColor::rgba(0.25, 0.92, 0.95, 0.92);
                frame.push_primitive(
                    60,
                    RenderPrimitive::Circle(RenderCircle {
                        center: gp,
                        radius: 12.0,
                        fill: None,
                        stroke: Some(Stroke::new(RenderColor::rgba(0.25, 0.92, 0.95, 0.32), 1.0)),
                    }),
                );
                frame.push_primitive(
                    61,
                    RenderPrimitive::Circle(RenderCircle {
                        center: gp,
                        radius: TERRAIN_ARRIVAL_RADIUS,
                        fill: Some(engine_common::Fill::new(RenderColor::rgba(
                            0.25, 0.92, 0.95, 0.16,
                        ))),
                        stroke: Some(Stroke::new(cyan, 1.6)),
                    }),
                );
            }
            if let Some(sp) = ship_pos {
                frame.push_primitive(
                    58,
                    RenderPrimitive::Line(RenderLine::new(
                        RenderPoint::new(sp.x, sp.y),
                        gp,
                        Stroke::new(RenderColor::rgba(0.55, 0.90, 1.0, 0.22), 1.0),
                    )),
                );
            }
        }

        if self.orders.weapons_free
            && let Some(target) = self.orders.fire_target
        {
            let tp = RenderPoint::new(target.position.x, target.position.y);
            let crimson = RenderColor::rgba(1.0, 0.30, 0.28, 0.90);
            frame.push_primitive(
                62,
                RenderPrimitive::Circle(RenderCircle {
                    center: tp,
                    radius: 9.0,
                    fill: None,
                    stroke: Some(Stroke::new(crimson, 1.6)),
                }),
            );
        }

        frame
    }

    /// Scripted reference baseline driving ONLY ordinary `ship_controls_v1`
    /// actuators (proving every tier T0–T4 is physically solvable).
    fn scripted_controls(&self, seat: usize) -> ShipControls {
        let Some(flight) = self.state.free_flight_observation(seat) else {
            return ShipControls::default();
        };
        if !flight.alive || flight.form != ShipForm::Ship {
            return ShipControls::default();
        }
        let orders = if seat == 0 {
            self.orders
        } else {
            self.opponent_orders()
        };
        let body = self.state.world.physics.ship_body(flight.vehicle.0);
        let com = self
            .state
            .world
            .physics
            .world
            .center_of_mass(body)
            .unwrap_or(flight.ship.position);
        let planet = motion::SurfaceFrame::read(&self.state.world.physics, 0);

        if orders.has_nav_goal {
            if orders.want_land {
                scripted_land_controller(
                    &flight,
                    com,
                    planet,
                    orders.nav_goal,
                    orders.nav_goal_velocity,
                )
            } else {
                let avoid_planet = self.case.pattern != SpacewarsShipCoursePattern::ShipFlight;
                scripted_nav_controller(
                    &flight,
                    com,
                    planet,
                    orders.nav_goal,
                    orders.nav_goal_velocity,
                    avoid_planet,
                )
            }
        } else if orders.weapons_free
            && let Some(target) = orders.fire_target
        {
            let armament = self.state.world.ships[flight.vehicle.0].weapon_supply();
            scripted_combat_controller(&flight, com, planet, target, armament, true)
        } else {
            ShipControls::default()
        }
    }

    fn scripted_opponent_controls(&self) -> ShipControls {
        let Some(flight) = self.state.free_flight_observation(1) else {
            return ShipControls::default();
        };
        if !flight.alive || flight.form != ShipForm::Ship {
            return ShipControls::default();
        }
        let body = self.state.world.physics.ship_body(flight.vehicle.0);
        let com = self
            .state
            .world
            .physics
            .world
            .center_of_mass(body)
            .unwrap_or(flight.ship.position);
        let planet = motion::SurfaceFrame::read(&self.state.world.physics, 0);

        match self.target_behavior {
            TargetBehavior::None => ShipControls::default(),
            TargetBehavior::PatrolUnarmed { weave } => {
                let elapsed = self.tick as f32 * FLIGHT_DT.as_secs_f32();
                let Some((mut anchor, anchor_vel)) =
                    self.target_anchor.sample(&self.state, elapsed)
                else {
                    return ShipControls::default();
                };
                if weave {
                    let up = (anchor - planet.position).normalized();
                    let tang = Vec2::new(-up.y, up.x);
                    anchor += tang * (libm::sinf(elapsed * 0.9) * 18.0)
                        + up * (libm::cosf(elapsed * 1.3) * 8.0);
                }
                scripted_nav_controller(&flight, com, planet, anchor, anchor_vel, true)
            }
            TargetBehavior::Fighter => {
                let Some(primary) = self.state.free_flight_observation(0) else {
                    return ShipControls::default();
                };
                if !primary.alive || primary.form != ShipForm::Ship {
                    return ShipControls::default();
                }
                let max = self.state.world.ships[primary.vehicle.0].life_max.max(1.0);
                let target = ShipFireTarget {
                    position: primary.ship.position,
                    velocity: primary.ship.velocity,
                    health_fraction: (primary.health / max).clamp(0.0, 1.0),
                };
                let armament = self.state.world.ships[flight.vehicle.0].weapon_supply();
                // Slightly gentler combat pacing for the scripted T4 sparring partner
                // so skilled learners and the reference pilot can win fairly.
                scripted_combat_controller(&flight, com, planet, target, armament, false)
            }
        }
    }
}

enum GoalSpec {
    CombatOnly,
    OpenOffset {
        bearing: f32,
        dist: f32,
        local_angle: f32,
        speed: f32,
        vel_angle: f32,
    },
    PlanetArc {
        bearing: f32,
        altitude: f32,
    },
    SurfacePad {
        bearing_hint: f32,
    },
}

/// Raycasts candidate bearings on planet `planet_index` to pick a physically
/// flat, unobstructed surface spot (`(bearing, up, center_r, max_foot_r)`).
fn find_landable_surface(
    state: &SurfaceSortieState,
    planet_index: usize,
    bearing_hint: f32,
    mirror: f32,
) -> (f32, Vec2, f32, f32) {
    let frame = motion::SurfaceFrame::read(&state.world.physics, planet_index);
    let mut best_bearing = bearing_hint;
    let mut best_up = Vec2::Y.rotate_radians(bearing_hint);
    let mut best_c_r = SURFACE_RADIUS;
    let mut best_top_r = SURFACE_RADIUS;
    let mut best_slope = f32::INFINITY;

    for step in 0..12 {
        let sign = if step % 2 == 0 { 1.0 } else { -1.0 };
        let offset = (step / 2) as f32 * 0.08 * sign * mirror;
        let bearing = bearing_hint + offset;
        let up = Vec2::Y.rotate_radians(bearing);
        let tang = Vec2::new(-up.y, up.x);
        let probe_r = SURFACE_RADIUS + 45.0;
        let Some(center_hit) = state.world.physics.material_ground_ray(
            planet_index,
            frame.position + up * probe_r,
            -up,
            probe_r,
        ) else {
            continue;
        };
        let c_r = probe_r - center_hit.distance;
        let left_r = state
            .world
            .physics
            .material_ground_ray(
                planet_index,
                frame.position + up * probe_r - tang * 3.0,
                -up,
                probe_r,
            )
            .map_or(c_r + 10.0, |h| probe_r - h.distance);
        let right_r = state
            .world
            .physics
            .material_ground_ray(
                planet_index,
                frame.position + up * probe_r + tang * 3.0,
                -up,
                probe_r,
            )
            .map_or(c_r + 10.0, |h| probe_r - h.distance);
        let slope = (left_r - right_r).abs() / 6.0 + ((left_r + right_r) * 0.5 - c_r).abs();
        if slope < best_slope {
            best_slope = slope;
            best_bearing = bearing;
            best_up = up;
            best_c_r = c_r;
            best_top_r = c_r.max(left_r).max(right_r);
            if slope < 0.15 {
                break;
            }
        }
    }
    (best_bearing, best_up, best_c_r, best_top_r)
}

/// Picks a verified flat landing site near `bearing_hint` for T2 grounded pad
/// takeoff, returning `(world_bearing, spawn_origin, surface_normal)`.
fn find_grounded_site(
    state: &SurfaceSortieState,
    planet_index: usize,
    bearing_hint: f32,
    mirror: f32,
) -> (f32, Vec2, Vec2) {
    let frame = motion::SurfaceFrame::read(&state.world.physics, planet_index);
    let count = pilot::LANDING_SITE_COUNT as i32;
    let rel = (bearing_hint - frame.angle).rem_euclid(std::f32::consts::TAU);
    let hint_idx = ((rel / std::f32::consts::TAU) * count as f32).round() as i32;
    let step_dir = if mirror < 0.0 { -1 } else { 1 };
    for offset in 0..count {
        let delta = if offset % 2 == 0 {
            (offset / 2) * step_dir
        } else {
            -((offset + 1) / 2) * step_dir
        };
        let bearing = (hint_idx + delta).rem_euclid(count) as u8;
        if let Some(site) = state.pilot_landing_site(
            0,
            pilot::LandingSiteId {
                planet: planet_index,
                bearing,
            },
        ) {
            let up = (site.vehicle_position - frame.position).normalized();
            let world_bearing = libm::atan2f(-up.x, up.y);
            return (
                world_bearing,
                site.vehicle_position + site.normal * 0.04,
                site.normal,
            );
        }
    }
    let (bearing, up, _c_r, top_r) =
        find_landable_surface(state, planet_index, bearing_hint, mirror);
    (bearing, frame.position + up * (top_r + 5.55), up)
}

/// Raycasts candidate bearings on planet `planet_index` to pick a physically
/// flat, unobstructed terrain spot for T2 Touchdown.
fn find_landable_pad(
    state: &SurfaceSortieState,
    planet_index: usize,
    bearing_hint: f32,
    mirror: f32,
) -> Vec2 {
    let frame = motion::SurfaceFrame::read(&state.world.physics, planet_index);
    let (_bearing, up, c_r, _top_r) =
        find_landable_surface(state, planet_index, bearing_hint, mirror);
    frame.position + up * (c_r + 2.5)
}

fn wrap_angle(mut a: f32) -> f32 {
    while a > std::f32::consts::PI {
        a -= std::f32::consts::TAU;
    }
    while a < -std::f32::consts::PI {
        a += std::f32::consts::TAU;
    }
    a
}

fn steer_toward_direction(nose_angle: f32, spin: f32, target_dir: Vec2) -> (i16, f32) {
    let desired_angle = libm::atan2f(-target_dir.x, target_dir.y);
    let err = wrap_angle(desired_angle - nose_angle);
    // In Spacewars ship physics, positive `horizontal` steers clockwise (decreasing angle).
    let cmd = (-err * 2.4 + spin * 0.55).clamp(-1.0, 1.0);
    ((cmd * 1000.0).round() as i16, err.abs())
}

fn scripted_nav_controller(
    flight: &free_flight::FreeFlightObservation,
    com: Vec2,
    planet: motion::SurfaceFrame,
    goal: Vec2,
    goal_vel: Vec2,
    avoid_planet: bool,
) -> ShipControls {
    let mut target = goal;
    let mut target_vel = goal_vel;

    if avoid_planet {
        let safe_r = SURFACE_RADIUS + 26.0;
        let to_ship = com - planet.position;
        let ship_r = to_ship.length().max(1.0);
        let up = to_ship / ship_r;
        let closest = Vec2::closest_point_on_segment(planet.position, com, goal);
        if ship_r < SURFACE_RADIUS + 22.0 && com.distance_to(goal) > 12.0 {
            // Emergency low-altitude climb away from terrain first.
            target = planet.position + up * (SURFACE_RADIUS + 46.0);
            target_vel = motion::point_velocity(planet, target);
        } else if closest.distance_to(planet.position) < safe_r {
            // Arc smoothly around the planet curvature above `safe_r`.
            let a_ship = libm::atan2f(to_ship.y, to_ship.x);
            let to_goal = goal - planet.position;
            let a_goal = libm::atan2f(to_goal.y, to_goal.x);
            let delta = wrap_angle(a_goal - a_ship);
            let step = delta.signum() * delta.abs().min(0.45);
            let mid_angle = a_ship + step;
            let arc_r = ship_r.max(to_goal.length()).max(safe_r + 12.0);
            target =
                planet.position + Vec2::new(libm::cosf(mid_angle), libm::sinf(mid_angle)) * arc_r;
            target_vel = motion::point_velocity(planet, target);
        }
    }

    let pos_err = target - com;
    let dist = pos_err.length();
    let rel_vel = flight.ship.velocity - target_vel;

    // In zero/low gravity inside the arrival bubble, damp spin and gently brake
    // instead of chasing tiny noisy acceleration vectors that reset dwell.
    let target_frame_speed = (target_vel - flight.frame_velocity).length();
    if dist <= 3.0 && rel_vel.length() <= 1.1 && flight.gravity.length() < 0.25 {
        let damp = (flight.ship.spin * 0.8).clamp(-1.0, 1.0);
        let brake_frac = if target_frame_speed < 0.8 && rel_vel.length() > 0.2 {
            (rel_vel.length() / 2.0).clamp(0.15, 0.8)
        } else {
            0.0
        };
        return ShipControls {
            turn_milli: (damp * 1000.0).round() as i16,
            thrust_milli: 0,
            brake_milli: (brake_frac * 1000.0).round() as u16,
            wings: false,
            cannon: false,
            laser: false,
        };
    }

    // Velocity schedule scaled by stopping authority.
    let desired_speed = (dist * 0.65).min(24.0);
    let desired_vel = if dist > 0.25 {
        target_vel + (pos_err / dist) * desired_speed
    } else {
        target_vel
    };
    let vel_err = desired_vel - flight.ship.velocity;
    let desired_accel = vel_err * 2.4 - flight.gravity;
    let accel_mag = desired_accel.length();

    // Physical brake accelerates along `brake_dir = frame_velocity - ship_velocity`.
    // Fire analog brake whenever braking directly supplies needed acceleration.
    let brake_dir = flight.frame_velocity - flight.ship.velocity;
    let brake_speed = brake_dir.length();
    let brake_help = if brake_speed > 0.15 {
        desired_accel.dot(brake_dir / brake_speed)
    } else {
        0.0
    };
    let max_brake = (brake_speed * flight.flight.limits.brake_gain)
        .min(flight.flight.limits.brake_acceleration);
    let brake_frac: f32 = if brake_help > 0.6 && max_brake > 0.1 {
        (brake_help / max_brake).clamp(0.0, 1.0)
    } else if dist < 5.0 && flight.ship.spin.abs() > 0.28 && target_frame_speed < 0.8 {
        0.35
    } else {
        0.0
    };

    // Subtract braking's share before aiming the nose so the ship doesn't waste time
    // flipping around when the physical brake is already shedding that velocity.
    let brake_accel = if brake_speed > 0.15 {
        (brake_dir / brake_speed) * (brake_frac * max_brake)
    } else {
        Vec2::ZERO
    };
    let thrust_accel_vec = desired_accel - brake_accel;
    let thrust_mag = thrust_accel_vec.length();

    let (turn_milli, angle_err) = if thrust_mag > 0.45 {
        steer_toward_direction(
            flight.ship.angle,
            flight.ship.spin,
            thrust_accel_vec / thrust_mag,
        )
    } else if accel_mag > 0.45 {
        steer_toward_direction(
            flight.ship.angle,
            flight.ship.spin,
            desired_accel / accel_mag,
        )
    } else {
        let damp = (flight.ship.spin * 0.7).clamp(-1.0, 1.0);
        ((damp * 1000.0).round() as i16, 0.0)
    };

    let nose = Vec2::Y.rotate_radians(flight.ship.angle);
    let forward_need = thrust_accel_vec.dot(nose);
    let thrust_frac = if angle_err < 0.75 && forward_need > 0.3 {
        let align = ((0.75 - angle_err) / 0.45).clamp(0.0, 1.0);
        ((forward_need / flight.flight.limits.thrust_acceleration.max(1.0)) * align).clamp(0.0, 1.0)
    } else {
        0.0
    };

    ShipControls {
        turn_milli,
        thrust_milli: (thrust_frac * 1000.0).round() as u16,
        brake_milli: (brake_frac * 1000.0).round() as u16,
        wings: false,
        cannon: false,
        laser: false,
    }
}

fn scripted_land_controller(
    flight: &free_flight::FreeFlightObservation,
    com: Vec2,
    planet: motion::SurfaceFrame,
    pad: Vec2,
    pad_vel: Vec2,
) -> ShipControls {
    let up = (com - planet.position).normalized();
    let tang = Vec2::new(-up.y, up.x);
    let to_pad = pad - com;
    let lateral_err = to_pad.dot(tang);
    let vertical_alt = (com - pad).dot(up);
    let rel_vel = flight.ship.velocity - pad_vel;
    let lat_vel = rel_vel.dot(tang);
    let radial_vel = rel_vel.dot(up);

    // Once feet touch upright near the pad, cut thrust and settle gently.
    if (flight.landing.supported_feet >= 1 || flight.landing.phase == LandingPhase::Landed)
        && com.distance_to(pad) <= LANDING_PAD_RADIUS
        && flight.landing.angle_degrees <= 22.0
    {
        let (turn_milli, _) = steer_toward_direction(flight.ship.angle, flight.ship.spin, up);
        return ShipControls {
            turn_milli,
            thrust_milli: 0,
            brake_milli: 500,
            wings: false,
            cannon: false,
            laser: false,
        };
    }

    // Phase 1: align laterally above pad; Phase 2: gentle upright vertical descent.
    let target_lat_vel = (lateral_err * 0.45).clamp(-10.0, 10.0);
    let target_rad_vel = if lateral_err.abs() > 8.0 {
        let hover_alt = 24.0;
        ((hover_alt - vertical_alt) * 0.5).clamp(-5.0, 8.0)
    } else if vertical_alt > 10.0 {
        -4.0
    } else {
        -1.8
    };
    let desired_vel = pad_vel + tang * target_lat_vel + up * target_rad_vel;
    let mut desired_accel = (desired_vel - flight.ship.velocity) * 2.2 - flight.gravity;

    // Limit tilt near the ground so landing feet stay pointed at the surface.
    let max_lat_accel = if vertical_alt < 16.0 { 4.5 } else { 14.0 };
    let up_comp = desired_accel.dot(up).max(2.0);
    let tang_comp = desired_accel.dot(tang).clamp(-max_lat_accel, max_lat_accel);
    desired_accel = up * up_comp + tang * tang_comp;

    let accel_mag = desired_accel.length().max(0.1);
    let (turn_milli, angle_err) = steer_toward_direction(
        flight.ship.angle,
        flight.ship.spin,
        desired_accel / accel_mag,
    );

    let nose = Vec2::Y.rotate_radians(flight.ship.angle);
    let thrust_need = desired_accel.dot(nose);
    let thrust_frac = if angle_err < 0.55 && thrust_need > 0.2 {
        (thrust_need / flight.flight.limits.thrust_acceleration.max(1.0)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let brake_frac: f32 = if lateral_err.abs() < 6.0 && (lat_vel.abs() > 2.5 || radial_vel < -6.5) {
        0.35
    } else {
        0.0
    };

    ShipControls {
        turn_milli,
        thrust_milli: (thrust_frac * 1000.0).round() as u16,
        brake_milli: (brake_frac * 1000.0).round() as u16,
        wings: false,
        cannon: false,
        laser: false,
    }
}

fn scripted_combat_controller(
    flight: &free_flight::FreeFlightObservation,
    com: Vec2,
    planet: motion::SurfaceFrame,
    target: ShipFireTarget,
    armament: Option<crate::weapons::WeaponSupplyObservation>,
    aggressive: bool,
) -> ShipControls {
    let to_ship = com - planet.position;
    let ship_r = to_ship.length().max(1.0);
    let up = to_ship / ship_r;
    let to_target = target.position - com;
    let dist = to_target.length().max(1.0);

    // Terrain safety priority: climb smoothly if dipping below 32 m altitude.
    let rad_vel = (flight.ship.velocity - flight.frame_velocity).dot(up);
    if ship_r < SURFACE_RADIUS + 34.0 && rad_vel < 6.0 {
        let climb_dir = (up * 1.4 + (to_target / dist) * 0.3).normalized();
        let (turn_milli, angle_err) =
            steer_toward_direction(flight.ship.angle, flight.ship.spin, climb_dir);
        let thrust_frac: f32 = if angle_err < 0.7 { 0.85 } else { 0.15 };
        return ShipControls {
            turn_milli,
            thrust_milli: (thrust_frac * 1000.0).round() as u16,
            brake_milli: 0,
            wings: false,
            cannon: false,
            laser: false,
        };
    }

    // Lead target slightly for side-rail rockets (~120 m/s relative shot speed).
    let lead_time = (dist / 120.0).min(0.85);
    let rel_vel = target.velocity - flight.ship.velocity;
    let lead_vec = to_target + rel_vel * lead_time;
    let aim_dir = lead_vec.normalized();
    let (turn_milli, aim_err) =
        steer_toward_direction(flight.ship.angle, flight.ship.spin, aim_dir);

    let nose = Vec2::Y.rotate_radians(flight.ship.angle);
    let grav_comp = (-flight.gravity).dot(nose).max(0.0);
    let desired_closing = if dist > 75.0 {
        12.0
    } else if dist < 40.0 {
        -6.0
    } else {
        2.0
    };
    let current_closing = (flight.ship.velocity - target.velocity).dot(to_target / dist);
    let forward_accel = (desired_closing - current_closing) * 1.4 + grav_comp;
    let thrust_frac = if aim_err < 0.65 && forward_accel > 0.5 {
        (forward_accel / flight.flight.limits.thrust_acceleration.max(1.0)).clamp(0.0, 0.85)
    } else {
        0.0
    };
    let brake_frac: f32 = if dist < 38.0 && current_closing > 4.0 {
        0.55
    } else {
        0.0
    };

    let energy = armament.map_or(100.0, |w| w.energy_percent);
    let rounds = armament.map_or(0, |w| w.rounds_loaded);
    let cannon_cone = if aggressive { 0.17 } else { 0.07 };
    let laser_cone = if aggressive { 0.12 } else { 0.05 };
    let max_cannon_range = if aggressive { 180.0 } else { 145.0 };
    let max_laser_range = if aggressive { 115.0 } else { 85.0 };
    let cannon = rounds > 0 && dist < max_cannon_range && aim_err < cannon_cone;
    let laser = energy > 22.0 && dist < max_laser_range && aim_err < laser_cone;

    ShipControls {
        turn_milli,
        thrust_milli: (thrust_frac * 1000.0).round() as u16,
        brake_milli: (brake_frac * 1000.0).round() as u16,
        wings: false,
        cannon,
        laser,
    }
}

/// Instantaneous in-zone stabilization shaping for non-landing nav goals.
/// T0 (`ShipFlight`) uses a sharper relative-speed denominator (`5.0 m/s`) and
/// higher joint weight (`0.50`) so sitting stationary beside a moving waypoint
/// earns meaningfully less shaping credit than actually matching its velocity;
/// T1 (`ShipTerrain`) and T2 ascent keep the wider `14.0 m/s` schedule.
fn nav_stabilize_score(
    pattern: SpacewarsShipCoursePattern,
    dist: f32,
    arr_r: f32,
    rel_speed: f32,
    arr_v: f32,
    spin_abs: f32,
    arr_s: f32,
) -> f32 {
    const NAV_NEAR_RADIUS: f32 = 12.0;
    if dist > NAV_NEAR_RADIUS {
        return 0.0;
    }
    let prox = (1.0 - (dist - arr_r).max(0.0) / (NAV_NEAR_RADIUS - arr_r)).clamp(0.0, 1.0);
    let spin_match = (1.0 - (spin_abs - arr_s).max(0.0) / 1.5).clamp(0.0, 1.0);
    if pattern == SpacewarsShipCoursePattern::ShipFlight {
        let speed_match = (1.0 - (rel_speed - arr_v).max(0.0) / 5.0).clamp(0.0, 1.0);
        prox * (0.25 * speed_match + 0.25 * spin_match + 0.50 * speed_match * spin_match)
    } else {
        let speed_match = (1.0 - (rel_speed - arr_v).max(0.0) / 14.0).clamp(0.0, 1.0);
        prox * (0.40 * speed_match + 0.40 * spin_match + 0.20 * speed_match * spin_match)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripted_baseline_solves_all_five_tiers_across_mirrored_starts() {
        let tiers = [
            (SpacewarsShipCoursePattern::ShipFlight, 6u64, 10usize),
            (SpacewarsShipCoursePattern::ShipTerrain, 6, 8),
            (SpacewarsShipCoursePattern::ShipLanding, 8, 10),
            (SpacewarsShipCoursePattern::ShipGunnery, 8, 10),
            (SpacewarsShipCoursePattern::ShipDogfight, 6, 6),
        ];

        let mut summary = Vec::new();
        for (pattern, seeds, min_wins) in tiers {
            let mut wins = 0usize;
            let mut falls = 0usize;
            let mut timeouts = 0usize;
            let mut total = 0usize;
            for seed in 1..=seeds {
                for entrance_right in [false, true] {
                    let case = ShipCase::seeded(seed * 17 + 3, pattern, entrance_right);
                    let mut ep = ShipTrainingEpisode::new(case, ShipDriver::Scripted).unwrap();
                    let mut progress = ep.progress();
                    while progress.outcome.is_none() {
                        progress = ep.step(ShipControls::default());
                    }
                    total += 1;
                    match progress.outcome {
                        Some(ClockDuckOutcome::Exited) => wins += 1,
                        Some(ClockDuckOutcome::Fell) => falls += 1,
                        _ => timeouts += 1,
                    }
                }
            }
            println!(
                "{pattern:?}: {wins}/{total} wins (falls={falls}, timeouts={timeouts}, need>={min_wins})"
            );
            summary.push((pattern, wins, total, min_wins));
        }
        for (pattern, wins, total, min_wins) in summary {
            assert!(
                wins >= min_wins,
                "scripted baseline on {pattern:?}: only {wins}/{total} wins (need >= {min_wins})"
            );
        }
    }

    #[test]
    fn unauthorized_fire_zeros_nav_progress_and_blocks_exit() {
        let case = ShipCase::seeded(11, SpacewarsShipCoursePattern::ShipFlight, false);
        let mut ep = ShipTrainingEpisode::new(case, ShipDriver::External).unwrap();
        let bad = ShipControls {
            cannon: true,
            ..Default::default()
        };
        ep.step(bad);
        assert!(ep.unauthorized_shots >= 1);
        let prog = ep.progress();
        assert_eq!(prog.crossings, 0);
        assert_eq!(prog.crossing_milli, 0);
        assert_eq!(prog.cleared, 0);
    }

    #[test]
    fn dual_seat_dogfight_supports_external_neural_self_play_and_rendering() {
        let case = ShipCase::seeded(19, SpacewarsShipCoursePattern::ShipDogfight, false);
        let mut ep = ShipTrainingEpisode::new_with_opponent(
            case,
            ShipDriver::External,
            ShipOpponentDriver::External,
        )
        .unwrap();
        let sensor = ep.shared_sensor().unwrap();
        let mut obs0 = CreatureObservation::default();
        let mut obs1 = CreatureObservation::default();
        ep.observation_into(&sensor, &mut obs0).unwrap();
        ep.enemy_observation_into(&sensor, &mut obs1).unwrap();
        assert_eq!(obs0.ship_extras[14], 1.0); // weapons_free
        assert_eq!(obs1.ship_extras[14], 1.0); // opponent weapons_free

        let ctrl = ShipControls {
            turn_milli: 200,
            thrust_milli: 400,
            brake_milli: 0,
            wings: false,
            cannon: true,
            laser: false,
        };
        for _ in 0..15 {
            ep.step_pair(ctrl, ctrl);
        }
        let frame = ep.render_frame();
        assert!(!frame.layers.is_empty());
        assert!(ep.tick_sample().is_some());
    }

    #[test]
    fn t0_open_flight_has_no_planets_and_t2_requires_true_two_foot_landing() {
        // T0 open-flight must be genuine planetless open space (no zero-mass planet hack).
        let t0_case = ShipCase::seeded(7, SpacewarsShipCoursePattern::ShipFlight, false);
        let t0_ep = ShipTrainingEpisode::new(t0_case, ShipDriver::External).unwrap();
        assert!(
            t0_ep.state.world.planets.is_empty(),
            "T0 open-flight must use a genuine planetless open-space fixture"
        );
        let flight0 = t0_ep.state.free_flight_observation(0).unwrap();
        assert_eq!(flight0.gravity.length(), 0.0);
        assert!(
            !t0_ep.render_frame().layers.is_empty(),
            "T0 planetless open-flight must render frames without indexing empty planets"
        );

        // T2 seed 20 (entrance_right=false) previously graduated on a single supporting foot.
        // Under the strict LandingPhase::Landed contract, Exited may only occur after
        // 30 consecutive LandingPhase::Landed ticks (which requires 2 feet, open wings, zero thrust).
        let t2_case = ShipCase::seeded(20, SpacewarsShipCoursePattern::ShipLanding, false);
        let mut t2_ep = ShipTrainingEpisode::new(t2_case, ShipDriver::Scripted).unwrap();
        let mut consecutive_landed = 0u32;
        let mut progress = t2_ep.progress();
        while progress.outcome.is_none() {
            progress = t2_ep.step(ShipControls::default());
            if let Some(f) = t2_ep.state.free_flight_observation(0) {
                if f.landing.phase == LandingPhase::Landed {
                    assert_eq!(f.landing.supported_feet, 2);
                    consecutive_landed += 1;
                } else {
                    consecutive_landed = 0;
                }
            }
        }
        if progress.outcome == Some(ClockDuckOutcome::Exited) {
            assert!(
                consecutive_landed >= DEFAULT_LANDING_SETTLE_TICKS,
                "T2 Exited with only {consecutive_landed} consecutive Landed ticks"
            );
        }
    }

    #[test]
    fn ship_gunnery_is_pure_combat_and_sustained_aim_beats_blind_spinning() {
        for seed in 0..8u64 {
            let case = ShipCase::seeded(seed, SpacewarsShipCoursePattern::ShipGunnery, false);
            let ep = ShipTrainingEpisode::new(case, ShipDriver::External).unwrap();
            assert!(
                ep.orders.weapons_free
                    && !ep.orders.has_nav_goal
                    && ep.orders.fire_target.is_some(),
                "ShipGunnery seed {seed} must be pure armed combat without random hold_fire draws"
            );
        }

        let case = ShipCase::seeded(12, SpacewarsShipCoursePattern::ShipGunnery, false);
        let mut spinner = ShipTrainingEpisode::new(case, ShipDriver::External).unwrap();
        let mut tracker = ShipTrainingEpisode::new(case, ShipDriver::Scripted).unwrap();
        let spin_ctrl = ShipControls {
            turn_milli: -1000,
            ..Default::default()
        };
        for _ in 0..360 {
            spinner.step(spin_ctrl);
            tracker.step(ShipControls::default());
        }
        let spin_prog = spinner.progress();
        let track_prog = tracker.progress();
        assert!(
            spin_prog.crossing_milli < 120,
            "blind spinning must not farm max single-tick aim (got {})",
            spin_prog.crossing_milli
        );
        assert!(
            track_prog.crossing_milli > spin_prog.crossing_milli
                || track_prog.outcome == Some(ClockDuckOutcome::Exited),
            "sustained target tracking ({:?}) must outscore blind spinning ({:?})",
            track_prog,
            spin_prog
        );
    }

    #[test]
    fn t0_nav_stabilization_rewards_braking_and_spin_damping_over_pinwheel() {
        // Even seed => stationary open-space waypoint, so a full-left pinwheel easily
        // reaches dead-center while keeping |spin| ≈ 1.8 rad/s (reproducing the trap).
        let case = ShipCase::seeded(16, SpacewarsShipCoursePattern::ShipFlight, false);

        // Policy A: spinning pinwheel hovering right over the waypoint at full left turn
        // (matching the gen 1854 trap: turn=-1.0, brake=0.22, pulsing thrust when nose sweeps goal).
        let mut pinwheel = ShipTrainingEpisode::new(case, ShipDriver::External).unwrap();
        for _ in 0..VISIT_TICKS {
            let Some(flight) = pinwheel.state.free_flight_observation(0) else {
                break;
            };
            let body = pinwheel.state.world.physics.ship_body(flight.vehicle.0);
            let com = pinwheel
                .state
                .world
                .physics
                .world
                .center_of_mass(body)
                .unwrap_or(flight.ship.position);
            let to_goal = pinwheel.orders.nav_goal - com;
            let dist = to_goal.length();
            let nose = Vec2::Y.rotate_radians(flight.ship.angle);
            let aligned = dist > 0.5 && nose.dot(to_goal / dist) > 0.15;
            let ctrl = ShipControls {
                turn_milli: -980,
                thrust_milli: if aligned { 850 } else { 0 },
                brake_milli: 220,
                wings: false,
                cannon: false,
                laser: false,
            };
            if pinwheel.step(ctrl).outcome.is_some() {
                break;
            }
        }
        let pin_prog = pinwheel.progress();
        assert!(
            pin_prog.gap_reached && pinwheel.best_goal_distance <= DEFAULT_ARRIVAL_RADIUS,
            "pinwheel fixture should reach inside the 4m arrival ring (got {:?}, best_dist={:.2})",
            pin_prog,
            pinwheel.best_goal_distance
        );
        assert_eq!(
            pin_prog.crossing_cleared, 0,
            "full-spin pinwheel must not earn dwell starts"
        );
        assert!(
            pin_prog.crossing_milli < 710,
            "full-spin pinwheel must not saturate stabilization progress (got {})",
            pin_prog.crossing_milli
        );

        // Policy B: scripted approach stopped right before dwell completes (calm, low-spin,
        // braking inside the arrival ring) must strictly outscore the spinning pinwheel even
        // before Exited/dwell kicks in.
        let mut calm = ShipTrainingEpisode::new(case, ShipDriver::Scripted).unwrap();
        let mut calm_before_dwell = calm.progress();
        for _ in 0..VISIT_TICKS {
            let p = calm.step(ShipControls::default());
            if p.crossing_cleared > 0 || p.outcome.is_some() {
                break;
            }
            calm_before_dwell = p;
        }
        assert!(
            calm.progress().crossing_cleared > 0
                || calm.progress().outcome == Some(ClockDuckOutcome::Exited),
            "scripted calm approach should initiate dwell or exit"
        );
        assert!(
            calm_before_dwell.crossing_milli > pin_prog.crossing_milli,
            "calm braking/non-spinning approach before dwell ({}) must strictly outscore spinning pinwheel ({})",
            calm_before_dwell.crossing_milli,
            pin_prog.crossing_milli
        );
    }

    #[test]
    fn t2_grounded_pad_takeoff_starts_settled_on_both_feet_and_scripted_clears() {
        let mut cleared = 0usize;
        for seed in [1u64, 5, 9, 13] {
            for entrance_right in [false, true] {
                let case = ShipCase::seeded(
                    seed,
                    SpacewarsShipCoursePattern::ShipLanding,
                    entrance_right,
                );
                let mut ep = ShipTrainingEpisode::new(case, ShipDriver::Scripted).unwrap();
                assert!(!ep.orders.want_land, "odd seed {seed} must be lift-off");
                let start = ep
                    .state
                    .free_flight_observation(0)
                    .expect("primary ship at tick 0");
                assert_eq!(
                    start.landing.phase,
                    LandingPhase::Landed,
                    "grounded takeoff seed={seed} right={entrance_right} must start Landed (got {:?})",
                    start.landing
                );
                assert_eq!(
                    start.landing.supported_feet, 2,
                    "grounded takeoff seed={seed} right={entrance_right} must start with both feet supported (got {:?})",
                    start.landing
                );
                // Live and training observations must agree on settle_progress=0.0
                // when sitting physically Landed with an ascent order (want_land=false).
                let sensor = ep.shared_sensor().unwrap();
                let mut train_obs = CreatureObservation::default();
                let mut live_obs = CreatureObservation::default();
                ep.observation_into(&sensor, &mut train_obs).unwrap();
                ep.state
                    .ship_creature_observation_with_orders_into(
                        0,
                        &sensor,
                        ep.orders,
                        ShipControls::default(),
                        0.0,
                        &mut live_obs,
                    )
                    .unwrap();
                assert_eq!(train_obs.ship_extras[4], 0.0);
                assert_eq!(
                    live_obs.ship_extras[4], 0.0,
                    "live observation must report settle_progress=0 on a landed ship with want_land=false"
                );
                let mut land_orders = ep.orders;
                land_orders.want_land = true;
                ep.state
                    .ship_creature_observation_with_orders_into(
                        0,
                        &sensor,
                        land_orders,
                        ShipControls::default(),
                        0.0,
                        &mut live_obs,
                    )
                    .unwrap();
                assert_eq!(
                    live_obs.ship_extras[4], 1.0,
                    "live observation must report settle_progress=1 when landed with want_land=true"
                );
                assert!(
                    start.landing.angle_degrees < 10.0,
                    "grounded takeoff must start upright (got {:.1} deg)",
                    start.landing.angle_degrees
                );
                assert!(
                    (start.health - ep.state.world.ships[0].life_max).abs() < 1e-3,
                    "grounded spawn settle must take zero damage"
                );
                let mut progress = ep.progress();
                while progress.outcome.is_none() {
                    progress = ep.step(ShipControls::default());
                }
                assert_ne!(
                    progress.outcome,
                    Some(ClockDuckOutcome::Fell),
                    "scripted pilot must not crash grounded takeoff seed={seed} right={entrance_right}"
                );
                assert!(
                    progress.gap_reached,
                    "scripted pilot must lift off and reach the ascent arrival zone on seed={seed} right={entrance_right} (got {:?})",
                    progress
                );
                if progress.outcome == Some(ClockDuckOutcome::Exited) {
                    cleared += 1;
                }
            }
        }
        assert!(
            cleared >= 7,
            "scripted pilot must clear at least 7/8 grounded pad takeoffs (got {cleared}/8)"
        );
    }

    #[test]
    fn t0_stabilize_shaping_penalizes_unmatched_moving_target_while_leaving_t1_unchanged() {
        // Half-match on both speed and spin uniquely pins the 0.25/0.25/0.50 (T0)
        // vs 0.40/0.40/0.20 (T1/T2) coefficients AND the 5 m/s vs 14 m/s denominators.
        let t0_half = nav_stabilize_score(
            SpacewarsShipCoursePattern::ShipFlight,
            2.0,
            DEFAULT_ARRIVAL_RADIUS,
            DEFAULT_ARRIVAL_SPEED + 2.5,
            DEFAULT_ARRIVAL_SPEED,
            DEFAULT_ARRIVAL_SPIN + 0.75,
            DEFAULT_ARRIVAL_SPIN,
        );
        assert!(
            (t0_half - 0.375).abs() < 1e-6,
            "T0 half speed & half spin must equal 0.375 (0.25*0.5 + 0.25*0.5 + 0.50*0.25), got {t0_half}"
        );
        for pattern in [
            SpacewarsShipCoursePattern::ShipTerrain,
            SpacewarsShipCoursePattern::ShipLanding,
        ] {
            let half = nav_stabilize_score(
                pattern,
                2.0,
                TERRAIN_ARRIVAL_RADIUS,
                TERRAIN_ARRIVAL_SPEED + 7.0,
                TERRAIN_ARRIVAL_SPEED,
                TERRAIN_ARRIVAL_SPIN + 0.75,
                TERRAIN_ARRIVAL_SPIN,
            );
            assert!(
                (half - 0.45).abs() < 1e-6,
                "{pattern:?} half speed (14 m/s denom) & half spin must equal 0.45, got {half}"
            );
        }

        // Stationary ship beside a 3.6 m/s moving waypoint earns 0.685 on T0 vs ~0.923 on T1/T2.
        let t0_unmatched = nav_stabilize_score(
            SpacewarsShipCoursePattern::ShipFlight,
            2.0,
            DEFAULT_ARRIVAL_RADIUS,
            3.6,
            DEFAULT_ARRIVAL_SPEED,
            0.25,
            DEFAULT_ARRIVAL_SPIN,
        );
        let t0_matched = nav_stabilize_score(
            SpacewarsShipCoursePattern::ShipFlight,
            2.0,
            DEFAULT_ARRIVAL_RADIUS,
            1.0,
            DEFAULT_ARRIVAL_SPEED,
            0.25,
            DEFAULT_ARRIVAL_SPIN,
        );
        let t1_unmatched = nav_stabilize_score(
            SpacewarsShipCoursePattern::ShipTerrain,
            2.0,
            TERRAIN_ARRIVAL_RADIUS,
            3.6,
            TERRAIN_ARRIVAL_SPEED,
            0.25,
            TERRAIN_ARRIVAL_SPIN,
        );
        assert!(
            (t0_unmatched - 0.685).abs() < 1e-3,
            "expected T0 stationary-vs-3.6m/s stabilization ~0.685, got {t0_unmatched}"
        );
        assert!((t0_matched - 1.0).abs() < 1e-6);
        assert!(
            (t1_unmatched - (1.0 - 0.6 * (3.6 - TERRAIN_ARRIVAL_SPEED) / 14.0)).abs() < 1e-5,
            "T1 ShipTerrain shaping must remain on the exact 14 m/s schedule (got {t1_unmatched})"
        );
    }
}
