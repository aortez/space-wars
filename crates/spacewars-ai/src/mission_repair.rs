//! Orbital field-repair retreat controller for Spacewars Planetary Start
//! (`MissionGoal::Repair`).
//!
//! When a Planetary Start starship drops below [`REPAIR_ENTER_HULL`] (`48%`)
//! hull after combat or an orbital raid against anti-air flak, and its side
//! holds a live anchored `FieldFoundry` (homeworld launch pad or deployed
//! forward outpost) on a non-hostile planet, the pilot routes back to that
//! foundry planet, descends gently onto the pad within [`FOUNDRY_REPAIR_RANGE`]
//! (`24 m`), holds settled while the foundry physically restores hull armor up
//! to [`REPAIR_EXIT_HULL`] (`92%`, also restocking its Forward Foundry Kit),
//! and then resumes normal orbital operations.
//!
//! Returns `None` immediately when `o.launch_sites.is_empty()` so standard
//! `Start: Ships` matches and existing AI determinism tests stay bit-exact.

use super::*;
use scenario_spacewars::surface_sortie::{
    FOUNDRY_REPAIR_RANGE, LandingPhase, combat::SurfaceWeaponAction, mission::MissionLaunchSite,
};

/// Enter a field-repair retreat when hull drops below this HP threshold.
pub(crate) const REPAIR_ENTER_HULL: f32 = 48.0;
/// Exit field repair once hull armor has been restored to at least this HP.
pub(crate) const REPAIR_EXIT_HULL: f32 = 92.0;
/// Hover staging height directly above the friendly anchored `FieldFoundry`.
const APPROACH_HEIGHT: f32 = 22.0;
const ORBIT_HEIGHT: f32 = 65.0;
const ARC_SLACK: f32 = 14.0;
const ARC_REACH: f32 = 120.0;
const TRAVEL_SPEED: f32 = 58.0;
const ARC_SPEED: f32 = 46.0;
const RISING_SPEED: f32 = 22.0;
const CLOSING_SPEED: f32 = 24.0;
const GLIDE_DECELERATION: f32 = 12.0;
const GLIDE_GAIN: f32 = 0.7;
const SUN_MARGIN: f32 = 60.0;
/// Maximum time budget for a single repair retreat (`75 s`).
const REPAIR_TICKS: u64 = 75 * 60;
/// Cooldown before retrying a repair sortie after an interruption (`35 s`).
const REPAIR_RETRY_TICKS: u64 = 35 * 60;
/// Longer cooldown after a full 75 s repair attempt fails to dock so a damaged
/// ship can complete a 45–60 s planet-capture sortie instead of looping on its
/// pad forever.
const REPAIR_BUDGET_RETRY_TICKS: u64 = 90 * 60;

/// Active field-repair retreat telemetry for Planetary Start orbital bots.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct FieldRepairSortie {
    pub planet: usize,
    pub started_tick: u64,
    pub tick: u64,
    pub landed_tick: Option<u64>,
    pub entry_hull: f32,
}

fn repair_site_candidate(o: &MissionObservationV1) -> Option<&MissionLaunchSite> {
    let p = &o.local.combat.recovery.flight.pilot;
    let ship_pos = p.ship.position;
    o.launch_sites
        .iter()
        .filter(|site| {
            !site.hostile
                && site.foundry_anchored
                && o.planets.iter().any(|planet| {
                    planet.index == site.planet
                        && planet
                            .claim
                            .as_ref()
                            .is_none_or(|c| c.owner.is_none() || c.owner == Some(p.owner))
                })
        })
        .min_by(|a, b| {
            // Prefer sites protected by a live armed friendly DefenseTurret,
            // breaking ties by shortest distance from the damaged ship.
            let a_armed = a.turret.is_some_and(|t| t.armed);
            let b_armed = b.turret.is_some_and(|t| t.armed);
            b_armed.cmp(&a_armed).then_with(|| {
                a.foundry_position
                    .distance_to(ship_pos)
                    .total_cmp(&b.foundry_position.distance_to(ship_pos))
            })
        })
}

