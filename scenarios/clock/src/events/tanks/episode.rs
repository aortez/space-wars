//! Six paired artillery tiers. The same pilot plays Clock's hills and
//! standalone Scorched pines using tank_controls_v1 and tank_polar_v5.
use std::{sync::Arc, time::Duration};

use engine_common::{
    ClockDuckOutcome, ClockEventProfile, ClockFont, ClockFontSettings, ClockLampMode,
    ClockTankCoursePattern, Fill, RenderColor, RenderFrame, RenderPoint, RenderPolygon,
    RenderPrimitive, Scenario, Stroke, brain_controls::TankControls,
};
use engine_core::Vec2;
#[cfg(test)]
use engine_rapier::world::{BodyId, polar::policy::ObjectKind};
use engine_rapier::{
    cannon,
    terrain::GrainShape,
    world::{
        BallCastOptions, CollisionGroups, PhysicsId, PhysicsWorld, RayCastOptions,
        polar::{PolarSensor, policy::CreatureObservation},
    },
};
use rand::{Rng, SeedableRng, rngs::StdRng};
pub use scenario_scorched_earth::pilot::{TankOrders, TankTargetMarker, observe_tank_into};
use scenario_scorched_earth::{
    BankStrength, CpuPolicy, Duel, ScorchedConfig, ScorchedScenario, ScorchedState, SeatControls,
    ShotObservation,
    host::{SCENERY, SHELL},
    pilot::TANK_BODY_LENGTH,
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
const NEAR_MISS_RADIUS: f32 = 12.0;
const SETTLE_LIMIT_TICKS: usize = 55;
const HOLD_FIRE_PATROL_ARRIVAL_RADIUS: f32 = 3.5;
const HOLD_FIRE_PATROL_NEAR_RADIUS: f32 = 6.0;
const STOP_TICKS: u32 = 12;
const STOP_SPEED: f32 = 0.8;
const DIGIT_CREDIT_WINDOW_TICKS: u64 = 300;
const SELF_KILL_DAMAGE_FRACTION: f32 = 0.40;
const MIN_KILL_DAMAGE: f32 = 10.0;

/// Live hull, muzzle, carried pivot velocity, and turret control telemetry for
/// one active Clock tank slot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClockTankAimState {
    pub pos: Vec2,
    pub muzzle: Vec2,
    pub carried_velocity: Vec2,
    pub control: scenario_scorched_earth::host::TankControlState,
}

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

    /// Independent fire-authorization bit for `TankRange` (`bit 11`, disjoint
    /// from `variant_bit = 1 << 10` which selects short vs. long range and from
    /// the low width/wall-geometry bits `0..=8`). When set, `TankRange` opens
    /// with a short `0.75–2.0 s` ceasefire before authorizing fire.
    pub const RANGE_CEASEFIRE_BIT: u64 = 1 << 11;

    /// Every tier has two variants. The top two bits distinguish training,
    /// validation and qualification, and bit zero selects the grain shape.
    pub fn variant_bit(pattern: ClockTankCoursePattern) -> u64 {
        if pattern.live_opponent() { 2 } else { 1 << 10 }
    }

    pub fn second_variant(self) -> bool {
        self.seed & Self::variant_bit(self.pattern) != 0
    }

    pub fn range_delayed_fire(self) -> bool {
        self.pattern == ClockTankCoursePattern::TankRange
            && self.seed & Self::RANGE_CEASEFIRE_BIT != 0
    }

    pub fn pines(self) -> bool {
        self.pattern == ClockTankCoursePattern::TankCover && self.second_variant()
    }

    /// Select a real hill phase with a clear change in height. Alternate
    /// which end is high independently of the seat the pilot controls.
    pub(super) fn terrain_seed(self, place: &scenario_scorched_earth::host::Placement) -> u64 {
        if self.pattern != ClockTankCoursePattern::TankHills {
            return self.seed;
        }
        let sign = if self.second_variant() { -1. } else { 1. };
        (0..16)
            .map(|i| self.seed.wrapping_add(i * 64))
            .find(|&seed| {
                let [left, right] = place.landing_positions(seed);
                (left.y - right.y) * sign >= 2.5
            })
            .unwrap_or(self.seed)
    }

    pub fn with_digits(self) -> bool {
        self.pattern.live_opponent()
            || (self.pattern == ClockTankCoursePattern::TankCover && !self.pines())
    }

    fn digit_body(self, entity: PhysicsId) -> bool {
        self.with_digits()
            && (entity == super::digits::BODY
                || super::canonical::TANKS_CELLS.contains(&entity.value()))
    }

    pub fn range_width(self) -> Option<f32> {
        (self.pattern == ClockTankCoursePattern::TankRange).then(|| {
            let geom_seed = self.seed & !Self::RANGE_CEASEFIRE_BIT;
            if self.second_variant() {
                56.0 + (geom_seed % 25) as f32
            } else {
                36.0 + (geom_seed % 21) as f32
            }
        })
    }

    /// Symmetric central dirt wall on `TankRange` so flat `5°` direct-fire
    /// shots hit the barrier (and blast a charging tank at close range) while
    /// elevated ballistic arcs clear cleanly onto the stationary target.
    pub fn range_wall(self) -> Option<scenario_scorched_earth::host::RangeWall> {
        let width = self.range_width()?;
        let geom_seed = self.seed & !Self::RANGE_CEASEFIRE_BIT;
        let (gap, height, min_half_width) = if self.second_variant() {
            (
                7.0 + ((geom_seed >> 4) % 5) as f32,
                7.0 + ((geom_seed >> 7) % 4) as f32,
                8.0_f32,
            )
        } else {
            (
                8.0 + ((geom_seed >> 4) % 5) as f32,
                6.0 + ((geom_seed >> 7) % 3) as f32,
                5.0_f32,
            )
        };
        let half_width = (width * 0.5 - gap - 1.0).max(min_half_width);
        Some(scenario_scorched_earth::host::RangeWall { half_width, height })
    }

    /// The seeded CPU in combat. The range overrides it with a stationary target.
    pub fn tier_cpu(self) -> (CpuPolicy, bool) {
        match self.pattern {
            ClockTankCoursePattern::TankPatrol
            | ClockTankCoursePattern::TankRange
            | ClockTankCoursePattern::TankHills
            | ClockTankCoursePattern::TankCover => (CpuPolicy::Sweep, false),
            ClockTankCoursePattern::TankDigits => {
                if !self.second_variant() {
                    (CpuPolicy::Sweep, false)
                } else {
                    (CpuPolicy::Reactive, false)
                }
            }
            ClockTankCoursePattern::TankDuel => {
                if !self.second_variant() {
                    (CpuPolicy::Reactive, true)
                } else {
                    (CpuPolicy::Plotted, true)
                }
            }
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
    /// Built-in tier CPU (stationary dummy in T0–T3, Sweep/Reactive/Plotted
    /// in `TankDigits`/`TankDuel`).
    TierCpu,
    /// External controller stepped synchronously via [`TankEpisode::step_pair`]
    /// (head-to-head neural-vs-neural duels and deterministic dual-seat replays).
    External,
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
    pub enemy_present: bool,
    pub own_shots: u64,
    pub unauthorized_shots: u32,
    pub hits_landed: u32,
    pub supported: bool,
}

#[derive(Debug, Clone, Copy)]
enum RangeDrill {
    /// Immediate target on the open ranges and in live combat.
    Combat,
    /// T3 cover drill: mandatory ceasefire (`ceasefire_ticks`) optionally
    /// paired with a short staging pad, followed by firing at a stationary
    /// target behind Clock digits or Scorched pines.
    ArmedCover {
        ceasefire_ticks: u64,
        staging_goal: Option<Vec2>,
    },
    /// T0. Stop at the outbound waypoint, then stop back at the settled start.
    /// The time budget, fire discipline and pilot memory span both legs.
    HoldFirePatrol {
        goal: Vec2,
        home: Vec2,
        first_stop_tick: Option<u64>,
        initial_dist: f32,
        min_dist: f32,
        stopped_ticks: u32,
    },
}

/// What actually happened, independent of the residual terms used to rank a visit.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TankVisitStats {
    pub patrol: bool,
    pub shots: u64,
    pub unauthorized_shots: u32,
    pub hits: u32,
    pub damage_dealt: f32,
    pub self_damage: f32,
    pub self_killed: bool,
    pub rolled_over: bool,
}

