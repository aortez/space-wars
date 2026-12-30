//! Closed-loop Clock Tanks & Scorched Earth training episodes
//! (`tank_controls_v1` + `tank_polar_v3`), covering T0 (`TankRange` with
//! ceasefire + standing Clock digits and hold-fire patrol move orders),
//! T1 (`TankDigits` with destructible Clock digits and return fire), and
//! T2 (`TankDuel` against dodging / plotted CPUs or live neural opponents),
//! plus a scripted reference driver proving solvability using the exact same
//! continuous `TankControls`.
use std::{sync::Arc, time::Duration};

use engine_common::{
    ClockDuckOutcome, ClockEventProfile, ClockFont, ClockFontSettings, ClockLampMode,
    ClockTankCoursePattern, Fill, RenderColor, RenderFrame, RenderPoint, RenderPolygon,
    RenderPrimitive, Scenario, Stroke, brain_controls::TankControls,
};
use engine_core::Vec2;
use engine_rapier::{
    cannon,
    navigation::NavigationGoal,
    tank,
    terrain::GrainShape,
    world::{
        BallCastOptions, BodyId, CollisionGroups, PhysicsId, PhysicsWorld, RayCastOptions,
        polar::{
            PolarSensor,
            policy::{
                CreatureBody, CreatureContext, CreatureObservation, DISTANCE_SCALE, ObjectKind,
                stamp_polar_hazards_from_objects,
            },
        },
    },
};
use rand::{Rng, SeedableRng, rngs::StdRng};
use scenario_scorched_earth::{
    BankStrength, CpuPolicy, ScorchedConfig, SeatControls,
    host::{HostedDuel, SCENERY, SHELL},
};
use serde::{Deserialize, Serialize};

use super::{MAX_GRAINS, OWNER, RANGE, TanksEvent};
use crate::{
    ClockAction, ClockConfig, ClockReading, ClockScenario, ClockState,
    events::{ActiveEvent, duck::episode::DuckProgress},
};

/// Maximum duration of a single Clock Tank training duel (`25 s` at 60 Hz).
pub const VISIT_TICKS: u64 = 25 * 60;
const TICK: Duration = Duration::from_nanos(16_666_667);
const DT: f32 = 1.0 / 60.0;
const TANK_BODY_LENGTH: f32 = 4.0;
const TANK_WIDTH: f32 = 4.0;
const TANK_HEIGHT: f32 = 2.2;
const NEAR_MISS_RADIUS: f32 = 12.0;
const SETTLE_LIMIT_TICKS: usize = 55;
const HOLD_FIRE_PATROL_ARRIVAL_RADIUS: f32 = 3.5;
const HOLD_FIRE_PATROL_NEAR_RADIUS: f32 = 6.0;
const DIGIT_CREDIT_WINDOW_TICKS: u64 = 300;
const SELF_KILL_DAMAGE_FRACTION: f32 = 0.40;
const MIN_KILL_DAMAGE: f32 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TankCase {
    pub seed: u64,
    pub pattern: ClockTankCoursePattern,
    pub entrance_right: bool,
    pub width: u16,
    pub height: u16,
}

impl TankCase {
    pub fn seeded(seed: u64, pattern: ClockTankCoursePattern, entrance_right: bool) -> Self {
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
pub enum TankDriver {
    External,
    Scripted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TankOpponentDriver {
    /// Built-in tier CPU (stationary dummy in `TankRange`, Sweep/Reactive/Plotted
    /// in `TankDigits`/`TankDuel`).
    TierCpu,
    /// External controller stepped synchronously via [`TankEpisode::step_pair`]
    /// (head-to-head neural-vs-neural duels and deterministic dual-seat replays).
    External,
}

/// A shootable target fed into [`observe_tank_into`] as `ObjectKind::ClockExit`.
/// Both Clock Tanks and Spacewars tanks can supply `0..N` targets (enemy tanks,
/// turrets, ships, or explicitly targeted structures); Clock digits stay
/// ordinary solid obstacles unless explicitly listed here.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TankTargetMarker {
    pub body: BodyId,
    pub health_fraction: f32,
}

/// Optional command channels for a neural tank (`tank_polar_v3`):
/// - `move_goal`: optional drive/hold waypoint (`context.goal` + `tank_extras[10]`).
/// - `fire_targets`: optional shootable targets (`ObjectKind::ClockExit` in `objects`,
///   `tank_extras[11]`, and `tank_extras[5]` nearest target health).
///
/// Leaving `fire_targets` empty means "hold fire / no active target". Leaving
/// `move_goal` empty with a live fire target points `context.goal` at the
/// nearest fire target while keeping `has_move_goal = 0.0`.
#[derive(Debug, Clone, Copy, Default)]
pub struct TankOrders<'a> {
    pub move_goal: Option<Vec2>,
    pub fire_targets: &'a [TankTargetMarker],
    /// Optional world-space point target when engaging a non-tank target
    /// (e.g. a coordinate or another Clock actor).
    pub fire_point: Option<Vec2>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TankTickSample {
    pub position: Vec2,
    pub velocity: Vec2,
    pub enemy_position: Vec2,
    pub move_goal: Option<Vec2>,
    pub has_fire_target: bool,
    pub elevation: f32,
    pub facing: f32,
    pub power_fraction: f32,
    pub reload_ready: bool,
    pub own_health: f32,
    pub enemy_health: f32,
    pub own_shots: u64,
    pub unauthorized_shots: u32,
    pub hits_landed: u32,
    pub supported: bool,
}

/// Populates a `tank_polar_v3` [`CreatureObservation`] (`31` shared creature
/// self features + `16` tank extras = `47`) from a live
/// [`HostedDuel`] inside `world`, so both training (`TankEpisode`) and live
/// autonomous neural tanks share the exact same observation contract.
#[allow(clippy::too_many_arguments)]
pub fn observe_tank_into(
    world: &PhysicsWorld,
    duel: &HostedDuel,
    slot: usize,
    orders: TankOrders<'_>,
    remaining_seconds: f32,
    prev_controls: TankControls,
    last_shot_ticks_ago: u64,
    took_hit_ticks_ago: u64,
    sensor: &PolarSensor,
    out: &mut CreatureObservation,
) -> Result<(), &'static str> {
    let tanks = duel.tanks(world);
    let own = tanks[slot];
    if !own.present {
        return Err("observed tank is no longer present");
    }
    let scale = duel.placement().scale;
    let ctrl = duel.tank_control_state(slot);

    let primary_fire_target = orders
        .fire_targets
        .iter()
        .filter_map(|marker| {
            let motion = world.motion(marker.body)?;
            let dist_sq = (motion.position - own.motion.position).length_squared();
            Some((dist_sq, *marker, motion))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, marker, motion)| (marker, motion));

    // The hosted battlefield is level with world +Y up. Report tire contact
    // independently of both the CPU's driving policy and its firing stance.
    let wheels = duel.tank_wheel_contacts(world, slot);
    let support = wheels
        .into_iter()
        .flatten()
        // Ignore rounding noise on a vertical wall.
        .filter(|c| c.normal.y > 1e-3)
        .max_by(|a, b| a.normal.y.total_cmp(&b.normal.y));
    let body = CreatureBody {
        id: own.body,
        body_length: TANK_BODY_LENGTH * scale,
        width: TANK_WIDTH * scale,
        height: TANK_HEIGHT * scale,
        top_speed: tank::DRIVE_SPEED * scale,
        jump_height: 0.0,
        gravity: world.gravity(),
        health_fraction: ctrl.health_fraction,
        support,
        energy_fraction: ctrl.frame_integrity.clamp(0.0, 1.0),
        can_run: false,
        can_dive: false,
    };
    let goal = if let Some(move_pos) = orders.move_goal {
        NavigationGoal::target(0, move_pos, Vec2::ZERO)
    } else if let Some((target, motion)) = primary_fire_target {
        NavigationGoal::target(
            target.body.entity.value(),
            motion.position,
            motion.linear_velocity,
        )
    } else if let Some(point) = orders.fire_point {
        NavigationGoal::target(0, point, Vec2::ZERO)
    } else {
        NavigationGoal::target(0, own.motion.position, Vec2::ZERO)
    };
    let context = CreatureContext {
        goal,
        remaining_seconds: remaining_seconds.max(0.0),
        previous_move: f32::from(prev_controls.drive_milli) / 1000.0,
        previous_jump: false,
        previous_run: false,
        previous_dive: false,
    };

    let own_entity = own.body.entity;
    let mut active_shells: [(BodyId, bool); cannon::MAX_ROUNDS] = [(
        BodyId::new(own_entity, engine_rapier::world::BodyRole::PRIMARY),
        false,
    ); cannon::MAX_ROUNDS];
    let mut shell_count = 0usize;
    for shell in duel.shells() {
        if shell_count < cannon::MAX_ROUNDS {
            active_shells[shell_count] = (shell.body, shell.source.owner == own_entity);
            shell_count += 1;
        }
    }
    let shells_slice = &active_shells[..shell_count];

    let point_landmark = (primary_fire_target.is_none())
        .then_some(orders.fire_point)
        .flatten()
        .map(
            |position| engine_rapier::world::polar::policy::CreatureLandmark {
                kind: ObjectKind::ClockExit,
                position,
                velocity: Vec2::ZERO,
                radius: 1.5 * scale,
            },
        );
    body.observe_with_landmarks_into(
        world,
        sensor,
        context,
        point_landmark.as_slice(),
        |body_id| {
            if orders.fire_targets.iter().any(|t| t.body == body_id) {
                ObjectKind::ClockExit
            } else if let Some(&(_, is_own)) = shells_slice.iter().find(|(id, _)| *id == body_id) {
                if is_own {
                    ObjectKind::ClockEntrance
                } else {
                    ObjectKind::Sun
                }
            } else {
                ObjectKind::OtherSolid
            }
        },
        out,
    )?;

    // Mark incoming enemy shells (`ObjectKind::Sun`) as active hazards and stamp
    // them onto the spatial polar hazard channel alongside terrain cells.
    const OBJECT_MOTION_START: usize = 1 + ObjectKind::ClockExit as usize;
    let min_shell_hazard = (1.5 * scale) / (DISTANCE_SCALE * body.body_length);
    for row in &mut out.objects {
        if row[0] > 0.5 && row[ObjectKind::Sun as usize] > 0.5 {
            row[OBJECT_MOTION_START + 8] = row[OBJECT_MOTION_START + 7].max(min_shell_hazard);
            row[OBJECT_MOTION_START + 9] = 1.0;
        }
    }
    stamp_polar_hazards_from_objects(&out.objects, &mut out.geometry.hazard_cells);

    // Store previous controls in exact `tank_controls_v1` slot order:
    // [27] drive, [28] aim, [29] power, [30] fire.
    out.self_goal[27] = f32::from(prev_controls.drive_milli) / 1000.0;
    out.self_goal[28] = f32::from(prev_controls.aim_milli) / 1000.0;
    out.self_goal[29] = f32::from(prev_controls.power_milli) / 1000.0;
    out.self_goal[30] = if prev_controls.fire { 1.0 } else { 0.0 };

    let barrel_dir = cannon::direction(ctrl.elevation, ctrl.facing, Vec2::Y);
    let (pitch_sin, pitch_cos) = libm::sincosf(own.motion.angle);
    out.tank_extras = [
        barrel_dir.y,
        barrel_dir.x,
        ctrl.power_fraction,
        if ctrl.reload_ready { 1.0 } else { 0.0 },
        ctrl.reload_progress,
        primary_fire_target.map_or(
            if orders.fire_point.is_some() {
                1.0
            } else {
                0.0
            },
            |(t, _)| t.health_fraction.clamp(0.0, 1.0),
        ),
        (ctrl.own_shells_in_flight as f32 / cannon::MAX_ROUNDS_PER_CANNON as f32).clamp(0.0, 1.0),
        (ctrl.enemy_shells_in_flight as f32 / cannon::MAX_ROUNDS_PER_CANNON as f32).clamp(0.0, 1.0),
        (last_shot_ticks_ago as f32 / 300.0).clamp(0.0, 1.0),
        (1.0 - took_hit_ticks_ago as f32 / 180.0).clamp(0.0, 1.0),
        if orders.move_goal.is_some() { 1.0 } else { 0.0 },
        if primary_fire_target.is_some() || orders.fire_point.is_some() {
            1.0
        } else {
            0.0
        },
        pitch_sin,
        pitch_cos,
        f32::from(wheels[0].is_some()),
        f32::from(wheels[1].is_some()),
    ];
    Ok(())
}

#[derive(Debug, Clone, Copy)]
enum RangeDrill {
    /// T1/T2 live combat duel: enemy target live from tick 0.
    Combat,
    /// T0 live-fire drill: mandatory ceasefire (`ceasefire_ticks`) optionally
    /// paired with a short staging pad, followed by firing at a stationary
    /// target (75% behind real standing Clock digits, 25% open hills).
    ArmedCover {
        ceasefire_ticks: u64,
        staging_goal: Option<Vec2>,
    },
    /// T0 hold-fire patrol drill: no fire target for the entire visit; reach
    /// `goal` along the hills without firing a single unauthorized round.
    HoldFirePatrol {
        goal: Vec2,
        initial_dist: f32,
        min_dist: f32,
    },
}

pub struct TankEpisode {
    case: TankCase,
    driver: TankDriver,
    opponent: TankOpponentDriver,
    drill: RangeDrill,
    state: ClockState,
    own_slot: usize,
    enemy_slot: usize,
    tick: u64,
    initial_dist: f32,
    own_start_health: f32,
    enemy_start_health: f32,
    last_own_health: f32,
    last_enemy_health: f32,
    own_damage_dealt: f32,
    self_damage_taken: f32,
    self_killed: bool,
    own_digit_hit_tick: Option<u64>,
    enemy_digit_hit_tick: Option<u64>,
    last_own_shots: u64,
    last_enemy_shots: u64,
    unauthorized_shots: u32,
    last_shot_tick: Option<u64>,
    took_hit_tick: Option<u64>,
    enemy_last_shot_tick: Option<u64>,
    enemy_took_hit_tick: Option<u64>,
    min_shell_dist: f32,
    hits_landed: u32,
    best_progress_milli: u32,
    prev_controls: TankControls,
    enemy_prev_controls: TankControls,
    outcome: Option<ClockDuckOutcome>,
    /// Scripted-driver cached firing solution `(elevation, speed)` refreshed
    /// periodically or when either tank moves.
    script_solution: Option<(f32, f32)>,
    script_replan_tick: u64,
    script_dodge_until: u64,
    script_dodge_dir: f32,
}

impl TankEpisode {
    pub fn new(case: TankCase, driver: TankDriver) -> Result<Self, &'static str> {
        Self::new_with_opponent(case, driver, TankOpponentDriver::TierCpu)
    }

