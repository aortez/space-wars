//! Small, deterministic controller. Decisions use observed motion, not the
//! actuator's configured top speed or jump impulse. No path search per frame.

use engine_common::{ClockDuckBehavior, ClockDuckJumpProfile};
use engine_core::Vec2;

use super::flow;
use super::planner::{self, Capabilities, Course, Plan};
use super::{DT, Obstacle};

#[path = "exit_controller.rs"]
mod exit;
#[path = "recovery_controller.rs"]
mod recovery;
#[path = "water_controller.rs"]
mod water;

#[derive(Clone, Copy)]
pub(crate) struct Observation {
    pub position: Vec2,
    pub velocity: Vec2,
    pub support_velocity: Vec2,
    /// Supporting foreign body's bounds, in entrance-relative X / world Y.
    pub debris: Option<(Vec2, Vec2)>,
    pub grounded: bool,
    pub blocked: bool,
    pub support: Option<usize>,
}

#[derive(Clone, Copy)]
pub(crate) enum Gait {
    Still,
    Walk,
    Run,
    Pace(f32),
    Sprint(f32),
}

pub(crate) struct Command {
    pub gait: Gait,
    pub direction: f32,
    pub jump: bool,
}

#[derive(Clone, Copy)]
pub(super) struct CourseContext<'a> {
    pub course: &'a Course,
    pub obstacles: &'a [Obstacle; 3],
    pub width: f32,
    pub radius: f32,
    pub floor: f32,
}

/// The pull a duck's moves were made for, in its radii a second squared. At
/// any other its moves keep their shape, slower or quicker as a fall is.
pub(crate) const PACE_PULL: f32 = 50.0;

/// The share of the difference between the gait's speed and the duck's that a
/// player's full push on the ground closes each second, at the duck's full
/// pace.
pub(super) const PUSH_RESPONSE: f32 = 6.0;
/// The share of the ground's push and drag that acts on a player's duck in
/// the air.
pub(super) const AIR_PUSH: f32 = 0.2;
/// The floor's friction on a player's duck, as a share of the drag on a duck
/// at run speed.
const FLOOR_FRICTION: f32 = 0.1;

/// Actuator tuning lives separately from the controller's learned capabilities.
pub(crate) struct Movement {
    pub walk_speed: f32,
    pub run_speed: f32,
    /// How fast the duck moves for its pull, as a share of its full pace,
    /// which it keeps at [`PACE_PULL`]. Its speeds go as this, and its
    /// acceleration as the pull, its square.
    pub pace: f32,
    pub gravity: f32,
    pub jump_height: f32,
}

impl Movement {
    /// A duck of `radius` on a course `width` wide, falling at `gravity`.
    pub fn new(width: f32, radius: f32, gravity: f32) -> Self {
        let pace = (gravity / (radius * PACE_PULL)).sqrt();
        Self {
            walk_speed: width / 7.0 * pace,
            run_speed: width / 5.0 * pace,
            pace,
            gravity,
            jump_height: radius * 4.5,
        }
    }

    /// The most the duck's horizontal speed changes in a tick.
    pub fn speed_change(&self) -> f32 {
        self.run_speed * DT * 6.0 * self.pace
    }

    /// How many ticks a move that takes `ticks` at the duck's full pace takes
    /// at its pace. The windows of its stunts are counted so: in the rises of
    /// its jump, which take as much longer as its pace is slower.
    pub fn ticks(&self, ticks: u32) -> u32 {
        (ticks as f32 / self.pace).round() as u32
    }

    pub fn speed(&self, gait: Gait) -> f32 {
        match gait {
            Gait::Still => 0.0,
            Gait::Walk => self.walk_speed,
            Gait::Run => self.run_speed,
            Gait::Pace(fraction) => self.run_speed * fraction.clamp(0.0, 1.0),
            Gait::Sprint(fraction) => self.run_speed * 1.5 * fraction.clamp(0.0, 1.0),
        }
    }

    /// The automatic duck's actuator: its speed moves toward the gait's speed
    /// at a fixed rate, on the ground and in the air. Its plans count on that.
    pub fn velocity_delta(&self, observed: Observation, command: &Command) -> Vec2 {
        let target = command.direction * self.speed(command.gait);
        Vec2::new(
            (target - observed.velocity.x).clamp(-self.speed_change(), self.speed_change()),
            self.jump_delta(observed, command),
        )
    }

