//! The tank_polar_v5 sensor contract shared by Clock, training and standalone duels.
use engine_common::{ClockTankBrainMode, brain_controls::TankControls};
use engine_core::Vec2;
use engine_rapier::{
    cannon,
    navigation::NavigationGoal,
    tank,
    world::{
        BodyId, PhysicsWorld,
        polar::{
            PolarSensor,
            policy::{
                CreatureBody, CreatureContext, CreatureObservation, DISTANCE_SCALE, ObjectKind,
                stamp_polar_hazards_from_objects,
            },
        },
    },
};

use crate::{Duel, ScorchedState, SeatControls, host::TankControlState};

/// Recent fire and damage signals for one live seat. Each pilot starts with
/// a clean history, even when taking over a tank in the middle of a fight.
#[derive(Default)]
pub struct TankHistory {
    last_shots: u64,
    last_shot_tick: Option<u64>,
    last_health: Option<f32>,
    last_hit_tick: Option<u64>,
}

impl TankHistory {
    pub fn taking_over(shots: u64) -> Self {
        Self {
            last_shots: shots,
            ..Default::default()
        }
    }

    pub fn observe_duel(
        &mut self,
        state: &ScorchedState,
        slot: usize,
        previous: TankControls,
        sensor: &PolarSensor,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let (health, _, _, shots) = state.tank_summary(slot);
        let (shot_age, hit_age) = self.sample(state.tick, Some((shots, health)));
        state.tank_observation_into(slot, previous, shot_age, hit_age, sensor, out)
    }

    pub fn sample(&mut self, tick: u64, telemetry: Option<(u64, f32)>) -> (u64, u64) {
        if let Some((shots, health)) = telemetry {
            if shots > self.last_shots {
                self.last_shots = shots;
                self.last_shot_tick = Some(tick);
            }
            if self
                .last_health
                .is_some_and(|previous| health + 0.5 < previous)
            {
                self.last_hit_tick = Some(tick);
            }
            self.last_health = Some(health);
        }
        (
            self.last_shot_tick.map_or(300, |t| tick.saturating_sub(t)),
            self.last_hit_tick.map_or(180, |t| tick.saturating_sub(t)),
        )
    }
}

pub const TANK_BODY_LENGTH: f32 = 4.0;
const TANK_WIDTH: f32 = 4.0;
const TANK_HEIGHT: f32 = 2.2;

/// A shootable target fed into [`observe_tank_into`] as `ObjectKind::ClockExit`.
/// Both Clock Tanks and Spacewars tanks can supply `0..N` targets (enemy tanks,
/// turrets, ships, or explicitly targeted structures); Clock digits stay
/// ordinary solid obstacles unless explicitly listed here.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TankTargetMarker {
    pub body: BodyId,
    pub health_fraction: f32,
}

/// Optional command channels for a neural tank (`tank_polar_v5`):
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

/// Populates a `tank_polar_v5` [`CreatureObservation`] (`31` shared creature
/// self features + `21` tank extras = `52`) from a live
/// [`Duel`] inside `world`, so both training (`TankEpisode`) and live
/// autonomous neural tanks share the exact same observation contract.
#[allow(clippy::too_many_arguments)]
pub fn observe_tank_into(
    world: &PhysicsWorld,
    duel: &Duel,
    slot: usize,
    orders: TankOrders<'_>,
    remaining_seconds: f32,
    prev_controls: TankControls,
    last_shot_ticks_ago: u64,
    took_hit_ticks_ago: u64,
    sensor: &PolarSensor,
    out: &mut CreatureObservation,
) -> Result<(), &'static str> {
    if slot >= duel.tanks.len() {
        return Err("invalid tank slot");
    }
    duel.observe_tank_into(
        world,
        slot,
        duel.pilot_control(slot),
        orders,
        remaining_seconds,
        prev_controls,
        last_shot_ticks_ago,
        took_hit_ticks_ago,
        sensor,
        out,
    )
}