    pub fn new_with_opponent(
        case: TankCase,
        driver: TankDriver,
        opponent: TankOpponentDriver,
    ) -> Result<Self, &'static str> {
        let mut rng = StdRng::seed_from_u64(case.seed ^ 0x5441_4e4b_4550_5331);
        let mut drill_rng = StdRng::seed_from_u64(case.seed ^ 0x5441_4e4b_4452_494c);

        // Seeded T0 drill plan (independent of `entrance_right` so mirrored
        // left/right pairs share the exact same drill, ceasefire, and cover).
        let (
            is_patrol_drill,
            ceasefire_ticks,
            want_staging,
            patrol_go_back,
            move_dist,
            with_digits,
        ) = match case.pattern {
            ClockTankCoursePattern::TankRange => {
                let roll: u8 = drill_rng.random_range(0..10);
                if roll < 3 {
                    // ~30% HoldFirePatrol: move-only, no fire target.
                    let dist = drill_rng.random_range(12.0..=22.0);
                    let go_back = drill_rng.random_range(0..10) < 3;
                    let digits = drill_rng.random_range(0..2) == 0;
                    (true, VISIT_TICKS, false, go_back, dist, digits)
                } else {
                    // ~70% ArmedCover: ceasefire (1.5-4.0s) + live target,
                    // 75% with real standing Clock digits, 25% open hills.
                    let cf: u64 = drill_rng.random_range(90..=240);
                    let staging = drill_rng.random_range(0..2) == 0;
                    let dist = drill_rng.random_range(6.0..=12.0);
                    let go_back = drill_rng.random_range(0..2) == 0;
                    let digits = drill_rng.random_range(0..4) != 0;
                    (false, cf, staging, go_back, dist, digits)
                }
            }
            ClockTankCoursePattern::TankDigits | ClockTankCoursePattern::TankDuel => {
                (false, 0, false, false, 0.0, true)
            }
        };

