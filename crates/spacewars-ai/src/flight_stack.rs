//! Composed learned flight stack for gameplay: the navigation network chooses
//! a heading and speed from the planner's goal every six ticks, and the motor
//! network flies steering, thrust and brake at 60 Hz. The driver keeps the task
//! clock, dwell count and held command that the headless environment kept, so
//! both networks see the observations they were qualified on. There is no
//! native controller, fallback or rescue here: an unsupported ship state or a
//! refused command is an error the host decides about.
use crate::learned_flight::FlightPolicyFile;
use crate::learned_motor::{MotorPolicy, MotorPolicyFile};
use crate::learned_navigation::{NavigationOutput, NavigationPolicy};
use engine_common::Action;
use engine_core::Vec2;
use engine_rapier::navigation::NavigationSample;
pub use engine_rapier::navigation::{GoalOutcome, GoalProgress, NavigationGoal};
use engine_rapier::world::polar::PolarSensor;
use scenario_spacewars::{
    PlayerId,
    surface_sortie::{
        SurfaceFlightAction, SurfaceSortieAction, SurfaceSortieState, SurfaceWingAction,
        flight_environment::{
            ArrivalCriteria, FlightAction, flight_sensor_config,
            motor::{self, MotorCommand},
        },
        flight_policy_observation::{FlightPolicyContext, FlightPolicyObservation},
    },
};
use serde::Serialize;
use std::fmt;

pub const STACK_ID: &str = "learned_flight_stack_v1";
pub const STACK_ID_V2: &str = "learned_flight_stack_v2";
pub const STACK_ID_V3: &str = "learned_flight_stack_v3";
/// Ticks each navigation command is held while the motor network flies it,
/// the cadence the motor environment's reference sense keeps too.
pub const HOLD_TICKS: u32 = motor::COMMAND_HOLD_TICKS;
pub const MAX_DEADLINE_TICKS: u32 = 1800;

const NAVIGATION_EXPORT: &[u8] =
    include_bytes!("../fixtures/learned-flight-stack-v1/navigation.json");
const MOTOR_EXPORT: &[u8] = include_bytes!("../fixtures/learned-flight-stack-v1/motor.json");
const NAVIGATION_EXPORT_V2: &[u8] =
    include_bytes!("../fixtures/learned-flight-stack-v2/navigation.json");
const MOTOR_EXPORT_V2: &[u8] = include_bytes!("../fixtures/learned-flight-stack-v2/motor.json");
const NAVIGATION_EXPORT_V3: &[u8] =
    include_bytes!("../fixtures/learned-flight-stack-v3/navigation.json");