impl MaterialMissionPilot {
    /// Flies a battle-damaged Planetary Start starship back to a friendly
    /// anchored `FieldFoundry`, lands within repair range (`24 m`), holds
    /// steady until hull reaches [`REPAIR_EXIT_HULL`], then hands back to
    /// `MissionGoal::Select`.
    pub(super) fn repair_intent(
        &mut self,
        o: &MissionObservationV1,
        start: bool,
    ) -> Option<CombatIntent> {
        if o.launch_sites.is_empty() {
            return None;
        }
        let c = &o.local.combat;
        let p = &c.recovery.flight.pilot;
        if !o.match_rules
            || !p.ship_available
            || p.ship_form != ShipForm::Ship
            || !matches!(p.location, PilotLocation::Aboard(_))
            || !p.ship_health.is_finite()
        {
            return None;
        }

        let mut sortie = match self.telemetry.repair {
            Some(sortie) => sortie,
            None => {
                if !start
                    || p.tick < self.next_repair_tick
                    || p.ship_health >= REPAIR_ENTER_HULL
                    || p.ship_health <= 0.0
                {
                    return None;
                }
                let site = repair_site_candidate(o)?;
                let sortie = FieldRepairSortie {
                    planet: site.planet,
                    started_tick: p.tick,
                    tick: p.tick,
                    landed_tick: None,
                    entry_hull: p.ship_health,
                };
                self.telemetry.repair = Some(sortie);
                self.planet_event(p.tick, Some(site.planet), "repair_started", None);
                sortie
            }
        };

        if p.ship_health >= REPAIR_EXIT_HULL {
            self.end_repair(p.tick, "hull repaired", false);
            return None;
        }
        if p.tick.saturating_sub(sortie.started_tick) >= REPAIR_TICKS {
            self.end_repair(p.tick, "repair budget elapsed", true);
            return None;
        }
        let Some(site) = o
            .launch_sites
            .iter()
            .find(|s| !s.hostile && s.foundry_anchored && s.planet == sortie.planet)
        else {
            self.end_repair(p.tick, "friendly foundry unavailable", true);
            return None;
        };
        let Some(planet) = o.planets.iter().find(|pl| pl.index == sortie.planet) else {
            self.end_repair(p.tick, "repair planet gone", false);
            return None;
        };
        if planet
            .claim
            .as_ref()
            .is_some_and(|c| c.owner.is_some() && c.owner != Some(p.owner))
        {
            self.end_repair(p.tick, "repair planet lost", true);
            return None;
        }

        sortie.tick = p.tick;
        if self.capture.is_none() {
            self.telemetry.target = None;
        }
        self.goal(MissionGoal::Repair, p.tick);

        let ship = p.ship.position;
        let dist_foundry = ship.distance_to(site.foundry_position);
        if p.landing.phase == LandingPhase::Settling
            && p.landing.planet == Some(sortie.planet)
            && dist_foundry <= FOUNDRY_REPAIR_RANGE
        {
            self.telemetry.repair = Some(sortie);
            self.telemetry.reason = Some("settling landing gear at field foundry");
            return Some(CombatIntent::default());
        }
        let landed_at_pad = p.landing.phase == LandingPhase::Landed
            && p.landing.planet == Some(sortie.planet)
            && dist_foundry <= FOUNDRY_REPAIR_RANGE;
        if landed_at_pad {
            if sortie.landed_tick.is_none() {
                sortie.landed_tick = Some(p.tick);
                self.planet_event(p.tick, Some(sortie.planet), "repair_landed", None);
            }
            self.telemetry.repair = Some(sortie);
            self.telemetry.reason = Some("repairing hull at field foundry");
            return Some(CombatIntent::default());
        }

        self.telemetry.repair = Some(sortie);
        Some(self.repair_flight(o, planet, site))
    }

    pub(super) fn end_repair(&mut self, tick: u64, reason: &'static str, retry_later: bool) {
        if let Some(sortie) = self.telemetry.repair.take() {
            self.planet_event(tick, Some(sortie.planet), "repair_ended", Some(reason));
            if retry_later {
                let cd = if reason == "repair budget elapsed" {
                    REPAIR_BUDGET_RETRY_TICKS
                } else {
                    REPAIR_RETRY_TICKS
                };
                self.next_repair_tick = self.next_repair_tick.max(tick + cd);
            }
        }
    }

