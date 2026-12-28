//! Leased high-level `DirectorGoal` management and scripted testbed controllers.
//!
//! Enforces strict control precedence (**Human input > active TTL lease >
//! autonomous fallback**), counts down leases deterministically in 60 Hz
//! simulation ticks (pausing cleanly when the host pauses), and translates
//! executive directives into ordinary game controls for both 60 Hz C3 neural
//! brains and scripted testbed controllers without changing game rules.

use std::collections::BTreeMap;

use engine_common::brain_controls::{CreatureControls, ShipControls, TankControls};
use engine_core::Vec2;
use engine_rapier::spaceling::SpacelingSnapshot;
use scenario_spacewars::surface_sortie::{
    LandingPhase, free_flight::FreeFlightObservation, ship_episode::ShipOrders,
};
use spacewars_control::{DirectorDirective, DirectorGoal, SceneLeaseStatus};

pub(crate) const SIM_HZ: u64 = 60;

/// Live execution status reported in `SceneActor.lease.status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LeaseEvalStatus {
    Active,
    Arrived,
    Blocked,
    TargetLost,
    HumanOverride,
}

impl LeaseEvalStatus {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Arrived => "arrived",
            Self::Blocked => "blocked",
            Self::TargetLost => "target_lost",
            Self::HumanOverride => "human_override",
        }
    }
}

/// One active bounded-TTL director lease on a live actor.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ActiveLease {
    pub goal: DirectorGoal,
    pub remaining_ticks: u64,
    pub latched_self_pos: Option<[f32; 2]>,
    /// Per-member latched `self` origins for flock-wide directives (e.g. `clock.crow`).
    pub per_member_self_pos: BTreeMap<usize, [f32; 2]>,
    pub status: LeaseEvalStatus,
    /// True after emitting one `interact_held` pulse for `board_ship`/`exit_ship`
    /// so the next tick releases cleanly and honors the transfer edge detector.
    pub transfer_edge_sent: bool,
}

impl ActiveLease {
    pub(crate) fn new(goal: DirectorGoal, self_pos: Option<[f32; 2]>) -> Self {
        let ticks = (u64::from(goal.ttl_ms) * SIM_HZ).div_ceil(1000).max(1);
        Self {
            goal,
            remaining_ticks: ticks,
            latched_self_pos: self_pos,
            per_member_self_pos: BTreeMap::new(),
            status: LeaseEvalStatus::Active,
            transfer_edge_sent: false,
        }
    }

    pub(crate) fn remaining_ms(&self) -> u32 {
        ((self.remaining_ticks.saturating_mul(1000)) / SIM_HZ).min(u64::from(u32::MAX)) as u32
    }

    pub(crate) fn to_status(&self) -> SceneLeaseStatus {
        SceneLeaseStatus {
            directive: self.goal.directive.as_str().into(),
            target: self.goal.target.format_compact(),
            status: self.status.as_str().into(),
            remaining_ms: self.remaining_ms(),
        }
    }

    pub(crate) fn arrival_radius(&self, default_meters: f32) -> f32 {
        self.goal.arrival_radius.unwrap_or(default_meters)
    }

    pub(crate) fn stand_off(&self, default_meters: f32) -> f32 {
        self.goal.stand_off.unwrap_or(default_meters)
    }

    pub(crate) fn weapons_free(&self) -> bool {
        self.goal.weapons_free.unwrap_or(matches!(
            self.goal.directive,
            DirectorDirective::Engage | DirectorDirective::Escort
        ))
    }
}

/// Per-scenario registry of active TTL leases keyed by canonical actor ID.
#[derive(Debug, Default, Clone)]
pub(crate) struct LeaseTable {
    leases: BTreeMap<String, ActiveLease>,
}

impl LeaseTable {
    pub(crate) fn set(
        &mut self,
        actor: impl Into<String>,
        goal: DirectorGoal,
        self_pos: Option<[f32; 2]>,
    ) -> SceneLeaseStatus {
        let actor = actor.into();
        let lease = ActiveLease::new(goal, self_pos);
        let status = lease.to_status();
        self.leases.insert(actor, lease);
        status
    }