    /// A player's actuator, for a person and a brain alike. On the ground the
    /// move pushes the duck, and two things push back: drag that grows with
    /// its speed, and the floor's friction, which does not. A full push
    /// settles at the gait's speed. A push weaker than the friction, which is
    /// an eleventh of a full walking push, leaves the duck where it stands,
    /// and a duck that nothing pushes stops and stays on what carries it. The
    /// air has no friction. There the push and the drag act at `AIR_PUSH` of
    /// their strength and balance at the move's share of the gait's speed: a
    /// jump keeps its speed while a full push holds, loses about two thirds
    /// of it by landing without one, and steers slowly.
    pub fn push_delta(&self, observed: Observation, command: &Command) -> Vec2 {
        let speed = self.speed(command.gait);
        let velocity = observed.velocity.x;
        let response = self.push_response();
        let change = if observed.grounded {
            let (push, friction) = self.floor_push(command.gait);
            let pushed = velocity + (command.direction * push - response * velocity) * DT;
            // Friction slows the duck and can stop it. It cannot turn it back.
            pushed - pushed.clamp(-friction * DT, friction * DT) - velocity
        } else {
            (command.direction * speed - velocity) * response * AIR_PUSH * DT
        };
        Vec2::new(change, self.jump_delta(observed, command))
    }

    /// The share of the gap to the gait's speed that a player's full push on
    /// the ground closes each second at the duck's pace, so that a push keeps
    /// its shape at any pace as the duck's other moves do.
    pub fn push_response(&self) -> f32 {
        PUSH_RESPONSE * self.pace
    }

    /// A player's push on the floor at this gait, and the floor's friction.
    fn floor_push(&self, gait: Gait) -> (f32, f32) {
        let share = match gait {
            Gait::Still => 0.0,
            Gait::Walk | Gait::Run => 1.0,
            Gait::Pace(share) | Gait::Sprint(share) => share.clamp(0.0, 1.0),
        };
        let response = self.push_response();
        let friction = FLOOR_FRICTION * response * self.run_speed;
        // The push is the stronger by the friction's share, so that a full
        // one still settles at the gait's speed.
        (response * self.speed(gait) + friction * share, friction)
    }

    /// Whether a player's push at this gait is stronger than the floor's
    /// friction. A weaker one cannot move a duck that stands on the floor.
    pub fn push_beats_floor(&self, gait: Gait) -> bool {
        let (push, friction) = self.floor_push(gait);
        push > friction
    }

    fn jump_delta(&self, observed: Observation, command: &Command) -> f32 {
        if command.jump && observed.grounded {
            (2.0 * self.gravity * self.jump_height).sqrt() - observed.velocity.y
        } else {
            0.0
        }
    }
}

/// Fixed-size rolling median: a transient spike cannot become a permanent max.
#[derive(Default)]
pub(super) struct Samples {
    values: [f32; 9],
    pub count: usize,
    next: usize,
}

impl Samples {
    pub fn push(&mut self, value: f32) {
        if !value.is_finite() || value <= 0.0 {
            return;
        }
        self.values[self.next] = value;
        self.next = (self.next + 1) % self.values.len();
        self.count = (self.count + 1).min(self.values.len());
    }

    pub fn median(&self) -> Option<f32> {
        if self.count == 0 {
            return None;
        }
        let mut values = self.values;
        values[..self.count].sort_by(f32::total_cmp);
        // With two warm-up jumps, use the conservative lower observation.
        Some(values[(self.count - 1) / 2])
    }
}

struct JumpTrial {
    start: Vec2,
    peak: f32,
    ticks: u32,
    airborne: bool,
    clean: bool,
}

pub(super) struct Controller {
    pub retained_soil_steps: bool,
    pub profile: ClockDuckJumpProfile,
    pub behavior: ClockDuckBehavior,
    pub direction: f32,
    /// Entrance-relative left/right, transformed for public diagnostics.
    pub wall_tags: [u32; 2],
    pub target_obstacle: Option<usize>,
    pub cleared: usize,
    pub heights: Samples,
    pub flight_ticks: Samples,
    pub speeds: Samples,
    pub accelerations: Samples,
    pub navigator: Navigator,
    pub water: water::WaterNavigation,
    pub recovery: recovery::Recovery,
    exit: exit::ExitIntent,
    trial: Option<JumpTrial>,
    previous_speed: f32,
    jumped: u8,
}