    pub(super) fn end_passed_over_repair(&mut self, o: &MissionObservationV1) {
        let p = &o.local.combat.recovery.flight.pilot;
        let Some(sortie) = self.telemetry.repair else {
            return;
        };
        if sortie.tick == p.tick {
            return;
        }
        let (reason, retry_later) = match self.telemetry.goal {
            MissionGoal::AvoidSun => ("escaping solar heat", true),
            MissionGoal::Hunt | MissionGoal::Watch | MissionGoal::Disengage => {
                ("opponent takes priority", true)
            }
            MissionGoal::Recover | MissionGoal::Blocked => ("recovery required", false),
            _ => ("repair interrupted", false),
        };
        self.end_repair(p.tick, reason, retry_later);
    }

    fn repair_flight(
        &mut self,
        o: &MissionObservationV1,
        planet: &PilotPlanetObservation,
        site: &MissionLaunchSite,
    ) -> CombatIntent {
        let c = &o.local.combat;
        let p = &c.recovery.flight.pilot;
        let ship = p.ship.position;
        let center = planet.motion.position;
        let up = if site.pad_up.length_squared() > 0.01 {
            site.pad_up.normalized()
        } else {
            (site.foundry_position - center).normalized()
        };
        let frame = planet.velocity_at(ship);
        let relative = p.ship.velocity - frame;
        let over = p.planet.index == planet.index;

        // Pick a clear dry landing shelf within `FOUNDRY_REPAIR_RANGE` (`24 m`)
        // of the friendly `FieldFoundry`: prefer a surveyed landing site on this
        // planet when available, otherwise stage `14 m` right of a homeworld
        // foundry (clearing the gantry truss, sills, and blast trench) or `4.5 m`
        // beside a compact forward outpost hearth.
        let right = Vec2::new(up.y, -up.x);
        let fallback_offset = if site.forward_outpost { 4.5 } else { 14.0 };
        let surveyed_spot = if over {
            p.sites
                .iter()
                .filter(|s| {
                    s.id.planet == planet.index
                        && s.vehicle_position.distance_to(site.foundry_position)
                            <= FOUNDRY_REPAIR_RANGE - 2.5
                })
                .min_by(|a, b| {
                    a.vehicle_position
                        .distance_to(site.foundry_position)
                        .total_cmp(&b.vehicle_position.distance_to(site.foundry_position))
                })
                .map(|s| s.vehicle_position)
        } else {
            None
        };
        let pad_spot = surveyed_spot.unwrap_or(site.foundry_position + right * fallback_offset);
        let radial = ship - center;
        let outward = radial.normalized();
        let tangent = Vec2::new(outward.y, -outward.x);
        let lateral_offset = (ship - pad_spot).dot(tangent);
        let height_above_foundry = (ship - pad_spot).dot(outward);

        // Final vertical touchdown phase when aligned above the friendly foundry pad.
        if over && lateral_offset.abs() < 12.0 && height_above_foundry < 32.0 {
            let lateral_speed = relative.dot(tangent);
            let descent_speed = -relative.dot(outward);
            let target_descent = if height_above_foundry > 10.0 {
                3.2
            } else {
                1.4
            };
            let lateral_corr = (-lateral_offset * 0.25 - lateral_speed * 0.65).clamp(-0.32, 0.32);
            let desired_axis = (outward + tangent * lateral_corr).normalized();
            let err = shortest_heading_error(desired_axis.rotate_radians(-p.ship.angle));
            let thrust = err.abs() < 0.35
                && (descent_speed > target_descent
                    || (height_above_foundry > 6.0 && lateral_speed.abs() > 3.5));
            self.telemetry.reason = Some("landing at friendly field foundry");
            return CombatIntent {
                tank: None,
                flight: FlightIntent {
                    controls: SurfaceSortieAction {
                        horizontal: crate::combat_pilot::turn(c, desired_axis),
                        primary_held: thrust,
                        brake_held: descent_speed > target_descent + 1.5
                            || lateral_speed.abs() > 2.5,
                        interact_held: false,
                        claim_held: false,
                    },
                    ..Default::default()
                },
                weapons: SurfaceWeaponAction::default(),
            };
        }

        // Otherwise route cleanly to the staging hover point above the foundry.
        let hover_post = pad_spot + up * APPROACH_HEIGHT;
        let orbit_r = (pad_spot - center).length() + ORBIT_HEIGHT;
        let bearing = signed_angle(up, outward).abs();
        let near = radial.length() < orbit_r + ARC_REACH;

        let altitude = ship.distance_to(p.planet.motion.position) - p.planet.radius;
        let lift = (ship - p.planet.motion.position).normalized();
        let falling = (-(p.ship.velocity - p.planet.motion.velocity).dot(lift)).max(0.0);
        let low = altitude < 65.0 + falling * falling / 50.0;
        let limits = c.recovery.flight.flight.limits;
        let turn_err = shortest_heading_error(lift.rotate_radians(-p.ship.angle)).abs();
        let turning = turn_err / limits.turn_speed.max(0.1)
            + limits.turn_speed / limits.turn_acceleration.max(0.1);
        let plunging = falling > 2.0 && altitude < falling * turning + falling * falling / 50.0;

        if low && !over {
            self.telemetry.reason = Some("climbing clear for repair return");
            let desired = p.planet.motion.velocity + lift * 18.0;
            if near {
                return self.steer(o, desired, plunging);
            }
            return self.guide(o, desired);
        }

        let (reason, mut desired) = if over && near && bearing <= 0.42 {
            let delta = hover_post - ship;
            (
                "descending toward friendly field foundry",
                planet.velocity_at(hover_post)
                    + delta.normalized() * (delta.length() * 0.65).min(CLOSING_SPEED),
            )
        } else if radial.length() < orbit_r - ARC_SLACK {
            let rise = ((orbit_r - radial.length()) * 0.7).min(RISING_SPEED);
            ("climbing to repair approach orbit", frame + outward * rise)
        } else if near {
            let short = signed_angle(outward, (hover_post - center).normalized());
            let long = short - core::f32::consts::TAU.copysign(short);
            let hot = |angle: f32| {
                o.sun.is_some_and(|sun| {
                    let steps = libm::ceilf(angle.abs() / 0.1).max(1.0);
                    (0..=steps as u32).any(|step| {
                        let point =
                            center + outward.rotate_radians(angle * step as f32 / steps) * orbit_r;
                        point.distance_to(sun.position) < sun.radius + SUN_MARGIN
                    })
                })
            };
            let to_go = if hot(short) && !hot(long) {
                long
            } else {
                short
            };
            let arc_dir = Vec2::new(-outward.y, outward.x) * to_go.signum();
            let along = (to_go.abs() * radial.length() * 0.7).min(ARC_SPEED);
            let rise = ((orbit_r - radial.length()) * 0.7).clamp(-ARC_SPEED, RISING_SPEED);
            (
                "orbiting to friendly field foundry",
                frame + arc_dir * along + outward * rise,
            )
        } else {
            let waypoint = self.route_waypoint(o, hover_post, Some(planet.index));
            let delta = waypoint - ship;
            (
                "returning to friendly foundry planet",
                self.detour_velocity(o, planet.velocity_at(hover_post))
                    + delta.normalized() * (delta.length() * 0.7).min(TRAVEL_SPEED),
            )
        };
        self.telemetry.reason = Some(reason);

        let target_r = if over && bearing <= 0.42 {
            (hover_post - center).length()
        } else {
            orbit_r
        };
        let above = (radial.length() - target_r + 5.0).max(0.0);
        let limit = libm::sqrtf(2.0 * GLIDE_DECELERATION * above).min(GLIDE_GAIN * above);
        let inward = -(desired - frame).dot(outward);
        if inward > limit {
            desired += outward * (inward - limit);
        }
        let wanted = (desired - frame).length();
        let brake = over
            && (-relative.dot(outward) > limit + 3.0
                || relative.length() > wanted + 4.0
                || wanted < 8.0);
        if near {
            return self.steer(o, desired, brake || plunging);
        }
        self.guide_with_brake(o, desired, brake)
    }
}

fn signed_angle(from: Vec2, to: Vec2) -> f32 {
    libm::atan2f(from.x * to.y - from.y * to.x, from.dot(to))
}

#[cfg(test)]
#[path = "mission_repair_tests.rs"]
mod tests;