    pub(crate) fn clear(&mut self, actor: Option<&str>) -> Vec<String> {
        match actor {
            Some(id) => {
                let mut removed = Vec::new();
                if self.leases.remove(id).is_some() {
                    removed.push(id.to_owned());
                }
                // Also clear prefixed children (e.g. `clock.crow` clears `clock.crow:0`, ...).
                let prefix = format!("{id}:");
                let keys: Vec<String> = self
                    .leases
                    .keys()
                    .filter(|k| k.starts_with(&prefix))
                    .cloned()
                    .collect();
                for key in keys {
                    self.leases.remove(&key);
                    removed.push(key);
                }
                removed
            }
            None => {
                let keys: Vec<String> = self.leases.keys().cloned().collect();
                self.leases.clear();
                keys
            }
        }
    }

    pub(crate) fn get(&self, actor: &str) -> Option<&ActiveLease> {
        self.leases.get(actor)
    }

    pub(crate) fn get_mut(&mut self, actor: &str) -> Option<&mut ActiveLease> {
        self.leases.get_mut(actor)
    }

    pub(crate) fn status(&self, actor: &str) -> Option<SceneLeaseStatus> {
        self.leases.get(actor).map(ActiveLease::to_status)
    }

    pub(crate) fn set_status(&mut self, actor: &str, status: LeaseEvalStatus) {
        if let Some(lease) = self.leases.get_mut(actor) {
            lease.status = status;
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.leases.is_empty()
    }

    /// Advances all leases by one 60 Hz simulation tick and removes expired
    /// entries, returning the actor IDs whose leases expired.
    pub(crate) fn tick_all(&mut self) -> Vec<String> {
        let mut expired = Vec::new();
        self.leases.retain(|actor, lease| {
            lease.remaining_ticks = lease.remaining_ticks.saturating_sub(1);
            if lease.remaining_ticks == 0 {
                expired.push(actor.clone());
                false
            } else {
                true
            }
        });
        expired
    }
}

/// Computes a standoff waypoint along the actor-to-target vector so `follow`
/// and `escort` directives hold a clean separation without colliding.
pub(crate) fn standoff_point(actor_pos: Vec2, target_pos: Vec2, stand_off: f32) -> Vec2 {
    if stand_off <= 1e-3 {
        return target_pos;
    }
    let delta = actor_pos - target_pos;
    let dist = delta.length();
    if dist > 1e-3 {
        target_pos + (delta / dist) * stand_off
    } else {
        target_pos + Vec2::new(0.0, stand_off)
    }
}

/// Scripted testbed duck controller translating a world-space goal into
/// ordinary [`CreatureControls`].
pub(crate) fn scripted_duck_controls(
    pos: Vec2,
    vel: Vec2,
    grounded: bool,
    goal_pos: Vec2,
    arrival_radius: f32,
) -> CreatureControls {
    let dx = goal_pos.x - pos.x;
    let dy = goal_pos.y - pos.y;
    let dist = dx.hypot(dy);
    if dist <= arrival_radius {
        // Gentle counter-braking to settle inside the arrival envelope.
        let brake = (-vel.x * 0.25).clamp(-0.5, 0.5);
        return CreatureControls {
            move_milli: (brake * 1000.0).round() as i16,
            jump: false,
            run: false,
            dive: false,
        };
    }
    let desired_dir = (dx / arrival_radius.max(1.0)).clamp(-1.0, 1.0);
    let want_run = dx.abs() > arrival_radius * 2.5;
    let want_jump = grounded && (dy > 1.8 || (dx.abs() > 2.5 && vel.x.abs() < 0.35));
    let want_dive = !grounded && dy < -3.0 && vel.y > -2.0;
    CreatureControls {
        move_milli: (desired_dir * 1000.0).round() as i16,
        jump: want_jump,
        run: want_run,
        dive: want_dive,
    }
}

/// Scripted testbed Clock Tank controller translating a world-space move goal
/// and optional fire target into ordinary [`TankControls`].
///
/// Uses the Scorched Earth turret convention (`barrel_dir = (facing * cos(elev), sin(elev))`
/// where positive `aim_milli` increases `elevation` regardless of `facing`).
pub(crate) fn scripted_tank_controls(
    pos: Vec2,
    elevation: f32,
    facing: f32,
    goal_pos: Option<Vec2>,
    fire_target: Option<Vec2>,
    weapons_free: bool,
    arrival_radius: f32,
) -> TankControls {
    let drive_milli = if let Some(goal) = goal_pos {
        let dx = goal.x - pos.x;
        if dx.abs() <= arrival_radius {
            0
        } else {
            ((dx / (arrival_radius * 1.5).max(1.0)).clamp(-1.0, 1.0) * 1000.0).round() as i16
        }
    } else {
        0
    };

    let (aim_milli, power_milli, fire) = if weapons_free && let Some(target) = fire_target {
        let delta = target - pos;
        let dx_forward = delta.x * facing;
        let dist = delta.length().max(1.0);
        if dx_forward > 0.5 {
            // Simple ballistic lob along the tank's firing hemisphere:
            // loft slightly above direct line of sight, clamped to valid barrel elevation.
            let desired_elev = (delta.y + 0.28 * dist)
                .atan2(dx_forward)
                .clamp(6.0_f32.to_radians(), 84.0_f32.to_radians());
            let elev_err = desired_elev - elevation;
            let aim_cmd = (elev_err * 3.0).clamp(-1.0, 1.0);
            let desired_power = (dist / 85.0).clamp(0.25, 1.0);
            let power_cmd = ((desired_power - 0.5) * 2.0).clamp(-1.0, 1.0);
            let aligned = elev_err.abs() < 0.14;
            (
                (aim_cmd * 1000.0).round() as i16,
                (power_cmd * 1000.0).round() as i16,
                aligned,
            )
        } else {
            (0, 0, false)
        }
    } else {
        (0, 0, false)
    };

    TankControls {
        drive_milli,
        aim_milli,
        power_milli,
        fire,
    }
}

/// Spacewars ship steering law matching `ship_training::steer_toward_direction`:
/// positive `horizontal` (`turn_milli > 0`) steers clockwise (decreasing `angle`).
fn steer_ship_toward(angle: f32, spin: f32, desired_angle: f32, kp: f32, kd: f32) -> (f32, f32) {
    let err = wrap_angle(desired_angle - angle);
    let turn = (-err * kp + spin * kd).clamp(-1.0, 1.0);
    (turn, err)
}

/// Scripted testbed Spacewars ship controller translating [`ShipOrders`] into
/// ordinary [`ShipControls`] (no physics shortcuts).
pub(crate) fn scripted_ship_controls(
    flight: &FreeFlightObservation,
    orders: &ShipOrders,
    arrival_radius: f32,
) -> ShipControls {
    let pos = flight.ship.position;
    let vel = flight.ship.velocity;
    let angle = flight.ship.angle;
    let spin = flight.ship.spin;
    let nose = Vec2::new(-angle.sin(), angle.cos());

    // Priority 1: when engaging with no explicit nav goal, point at fire target and fire.
    if orders.weapons_free
        && let Some(target) = orders.fire_target
        && !orders.has_nav_goal
    {
        let rel_pos = target.position - pos;
        let dist = rel_pos.length().max(1.0);
        let lead = target.position + (target.velocity - vel) * (dist / 160.0).clamp(0.0, 1.2);
        let to_lead = lead - pos;
        let desired_angle = (-to_lead.x).atan2(to_lead.y);
        let (turn, err) = steer_ship_toward(angle, spin, desired_angle, 2.2, 0.45);
        let aligned = err.abs() < 0.14;
        let thrust: f32 = if dist > 90.0 && err.abs() < 0.5 {
            0.75
        } else if dist < 45.0 {
            0.0
        } else {
            0.3
        };
        let brake: f32 = if dist < 45.0 && vel.length() > 4.0 {
            0.7
        } else {
            0.0
        };
        return ShipControls {
            turn_milli: (turn * 1000.0).round() as i16,
            thrust_milli: (thrust * 1000.0).round() as u16,
            brake_milli: (brake * 1000.0).round() as u16,
            wings: dist > 160.0 && err.abs() < 0.25,
            laser: aligned && dist < 230.0,
            cannon: aligned && dist < 180.0,
        };
    }

    if !orders.has_nav_goal {
        let brake: f32 = if vel.length() > 0.5 { 0.8 } else { 0.0 };
        let turn = (spin * 0.6).clamp(-1.0, 1.0);
        return ShipControls {
            turn_milli: (turn * 1000.0).round() as i16,
            thrust_milli: 0,
            brake_milli: (brake * 1000.0).round() as u16,
            wings: false,
            laser: false,
            cannon: false,
        };
    }

    let rel_pos = orders.nav_goal - pos;
    let rel_vel = vel - orders.nav_goal_velocity;
    let dist = rel_pos.length();

    // Landing mode: hold landed brake ONLY when already parked at the requested
    // destination (not when taking off from another planet to fly elsewhere).
    if orders.want_land
        && flight.landing.phase == LandingPhase::Landed
        && dist <= arrival_radius.max(24.0)
    {
        return ShipControls {
            turn_milli: 0,
            thrust_milli: 0,
            brake_milli: 1000,
            wings: false,
            laser: false,
            cannon: false,
        };
    }

    if orders.want_land && dist < 24.0 {
        let outward = if (pos - flight.planet_motion.position).length_squared() > 1e-4 {
            (pos - flight.planet_motion.position).normalized()
        } else {
            Vec2::Y
        };
        let desired_angle = (-outward.x).atan2(outward.y);
        let (turn, err) = steer_ship_toward(angle, spin, desired_angle, 2.4, 0.55);
        let radial_speed = rel_vel.dot(outward);
        let thrust: f32 = if err.abs() < 0.35 && radial_speed < -2.2 {
            ((-radial_speed - 1.5) * 0.35).clamp(0.15, 0.85)
        } else {
            0.0
        };
        let brake: f32 = if err.abs() < 0.35 && rel_vel.length() > 1.0 {
            0.8
        } else {
            0.2
        };
        return ShipControls {
            turn_milli: (turn * 1000.0).round() as i16,
            thrust_milli: (thrust * 1000.0).round() as u16,
            brake_milli: (brake * 1000.0).round() as u16,
            wings: false,
            laser: false,
            cannon: false,
        };
    }

    // PD velocity-shaping toward `nav_goal` while compensating for gravity.
    let desired_speed = (dist * 0.45).min(if orders.want_land { 28.0 } else { 42.0 });
    let desired_vel = if dist > 1e-3 {
        (rel_pos / dist) * desired_speed
    } else {
        Vec2::ZERO
    };
    let accel_cmd = (desired_vel - rel_vel) * 1.6 - flight.gravity;
    let accel_mag = accel_cmd.length();
    let (turn, thrust, brake): (f32, f32, f32) =
        if dist <= arrival_radius && rel_vel.length() <= 2.0 {
            ((spin * 0.6).clamp(-1.0, 1.0), 0.0, 0.9)
        } else if accel_mag > 0.5 {
            let desired_angle = (-accel_cmd.x).atan2(accel_cmd.y);
            let (turn, _) = steer_ship_toward(angle, spin, desired_angle, 2.4, 0.55);
            let alignment = nose.dot(accel_cmd / accel_mag);
            let thrust = if alignment > 0.45 {
                (accel_mag / 26.0).clamp(0.15, 1.0) * alignment
            } else {
                0.0
            };
            let brake = if alignment < -0.25 && rel_vel.length() > 4.0 {
                0.75
            } else {
                0.0
            };
            (turn, thrust, brake)
        } else {
            ((spin * 0.6).clamp(-1.0, 1.0), 0.0, 0.6)
        };

    let (laser, cannon) = if orders.weapons_free
        && let Some(target) = orders.fire_target
    {
        let to_target = target.position - pos;
        let tdist = to_target.length().max(1.0);
        let aligned = nose.dot(to_target / tdist) > 0.96;
        (aligned && tdist < 230.0, aligned && tdist < 180.0)
    } else {
        (false, false)
    };

    ShipControls {
        turn_milli: (turn * 1000.0).round() as i16,
        thrust_milli: (thrust * 1000.0).round() as u16,
        brake_milli: (brake * 1000.0).round() as u16,
        wings: !orders.want_land && dist > 180.0 && thrust > 0.6,
        laser,
        cannon,
    }
}

/// Scripted testbed on-foot spaceling controller translating a world-space
/// goal on a curved/flat gravity surface into ordinary `(walk, jump, grip)`.
pub(crate) fn scripted_spaceling_controls(
    snap: &SpacelingSnapshot,
    gravity: Vec2,
    goal_pos: Vec2,
    want_grip: bool,
    arrival_radius: f32,
) -> (f32, bool, bool) {
    let up = if gravity.length_squared() > 1e-4 {
        (-gravity).normalized()
    } else {
        Vec2::Y
    };
    let right = Vec2::new(up.y, -up.x);
    let delta = goal_pos - snap.motion.position;
    let tangential = delta.dot(right);
    let vertical = delta.dot(up);
    let dist = delta.length();
    if dist <= arrival_radius {
        return (0.0, snap.needs_get_up(), want_grip);
    }
    let walk = (tangential / arrival_radius.max(0.8)).clamp(-1.0, 1.0);
    let tangent_speed = snap.motion.linear_velocity.dot(right);
    let jump = snap.needs_get_up()
        || (snap.grounded()
            && (vertical > 1.2 || (tangential.abs() > 1.5 && tangent_speed.abs() < 0.15)));
    (walk, jump, want_grip)
}

fn wrap_angle(mut radians: f32) -> f32 {
    while radians > std::f32::consts::PI {
        radians -= std::f32::consts::TAU;
    }
    while radians < -std::f32::consts::PI {
        radians += std::f32::consts::TAU;
    }
    radians
}

#[cfg(test)]
mod tests {
    use super::*;
    use spacewars_control::DirectorTarget;