const MOTOR_EXPORT_V3: &[u8] = include_bytes!("../fixtures/learned-flight-stack-v3/motor.json");

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlightStackError {
    /// An export does not carry the contract the stack expects.
    Load(String),
    Goal(&'static str),
    /// The ship is not in a state the stack was qualified to fly.
    Observation(&'static str),
    Inference(&'static str),
    /// The navigation network issued a command the contract refuses.
    Command(&'static str),
    /// Decisions come once per tick, in order, for the goal's attempt.
    Tick,
    /// The attempt has ended; a goal with a new id starts another.
    Ended(GoalOutcome),
}

impl fmt::Display for FlightStackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Load(reason) => write!(f, "flight stack export: {reason}"),
            Self::Goal(reason) | Self::Observation(reason) | Self::Inference(reason) => {
                f.write_str(reason)
            }
            Self::Command(reason) => write!(f, "navigation command refused: {reason}"),
            Self::Tick => f.write_str("flight stack decisions must advance one tick at a time"),
            Self::Ended(GoalOutcome::Arrived) => f.write_str("goal reached; issue a new goal"),
            Self::Ended(GoalOutcome::Deadline) => {
                f.write_str("goal deadline passed; issue a new goal")
            }
        }
    }
}

impl std::error::Error for FlightStackError {}

/// The two exported networks of the composed stack.
pub struct FlightStack {
    navigation: NavigationPolicy,
    motor: MotorPolicy,
}

impl FlightStack {
    pub fn from_files(
        navigation: FlightPolicyFile,
        motor: MotorPolicyFile,
    ) -> Result<Self, FlightStackError> {
        let navigation = NavigationPolicy::from_file(navigation)
            .map_err(|e| FlightStackError::Load(e.into()))?;
        let motor = MotorPolicy::from_file(motor).map_err(|e| FlightStackError::Load(e.into()))?;
        if navigation.contract() != motor.contract() {
            return Err(FlightStackError::Load(
                "navigation and motor command contracts differ".into(),
            ));
        }
        Ok(Self { navigation, motor })
    }

    /// The command contract both networks share.
    pub fn contract(&self) -> u32 {
        self.motor.contract()
    }

    /// The retained exports under `fixtures/learned-flight-stack-v1`: the
    /// LF-083 fitted navigation network over the LF-078 v4 fitted motor network.
    pub fn retained() -> Result<Self, FlightStackError> {
        Self::embedded(NAVIGATION_EXPORT, MOTOR_EXPORT)
    }

    /// The retained exports under `fixtures/learned-flight-stack-v2`: the
    /// LF-091 refitted navigation network over the LF-091 v6 fitted motor
    /// network, the match-envelope stack with goal-relative commands.
    pub fn retained_v2() -> Result<Self, FlightStackError> {
        Self::embedded(NAVIGATION_EXPORT_V2, MOTOR_EXPORT_V2)
    }

    /// The retained exports under `fixtures/learned-flight-stack-v3`: the
    /// LF-100 refitted navigation network over the LF-100 v8 fitted motor
    /// network, the match-envelope stack whose commands carry a turn sense.
    pub fn retained_v3() -> Result<Self, FlightStackError> {
        Self::embedded(NAVIGATION_EXPORT_V3, MOTOR_EXPORT_V3)
    }

    fn embedded(navigation: &[u8], motor: &[u8]) -> Result<Self, FlightStackError> {
        let navigation = serde_json::from_slice(navigation)
            .map_err(|e| FlightStackError::Load(e.to_string()))?;
        let motor =
            serde_json::from_slice(motor).map_err(|e| FlightStackError::Load(e.to_string()))?;
        Self::from_files(navigation, motor)
    }

    pub fn navigation(&self) -> &NavigationPolicy {
        &self.navigation
    }

    pub fn motor(&self) -> &MotorPolicy {
        &self.motor
    }
}

/// Default arrival and deadline for the retained flight stack.
pub fn flight_goal(id: u64, position: Vec2, velocity: Vec2) -> NavigationGoal {
    ArrivalCriteria::default().goal(id, position, velocity, MAX_DEADLINE_TICKS)
}

/// The retained policy only understands flight tolerances and a 30 s window.
/// Reject any requirement that would be lost in its 35 self fields.
struct FlightRequest {
    goal: NavigationGoal,
    arrival: ArrivalCriteria,
    deadline_ticks: u32,
}

impl FlightRequest {
    fn new(goal: NavigationGoal) -> Result<Self, FlightStackError> {
        let bad = FlightStackError::Goal("invalid navigation goal");
        let (Some(rule), Some(deadline_ticks)) = (goal.arrival, goal.deadline_ticks) else {
            return Err(bad);
        };
        let (Some(velocity), Some(spin)) = (rule.max_speed, rule.max_spin) else {
            return Err(bad);
        };
        if !goal.valid()
            || deadline_ticks > MAX_DEADLINE_TICKS
            || rule.radius <= 0.
            || velocity <= 0.
            || rule.dwell_ticks == 0
            || rule.require_grounded
            || rule.require_balanced
            || rule.facing.is_some()
        {
            return Err(bad);
        }
        Ok(Self {
            goal,
            arrival: ArrivalCriteria {
                position: rule.radius,
                velocity,
                spin,
                dwell_ticks: rule.dwell_ticks,
            },
            deadline_ticks,
        })
    }

    fn context(
        &self,
        progress: GoalProgress,
        previous_action: FlightAction,
    ) -> FlightPolicyContext {
        FlightPolicyContext {
            target_position: self.goal.position,
            target_velocity: self.goal.velocity,
            arrival: self.arrival,
            elapsed_ticks: progress.elapsed_ticks,
            dwell_ticks: progress.dwell_ticks,
            deadline_ticks: self.deadline_ticks,
            previous_action,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StackDecision {
    pub tick: u64,
    pub goal_id: u64,
    pub progress: GoalProgress,
    /// The absolute heading and speed the motor network is flying.
    pub command: MotorCommand,
    /// The navigation network's output on the ticks it issued the command.
    pub navigation: Option<NavigationOutput>,
    pub action: FlightAction,
}

struct Attempt {
    goal_id: u64,
    progress: GoalProgress,
    command: Option<MotorCommand>,
    command_ticks: u32,
}

/// Per-ship runtime state: the sensor, the attempt clock and the held command.
/// The host sets the ship's learned flight control mode, calls `decide` once
/// per tick before stepping, and applies the returned action.
pub struct FlightStackDriver {
    player: usize,
    sensor: PolarSensor,
    attempt: Option<Attempt>,
    last: Option<StackDecision>,
}

impl FlightStackDriver {
    pub fn new(player: usize) -> Result<Self, FlightStackError> {
        Ok(Self {
            player,
            sensor: PolarSensor::new(flight_sensor_config())
                .map_err(FlightStackError::Observation)?,
            attempt: None,
            last: None,
        })
    }

    pub fn player(&self) -> usize {
        self.player
    }

    pub fn last(&self) -> Option<&StackDecision> {
        self.last.as_ref()
    }

    /// The observation the navigation network would see for the goal on the
    /// current attempt's clock, for diagnostics; `decide` reads its own.
    pub fn observation(
        &self,
        state: &SurfaceSortieState,
        goal: NavigationGoal,
    ) -> Result<FlightPolicyObservation, FlightStackError> {
        let own = state
            .free_flight_observation(self.player)
            .ok_or(FlightStackError::Observation("flight state unavailable"))?;
        let attempt = self.attempt.as_ref().filter(|a| a.goal_id == goal.id);
        let context = FlightRequest::new(goal)?.context(
            attempt.map_or_else(GoalProgress::default, |a| a.progress),
            FlightAction {
                steering: own.applied[0],
                thrust: own.applied[1],
                brake: own.applied[2],
            },
        );
        state
            .flight_policy_observation(self.player, &self.sensor, context)
            .map_err(FlightStackError::Observation)
    }

    /// One decision for the current tick. Repeating a tick returns the same
    /// decision; a skipped tick is an error; a goal with a new id starts a
    /// fresh attempt immediately, including a new navigation command.
    pub fn decide(
        &mut self,
        stack: &FlightStack,
        state: &SurfaceSortieState,
        goal: NavigationGoal,
    ) -> Result<StackDecision, FlightStackError> {
        let request = FlightRequest::new(goal)?;
        if goal.velocity.length() > stack.navigation.max_speed() {
            return Err(FlightStackError::Goal("invalid navigation goal"));
        }
        let frame = state
            .flight_frame(self.player, goal.position, goal.velocity)
            .map_err(FlightStackError::Observation)?;
        let tick = frame.world_tick;
        let continuing = self.attempt.as_ref().is_some_and(|a| a.goal_id == goal.id);
        if continuing {
            if let Some(last) = &self.last {
                if last.tick == tick {
                    return Ok(last.clone());
                }
                if last.tick + 1 != tick {
                    return Err(FlightStackError::Tick);
                }
            }
            if let Some(outcome) = self.attempt.as_ref().and_then(|a| a.progress.outcome) {
                return Err(FlightStackError::Ended(outcome));
            }
        }
        let own = state
            .free_flight_observation(self.player)
            .ok_or(FlightStackError::Observation("flight state unavailable"))?;
        if !continuing {
            self.attempt = Some(Attempt {
                goal_id: goal.id,
                progress: GoalProgress::default(),
                command: None,
                command_ticks: 0,
            });
            self.last = None;
        }
        let attempt = self.attempt.as_mut().expect("attempt exists");
        attempt
            .progress
            .observe(
                tick,
                goal,
                NavigationSample {
                    position: frame.center_of_mass,
                    velocity: frame.velocity,
                    spin: frame.spin,
                    ..Default::default()
                },
            )
            .map_err(FlightStackError::Observation)?;
        // The controls the ship applied on the previous tick, as the
        // environment records its previous action.
        let previous_action = FlightAction {
            steering: own.applied[0],
            thrust: own.applied[1],
            brake: own.applied[2],
        };
        // The sensors sweep only on the ticks the navigation network decides;
        // the motor network's inputs come from the ship state alone.
        let navigation = if attempt.command.is_none() || attempt.command_ticks >= HOLD_TICKS {
            let context = request.context(attempt.progress, previous_action);
            let observation = state
                .flight_policy_observation(self.player, &self.sensor, context)
                .map_err(FlightStackError::Observation)?;
            let output = stack
                .navigation
                .infer(&observation.inputs)
                .map_err(FlightStackError::Inference)?;
            // A v2 command is relative to the goal; the goal's velocity in
            // the pilot's planet frame is added here, exactly.
            attempt.command = Some(
                output
                    .command
                    .absolute_under(
                        stack.navigation.contract(),
                        frame.angle,
                        goal.velocity - own.frame_velocity,
                        stack.navigation.max_speed(),
                    )
                    .map_err(FlightStackError::Command)?,
            );
            attempt.command_ticks = 0;
            Some(output)
        } else {
            None
        };
        let command = attempt.command.expect("command issued");
        let inputs = motor::command_inputs_for(
            stack.motor.contract(),
            state,
            self.player,
            previous_action,
            command,
        )
        .map_err(FlightStackError::Inference)?;
        let action = stack
            .motor
            .infer(&inputs)
            .map_err(FlightStackError::Inference)?
            .action;
        attempt.command_ticks += 1;
        let decision = StackDecision {
            tick,
            goal_id: goal.id,
            progress: attempt.progress,
            command,
            navigation,
            action,
        };
        self.last = Some(decision.clone());
        Ok(decision)
    }
}

/// The three scenario actions that apply a flight action to a ship exactly as
/// the headless environment applies one: analog steering, analog thrust and
/// brake, wings open.
pub fn flight_actions(action: FlightAction, owner: PlayerId) -> [Action; 3] {
    [
        SurfaceSortieAction {
            horizontal: action.steering,
            primary_held: false,
            brake_held: false,
            interact_held: false,
            claim_held: false,
        }
        .encode(owner),
        SurfaceFlightAction {
            thrust: action.thrust,
            brake: action.brake,
        }
        .encode(owner),
        SurfaceWingAction { closed: false }.encode(owner),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_common::Scenario;
    use scenario_spacewars::surface_sortie::{
        SurfaceSortieScenario,
        flight_environment::{FLIGHT_DT, FlightEnvironment, FlightOutcome, FlightTask},
    };

    fn goal_of(env: &FlightEnvironment, id: u64) -> NavigationGoal {
        let task = &env.trace().task;
        task.arrival.goal(
            id,
            env.frame().target_position,
            task.goal_velocity,
            task.deadline_ticks,
        )
    }

    #[test]
    fn flight_keeps_exact_limits_and_refuses_unrepresentable_arrivals() {
        use engine_rapier::navigation::{ArrivalCriteria as Criteria, Facing};
        let limits = ArrivalCriteria {
            position: 0.37,
            velocity: 1.5,
            spin: 0.,
            dwell_ticks: 19,
        };
        let goal = limits.goal(7, Vec2::X, Vec2::Y, 161);
        let context = FlightRequest::new(goal)
            .unwrap()
            .context(GoalProgress::default(), FlightAction::default());
        assert_eq!(context.target_position, goal.position);
        assert_eq!(context.target_velocity, goal.velocity);
        assert_eq!(context.arrival, limits);
        assert_eq!(context.deadline_ticks, 161);
        let criteria = goal.arrival.unwrap();
        let rejected = |bad: NavigationGoal| {
            assert!(bad.valid());
            assert!(matches!(
                FlightRequest::new(bad),
                Err(FlightStackError::Goal(_))
            ));
        };
        rejected(NavigationGoal {
            arrival: None,
            ..goal
        });
        rejected(NavigationGoal {
            deadline_ticks: None,
            ..goal
        });
        rejected(NavigationGoal {
            deadline_ticks: Some(4050),
            ..goal
        });
        for rule in [
            Criteria {
                max_speed: None,
                ..criteria
            },
            Criteria {
                max_speed: Some(0.),
                ..criteria
            },
            Criteria {
                max_spin: None,
                ..criteria
            },
            Criteria {
                require_grounded: true,
                ..criteria
            },
            Criteria {
                require_balanced: true,
                ..criteria
            },
            Criteria {
                facing: Some(Facing {
                    direction: Vec2::X,
                    min_dot: 0.9,
                }),
                ..criteria
            },
            Criteria {
                dwell_ticks: 0,
                ..criteria
            },
        ] {
            rejected(NavigationGoal {
                arrival: Some(rule),
                ..goal
            });
        }
    }

    #[test]
    fn retained_exports_load_with_their_contracts() {
        let stack = FlightStack::retained().unwrap();
        assert_eq!(stack.contract(), 1);
        assert!(stack.motor().infer(&[0.0; 18]).is_ok());
        let stack = FlightStack::retained_v2().unwrap();
        assert_eq!(stack.contract(), 2);
        assert_eq!(stack.navigation().max_speed(), 60.0);
        assert!(stack.motor().infer(&[0.0; 18]).is_ok());
        let stack = FlightStack::retained_v3().unwrap();
        assert_eq!(stack.contract(), 3);
        assert_eq!(stack.navigation().max_speed(), 60.0);
        assert!(stack.motor().infer(&[0.0; 22]).is_ok());
        assert!(stack.motor().infer(&[0.0; 18]).is_err());
    }

    #[test]
    fn a_lifted_v3_stack_flies_the_v2_fixtures_identically() {
        let navigation: FlightPolicyFile = serde_json::from_slice(NAVIGATION_EXPORT_V2).unwrap();
        let motor: MotorPolicyFile = serde_json::from_slice(MOTOR_EXPORT_V2).unwrap();
        let lifted = FlightStack::from_files(
            crate::learned_navigation::lifted_to_v3(navigation),
            crate::learned_motor::lifted_to_v3(motor),
        )
        .unwrap();
        assert_eq!(lifted.contract(), 3);
        assert!(lifted.motor().infer(&[0.0; 22]).is_ok());
        assert!(lifted.motor().infer(&[0.0; 18]).is_err());
        let retained = FlightStack::retained_v2().unwrap();
        let mut env = FlightEnvironment::new(FlightTask::default()).unwrap();
        let mut lifted_env = FlightEnvironment::new(FlightTask::default()).unwrap();
        let (mut driver, mut lifted_driver) = (
            FlightStackDriver::new(0).unwrap(),
            FlightStackDriver::new(0).unwrap(),
        );
        let goal = goal_of(&env, 1);
        let mut ticks = 0;
        while env.progress().outcome.is_none() {
            let decision = driver.decide(&retained, env.state(), goal).unwrap();
            let other = lifted_driver
                .decide(&lifted, lifted_env.state(), goal)
                .unwrap();
            assert_eq!(other.action, decision.action, "tick {ticks}");
            assert_eq!(other.command, decision.command, "tick {ticks}");
            assert_eq!(other.command.advisory, [0.0; 4]);
            assert_eq!(other.progress, decision.progress);
            if let Some(navigation) = &other.navigation {
                assert_eq!(navigation.sense_latent, Some(0.0));
                assert_eq!(
                    navigation.command,
                    decision.navigation.as_ref().unwrap().command
                );
            }
            env.step(decision.action).unwrap();
            lifted_env.step(other.action).unwrap();
            ticks += 1;
        }
        assert_eq!(env.progress().outcome, Some(FlightOutcome::Success));
        assert_eq!(lifted_env.progress().outcome, Some(FlightOutcome::Success));
    }

    #[test]
    fn driver_keeps_the_environment_clock_and_arrives_on_the_default_task() {
        let stack = FlightStack::retained().unwrap();
        let mut env = FlightEnvironment::new(FlightTask::default()).unwrap();
        let mut driver = FlightStackDriver::new(0).unwrap();
        let goal = goal_of(&env, 1);
        let mut last = None;
        while env.progress().outcome.is_none() {
            let decision = driver.decide(&stack, env.state(), goal).unwrap();
            let progress = env.progress();
            assert_eq!(decision.progress.elapsed_ticks, progress.elapsed_ticks);
            assert_eq!(decision.progress.dwell_ticks, progress.dwell_ticks);
            assert_eq!(decision.progress.errors, env.frame().errors);
            assert_eq!(
                decision.navigation.is_some(),
                progress.elapsed_ticks.is_multiple_of(HOLD_TICKS)
            );
            assert_eq!(driver.decide(&stack, env.state(), goal).unwrap(), decision);
            env.step(decision.action).unwrap();
            last = Some(decision);
        }
        assert_eq!(env.progress().outcome, Some(FlightOutcome::Success));
        let decision = driver.decide(&stack, env.state(), goal).unwrap();
        assert_eq!(decision.progress.outcome, Some(GoalOutcome::Arrived));
        assert_eq!(decision.progress.dwell_ticks, 30);
        assert_eq!(
            decision.progress.elapsed_ticks,
            last.unwrap().progress.elapsed_ticks + 1
        );
        // The same tick repeats the decision; the ended attempt refuses the
        // next tick, which a neutral step of the ended world supplies.
        assert_eq!(driver.decide(&stack, env.state(), goal).unwrap(), decision);
        let mut state = env.state().clone();
        SurfaceSortieScenario::step(&mut state, &[], FLIGHT_DT);
        assert_eq!(
            driver.decide(&stack, &state, goal),
            Err(FlightStackError::Ended(GoalOutcome::Arrived))
        );
        let next = NavigationGoal { id: 2, ..goal };
        let again = driver.decide(&stack, &state, next).unwrap();
        assert_eq!(again.progress.elapsed_ticks, 0);
        assert_eq!(again.progress.dwell_ticks, 0);
        assert_eq!(again.progress.outcome, None);
        assert!(again.navigation.is_some());
        assert_eq!(
            again.progress.errors,
            state
                .flight_frame(0, goal.position, goal.velocity)
                .unwrap()
                .errors
        );
    }

    #[test]
    fn skipped_ticks_deadlines_and_bad_goals_are_explicit() {
        let stack = FlightStack::retained().unwrap();
        let mut env = FlightEnvironment::new(FlightTask::default()).unwrap();
        let mut driver = FlightStackDriver::new(0).unwrap();
        let mut goal = goal_of(&env, 1);
        goal.arrival.as_mut().unwrap().dwell_ticks = 5;
        goal.deadline_ticks = Some(12);
        for expected in 0..=12 {
            let decision = driver.decide(&stack, env.state(), goal).unwrap();
            assert_eq!(decision.progress.elapsed_ticks, expected);
            assert_eq!(
                decision.progress.outcome,
                (expected == 12).then_some(GoalOutcome::Deadline)
            );
            env.step(decision.action).unwrap();
        }
        assert_eq!(
            driver.decide(&stack, env.state(), goal),
            Err(FlightStackError::Ended(GoalOutcome::Deadline))
        );
        let goal = goal_of(&env, 2);
        driver.decide(&stack, env.state(), goal).unwrap();
        env.step(FlightAction::default()).unwrap();
        env.step(FlightAction::default()).unwrap();
        assert_eq!(
            driver.decide(&stack, env.state(), goal),
            Err(FlightStackError::Tick)
        );
        let fresh = driver
            .decide(&stack, env.state(), goal_of(&env, 3))
            .unwrap();
        assert_eq!(fresh.progress.elapsed_ticks, 0);
        for bad in [
            NavigationGoal {
                position: Vec2::new(f32::NAN, 0.0),
                ..goal
            },
            NavigationGoal {
                velocity: Vec2::new(21.0, 0.0),
                ..goal
            },
            NavigationGoal {
                deadline_ticks: Some(1801),
                ..goal
            },
            NavigationGoal {
                arrival: Some(engine_rapier::navigation::ArrivalCriteria {
                    dwell_ticks: 0,
                    ..goal.arrival.unwrap()
                }),
                ..goal
            },
        ] {
            assert_eq!(
                driver.decide(&stack, env.state(), bad),
                Err(FlightStackError::Goal("invalid navigation goal"))
            );
        }
    }

    #[test]
    fn flight_actions_encode_the_environment_triple() {
        let action = FlightAction {
            steering: -0.25,
            thrust: 0.5,
            brake: 1.0,
        };
        let [controls, analog, wings] = flight_actions(action, PlayerId::PLAYER_2);
        assert_eq!(
            SurfaceSortieAction::decode(&controls),
            Some((
                PlayerId::PLAYER_2,
                SurfaceSortieAction {
                    horizontal: -0.25,
                    primary_held: false,
                    brake_held: false,
                    interact_held: false,
                    claim_held: false,
                }
            ))
        );
        assert_eq!(
            SurfaceFlightAction::decode(&analog),
            Some((
                PlayerId::PLAYER_2,
                SurfaceFlightAction {
                    thrust: 0.5,
                    brake: 1.0
                }
            ))
        );
        assert_eq!(
            SurfaceWingAction::decode(&wings),
            Some((PlayerId::PLAYER_2, SurfaceWingAction { closed: false }))
        );
    }
}