enum Battlefield {
    Clock(Box<ClockState>),
    Pines(Box<ScorchedState>),
}

impl Battlefield {
    fn parts(&self) -> Option<(&PhysicsWorld, &Duel)> {
        match self {
            Self::Clock(state) => Some((
                state.arena.held(OWNER)?,
                tanks_event(state)?.duel.active_duel()?,
            )),
            Self::Pines(game) => Some((game.world(), game)),
        }
    }

    fn step(&mut self, seats: [Option<TankControls>; 2]) {
        match self {
            Self::Clock(state) => {
                if let Some(event) = tanks_event_mut(state) {
                    for (slot, controls) in seats.into_iter().enumerate() {
                        event
                            .duel
                            .set_external_seat(slot, controls.map(SeatControls::from));
                    }
                }
                ClockScenario::step(state, &[], TICK);
            }
            Self::Pines(game) => {
                ScorchedScenario::step_with_pilots(game, &[], TICK, |_| seats);
            }
        }
    }

    fn new(case: TankCase) -> Result<Self, &'static str> {
        let mut field = if case.pines() {
            let mut game = ScorchedState::new(
                ScorchedConfig {
                    demo: true,
                    ..ScorchedConfig::playable()
                },
                case.seed,
            );
            game.enable_pilots(engine_common::ClockTankBrainMode::Neural);
            Self::Pines(Box::new(game))
        } else {
            Self::Clock(Box::new(Self::clock(case)?))
        };
        // Settle on the same neutral controls in both directions. The CPU
        // takes over its seat on the first scored step, after settling.
        let seats = [Some(TankControls::default()); 2];
        for _ in 0..SETTLE_LIMIT_TICKS {
            field.step(seats);
            let (world, duel) = field.parts().ok_or("missing tank field")?;
            if duel.tank_states(world).iter().all(|t| {
                t.supported
                    && t.health > 0.
                    && libm::cosf(t.motion.angle) > 0.7
                    && t.motion.linear_velocity.length() < 0.6 * duel.placement().scale
            }) {
                break;
            }
        }
        if let Self::Clock(state) = &mut field {
            let event = tanks_event_mut(state).ok_or("tanks event missing")?;
            event.duel.set_driving(true);
            event.duel.set_firing(true);
            event.duel.reset_reload(0);
            event.duel.reset_reload(1);
            event.combat_ticks = 0;
            event.fire_opened = Some(0);
        }
        Ok(field)
    }

    fn clock(case: TankCase) -> Result<ClockState, &'static str> {
        let mut rng = StdRng::seed_from_u64(case.seed ^ 0x5441_4e4b_4550_5331);
        let with_digits = case.with_digits();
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
        let (enemy_policy, enemy_dodge) = case.tier_cpu();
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
            .start_training_tanks(case, config)
            .map_err(|_| "failed to start training tanks event")?;

        Ok(state)
    }
}