    #[test]
    fn lease_table_counts_down_deterministically_and_expires() {
        let mut table = LeaseTable::default();
        let status = table.set(
            "clock.duck",
            DirectorGoal::new(
                DirectorDirective::GoTo,
                DirectorTarget::Point { pos: [10.0, -30.0] },
                100,
            ),
            Some([0.0, -30.0]),
        );
        assert_eq!(status.directive, "go_to");
        assert_eq!(status.status, "active");
        // 100 ms at 60 Hz => ceil(6.0) = 6 ticks.
        assert_eq!(table.get("clock.duck").unwrap().remaining_ticks, 6);
        for _ in 0..5 {
            assert!(table.tick_all().is_empty());
        }
        assert_eq!(table.tick_all(), vec!["clock.duck".to_owned()]);
        assert!(table.get("clock.duck").is_none());
    }

    #[test]
    fn lease_table_clears_exact_prefix_and_all() {
        let mut table = LeaseTable::default();
        let goal = DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 5_000);
        table.set("clock.crow:0", goal.clone(), None);
        table.set("clock.crow:1", goal.clone(), None);
        table.set("clock.duck", goal, None);

        let cleared_crows = table.clear(Some("clock.crow"));
        assert_eq!(cleared_crows.len(), 2);
        assert!(table.get("clock.duck").is_some());

