use super::*;
use crate::driving_lab::{DriveOverride, SupportCheck};
use engine_rapier::rover::RoverControl;
use engine_rapier::tank::DRIVE_SPEED;
use engine_rapier::world::SurfaceDrive;
mod footing;
mod support;
pub use footing::FootingTarget;
pub(crate) use support::DriveSupport;
mod goal;
pub use goal::{GoalDecision, TravelGoal};

const DRIVE_ACCELERATION: f32 = 5.0;
/// How far a tank driving at full speed rolls on once it brakes.
pub(crate) const BRAKING_DISTANCE: f32 = DRIVE_SPEED * DRIVE_SPEED / (2.0 * DRIVE_ACCELERATION);
const PLAN_TICKS: u64 = 30;
pub(super) const ROUTE_SAMPLES: usize = 9;
const ROUTE_SPACING: f32 = CELL_SIZE;
// One terrain cell is a demonstrated obstacle, not permission to descend into
// a two-unit trench. The small tolerance covers contact/interpolation noise.
const MAX_STEP: f32 = CELL_SIZE + 0.08;
const PROFILE_TOLERANCE: f32 = 0.10;

pub(super) type GroundCheckFn = fn(&Duel, &PhysicsWorld, usize, f32) -> bool;
pub(super) const CURRENT_GROUND_CHECKS: [GroundCheckFn; 2] = [Duel::safe_drive_direction; 2];
pub(super) const CURRENT_SUPPORT_CHECKS: [SupportCheck; 2] = [SupportCheck::Current; 2];

/// How much closer than its range a CPU that moves after a hit may stop.
const CLOSER: f32 = 6.0;
/// How much farther than its range a CPU that moves after a hit may stop.
const FARTHER: f32 = 8.0;

/// How far from the other tank a driving CPU holds, in units. Farther than
/// `far` it approaches, and closer than `near` it makes room.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FiringRange {
    pub near: f32,
    pub far: f32,
}

impl Default for FiringRange {
    fn default() -> Self {
        Self {
            near: 18.0,
            far: 32.0,
        }
    }
}

impl FiringRange {
    pub fn holds(self, distance: f32) -> bool {
        (self.near..=self.far).contains(&distance)
    }

    /// How far `distance` lies outside the range.
    pub(crate) fn excess(self, distance: f32) -> f32 {
        (self.near - distance).max(0.0) + (distance - self.far).max(0.0)
    }

    /// Whether a CPU moving after a hit may stop at `distance`: a little
    /// closer or farther than it holds.
    pub(crate) fn tolerates(self, distance: f32) -> bool {
        (self.near - CLOSER..=self.far + FARTHER).contains(&distance)
    }