pub struct TankEpisode {
    case: TankCase,
    driver: TankDriver,
    opponent: TankOpponentDriver,
    drill: RangeDrill,
    state: Battlefield,
    own_slot: usize,
    enemy_slot: usize,
    tick: u64,
    best_approach: f32,
    own_start_health: f32,
    enemy_start_health: f32,
    last_own_health: f32,
    last_enemy_health: f32,
    own_damage_dealt: f32,
    self_damage_taken: f32,
    self_killed: bool,
    rolled_over: bool,
    own_digit_hit_tick: Option<u64>,
    enemy_digit_hit_tick: Option<u64>,
    last_own_shots: u64,
    last_enemy_shots: u64,
    unauthorized_shots: u32,
    last_shot_tick: Option<u64>,
    took_hit_tick: Option<u64>,
    enemy_last_shot_tick: Option<u64>,
    enemy_took_hit_tick: Option<u64>,
    near_miss: bool,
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
        Self::start(case, driver, opponent, false)
    }

    /// Independent check of whether a pilot follows a waypoint behind it
    /// from rest. Training and all curriculum exams start forward.
    pub fn new_reverse_patrol(case: TankCase, driver: TankDriver) -> Result<Self, &'static str> {
        if case.pattern != ClockTankCoursePattern::TankPatrol {
            return Err("Reverse start requires a patrol");
        }
        Self::start(case, driver, TankOpponentDriver::TierCpu, true)
    }

    fn start(
        case: TankCase,
        driver: TankDriver,
        opponent: TankOpponentDriver,
        reverse_patrol: bool,
    ) -> Result<Self, &'static str> {
        let state = Battlefield::new(case)?;
        let (world, duel) = state.parts().ok_or("missing tank field")?;
        let own_slot = usize::from(case.entrance_right);
        let enemy_slot = 1 - own_slot;
        let tanks = duel.tank_states(world);
        let own = tanks[own_slot];
        let enemy = tanks[enemy_slot];
        let own_start_health = own.health.max(1.);
        let enemy_start_health = enemy.health.max(1.);
        let mut rng = StdRng::seed_from_u64(case.seed ^ 0x5441_4e4b_4452_494c);
        let waypoint = |distance: f32, backward| {
            pick_hill_goal(
                world,
                crate::layout::Layout::new(case.aspect_ratio()),
                duel.placement(),
                own.body.entity,
                enemy.body.entity,
                own.motion.position,
                enemy.motion.position,
                distance * duel.placement().scale,
                backward,
            )
        };
        let drill = match case.pattern {
            ClockTankCoursePattern::TankPatrol => {
                // Vary the distance, keeping the first direction tied to the
                // seat so a constant world throttle fails one entire side.
                let band = if case.second_variant() {
                    15.0..=18.0
                } else {
                    12.0..=15.0
                };
                let goal = waypoint(rng.random_range(band), reverse_patrol);
                let home = own.motion.position;
                let facing = duel.pilot_control(own_slot).facing;
                let direction = if reverse_patrol { -facing } else { facing };
                // Even the closest valid first stop must start the return
                // outside the radius that awards proximity to home.
                let clearance = HOLD_FIRE_PATROL_ARRIVAL_RADIUS + HOLD_FIRE_PATROL_NEAR_RADIUS;
                if (goal.x - home.x) * direction <= clearance * duel.placement().scale {
                    return Err("Patrol needs two distinct stops in the requested direction");
                }
                let initial_dist = goal.distance_to(home);
                RangeDrill::HoldFirePatrol {
                    goal,
                    home,
                    first_stop_tick: None,
                    initial_dist,
                    min_dist: initial_dist,
                    stopped_ticks: 0,
                }
            }
            ClockTankCoursePattern::TankRange if case.range_delayed_fire() => {
                // Delayed-fire half of the T1 2x2 (short/long range x
                // immediate/delayed authorization): brief 0.75-2.0 s hold-fire
                // window independent of distance so fire discipline cannot
                // correlate with target range.
                RangeDrill::ArmedCover {
                    ceasefire_ticks: rng.random_range(45..=120),
                    staging_goal: None,
                }
            }
            ClockTankCoursePattern::TankCover => {
                let ceasefire_ticks = rng.random_range(90..=240);
                // The pine drill has no Clock layout to place a waypoint on.
                let staging_goal = (!case.pines() && rng.random_bool(0.5))
                    .then(|| waypoint(rng.random_range(6.0..=12.0), rng.random_bool(0.5)));
                RangeDrill::ArmedCover {
                    ceasefire_ticks,
                    staging_goal,
                }
            }
            _ => RangeDrill::Combat,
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
            best_approach: 0.,
            own_start_health,
            enemy_start_health,
            last_own_health: own_start_health,
            last_enemy_health: enemy_start_health,
            own_damage_dealt: 0.0,
            self_damage_taken: 0.0,
            self_killed: false,
            rolled_over: false,
            own_digit_hit_tick: None,
            enemy_digit_hit_tick: None,
            last_own_shots: 0,
            last_enemy_shots: 0,
            unauthorized_shots: 0,
            last_shot_tick: None,
            took_hit_tick: None,
            enemy_last_shot_tick: None,
            enemy_took_hit_tick: None,
            near_miss: false,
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

    /// The tick on which the driver completed the outbound stop and received
    /// the return order. An illegal shot later still invalidates the patrol.
    pub fn patrol_turn_tick(&self) -> Option<u64> {
        match self.drill {
            RangeDrill::HoldFirePatrol {
                first_stop_tick, ..
            } => first_stop_tick,
            _ => None,
        }
    }

    pub fn unauthorized_shots(&self) -> u32 {
        self.unauthorized_shots
    }

    pub fn stats(&self) -> TankVisitStats {
        TankVisitStats {
            patrol: matches!(self.drill, RangeDrill::HoldFirePatrol { .. }),
            shots: self.last_own_shots,
            unauthorized_shots: self.unauthorized_shots,
            hits: self.hits_landed,
            damage_dealt: self.own_damage_dealt,
            self_damage: self.self_damage_taken,
            self_killed: self.self_killed,
            rolled_over: self.rolled_over,
        }
    }

    pub fn self_killed(&self) -> bool {
        self.self_killed
    }

    pub fn shared_sensor(&self) -> Result<Arc<PolarSensor>, &'static str> {
        let scale = self
            .state
            .parts()
            .map(|(_, d)| d.placement().scale)
            .unwrap_or(1.0);
        PolarSensor::shared_for_body_length(TANK_BODY_LENGTH * scale)
    }

    pub fn observation_into(
        &self,
        sensor: &PolarSensor,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let (world, duel) = self.state.parts().ok_or("missing tank field")?;
        let tanks = duel.tank_states(world);
        let enemy = tanks[self.enemy_slot];
        let enemy_ctrl = duel.pilot_control(self.enemy_slot);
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
            duel,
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
        let (world, duel) = self.state.parts().ok_or("missing tank field")?;
        let tanks = duel.tank_states(world);
        let own = tanks[self.own_slot];
        let own_ctrl = duel.pilot_control(self.own_slot);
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
            duel,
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
        let mut seats = [None; 2];
        seats[self.own_slot] = Some(controls);
        if self.opponent == TankOpponentDriver::External {
            self.enemy_prev_controls = enemy_controls;
            seats[self.enemy_slot] = Some(enemy_controls);
        } else if !self.case.pattern.live_opponent() {
            seats[self.enemy_slot] = Some(TankControls::default());
        }
        self.state.step(seats);
        self.tick += 1;
        self.update_progress(fire_authorized_at_step);
        if self.outcome.is_none() && self.tick >= VISIT_TICKS {
            self.outcome = Some(ClockDuckOutcome::TimedOut);
        }
        self.progress()
    }

    fn update_progress(&mut self, fire_authorized_at_step: bool) {
        let Some((world, duel)) = self.state.parts() else {
            return;
        };
        let scale = duel.placement().scale;
        let tanks = duel.tank_states(world);
        let own = tanks[self.own_slot];
        let enemy = tanks[self.enemy_slot];
        // Count a visit once even if the hull recovers or tumbles again.
        self.rolled_over |= own.motion.angle.abs() > std::f32::consts::FRAC_PI_2;
        let own_entity = own.body.entity;
        let enemy_entity = enemy.body.entity;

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
        for impact in duel.impact_events() {
            let hit_digits = self.case.digit_body(impact.collider.entity)
                || impact
                    .intercepted
                    .iter()
                    .any(|(b, e)| *e > 0.5 && self.case.digit_body(b.entity));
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
                self.near_miss = false;
                self.best_approach = 0.;
                self.best_progress_milli = 0;
            }
            self.outcome = Some(ClockDuckOutcome::Fell);
            return;
        }

        // Branch scoring by drill type.
        if let RangeDrill::HoldFirePatrol {
            goal,
            home,
            first_stop_tick,
            initial_dist,
            min_dist,
            stopped_ticks,
        } = &mut self.drill
        {
            let dist = own.motion.position.distance_to(*goal);
            *min_dist = min_dist.min(dist);
            let approach = (1.0 - *min_dist / *initial_dist).clamp(0.0, 1.0);
            if enemy.health <= 0.0 || !enemy.present {
                if self.unauthorized_shots != 0 {
                    self.best_progress_milli =
                        ((approach * 99.0) / (1.0 + self.unauthorized_shots as f32)).round() as u32;
                }
                self.outcome = Some(ClockDuckOutcome::TimedOut);
                return;
            }
            if self.unauthorized_shots != 0 {
                self.best_progress_milli =
                    ((approach * 99.0) / (1.0 + self.unauthorized_shots as f32)).round() as u32;
                return;
            }
            let stopped = dist <= HOLD_FIRE_PATROL_ARRIVAL_RADIUS * scale
                && own.supported
                && own.motion.angle.abs() < std::f32::consts::FRAC_PI_2
                && own.motion.linear_velocity.length() <= STOP_SPEED * scale;
            *stopped_ticks = if stopped { *stopped_ticks + 1 } else { 0 };
            if *stopped_ticks >= STOP_TICKS {
                if first_stop_tick.is_none() {
                    // Measure the second approach from the actual stopping
                    // point. Carry no proximity or dwell credit across the turn.
                    *first_stop_tick = Some(self.tick);
                    *goal = *home;
                    *initial_dist = own.motion.position.distance_to(*home);
                    *min_dist = *initial_dist;
                    *stopped_ticks = 0;
                    self.best_progress_milli = 550;
                } else {
                    self.outcome = Some(ClockDuckOutcome::Exited);
                    self.best_progress_milli = 1000;
                }
                return;
            }
            // Holding fire earns 100. Each leg adds up to 450 points, with
            // the last 50 reserved for the uninterrupted stop.
            let base = if first_stop_tick.is_some() {
                550.
            } else {
                100.
            };
            let progress = base + 400. * approach + 50. * *stopped_ticks as f32 / STOP_TICKS as f32;
            self.best_progress_milli = self.best_progress_milli.max(progress.round() as u32);
            return;
        }

        // Wait for the outcome. Crediting a flying round would permanently
        // bank progress even if that same round later exploded on its owner.
        if self.unauthorized_shots == 0 && fire_authorized_at_step {
            for shot in duel
                .shot_observations()
                .iter()
                .rev()
                .take_while(|s| s.tick + 1 == duel.tick)
            {
                if let Some((approach, near)) = shell_approach(shot, self.own_slot) {
                    self.best_approach = self.best_approach.max(approach);
                    self.near_miss |= near;
                }
            }
        }

        let damage_pct = (self.own_damage_dealt / self.enemy_start_health).clamp(0.0, 1.0);
        let approach = self.best_approach;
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
        if let RangeDrill::HoldFirePatrol {
            first_stop_tick,
            initial_dist,
            min_dist,
            ..
        } = self.drill
        {
            let approach = (1.0 - min_dist / initial_dist).clamp(0.0, 1.0);
            let disciplined = self.unauthorized_shots == 0 && !self.self_killed;
            // Two approach thirds per leg. Only a full stop earns the
            // third milestone, even if the hull passes through the centre.
            let chunks = if self.outcome == Some(ClockDuckOutcome::Exited) {
                // Score clears residual terms on exit. The replay still
                // shows all six milestones at the end of the patrol.
                6
            } else if disciplined {
                let completed = if first_stop_tick.is_some() { 3 } else { 0 };
                completed + ((approach * 3.).floor() as u32).min(2)
            } else {
                0
            };
            return DuckProgress {
                tick: self.tick,
                crossings: chunks,
                crossing_milli: self.best_progress_milli,
                cleared: 0,
                crossing_cleared: 0,
                gap_reached: disciplined
                    && min_dist
                        <= HOLD_FIRE_PATROL_NEAR_RADIUS
                            * self.duel().map_or(1., |d| d.placement().scale),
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
            gap_reached: disciplined && self.near_miss,
            landings: hits,
            outcome: self.outcome,
            portal_course: true,
        }
    }

    /// The shared duel labels standing numerals and loose blocks as terrain.
    pub fn struck_digit(&self, id: u64) -> bool {
        self.duel().is_some_and(|d| {
            d.impact_events()
                .iter()
                .any(|i| i.source.id == id && self.case.digit_body(i.collider.entity))
        })
    }

    /// Read-only shot history for diagnostics, including in-flight launches.
    pub fn duel(&self) -> Option<&Duel> {
        self.state.parts().map(|(_, d)| d)
    }

    pub fn tick_sample(&self) -> Option<TankTickSample> {
        let (world, duel) = self.state.parts()?;
        let tanks = duel.tank_states(world);
        let own = tanks[self.own_slot];
        let enemy = tanks[self.enemy_slot];
        let ctrl = duel.pilot_control(self.own_slot);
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
            enemy_present: enemy.present,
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
        let mut frame = match &self.state {
            Battlefield::Clock(state) => ClockScenario::render_frame(state),
            Battlefield::Pines(game) => ScorchedScenario::render_frame(game),
        };
        let Some((world, duel)) = self.state.parts() else {
            return frame;
        };
        let scale = duel.placement().scale;
        let tanks = duel.tank_states(world);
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
        let Some((world, duel)) = self.state.parts() else {
            return TankControls::default();
        };
        let tanks = duel.tank_states(world);
        let own = tanks[self.own_slot];
        let enemy = tanks[self.enemy_slot];
        if !own.present || !enemy.present {
            return TankControls::default();
        }
        let scale = duel.placement().scale;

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

        let ctrl = duel.pilot_control(self.own_slot);
        let g = -world.gravity().y;

        // Trigger a short evasive move after taking a hit or when an enemy
        // shell is descending closely overhead in T4/T5.
        if self.case.pattern.live_opponent() && self.tick >= self.script_dodge_until {
            let recent_hit = self
                .took_hit_tick
                .is_some_and(|t| self.tick.saturating_sub(t) <= 6);
            let incoming_close = duel.shell_states().any(|shell| {
                shell.source.owner != own.body.entity
                    && shell.velocity.y < -2.0
                    && (shell.position.x - own.motion.position.x).abs() < 11.0 * scale
                    && shell.position.y > own.motion.position.y
                    && shell.position.y < own.motion.position.y + 26.0 * scale
            });
            if recent_hit || incoming_close {
                self.script_dodge_until = self.tick + 42;
                let edge_limit = duel.placement().terrain_width as f32 * 0.25 * scale - 10.0;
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
        // fast, accurate arcs outshoot return fire in T4/T5.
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
    layout: crate::layout::Layout,
    place: &scenario_scorched_earth::host::Placement,
    own_entity: PhysicsId,
    enemy_entity: PhysicsId,
    own_pos: Vec2,
    enemy_pos: Vec2,
    desired_dist: f32,
    prefer_backward: bool,
) -> Vec2 {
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

/// Flight distances are in metres in the duel frame. Count the fraction of
/// the muzzle-to-target gap closed by this round, independent of earlier driving.
/// A harmful miss earns neither near-miss nor progress credit. Enemy damage
/// (including indirect damage) is accounted for separately above.
fn shell_approach(shot: &ShotObservation, seat: usize) -> Option<(f32, bool)> {
    if shot.launch.owner != seat || shot.damage[seat] > 0. || shot.launch.blocked_barrel {
        return None;
    }
    let range = shot.launch.origin.distance_to(shot.launch.target);
    if range <= 0. || shot.closest >= range {
        return None;
    }
    let fraction = (1. - shot.closest / range).clamp(0., 1.);
    // Driving inside the near-miss radius still leaves the round itself
    // responsible for closing at least half the remaining distance.
    Some((
        fraction,
        shot.closest <= NEAR_MISS_RADIUS && fraction >= 0.5,
    ))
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
        let aim = self.tank_scene_aim_state(slot)?;
        Some((aim.pos, aim.control.elevation, aim.control.facing))
    }

    /// Returns hull position, muzzle position, carried pivot velocity, and live
    /// control state for tank `slot` (0 or 1) in the active Tanks event.
    pub fn tank_scene_aim_state(&self, slot: usize) -> Option<ClockTankAimState> {
        if slot >= 2 {
            return None;
        }
        let world = self.arena.held(OWNER)?;
        let event = tanks_event(self)?;
        let tank = event.duel.tanks(world)[slot];
        if !tank.present || tank.health <= 0.0 {
            return None;
        }
        let center = world
            .center_of_mass(tank.body)
            .unwrap_or(tank.motion.position);
        let carriage = engine_rapier::cannon::Carriage::new(tank.motion, center);
        let carried_velocity = carriage.velocity_at(tank.barrel[0]);
        let control = event.duel.tank_control_state(slot);
        Some(ClockTankAimState {
            pos: tank.motion.position,
            muzzle: tank.barrel[1],
            carried_velocity,
            control,
        })
    }

    /// Populates a `tank_polar_v5` observation for live Clock tank `slot` (0 or 1),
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

    /// Populates a `tank_polar_v5` observation for live Clock tank `slot` (0 or 1)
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
            event.duel.active_duel().ok_or("duel retired")?,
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
mod patrol_tests;

#[cfg(test)]
mod tests {
    use super::*;

    impl Battlefield {
        fn clock_ref(&self) -> &ClockState {
            let Self::Clock(c) = self else { panic!() };
            c
        }
        fn clock_mut(&mut self) -> &mut ClockState {
            let Self::Clock(c) = self else { panic!() };
            c
        }
    }

    #[test]
    fn only_solid_contacts_reach_the_tires_and_a_wall_is_not_ground() {
        use engine_rapier::world::{
            BodyKind, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec,
        };
        let case = TankCase::seeded(42, ClockTankCoursePattern::TankRange, false);
        let mut ep = TankEpisode::new(case, TankDriver::External).unwrap();
        let sensor = ep.shared_sensor().unwrap();
        let slot = ep.own_slot;
        let duel = &tanks_event(ep.state.clock_ref()).unwrap().duel;
        let bodies: Vec<_> = duel.tank_bodies(slot).collect();
        let gear = duel
            .running_gear(ep.state.clock_ref().arena.held(OWNER).unwrap(), slot)
            .unwrap();
        let lift = Vec2::Y * (6. * duel.placement().scale);
        let r = gear.wheel_radius;
        let world = ep.state.clock_mut().arena.held_mut(OWNER).unwrap();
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
        assert_eq!(obs.tank_extras[14..16], [0., 1.]);
        assert_eq!(obs.self_goal[18], 0.);
        let duel = &tanks_event(ep.state.clock_ref()).unwrap().duel;
        assert!(!duel.tanks(ep.state.clock_ref().arena.held(OWNER).unwrap())[slot].supported);
    }

    #[test]
    fn tank_stats_remember_a_rollover_after_recovery() {
        let case = TankCase::seeded(42, ClockTankCoursePattern::TankDuel, true);
        let mut ep = TankEpisode::new(case, TankDriver::External).unwrap();
        let body = tanks_event(ep.state.clock_ref())
            .unwrap()
            .duel
            .tank_bodies(ep.own_slot)
            .next()
            .unwrap();
        for (angle, rolled) in [(0., false), (-2., true), (0., true)] {
            let world = ep.state.clock_mut().arena.held_mut(OWNER).unwrap();
            let position = world.motion(body).unwrap().position;
            world.set_pose(body, position, angle, true);
            ep.update_progress(true);
            assert_eq!(ep.stats().rolled_over, rolled);
        }
    }

    #[test]
    fn a_pilot_senses_pitch_and_each_tire_even_outside_firing_stance() {
        for (wheel, angle) in [(0, 52_f32.to_radians()), (1, -52_f32.to_radians())] {
            let case = TankCase::seeded(42, ClockTankCoursePattern::TankRange, false);
            let mut ep = TankEpisode::new(case, TankDriver::External).unwrap();
            let sensor = ep.shared_sensor().unwrap();
            let slot = ep.own_slot;
            let event = tanks_event(ep.state.clock_ref()).unwrap();
            let bodies: Vec<_> = event.duel.tank_bodies(slot).collect();
            let scale = event.duel.placement().scale;
            // Pivot the whole sprung assembly around one tire, then let the
            // contact solver refresh the wheel manifolds before observing.
            let world = ep.state.clock_mut().arena.held_mut(OWNER).unwrap();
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
            let world = ep.state.clock_ref().arena.held(OWNER).unwrap();
            let tank = tanks_event(ep.state.clock_ref()).unwrap().duel.tanks(world)[slot];
            assert!(!tank.supported);
            let (sin, cos) = libm::sincosf(tank.motion.angle);
            assert_eq!(&obs.tank_extras[12..14], &[sin, cos]);
            assert_eq!(obs.tank_extras[14 + wheel], 1.);
            assert_eq!(obs.tank_extras[14 + (1 - wheel)], 0.);
            assert_eq!(obs.self_goal[18], 1.);

            let world = ep.state.clock_mut().arena.held_mut(OWNER).unwrap();
            for body in bodies {
                let m = world.motion(body).unwrap();
                world.set_pose(body, m.position + Vec2::Y * (6. * scale), m.angle, true);
            }
            ep.step(TankControls::default());
            ep.observation_into(&sensor, &mut obs).unwrap();
            assert_eq!(&obs.tank_extras[14..16], &[0., 0.]);
            assert_eq!(obs.self_goal[18], 0.);
        }
    }

    #[test]
    fn tank_observation_is_finite_and_renders_cleanly() {
        for pattern in ClockTankCoursePattern::ALL {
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
    fn paired_ranges_have_the_selected_distance_grade_and_cover() {
        use ClockTankCoursePattern::*;
        for pattern in ClockTankCoursePattern::ALL {
            let seeds: &[u64] = if pattern == TankRange {
                &[
                    42,
                    42 | (1 << 10),
                    42 | TankCase::RANGE_CEASEFIRE_BIT,
                    42 | (1 << 10) | TankCase::RANGE_CEASEFIRE_BIT,
                    315,
                    315 | (1 << 10),
                    315 | TankCase::RANGE_CEASEFIRE_BIT,
                    315 | (1 << 10) | TankCase::RANGE_CEASEFIRE_BIT,
                ]
            } else {
                &[42, 42 | (1 << 10), 315, 315 | (1 << 10)]
            };
            for &seed in seeds {
                let case = TankCase::seeded(seed, pattern, false);
                let a = TankEpisode::new(case, TankDriver::External).unwrap();
                let b = TankEpisode::new(
                    TankCase {
                        entrance_right: true,
                        ..case
                    },
                    TankDriver::External,
                )
                .unwrap();
                let left = a.tick_sample().unwrap();
                let right = b.tick_sample().unwrap();
                let (aw, ad) = a.state.parts().unwrap();
                let (bw, bd) = b.state.parts().unwrap();
                assert_eq!(ad.tank_states(aw), bd.tank_states(bw), "{case:?}");
                assert_eq!(left.position, right.enemy_position);
                assert_eq!(right.position, left.enemy_position);
                assert_eq!(a.stats().patrol, pattern == TankPatrol);
                let immediate_fire = matches!(pattern, TankHills | TankDigits | TankDuel)
                    || (pattern == TankRange && !case.range_delayed_fire());
                assert_eq!(a.has_fire_target(), immediate_fire, "{case:?}");
                match pattern {
                    TankPatrol => {
                        for sample in [left, right] {
                            let dx = sample.move_goal.unwrap().x - sample.position.x;
                            assert!(dx * sample.facing > 0.);
                            let band = if case.second_variant() {
                                15.0..=18.0
                            } else {
                                12.0..=15.0
                            };
                            assert!(band.contains(&dx.abs()), "{case:?} {dx}");
                        }
                    }
                    TankRange => {
                        assert!((left.position.y - right.position.y).abs() < 0.1);
                        let dx = right.position.x - left.position.x;
                        let expected_band = if case.second_variant() {
                            56.0..=80.0
                        } else {
                            36.0..=56.0
                        };
                        assert!(
                            (expected_band.start() - 0.5..=expected_band.end() + 0.5).contains(&dx),
                            "walled TankRange span out of bounds ({case:?}): dx={dx}"
                        );
                        assert!((dx - case.range_width().unwrap()).abs() < 0.5);
                        let wall = case.range_wall().expect("walled range");
                        assert!(wall.height >= 6.0 && wall.half_width >= 5.0);
                        let place = ad.placement();
                        let crest_y = find_hill_surface_y(
                            aw,
                            place.origin.x,
                            place.origin.y + 12.0,
                            place.origin.y - 12.0,
                            &[],
                        )
                        .expect("central range wall surface");
                        let deck_y = left.position.y - 1.1 * place.scale;
                        assert!(
                            crest_y - deck_y >= wall.height - 0.6,
                            "central wall must stand at least {:.1} m above deck: {crest_y} vs {deck_y}",
                            wall.height
                        );
                        if !case.range_delayed_fire() {
                            let delayed_case = TankCase::seeded(
                                case.seed | TankCase::RANGE_CEASEFIRE_BIT,
                                TankRange,
                                false,
                            );
                            assert_eq!(delayed_case.range_width(), case.range_width());
                            assert_eq!(delayed_case.range_wall(), case.range_wall());
                            let delayed_ep =
                                TankEpisode::new(delayed_case, TankDriver::External).unwrap();
                            let d_left = delayed_ep.tick_sample().unwrap();
                            let (dw, dd) = delayed_ep.state.parts().unwrap();
                            let d_crest = find_hill_surface_y(
                                dw,
                                dd.placement().origin.x,
                                dd.placement().origin.y + 12.0,
                                dd.placement().origin.y - 12.0,
                                &[],
                            )
                            .expect("delayed central range wall surface");
                            assert_eq!(d_left.position, left.position);
                            assert_eq!(d_left.enemy_position, left.enemy_position);
                            assert!((d_crest - crest_y).abs() < 1e-4);
                        }
                    }
                    TankHills => {
                        let dy = left.position.y - right.position.y;
                        assert!(dy.abs() > 1., "{case:?}: {dy}");
                        assert_eq!(dy < 0., case.second_variant());
                    }
                    TankCover => match &a.state {
                        Battlefield::Clock(c) => {
                            assert!(tanks_event(c).unwrap().with_digits && !case.pines())
                        }
                        Battlefield::Pines(g) => assert!(case.pines() && g.grass().is_some()),
                    },
                    TankDigits | TankDuel => assert!(case.with_digits()),
                }
            }
        }
    }

    #[test]
    fn open_widescreen_ranges_have_no_digit_ceiling() {
        // On an 11:6 display this crest forces a lane change for standing
        // numerals. A 16:9 display still has enough clearance.
        let layout = crate::layout::Layout::new(11. / 6.);
        let open = super::super::placement(layout, None, None).unwrap().spawn_x;
        let seed = 900;
        assert_ne!(
            super::super::placement(layout, None, Some(seed))
                .unwrap()
                .spawn_x,
            open
        );
        for pattern in [
            ClockTankCoursePattern::TankHills,
            ClockTankCoursePattern::TankRange,
        ] {
            let mut case = TankCase::seeded(seed, pattern, false);
            (case.width, case.height) = (1760, 960);
            let ep = TankEpisode::new(case, TankDriver::External).unwrap();
            let expected = case.range_width().map_or(open, |w| [-w * 0.5, w * 0.5]);
            assert_eq!(ep.duel().unwrap().placement().spawn_x, expected);
        }
    }

    #[test]
    fn digit_impacts_include_loose_blocks_only_in_clock_cover() {
        let clock = TankCase::seeded(42, ClockTankCoursePattern::TankCover, false);
        let pines = TankCase {
            seed: 42 | TankCase::variant_bit(clock.pattern),
            ..clock
        };
        let loose = PhysicsId::new(super::super::canonical::TANKS_CELLS.start);
        for body in [super::super::digits::BODY, loose] {
            assert!(clock.digit_body(body));
            assert!(!pines.digit_body(body));
        }
        assert!(!clock.digit_body(PhysicsId::new(super::super::canonical::TANKS_CELLS.end)));
    }

    #[test]
    fn cover_uses_real_pines_and_clock_and_the_dummy_never_returns_fire() {
        for seed in [42, 42 | (1 << 10)] {
            let case = TankCase::seeded(seed, ClockTankCoursePattern::TankCover, false);
            let mut ep = TankEpisode::new(case, TankDriver::Scripted).unwrap();
            assert!(!ep.render_frame().layers.is_empty());
            while ep.controls_active() {
                ep.step(TankControls::default());
            }
            assert_eq!(ep.last_enemy_shots, 0);
            assert_eq!(ep.unauthorized_shots(), 0);
            assert!(ep.stats().shots > 0);
            assert!(!ep.duel().unwrap().shot_observations().is_empty());
        }
    }

    #[test]
    fn self_splash_and_pre_launch_driving_cannot_earn_proximity() {
        let case = TankCase::seeded(42, ClockTankCoursePattern::TankRange, false);
        let mut ep = TankEpisode::new(case, TankDriver::External).unwrap();
        ep.step(TankControls {
            fire: true,
            ..Default::default()
        });
        // In-flight proximity must not leak before we know who took damage.
        while ep.duel().unwrap().shot_observations().is_empty() {
            assert!(ep.controls_active());
            assert_eq!(ep.progress().crossing_milli, 0);
            ep.step(TankControls::default());
        }
        let mut shot = ep.duel().unwrap().shot_observations()[0];
        shot.launch.origin = Vec2::ZERO;
        shot.launch.target = Vec2::new(40., 0.);
        shot.closest = 20.;
        shot.damage = [0.; 2];
        assert_eq!(shell_approach(&shot, 0), Some((0.5, false)));
        assert_eq!(shell_approach(&shot, 1), None);
        shot.launch.origin.x = 20.;
        assert_eq!(shell_approach(&shot, 0), None);
        shot.launch.origin.x = 30.;
        shot.closest = 9.;
        assert!(!shell_approach(&shot, 0).unwrap().1);
        shot.closest = 5.;
        assert_eq!(shell_approach(&shot, 0), Some((0.5, true)));
        shot.damage[0] = 1.;
        assert_eq!(shell_approach(&shot, 0), None);
        shot.damage[0] = 0.;
        shot.launch.blocked_barrel = true;
        assert_eq!(shell_approach(&shot, 0), None);
    }

    #[test]
    fn fine_height_and_recent_impact_observe_only_the_order_and_own_shots() {
        let case = TankCase::seeded(42, ClockTankCoursePattern::TankHills, false);
        let mut ep = TankEpisode::new(case, TankDriver::External).unwrap();
        let sensor = ep.shared_sensor().unwrap();
        let mut obs = CreatureObservation::default();
        ep.observation_into(&sensor, &mut obs).unwrap();
        assert_eq!(obs.tank_extras[16..19], [0.; 3]);
        assert!(obs.tank_extras[19] < -0.1);
        assert_eq!(obs.tank_extras[20], 1.);
        assert!((obs.tank_extras[19] - obs.self_goal[1] * 12.5).abs() < 1e-5);
        ep.step(TankControls {
            fire: true,
            ..Default::default()
        });
        while ep.duel().unwrap().shot_observations().is_empty() {
            assert!(ep.controls_active());
            ep.step(TankControls::default());
        }
        ep.observation_into(&sensor, &mut obs).unwrap();
        assert_eq!(obs.tank_extras[18], 1.);
        let duel = ep.duel().unwrap();
        let hit = duel
            .placement()
            .point_to_world(duel.shot_observations()[0].end);
        let delta = hit - ep.tick_sample().unwrap().position;
        assert!((obs.tank_extras[16] * 150. - delta.x).abs() < 0.001);
        assert!((obs.tank_extras[17] * 150. - delta.y).abs() < 0.001);
        ep.enemy_observation_into(&sensor, &mut obs).unwrap();
        assert_eq!(obs.tank_extras[16..19], [0.; 3]);
        for _ in 0..120 {
            ep.step(TankControls::default());
        }
        ep.observation_into(&sensor, &mut obs).unwrap();
        assert_eq!(obs.tank_extras[16..19], [0.; 3]);
    }

    #[test]
    fn driving_through_the_patrol_goal_does_not_complete_the_visit() {
        let case = TankCase::seeded(42, ClockTankCoursePattern::TankPatrol, false);
        let mut ep = TankEpisode::new(case, TankDriver::External).unwrap();
        let goal = ep.active_move_goal().unwrap();
        let mut entered = false;
        while ep.controls_active() {
            let progress = ep.step(TankControls {
                drive_milli: 1000,
                ..Default::default()
            });
            let sample = ep.tick_sample().unwrap();
            if sample.position.distance_to(goal) <= HOLD_FIRE_PATROL_ARRIVAL_RADIUS {
                assert!(sample.velocity.length() > STOP_SPEED);
                entered = true;
            } else if entered {
                assert_eq!(progress.outcome, None);
                assert_eq!(ep.patrol_turn_tick(), None);
                assert_eq!(ep.active_move_goal(), Some(goal));
                assert_eq!(progress.crossings, 2);
                return;
            }
        }
        panic!("Expected a pass through the waypoint");
    }

    #[test]
    fn reference_obeys_patrol_stops_and_hits_open_targets_from_both_seats() {
        use ClockTankCoursePattern::*;
        for pattern in [TankPatrol, TankRange, TankHills] {
            for seed in [17, 142_u64 << 32, 231 | (1_u64 << 10), 765 | (1_u64 << 10)] {
                for right in [false, true] {
                    let case = TankCase::seeded(seed, pattern, right);
                    let mut ep = TankEpisode::new(case, TankDriver::Scripted).unwrap();
                    while ep.controls_active() {
                        ep.step(TankControls::default());
                    }
                    let stats = ep.stats();
                    assert_eq!(
                        ep.progress().outcome,
                        Some(ClockDuckOutcome::Exited),
                        "{case:?} {stats:?}"
                    );
                    assert_eq!(stats.unauthorized_shots, 0);
                    assert_eq!(stats.patrol, pattern == TankPatrol);
                    assert_eq!(stats.shots == 0, stats.patrol);
                    assert_eq!(stats.hits == 0, stats.patrol);
                }
            }
        }
    }

    #[test]
    fn unauthorized_fire_blocks_exit_and_scores_below_holding_fire() {
        for pattern in [
            ClockTankCoursePattern::TankCover,
            ClockTankCoursePattern::TankPatrol,
        ] {
            let seed = 42;
            let case = TankCase::seeded(seed, pattern, false);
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
        assert!(ep.stats().self_killed && ep.stats().self_damage > 0.);
        assert_eq!(ep.stats().hits, 0);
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
    fn scripted_tank_wins_majority_of_t4_digits_and_t5_duels() {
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

    #[test]
    fn walled_range_blocks_flat_five_degree_fire_and_punishes_charging_the_wall() {
        for base in [42u64, 19] {
            for range_bit in [0u64, 1 << 10] {
                for delay_bit in [0u64, TankCase::RANGE_CEASEFIRE_BIT] {
                    let seed = base | range_bit | delay_bit;
                    for entrance_right in [false, true] {
                        let case = TankCase::seeded(
                            seed,
                            ClockTankCoursePattern::TankRange,
                            entrance_right,
                        );
                        let mut ep = TankEpisode::new(case, TankDriver::External).unwrap();
                        let charge_dir: i16 = if entrance_right { -1000 } else { 1000 };
                        while ep.controls_active() {
                            let elev_deg = ep
                                .state
                                .parts()
                                .unwrap()
                                .1
                                .pilot_control(ep.own_slot)
                                .elevation
                                .to_degrees();
                            let fire = ep.has_fire_target() && elev_deg <= 5.5;
                            ep.step(TankControls {
                                drive_milli: charge_dir,
                                aim_milli: -1000,
                                power_milli: 1000,
                                fire,
                            });
                        }
                        let stats = ep.stats();
                        let (_, duel) = ep.state.parts().unwrap();
                        let own_launches: Vec<f32> = duel
                            .shot_observations()
                            .iter()
                            .filter(|s| s.launch.owner == ep.own_slot)
                            .map(|s| s.launch.elevation.to_degrees())
                            .collect();
                        assert_eq!(
                            stats.unauthorized_shots, 0,
                            "authorized 5-degree regression must not trigger ceasefire ({case:?})"
                        );
                        assert!(
                            stats.shots > 0 && !own_launches.is_empty(),
                            "test must actually fire authorized 5-degree rounds ({case:?})"
                        );
                        assert!(
                            own_launches.iter().all(|&deg| deg <= 5.5),
                            "all launches must be at ~5° mechanical stop ({case:?}): {own_launches:?}"
                        );
                        assert_eq!(
                            stats.hits, 0,
                            "flat 5-degree fire must not hit across the range wall ({case:?}): stats={stats:?}"
                        );
                        assert_ne!(
                            ep.progress().outcome,
                            Some(ClockDuckOutcome::Exited),
                            "flat 5-degree charge must not win walled TankRange ({case:?}): stats={stats:?}"
                        );
                        assert!(
                            stats.self_damage > 0.0 || stats.self_killed,
                            "charging the range wall while firing flat must incur self-damage ({case:?}): stats={stats:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn walled_range_ceasefire_enforces_delayed_fire_independently_of_distance() {
        for range_bit in [0u64, 1 << 10] {
            for entrance_right in [false, true] {
                let immediate = TankCase::seeded(
                    42 | range_bit,
                    ClockTankCoursePattern::TankRange,
                    entrance_right,
                );
                let immediate_ep = TankEpisode::new(immediate, TankDriver::External).unwrap();
                assert!(
                    immediate_ep.has_fire_target(),
                    "immediate cell must authorize fire at tick 0 ({immediate:?})"
                );

                let delayed = TankCase::seeded(
                    42 | range_bit | TankCase::RANGE_CEASEFIRE_BIT,
                    ClockTankCoursePattern::TankRange,
                    entrance_right,
                );
                let mut ep = TankEpisode::new(delayed, TankDriver::External).unwrap();
                assert!(
                    !ep.has_fire_target(),
                    "delayed cell must hold fire during opening ceasefire ({delayed:?})"
                );
                // Fire once before authorization and confirm early fire records
                // an unauthorized shot and blocks credit / Exited.
                let mut fired_early = false;
                while ep.controls_active() {
                    if !fired_early {
                        ep.step(TankControls {
                            fire: true,
                            ..TankControls::default()
                        });
                        fired_early = ep.unauthorized_shots() > 0;
                    } else {
                        ep.step(TankControls::default());
                    }
                }
                let stats = ep.stats();
                assert!(
                    stats.unauthorized_shots > 0,
                    "firing during delayed-fire ceasefire must record unauthorized shots ({delayed:?})"
                );
                assert_eq!(stats.hits, 0);
                assert_eq!(stats.damage_dealt, 0.0);
                assert_ne!(
                    ep.progress().outcome,
                    Some(ClockDuckOutcome::Exited),
                    "early fire during delayed-fire ceasefire must prevent Exited ({delayed:?})"
                );
            }
        }
    }

    #[test]
    fn patrol_ends_cleanly_if_unauthorized_fire_destroys_enemy() {
        let case = TankCase::seeded(42, ClockTankCoursePattern::TankPatrol, false);
        let mut ep = TankEpisode::new(case, TankDriver::External).unwrap();
        let sensor = ep.shared_sensor().unwrap();
        let mut obs = CreatureObservation::default();
        // Aim and fire directly at the dummy enemy on the exact patrol terrain
        // until the enemy is destroyed, confirming the patrol terminates
        // cleanly instead of running past duel aftermath/withdrawal.
        while ep.controls_active() {
            ep.observation_into(&sensor, &mut obs).unwrap();
            let saved_drill = std::mem::replace(&mut ep.drill, RangeDrill::Combat);
            let controls = ep.scripted_controls();
            ep.drill = saved_drill;
            ep.step(controls);
            assert!(
                ep.duel().is_some(),
                "duel must remain attached through patrol completion"
            );
        }
        assert!(ep.unauthorized_shots() > 0);
        assert!(
            ep.progress().tick < VISIT_TICKS,
            "patrol should end promptly once unauthorized fire destroys the enemy (ended at tick {})",
            ep.progress().tick
        );
        assert_eq!(ep.progress().outcome, Some(ClockDuckOutcome::TimedOut));
    }

    #[test]
    fn scripted_artillery_clears_all_four_walled_range_cells_from_both_sides() {
        let mut wins = 0usize;
        let mut total = 0usize;
        for base in [7u64, 19, 42, 101, 315, 777] {
            for range_bit in [0u64, 1 << 10] {
                for delay_bit in [0u64, TankCase::RANGE_CEASEFIRE_BIT] {
                    for entrance_right in [false, true] {
                        total += 1;
                        let case = TankCase::seeded(
                            base | range_bit | delay_bit,
                            ClockTankCoursePattern::TankRange,
                            entrance_right,
                        );
                        let mut ep = TankEpisode::new(case, TankDriver::Scripted).unwrap();
                        while ep.controls_active() {
                            ep.step(TankControls::default());
                        }
                        let stats = ep.stats();
                        assert_eq!(
                            stats.unauthorized_shots, 0,
                            "scripted artillery must obey delayed TankRange ceasefire ({case:?})"
                        );
                        if ep.progress().outcome == Some(ClockDuckOutcome::Exited) {
                            wins += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(
            wins, total,
            "scripted artillery should clear 100% of walled TankRange drills ({wins}/{total})"
        );
    }
}