        let font = if with_digits {
            ClockFont::ALL[rng.random_range(0..ClockFont::ALL.len())]
        } else {
            ClockFont::Classic
        };
        let hour: u8 = rng.random_range(1..=12);
        let minute: u8 = rng.random_range(0..60);
        let reading = ClockReading::new(hour, minute, 0).expect("valid seeded reading");

        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: case.aspect_ratio(),
                event_profile: ClockEventProfile::Off,
                lamps: ClockLampMode::Steady,
                fonts: ClockFontSettings {
                    selected: font,
                    rotate: false,
                    ..Default::default()
                },
                ..Default::default()
            },
            case.seed ^ 0x5441_4e4b_434c_4b31,
        );
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(reading)],
            Duration::ZERO,
        );

        let own_slot = usize::from(case.entrance_right);
        let enemy_slot = 1 - own_slot;
        let shape = if case.seed & 1 == 0 {
            GrainShape::Round
        } else {
            GrainShape::Hexagon
        };
        let (enemy_policy, enemy_dodge) = match case.pattern {
            ClockTankCoursePattern::TankRange => (CpuPolicy::Sweep, false),
            ClockTankCoursePattern::TankDigits => {
                if (case.seed >> 1) & 1 == 0 {
                    (CpuPolicy::Sweep, false)
                } else {
                    (CpuPolicy::Reactive, false)
                }
            }
            ClockTankCoursePattern::TankDuel => {
                if (case.seed >> 1) & 1 == 0 {
                    (CpuPolicy::Reactive, true)
                } else {
                    (CpuPolicy::Plotted, true)
                }
            }
        };
        let mut cpu_policy = [CpuPolicy::Sweep; 2];
        cpu_policy[enemy_slot] = enemy_policy;
        let mut cpu_dodging = [false; 2];
        cpu_dodging[enemy_slot] = enemy_dodge;
        let config = ScorchedConfig {
            shape,
            max_grains: MAX_GRAINS,
            demo: true,
            cpu_dodging,
            cpu_driving: true,
            cpu_policy,
            cpu_range: RANGE,
            first_to_fire: (case.seed / 3 % 2) as usize,
            slumping: true,
            cohesion: BankStrength::Weak,
            ..Default::default()
        };

        state
            .start_training_tanks(case.seed, config, with_digits)
            .map_err(|_| "failed to start training tanks event")?;

        // Bind external controls immediately so CPU logic never moves our slot
        // (nor an external neural opponent or the stationary T0 range dummy).
        {
            let event = tanks_event_mut(&mut state).ok_or("tanks event missing")?;
            event
                .duel
                .set_external_seat(own_slot, Some(SeatControls::default()));
            if opponent == TankOpponentDriver::External
                || case.pattern == ClockTankCoursePattern::TankRange
            {
                event
                    .duel
                    .set_external_seat(enemy_slot, Some(SeatControls::default()));
            }
            event.duel.set_driving(false);
            event.duel.set_firing(false);
        }

        // Settle both sprung tanks onto their seeded hills before combat starts.
        for _ in 0..SETTLE_LIMIT_TICKS {
            ClockScenario::step(&mut state, &[], TICK);
            let settled = {
                let world = state.arena.held(OWNER).ok_or("tanks arena unavailable")?;
                let event = tanks_event(&state).ok_or("tanks event missing")?;
                let scale = event.duel.placement().scale;
                event.duel.tanks(world).iter().all(|t| {
                    t.supported
                        && t.health > 0.0
                        && libm::cosf(t.motion.angle) > 0.7
                        && t.motion.linear_velocity.length() < 0.6 * scale
                })
            };
            if settled {
                break;
            }
        }

        // Open combat cleanly at tick 0 of the training visit.
        {
            let event = tanks_event_mut(&mut state).ok_or("tanks event missing")?;
            event.duel.set_driving(true);
            event.duel.set_firing(true);
            event.duel.reset_reload(own_slot);
            if opponent == TankOpponentDriver::External
                || case.pattern != ClockTankCoursePattern::TankRange
            {
                event.duel.reset_reload(enemy_slot);
            }
            event.combat_ticks = 0;
            event.fire_opened = Some(0);
        }
        let (initial_dist, own_start_health, enemy_start_health, drill) = {
            let world = state.arena.held(OWNER).ok_or("tanks arena unavailable")?;
            let event = tanks_event(&state).ok_or("tanks event missing")?;
            let scale = event.duel.placement().scale;
            let tanks = event.duel.tanks(world);
            let own = tanks[own_slot];
            let enemy = tanks[enemy_slot];
            let dist = (enemy.motion.position - own.motion.position)
                .length()
                .max(20.0);
            let drill = match case.pattern {
                ClockTankCoursePattern::TankRange if is_patrol_drill => {
                    let goal = pick_hill_goal(
                        world,
                        &state,
                        event,
                        own.body.entity,
                        enemy.body.entity,
                        own.motion.position,
                        enemy.motion.position,
                        move_dist * scale,
                        patrol_go_back,
                    );
                    let goal_dist = (goal - own.motion.position).length().max(4.0 * scale);
                    RangeDrill::HoldFirePatrol {
                        goal,
                        initial_dist: goal_dist,
                        min_dist: goal_dist,
                    }
                }
                ClockTankCoursePattern::TankRange => {
                    let staging_goal = want_staging.then(|| {
                        pick_hill_goal(
                            world,
                            &state,
                            event,
                            own.body.entity,
                            enemy.body.entity,
                            own.motion.position,
                            enemy.motion.position,
                            move_dist * scale,
                            patrol_go_back,
                        )
                    });
                    RangeDrill::ArmedCover {
                        ceasefire_ticks,
                        staging_goal,
                    }
                }
                ClockTankCoursePattern::TankDigits | ClockTankCoursePattern::TankDuel => {
                    RangeDrill::Combat
                }
            };
            (dist, own.health.max(1.0), enemy.health.max(1.0), drill)
        };

        Ok(Self {
            case,
            driver,
            opponent,
            drill,
            state,
            own_slot,
            enemy_slot,
            tick: 0,
            initial_dist,
            own_start_health,
            enemy_start_health,
            last_own_health: own_start_health,
            last_enemy_health: enemy_start_health,
            own_damage_dealt: 0.0,
            self_damage_taken: 0.0,
            self_killed: false,
            own_digit_hit_tick: None,
            enemy_digit_hit_tick: None,
            last_own_shots: 0,
            last_enemy_shots: 0,
            unauthorized_shots: 0,
            last_shot_tick: None,
            took_hit_tick: None,
            enemy_last_shot_tick: None,
            enemy_took_hit_tick: None,
            min_shell_dist: initial_dist,
            hits_landed: 0,
            best_progress_milli: 0,
            prev_controls: TankControls::default(),
            enemy_prev_controls: TankControls::default(),
            outcome: None,
            script_solution: None,
            script_replan_tick: 0,
            script_dodge_until: 0,
            script_dodge_dir: 1.0,
        })
    }

    pub fn case(&self) -> TankCase {
        self.case
    }

    pub fn opponent_driver(&self) -> TankOpponentDriver {
        self.opponent
    }

    pub fn controls_active(&self) -> bool {
        self.outcome.is_none()
    }

    pub fn has_fire_target(&self) -> bool {
        match self.drill {
            RangeDrill::Combat => true,
            RangeDrill::ArmedCover {
                ceasefire_ticks, ..
            } => self.tick >= ceasefire_ticks,
            RangeDrill::HoldFirePatrol { .. } => false,
        }
    }

    pub fn active_move_goal(&self) -> Option<Vec2> {
        match self.drill {
            RangeDrill::Combat => None,
            RangeDrill::ArmedCover {
                ceasefire_ticks,
                staging_goal,
            } => (self.tick < ceasefire_ticks)
                .then_some(staging_goal)
                .flatten(),
            RangeDrill::HoldFirePatrol { goal, .. } => Some(goal),
        }
    }

    pub fn unauthorized_shots(&self) -> u32 {
        self.unauthorized_shots
    }

    pub fn self_killed(&self) -> bool {
        self.self_killed
    }

    pub fn shared_sensor(&self) -> Result<Arc<PolarSensor>, &'static str> {
        let scale = tanks_event(&self.state)
            .map(|e| e.duel.placement().scale)
            .unwrap_or(1.0);
        PolarSensor::shared_for_body_length(TANK_BODY_LENGTH * scale)
    }

    pub fn observation_into(
        &self,
        sensor: &PolarSensor,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let world = self
            .state
            .arena
            .held(OWNER)
            .ok_or("tanks arena unavailable")?;
        let event = tanks_event(&self.state).ok_or("tanks event missing")?;
        let tanks = event.duel.tanks(world);
        let enemy = tanks[self.enemy_slot];
        let enemy_ctrl = event.duel.tank_control_state(self.enemy_slot);
        let fire_target = (self.has_fire_target() && enemy.present && enemy.health > 0.0)
            .then_some(TankTargetMarker {
                body: enemy.body,
                health_fraction: enemy_ctrl.health_fraction,
            });
        let orders = TankOrders {
            move_goal: self.active_move_goal(),
            fire_targets: fire_target.as_slice(),
            fire_point: None,
        };
        let remaining_seconds = VISIT_TICKS.saturating_sub(self.tick) as f32 * DT;
        let last_shot_ticks_ago = self
            .last_shot_tick
            .map_or(300, |t| self.tick.saturating_sub(t));
        let took_hit_ticks_ago = self
            .took_hit_tick
            .map_or(180, |t| self.tick.saturating_sub(t));
        observe_tank_into(
            world,
            &event.duel,
            self.own_slot,
            orders,
            remaining_seconds,
            self.prev_controls,
            last_shot_ticks_ago,
            took_hit_ticks_ago,
            sensor,
            out,
        )
    }

    /// Observation from the opposing seat (`enemy_slot`), used for head-to-head
    /// neural-vs-neural self-play duels.
    pub fn enemy_observation_into(
        &self,
        sensor: &PolarSensor,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let world = self
            .state
            .arena
            .held(OWNER)
            .ok_or("tanks arena unavailable")?;
        let event = tanks_event(&self.state).ok_or("tanks event missing")?;
        let tanks = event.duel.tanks(world);
        let own = tanks[self.own_slot];
        let own_ctrl = event.duel.tank_control_state(self.own_slot);
        let fire_target = (own.present && own.health > 0.0).then_some(TankTargetMarker {
            body: own.body,
            health_fraction: own_ctrl.health_fraction,
        });
        let orders = TankOrders {
            move_goal: None,
            fire_targets: fire_target.as_slice(),
            fire_point: None,
        };
        let remaining_seconds = VISIT_TICKS.saturating_sub(self.tick) as f32 * DT;
        let last_shot_ticks_ago = self
            .enemy_last_shot_tick
            .map_or(300, |t| self.tick.saturating_sub(t));
        let took_hit_ticks_ago = self
            .enemy_took_hit_tick
            .map_or(180, |t| self.tick.saturating_sub(t));
        observe_tank_into(
            world,
            &event.duel,
            self.enemy_slot,
            orders,
            remaining_seconds,
            self.enemy_prev_controls,
            last_shot_ticks_ago,
            took_hit_ticks_ago,
            sensor,
            out,
        )
    }

    pub fn step(&mut self, external_controls: TankControls) -> DuckProgress {
        self.step_pair(external_controls, TankControls::default())
    }

    pub fn step_pair(
        &mut self,
        external_controls: TankControls,
        enemy_controls: TankControls,
    ) -> DuckProgress {
        if self.outcome.is_some() {
            return self.progress();
        }
        let fire_authorized_at_step = self.has_fire_target();
        let controls = match self.driver {
            TankDriver::External => external_controls,
            TankDriver::Scripted => self.scripted_controls(),
        };
        self.prev_controls = controls;
        if let Some(event) = tanks_event_mut(&mut self.state) {
            event
                .duel
                .set_external_seat(self.own_slot, Some(SeatControls::from(controls)));
            if self.opponent == TankOpponentDriver::External {
                self.enemy_prev_controls = enemy_controls;
                event
                    .duel
                    .set_external_seat(self.enemy_slot, Some(SeatControls::from(enemy_controls)));
            } else if self.case.pattern == ClockTankCoursePattern::TankRange {
                event
                    .duel
                    .set_external_seat(self.enemy_slot, Some(SeatControls::default()));
            }
        }
        ClockScenario::step(&mut self.state, &[], TICK);
        self.tick += 1;
        self.update_progress(fire_authorized_at_step);
        if self.outcome.is_none() && self.tick >= VISIT_TICKS {
            self.outcome = Some(ClockDuckOutcome::TimedOut);
        }
        self.progress()
    }

    fn update_progress(&mut self, fire_authorized_at_step: bool) {
        let Some(world) = self.state.arena.held(OWNER) else {
            return;
        };
        let Some(event) = tanks_event(&self.state) else {
            return;
        };
        let scale = event.duel.placement().scale;
        let tanks = event.duel.tanks(world);
        let own = tanks[self.own_slot];
        let enemy = tanks[self.enemy_slot];
        let own_entity = own.body.entity;
        let enemy_entity = enemy.body.entity;
        let enemy_pos = enemy.motion.position;

        if own.shots > self.last_own_shots {
            let fired = (own.shots - self.last_own_shots) as u32;
            self.last_own_shots = own.shots;
            self.last_shot_tick = Some(self.tick);
            if !fire_authorized_at_step {
                self.unauthorized_shots = self.unauthorized_shots.saturating_add(fired);
            }
        }
        if enemy.shots > self.last_enemy_shots {
            self.last_enemy_shots = enemy.shots;
            self.enemy_last_shot_tick = Some(self.tick);
        }

        // Attribute shell impacts & digit strikes strictly by firing owner.
        let mut own_shell_to_enemy = 0.0_f32;
        let mut own_shell_to_self = 0.0_f32;
        let mut enemy_shell_to_enemy = 0.0_f32;
        let mut enemy_shell_to_own = 0.0_f32;
        for impact in event.duel.impacts() {
            let hit_digits = impact.collider.entity == super::digits::BODY
                || impact
                    .intercepted
                    .iter()
                    .any(|(b, e)| b.entity == super::digits::BODY && *e > 0.5);
            if impact.source.owner == own_entity {
                own_shell_to_enemy += impact.absorbed[self.enemy_slot];
                own_shell_to_self += impact.absorbed[self.own_slot];
                if hit_digits {
                    self.own_digit_hit_tick = Some(self.tick);
                }
            } else if impact.source.owner == enemy_entity {
                enemy_shell_to_enemy += impact.absorbed[self.enemy_slot];
                enemy_shell_to_own += impact.absorbed[self.own_slot];
                if hit_digits {
                    self.enemy_digit_hit_tick = Some(self.tick);
                }
            }
        }

        let own_drop = (self.last_own_health - own.health).max(0.0);
        let enemy_drop = (self.last_enemy_health - enemy.health).max(0.0);
        if own_drop > 0.5 {
            self.took_hit_tick = Some(self.tick);
            if own_shell_to_self > 0.5 {
                let share = own_shell_to_self / (own_shell_to_self + enemy_shell_to_own).max(1e-5);
                self.self_damage_taken += own_drop * share;
            }
        }
        if enemy_drop > 0.5 {
            self.enemy_took_hit_tick = Some(self.tick);
            if own_shell_to_enemy > 0.5 {
                let share =
                    own_shell_to_enemy / (own_shell_to_enemy + enemy_shell_to_enemy).max(1e-5);
                let credited = enemy_drop * share;
                if self.unauthorized_shots == 0 {
                    self.own_damage_dealt += credited;
                    self.hits_landed = self.hits_landed.saturating_add(1);
                }
            } else if enemy_shell_to_enemy <= 0.5 {
                // Indirect damage (e.g. a falling Clock digit block knocked loose
                // by our shell). Credit only when we struck the digits recently
                // and more recently than the enemy.
                let own_caused_digit = self.own_digit_hit_tick.is_some_and(|t| {
                    self.tick.saturating_sub(t) <= DIGIT_CREDIT_WINDOW_TICKS
                        && self.enemy_digit_hit_tick.is_none_or(|et| t >= et)
                });
                if own_caused_digit && self.unauthorized_shots == 0 {
                    self.own_damage_dealt += enemy_drop;
                    self.hits_landed = self.hits_landed.saturating_add(1);
                }
            }
        }
        self.last_own_health = own.health;
        self.last_enemy_health = enemy.health;

        // Check own death first, stripping suicidal credit if own shell caused it.
        if own.health <= 0.0 || !own.present {
            self.self_killed = own_shell_to_self > 0.5
                || self.self_damage_taken >= SELF_KILL_DAMAGE_FRACTION * self.own_start_health;
            if self.self_killed {
                self.own_damage_dealt = 0.0;
                self.hits_landed = 0;
                self.min_shell_dist = self.initial_dist;
                self.best_progress_milli = 0;
            }
            self.outcome = Some(ClockDuckOutcome::Fell);
            return;
        }

        // Branch scoring by drill type.
        if let RangeDrill::HoldFirePatrol {
            goal,
            initial_dist,
            ref mut min_dist,
        } = self.drill
        {
            let dist = (own.motion.position - goal).length();
            if dist < *min_dist {
                *min_dist = dist;
            }
            let approach = (1.0 - *min_dist / initial_dist).clamp(0.0, 1.0);
            if self.unauthorized_shots == 0 {
                if dist <= HOLD_FIRE_PATROL_ARRIVAL_RADIUS * scale {
                    self.outcome = Some(ClockDuckOutcome::Exited);
                    self.best_progress_milli = 1000;
                    return;
                }
                let progress_milli = (100.0 + approach * 899.0).round() as u32;
                self.best_progress_milli = self.best_progress_milli.max(progress_milli.min(999));
            } else {
                let penalized =
                    ((approach * 99.0) / (1.0 + self.unauthorized_shots as f32)).round() as u32;
                self.best_progress_milli = penalized.min(99);
            }
            return;
        }

        // Combat / ArmedCover: track closest approach of authorized shells only.
        if self.unauthorized_shots == 0 && fire_authorized_at_step {
            for shell in event.duel.shells() {
                if shell.source.owner == own_entity {
                    let d = (shell.position - enemy_pos).length();
                    if d < self.min_shell_dist {
                        self.min_shell_dist = d;
                    }
                }
            }
            for impact in event.duel.impacts() {
                if impact.source.owner == own_entity {
                    let d = (impact.point - enemy_pos).length();
                    if d < self.min_shell_dist {
                        self.min_shell_dist = d;
                    }
                }
            }
        }

        let damage_pct = (self.own_damage_dealt / self.enemy_start_health).clamp(0.0, 1.0);
        let approach = (1.0 - self.min_shell_dist / self.initial_dist).clamp(0.0, 1.0);
        if self.unauthorized_shots == 0 {
            let ceasefire_base = match self.drill {
                RangeDrill::ArmedCover {
                    ceasefire_ticks, ..
                } if self.tick >= ceasefire_ticks => 100.0,
                _ => 0.0,
            };
            let span = 999.0 - ceasefire_base;
            let combat_frac = approach * 0.60 + damage_pct * 0.40;
            let progress_milli = (ceasefire_base + combat_frac * span).round() as u32;
            self.best_progress_milli = self.best_progress_milli.max(progress_milli.min(999));
        } else {
            self.own_damage_dealt = 0.0;
            self.hits_landed = 0;
            self.best_progress_milli =
                (self.best_progress_milli / (1 + self.unauthorized_shots)).min(99);
        }

        if enemy.health <= 0.0 || !enemy.present {
            let earned_kill = self.unauthorized_shots == 0
                && (self.own_damage_dealt >= MIN_KILL_DAMAGE || self.hits_landed > 0);
            if earned_kill {
                self.outcome = Some(ClockDuckOutcome::Exited);
                self.best_progress_milli = 1000;
            } else {
                // Enemy self-destructed with zero own damage (or ceasefire was
                // violated): end cleanly without awarding a free kill.
                self.outcome = Some(ClockDuckOutcome::TimedOut);
            }
        }
    }

    pub fn progress(&self) -> DuckProgress {
        let scale = tanks_event(&self.state)
            .map(|e| e.duel.placement().scale)
            .unwrap_or(1.0);
        if let RangeDrill::HoldFirePatrol {
            initial_dist,
            min_dist,
            ..
        } = self.drill
        {
            let approach = (1.0 - min_dist / initial_dist).clamp(0.0, 1.0);
            let disciplined = self.unauthorized_shots == 0 && !self.self_killed;
            let chunks = if disciplined {
                (approach * 3.0).floor() as u32
            } else {
                0
            };
            return DuckProgress {
                tick: self.tick,
                crossings: chunks.min(3),
                crossing_milli: self.best_progress_milli,
                cleared: 0,
                crossing_cleared: 0,
                gap_reached: disciplined && min_dist <= HOLD_FIRE_PATROL_NEAR_RADIUS * scale,
                landings: 0,
                outcome: self.outcome,
                portal_course: true,
            };
        }
        let disciplined = self.unauthorized_shots == 0 && !self.self_killed;
        let damage_pct = if disciplined {
            (self.own_damage_dealt / self.enemy_start_health).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let damage_chunks = (damage_pct * 4.0).floor() as u32;
        let hits = if disciplined { self.hits_landed } else { 0 };
        DuckProgress {
            tick: self.tick,
            crossings: damage_chunks.min(4),
            crossing_milli: self.best_progress_milli,
            cleared: hits,
            crossing_cleared: hits,
            gap_reached: disciplined && self.min_shell_dist <= NEAR_MISS_RADIUS * scale,
            landings: hits,
            outcome: self.outcome,
            portal_course: true,
        }
    }

    pub fn tick_sample(&self) -> Option<TankTickSample> {
        let world = self.state.arena.held(OWNER)?;
        let event = tanks_event(&self.state)?;
        let tanks = event.duel.tanks(world);
        let own = tanks[self.own_slot];
        let enemy = tanks[self.enemy_slot];
        let ctrl = event.duel.tank_control_state(self.own_slot);
        Some(TankTickSample {
            position: own.motion.position,
            velocity: own.motion.linear_velocity,
            enemy_position: enemy.motion.position,
            move_goal: self.active_move_goal(),
            has_fire_target: self.has_fire_target(),
            elevation: ctrl.elevation,
            facing: ctrl.facing,
            power_fraction: ctrl.power_fraction,
            reload_ready: ctrl.reload_ready,
            own_health: own.health,
            enemy_health: enemy.health,
            own_shots: own.shots,
            unauthorized_shots: self.unauthorized_shots,
            hits_landed: self.hits_landed,
            supported: own.supported,
        })
    }

    /// Renders the real Clock Tanks scene with a compact cyan chevron over the
    /// trained tank and clean health bars over both tanks so mirrored left/right
    /// training duels read clearly at a glance.
    pub fn render_frame(&self) -> RenderFrame {
        let mut frame = ClockScenario::render_frame(&self.state);
        let Some(world) = self.state.arena.held(OWNER) else {
            return frame;
        };
        let Some(event) = tanks_event(&self.state) else {
            return frame;
        };
        let scale = event.duel.placement().scale;
        let tanks = event.duel.tanks(world);
        for (slot, t) in tanks.iter().enumerate() {
            if !t.present || t.health <= 0.0 {
                continue;
            }
            let is_own = slot == self.own_slot;
            let bar_w = 4.6 * scale;
            let bar_h = 0.55 * scale;
            let bar_y = t.motion.position.y + 3.4 * scale;
            let frac = (t.health / engine_rapier::tank::FULL_HEALTH).clamp(0.0, 1.0);
            let x0 = t.motion.position.x - bar_w * 0.5;
            // Background track
            frame.push_primitive(
                95,
                RenderPrimitive::Polygon(RenderPolygon {
                    points: vec![
                        RenderPoint::new(x0, bar_y),
                        RenderPoint::new(x0 + bar_w, bar_y),
                        RenderPoint::new(x0 + bar_w, bar_y + bar_h),
                        RenderPoint::new(x0, bar_y + bar_h),
                    ],
                    fill: Some(Fill::new(RenderColor::rgba(0.05, 0.07, 0.11, 0.78))),
                    stroke: Some(Stroke::new(
                        RenderColor::rgba(0.85, 0.92, 0.98, 0.45),
                        0.12 * scale,
                    )),
                }),
            );
            // Health fill (muted slate when enemy is not a live fire target).
            let fill_color = if is_own {
                RenderColor::rgba(0.28, 0.94, 0.76, 0.95)
            } else if self.has_fire_target() {
                RenderColor::rgba(0.98, 0.45, 0.30, 0.95)
            } else {
                RenderColor::rgba(0.55, 0.62, 0.70, 0.72)
            };
            let fw = bar_w * frac;
            if fw > 0.02 {
                frame.push_primitive(
                    96,
                    RenderPrimitive::Polygon(RenderPolygon {
                        points: vec![
                            RenderPoint::new(x0, bar_y),
                            RenderPoint::new(x0 + fw, bar_y),
                            RenderPoint::new(x0 + fw, bar_y + bar_h),
                            RenderPoint::new(x0, bar_y + bar_h),
                        ],
                        fill: Some(Fill::new(fill_color)),
                        stroke: None,
                    }),
                );
            }
            // Pointer chevron over the trained tank (cyan normal, amber on
            // ceasefire/hold-fire violation) and magenta over an external
            // neural-vs-neural opponent.
            if is_own || self.opponent == TankOpponentDriver::External {
                let cx = t.motion.position.x;
                let tip_y = bar_y + bar_h + 0.45 * scale;
                let top_y = tip_y + 1.2 * scale;
                let hw = 0.95 * scale;
                let chevron_color = if is_own {
                    if self.unauthorized_shots > 0 {
                        RenderColor::rgba(1.0, 0.68, 0.16, 0.98)
                    } else {
                        RenderColor::rgba(0.32, 0.92, 1.0, 0.95)
                    }
                } else {
                    RenderColor::rgba(0.96, 0.36, 0.92, 0.95)
                };
                frame.push_primitive(
                    96,
                    RenderPrimitive::Polygon(RenderPolygon {
                        points: vec![
                            RenderPoint::new(cx, tip_y),
                            RenderPoint::new(cx - hw, top_y),
                            RenderPoint::new(cx + hw, top_y),
                        ],
                        fill: Some(Fill::new(chevron_color)),
                        stroke: None,
                    }),
                );
            }
        }
        // Gold diamond marker when a move-order waypoint is active.
        if let Some(goal) = self.active_move_goal() {
            let r = 1.45 * scale;
            let cy = goal.y + 1.6 * scale;
            frame.push_primitive(
                96,
                RenderPrimitive::Polygon(RenderPolygon {
                    points: vec![
                        RenderPoint::new(goal.x, cy + r),
                        RenderPoint::new(goal.x + r, cy),
                        RenderPoint::new(goal.x, cy - r),
                        RenderPoint::new(goal.x - r, cy),
                    ],
                    fill: Some(Fill::new(RenderColor::rgba(1.0, 0.84, 0.22, 0.88))),
                    stroke: Some(Stroke::new(
                        RenderColor::rgba(0.12, 0.09, 0.02, 0.92),
                        0.18 * scale,
                    )),
                }),
            );
        }
        frame
    }

    /// Reference artillery controller using ONLY ordinary `tank_controls_v1`
    /// actions (`drive_milli`, `aim_milli`, `power_milli`, `fire`). Obeys
    /// hold-fire / move orders when `!has_fire_target()`, solves analytical
    /// ballistics across unobstructed elevation arcs, blasts through
    /// obstructing digits when every arc is blocked, and evades incoming fire.
    fn scripted_controls(&mut self) -> TankControls {
        let Some(world) = self.state.arena.held(OWNER) else {
            return TankControls::default();
        };
        let Some(event) = tanks_event(&self.state) else {
            return TankControls::default();
        };
        let tanks = event.duel.tanks(world);
        let own = tanks[self.own_slot];
        let enemy = tanks[self.enemy_slot];
        if !own.present || !enemy.present {
            return TankControls::default();
        }
        let scale = event.duel.placement().scale;

        // Strictly hold fire when no fire target is authorized, and drive to
        // any active move-order waypoint.
        if !self.has_fire_target() {
            let drive_milli = self.active_move_goal().map_or(0, |goal| {
                let dx = goal.x - own.motion.position.x;
                if dx.abs() <= 0.75 * scale {
                    0
                } else {
                    ((dx / (2.5 * scale)).clamp(-1.0, 1.0) * 1000.0).round() as i16
                }
            });
            return TankControls {
                drive_milli,
                aim_milli: 0,
                power_milli: 0,
                fire: false,
            };
        }

        let ctrl = event.duel.tank_control_state(self.own_slot);
        let g = -world.gravity().y;

        // Trigger a short evasive move after taking a hit or when an enemy
        // shell is descending closely overhead in T1/T2.
        if self.case.pattern != ClockTankCoursePattern::TankRange
            && self.tick >= self.script_dodge_until
        {
            let recent_hit = self
                .took_hit_tick
                .is_some_and(|t| self.tick.saturating_sub(t) <= 6);
            let incoming_close = event.duel.shells().any(|shell| {
                shell.source.owner != own.body.entity
                    && shell.velocity.y < -2.0
                    && (shell.position.x - own.motion.position.x).abs() < 11.0 * scale
                    && shell.position.y > own.motion.position.y
                    && shell.position.y < own.motion.position.y + 26.0 * scale
            });
            if recent_hit || incoming_close {
                self.script_dodge_until = self.tick + 42;
                let edge_limit = event.duel.placement().terrain_width as f32 * 0.25 * scale - 10.0;
                // Prefer moving away from edge, alternating direction on hits.
                self.script_dodge_dir = if own.motion.position.x < -edge_limit {
                    1.0
                } else if own.motion.position.x > edge_limit {
                    -1.0
                } else if (self.tick / 40).is_multiple_of(2) {
                    -ctrl.facing
                } else {
                    ctrl.facing
                };
            }
        }

        let dodging = self.tick < self.script_dodge_until;
        let drive_milli = if dodging {
            (self.script_dodge_dir * 1000.0) as i16
        } else {
            0
        };

        // Recompute firing solution every 6 ticks or when none cached.
        if self.script_solution.is_none() || self.tick >= self.script_replan_tick {
            self.script_replan_tick = self.tick + 6;
            self.script_solution = plan_ballistic_arc(
                world,
                own.body.entity,
                enemy.body.entity,
                own.barrel[0],
                enemy.motion.position + Vec2::new(0.0, 0.55 * scale),
                enemy.motion.linear_velocity,
                ctrl.facing,
                ctrl.elevation,
                ctrl.speed,
                ctrl.min_power,
                ctrl.max_power,
                scale,
                g,
            );
        }

        let Some((target_elev, target_speed)) = self.script_solution else {
            return TankControls {
                drive_milli,
                aim_milli: 0,
                power_milli: 0,
                fire: false,
            };
        };

        let elev_err = target_elev - ctrl.elevation;
        let speed_err = target_speed - ctrl.speed;
        let max_elev_step = DT * 40.0_f32.to_radians();
        let max_speed_step = DT * 12.0;
        let aim = (elev_err / max_elev_step).clamp(-1.0, 1.0);
        let power = (speed_err / max_speed_step).clamp(-1.0, 1.0);
        let aim_milli = (aim * 1000.0).round() as i16;
        let power_milli = (power * 1000.0).round() as i16;

        let settled = !dodging && own.motion.linear_velocity.length() < 0.85 * scale;
        let aligned = elev_err.abs() <= 0.022 && speed_err.abs() <= 0.45;
        let fire = settled && aligned && ctrl.reload_ready;

        TankControls {
            drive_milli,
            aim_milli,
            power_milli,
            fire,
        }
    }
}