impl Duel {
    pub(super) fn set_external_seat(&mut self, slot: usize, controls: Option<SeatControls>) {
        if slot < 2 {
            if self.external_seats[slot].is_some() != controls.is_some() {
                self.driving[slot].handoff();
            }
            self.external_seats[slot] = controls;
        }
    }

    /// Reads turret, power, reload, and shell-count telemetry for tank `slot`,
    /// used to construct `tank_polar_v5` observations without ballistic solvers.
    pub(super) fn tank_control_state(&self, slot: usize, next_shot: u64) -> TankControlState {
        let tank = self.tanks[slot];
        let min_power = cannon::MIN_POWER;
        let max_power = self.placement.max_power();
        let span = (max_power - min_power).max(1e-3);
        let power_fraction = ((tank.speed - min_power) / span).clamp(0.0, 1.0);
        let own_shells_in_flight = self.shells_of(slot);
        let enemy_shells_in_flight = self.shells_of(1 - slot);
        let reload_ready = self.firing
            && self.playable(slot)
            && cannon::may_fire(
                self.tick,
                next_shot,
                own_shells_in_flight,
                self.shells.len(),
            )
            .is_ok();
        let remaining_reload = next_shot.saturating_sub(self.tick);
        let reload_progress = if remaining_reload == 0 {
            1.0
        } else {
            (1.0 - remaining_reload as f32 / cannon::RELOAD_TICKS as f32).clamp(0.0, 1.0)
        };
        TankControlState {
            elevation: tank.elevation,
            facing: tank.facing,
            speed: tank.speed,
            min_power,
            max_power,
            power_fraction,
            reload_ready,
            reload_progress,
            health_fraction: (tank.health / engine_rapier::tank::FULL_HEALTH).clamp(0.0, 1.0),
            frame_integrity: tank.frame.integrity(),
            shots: tank.shots,
            own_shells_in_flight,
            enemy_shells_in_flight,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn observe_tank_into(
        &self,
        world: &PhysicsWorld,
        slot: usize,
        ctrl: TankControlState,
        orders: TankOrders<'_>,
        remaining_seconds: f32,
        prev_controls: TankControls,
        last_shot_ticks_ago: u64,
        took_hit_ticks_ago: u64,
        sensor: &PolarSensor,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        if slot >= self.tanks.len() || self.retired[slot].is_some() {
            return Err("observed tank is no longer present");
        }
        let own = self.tanks[slot];
        let own_motion = world.motion(own.body).ok_or("missing tank body")?;
        let scale = self.placement.scale;

        let primary_fire_target = orders
            .fire_targets
            .iter()
            .filter_map(|marker| {
                let motion = world.motion(marker.body)?;
                let dist_sq = (motion.position - own_motion.position).length_squared();
                Some((dist_sq, *marker, motion))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, marker, motion)| (marker, motion));

        // The battlefield is level with world +Y up. Report tire contact
        // independently of both the CPU's driving policy and its firing stance.
        let wheels = self.wheel_contacts(world, slot);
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
            NavigationGoal::target(0, own_motion.position, Vec2::ZERO)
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
        );
            cannon::MAX_ROUNDS];
        let mut shell_count = 0usize;
        for shell in &self.shells {
            if shell_count < cannon::MAX_ROUNDS {
                active_shells[shell_count] = (shell.body, shell.owner == slot);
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
                } else if let Some(&(_, is_own)) =
                    shells_slice.iter().find(|(id, _)| *id == body_id)
                {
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
        let (pitch_sin, pitch_cos) = libm::sincosf(own_motion.angle);
        // Keep the actual impact in world coordinates for two seconds (a
        // reload takes 1.25 s). This is where our shot landed relative to
        // us now, with no target-relative error or suggested correction.
        let (impact, recency) = self
            .shot_observations()
            .iter()
            .rev()
            .take_while(|shot| self.tick.saturating_sub(shot.tick) <= 120)
            .find(|shot| {
                shot.launch.owner == slot
                    && !matches!(shot.termination, "expired" | "out of bounds")
            })
            .map_or((Vec2::ZERO, 0.), |shot| {
                let age = self.tick.saturating_sub(shot.tick + 1);
                let delta = self.placement.point_to_world(shot.end) - own_motion.position;
                (
                    delta / (DISTANCE_SCALE * body.body_length),
                    1. - age as f32 / 120.,
                )
            });
        // Keep the 150 m vector and also report both world components
        // over three body lengths. With no order, neither channel is active.
        let has_goal = orders.move_goal.is_some()
            || primary_fire_target.is_some()
            || orders.fire_point.is_some();
        let near = |delta: f32| {
            if has_goal {
                (delta * (DISTANCE_SCALE / 3.)).clamp(-1., 1.)
            } else {
                0.
            }
        };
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
            (ctrl.own_shells_in_flight as f32 / cannon::MAX_ROUNDS_PER_CANNON as f32)
                .clamp(0.0, 1.0),
            (ctrl.enemy_shells_in_flight as f32 / cannon::MAX_ROUNDS_PER_CANNON as f32)
                .clamp(0.0, 1.0),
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
            impact.x,
            impact.y,
            recency,
            near(out.self_goal[1]),
            near(out.self_goal[0]),
        ];
        Ok(())
    }
}

impl ScorchedState {
    /// Only offer saved brains when the client has loaded a compatible roster.
    pub fn enable_pilots(&mut self, mode: ClockTankBrainMode) {
        self.pilot_mode = Some(mode);
    }