        let cleared_all = table.clear(None);
        assert_eq!(cleared_all, vec!["clock.duck".to_owned()]);
        assert!(table.is_empty());
    }

    #[test]
    fn scripted_ship_steering_turns_toward_left_and_right_targets_and_damps_spin() {
        use engine_common::Scenario;
        use scenario_spacewars::surface_sortie::SurfaceSortieScenario;
        use std::time::Duration;

        let mut state = SurfaceSortieScenario::init_open_space_flight(1, 1, &[]);
        SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        let base_flight = state.free_flight_observation(0).expect("open space flight");

        let make_flight = |angle: f32, spin: f32, landed: bool| {
            let mut f = base_flight.clone();
            f.ship.position = Vec2::ZERO;
            f.ship.velocity = Vec2::ZERO;
            f.ship.angle = angle;
            f.ship.spin = spin;
            f.gravity = Vec2::ZERO;
            if landed {
                f.landing.phase = LandingPhase::Landed;
            }
            f
        };

        // B5: Positive horizontal steers clockwise (decreasing angle).
        // Target to the right (+X) from upright (angle = 0) needs clockwise turn (> 0).
        let right_orders = ShipOrders {
            has_nav_goal: true,
            nav_goal: Vec2::new(60.0, 0.0),
            nav_goal_velocity: Vec2::ZERO,
            want_land: false,
            weapons_free: false,
            fire_target: None,
        };
        let right_ctrl = scripted_ship_controls(&make_flight(0.0, 0.0, false), &right_orders, 8.0);
        assert!(
            right_ctrl.turn_milli > 500,
            "target to the right must command positive (clockwise) turn, got {}",
            right_ctrl.turn_milli
        );

        // Target to the left (-X) from upright needs counter-clockwise turn (< 0).
        let left_orders = ShipOrders {
            nav_goal: Vec2::new(-60.0, 0.0),
            ..right_orders
        };
        let left_ctrl = scripted_ship_controls(&make_flight(0.0, 0.0, false), &left_orders, 8.0);
        assert!(
            left_ctrl.turn_milli < -500,
            "target to the left must command negative (CCW) turn, got {}",
            left_ctrl.turn_milli
        );

        // Idle spin damping: positive CCW spin needs positive clockwise counter-torque (> 0).
        let idle = ShipOrders::default();
        let damp_ccw = scripted_ship_controls(&make_flight(0.0, 1.5, false), &idle, 8.0);
        assert!(damp_ccw.turn_milli > 0);
        let damp_cw = scripted_ship_controls(&make_flight(0.0, -1.5, false), &idle, 8.0);
        assert!(damp_cw.turn_milli < 0);

        // B4: When landed on Planet A and ordered to land on distant Planet B, do NOT park with brake=1000.
        let far_land = ShipOrders {
            has_nav_goal: true,
            nav_goal: Vec2::new(0.0, 200.0),
            nav_goal_velocity: Vec2::ZERO,
            want_land: true,
            weapons_free: false,
            fire_target: None,
        };
        let takeoff = scripted_ship_controls(&make_flight(0.0, 0.0, true), &far_land, 8.0);
        assert!(
            takeoff.thrust_milli > 0 && takeoff.brake_milli < 1000,
            "land_on distant planet from landed ship must thrust for takeoff, got {takeoff:?}"
        );
    }