    /// How far a CPU at `distance` may move after a hit, away from the other
    /// tank or toward it, and still stop at a distance it tolerates.
    pub(crate) fn leeway(self, distance: f32, away: bool) -> f32 {
        if away {
            self.far + FARTHER - distance
        } else {
            distance - (self.near - CLOSER)
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct DrivingDiagnostics {
    /// Track command, not a promise of chassis speed on loose/sloping ground.
    pub track_speed: f32,
    pub powered_ticks: u64,
    pub planning_checks: u64,
    pub distance_while_driven: f32,
    pub mode: &'static str,
}

#[derive(Clone, Serialize)]
pub(super) struct TankDrive {
    pub diagnostics: DrivingDiagnostics,
    last_position: Vec2,
    planned_x: f32,
    next_plan: u64,
    retry_at: u64,
    cpu_direction: f32,
    stalled_plans: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    footing: Option<footing::FootingDriver>,
}

impl TankDrive {
    pub fn new(position: Vec2) -> Self {
        Self {
            diagnostics: DrivingDiagnostics {
                track_speed: 0.0,
                powered_ticks: 0,
                planning_checks: 0,
                distance_while_driven: 0.0,
                mode: "idle",
            },
            last_position: position,
            planned_x: position.x,
            next_plan: 0,
            retry_at: 0,
            cpu_direction: 0.0,
            stalled_plans: 0,
            footing: None,
        }
    }

    pub fn has_history(&self) -> bool {
        self.diagnostics.powered_ticks > 0 || self.diagnostics.planning_checks > 0
    }

    /// Keep the wheel velocities and accumulated measurements. A new
    /// driver starts with a neutral command and plans from the current pose.
    pub(super) fn handoff(&mut self) {
        self.diagnostics.track_speed = 0.;
        self.diagnostics.mode = "idle";
        self.footing = None;
        self.retry_at = 0;
        self.suspend_cpu_plan();
    }

    pub(super) fn suspend_cpu_plan(&mut self) {
        // An intentional combat stop or relocation is not a range-driver stall.
        self.cpu_direction = 0.0;
        self.stalled_plans = 0;
        self.next_plan = 0;
        if let Some(footing) = &mut self.footing {
            footing.suspend();
        }
    }
}

impl Duel {
    pub fn driving_diagnostics(&self) -> [DrivingDiagnostics; 2] {
        self.driving.each_ref().map(|drive| drive.diagnostics)
    }

    pub(super) fn clear_driving_input(&mut self) {
        self.manual_drive_armed = false;
        self.pointer_drive = 0.0;
        self.nudge_drive = 0.0;
        self.nudge_until = 0;
        for drive in &mut self.driving {
            drive.diagnostics.track_speed = 0.0;
            drive.cpu_direction = 0.0;
            drive.next_plan = 0;
            if let Some(footing) = &mut drive.footing {
                footing.suspend();
            }
        }
    }

    pub(super) fn safe_drive_direction(
        &self,
        physics: &PhysicsWorld,
        player: usize,
        direction: f32,
    ) -> bool {
        self.check_drive_direction(physics, player, direction)
            .reason
            .is_none()
    }

    pub(super) fn check_drive_direction(
        &self,
        physics: &PhysicsWorld,
        player: usize,
        direction: f32,
    ) -> driving_lab::GroundCheck {
        use driving_lab::{GroundCheck, GroundProbe};
        let mut result = GroundCheck {
            direction,
            reason: None,
            probes: [None; ROUTE_SAMPLES],
        };
        let tank = self.tanks[player];
        let motion = self.motion(physics, tank.body).unwrap();
        let clearance = engine_rapier::tank::SETTLED_CHASSIS_HEIGHT
            + (self.config.wheel_tuning.radius - WheelTuning::default().radius);
        let foot = motion.position + Vec2::new(0.0, -clearance).rotate_radians(motion.angle);
        let support_span = suspension::spec(self.config.wheel_tuning).wheel_offset * 2.0;
        // Sample actual collision surfaces at cell-sized intervals. Small 45°
        // interpolation faces need not make the whole route a 45° hill.
        for index in 0..ROUTE_SAMPLES {
            let x = motion.position.x + direction * index as f32 * ROUTE_SPACING;
            result.probes[index] = Some(GroundProbe {
                x,
                point: None,
                normal: None,
            });
            if x.abs() > self.placement.drive_limit() + 2.0 {
                result.reason = Some("world edge");
                return result;
            }
            let Some(hit) = self.cast_ray(
                physics,
                Vec2::new(x, foot.y + 4.0),
                -Vec2::Y,
                RayCastOptions {
                    max_distance: 8.0,
                    exclude_entity: Some(tank.body.entity),
                    ..Default::default()
                },
            ) else {
                result.reason = Some("no ground ahead");
                return result;
            };
            let probe = result.probes[index].as_mut().unwrap();
            probe.point = Some([hit.point.x, hit.point.y]);
            probe.normal = Some([hit.normal.x, hit.normal.y]);
            result.reason = if self
                .tanks
                .iter()
                .any(|other| other.body.entity == hit.collider.entity)
            {
                Some("tank ahead")
            } else if hit.normal.y <= 0.0 {
                Some("no upward ground")
            } else {
                None
            };
            if result.reason.is_some() {
                return result;
            }
            if index > 0 {
                let previous = result.probes[index - 1].unwrap().point.unwrap();
                let rise = hit.point.y - previous[1];
                if rise > MAX_STEP {
                    result.reason = Some("step too high");
                    return result;
                }
                if rise < -MAX_STEP {
                    result.reason = Some("drop ahead");
                    return result;
                }
            }
            // Compare every available span at least as long as the supports.
            // This retains a slope limit even for a staircase of small steps.
            for earlier in result.probes[..index].iter().flatten() {
                let previous = earlier.point.unwrap();
                let run = (hit.point.x - previous[0]).abs();
                if run >= support_span
                    && (hit.point.y - previous[1]).abs()
                        > run * libm::tanf(40.0_f32.to_radians()) + PROFILE_TOLERANCE
                {
                    result.reason = Some("steep profile");
                    return result;
                }
            }
        }
        result
    }

    fn cpu_drive(
        &mut self,
        physics: &mut PhysicsWorld,
        player: usize,
        ground_check: GroundCheckFn,
        support: DriveSupport,
    ) -> f32 {
        let tank = self.tanks[player];
        let motion = self.motion(physics, tank.body).unwrap();
        if support != DriveSupport::Normal {
            self.driving[player].diagnostics.mode = "no support";
            self.driving[player].cpu_direction = 0.0;
            return 0.0;
        }
        // A tank stops to aim when its shot comes due, and drives on while its
        // host holds fire.
        if self.firing
            && tank.next_shot <= self.tick + 60
            && self.tick < tank.next_shot.saturating_add(180)
        {
            self.driving[player].diagnostics.mode = "aim and fire";
            self.driving[player].cpu_direction = 0.0;
            self.driving[player].next_plan = self.tick;
            return 0.0;
        }
        if self.firing && self.tick >= tank.next_shot.saturating_add(180) {
            // A moving/unstable support must not trap the CPU in an unlimited
            // wait for a perfect firing pose. Skip this shot and reposition.
            self.tanks[player].next_shot = self.tick + 120;
        }
        if self.tick < self.driving[player].retry_at {
            self.driving[player].diagnostics.mode = "cooldown";
            return 0.0;
        }
        if self.tick >= self.driving[player].next_plan {
            let drive = &mut self.driving[player];
            drive.diagnostics.planning_checks += 1;
            drive.next_plan = self.tick + PLAN_TICKS;
            if drive.cpu_direction != 0.0 && (motion.position.x - drive.planned_x).abs() < 0.15 {
                drive.stalled_plans += 1;
            } else {
                drive.stalled_plans = 0;
            }
            drive.planned_x = motion.position.x;
            if drive.stalled_plans >= 3 {
                drive.stalled_plans = 0;
                drive.cpu_direction = 0.0;
                drive.retry_at = self.tick + 180;
                drive.diagnostics.mode = "cooldown";
                return 0.0;
            }
            let target = self
                .motion(physics, self.tanks[1 - player].body)
                .unwrap()
                .position;
            let toward = if target.x >= motion.position.x {
                1.0
            } else {
                -1.0
            };
            let distance = (target.x - motion.position.x).abs();
            let Barrel { pivot, muzzle } = self.barrel(physics, player);
            let blocked_barrel = self
                .cast_ray(
                    physics,
                    pivot,
                    muzzle - pivot,
                    RayCastOptions {
                        max_distance: (muzzle - pivot).length(),
                        exclude_entity: Some(tank.body.entity),
                        ..Default::default()
                    },
                )
                .is_some();
            let range = self.config.cpu_range;
            let (direction, mode) = if distance > range.far {
                (toward, "approach")
            } else if distance < range.near {
                (-toward, "make room")
            } else if blocked_barrel {
                (-toward, "clear barrel")
            } else {
                (0.0, "hold range")
            };
            self.driving[player].cpu_direction = direction;
            self.driving[player].diagnostics.mode = mode;
        }
        let direction = self.driving[player].cpu_direction;
        // Recheck live ground while moving: a crater can invalidate the plan
        // between its half-second decisions. A refusal brakes immediately.
        if direction != 0.0 && !ground_check(self, physics, player, direction) {
            self.driving[player].cpu_direction = 0.0;
            self.driving[player].diagnostics.mode = "blocked ground";
            self.driving[player].next_plan = self.tick + 60;
            return 0.0;
        }
        direction
    }

    /// Whether `player`'s hull is still enough to plot or fire a shot.
    pub(super) fn hull_settled(&self, physics: &PhysicsWorld, player: usize) -> bool {
        let motion = self.motion(physics, self.tanks[player].body).unwrap();
        motion.linear_velocity.length() < 0.6 && motion.angular_velocity.abs() < 0.35
    }

    pub(super) fn ready_to_shoot(
        &self,
        physics: &PhysicsWorld,
        player: usize,
        support_check: SupportCheck,
    ) -> bool {
        support_check.supported_in(self, physics, player)
            && self.hull_settled(physics, player)
            && self.driving[player].diagnostics.track_speed.abs() < 0.2
    }

    pub(super) fn prepare_driving(
        &mut self,
        physics: &mut PhysicsWorld,
        manual: [f32; 2],
        override_axis: Option<(usize, DriveOverride)>,
        ground_checks: [GroundCheckFn; 2],
        support_checks: [SupportCheck; 2],
    ) -> Vec<SurfaceDrive> {
        let driving_enabled = !self.config.undercut
            && self.config.drop_height.is_none()
            && self.config.bombardment_seconds == 0;
        let drives = Vec::new();
        for (player, ground_check) in ground_checks.into_iter().enumerate() {
            if self.retired[player].is_some() || self.tanks[player].frame.failed() {
                continue;
            }
            let playable = driving_enabled && self.playable(player);
            let cpu_enabled =
                playable && self.config.cpu_driving && !self.config.hillside && !self.config.roof;
            let is_cpu = self.is_cpu_controlled(player);
            let check = support_checks[player];
            let support = check.assess(self, physics, player);
            let command = override_axis
                .filter(|(i, _)| *i == player)
                .map(|(_, cmd)| cmd);
            let axis = if self.config.course.is_some() && player == 1 {
                self.driving[player].diagnostics.mode = "parked";
                0.0
            } else if let Some(cmd) = command {
                cmd.axis()
            } else if is_cpu && cpu_enabled {
                if let DriveSupport::Downhill(direction) = support
                    && self.config.course.is_none()
                {
                    self.driving[player].suspend_cpu_plan();
                    if ground_check(self, physics, player, direction) {
                        self.driving[player].diagnostics.mode = "back downhill";
                        direction
                    } else {
                        self.driving[player].diagnostics.mode = "blocked ground";
                        0.
                    }
                } else if let Some(axis) = self.bot_drive(physics, player) {
                    self.driving[player].suspend_cpu_plan();
                    axis
                } else {
                    let axis = self.cpu_drive(physics, player, ground_check, support);
                    if self.config.cpu_footing[player] && self.config.course.is_none() {
                        self.seek_firing_footing(physics, player, axis)
                    } else {
                        axis
                    }
                }
            } else if playable && !is_cpu {
                self.driving[player].diagnostics.mode = "manual";
                // Single-player input always comes from manual[0], even
                // when a neural pilot owns the first tank after a swap.
                if let Some(seat) = self.external_seats[player] {
                    if self.config.cpu_driving || !self.bot_seat(player) {
                        seat.drive.clamp(-1.0, 1.0)
                    } else {
                        0.0
                    }
                } else if self.config.two_player {
                    manual[player]
                } else {
                    manual[0]
                }
            } else {
                self.driving[player].diagnostics.mode = "idle";
                0.0
            };
            // A human and an external brain own the same throttle, even in
            // midair. Only scripted drivers and historical lab runs back off
            // when their footing check rejects a command.
            let cautious = check == SupportCheck::Reference
                || match command {
                    Some(DriveOverride::Held(_)) => false,
                    Some(DriveOverride::Goal(_)) => true,
                    None => is_cpu,
                };
            let motion = self.motion(physics, self.tanks[player].body).unwrap();
            let drive = &mut self.driving[player];
            if drive.diagnostics.track_speed != 0.0 {
                drive.diagnostics.distance_while_driven +=
                    motion.position.distance_to(drive.last_position);
            }
            drive.last_position = motion.position;
            if !playable || (cautious && !support.permits(axis)) {
                drive.diagnostics.track_speed = 0.0;
            } else {
                // The CPU abandons its old climb before reversing.
                if cautious && !support.permits(drive.diagnostics.track_speed) {
                    drive.diagnostics.track_speed = 0.;
                }
                let target = axis * DRIVE_SPEED;
                drive.diagnostics.track_speed += (target - drive.diagnostics.track_speed)
                    .clamp(-DRIVE_ACCELERATION * DT, DRIVE_ACCELERATION * DT);
            }
            let gear = &self.running_gear[player];
            let moving = drive.diagnostics.track_speed.abs() > 0.001;
            if moving {
                drive.diagnostics.powered_ticks += 1;
            }
            let throttle = drive.diagnostics.track_speed / DRIVE_SPEED;
            // A pilot can park on a steep bank. Only a physical tire
            // contact engages the brake, independent of the CPU's policy.
            let brake = playable
                && !moving
                && if cautious {
                    support == DriveSupport::Normal
                } else {
                    self.wheel_contacts(physics, player)
                        .iter()
                        .any(Option::is_some)
                };
            gear.set_control(physics, RoverControl { throttle, brake });
        }
        drives
    }
}

#[cfg(test)]
pub(super) mod tests;

impl ScorchedState {
    pub(super) fn safe_drive_direction(&self, player: usize, direction: f32) -> bool {
        self.duel
            .safe_drive_direction(&self.physics, player, direction)
    }
    pub(super) fn check_drive_direction(
        &self,
        player: usize,
        direction: f32,
    ) -> driving_lab::GroundCheck {
        self.duel
            .check_drive_direction(&self.physics, player, direction)
    }

    pub(super) fn ready_to_shoot(&self, player: usize, support_check: SupportCheck) -> bool {
        self.duel
            .ready_to_shoot(&self.physics, player, support_check)
    }
}