impl Controller {
    pub fn new() -> Self {
        Self {
            profile: ClockDuckJumpProfile::Careful,
            behavior: ClockDuckBehavior::WarmingUp,
            direction: 1.0,
            retained_soil_steps: false,
            wall_tags: [0; 2],
            target_obstacle: None,
            cleared: 0,
            heights: Samples::default(),
            flight_ticks: Samples::default(),
            speeds: Samples::default(),
            accelerations: Samples::default(),
            navigator: Navigator::default(),
            water: water::WaterNavigation::default(),
            recovery: recovery::Recovery::default(),
            exit: exit::ExitIntent::default(),
            trial: None,
            previous_speed: 0.0,
            jumped: 0,
        }
    }

    fn observe_jump(&mut self, observed: Observation, radius: f32) {
        let Some(trial) = &mut self.trial else { return };
        trial.ticks += 1;
        trial.peak = trial.peak.max(observed.position.y);
        trial.airborne |= !observed.grounded;
        trial.clean &=
            !observed.blocked && (observed.position.x - trial.start.x).abs() < radius * 0.25;
        if trial.airborne && observed.grounded && observed.velocity.y <= radius * 0.1 {
            if trial.clean && (observed.position.y - trial.start.y).abs() < radius * 0.25 {
                self.heights.push(trial.peak - trial.start.y);
                self.flight_ticks.push(trial.ticks as f32);
            }
            self.trial = None;
        }
    }

    pub fn decide(
        &mut self,
        observed: Observation,
        obstacles: &[Obstacle; 3],
        width: f32,
        radius: f32,
    ) -> Command {
        self.observe_jump(observed, radius);
        let mut command = Command {
            gait: Gait::Still,
            direction: self.direction,
            jump: false,
        };
        if self.heights.count < 2 {
            self.behavior = ClockDuckBehavior::WarmingUp;
            if self.trial.is_none() && observed.grounded {
                self.trial = Some(JumpTrial {
                    start: observed.position,
                    peak: observed.position.y,
                    ticks: 0,
                    airborne: false,
                    clean: true,
                });
                command.jump = true;
            }
            return command;
        }

        // Sample sustained, unobstructed grounded travel, not acceleration,
        // braking, flight or wall impacts. Keep adapting once up to speed.
        let speed = observed.velocity.x.abs();
        if self.behavior == ClockDuckBehavior::MeasuringRun
            && observed.grounded
            && !observed.blocked
            && speed - self.previous_speed > radius * 0.05
        {
            self.accelerations.push((speed - self.previous_speed) / DT);
        }
        if matches!(
            self.behavior,
            ClockDuckBehavior::MeasuringRun | ClockDuckBehavior::Running
        ) && observed.grounded
            && !observed.blocked
            && speed > radius
            && (speed - self.previous_speed).abs() < speed * 0.01
            && observed.velocity.x * self.direction > 0.0
            && observed.position.x > width * 0.12
            && observed.position.x < width * 0.88
        {
            self.speeds.push(speed);
        }
        self.previous_speed = speed;
        self.behavior = if self.speeds.count < 9 {
            ClockDuckBehavior::MeasuringRun
        } else {
            ClockDuckBehavior::Running
        };
        command.gait = Gait::Run;

        self.prioritize_exit(observed, radius);

        // Tag a safe line just inside either edge. Reverse the requested motion
        // through the acceleration limiter, never reflect/teleport the body.
        let wall = if self.direction > 0.0 {
            width - radius * 3.0
        } else {
            radius * 3.0
        };
        let distance = (wall - observed.position.x) * self.direction;
        if !(self.exit.visible && self.direction > 0.0) {
            if distance <= 0.0 && observed.grounded {
                self.wall_tags[usize::from(self.direction > 0.0)] += 1;
                self.direction = -self.direction;
                self.jumped = 0;
                self.cleared = 0;
            } else if distance < width * 0.06 {
                command.gait = Gait::Walk;
            }
        }
        command.direction = self.direction;
        if observed.velocity.x * self.direction < 0.0 {
            self.behavior = ClockDuckBehavior::Turning;
        } else if self.exit.visible && self.direction > 0.0 {
            self.behavior = ClockDuckBehavior::Exiting;
        }

        self.target_obstacle = None;
        self.cleared = 0;
        for offset in 0..obstacles.len() {
            let index = if self.direction > 0.0 {
                offset
            } else {
                obstacles.len() - 1 - offset
            };
            let obstacle = obstacles[index];
            let (near, far) = if self.direction > 0.0 {
                (obstacle.start, obstacle.end)
            } else {
                (obstacle.end, obstacle.start)
            };
            if (observed.position.x - far) * self.direction > radius {
                self.cleared += 1;
                continue;
            }
            self.target_obstacle = Some(index);
            // Retained hurdle/pit baseline: use observed flight time to choose
            // a lead. Platform courses use this controller only for calibration
            // on the clear runway, then switch to their landing planner.
            if let (Some(run_speed), Some(flight)) =
                (self.speeds.median(), self.flight_ticks.median())
            {
                let lead = run_speed * flight * DT * 0.22 + radius;
                if observed.grounded
                    && observed.velocity.x * self.direction > 0.0
                    && self.jumped & (1 << index) == 0
                    && (near - observed.position.x) * self.direction <= lead
                {
                    command.jump = true;
                    self.jumped |= 1 << index;
                }
            }
            break;
        }
        command
    }
}