/// Evaluates candidate world-space elevation angles (`6°..=84°`), solving the
/// exact ballistic muzzle speed `v(theta)` and sweeping a physical round-radius
/// ball along the parabola to select the fastest unobstructed hit arc (or the
/// deepest digit-clearing arc when digits block every direct path).
#[allow(clippy::too_many_arguments)]
fn plan_ballistic_arc(
    world: &PhysicsWorld,
    own_entity: engine_rapier::world::PhysicsId,
    enemy_entity: engine_rapier::world::PhysicsId,
    pivot: Vec2,
    target: Vec2,
    enemy_velocity: Vec2,
    facing: f32,
    current_elev: f32,
    current_speed: f32,
    min_power: f32,
    max_power: f32,
    scale: f32,
    g: f32,
) -> Option<(f32, f32)> {
    // Sweep 6°..=84° in 2° increments so low under-face lanes and tight gaps
    // between standing Clock digits are discovered cleanly.
    let mut best_clean: Option<(f32, f32, f32)> = None;
    let mut best_blocked: Option<(f32, f32, f32)> = None;
    let sweep_radius = cannon::ROUND_RADIUS * 1.15 * scale;
    let shell_groups = CollisionGroups::new(SHELL, !(SCENERY | SHELL));

    for deg_i in (6..=84).step_by(2) {
        let deg = deg_i as f32;
        let theta = deg
            .to_radians()
            .clamp(cannon::MIN_ELEVATION, cannon::MAX_ELEVATION);
        let dir = cannon::direction(theta, facing, Vec2::Y);
        let muzzle = pivot + dir * (cannon::BARREL_LENGTH * scale);
        // Apply light bounded lead when enemy is actively driving.
        let base_dx = (target.x - muzzle.x) * facing;
        if base_dx <= 2.0 * scale {
            continue;
        }
        let cos_t = libm::cosf(theta);
        let sin_t = libm::sinf(theta);
        let tan_t = sin_t / cos_t;
        let base_denom = 2.0 * cos_t * cos_t * (base_dx * tan_t - (target.y - muzzle.y));
        if base_denom <= 1e-3 {
            continue;
        }
        let base_speed = libm::sqrtf((g * base_dx * base_dx) / base_denom) / scale;
        let est_flight_s = (base_dx / (base_speed * scale * cos_t).max(1e-3)).clamp(0.0, 4.5);
        let lead_x = (enemy_velocity.x * est_flight_s * 0.55).clamp(-5.0 * scale, 5.0 * scale);
        let aim_target = Vec2::new(target.x + lead_x, target.y);

        let dx = (aim_target.x - muzzle.x) * facing;
        if dx <= 2.0 * scale {
            continue;
        }
        // Compensate exact discrete symplectic-Euler gravity lag (-0.5 * g * DT * t)
        // so shallow and high arcs alike strike the enemy hull dead center.
        let dy = (aim_target.y - muzzle.y) + 0.5 * g * DT * est_flight_s;
        let denom = 2.0 * cos_t * cos_t * (dx * tan_t - dy);
        if denom <= 1e-3 {
            continue;
        }
        let speed = libm::sqrtf((g * dx * dx) / denom) / scale;
        if speed < min_power + 0.25 || speed > max_power - 0.25 {
            continue;
        }

        // First verify the barrel muzzle itself is clear using exact round radius.
        let barrel_vec = muzzle - pivot;
        if world
            .cast_ball(
                pivot,
                cannon::ROUND_RADIUS * scale,
                barrel_vec / barrel_vec.length().max(1e-5),
                BallCastOptions {
                    max_distance: barrel_vec.length(),
                    include_sensors: false,
                    collision_groups: shell_groups,
                    exclude_entity: Some(own_entity),
                },
            )
            .is_some()
        {
            continue;
        }

        // Trace symplectic-Euler parabola in 3-tick chunks with physical round radius.
        let mut pos = muzzle;
        let mut vel = dir * (speed * scale);
        let flight_ticks = ((dx / (speed * scale * cos_t).max(1e-3)) / DT).ceil() as usize + 12;
        let mut hit_enemy = false;
        let mut obstructed_dist = 0.0_f32;
        let mut obstructed = false;
        let step_ticks = 3usize;
        let mut elapsed = 0usize;
        while elapsed < flight_ticks.min(480) {
            let prev = pos;
            for _ in 0..step_ticks {
                vel.y -= g * DT;
                pos += vel * DT;
            }
            elapsed += step_ticks;
            let seg = pos - prev;
            let seg_len = seg.length();
            if seg_len <= 1e-5 {
                continue;
            }
            if let Some(hit) = world.cast_ball(
                prev,
                sweep_radius,
                seg / seg_len,
                BallCastOptions {
                    max_distance: seg_len,
                    include_sensors: false,
                    collision_groups: shell_groups,
                    exclude_entity: Some(own_entity),
                },
            ) {
                if hit.collider.entity == enemy_entity {
                    hit_enemy = true;
                } else {
                    obstructed = true;
                    obstructed_dist = (hit.point - muzzle).length();
                }
                break;
            }
            if (pos - aim_target).length() <= 1.25 * scale {
                hit_enemy = true;
                break;
            }
        }

        // Cost combines slew time from current turret state plus flight time so
        // fast, accurate arcs outshoot return fire in T1/T2.
        let slew_time = ((theta - current_elev).abs() / 40.0_f32.to_radians())
            .max((speed - current_speed).abs() / 12.0);
        let flight_time = elapsed as f32 * DT;
        let cost = slew_time + flight_time * 0.35;

        if hit_enemy && !obstructed {
            if best_clean.is_none_or(|(best_cost, _, _)| cost < best_cost) {
                best_clean = Some((cost, theta, speed));
            }
        } else if obstructed_dist >= 6.0 * scale
            && best_blocked.is_none_or(|(best_dist, _, _)| obstructed_dist > best_dist)
        {
            best_blocked = Some((obstructed_dist, theta, speed));
        }
    }

    best_clean
        .map(|(_, e, s)| (e, s))
        .or_else(|| best_blocked.map(|(_, e, s)| (e, s)))
}

