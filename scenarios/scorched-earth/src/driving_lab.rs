//! Read-only driving measurements and controlled continuations for development.
//! A held axis uses the pilot's throttle, acceleration and motor limits.
//! The reference trials reproduce the old support check for comparison.
use super::*;
mod combat;
mod reference;
pub use crate::driving::{GoalDecision, TravelGoal};
pub use combat::{CombatTank, combat_tanks};

/// Explicit diagnostic control: retain the ordinary hills while parking the
/// other tank and suppressing future fire. Existing shells are not removed.
pub fn disable_combat(state: &mut ScorchedState) {
    state.config.cpu_driving = false;
    for tank in &mut state.tanks {
        tank.next_shot = u64::MAX;
    }
}

/// A pilot may hold throttle without footing. Scripted goals obey the
/// same footing policy as the live course driver.
#[derive(Debug, Clone, Copy)]
pub enum DriveOverride {
    Held(f32),
    Goal(f32),
}

impl DriveOverride {
    pub(crate) fn axis(self) -> f32 {
        match self {
            Self::Held(axis) | Self::Goal(axis) => axis,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SupportCheck {
    Current,
    Reference,
}

impl SupportCheck {
    pub fn supported(self, state: &ScorchedState, player: usize) -> bool {
        assert!(player < 2);
        self.supported_in(state, &state.physics, player)
    }

    pub(crate) fn supported_in(self, state: &Duel, physics: &PhysicsWorld, player: usize) -> bool {
        self.assess(state, physics, player) == driving::DriveSupport::Normal
    }

    pub(crate) fn assess(
        self,
        state: &Duel,
        physics: &PhysicsWorld,
        player: usize,
    ) -> driving::DriveSupport {
        match self {
            Self::Current => state.drive_support(physics, player),
            Self::Reference => state.reference_drive_support(physics, player),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct GroundProbe {
    pub x: f32,
    pub point: Option<[f32; 2]>,
    pub normal: Option<[f32; 2]>,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct GroundCheck {
    pub direction: f32,
    pub reason: Option<&'static str>,
    pub probes: [Option<GroundProbe>; driving::ROUTE_SAMPLES],
}

#[derive(Debug, Clone, Serialize)]
pub struct DriveSnapshot {
    pub tick: u64,
    pub position: [f32; 2],
    pub velocity: [f32; 2],
    pub pitch_degrees: f32,
    pub health: f32,
    /// Ordinary footing for travel in either direction and for aiming.
    pub supported: bool,
    /// Direction the scripted CPU considers for retreat on steep ground.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_downhill: Option<f32>,
    pub driving: DrivingDiagnostics,
    pub ground: GroundCheck,
    pub suspension_lengths: Option<[f32; 2]>,
    pub wheel_positions: Option<[[f32; 2]; 2]>,
    pub wheel_speeds: Option<[f32; 2]>,
    pub shots: u64,
    pub impacts: u64,
    pub loose: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct WheelContact {
    pub point: [f32; 2],
    pub normal: [f32; 2],
    pub separation: f32,
    /// Whether this contact provides ordinary footing in both directions.
    pub accepted_support: bool,
    pub reference_accepted_support: bool,
}

/// Native wheel contacts, including steep faces the CPU avoids.
pub fn wheel_contacts(state: &ScorchedState, player: usize) -> Option<[Vec<WheelContact>; 2]> {
    assert!(player < 2);
    let gear = &state.running_gear[player];
    let context = state.support_context(player);
    let reference = state.reference_support_context(player);
    Some(gear.wheel_colliders().map(|collider| {
        state
            .physics
            .surface_contacts(collider)
            .map(|c| WheelContact {
                point: [c.position.x, c.position.y],
                normal: [c.normal.x, c.normal.y],
                separation: c.separation,
                accepted_support: context.accepts(c),
                reference_accepted_support: reference.accepts(c),
            })
            .collect()
    }))
}

/// Hull contacts distinguish a belly snag from a wheel or motor limitation.
#[derive(Debug, Clone, Serialize)]
pub struct ChassisContact {
    pub point: [f32; 2],
    pub normal: [f32; 2],
    pub separation: f32,
}

pub fn chassis_contacts(state: &ScorchedState, player: usize) -> Vec<ChassisContact> {
    assert!(player < 2);
    let wheels = state.running_gear[player].wheel_colliders();
    state
        .physics
        .collider_ids()
        .filter(|c| c.entity == state.tanks[player].body.entity && !wheels.contains(c))
        .flat_map(|c| state.physics.surface_contacts(c))
        .map(|c| ChassisContact {
            point: [c.position.x, c.position.y],
            normal: [c.normal.x, c.normal.y],
            separation: c.separation,
        })
        .collect()
}

/// Measurements do not change the controller, physics or observations.
pub fn snapshot(state: &ScorchedState, player: usize, direction: f32) -> DriveSnapshot {
    snapshot_with_support(state, player, direction, SupportCheck::Current)
}

/// Keep both footing and possible retreat consistent with the selected trial.
pub fn snapshot_with_support(
    state: &ScorchedState,
    player: usize,
    direction: f32,
    check: SupportCheck,
) -> DriveSnapshot {
    assert!(player < 2 && direction.is_finite() && direction.abs() == 1.0);
    let tank = state.tanks[player];
    let motion = state.physics.motion(tank.body).unwrap();
    let gear = state.running_gear[player].snapshot(&state.physics).unwrap();
    let support = check.assess(&state.duel, &state.physics, player);
    DriveSnapshot {
        tick: state.tick,
        position: [motion.position.x, motion.position.y],
        velocity: [motion.linear_velocity.x, motion.linear_velocity.y],
        pitch_degrees: motion.angle.to_degrees(),
        health: tank.health,
        supported: support == driving::DriveSupport::Normal,
        cpu_downhill: match support {
            driving::DriveSupport::Downhill(direction) => Some(direction),
            _ => None,
        },
        driving: state.driving[player].diagnostics,
        ground: state.check_drive_direction(player, direction),
        suspension_lengths: Some(gear.suspension_lengths),
        wheel_positions: Some(gear.wheels.map(|m| [m.position.x, m.position.y])),
        wheel_speeds: Some(gear.wheels.map(|m| m.angular_velocity)),
        shots: state.shots,
        impacts: state.impacts,
        loose: state.loose_cells(),
    }
}

/// Run on a cloned state. None keeps the unchanged CPU. Held(0) is the
/// neutral control. No controller or motor is reset at the fork.
/// Normal aim, firing, terrain changes and the other tank still run each tick.
pub fn step_trial(state: &mut ScorchedState, player: usize, axis: Option<DriveOverride>) {
    assert!(player < 2 && axis.is_none_or(|v| v.axis().is_finite() && v.axis().abs() <= 1.0));
    state.advance_with_drive_override(
        0.0,
        axis.map(|v| (player, v)),
        driving::CURRENT_GROUND_CHECKS,
        driving::CURRENT_SUPPORT_CHECKS,
    );
}

/// Reproduce the retained two-probe controller. Enabling the candidate changes
/// only this tank's route check; the other tank retains the reference policy.
/// Used for exact old-prefix captures and isolated comparisons, never gameplay.
pub fn step_reference_trial(
    state: &mut ScorchedState,
    player: usize,
    axis: Option<DriveOverride>,
    candidate: bool,
) {
    assert!(player < 2 && axis.is_none_or(|v| v.axis().is_finite() && v.axis().abs() <= 1.0));
    let mut checks: [driving::GroundCheckFn; 2] = [reference::safe_drive_direction; 2];
    if candidate {
        checks[player] = Duel::safe_drive_direction;
    }
    state.advance_with_drive_override(
        0.0,
        axis.map(|v| (player, v)),
        checks,
        driving::CURRENT_SUPPORT_CHECKS,
    );
}

/// Exact previous support policy, retaining the selectable two-probe ground
/// control. Both tanks use the old support gate; no native state is reset.
pub fn step_reference_support_trial(
    state: &mut ScorchedState,
    player: usize,
    axis: Option<DriveOverride>,
    candidate: bool,
) {
    assert!(player < 2 && axis.is_none_or(|v| v.axis().is_finite() && v.axis().abs() <= 1.0));
    let mut checks: [driving::GroundCheckFn; 2] = [reference::safe_drive_direction; 2];
    if candidate {
        checks[player] = Duel::safe_drive_direction;
    }
    state.advance_with_drive_override(
        0.0,
        axis.map(|v| (player, v)),
        checks,
        [SupportCheck::Reference; 2],
    );
}

/// Isolate one support check. Terrain routing stays current; the other tank's
/// support gate stays at the reference in every branch of the comparison.
pub fn step_support_trial(
    state: &mut ScorchedState,
    player: usize,
    axis: Option<DriveOverride>,
    support: SupportCheck,
) {
    assert!(player < 2 && axis.is_none_or(|v| v.axis().is_finite() && v.axis().abs() <= 1.0));
    let mut checks = [SupportCheck::Reference; 2];
    checks[player] = support;
    state.advance_with_drive_override(
        0.0,
        axis.map(|v| (player, v)),
        driving::CURRENT_GROUND_CHECKS,
        checks,
    );
}

/// Inspect the same two probes used by the retained controller.
pub fn reference_ground_check(state: &ScorchedState, player: usize, direction: f32) -> GroundCheck {
    assert!(player < 2 && direction.is_finite() && direction.abs() == 1.0);
    reference::ground_check(state, &state.physics, player, direction)
}

/// Captures the native bodies, contacts and joints, including current motor
/// targets, for identifying the physical starting state of a comparison.
pub fn physics_snapshot(state: &ScorchedState) -> Vec<u8> {
    state
        .physics
        .snapshot_bytes()
        .expect("valid native snapshot")
}