#[derive(Default)]
pub(super) struct Navigator {
    pub running_jumps: u32,
    pub flowing_fallbacks: u32,
    pub moving_landings: u32,
    pub skipped_platforms: u32,
    pub plan: Option<Plan>,
    pub flight_tick: Option<u32>,
    pub confirmed: u32,
    pub undershoots: u32,
    pub overshoots: u32,
    pub wrong_surface: u32,
    pub rejected: u32,
    pub reason: Option<planner::Rejection>,
    airborne: bool,
    retry: u32,
}

impl Navigator {
    fn record_miss(&mut self, x: f32, landing_x: f32, direction: f32, radius: f32) {
        let distance = (x - landing_x) * direction;
        if distance < -radius {
            self.undershoots += 1;
        } else if distance > radius {
            self.overshoots += 1;
        } else {
            self.wrong_surface += 1;
        }
    }
}

/// The gait that holds a running plan's cruise: a run up to running speed,
/// and a sprint above it.
fn cruise_gait(cruise: f32, capabilities: Capabilities) -> Gait {
    if cruise > capabilities.speed {
        Gait::Sprint(cruise / (capabilities.speed * planner::SPRINT))
    } else {
        Gait::Pace(cruise / capabilities.speed)
    }
}

impl Controller {
    /// Whether the jump under way is a planned climb, which catches its
    /// target's edge.
    pub fn climbing(&self) -> bool {
        self.navigator.flight_tick.is_some() && self.navigator.plan.is_some_and(|plan| plan.climb)
    }

    pub fn ledge_ready(&self) -> bool {
        self.trial.is_none()
            && self.heights.count >= 2
            && self.speeds.count >= 9
            && !self.water_active()
            && self.capabilities().is_some()
    }

    pub fn interrupt_for_ledge(&mut self) {
        self.interrupt_route();
        self.recovery.clear();
        self.behavior = ClockDuckBehavior::SeekingSupport;
    }

    fn interrupt_route(&mut self) {
        self.trial = None;
        self.previous_speed = 0.0;
        self.jumped = 0;
        self.target_obstacle = None;
        self.navigator.plan = None;
        self.navigator.flight_tick = None;
        self.navigator.airborne = false;
        self.navigator.retry = 0;
        self.navigator.reason = None;
    }

    pub fn capabilities(&self) -> Option<Capabilities> {
        Some(Capabilities {
            height: self.heights.median()?,
            flight: self.flight_ticks.median()? * DT,
            speed: self.speeds.median()?,
            acceleration: self.accelerations.median()?,
        })
    }

