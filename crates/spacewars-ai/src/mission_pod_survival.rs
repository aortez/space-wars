//! Match-mode escape-pod and airborne on-foot survival using ordinary controls.
//!
//! Covers three physical failure modes in open-space combat matches:
//! 1. Escape pods driven toward the arena wall, a planet surface or the sun
//!    while tumbling (brake alone cannot arrest high cannon impulses; adding
//!    counter-spin and outward/inward main thrust cuts stopping distance).
//! 2. Escape pods lingering far above a planet at `RecoverShipTask`'s slow
//!    local landing speed while exposed to an opposing ship.
//! 3. Airborne on-foot pilots ejected from a destroyed pod who otherwise send
//!    neutral controls with a full jetpack until hitting the wall, a planet or
//!    the sun.
use super::*;
use engine_rapier::spaceling::jetpack;
use scenario_spacewars::surface_sortie::{
    LandingPhase, flight::FlightControlLimits, pilot::PilotObservationV1,
};

const POD_FAST_SPIN: f32 = 3.5;
const POD_EDGE_MARGIN: f32 = 35.0;
const POD_EDGE_HYSTERESIS: f32 = 40.0;
const POD_RETURN_ENTRY_ALTITUDE: f32 = 22.0;
const POD_RETURN_START_ALTITUDE: f32 = 38.0;
const POD_RETURN_HANDOFF_ALTITUDE: f32 = 28.0;
const POD_RETURN_HANDOFF_SPEED: f32 = 10.0;
const POD_RETURN_MAX_SPEED: f32 = 58.0;
const POD_SHELTER_RANGE: f32 = 280.0;
const POD_SHELTER_ANGLE: f32 = 0.75;
const AIR_TARGET_SINK: f32 = 4.5;

#[derive(Debug, Clone, Default)]
pub(super) struct PodSurvival {
    pub(super) edge_rescue: bool,
    pub(super) fast_return: Option<usize>,
    pub(super) seen_pods_lost: u64,
    pub(super) air_rescue_active: bool,
    pub(super) air_pack_armed: bool,
    pub(super) air_jump_was_held: bool,
}

impl PodSurvival {
    pub(super) fn clear_air(&mut self) {
        self.air_rescue_active = false;
        self.air_pack_armed = false;
        self.air_jump_was_held = false;
    }

    pub(super) fn clear_all(&mut self) {
        self.edge_rescue = false;
        self.fast_return = None;
        self.clear_air();
    }
}