    #[test]
    fn scripted_tank_controls_aims_and_fires_for_both_left_and_right_facing_tanks() {
        // Right-facing tank (slot 0, facing +1) engaging target to its right.
        let right_low = scripted_tank_controls(
            Vec2::new(-20.0, -30.0),
            0.1,
            1.0,
            None,
            Some(Vec2::new(20.0, -30.0)),
            true,
            2.5,
        );
        assert!(right_low.aim_milli > 0, "must elevate toward higher arc");

        // Left-facing tank (slot 1, facing -1) engaging target to its left (B9).
        let left_low = scripted_tank_controls(
            Vec2::new(20.0, -30.0),
            0.1,
            -1.0,
            None,
            Some(Vec2::new(-20.0, -30.0)),
            true,
            2.5,
        );
        assert!(
            left_low.aim_milli > 0,
            "left-facing tank must elevate positively in local elevation convention, got {}",
            left_low.aim_milli
        );
        assert_eq!(left_low.aim_milli, right_low.aim_milli);

        // When aligned in elevation, both facing directions fire.
        let desired_elev = (0.28_f32 * 40.0).atan2(40.0);
        let right_aligned = scripted_tank_controls(
            Vec2::new(-20.0, -30.0),
            desired_elev,
            1.0,
            None,
            Some(Vec2::new(20.0, -30.0)),
            true,
            2.5,
        );
        let left_aligned = scripted_tank_controls(
            Vec2::new(20.0, -30.0),
            desired_elev,
            -1.0,
            None,
            Some(Vec2::new(-20.0, -30.0)),
            true,
            2.5,
        );
        assert!(right_aligned.fire && left_aligned.fire);
    }
}