    /// Terrain and plant experiments have permanent control schemes of their own.
    pub fn supports_pilots(&self) -> bool {
        self.response.is_none() && self.grass_experiment().is_none()
    }

    pub(super) fn ordinary_duel(&self) -> bool {
        let c = &self.config;
        self.supports_pilots()
            && c.course.is_none()
            && !c.hillside
            && !c.roof
            && !c.undercut
            && c.drop_height.is_none()
            && c.bombardment_seconds == 0
    }

    /// A player or neural pilot gets the actual remaining reload, never
    /// the scripted opener, repositioning delay or five-second cadence.
    pub(super) fn release_scripted_waits(&mut self) {
        if self.ordinary_duel() {
            for slot in 0..2 {
                if !self.is_cpu_controlled(slot) && self.tanks[slot].next_shot != u64::MAX {
                    self.tanks[slot].next_shot = self.tanks[slot].reloaded_at;
                }
            }
        }
    }

    pub fn pilot_mode(&self) -> Option<ClockTankBrainMode> {
        self.pilot_mode.filter(|_| self.ordinary_duel())
    }

    pub(super) fn pilots_enabled(&self) -> bool {
        matches!(
            self.pilot_mode(),
            Some(ClockTankBrainMode::Neural | ClockTankBrainMode::Mix)
        )
    }

    pub fn pilot_seat(&self, slot: usize) -> bool {
        slot < 2 && self.bot_seat(slot) && self.pilots_enabled()
    }

    pub(super) fn next_pilot(&mut self) {
        use ClockTankBrainMode::*;
        match self.pilot_mode() {
            Some(Mix) => self.pilot_mode = Some(Neural),
            Some(Neural) => {
                self.pilot_mode = Some(Scripted);
                self.config.cpu_policy = [crate::CpuPolicy::Sweep; 2];
                self.config.cpu_dodging = [false; 2];
            }
            Some(Scripted)
                if self.config.cpu_policy[0] == crate::CpuPolicy::Plotted
                    && self.config.dodges(0) =>
            {
                self.pilot_mode = Some(Mix)
            }
            _ => self.config.next_cpu(),
        }
    }

    pub(super) fn pilot_label(&self) -> &'static str {
        match self.pilot_mode() {
            Some(ClockTankBrainMode::Neural) => "Neural",
            Some(ClockTankBrainMode::Mix) => "Mix",
            _ => self.config.cpu_label(0),
        }
    }