    pub fn decide_course(&mut self, observed: Observation, context: CourseContext<'_>) -> Command {
        let CourseContext {
            course,
            obstacles,
            width,
            radius,
            floor,
        } = context;
        if self.heights.count < 2 || self.speeds.count < 9 {
            return self.decide(observed, obstacles, width, radius);
        }
        let Some(capabilities) = self.capabilities() else {
            self.behavior = ClockDuckBehavior::Blocked;
            return Command {
                gait: Gait::Still,
                direction: self.direction,
                jump: false,
            };
        };
        if let Some(command) = self.decide_recovery(observed, context, capabilities) {
            return command;
        }
        // A radius a second at the duck's full pace, as good as still.
        let crawl = radius * capabilities.pace(radius);
        let pace = |target: f32, maximum: f32| {
            let distance = target - observed.position.x;
            let speed =
                (2.0 * capabilities.acceleration * 0.65 * (distance.abs() - radius * 0.1).max(0.0))
                    .sqrt()
                    .min(maximum);
            Command {
                gait: Gait::Pace(speed / capabilities.speed),
                direction: distance.signum(),
                jump: false,
            }
        };
        if let (Some(plan), Some(tick)) = (self.navigator.plan, self.navigator.flight_tick) {
            self.behavior = ClockDuckBehavior::Jumping;
            self.navigator.flight_tick = Some(tick + 1);
            self.navigator.airborne |= !observed.grounded;
            if self.navigator.airborne && observed.grounded && observed.velocity.y <= radius * 0.1 {
                let target = course.surfaces[plan.target];
                let (left, right) = target.inside(radius).expect("planned landing interval");
                if observed.support == Some(plan.target)
                    && observed.position.x >= left - radius * 0.25
                    && observed.position.x <= right + radius * 0.25
                {
                    self.navigator.confirmed += 1;
                    self.navigator.skipped_platforms +=
                        plan.target.abs_diff(plan.source).saturating_sub(1) as u32;
                    if observed.velocity.x.abs() > capabilities.speed * 0.15 {
                        self.navigator.moving_landings += 1;
                    }
                    self.behavior = ClockDuckBehavior::Landing;
                } else {
                    self.navigator.record_miss(
                        observed.position.x,
                        plan.landing.x,
                        self.direction,
                        radius,
                    );
                }
                self.navigator.plan = None;
                self.navigator.flight_tick = None;
                self.navigator.airborne = false;
                // One grounded frame separates landing confirmation from the
                // next takeoff. The next decision uses the actual support.
                return if plan.running {
                    Command {
                        gait: cruise_gait(plan.cruise, capabilities),
                        direction: self.direction,
                        jump: false,
                    }
                } else {
                    pace(plan.landing.x, capabilities.speed * 0.4)
                };
            }
            return if plan.running {
                Command {
                    gait: cruise_gait(plan.cruise, capabilities),
                    direction: self.direction,
                    jump: false,
                }
            } else {
                pace(plan.landing.x, plan.cruise)
            };
        }
        let Some(source) = observed.support else {
            self.behavior = ClockDuckBehavior::Blocked;
            return Command {
                gait: Gait::Still,
                direction: self.direction,
                jump: false,
            };
        };
        self.prioritize_exit(observed, radius);
        let last = course.surfaces.len() - 1;
        self.cleared = if self.direction > 0.0 {
            source
        } else {
            last - source
        };
        if (self.direction > 0.0 && source == last) || (self.direction < 0.0 && source == 0) {
            let wall = if self.direction > 0.0 {
                width - radius * 3.0
            } else {
                radius * 3.0
            };
            if self.exit.visible && self.direction > 0.0 {
                self.behavior = ClockDuckBehavior::Exiting;
                return Command {
                    gait: Gait::Run,
                    direction: self.direction,
                    jump: false,
                };
            }
            // It tags the wall once it has stopped there, as still as a
            // running jump back can start from.
            if (observed.position.x - wall).abs() < radius * 0.3
                && observed.velocity.x.abs() < crawl * 0.1
            {
                self.wall_tags[usize::from(self.direction > 0.0)] += 1;
                self.direction = -self.direction;
                self.navigator.plan = None;
                self.cleared = 0;
            } else {
                self.behavior = ClockDuckBehavior::Turning;
                return pace(wall, capabilities.speed);
            }
        }
        if self.navigator.retry > 0 {
            self.navigator.retry -= 1;
            self.behavior = ClockDuckBehavior::Blocked;
            return Command {
                gait: Gait::Still,
                direction: self.direction,
                jump: false,
            };
        }
        if self.navigator.plan.is_none() {
            let target = if self.direction > 0.0 {
                source + 1
            } else {
                source - 1
            };
            self.target_obstacle = Some(target);
            let running = if self.profile == ClockDuckJumpProfile::Flowing {
                let plan = flow::plan(
                    course,
                    flow::Start {
                        surface: source,
                        x: observed.position.x,
                        velocity: observed.velocity.x,
                        direction: self.direction,
                    },
                    radius,
                    capabilities,
                );
                if plan.is_none() {
                    self.navigator.flowing_fallbacks += 1;
                }
                plan
            } else {
                None
            };
            // A gap too wide to clear at running speed takes a jump from the
            // edge at up to a sprint, as does a drop onto ground right below
            // the edge, and a step too high to jump onto takes a climb.
            match running
                .map(Ok)
                .unwrap_or_else(|| planner::plan(course, source, target, radius, capabilities))
                .or_else(|reason| {
                    planner::edge_jump(course, source, target, radius, capabilities)
                        .or_else(|_| planner::climb(course, source, target, radius, capabilities))
                        .map_err(|_| reason)
                }) {
                Ok(plan) => {
                    self.target_obstacle = Some(plan.target);
                    self.navigator.plan = Some(plan);
                    self.navigator.reason = None;
                }
                Err(reason) => {
                    self.navigator.reason = Some(reason);
                    self.navigator.rejected += 1;
                    // Half a second at its full pace before it plans again.
                    self.navigator.retry = (30.0 / capabilities.pace(radius)).round() as u32;
                    self.behavior = ClockDuckBehavior::Blocked;
                    return Command {
                        gait: Gait::Still,
                        direction: self.direction,
                        jump: false,
                    };
                }
            }
        }
        let plan = self.navigator.plan.expect("accepted route");
        // A slip while approaching invalidates the source contract.
        if source != plan.source {
            self.navigator.plan = None;
            self.navigator.wrong_surface += 1;
            return Command {
                gait: Gait::Still,
                direction: self.direction,
                jump: false,
            };
        }
        self.behavior = ClockDuckBehavior::Approaching;
        if plan.edge {
            let remaining = (plan.takeoff.x - observed.position.x) * self.direction;
            if remaining <= plan.cruise * DT {
                // Committed: too fast to stop before the edge.
                self.navigator.flight_tick = Some(0);
                self.navigator.airborne = false;
                self.navigator.running_jumps += 1;
                self.behavior = ClockDuckBehavior::Jumping;
                return Command {
                    gait: cruise_gait(plan.cruise, capabilities),
                    direction: self.direction,
                    jump: true,
                };
            }
            // Without room left to reach the cruise, or moving away from the
            // edge at more than a tenth of a radius a second at the duck's full
            // pace, back up and start again.
            let speed = observed.velocity.x * self.direction;
            let speeding_up = (plan.cruise.powi(2) - speed.max(0.0).powi(2)).max(0.0)
                / (2.0 * capabilities.acceleration * 0.65);
            if speed < -radius * 0.1 * capabilities.pace(radius) || remaining < speeding_up {
                let start = plan.takeoff.x
                    - self.direction * planner::run_up(plan.cruise, radius, capabilities);
                return pace(start, capabilities.speed);
            }
            return Command {
                gait: cruise_gait(plan.cruise, capabilities),
                direction: self.direction,
                jump: false,
            };
        }
        if plan.running {
            let remaining = (plan.takeoff.x - observed.position.x) * self.direction;
            let ready = (observed.velocity.x * self.direction - plan.cruise).abs()
                <= capabilities.acceleration * DT * 0.85;
            if remaining <= plan.cruise * DT {
                if ready
                    && let Some(actual) =
                        flow::at_takeoff(course, plan, observed.position.x, radius, capabilities)
                {
                    self.navigator.plan = Some(actual);
                    self.navigator.flight_tick = Some(0);
                    self.navigator.airborne = false;
                    self.navigator.running_jumps += 1;
                    self.behavior = ClockDuckBehavior::Jumping;
                    return Command {
                        gait: cruise_gait(plan.cruise, capabilities),
                        direction: self.direction,
                        jump: true,
                    };
                }
                // The candidate reserved space to brake on the source too.
                // Abort before stepping off it; a careful plan starts next tick.
                self.navigator.flowing_fallbacks += 1;
                self.navigator.plan =
                    planner::plan(course, source, plan.target, radius, capabilities).ok();
                return Command {
                    gait: Gait::Still,
                    direction: self.direction,
                    jump: false,
                };
            }
            return Command {
                gait: cruise_gait(plan.cruise, capabilities),
                direction: self.direction,
                jump: false,
            };
        }
        let mut command = pace(plan.takeoff.x, capabilities.speed);
        if (observed.position.x - plan.takeoff.x).abs() < radius * 0.3
            && observed.velocity.x.abs() < crawl * 0.5
            && (observed.position.y - radius - floor - plan.takeoff.y).abs() < radius * 0.2
        {
            self.navigator.flight_tick = Some(0);
            self.navigator.airborne = false;
            self.behavior = ClockDuckBehavior::Jumping;
            command = Command {
                gait: cruise_gait(plan.cruise, capabilities),
                direction: self.direction,
                jump: true,
            };
        }
        command
    }
}