/// Applies full counter-spin when tumbling and fires main thrust whenever the
/// pod nose points along `desired_dir`, combining `brake_held` with thrust.
fn pod_emergency_burn(
    p: &PilotObservationV1,
    limits: FlightControlLimits,
    desired_dir: Vec2,
    brake_held: bool,
) -> CombatIntent {
    let dir = desired_dir.normalized();
    let forward = Vec2::Y.rotate_radians(p.ship.angle);
    let tumbling = p.ship.spin.abs() > POD_FAST_SPIN;
    let horizontal = if tumbling {
        // Positive horizontal commands negative spin (`desired_spin = -turn * turn_speed`),
        // so matching the current spin sign always decelerates the tumble at max rate.
        p.ship.spin.signum()
    } else {
        let error = shortest_heading_error(dir.rotate_radians(-p.ship.angle));
        let desired_spin = (-error * 3.0).clamp(-limits.turn_speed, limits.turn_speed);
        let assist = if p.landing.assist_strength > 0.0 {
            p.planet.motion.spin
        } else {
            0.0
        };
        ((assist - (desired_spin - (p.ship.spin - desired_spin) * 0.2)) / limits.turn_speed)
            .clamp(-1.0, 1.0)
    };
    let align_threshold = if tumbling { 0.15 } else { 0.5 };
    let primary_held = dir.length_squared() > 0.01 && forward.dot(dir) > align_threshold;
    CombatIntent {
        flight: FlightIntent {
            controls: SurfaceSortieAction {
                horizontal,
                primary_held,
                brake_held,
                interact_held: false,
                claim_held: false,
            },
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Returns the upward escape normal if the pod is plunging rapidly toward any
/// planet surface and needs immediate arrest to avoid impact breakup.
fn planet_plunge_normal(o: &MissionObservationV1) -> Option<Vec2> {
    let p = &o.local.combat.recovery.flight.pilot;
    let mut worst: Option<(f32, Vec2)> = None;
    for planet in &o.planets {
        let off = p.ship.position - planet.motion.position;
        let up = off.normalized();
        let alt = off.length() - planet.radius;
        let falling = (-(p.ship.velocity - planet.motion.velocity).dot(up)).max(0.0);
        if falling > 22.0 && alt < 24.0 + falling * falling / 45.0 {
            let margin = alt - falling * falling / 45.0;
            if worst.is_none_or(|(best_margin, _)| margin < best_margin) {
                worst = Some((margin, up));
            }
        }
    }
    worst.map(|(_, up)| up)
}

fn pod_clear_entry(o: &MissionObservationV1, target: usize, point: Vec2) -> bool {
    o.planets
        .iter()
        .filter(|planet| planet.index != target)
        .all(|planet| point.distance_to(planet.motion.position) >= planet.radius + 40.0)
        && o.sun
            .is_none_or(|sun| point.distance_to(sun.position) >= sun.radius + 65.0)
        && keep_out::guards(o).all(|tank| point.distance_to(tank.mount) >= keep_out::CLEAR)
        && point.distance_to(o.boundary.center) <= o.boundary.radius - 45.0
}

fn pod_entry_point(o: &MissionObservationV1, target: &PilotPlanetObservation) -> Vec2 {
    let p = &o.local.combat.recovery.flight.pilot;
    let offset = p.ship.position - target.motion.position;
    let alt = offset.length() - target.radius;
    let radial = offset.normalized();
    let shell = target.radius + POD_RETURN_ENTRY_ALTITUDE;

    let preferred_bearing = if alt > 45.0
        && let Some(opp) = o.opponent
        && p.ship.position.distance_to(opp.motion.position) < POD_SHELTER_RANGE
    {
        let opp_radial = (opp.motion.position - target.motion.position).normalized();
        if radial.dot(opp_radial) > 0.15 {
            let cross = opp_radial.x * radial.y - opp_radial.y * radial.x;
            let side = if cross >= 0.0 { 1.0 } else { -1.0 };
            let sheltered = radial.rotate_radians(side * POD_SHELTER_ANGLE);
            if pod_clear_entry(o, target.index, target.motion.position + sheltered * shell) {
                sheltered
            } else {
                radial
            }
        } else {
            radial
        }
    } else {
        radial
    };

    // Once approaching the target planet with live pod landing sites surveyed,
    // aim straight above a real site near the preferred bearing so handoff
    // enters final descent with minimal sideways crawl.
    let preferred_point = target.motion.position + preferred_bearing * shell;
    if p.planet.index == target.index && alt < 95.0 && !o.local.combat.recovery.sites.is_empty() {
        let site = o
            .local
            .combat
            .recovery
            .sites
            .iter()
            .filter(|s| s.id.planet == target.index)
            .map(|s| {
                // Keep the entry waypoint outside the limb-clearance shell so
                // a directly accessible site never triggers a sideways detour.
                let raw_hover = s.vehicle_position + s.normal * POD_RETURN_ENTRY_ALTITUDE;
                let hover_off = raw_hover - target.motion.position;
                let hover = if hover_off.length() < shell {
                    target.motion.position + hover_off.normalized() * shell
                } else {
                    raw_hover
                };
                (hover, hover.distance_to(preferred_point))
            })
            .filter(|(hover, _)| pod_clear_entry(o, target.index, *hover))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((hover, _)) = site {
            return hover;
        }
    }

    if pod_clear_entry(o, target.index, preferred_point) {
        return preferred_point;
    }
    const SAMPLES: u32 = 16;
    let mut best: Option<(Vec2, f32)> = None;
    for i in 1..SAMPLES {
        let bearing = radial.rotate_radians(std::f32::consts::TAU * i as f32 / SAMPLES as f32);
        let point = target.motion.position + bearing * shell;
        if pod_clear_entry(o, target.index, point) {
            let dist = p.ship.position.distance_to(point);
            if best.is_none_or(|(_, best_dist)| dist < best_dist) {
                best = Some((point, dist));
            }
        }
    }
    best.map_or(preferred_point, |(point, _)| point)
}

impl MaterialMissionPilot {
    /// Tracks pod losses in match mode so a survivor ejected from a lost pod
    /// always gets a fresh recovery task once it reaches ground.
    pub(super) fn observe_pod_survival(&mut self, o: &MissionObservationV1) {
        let p = &o.local.combat.recovery.flight.pilot;
        let pods_lost = p.recovery.as_ref().map_or(0, |r| r.pods_lost);
        if o.match_rules && pods_lost > self.pod_survival.seen_pods_lost {
            self.pod_survival.edge_rescue = false;
            self.pod_survival.fast_return = None;
            self.pod_survival.clear_air();
            if self.pod_departure.is_none() {
                self.recovery = Some(RecoverShipTask::new(self.context));
                #[cfg(feature = "terrain-recovery")]
                self.configure_recovery_task();
            }
        }
        self.pod_survival.seen_pods_lost = pods_lost;
        if p.ship_available && p.ship_form == ShipForm::Ship {
            self.pod_survival.clear_all();
        }
    }

    /// Emergency sun escape for a match escape pod: handles rapid cannon-induced
    /// spin cleanly and combines brake + outward thrust when plunging inward.
    pub(super) fn pod_sun_escape_intent(
        &mut self,
        o: &MissionObservationV1,
        up: Vec2,
    ) -> CombatIntent {
        let f = &o.local.combat.recovery.flight;
        let p = &f.pilot;
        if o.match_rules
            && p.ship_form == ShipForm::EscapePod
            && (p.ship.spin.abs() > POD_FAST_SPIN || p.ship.velocity.dot(up) < -10.0)
        {
            let sun_clear = o
                .sun
                .is_none_or(|sun| p.ship.position.distance_to(sun.position) > sun.radius + 35.0);
            let dir = if sun_clear && let Some(pl_up) = planet_plunge_normal(o) {
                pl_up
            } else {
                up
            };
            pod_emergency_burn(p, f.flight.limits, dir, true)
        } else {
            self.guide(o, up * 25.0)
        }
    }

    /// Arrests an escape pod driven toward the arena wall or plunging rapidly
    /// into a planet before impact breakup, combining brake with counter-spin
    /// and main thrust.
    pub(super) fn pod_boundary_intent(&mut self, o: &MissionObservationV1) -> Option<CombatIntent> {
        let f = &o.local.combat.recovery.flight;
        let p = &f.pilot;
        if !o.match_rules
            || !p.controls_armed
            || !p.ship_available
            || p.ship_form != ShipForm::EscapePod
            || !matches!(p.location, PilotLocation::Aboard(_))
            || p.landing.phase == LandingPhase::Landed
        {
            self.pod_survival.edge_rescue = false;
            return None;
        }

        let offset = p.ship.position - o.boundary.center;
        let dist = offset.length();
        let (outward, edge_clearance, out_speed) = if dist >= 1.0 {
            let outward = offset / dist;
            (
                outward,
                o.boundary.radius - dist,
                p.ship.velocity.dot(outward),
            )
        } else {
            (Vec2::X, o.boundary.radius, 0.0)
        };

        // Arrest a high-speed plunge into any planet before thrusting inward
        // from a more distant arena wall, unless a pod departure is already
        // managing planet climbs via `departure_climb`.
        if edge_clearance > 40.0
            && self.pod_departure.is_none()
            && let Some(pl_up) = planet_plunge_normal(o)
        {
            self.goal(MissionGoal::Recover, p.tick);
            self.telemetry.reason = Some("braking escape pod planet plunge");
            return Some(pod_emergency_burn(p, f.flight.limits, pl_up, true));
        }

        if dist < 1.0 {
            self.pod_survival.edge_rescue = false;
            return None;
        }
        // Trigger from observed outward speed without double-counting spin
        // ripple (which already reaches its peak every few ticks), and retain a
        // spin margin in the release test so high-spin troughs never flicker off.
        let spin_margin = p.ship.spin.abs() * 0.55;
        let closing = out_speed.max(0.0);
        let decel = (f.flight.limits.brake_acceleration * 0.85
            - p.flight_acceleration().dot(outward).max(0.0))
        .max(15.0);
        let stop_dist = closing * closing / (2.0 * decel) + closing * 0.35 + POD_EDGE_MARGIN;

        if !self.pod_survival.edge_rescue {
            if (out_speed > 5.0 && edge_clearance <= stop_dist) || edge_clearance < 22.0 {
                self.pod_survival.edge_rescue = true;
            }
        } else if edge_clearance > (stop_dist + POD_EDGE_HYSTERESIS).max(55.0)
            && out_speed + spin_margin <= 2.0
        {
            self.pod_survival.edge_rescue = false;
        }
        if !self.pod_survival.edge_rescue {
            return None;
        }

        self.goal(MissionGoal::Recover, p.tick);
        self.telemetry.reason = Some("braking escape pod inside arena boundary");
        let v_tan = p.ship.velocity - outward * out_speed;
        let desired_dir = if out_speed > 15.0 {
            let inward = -outward * (out_speed + 35.0) - v_tan * 0.35;
            if inward.normalized().dot(-outward) >= 0.85 {
                inward.normalized()
            } else {
                -outward
            }
        } else {
            -outward
        };
        Some(pod_emergency_burn(p, f.flight.limits, desired_dir, true))
    }

    /// Flies a high-altitude escape pod briskly down to a non-defended planet
    /// before handing off to `RecoverShipTask` for the final terrain survey and
    /// landing, instead of crawling down from open space at 9 m/s.
    pub(super) fn pod_return_intent(&mut self, o: &MissionObservationV1) -> Option<CombatIntent> {
        let f = &o.local.combat.recovery.flight;
        let p = &f.pilot;
        if !o.match_rules
            || !p.controls_armed
            || !p.ship_available
            || p.ship_form != ShipForm::EscapePod
            || !matches!(p.location, PilotLocation::Aboard(_))
            || p.landing.phase == LandingPhase::Landed
            || self.pod_departure.is_some()
            || o.local
                .combat
                .recovery
                .pod_righting
                .is_some_and(|r| r.remaining_seconds > 0.0 || r.eligible)
        {
            self.pod_survival.fast_return = None;
            return None;
        }

        let Some(target) = self.select_pod_return_planet(o) else {
            self.pod_survival.fast_return = None;
            return None;
        };
        let offset = p.ship.position - target.motion.position;
        let alt = offset.length() - target.radius;
        let rel_vel = p.ship.velocity - target.motion.velocity;
        let rel_speed = rel_vel.length();

        let was_active = self.pod_survival.fast_return.is_some();
        if !was_active {
            if alt > POD_RETURN_START_ALTITUDE || target.index != p.planet.index {
                self.pod_survival.fast_return = Some(target.index);
            } else {
                return None;
            }
        } else if p.planet.index == target.index
            && alt < POD_RETURN_HANDOFF_ALTITUDE
            && rel_speed < POD_RETURN_HANDOFF_SPEED
            && p.ship.spin.abs() < 2.0
        {
            self.pod_survival.fast_return = None;
            if self
                .recovery
                .as_ref()
                .is_none_or(|r| r.telemetry().status == TaskStatus::Blocked)
            {
                self.recovery = Some(RecoverShipTask::new(self.context));
                #[cfg(feature = "terrain-recovery")]
                self.configure_recovery_task();
            }
            return None;
        } else {
            self.pod_survival.fast_return = Some(target.index);
        }

        self.goal(MissionGoal::Recover, p.tick);
        self.telemetry.reason = Some("returning escape pod to planet");

        // Keep clear of every other planet first.
        for other in &o.planets {
            if other.index == target.index {
                continue;
            }
            let other_offset = p.ship.position - other.motion.position;
            let other_up = other_offset.normalized();
            let other_alt = other_offset.length() - other.radius;
            let falling = (-(p.ship.velocity - other.motion.velocity).dot(other_up)).max(0.0);
            if other_alt < 35.0 + falling * falling / 50.0 {
                let climb = other.motion.velocity + other_up * 18.0;
                return Some(if p.ship.spin.abs() > POD_FAST_SPIN {
                    pod_emergency_burn(p, f.flight.limits, other_up, falling > 0.0)
                } else {
                    self.steer(o, climb, falling > 0.0)
                });
            }
        }

        let planet_up = offset.normalized();
        let closing = (-rel_vel.dot(planet_up)).max(0.0);
        // Never allow the pod to plunge past the landing shell toward the surface.
        if alt < 18.0 + closing * closing / 36.0 {
            let safe = target.motion.velocity + planet_up * 12.0;
            return Some(if p.ship.spin.abs() > POD_FAST_SPIN {
                pod_emergency_burn(p, f.flight.limits, planet_up, true)
            } else {
                self.steer(o, safe, true)
            });
        }

        // Already inside handoff altitude: arrest excess speed and align upright.
        if p.planet.index == target.index && alt < POD_RETURN_HANDOFF_ALTITUDE {
            let settle = target.motion.velocity + planet_up * 4.0;
            return Some(if p.ship.spin.abs() > POD_FAST_SPIN {
                pod_emergency_burn(
                    p,
                    f.flight.limits,
                    (settle - p.ship.velocity).normalized(),
                    true,
                )
            } else {
                self.steer(o, settle, true)
            });
        }

        let entry = pod_entry_point(o, target);
        // If the segment from the pod to `entry` genuinely cuts across the
        // planet's limb (interior closest approach inside the clearance margin),
        // step tangentially outside the surface before diving in.
        let ab = entry - p.ship.position;
        let ab_len_sq = ab.length_squared();
        let proj_t = if ab_len_sq > 1e-6 {
            (target.motion.position - p.ship.position).dot(ab) / ab_len_sq
        } else {
            0.0
        };
        let toward = (entry - target.motion.position).normalized();
        let angle = libm::atan2f(
            planet_up.x * toward.y - planet_up.y * toward.x,
            planet_up.dot(toward),
        );
        let limb_obstructed = proj_t > 0.0
            && proj_t < 1.0
            && angle.abs() >= 0.05
            && crate::landing_safety::distance_to_segment(
                target.motion.position,
                p.ship.position,
                entry,
            ) < target.radius + 20.0;
        let target_point = if limb_obstructed {
            let step = angle.clamp(-0.5, 0.5);
            target.motion.position + planet_up.rotate_radians(step) * (target.radius + 36.0)
        } else {
            entry
        };

        let waypoint = self.route_waypoint(o, target_point, Some(target.index));
        let delta = waypoint - p.ship.position;
        let dist = delta.length();
        let approach_speed = (2.0 * 14.0 * (dist - 2.0).max(0.0))
            .sqrt()
            .clamp(6.0, POD_RETURN_MAX_SPEED);
        let base_vel = self.detour_velocity(o, target.motion.velocity);
        let desired_world = base_vel + delta.normalized() * approach_speed;

        if p.ship.spin.abs() > POD_FAST_SPIN {
            let accel_dir = (desired_world - p.ship.velocity).normalized();
            let moving_away = rel_vel.dot(delta.normalized()) < 0.0;
            return Some(pod_emergency_burn(
                p,
                f.flight.limits,
                accel_dir,
                moving_away || rel_speed > approach_speed + 12.0,
            ));
        }

        let safe_closing = (2.0 * 18.0 * (alt - 18.0).max(0.0)).sqrt();
        let brake = closing > safe_closing || rel_speed > approach_speed + 8.0;
        Some(self.steer(o, desired_world, brake))
    }

    fn select_pod_return_planet<'a>(
        &self,
        o: &'a MissionObservationV1,
    ) -> Option<&'a PilotPlanetObservation> {
        let p = &o.local.combat.recovery.flight.pilot;
        let cooldown = p.tick < self.pod_departure_retry_tick;
        let eligible = |planet: &&PilotPlanetObservation| {
            // Honor the defended-departure retry cooldown so local recovery
            // gets its reserved window instead of immediately flying elsewhere.
            if cooldown && planet.index != p.planet.index {
                return false;
            }
            let owned = planet
                .claim
                .as_ref()
                .is_some_and(|c| c.owner == Some(p.owner));
            owned || !defended(planet)
        };
        let score = |planet: &PilotPlanetObservation| {
            let alt =
                (p.ship.position.distance_to(planet.motion.position) - planet.radius).max(0.0);
            let owned = planet
                .claim
                .as_ref()
                .is_some_and(|c| c.owner == Some(p.owner));
            alt - if owned { 35.0 } else { 0.0 }
        };
        let best = o
            .planets
            .iter()
            .filter(eligible)
            .min_by(|a, b| score(a).total_cmp(&score(b)))?;
        if let Some(current_idx) = self.pod_survival.fast_return
            && let Some(current) = o
                .planets
                .iter()
                .find(|planet| planet.index == current_idx && eligible(planet))
            && score(current) <= score(best) + 80.0
        {
            return Some(current);
        }
        Some(best)
    }

    /// Guides an airborne on-foot pilot in match mode using ordinary walk and
    /// jetpack controls: escaping solar heat, braking before planet impact,
    /// fighting drift toward the arena wall, and capturing onto a nearby planet.
    pub(super) fn airborne_pilot_intent(
        &mut self,
        o: &MissionObservationV1,
    ) -> Option<CombatIntent> {
        let p = &o.local.combat.recovery.flight.pilot;
        if !o.match_rules
            || p.ship_available
            || p.location != PilotLocation::OnFoot
            || p.supported_planet.is_some()
        {
            self.pod_survival.clear_air();
            return None;
        }
        let actor = p.actor?;

        // Check nearest planet kinematics and sun/edge hazards to separate
        // open-space drift / fast falls from normal low-altitude surface hops.
        let nearest = o.planets.iter().min_by(|a, b| {
            let da = actor.position.distance_to(a.motion.position) - a.radius;
            let db = actor.position.distance_to(b.motion.position) - b.radius;
            da.total_cmp(&db)
        });
        let (nearest_alt, falling_nearest, rel_speed_nearest) =
            nearest.map_or((f32::INFINITY, 0.0, actor.velocity.length()), |planet| {
                let off = actor.position - planet.motion.position;
                let pl_up = off.normalized();
                let alt = off.length() - planet.radius;
                let rel = actor.velocity - planet.velocity_at(actor.position);
                (alt, -rel.dot(pl_up), rel.length())
            });
        let edge_offset = actor.position - o.boundary.center;
        let edge_dist = edge_offset.length();
        let outward = if edge_dist > 1.0 {
            edge_offset / edge_dist
        } else {
            Vec2::X
        };
        let edge_clearance = o.boundary.radius - edge_dist;
        let out_speed = actor.velocity.dot(outward);
        let sun_danger = o.sun.is_some_and(|sun| {
            let sun_off = actor.position - sun.position;
            let sun_dist = sun_off.length();
            let closest_t = (-sun_off.dot(actor.velocity)
                / actor.velocity.length_squared().max(0.01))
            .clamp(0.0, 2.5);
            let closest = (sun_off + actor.velocity * closest_t).length();
            closest < sun.radius + 45.0 || sun_dist < sun.radius + 75.0
        });
        let edge_danger = edge_clearance < 120.0
            || (out_speed > 12.0 && edge_clearance < out_speed * out_speed / 25.0 + 120.0);

        if !self.pod_survival.air_rescue_active {
            let crossing = self
                .recovery
                .as_ref()
                .and_then(|r| r.telemetry().ground.as_ref())
                .is_some_and(|g| {
                    matches!(
                        g.goal,
                        crate::ground_task::GroundGoal::JetpackLift
                            | crate::ground_task::GroundGoal::JetpackCross
                            | crate::ground_task::GroundGoal::JetpackLand
                    )
                });
            let urgent = sun_danger || edge_danger || falling_nearest > 18.0;
            let open_space = !crossing
                && (nearest_alt > 22.0
                    || falling_nearest > 14.0
                    || (rel_speed_nearest > 20.0 && nearest_alt > 6.0));
            if urgent || open_space {
                self.pod_survival.air_rescue_active = true;
                self.pod_survival.air_jump_was_held =
                    self.previous_intent.flight.controls.primary_held;
            } else {
                return None;
            }
        }

        self.goal(MissionGoal::Recover, p.tick);
        if !p.controls_armed || !p.balanced {
            self.pod_survival.air_pack_armed = false;
            self.pod_survival.air_jump_was_held = false;
            self.telemetry.reason = Some("awaiting airborne pilot control");
            return Some(CombatIntent::default());
        }

        let up = p.actor_up.normalized();
        let right = Vec2::new(up.y, -up.x);
        let jp = o.local.combat.recovery.jetpack.as_ref();
        let charge = jp.map_or(0.0, |j| j.charge);
        let g_mag = jp.map_or(0.0, |j| j.gravity.length());
        let has_gravity = jp.is_some_and(|j| j.gravity.length_squared() > 1e-6);
        let upright_for_pack = if has_gravity {
            let grav_up = -jp.unwrap().gravity.normalized();
            let desired_angle = libm::atan2f(grav_up.y, grav_up.x) - std::f32::consts::FRAC_PI_2;
            let tilt = (desired_angle - actor.angle + std::f32::consts::PI)
                .rem_euclid(std::f32::consts::TAU)
                - std::f32::consts::PI;
            // Stay slightly inside SpacelingAssembly's FRAC_PI_4 get-up limit
            // so a rising edge is never rejected by the motor on the same tick.
            tilt.abs() <= std::f32::consts::FRAC_PI_4 - 0.02
        } else {
            false
        };
        let ref_vel = jp.map_or(Vec2::ZERO, |j| j.reference_velocity);
        let ascent = (actor.velocity - ref_vel).dot(up);

        let mut want_burn = false;
        let mut horizontal = 0.0_f32;

        // 1. Escape solar heat / plunge.
        if sun_danger && let Some(sun) = o.sun {
            let sun_off = actor.position - sun.position;
            let sun_dist = sun_off.length();
            let sun_radial = sun_off.normalized();
            let sun_closing = -actor.velocity.dot(sun_radial);
            self.telemetry.reason = Some("escaping sun on foot");
            if up.dot(sun_radial) > 0.25 && charge > 0.0 {
                want_burn = sun_closing > -4.0 || sun_dist < sun.radius + 60.0;
            }
            let away_tan = sun_radial.dot(right);
            horizontal = if away_tan.abs() > 0.15 {
                away_tan.signum()
            } else {
                let cur_tan = actor.velocity.dot(right);
                if cur_tan.abs() > 1.0 {
                    cur_tan.signum()
                } else {
                    1.0
                }
            };
        } else {
            // 2. Soft-landing brake before hitting any planet surface.
            let mut landing_handled = false;
            if let Some(planet) = nearest {
                let pl_off = actor.position - planet.motion.position;
                let pl_up = pl_off.normalized();
                let alt = pl_off.length() - planet.radius;
                let rel_vel = actor.velocity - planet.velocity_at(actor.position);
                let falling = -rel_vel.dot(pl_up);
                let up_align = up.dot(pl_up);
                if falling > AIR_TARGET_SINK && up_align > 0.4 && charge > 0.0 {
                    let net_decel = (jetpack::THRUST * up_align - g_mag.max(12.0)).max(10.0);
                    let t_stop = ((falling - AIR_TARGET_SINK) / net_decel)
                        .clamp(0.0, charge * jetpack::BURN_SECONDS);
                    let stop_alt = (falling * t_stop - 0.5 * net_decel * t_stop * t_stop)
                        + falling * 0.15
                        + 6.0;
                    if alt <= stop_alt || (alt < 12.0 && falling > 5.0) {
                        want_burn = true;
                        landing_handled = true;
                    }
                    if alt <= stop_alt + 40.0 {
                        let desired_tan = planet.velocity_at(actor.position).dot(right);
                        horizontal = ((desired_tan - ref_vel.dot(right)) / jetpack::AIR_SPEED)
                            .clamp(-1.0, 1.0);
                        landing_handled = true;
                        self.telemetry.reason = Some("braking on-foot landing");
                    }
                }
            }

            // 3. Brake away from the arena boundary.
            if !landing_handled && (out_speed > 3.0 || edge_clearance < 120.0) {
                self.telemetry.reason = Some("braking on-foot drift inside boundary");
                let out_right = outward.dot(right);
                horizontal = if out_right.abs() > 0.1 {
                    -out_right.signum()
                } else {
                    -((actor.velocity - ref_vel).dot(right) / 5.0).clamp(-1.0, 1.0)
                };
                if up.dot(-outward) > 0.25
                    && out_speed > 6.0
                    && edge_clearance < out_speed * out_speed / 35.0 + 60.0
                    && charge > 0.35
                    && ascent < jetpack::RISE_SPEED - 0.5
                {
                    want_burn = true;
                }
            } else if !landing_handled {
                // 4. Steer toward the nearest non-defended planet to capture into its gravity.
                self.telemetry.reason = Some("guiding airborne pilot to planet");
                let capture_planet = o
                    .planets
                    .iter()
                    .filter(|planet| {
                        let owned = planet
                            .claim
                            .as_ref()
                            .is_some_and(|c| c.owner == Some(p.owner));
                        owned || !defended(planet)
                    })
                    .min_by(|a, b| {
                        let da = actor.position.distance_to(a.motion.position) - a.radius;
                        let db = actor.position.distance_to(b.motion.position) - b.radius;
                        da.total_cmp(&db)
                    })
                    .or(nearest);
                if let Some(planet) = capture_planet {
                    let to_planet = (planet.motion.position - actor.position).normalized();
                    let desired_tan = planet.motion.velocity.dot(right)
                        + to_planet.dot(right) * jetpack::AIR_SPEED;
                    horizontal =
                        ((desired_tan - ref_vel.dot(right)) / jetpack::AIR_SPEED).clamp(-1.0, 1.0);
                }
            }
        }

        // A single rising edge while upright in gravity arms the jetpack in
        // mid-air and unlocks 20 m/s^2 powered air steering at zero ongoing
        // energy cost. Sending a rising edge while tilted > 45 deg triggers
        // get-up instead and disarms the pack, so wait until upright.
        let want_arm_pulse = !self.pod_survival.air_pack_armed
            && charge > 0.1
            && (up.dot(outward) < 0.7 || edge_clearance > 40.0 || ascent >= jetpack::RISE_SPEED);
        let burn_rejected = want_burn
            && self.pod_survival.air_jump_was_held
            && jp.is_some_and(|j| !j.burning && j.charge > 0.0)
            && ascent < jetpack::RISE_SPEED - 0.5;
        if burn_rejected {
            self.pod_survival.air_pack_armed = false;
        }
        let needs_rearm = self.pod_survival.air_jump_was_held
            && (!self.pod_survival.air_pack_armed || burn_rejected);
        let want_press = want_burn || want_arm_pulse;
        let rising_edge_blocked = !self.pod_survival.air_jump_was_held && !upright_for_pack;
        let primary_held = if needs_rearm || rising_edge_blocked {
            false
        } else {
            want_press
        };
        if primary_held && !self.pod_survival.air_jump_was_held {
            self.pod_survival.air_pack_armed = upright_for_pack;
        }
        self.pod_survival.air_jump_was_held = primary_held;

        Some(CombatIntent {
            flight: FlightIntent {
                controls: SurfaceSortieAction {
                    horizontal,
                    primary_held,
                    brake_held: false,
                    interact_held: false,
                    claim_held: false,
                },
                ..Default::default()
            },
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_common::Scenario;
    use scenario_spacewars::surface_sortie::{
        SurfaceSortieScenario,
        impact::RecoveryHazard,
        mission::MissionOpponent,
        pilot::{MaterialFlightStart, PilotMotion},
    };
    use std::time::Duration;

    const DT: Duration = Duration::from_nanos(16_666_667);

    fn pod_fixture() -> (MaterialMissionPilot, MissionObservationV1) {
        let mut state = SurfaceSortieScenario::init_material_match(42);
        SurfaceSortieScenario::step(&mut state, &[], DT);
        let mut o = state.mission_observation(0, None);
        o.sun = None;
        o.local.sun = None;
        o.opponent = None;
        o.local.combat.target = None;
        o.tanks.clear();
        for planet in &mut o.planets {
            let claim = planet.claim.as_mut().unwrap();
            claim.owner = None;
            claim.opposition = Default::default();
        }
        let p = &mut o.local.combat.recovery.flight.pilot;
        p.tick = 100;
        p.controls_armed = true;
        p.queries_ready = true;
        p.ship_available = true;
        p.ship_form = ShipForm::EscapePod;
        p.location = PilotLocation::Aboard(p.vehicle);
        p.landing.phase = LandingPhase::Flying;
        p.landing.supported_feet = 0;
        p.planet = o.planets[0].clone();
        p.ship.position = p.planet.motion.position + Vec2::Y * (p.planet.radius + 160.0);
        p.ship.velocity = p.planet.motion.velocity;
        p.ship.angle = 0.0;
        p.ship.spin = 0.0;
        let context = BrainReset {
            actor: p.owner,
            episode_seed: 42,
        };
        let bot = MaterialMissionPilot::new(context, CombatBreakSettings::default());
        (bot, o)
    }

    #[test]
    fn tumbling_pod_near_boundary_counter_spins_brakes_and_pulses_inward_in_matches() {
        let (mut bot, mut o) = pod_fixture();
        let center = o.boundary.center;
        let radius = o.boundary.radius;
        let p = &mut o.local.combat.recovery.flight.pilot;
        // Place pod near the +X arena boundary, flying outward and spinning fast
        // with its nose momentarily pointed inward (-X, angle = +PI/2).
        p.ship.position = center + Vec2::X * (radius - 120.0);
        p.ship.velocity = Vec2::X * 140.0;
        p.ship.angle = std::f32::consts::FRAC_PI_2;
        p.ship.spin = 45.0;

        let intent = bot.intent(&o);
        assert_eq!(bot.telemetry.goal, MissionGoal::Recover);
        assert!(intent.flight.controls.brake_held);
        assert!(intent.flight.controls.primary_held);
        assert_eq!(intent.flight.controls.horizontal, 1.0);
        assert!(!intent.weapons.laser && !intent.weapons.cannon);

        // When nose points outward (+X, angle = -PI/2) during the tumble, it
        // keeps braking and counter-spinning without firing thrust outward.
        o.local.combat.recovery.flight.pilot.tick += 1;
        o.local.combat.recovery.flight.pilot.ship.angle = -std::f32::consts::FRAC_PI_2;
        let outward_intent = bot.intent(&o);
        assert!(outward_intent.flight.controls.brake_held);
        assert!(!outward_intent.flight.controls.primary_held);
        assert_eq!(outward_intent.flight.controls.horizontal, 1.0);

        // Outside match rules, the pod boundary rescue stays disabled.
        let (mut lab_bot, mut lab_o) = pod_fixture();
        lab_o.match_rules = false;
        lab_o.local.combat.recovery.flight.pilot.ship.position = center + Vec2::X * (radius - 60.0);
        lab_o.local.combat.recovery.flight.pilot.ship.velocity = Vec2::X * 140.0;
        lab_o.local.combat.recovery.flight.pilot.ship.angle = std::f32::consts::FRAC_PI_2;
        lab_o.local.combat.recovery.flight.pilot.ship.spin = 45.0;
        let lab_intent = lab_bot.intent(&lab_o);
        assert!(!lab_bot.pod_survival.edge_rescue);
        assert!(!lab_intent.flight.controls.primary_held);
    }

    #[test]
    fn high_altitude_match_pod_descends_briskly_and_hands_off_to_recovery() {
        let (mut bot, mut o) = pod_fixture();
        let target_pos = o.planets[0].motion.position;
        let target_rad = o.planets[0].radius;
        let target_vel = o.planets[0].motion.velocity;
        // Place opponent directly above the pod so sheltering offsets the entry.
        o.opponent = Some(MissionOpponent {
            owner: PlayerId::PLAYER_2,
            motion: PilotMotion {
                position: target_pos + Vec2::Y * (target_rad + 240.0),
                velocity: Vec2::ZERO,
                angle: 0.0,
                spin: 0.0,
            },
            tank: None,
        });
        let intent = bot.intent(&o);
        assert_eq!(bot.telemetry.goal, MissionGoal::Recover);
        assert_eq!(bot.pod_survival.fast_return, Some(0));
        assert!(bot.recovery.is_some());
        assert!(!intent.flight.controls.brake_held);

        // Once inside handoff altitude and speed, fast_return yields to RecoverShipTask.
        let p = &mut o.local.combat.recovery.flight.pilot;
        p.tick += 1;
        p.ship.position = target_pos + Vec2::Y * (target_rad + 22.0);
        p.ship.velocity = target_vel + Vec2::Y * -4.0;
        p.ship.spin = 0.2;
        let _ = bot.intent(&o);
        assert_eq!(bot.pod_survival.fast_return, None);
        assert_eq!(bot.telemetry.goal, MissionGoal::Recover);

        // Lab worlds without match_rules keep original RecoverShipTask behavior.
        let (mut lab_bot, mut lab_o) = pod_fixture();
        lab_o.match_rules = false;
        let _ = lab_bot.intent(&lab_o);
        assert_eq!(lab_bot.pod_survival.fast_return, None);
    }

    #[test]
    fn airborne_on_foot_pilot_cushions_falls_brakes_near_wall_and_preserves_surface_hops() {
        let (mut bot, mut o) = pod_fixture();
        let planet = o.planets[0].clone();
        let p = &mut o.local.combat.recovery.flight.pilot;
        p.ship_available = false;
        p.location = PilotLocation::OnFoot;
        p.supported_planet = None;
        p.balanced = true;
        p.actor_up = Vec2::Y;
        p.actor_energy = 1.0;
        p.actor = Some(PilotMotion {
            position: planet.motion.position + Vec2::Y * (planet.radius + 35.0),
            velocity: planet.motion.velocity - Vec2::Y * 45.0 + Vec2::X * 12.0,
            angle: 0.0,
            spin: 0.0,
        });
        o.local.combat.recovery.jetpack = Some(
            scenario_spacewars::surface_sortie::jetpack::JetpackNavigationObservation {
                vehicle_continuation: None,
                vehicle_forecast: None,
                terrain_flight: None,
                charge: 1.0,
                reference_velocity: Vec2::ZERO,
                burning: false,
                burn_seconds: 0.0,
                gravity: Vec2::new(0.0, -16.0),
                surveyed: false,
                crossing: None,
                terrain_crossings: Vec::new(),
            },
        );

        let fall_intent = bot.intent(&o);
        assert_eq!(bot.telemetry.goal, MissionGoal::Recover);
        assert!(fall_intent.flight.controls.primary_held);
        assert!(bot.pod_survival.air_rescue_active);

        // Drifting outward near the boundary arms the jetpack and steers inward
        // along `right` rather than issuing neutral controls.
        let (mut edge_bot, mut edge_o) = pod_fixture();
        let center = edge_o.boundary.center;
        let radius = edge_o.boundary.radius;
        let ep = &mut edge_o.local.combat.recovery.flight.pilot;
        ep.ship_available = false;
        ep.location = PilotLocation::OnFoot;
        ep.supported_planet = None;
        ep.balanced = true;
        ep.actor_up = Vec2::Y; // right is +X, outward is +X
        ep.actor = Some(PilotMotion {
            position: center + Vec2::X * (radius - 90.0),
            velocity: Vec2::X * 40.0,
            angle: 0.0,
            spin: 0.0,
        });
        edge_o.local.combat.recovery.jetpack = o.local.combat.recovery.jetpack.clone();
        let edge_intent = edge_bot.intent(&edge_o);
        assert_eq!(edge_bot.telemetry.goal, MissionGoal::Recover);
        assert!(edge_intent.flight.controls.primary_held);
        assert!(edge_intent.flight.controls.horizontal < -0.5);

        // Low-altitude gentle hops on a planet do not hijack GroundNavigationTask.
        let (mut hop_bot, mut hop_o) = pod_fixture();
        let hp = &mut hop_o.local.combat.recovery.flight.pilot;
        hp.ship_available = false;
        hp.location = PilotLocation::OnFoot;
        hp.supported_planet = None;
        hp.balanced = true;
        hp.actor_up = Vec2::Y;
        hp.actor = Some(PilotMotion {
            position: planet.motion.position + Vec2::Y * (planet.radius + 4.0),
            velocity: planet.motion.velocity - Vec2::Y * 3.0,
            angle: 0.0,
            spin: 0.0,
        });
        hop_o.local.combat.recovery.jetpack = o.local.combat.recovery.jetpack.clone();
        let _ = hop_bot.intent(&hop_o);
        assert!(!hop_bot.pod_survival.air_rescue_active);

        // A KnockedDown airborne pilot sends neutral controls without blocking recovery.
        let (mut ko_bot, mut ko_o) = pod_fixture();
        let kp = &mut ko_o.local.combat.recovery.flight.pilot;
        kp.ship_available = false;
        kp.location = PilotLocation::OnFoot;
        kp.supported_planet = None;
        kp.balanced = false;
        kp.actor = Some(PilotMotion {
            position: planet.motion.position + Vec2::Y * (planet.radius + 120.0),
            velocity: Vec2::X * 50.0,
            angle: 0.0,
            spin: 40.0,
        });
        let ko_intent = ko_bot.intent(&ko_o);
        assert_eq!(ko_bot.telemetry.goal, MissionGoal::Recover);
        assert_eq!(ko_intent.flight.controls, SurfaceSortieAction::default());
    }

    #[test]
    fn real_physics_match_escape_pod_returns_briskly_from_high_altitude() {
        let mut state = SurfaceSortieScenario::init_material_combat_flight(
            42,
            &[(
                PlayerId::PLAYER_1,
                MaterialFlightStart {
                    bearing: 0.0,
                    altitude: 145.0,
                    radial_speed: 65.0,
                    lateral_speed: 0.0,
                    heading_offset: 0.0,
                },
            )],
        );
        state.enable_match_rules();
        for _ in 0..10 {
            SurfaceSortieScenario::step(&mut state, &[], DT);
        }
        assert!(state.spawn_recovery_hazard(0, RecoveryHazard::HeavyAsteroid, false));
        let mut ejected = false;
        for _ in 0..120 {
            SurfaceSortieScenario::step(&mut state, &[], DT);
            if state.observation(0).vehicle_form == ShipForm::EscapePod {
                ejected = true;
                break;
            }
        }
        assert!(ejected, "hazard did not eject seat 0 into an escape pod");

        let mut bot = MaterialMissionPilot::new(
            BrainReset {
                actor: PlayerId::PLAYER_1,
                episode_seed: 42,
            },
            CombatBreakSettings::default(),
        );
        let mut used_fast_return = false;
        let mut crossed_40_tick = None;
        let mut handed_off = false;
        let mut landed = false;
        let mut min_alt = f32::INFINITY;
        for tick in 0..2400 {
            let o = state.mission_observation(0, bot.site_request());
            let p = &o.local.combat.recovery.flight.pilot;
            let alt = p.ship.position.distance_to(p.planet.motion.position) - p.planet.radius;
            min_alt = min_alt.min(alt);
            if alt < 40.0 {
                crossed_40_tick.get_or_insert(tick);
            }
            let intent = bot.intent(&o);
            if bot.pod_survival.fast_return.is_some() {
                used_fast_return = true;
            } else if used_fast_return {
                handed_off = true;
            }
            if p.landing.phase == LandingPhase::Landed || p.supported_planet.is_some() {
                landed = true;
                break;
            }
            SurfaceSortieScenario::step(&mut state, &intent.encode(PlayerId::PLAYER_1), DT);
        }
        assert!(
            used_fast_return,
            "high-altitude pod never entered fast return"
        );
        assert!(
            crossed_40_tick.is_some_and(|t| t < 500),
            "pod failed to descend quickly from 65 m/s outward start (crossed_40={crossed_40_tick:?}, min_alt={min_alt:.1})"
        );
        assert!(handed_off, "fast return never handed off to recovery task");
        assert!(landed, "escape pod never completed landing after handoff");
        assert!(
            state.match_observation().unwrap().pilots[0].alive(),
            "pilot died during high-altitude pod return"
        );
        assert!(state.terrain_diagnostics().issues.is_empty());
    }

    #[test]
    fn real_physics_match_escape_pod_stops_before_world_edge() {
        let mut state = SurfaceSortieScenario::init_material_combat_flight(
            42,
            &[(
                PlayerId::PLAYER_1,
                MaterialFlightStart {
                    bearing: 0.0,
                    altitude: 150.0,
                    radial_speed: 140.0,
                    lateral_speed: 0.0,
                    heading_offset: 0.0,
                },
            )],
        );
        state.enable_match_rules();
        for _ in 0..5 {
            SurfaceSortieScenario::step(&mut state, &[], DT);
        }
        assert!(state.spawn_recovery_hazard(0, RecoveryHazard::HeavyAsteroid, false));
        let mut ejected = false;
        for _ in 0..120 {
            SurfaceSortieScenario::step(&mut state, &[], DT);
            if state.observation(0).vehicle_form == ShipForm::EscapePod {
                ejected = true;
                break;
            }
        }
        assert!(ejected, "hazard did not eject seat 0 into an escape pod");

        let mut bot = MaterialMissionPilot::new(
            BrainReset {
                actor: PlayerId::PLAYER_1,
                episode_seed: 42,
            },
            CombatBreakSettings::default(),
        );
        let mut rescued = false;
        let mut min_clearance = f32::INFINITY;
        let mut stopped = false;
        for _ in 0..360 {
            let o = state.mission_observation(0, bot.site_request());
            let p = &o.local.combat.recovery.flight.pilot;
            let outward = (p.ship.position - o.boundary.center).normalized();
            let clearance = o.boundary.radius - p.ship.position.distance_to(o.boundary.center);
            min_clearance = min_clearance.min(clearance);
            stopped |= p.ship.velocity.dot(outward) <= 2.0;
            let intent = bot.intent(&o);
            rescued |= bot.pod_survival.edge_rescue;
            SurfaceSortieScenario::step(&mut state, &intent.encode(PlayerId::PLAYER_1), DT);
        }
        assert!(rescued, "escape pod boundary rescue never engaged");
        assert!(
            min_clearance > 15.0 && stopped,
            "pod failed to stop cleanly before boundary (min_clearance={min_clearance:.1}, stopped={stopped})"
        );
        assert_eq!(state.observation(0).recovery.unwrap().pods_lost, 0);
        assert!(state.match_observation().unwrap().pilots[0].alive());
        assert!(state.terrain_diagnostics().issues.is_empty());
    }

    #[test]
    fn pod_loss_refreshes_blocked_recovery_and_reset_clears_survival_state() {
        let (mut bot, mut o) = pod_fixture();
        // Activate fast return, then verify clone parity.
        let intent = bot.intent(&o);
        let mut copy = bot.clone();
        o.local.combat.recovery.flight.pilot.tick += 1;
        assert_eq!(bot.intent(&o), copy.intent(&o));
        assert!(bot.pod_survival.fast_return.is_some());

        // Drive the pod's recovery task into a real Blocked state (landed pod
        // with every planet defended) before simulating pod loss.
        for planet in &mut o.planets {
            planet.claim.as_mut().unwrap().opposition.ground_units = 1;
        }
        let p = &mut o.local.combat.recovery.flight.pilot;
        p.planet.claim.as_mut().unwrap().opposition.ground_units = 1;
        p.tick += 1;
        p.landing.phase = LandingPhase::Landed;
        p.transfer = scenario_spacewars::surface_sortie::TransferResult::Ready;
        let _ = bot.intent(&o);
        assert_eq!(
            bot.recovery.as_ref().unwrap().telemetry().status,
            TaskStatus::Blocked,
            "precondition: pod recovery must be Blocked before pod loss"
        );

        // Simulate a pod loss in match mode: recovery restarts fresh so the
        // ejected survivor does not inherit an exhausted pod recovery task.
        let p = &mut o.local.combat.recovery.flight.pilot;
        p.tick += 1;
        p.ship_available = false;
        p.location = PilotLocation::OnFoot;
        p.supported_planet = None;
        p.balanced = true;
        p.actor = Some(PilotMotion {
            position: p.ship.position,
            velocity: Vec2::ZERO,
            angle: 0.0,
            spin: 0.0,
        });
        if let Some(rec) = p.recovery.as_mut() {
            rec.pods_lost = 1;
        }
        let _ = bot.intent(&o);
        assert_eq!(bot.pod_survival.seen_pods_lost, 1);
        assert_eq!(bot.pod_survival.fast_return, None);
        assert!(bot.recovery.is_some());
        assert_ne!(
            bot.recovery.as_ref().unwrap().telemetry().status,
            TaskStatus::Blocked
        );

        let context = bot.context;
        bot.reset(context);
        assert!(!bot.pod_survival.edge_rescue);
        assert_eq!(bot.pod_survival.fast_return, None);
        assert!(!bot.pod_survival.air_rescue_active);
        assert_eq!(bot.pod_survival.seen_pods_lost, 0);
        let _ = intent;
    }

    #[test]
    fn tilted_airborne_pilot_waits_to_arm_jetpack_and_stops_before_boundary() {
        use engine_rapier::spaceling::{SpacelingAssembly, SpacelingControl, SpacelingSpec};
        use engine_rapier::world::{PhysicsId, PhysicsWorld, PhysicsWorldConfig};

        let (mut bot, mut o) = pod_fixture();
        let center = o.boundary.center;
        let radius = o.boundary.radius;
        let start_pos = center + Vec2::X * (radius - 90.0);
        let gravity = Vec2::new(0.0, -16.0);
        let dt_secs = 1.0 / 60.0;

        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            ..Default::default()
        });
        let mut motor = SpacelingAssembly::insert(
            &mut world,
            PhysicsId::new(1),
            start_pos,
            std::f32::consts::FRAC_PI_3,
            SpacelingSpec::default(),
        )
        .expect("spaceling motor");
        assert!(motor.equip_jetpack(1.0));
        world.set_velocity(motor.body(), Vec2::X * 40.0, 0.0, true);

        let mut waited_while_tilted = false;
        let mut min_clearance = f32::INFINITY;
        let mut stopped = false;
        for step in 0..240 {
            let motion = world.motion(motor.body()).unwrap();
            let jp = motor.jetpack().unwrap();
            let clearance = radius - (motion.position - center).length();
            min_clearance = min_clearance.min(clearance);
            let outward = (motion.position - center).normalized();
            if motion.linear_velocity.dot(outward) <= 0.0 {
                stopped = true;
            }

            let p = &mut o.local.combat.recovery.flight.pilot;
            p.tick = 100 + step;
            p.ship_available = false;
            p.location = PilotLocation::OnFoot;
            p.supported_planet = None;
            p.balanced = true;
            p.actor_up = -gravity.normalized();
            p.actor_energy = motor.energy();
            p.actor = Some(PilotMotion {
                position: motion.position,
                velocity: motion.linear_velocity,
                angle: motion.angle,
                spin: motion.angular_velocity,
            });
            o.local.combat.recovery.jetpack = Some(
                scenario_spacewars::surface_sortie::jetpack::JetpackNavigationObservation {
                    vehicle_continuation: None,
                    vehicle_forecast: None,
                    terrain_flight: None,
                    charge: jp.charge,
                    reference_velocity: jp.reference_velocity,
                    burning: jp.active,
                    burn_seconds: jp.burn_seconds,
                    gravity,
                    surveyed: false,
                    crossing: None,
                    terrain_crossings: Vec::new(),
                },
            );

            let intent = bot.intent(&o);
            let controls = intent.flight.controls;
            if step == 0 {
                assert!(
                    !controls.primary_held && !bot.pod_survival.air_pack_armed,
                    "controller must not prematurely arm while tilted 60 deg"
                );
                waited_while_tilted = true;
            }
            world.clear_forces();
            world.apply_acceleration(motor.body(), gravity, true);
            motor.apply_control(
                &mut world,
                SpacelingControl {
                    walk: controls.horizontal,
                    jump_held: controls.primary_held,
                },
                gravity,
                dt_secs,
            );
            world.step(dt_secs);
            if stopped {
                break;
            }
        }
        assert!(waited_while_tilted);
        assert!(
            bot.pod_survival.air_pack_armed,
            "tilted airborne pilot never armed the jetpack after righting"
        );
        assert!(
            stopped && min_clearance > 40.0,
            "tilted airborne pilot failed to arrest outward drift (stopped={stopped}, min_clearance={min_clearance:.1})"
        );
    }

    #[test]
    fn airborne_solar_prediction_distinguishes_inbound_tangential_and_receding_trajectories() {
        let make_obs = |velocity: Vec2| {
            let (mut bot, mut o) = pod_fixture();
            let sun_pos = o.boundary.center;
            let sun_rad = 60.0;
            o.sun = Some(
                scenario_spacewars::surface_sortie::mission::MissionObstacle {
                    position: sun_pos,
                    radius: sun_rad,
                },
            );
            // Keep planets away from the test point so solar prediction is isolated.
            o.planets.clear();
            // Seed a retained recovery task to verify survival labels take precedence.
            bot.recovery = Some(RecoverShipTask::new(bot.context));
            let p = &mut o.local.combat.recovery.flight.pilot;
            p.ship_available = false;
            p.location = PilotLocation::OnFoot;
            p.supported_planet = None;
            p.balanced = true;
            p.actor_up = Vec2::Y;
            p.actor_energy = 1.0;
            // 100 m outside solar radius: beyond the 75 m proximity threshold.
            p.actor = Some(PilotMotion {
                position: sun_pos + Vec2::Y * (sun_rad + 100.0),
                velocity,
                angle: 0.0,
                spin: 0.0,
            });
            o.local.combat.recovery.jetpack = Some(
                scenario_spacewars::surface_sortie::jetpack::JetpackNavigationObservation {
                    vehicle_continuation: None,
                    vehicle_forecast: None,
                    terrain_flight: None,
                    charge: 1.0,
                    reference_velocity: Vec2::ZERO,
                    burning: false,
                    burn_seconds: 0.0,
                    gravity: Vec2::new(0.0, -16.0),
                    surveyed: false,
                    crossing: None,
                    terrain_crossings: Vec::new(),
                },
            );
            (bot, o)
        };

        // Inbound at 60 m/s from 100 m out triggers immediate solar escape and
        // surfaces the survival reason in `label()` over the retained recovery task.
        let (mut inbound_bot, inbound_o) = make_obs(Vec2::new(0.0, -60.0));
        let inbound_intent = inbound_bot.intent(&inbound_o);
        assert_eq!(inbound_bot.telemetry.reason, Some("escaping sun on foot"));
        assert!(inbound_intent.flight.controls.primary_held);
        assert!(
            inbound_bot.label().contains("escaping sun on foot"),
            "diagnostic label must prioritize active survival reason, got {:?}",
            inbound_bot.label()
        );

        // Tangential and receding trajectories outside the 75 m proximity ring
        // do not trigger solar escape.
        let (mut tangent_bot, tangent_o) = make_obs(Vec2::new(60.0, 0.0));
        let _ = tangent_bot.intent(&tangent_o);
        assert_ne!(tangent_bot.telemetry.reason, Some("escaping sun on foot"));

        let (mut receding_bot, receding_o) = make_obs(Vec2::new(0.0, 60.0));
        let _ = receding_bot.intent(&receding_o);
        assert_ne!(receding_bot.telemetry.reason, Some("escaping sun on foot"));
    }

    #[test]
    fn pod_directly_above_surveyed_landing_site_descends_without_sideways_detour() {
        let (mut bot, mut o) = pod_fixture();
        let target = o.planets[0].clone();
        let surface_pos = target.motion.position + Vec2::Y * target.radius;
        o.local.combat.recovery.sites.push(
            scenario_spacewars::surface_sortie::pilot::PilotLandingSite {
                hatch_has_settling_margin: true,
                id: LandingSiteId {
                    planet: target.index,
                    bearing: 0,
                },
                revision: 1,
                local_position: Vec2::Y * target.radius,
                position: surface_pos,
                normal: Vec2::Y,
                velocity: target.motion.velocity,
                vehicle_position: surface_pos + Vec2::Y * 0.35,
                hatch_position: surface_pos + Vec2::Y * 0.35,
                boarding_hatches: [Some(surface_pos + Vec2::Y * 0.35), None],
            },
        );
        let p = &mut o.local.combat.recovery.flight.pilot;
        p.planet = target.clone();
        p.ship.position = target.motion.position + Vec2::Y * (target.radius + 80.0);
        p.ship.velocity = target.motion.velocity;
        // Point nose straight down toward the planet so a direct descent burns
        // straight down with zero sideways turn.
        p.ship.angle = std::f32::consts::PI;
        p.ship.spin = 0.0;

        let intent = bot.intent(&o);
        assert_eq!(bot.pod_survival.fast_return, Some(target.index));
        assert!(
            intent.flight.controls.horizontal.abs() < 0.05,
            "directly aligned surveyed site must not trigger a sideways detour, got turn={}",
            intent.flight.controls.horizontal
        );
        assert!(
            intent.flight.controls.primary_held,
            "aligned pod directly above surveyed site should thrust straight down"
        );
    }
}