#[allow(clippy::too_many_arguments)]
fn pick_hill_goal(
    world: &PhysicsWorld,
    state: &ClockState,
    event: &TanksEvent,
    own_entity: PhysicsId,
    enemy_entity: PhysicsId,
    own_pos: Vec2,
    enemy_pos: Vec2,
    desired_dist: f32,
    prefer_backward: bool,
) -> Vec2 {
    let layout = crate::layout::Layout::new(state.aspect_ratio());
    let place = event.duel.placement();
    let scale = place.scale;
    let drive_half = (place.terrain_width as f32 * 0.25 - 6.0).max(8.0) * scale;
    let min_x =
        (layout.bounds_min.x + layout.frame_width + 6.0 * scale).max(place.origin.x - drive_half);
    let max_x =
        (layout.bounds_max.x - layout.frame_width - 6.0 * scale).min(place.origin.x + drive_half);
    let toward_enemy = (enemy_pos.x - own_pos.x).signum();
    let room_behind = if toward_enemy > 0.0 {
        own_pos.x - min_x
    } else {
        max_x - own_pos.x
    };
    let dir = if prefer_backward && room_behind >= 10.0 * scale {
        -toward_enemy
    } else {
        toward_enemy
    };
    let mut goal_x = (own_pos.x + dir * desired_dist).clamp(min_x, max_x);
    let min_enemy_gap = 16.0 * scale;
    if (goal_x - enemy_pos.x).abs() < min_enemy_gap {
        goal_x = (enemy_pos.x - toward_enemy * min_enemy_gap).clamp(min_x, max_x);
    }
    let ray_top = (own_pos.y + 18.0 * scale).min(super::digits::bottom(layout) - 0.5 * scale);
    let ray_bottom = layout.floor_y - 2.0;
    let ground_y = find_hill_surface_y(
        world,
        goal_x,
        ray_top,
        ray_bottom,
        &[own_entity, enemy_entity, super::digits::BODY],
    )
    .unwrap_or(own_pos.y - 1.1 * scale);
    Vec2::new(goal_x, ground_y + 1.1 * scale)
}