    /// The same enemy order and 25-second time input as a Clock visit. Standalone
    /// duels can last longer, in which case the countdown stays at zero.
    pub fn tank_observation_into(
        &self,
        slot: usize,
        prev_controls: TankControls,
        last_shot_ticks_ago: u64,
        took_hit_ticks_ago: u64,
        sensor: &PolarSensor,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let enemy = self.tanks.get(slot ^ 1).ok_or("invalid tank slot")?;
        let target = (enemy.health > 0.).then_some(TankTargetMarker {
            body: enemy.body,
            health_fraction: (enemy.health / tank::FULL_HEALTH).clamp(0., 1.),
        });
        let orders = TankOrders {
            fire_targets: target.as_slice(),
            ..Default::default()
        };
        // Inference precedes binding the new seat. Read the cannon's own
        // deadline even on the first tick of a takeover.
        let ctrl = self
            .duel
            .tank_control_state(slot, self.tanks[slot].reloaded_at);
        self.duel.observe_tank_into(
            self.world(),
            slot,
            ctrl,
            orders,
            (25 * u64::from(crate::FIXED_HZ)).saturating_sub(self.tick) as f32 * crate::DT,
            prev_controls,
            last_shot_ticks_ago,
            took_hit_ticks_ago,
            sensor,
            out,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Command, Controls, ScorchedAction, ScorchedConfig, ScorchedScenario,
        host::{self, HostedDuel, Placement},
    };
    use std::time::Duration;

    #[test]
    fn standalone_senses_match_a_hosted_duel_from_both_ends() {
        let config = ScorchedConfig {
            demo: true,
            grass: crate::grass::Preset::Bare,
            ..Default::default()
        };
        let game = ScorchedState::new(config, 19);
        let mut world = ScorchedState::mechanics();
        assert!(host::capture_contacts(&mut world));
        let mut duel = HostedDuel::attach(&mut world, config, 19, Placement::standalone()).unwrap();
        // Tank training opens both neural seats without a scripted delay.
        duel.reset_reload(0);
        duel.reset_reload(1);
        world.step(crate::DT);
        let sensor = PolarSensor::shared_for_body_length(TANK_BODY_LENGTH).unwrap();
        let previous = TankControls {
            drive_milli: -500,
            aim_milli: 250,
            power_milli: 125,
            fire: true,
        };
        for slot in 0..2 {
            let enemy = duel.tanks(&world)[1 - slot];
            let target = TankTargetMarker {
                body: enemy.body,
                health_fraction: 1.0,
            };
            let orders = TankOrders {
                fire_targets: &[target],
                ..Default::default()
            };
            let mut hosted = CreatureObservation::default();
            let mut standalone = CreatureObservation::default();
            observe_tank_into(
                &world,
                duel.active_duel().unwrap(),
                slot,
                orders,
                1500. * crate::DT,
                previous,
                54,
                18,
                &sensor,
                &mut hosted,
            )
            .unwrap();
            game.tank_observation_into(slot, previous, 54, 18, &sensor, &mut standalone)
                .unwrap();
            assert!(hosted == standalone, "different inputs for seat {slot}");
            assert_eq!(standalone.tank_extras[3..5], [1., 1.]);
            assert_eq!(standalone.self_goal[27..31], [-0.5, 0.25, 0.125, 1.]);
            assert_eq!(standalone.tank_extras[10..12], [0., 1.]);
        }
    }

    #[test]
    fn stationary_pilots_can_fire_immediately_and_keep_the_real_reload_through_handoffs() {
        let dt = Duration::from_nanos(16_666_667);
        let fire = TankControls {
            drive_milli: 1000,
            fire: true,
            ..Default::default()
        };
        for demo in [false, true] {
            let mut game = ScorchedState::new(
                ScorchedConfig {
                    demo,
                    cpu_driving: false,
                    ..Default::default()
                },
                42,
            );
            game.enable_pilots(ClockTankBrainMode::Neural);
            ScorchedScenario::step_with_pilots(&mut game, &[], dt, |_| [Some(fire); 2]);
            assert_eq!(game.tanks[0].shots, u64::from(demo));
            assert_eq!(game.tanks[1].shots, 1);
            assert_eq!(game.driving_diagnostics()[1].track_speed, 0.);
            for _ in 1..20 {
                ScorchedScenario::step_with_pilots(&mut game, &[], dt, |_| [Some(fire); 2]);
            }
            game.set_two_player(true);
            assert_eq!(game.reload_ticks(1), cannon::RELOAD_TICKS - 20);
        }
        // A scripted pilot fires at tick 0 and plans its next shot at tick 300.
        // Taking over 20 ticks later leaves exactly 55 ticks on the cannon.
        let mut game = ScorchedState::new(
            ScorchedConfig {
                demo: true,
                cpu_driving: false,
                ..Default::default()
            },
            42,
        );
        for _ in 0..20 {
            ScorchedScenario::step_with_pilots(&mut game, &[], dt, |_| [None; 2]);
        }
        assert_eq!(game.tanks[0].shots, 1);
        assert_eq!(game.reload_ticks(0), 280);
        let mut human = game.clone();
        human.command(Command::Demo);
        assert_eq!(human.reload_ticks(0), cannon::RELOAD_TICKS - 20);
        human.command(Command::Select);
        assert_eq!(human.reload_ticks(1), 0);
        game.enable_pilots(ClockTankBrainMode::Mix);
        ScorchedScenario::step_with_pilots(&mut game, &[], dt, |_| [Some(fire), None]);
        assert_eq!(game.tanks[0].shots, 1);
        assert_eq!(game.reload_ticks(0), cannon::RELOAD_TICKS - 21);
        assert_eq!(game.reload_ticks(1), 279);
    }

    #[test]
    fn knockout_keeps_the_pilot_names_and_stops_the_guns() {
        let mut game = ScorchedState::new(
            ScorchedConfig {
                demo: true,
                ..Default::default()
            },
            42,
        );
        game.enable_pilots(ClockTankBrainMode::Neural);
        let dt = Duration::from_nanos(16_666_667);
        ScorchedScenario::step_with_pilots(&mut game, &[], dt, |_| {
            [Some(TankControls::default()); 2]
        });
        game.tanks[1].health = 0.;
        ScorchedScenario::step_with_pilots(&mut game, &[], dt, |state| {
            assert!(!state.fighting());
            assert!(state.pilot_seat(0) && state.pilot_seat(1));
            [Some(TankControls {
                fire: true,
                ..Default::default()
            }); 2]
        });
        assert_eq!(game.shots, 0);
        let frame = game.render_with_pilots(800., 480., [Some("birch"), Some("cedar")]);
        for name in ["birch", "cedar", "NN · 0"] {
            assert!(
                frame.layers.iter().flat_map(|l| &l.primitives).any(
                    |p| matches!(p, engine_common::RenderPrimitive::Text(t) if t.text == name)
                ),
                "{name}"
            );
        }
    }

    #[test]
    fn a_swapped_player_keeps_their_own_throttle_and_the_next_join_cancels_brain_fire() {
        let mut game = ScorchedState::new(ScorchedConfig::default(), 41);
        game.enable_pilots(ClockTankBrainMode::Neural);
        let dt = Duration::from_secs_f64(1. / 60.);
        let request = TankControls {
            drive_milli: -1000,
            ..Default::default()
        };
        let human = ScorchedAction::Controls(Controls {
            drive: 1.,
            ..Default::default()
        })
        .encode();
        ScorchedScenario::step_with_pilots(
            &mut game,
            &[ScorchedAction::Command(Command::Select).encode()],
            dt,
            |_| [Some(request); 2],
        );
        ScorchedScenario::step_with_pilots(&mut game, &[human], dt, |_| [Some(request); 2]);
        let [first, second] = game.driving_diagnostics();
        assert!(first.track_speed < 0. && second.track_speed > 0.);
        assert!(game.external_seats[1].is_none());
        let join = ScorchedAction::SeatControls {
            player: 1,
            controls: SeatControls {
                aim: 1.,
                ..Default::default()
            },
        }
        .encode();
        ScorchedScenario::step_with_pilots(&mut game, &[join], dt, |state| {
            assert!(state.config.two_player);
            [Some(TankControls {
                fire: true,
                ..request
            }); 2]
        });
        assert_eq!(game.external_seats, [None, None]);
        assert_eq!(game.shots, 0);
    }
}
