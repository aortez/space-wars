//! Closed-loop Clock Tanks & Scorched Earth training episodes
//! (`tank_controls_v1` + `tank_polar_v1`), covering T0 (`TankRange`),
//! T1 (`TankDigits` with real destructible Clock digits and return fire), and
//! T2 (`TankDuel` against dodging / plotted CPUs), plus a scripted reference
//! driver proving solvability using the exact same continuous `TankControls`.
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
        BallCastOptions, BodyId, CollisionGroups, PhysicsWorld,
        polar::{
            PolarSensor,
            policy::{CreatureBody, CreatureContext, CreatureObservation, ObjectKind},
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

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TankTickSample {
    pub position: Vec2,
    pub velocity: Vec2,
    pub enemy_position: Vec2,
    pub elevation: f32,
    pub facing: f32,
    pub power_fraction: f32,
    pub reload_ready: bool,
    pub own_health: f32,
    pub enemy_health: f32,
    pub own_shots: u64,
    pub hits_landed: u32,
    pub supported: bool,
}

/// Populates a `tank_polar_v1` [`CreatureObservation`] (`31` shared creature
/// self features + `10` tank turret/reload/combat extras = `41`) from a live
/// [`HostedDuel`] inside `world`, so both training (`TankEpisode`) and live
/// autonomous neural tanks share the exact same observation contract.
#[allow(clippy::too_many_arguments)]
pub fn observe_tank_into(
    world: &PhysicsWorld,
    duel: &HostedDuel,
    slot: usize,
    remaining_seconds: f32,
    prev_controls: TankControls,
    last_shot_ticks_ago: u64,
    took_hit_ticks_ago: u64,
    sensor: &PolarSensor,
    out: &mut CreatureObservation,
) -> Result<(), &'static str> {
    let tanks = duel.tanks(world);
    let own = tanks[slot];
    let enemy = tanks[1 - slot];
    if !own.present {
        return Err("observed tank is no longer present");
    }
    let scale = duel.placement().scale;
    let ctrl = duel.tank_control_state(slot);
    let enemy_ctrl = duel.tank_control_state(1 - slot);
    let body = CreatureBody {
        id: own.body,
        body_length: TANK_BODY_LENGTH * scale,
        width: TANK_WIDTH * scale,
        height: TANK_HEIGHT * scale,
        top_speed: tank::DRIVE_SPEED * scale,
        jump_height: 0.0,
        gravity: world.gravity(),
        health_fraction: ctrl.health_fraction,
        support: duel.tank_support_contact(world, slot),
        energy_fraction: ctrl.frame_integrity.clamp(0.0, 1.0),
        can_run: false,
        can_dive: false,
    };
    let context = CreatureContext {
        goal: NavigationGoal::target(
            enemy.body.entity.value(),
            enemy.motion.position,
            enemy.motion.linear_velocity,
        ),
        remaining_seconds: remaining_seconds.max(0.0),
        previous_move: f32::from(prev_controls.drive_milli) / 1000.0,
        previous_jump: false,
        previous_run: false,
        previous_dive: false,
    };

    let own_entity = own.body.entity;
    let enemy_body = enemy.body;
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

    body.observe_with_landmarks_into(
        world,
        sensor,
        context,
        &[],
        |body_id| {
            if body_id == enemy_body {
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

    // Store previous controls in exact `tank_controls_v1` slot order:
    // [27] drive, [28] aim, [29] power, [30] fire.
    out.self_goal[27] = f32::from(prev_controls.drive_milli) / 1000.0;
    out.self_goal[28] = f32::from(prev_controls.aim_milli) / 1000.0;
    out.self_goal[29] = f32::from(prev_controls.power_milli) / 1000.0;
    out.self_goal[30] = if prev_controls.fire { 1.0 } else { 0.0 };

    let barrel_dir = cannon::direction(ctrl.elevation, ctrl.facing, Vec2::Y);
    out.tank_extras = [
        barrel_dir.y,
        barrel_dir.x,
        ctrl.power_fraction,
        if ctrl.reload_ready { 1.0 } else { 0.0 },
        ctrl.reload_progress,
        enemy_ctrl.health_fraction,
        (ctrl.own_shells_in_flight as f32 / cannon::MAX_ROUNDS_PER_CANNON as f32).clamp(0.0, 1.0),
        (ctrl.enemy_shells_in_flight as f32 / cannon::MAX_ROUNDS_PER_CANNON as f32).clamp(0.0, 1.0),
        (last_shot_ticks_ago as f32 / 300.0).clamp(0.0, 1.0),
        (1.0 - took_hit_ticks_ago as f32 / 180.0).clamp(0.0, 1.0),
    ];
    Ok(())
}

pub struct TankEpisode {
    case: TankCase,
    driver: TankDriver,
    state: ClockState,
    own_slot: usize,
    enemy_slot: usize,
    tick: u64,
    initial_dist: f32,
    enemy_start_health: f32,
    last_own_health: f32,
    last_enemy_health: f32,
    last_own_shots: u64,
    last_shot_tick: Option<u64>,
    took_hit_tick: Option<u64>,
    min_shell_dist: f32,
    hits_landed: u32,
    best_progress_milli: u32,
    prev_controls: TankControls,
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
        let mut rng = StdRng::seed_from_u64(case.seed ^ 0x5441_4e4b_4550_5331);
        let with_digits = case.pattern != ClockTankCoursePattern::TankRange;
        let font = match case.pattern {
            ClockTankCoursePattern::TankRange => ClockFont::Classic,
            ClockTankCoursePattern::TankDigits | ClockTankCoursePattern::TankDuel => {
                ClockFont::ALL[rng.random_range(0..ClockFont::ALL.len())]
            }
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
        // (nor the stationary target tank in T0 `TankRange`).
        {
            let event = tanks_event_mut(&mut state).ok_or("tanks event missing")?;
            event
                .duel
                .set_external_seat(own_slot, Some(SeatControls::default()));
            if case.pattern == ClockTankCoursePattern::TankRange {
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
            if case.pattern != ClockTankCoursePattern::TankRange {
                event.duel.reset_reload(enemy_slot);
            }
            event.combat_ticks = 0;
            event.fire_opened = Some(0);
        }
        let (initial_dist, own_start_health, enemy_start_health) = {
            let world = state.arena.held(OWNER).ok_or("tanks arena unavailable")?;
            let event = tanks_event(&state).ok_or("tanks event missing")?;
            let tanks = event.duel.tanks(world);
            let dist = (tanks[enemy_slot].motion.position - tanks[own_slot].motion.position)
                .length()
                .max(20.0);
            (
                dist,
                tanks[own_slot].health.max(1.0),
                tanks[enemy_slot].health.max(1.0),
            )
        };

        Ok(Self {
            case,
            driver,
            state,
            own_slot,
            enemy_slot,
            tick: 0,
            initial_dist,
            enemy_start_health,
            last_own_health: own_start_health,
            last_enemy_health: enemy_start_health,
            last_own_shots: 0,
            last_shot_tick: None,
            took_hit_tick: None,
            min_shell_dist: initial_dist,
            hits_landed: 0,
            best_progress_milli: 0,
            prev_controls: TankControls::default(),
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

    pub fn controls_active(&self) -> bool {
        self.outcome.is_none()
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
            remaining_seconds,
            self.prev_controls,
            last_shot_ticks_ago,
            took_hit_ticks_ago,
            sensor,
            out,
        )
    }

    pub fn step(&mut self, external_controls: TankControls) -> DuckProgress {
        if self.outcome.is_some() {
            return self.progress();
        }
        let controls = match self.driver {
            TankDriver::External => external_controls,
            TankDriver::Scripted => self.scripted_controls(),
        };
        self.prev_controls = controls;
        if let Some(event) = tanks_event_mut(&mut self.state) {
            event
                .duel
                .set_external_seat(self.own_slot, Some(SeatControls::from(controls)));
            if self.case.pattern == ClockTankCoursePattern::TankRange {
                event
                    .duel
                    .set_external_seat(self.enemy_slot, Some(SeatControls::default()));
            }
        }
        ClockScenario::step(&mut self.state, &[], TICK);
        self.tick += 1;
        self.update_progress();
        if self.outcome.is_none() && self.tick >= VISIT_TICKS {
            self.outcome = Some(ClockDuckOutcome::TimedOut);
        }
        self.progress()
    }

    fn update_progress(&mut self) {
        let Some(world) = self.state.arena.held(OWNER) else {
            return;
        };
        let Some(event) = tanks_event(&self.state) else {
            return;
        };
        let tanks = event.duel.tanks(world);
        let own = tanks[self.own_slot];
        let enemy = tanks[self.enemy_slot];
        let own_entity = own.body.entity;
        let enemy_pos = enemy.motion.position;

        if own.shots > self.last_own_shots {
            self.last_own_shots = own.shots;
            self.last_shot_tick = Some(self.tick);
        }
        if own.health + 0.5 < self.last_own_health {
            self.took_hit_tick = Some(self.tick);
        }
        self.last_own_health = own.health;

        // Track closest approach of our own rounds (in flight and at burst).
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

        if enemy.health + 1.0 < self.last_enemy_health {
            let own_caused =
                event.duel.impacts().iter().any(|imp| {
                    imp.source.owner == own_entity && imp.absorbed[self.enemy_slot] > 0.5
                });
            if own_caused || self.last_own_shots > 0 {
                self.hits_landed = self.hits_landed.saturating_add(1);
            }
        }
        self.last_enemy_health = enemy.health;

        let damage_pct = ((self.enemy_start_health - enemy.health)
            .clamp(0.0, self.enemy_start_health)
            / self.enemy_start_health)
            .clamp(0.0, 1.0);
        let approach = (1.0 - self.min_shell_dist / self.initial_dist).clamp(0.0, 1.0);
        let progress_milli = (approach * 600.0 + damage_pct * 399.0).round() as u32;
        self.best_progress_milli = self.best_progress_milli.max(progress_milli.min(999));

        if own.health <= 0.0 || !own.present {
            self.outcome = Some(ClockDuckOutcome::Fell);
        } else if enemy.health <= 0.0 || !enemy.present {
            self.outcome = Some(ClockDuckOutcome::Exited);
            self.best_progress_milli = 1000;
        }
    }

    pub fn progress(&self) -> DuckProgress {
        let damage_pct = ((self.enemy_start_health - self.last_enemy_health)
            .clamp(0.0, self.enemy_start_health)
            / self.enemy_start_health)
            .clamp(0.0, 1.0);
        let damage_chunks = (damage_pct * 4.0).floor() as u32;
        DuckProgress {
            tick: self.tick,
            crossings: damage_chunks.min(4),
            crossing_milli: self.best_progress_milli,
            cleared: self.hits_landed,
            crossing_cleared: self.hits_landed,
            gap_reached: self.min_shell_dist <= NEAR_MISS_RADIUS,
            landings: self.hits_landed,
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
            elevation: ctrl.elevation,
            facing: ctrl.facing,
            power_fraction: ctrl.power_fraction,
            reload_ready: ctrl.reload_ready,
            own_health: own.health,
            enemy_health: enemy.health,
            own_shots: own.shots,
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
            // Health fill
            let fill_color = if is_own {
                RenderColor::rgba(0.28, 0.94, 0.76, 0.95)
            } else {
                RenderColor::rgba(0.98, 0.45, 0.30, 0.95)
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
            // Cyan downward pointer chevron over the trained tank.
            if is_own {
                let cx = t.motion.position.x;
                let tip_y = bar_y + bar_h + 0.45 * scale;
                let top_y = tip_y + 1.2 * scale;
                let hw = 0.95 * scale;
                frame.push_primitive(
                    96,
                    RenderPrimitive::Polygon(RenderPolygon {
                        points: vec![
                            RenderPoint::new(cx, tip_y),
                            RenderPoint::new(cx - hw, top_y),
                            RenderPoint::new(cx + hw, top_y),
                        ],
                        fill: Some(Fill::new(RenderColor::rgba(0.32, 0.92, 1.0, 0.95))),
                        stroke: None,
                    }),
                );
            }
        }
        frame
    }

    /// Reference artillery controller using ONLY ordinary `tank_controls_v1`
    /// actions (`drive_milli`, `aim_milli`, `power_milli`, `fire`). Solves
    /// analytical ballistics across unobstructed elevation arcs, blasts through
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
        let ctrl = event.duel.tank_control_state(self.own_slot);
        let scale = event.duel.placement().scale;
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
        } else if best_blocked.is_none_or(|(best_dist, _, _)| obstructed_dist > best_dist) {
            best_blocked = Some((obstructed_dist, theta, speed));
        }
    }

    best_clean
        .map(|(_, e, s)| (e, s))
        .or_else(|| best_blocked.map(|(_, e, s)| (e, s)))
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

#[cfg(test)]
mod tests {
    use super::*;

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
                // Enemy tank is visible as priority ClockExit object.
                let enemy_col = ObjectKind::ClockExit as usize;
                assert!(
                    obs.objects
                        .iter()
                        .any(|row| row[0] == 1.0 && row[enemy_col] == 1.0),
                    "enemy tank missing from objects on {pattern:?}"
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
        let total = 16usize;
        for seed in 1..=8u64 {
            for entrance_right in [false, true] {
                let case =
                    TankCase::seeded(seed * 17, ClockTankCoursePattern::TankRange, entrance_right);
                let mut ep = TankEpisode::new(case, TankDriver::Scripted).unwrap();
                while ep.controls_active() {
                    ep.step(TankControls::default());
                }
                if ep.progress().outcome == Some(ClockDuckOutcome::Exited) {
                    wins += 1;
                }
            }
        }
        assert_eq!(
            wins, total,
            "scripted tank should achieve 100% win rate on T0 TankRange ({wins}/{total})"
        );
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