fn find_hill_surface_y(
    world: &PhysicsWorld,
    x: f32,
    top: f32,
    bottom: f32,
    passed: &[PhysicsId],
) -> Option<f32> {
    if top <= bottom {
        return None;
    }
    let mut from = top;
    let groups = CollisionGroups::new(u32::MAX, !(SCENERY | SHELL));
    for _ in 0..2 * passed.len() + 2 {
        let hit = world.cast_ray(
            Vec2::new(x, from),
            Vec2::new(0.0, -1.0),
            RayCastOptions {
                max_distance: from - bottom,
                solid: false,
                collision_groups: groups,
                ..Default::default()
            },
        )?;
        if !passed.contains(&hit.collider.entity) {
            return Some(hit.point.y);
        }
        from = hit.point.y - 1e-3;
        if from <= bottom {
            return None;
        }
    }
    None
}

fn tanks_event(state: &ClockState) -> Option<&TanksEvent> {
    match state.active_event.as_ref()? {
        ActiveEvent::Tanks(event) => Some(event),
        _ => None,
    }
}

fn tanks_event_mut(state: &mut ClockState) -> Option<&mut TanksEvent> {
    match state.active_event.as_mut()? {
        ActiveEvent::Tanks(event) => Some(event),
        _ => None,
    }
}

impl ClockState {
    /// True while a live Clock Tanks event is active.
    pub fn has_tanks_event(&self) -> bool {
        tanks_event(self).is_some()
    }

    /// Seed identifying the currently active live Tanks event, if any.
    pub fn tanks_event_seed(&self) -> Option<u64> {
        tanks_event(self).map(|event| event.seed)
    }

    /// True while a live Tanks event is actively simulating tank combat
    /// (driving/fighting before a winner is decided).
    pub fn tanks_combat_active(&self) -> bool {
        tanks_event(self).is_some_and(|event| event.simulates_duel() && event.result.is_none())
    }

    /// Cached immutable polar sensor scaled to the active Tanks event's tanks.
    pub fn tank_polar_sensor_shared(&self) -> Result<Arc<PolarSensor>, &'static str> {
        let scale = tanks_event(self)
            .ok_or("no tanks event")?
            .duel
            .placement()
            .scale;
        PolarSensor::shared_for_body_length(TANK_BODY_LENGTH * scale)
    }

    /// Returns `(shots_fired, health)` for tank `slot` (0 or 1) in the active
    /// live Tanks event.
    pub fn tank_combat_telemetry(&self, slot: usize) -> Option<(u64, f32)> {
        if slot >= 2 {
            return None;
        }
        let world = self.arena.held(OWNER)?;
        let event = tanks_event(self)?;
        let tank = event.duel.tanks(world)[slot];
        Some((tank.shots, tank.health))
    }

    /// Lightweight linear velocities (m/s) for the two live Clock tanks.
    pub fn tank_scene_velocities(&self) -> [[f32; 2]; 2] {
        let Some(world) = self.arena.held(OWNER) else {
            return [[0.0; 2]; 2];
        };
        let Some(event) = tanks_event(self) else {
            return [[0.0; 2]; 2];
        };
        let tanks = event.duel.tanks(world);
        std::array::from_fn(|slot| {
            let body = tanks[slot].body;
            world
                .motion(body)
                .map_or([0.0, 0.0], |m| [m.linear_velocity.x, m.linear_velocity.y])
        })
    }

    /// Returns `(position, elevation_radians, facing)` for tank `slot` (0 or 1)
    /// in the active live Tanks event, matching the simulation's exact turret
    /// elevation and facing convention.
    pub fn tank_scene_pose(&self, slot: usize) -> Option<(Vec2, f32, f32)> {
        if slot >= 2 {
            return None;
        }
        let world = self.arena.held(OWNER)?;
        let event = tanks_event(self)?;
        let tank = event.duel.tanks(world)[slot];
        if !tank.present || tank.health <= 0.0 {
            return None;
        }
        let ctrl = event.duel.tank_control_state(slot);
        Some((tank.motion.position, ctrl.elevation, ctrl.facing))
    }

    /// Populates a `tank_polar_v3` observation for live Clock tank `slot` (0 or 1),
    /// targeting the opposing alive tank while obeying live Clock physics.
    pub fn tank_polar_observation_into(
        &self,
        slot: usize,
        sensor: &PolarSensor,
        prev_controls: TankControls,
        last_shot_ticks_ago: u64,
        took_hit_ticks_ago: u64,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        self.tank_polar_observation_with_orders_into(
            slot,
            sensor,
            prev_controls,
            last_shot_ticks_ago,
            took_hit_ticks_ago,
            None,
            true,
            None,
            out,
        )
    }

    /// Populates a `tank_polar_v3` observation for live Clock tank `slot` (0 or 1)
    /// with optional executive move goal, weapons-free gating, and an explicit
    /// world-space fire point (defaults to the opposing alive tank when `None`).
    #[allow(clippy::too_many_arguments)]
    pub fn tank_polar_observation_with_orders_into(
        &self,
        slot: usize,
        sensor: &PolarSensor,
        prev_controls: TankControls,
        last_shot_ticks_ago: u64,
        took_hit_ticks_ago: u64,
        move_goal: Option<Vec2>,
        weapons_free: bool,
        fire_point_override: Option<Vec2>,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        if slot >= 2 {
            return Err("invalid tank slot");
        }
        let world = self.arena.held(OWNER).ok_or("tanks arena unavailable")?;
        let event = tanks_event(self).ok_or("no tanks event")?;
        let enemy_slot = 1 - slot;
        let tanks = event.duel.tanks(world);
        let enemy = tanks[enemy_slot];
        let enemy_ctrl = event.duel.tank_control_state(enemy_slot);
        let use_enemy_body = weapons_free
            && enemy.present
            && enemy.health > 0.0
            && fire_point_override
                .is_none_or(|pt| (pt - enemy.motion.position).length_squared() <= 4.0);
        let fire_target = use_enemy_body.then_some(TankTargetMarker {
            body: enemy.body,
            health_fraction: enemy_ctrl.health_fraction,
        });
        let fire_point = (weapons_free && !use_enemy_body)
            .then_some(fire_point_override)
            .flatten();
        let orders = TankOrders {
            move_goal,
            fire_targets: fire_target.as_slice(),
            fire_point,
        };
        let remaining_seconds = VISIT_TICKS.saturating_sub(event.combat_ticks) as f32 * DT;
        observe_tank_into(
            world,
            &event.duel,
            slot,
            orders,
            remaining_seconds,
            prev_controls,
            last_shot_ticks_ago,
            took_hit_ticks_ago,
            sensor,
            out,
        )
    }

    /// Applies continuous `tank_controls_v1` to live Clock tank `slot` (0 or 1),
    /// or `None` to return that seat to the native scripted Scorched Earth AI.
    pub fn set_brain_tank_controls(&mut self, slot: usize, controls: Option<TankControls>) -> bool {
        if slot >= 2 {
            return false;
        }
        let Some(event) = tanks_event_mut(self) else {
            return false;
        };
        event
            .duel
            .set_external_seat(slot, controls.map(SeatControls::from));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_solid_contacts_reach_the_tires_and_a_wall_is_not_ground() {
        use engine_rapier::world::{
            BodyKind, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec,
        };
        let case = TankCase::seeded(42, ClockTankCoursePattern::TankRange, false);
        let mut ep = TankEpisode::new(case, TankDriver::External).unwrap();
        let sensor = ep.shared_sensor().unwrap();
        let slot = ep.own_slot;
        let duel = &tanks_event(&ep.state).unwrap().duel;
        let bodies: Vec<_> = duel.tank_bodies(slot).collect();
        let gear = duel
            .running_gear(ep.state.arena.held(OWNER).unwrap(), slot)
            .unwrap();
        let lift = Vec2::Y * (6. * duel.placement().scale);
        let r = gear.wheel_radius;
        let world = ep.state.arena.held_mut(OWNER).unwrap();
        for body in &bodies {
            let m = world.motion(*body).unwrap();
            world.set_pose(*body, m.position + lift, m.angle, true);
            world.set_velocity(*body, Vec2::ZERO, 0., true);
        }
        // Left tire overlaps a layer like Clock soil, right touches a wall
        // whose normal has a tiny upward component.
        for (i, offset, angle) in [(0, -Vec2::Y, 0.), (1, Vec2::X, -0.0001)] {
            let id = PhysicsId::new(9_000_000 + i as u64);
            let collider = ColliderId::new(id, ColliderRole::PRIMARY, 0);
            let mut block = ColliderSpec::cuboid(collider, 0.25 * r, 0.25 * r);
            if i == 0 {
                block.solver_groups = CollisionGroups::NONE;
            }
            assert!(world.insert_body(
                BodyId::new(id, BodyRole::PRIMARY),
                BodySpec {
                    kind: BodyKind::Fixed,
                    position: gear.wheels[i].position + lift + offset * (1.23 * r),
                    angle,
                    ..Default::default()
                },
                &[block],
            ));
        }
        world.step(DT);
        let tire = |i: usize| {
            world
                .collider_ids()
                .find(|&id| world.collider_body(id) == Some(bodies[i + 1]))
                .unwrap()
        };
        assert!(
            world
                .surface_contacts(tire(0))
                .any(|c| !c.impulses_enabled && c.normal.y > 0.9)
        );
        assert!(
            world
                .surface_contacts(tire(1))
                .any(|c| c.impulses_enabled && c.normal.y > 0. && c.normal.y < 1e-3)
        );
        let mut obs = CreatureObservation::default();
        ep.observation_into(&sensor, &mut obs).unwrap();
        assert_eq!(obs.tank_extras[14..], [0., 1.]);
        assert_eq!(obs.self_goal[18], 0.);
        let duel = &tanks_event(&ep.state).unwrap().duel;
        assert!(!duel.tanks(ep.state.arena.held(OWNER).unwrap())[slot].supported);
    }

    #[test]
    fn a_pilot_senses_pitch_and_each_tire_even_outside_firing_stance() {
        for (wheel, angle) in [(0, 52_f32.to_radians()), (1, -52_f32.to_radians())] {
            let case = TankCase::seeded(42, ClockTankCoursePattern::TankRange, false);
            let mut ep = TankEpisode::new(case, TankDriver::External).unwrap();
            let sensor = ep.shared_sensor().unwrap();
            let slot = ep.own_slot;
            let event = tanks_event(&ep.state).unwrap();
            let bodies: Vec<_> = event.duel.tank_bodies(slot).collect();
            let scale = event.duel.placement().scale;
            // Pivot the whole sprung assembly around one tire, then let the
            // contact solver refresh the wheel manifolds before observing.
            let world = ep.state.arena.held_mut(OWNER).unwrap();
            let pivot = world.motion(bodies[wheel + 1]).unwrap().position;
            let turn = angle - world.motion(bodies[0]).unwrap().angle;
            for &body in &bodies {
                let m = world.motion(body).unwrap();
                let position = pivot + (m.position - pivot).rotate_radians(turn);
                world.set_pose(body, position, m.angle + turn, true);
                world.set_velocity(body, Vec2::ZERO, 0., true);
            }
            ep.step(TankControls::default());
            let mut obs = CreatureObservation::default();
            ep.observation_into(&sensor, &mut obs).unwrap();
            let world = ep.state.arena.held(OWNER).unwrap();
            let tank = tanks_event(&ep.state).unwrap().duel.tanks(world)[slot];
            assert!(!tank.supported);
            let (sin, cos) = libm::sincosf(tank.motion.angle);
            assert_eq!(&obs.tank_extras[12..14], &[sin, cos]);
            assert_eq!(obs.tank_extras[14 + wheel], 1.);
            assert_eq!(obs.tank_extras[14 + (1 - wheel)], 0.);
            assert_eq!(obs.self_goal[18], 1.);

            let world = ep.state.arena.held_mut(OWNER).unwrap();
            for body in bodies {
                let m = world.motion(body).unwrap();
                world.set_pose(body, m.position + Vec2::Y * (6. * scale), m.angle, true);
            }
            ep.step(TankControls::default());
            ep.observation_into(&sensor, &mut obs).unwrap();
            assert_eq!(&obs.tank_extras[14..], &[0., 0.]);
            assert_eq!(obs.self_goal[18], 0.);
        }
    }

    #[test]
    fn tank_observation_is_finite_and_renders_cleanly() {
        for pattern in [
            ClockTankCoursePattern::TankRange,
            ClockTankCoursePattern::TankDigits,
            ClockTankCoursePattern::TankDuel,
        ] {
            for entrance_right in [false, true] {
                let case = TankCase::seeded(42, pattern, entrance_right);
                let mut ep = TankEpisode::new(case, TankDriver::External).unwrap();
                let sensor = ep.shared_sensor().unwrap();
                let mut obs = CreatureObservation::default();
                ep.observation_into(&sensor, &mut obs).unwrap();
                assert!(obs.self_goal.iter().all(|v| v.is_finite()));
                assert!(obs.tank_extras.iter().all(|v| v.is_finite()));
                // Barrel x-sign matches spawn side (left shoots +x, right shoots -x).
                if entrance_right {
                    assert!(obs.tank_extras[1] < 0.0, "right tank should face left");
                } else {
                    assert!(obs.tank_extras[1] > 0.0, "left tank should face right");
                }
                // Enemy tank is tagged ClockExit only when fire target is active.
                let enemy_col = ObjectKind::ClockExit as usize;
                let has_fire = ep.has_fire_target();
                assert_eq!(obs.tank_extras[11], if has_fire { 1.0 } else { 0.0 });
                assert_eq!(
                    obs.tank_extras[10],
                    if ep.active_move_goal().is_some() {
                        1.0
                    } else {
                        0.0
                    }
                );
                assert_eq!(
                    obs.objects
                        .iter()
                        .any(|row| row[0] == 1.0 && row[enemy_col] == 1.0),
                    has_fire,
                    "enemy ClockExit tag must match has_fire_target on {pattern:?}"
                );
                // Controls fire a live shell and update reload + previous controls.
                let fire_ctrl = TankControls {
                    drive_milli: 0,
                    aim_milli: 0,
                    power_milli: 0,
                    fire: true,
                };
                ep.step(fire_ctrl);
                ep.observation_into(&sensor, &mut obs).unwrap();
                assert_eq!(obs.self_goal[30], 1.0);
                assert_eq!(
                    obs.tank_extras[3], 0.0,
                    "reload_ready should drop after firing"
                );
                assert!(obs.tank_extras[6] > 0.0, "own_shells_fraction should rise");
                let frame = ep.render_frame();
                assert!(!frame.layers.is_empty());
            }
        }
    }

    #[test]
    fn scripted_tank_solves_all_t0_tank_range_courses_both_sides() {
        let mut wins = 0usize;
        let mut armed_cover = 0usize;
        let mut hold_fire_patrol = 0usize;
        let total = 20usize;
        for seed in 1..=10u64 {
            for entrance_right in [false, true] {
                let case =
                    TankCase::seeded(seed * 17, ClockTankCoursePattern::TankRange, entrance_right);
                let mut ep = TankEpisode::new(case, TankDriver::Scripted).unwrap();
                match ep.drill {
                    RangeDrill::ArmedCover { .. } => armed_cover += 1,
                    RangeDrill::HoldFirePatrol { .. } => hold_fire_patrol += 1,
                    RangeDrill::Combat => panic!("TankRange should not produce Combat drill"),
                }
                while ep.controls_active() {
                    ep.step(TankControls::default());
                }
                assert_eq!(
                    ep.unauthorized_shots(),
                    0,
                    "scripted tank fired illegally on seed={} right={entrance_right}",
                    case.seed
                );
                if ep.progress().outcome == Some(ClockDuckOutcome::Exited) {
                    wins += 1;
                }
            }
        }
        assert!(
            armed_cover > 0 && hold_fire_patrol > 0,
            "T0 mix must cover both ArmedCover ({armed_cover}) and HoldFirePatrol ({hold_fire_patrol})"
        );
        assert_eq!(
            wins, total,
            "scripted tank should achieve 100% win rate on T0 TankRange ({wins}/{total})"
        );
    }

    #[test]
    fn t0_unauthorized_fire_blocks_exit_and_scores_below_holding_fire() {
        // Find one ArmedCover seed and one HoldFirePatrol seed deterministically.
        let armed_seed = (1..100u64)
            .find(|&s| {
                matches!(
                    TankEpisode::new(
                        TankCase::seeded(s, ClockTankCoursePattern::TankRange, false),
                        TankDriver::External,
                    )
                    .unwrap()
                    .drill,
                    RangeDrill::ArmedCover { .. }
                )
            })
            .expect("ArmedCover seed");
        let patrol_seed = (1..100u64)
            .find(|&s| {
                matches!(
                    TankEpisode::new(
                        TankCase::seeded(s, ClockTankCoursePattern::TankRange, false),
                        TankDriver::External,
                    )
                    .unwrap()
                    .drill,
                    RangeDrill::HoldFirePatrol { .. }
                )
            })
            .expect("HoldFirePatrol seed");

        for seed in [armed_seed, patrol_seed] {
            let case = TankCase::seeded(seed, ClockTankCoursePattern::TankRange, false);
            // Violator: fires on tick 0 during ceasefire / hold-fire patrol.
            let mut violator = TankEpisode::new(case, TankDriver::External).unwrap();
            assert!(!violator.has_fire_target());
            violator.step(TankControls {
                drive_milli: 0,
                aim_milli: 0,
                power_milli: 0,
                fire: true,
            });
            assert!(violator.unauthorized_shots() >= 1);
            for _ in 0..300 {
                if !violator.controls_active() {
                    break;
                }
                violator.step(TankControls::default());
            }
            assert_ne!(violator.progress().outcome, Some(ClockDuckOutcome::Exited));

            // Disciplined silent tank: never fires without a target.
            let mut silent = TankEpisode::new(case, TankDriver::External).unwrap();
            for _ in 0..301 {
                if !silent.controls_active() {
                    break;
                }
                silent.step(TankControls::default());
            }
            assert_eq!(silent.unauthorized_shots(), 0);
            assert!(
                silent.progress().crossing_milli > violator.progress().crossing_milli,
                "holding fire ({}) must outscore unauthorized firing ({}) on seed {seed}",
                silent.progress().crossing_milli,
                violator.progress().crossing_milli
            );
        }
    }

    #[test]
    fn enemy_cpu_self_destruct_never_awards_free_kill() {
        // Seed 67 right=false has an enemy CPU that self-destructs against Clock digits.
        let case = TankCase::seeded(67, ClockTankCoursePattern::TankDigits, false);
        let mut ep = TankEpisode::new(case, TankDriver::External).unwrap();
        while ep.controls_active() {
            ep.step(TankControls::default());
        }
        let p = ep.progress();
        assert_ne!(
            p.outcome,
            Some(ClockDuckOutcome::Exited),
            "idle tank must never earn Exited when enemy CPU kills itself"
        );
        assert_eq!(p.crossings, 0);
        assert_eq!(p.cleared, 0);
    }

    #[test]
    fn self_splash_suicide_strips_progress_and_flags_self_killed() {
        // Use an idle external opponent so zero enemy fire can ever occur,
        // proving own-shell suicide strips even previously earned progress.
        let case = TankCase::seeded(42, ClockTankCoursePattern::TankDigits, false);
        let mut ep = TankEpisode::new_with_opponent(
            case,
            TankDriver::External,
            TankOpponentDriver::External,
        )
        .unwrap();
        // First fire one normal shot toward the enemy so bracket progress > 0.
        ep.step_pair(
            TankControls {
                drive_milli: 0,
                aim_milli: 0,
                power_milli: 0,
                fire: true,
            },
            TankControls::default(),
        );
        for _ in 0..120 {
            ep.step_pair(TankControls::default(), TankControls::default());
        }
        assert!(
            ep.progress().crossing_milli > 0,
            "initial forward shot should earn nonzero bracket progress"
        );
        // Now elevate to 85 deg at minimum power so shells land directly on our
        // own hull (or burst on overhead digits) until self-splash kills us.
        let suicide_ctrl = TankControls {
            drive_milli: 0,
            aim_milli: 1000,
            power_milli: -1000,
            fire: true,
        };
        while ep.controls_active() {
            ep.step_pair(suicide_ctrl, TankControls::default());
        }
        let p = ep.progress();
        assert_eq!(p.outcome, Some(ClockDuckOutcome::Fell));
        assert!(ep.self_killed(), "own shell death must set self_killed");
        assert_eq!(p.crossings, 0);
        assert_eq!(p.cleared, 0);
        assert_eq!(p.crossing_milli, 0);
    }

    #[test]
    fn dual_seat_external_duel_observes_both_seats_and_replays_deterministically() {
        let case = TankCase::seeded(19, ClockTankCoursePattern::TankDuel, false);
        let run_once = || {
            let mut ep = TankEpisode::new_with_opponent(
                case,
                TankDriver::External,
                TankOpponentDriver::External,
            )
            .unwrap();
            let sensor = ep.shared_sensor().unwrap();
            let mut own_obs = CreatureObservation::default();
            let mut enemy_obs = CreatureObservation::default();
            ep.observation_into(&sensor, &mut own_obs).unwrap();
            ep.enemy_observation_into(&sensor, &mut enemy_obs).unwrap();
            assert!(own_obs.tank_extras.iter().all(|v| v.is_finite()));
            assert!(enemy_obs.tank_extras.iter().all(|v| v.is_finite()));
            assert!(own_obs.tank_extras[1] > 0.0, "left seat shoots +x");
            assert!(enemy_obs.tank_extras[1] < 0.0, "right seat shoots -x");
            assert_eq!(own_obs.tank_extras[11], 1.0);
            assert_eq!(enemy_obs.tank_extras[11], 1.0);

            for tick in 0..120u64 {
                let own_ctrl = TankControls {
                    drive_milli: 250,
                    aim_milli: 200,
                    power_milli: 100,
                    fire: tick == 0,
                };
                let enemy_ctrl = TankControls {
                    drive_milli: -250,
                    aim_milli: 300,
                    power_milli: -100,
                    fire: tick == 0,
                };
                ep.step_pair(own_ctrl, enemy_ctrl);
            }
            (ep.progress(), ep.tick_sample().unwrap(), ep.render_frame())
        };

        let (p1, s1, frame1) = run_once();
        let (p2, s2, _) = run_once();
        assert_eq!(p1, p2);
        assert_eq!(s1, s2);
        assert!(s1.own_shots >= 1);
        assert!(!frame1.layers.is_empty());
    }

    #[test]
    fn scripted_tank_wins_majority_of_t1_digits_and_t2_duels() {
        for (pattern, min_wins) in [
            (ClockTankCoursePattern::TankDigits, 10usize),
            (ClockTankCoursePattern::TankDuel, 8usize),
        ] {
            let mut wins = 0usize;
            let total = 12usize;
            for seed in 1..=6u64 {
                for entrance_right in [false, true] {
                    let case = TankCase::seeded(seed * 31 + 5, pattern, entrance_right);
                    let mut ep = TankEpisode::new(case, TankDriver::Scripted).unwrap();
                    while ep.controls_active() {
                        ep.step(TankControls::default());
                    }
                    if ep.progress().outcome == Some(ClockDuckOutcome::Exited) {
                        wins += 1;
                    } else if let Some(s) = ep.tick_sample() {
                        eprintln!(
                            "non-win {pattern:?} seed={} right={entrance_right}: outcome={:?} tick={} shots={} hits={} own_hp={:.1} enemy_hp={:.1}",
                            case.seed,
                            ep.progress().outcome,
                            ep.progress().tick,
                            s.own_shots,
                            s.hits_landed,
                            s.own_health,
                            s.enemy_health
                        );
                    }
                }
            }
            assert!(
                wins >= min_wins,
                "scripted tank won only {wins}/{total} on {pattern:?} (expected >= {min_wins})"
            );
        }
    }
}
