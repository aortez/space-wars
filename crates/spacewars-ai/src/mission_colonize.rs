//! Orbital forward-outpost colonization controller for Spacewars Planetary Start
//! (`MissionGoal::Colonize`).
//!
//! When a post-launch Planetary Start orbital bot owns a non-homeworld planet
//! with an exposed dry golden `ORE` seam (and carries its onboard Forward
//! Foundry Kit), or owns a planet whose existing friendly `ForwardOutpost` is
//! unfortified or cratered (`needs_service`), the pilot flies to the scouted
//! dry bedrock spot beside the seam/hearth, descends gently onto its landing
//! gear, settles (`TransferResult::Ready`), and pulses `interact_held` to
//! disembark on foot.
//!
//! While the pilot works on foot (`ForwardOutpostBuilder::for_colonization`
//! deploys & bolts the forward `FieldFoundry`, mines `75 kg` golden `ORE`,
//! smelts & bolts a `130 m` `DefenseTurret`, and walks back to re-board),
//! `MissionGoal::Colonize` prevents `RecoverShipTask` from hijacking the
//! parked starship. Once the pilot re-boards, `Colonize` concludes cleanly
//! and the bot lifts back into orbit to resume the match.
//!
//! Returns `None` immediately when `o.outpost_opportunities.is_empty()` and no
//! colonization sortie is active so standard `Start: Ships` matches and
//! existing AI determinism baselines remain bit-exact.

use super::*;
use scenario_spacewars::surface_sortie::{
    LandingPhase, PlanetaryDoctrine, TransferResult, combat::SurfaceWeaponAction,
    mission::MissionOutpostOpportunity,
};

/// Minimum starship hull HP required to embark on a fresh forward outpost
/// colonization sortie (below this, the pilot repairs or fights instead).
pub(crate) const COLONIZE_MIN_HULL: f32 = 58.0;
/// Hostile starship standoff radius around a colonization site: do not commit
/// to landing and stepping out on foot while an enemy ship looms overhead.
const COLONIZE_HOSTILE_STANDOFF: f32 = 200.0;
/// Close-in hostile ship radius that aborts an in-flight colonization approach
/// before touchdown so the pilot can defend itself cleanly.
const COLONIZE_ABORT_HOSTILE_RANGE: f32 = 150.0;
/// Maximum landed distance from the scouted dry bedrock spot at which the
/// pilot will disembark (`10 m` keeps the ship centered on the verified dry
/// bedrock shelf clear of neighboring lakes and bases).
const COLONIZE_DISEMBARK_RANGE: f32 = 10.0;
/// Hover staging height directly above the scouted dry bedrock landing spot.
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
/// Maximum flight + landing budget before disembarking (`85 s`).
const COLONIZE_FLIGHT_TICKS: u64 = 85 * 60;
/// Maximum time spent landed waiting for `TransferResult::Ready` (`4 s`).
const COLONIZE_SETTLE_TIMEOUT_TICKS: u64 = 4 * 60;
/// Retry cooldown after an aborted or interrupted colonization sortie (`45 s`).
const COLONIZE_RETRY_TICKS: u64 = 45 * 60;

/// Active forward-outpost colonization sortie telemetry for Planetary Start
/// orbital bots.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ColonizeSortie {
    pub planet: usize,
    pub started_tick: u64,
    pub tick: u64,
    pub landed_tick: Option<u64>,
    pub exit_requested_tick: Option<u64>,
    pub disembarked_tick: Option<u64>,
    pub servicing_existing: bool,
}

fn hostile_near_spot(o: &MissionObservationV1, spot: Vec2, range: f32) -> bool {
    if o.opponent
        .is_some_and(|opp| opp.motion.position.distance_to(spot) < range)
    {
        return true;
    }
    o.opponents
        .iter()
        .any(|opp| opp.motion.position.distance_to(spot) < range)
}

fn colonize_priority(opp: &MissionOutpostOpportunity) -> u8 {
    if opp.needs_service {
        // Tier 0: repair cratered hearth or restore missing anti-air flak first.
        0
    } else if !opp.needs_upgrade && opp.kit_loaded {
        // Tier 1: expand onto a fresh claimed planet with onboard kit.
        1
    } else {
        // Tier 2: harden an existing outpost with FoundryCanopy or smelt
        // +25/+50 MineralIngot batches for a mineral-short operational Base.
        2
    }
}

#[cfg(test)]
fn colonize_candidate(o: &MissionObservationV1) -> Option<&MissionOutpostOpportunity> {
    colonize_candidate_for(o, PlanetaryDoctrine::Balanced, false)
}

fn colonize_candidate_for(
    o: &MissionObservationV1,
    doctrine: PlanetaryDoctrine,
    raid_on_cooldown: bool,
) -> Option<&MissionOutpostOpportunity> {
    // Press orbital superiority against a vulnerable pre-launch rival
    // (clearing defending tanks via `Assault` and striking their launch
    // complex via `Raid`) before stepping out of the cockpit to build a
    // forward outpost. `Fortifier` only defers for unguarded pre-launch pads
    // (not flak-guarded ones), and `Balanced` proceeds to colonize when its
    // raid against a flak-guarded rival is on cooldown.
    if o.launch_sites.iter().any(|site| {
        if !site.hostile || !site.pre_launch {
            return false;
        }
        let guarded = site.turret.is_some_and(|t| t.armed);
        let active = site.foundry_anchored || guarded || site.canopy.is_some();
        if !active {
            return false;
        }
        match doctrine {
            PlanetaryDoctrine::Rusher => !raid_on_cooldown,
            PlanetaryDoctrine::Balanced => !raid_on_cooldown,
            PlanetaryDoctrine::Fortifier => !guarded && !raid_on_cooldown,
        }
    }) {
        return None;
    }
    let p = &o.local.combat.recovery.flight.pilot;
    let ship_pos = p.ship.position;
    o.outpost_opportunities
        .iter()
        .filter(|opp| {
            (opp.kit_loaded || opp.needs_service || opp.needs_upgrade)
                && !hostile_near_spot(o, opp.landing_spot, COLONIZE_HOSTILE_STANDOFF)
                && o.planets.iter().any(|planet| {
                    planet.index == opp.planet
                        && planet
                            .claim
                            .as_ref()
                            .is_some_and(|c| c.owner == Some(p.owner))
                        && !defended(planet)
                })
        })
        .min_by(|a, b| {
            colonize_priority(a)
                .cmp(&colonize_priority(b))
                .then_with(|| {
                    a.landing_spot
                        .distance_to(ship_pos)
                        .total_cmp(&b.landing_spot.distance_to(ship_pos))
                })
        })
}

impl MaterialMissionPilot {
    /// Flies a healthy post-launch Planetary Start starship to a claimed
    /// non-homeworld planet with dry golden `ORE` (or an existing damaged /
    /// unfortified friendly `ForwardOutpost`), lands gently on dry bedrock,
    /// disembarks for `ForwardOutpostBuilder`, and resumes orbital operations
    /// once the pilot re-boards.
    pub(super) fn colonize_intent(
        &mut self,
        o: &MissionObservationV1,
        start: bool,
    ) -> Option<CombatIntent> {
        if o.outpost_opportunities.is_empty() && self.telemetry.colonize.is_none() {
            return None;
        }
        let c = &o.local.combat;
        let p = &c.recovery.flight.pilot;
        if !o.match_rules || !p.ship_available || p.ship_form != ShipForm::Ship {
            self.end_colonize(p.tick, "ship unavailable", false);
            return None;
        }

        let mut sortie = match self.telemetry.colonize {
            Some(sortie) => sortie,
            None => {
                if !start
                    || p.tick < self.next_colonize_tick
                    || !matches!(p.location, PilotLocation::Aboard(_))
                    || !p.ship_health.is_finite()
                    || p.ship_health < COLONIZE_MIN_HULL
                {
                    return None;
                }
                let opp = colonize_candidate_for(
                    o,
                    self.planetary_doctrine,
                    p.tick < self.next_raid_tick || !self.has_ready_pre_launch_raid(o),
                )?;
                let sortie = ColonizeSortie {
                    planet: opp.planet,
                    started_tick: p.tick,
                    tick: p.tick,
                    landed_tick: None,
                    exit_requested_tick: None,
                    disembarked_tick: None,
                    servicing_existing: opp.needs_service || opp.needs_upgrade,
                };
                self.telemetry.colonize = Some(sortie);
                self.planet_event(p.tick, Some(opp.planet), "colonize_started", None);
                sortie
            }
        };

        // On foot: surface construction/fortification/reboarding is driven by
        // `ForwardOutpostBuilder::for_colonization`; keep Colonize active so
        // `RecoverShipTask` does not hijack the parked ship.
        if !matches!(p.location, PilotLocation::Aboard(_)) {
            sortie.tick = p.tick;
            sortie.disembarked_tick.get_or_insert(p.tick);
            self.telemetry.colonize = Some(sortie);
            if self.capture.is_none() {
                self.telemetry.target = None;
            }
            self.goal(MissionGoal::Colonize, p.tick);
            self.telemetry.reason = Some("building forward field foundry on foot");
            return Some(CombatIntent::default());
        }

        // Back aboard after disembarking (either `disembarked_tick` observed
        // directly, or `engine-client` handed off to `ForwardOutpostBuilder`
        // while `MissionPilot` was paused and the pilot has now re-boarded).
        let opp = o
            .outpost_opportunities
            .iter()
            .find(|opp| opp.planet == sortie.planet)
            .copied();

        let returned_from_surface = sortie.disembarked_tick.is_some()
            || sortie
                .exit_requested_tick
                .is_some_and(|t| p.tick.saturating_sub(t) > 90);
        if returned_from_surface {
            if opp.is_none() {
                self.planet_event(p.tick, Some(sortie.planet), "colonize_completed", None);
                self.end_colonize(p.tick, "forward outpost fortified", false);
            } else {
                self.end_colonize(p.tick, "surface colonization attempt ended", true);
            }
            return None;
        }

        let Some(opp) = opp else {
            self.end_colonize(p.tick, "outpost opportunity resolved", false);
            return None;
        };
        let Some(planet) = o.planets.iter().find(|pl| pl.index == sortie.planet) else {
            self.end_colonize(p.tick, "colonization planet gone", false);
            return None;
        };
        if planet
            .claim
            .as_ref()
            .is_none_or(|c| c.owner != Some(p.owner))
            || defended(planet)
        {
            self.end_colonize(p.tick, "colonization planet contested", true);
            return None;
        }
        if !p.ship_health.is_finite() || p.ship_health < super::repair::REPAIR_ENTER_HULL {
            self.end_colonize(p.tick, "hull damaged during colonization", true);
            return None;
        }
        if hostile_near_spot(o, opp.landing_spot, COLONIZE_ABORT_HOSTILE_RANGE) {
            self.end_colonize(p.tick, "hostile ship threatening outpost site", true);
            return None;
        }
        if p.tick.saturating_sub(sortie.started_tick) >= COLONIZE_FLIGHT_TICKS {
            self.end_colonize(p.tick, "colonization flight budget elapsed", true);
            return None;
        }

        sortie.tick = p.tick;
        if self.capture.is_none() {
            self.telemetry.target = None;
        }
        self.goal(MissionGoal::Colonize, p.tick);

        let ship = p.ship.position;
        let dist_spot = ship.distance_to(opp.landing_spot);
        // Once the landing gear is already in contact (`Settling`) near the
        // target spot, cut thrust and steering so the hull settles cleanly into
        // `LandingPhase::Landed` instead of rocking on its legs.
        if p.landing.phase == LandingPhase::Settling
            && p.landing.planet == Some(sortie.planet)
            && dist_spot <= COLONIZE_DISEMBARK_RANGE
        {
            self.telemetry.colonize = Some(sortie);
            self.telemetry.reason = Some("settling landing gear at forward outpost site");
            return Some(CombatIntent::default());
        }
        let landed_on_target = p.landing.phase == LandingPhase::Landed
            && p.landing.planet == Some(sortie.planet)
            && dist_spot <= COLONIZE_DISEMBARK_RANGE;
        if landed_on_target {
            let landed_at = *sortie.landed_tick.get_or_insert(p.tick);
            let since_landed = p.tick.saturating_sub(landed_at);
            if p.transfer == TransferResult::Ready && since_landed >= 6 {
                let pulse = (since_landed - 6) % 16 < 4;
                if pulse {
                    sortie.exit_requested_tick.get_or_insert(p.tick);
                }
                self.telemetry.colonize = Some(sortie);
                self.telemetry.reason = Some("disembarking to build forward field foundry");
                return Some(CombatIntent {
                    tank: None,
                    flight: FlightIntent {
                        controls: SurfaceSortieAction {
                            interact_held: pulse,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    weapons: SurfaceWeaponAction::default(),
                });
            }
            if since_landed >= COLONIZE_SETTLE_TIMEOUT_TICKS {
                self.end_colonize(p.tick, "landing spot did not settle for exit", true);
                return None;
            }
            self.telemetry.colonize = Some(sortie);
            self.telemetry.reason = Some("settling at forward outpost site");
            return Some(CombatIntent::default());
        }

        sortie.landed_tick = None;
        self.telemetry.colonize = Some(sortie);
        Some(self.colonize_flight(o, planet, opp))
    }

    pub(super) fn end_colonize(&mut self, tick: u64, reason: &'static str, retry_later: bool) {
        if let Some(sortie) = self.telemetry.colonize.take() {
            self.planet_event(tick, Some(sortie.planet), "colonize_ended", Some(reason));
            if retry_later {
                self.next_colonize_tick = tick + COLONIZE_RETRY_TICKS;
            }
        }
    }

    pub(super) fn end_passed_over_colonize(&mut self, o: &MissionObservationV1) {
        let p = &o.local.combat.recovery.flight.pilot;
        let Some(sortie) = self.telemetry.colonize else {
            return;
        };
        if sortie.tick == p.tick || !p.controls_armed {
            return;
        }
        let (reason, retry_later) = match self.telemetry.goal {
            MissionGoal::AvoidSun => ("escaping solar heat", true),
            MissionGoal::Recover | MissionGoal::Blocked => ("recovery required", false),
            MissionGoal::Repair => ("returning for field repair", true),
            MissionGoal::Hunt | MissionGoal::Watch | MissionGoal::Disengage => {
                ("opponent takes priority", true)
            }
            _ => ("colonization interrupted", true),
        };
        self.end_colonize(p.tick, reason, retry_later);
    }

    fn colonize_flight(
        &mut self,
        o: &MissionObservationV1,
        planet: &PilotPlanetObservation,
        opp: MissionOutpostOpportunity,
    ) -> CombatIntent {
        let c = &o.local.combat;
        let p = &c.recovery.flight.pilot;
        let ship = p.ship.position;
        let center = planet.motion.position;
        let up = if opp.pad_up.length_squared() > 0.01 {
            opp.pad_up.normalized()
        } else {
            (opp.landing_spot - center).normalized()
        };
        let frame = planet.velocity_at(ship);
        let relative = p.ship.velocity - frame;
        let over = p.planet.index == planet.index;

        let pad_spot = opp.landing_spot;
        let radial = ship - center;
        let outward = radial.normalized();
        let tangent = Vec2::new(outward.y, -outward.x);
        let lateral_offset = (ship - pad_spot).dot(tangent);
        let height_above_spot = (ship - pad_spot).dot(outward);

        // Final vertical touchdown phase when aligned above the dry bedrock spot.
        // Hold a gentle hover if still laterally offset (> 4.5 m) and low so the
        // ship centers right over the verified dry bedrock shelf before landing.
        if over && lateral_offset.abs() < 12.0 && height_above_spot < 32.0 {
            let lateral_speed = relative.dot(tangent);
            let descent_speed = -relative.dot(outward);
            let target_descent = if lateral_offset.abs() > 4.5 && height_above_spot < 14.0 {
                -0.6
            } else if height_above_spot > 10.0 {
                3.0
            } else {
                1.35
            };
            let lateral_corr = (-lateral_offset * 0.28 - lateral_speed * 0.65).clamp(-0.35, 0.35);
            let desired_axis = (outward + tangent * lateral_corr).normalized();
            let err = shortest_heading_error(desired_axis.rotate_radians(-p.ship.angle));
            let thrust = err.abs() < 0.35
                && (descent_speed > target_descent
                    || (height_above_spot > 6.0 && lateral_speed.abs() > 3.5));
            self.telemetry.reason = Some("landing at forward outpost site");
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

        // Otherwise route cleanly to the staging hover post above `pad_spot`.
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
            self.telemetry.reason = Some("climbing clear for forward colonization");
            let desired = p.planet.motion.velocity + lift * 18.0;
            if near {
                return self.steer(o, desired, plunging);
            }
            return self.guide(o, desired);
        }

        let (reason, mut desired) = if over && near && bearing <= 0.42 {
            let delta = hover_post - ship;
            (
                "descending toward forward outpost site",
                planet.velocity_at(hover_post)
                    + delta.normalized() * (delta.length() * 0.65).min(CLOSING_SPEED),
            )
        } else if radial.length() < orbit_r - ARC_SLACK {
            let rise = ((orbit_r - radial.length()) * 0.7).min(RISING_SPEED);
            (
                "climbing to forward colonization orbit",
                frame + outward * rise,
            )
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
                "orbiting to forward outpost site",
                frame + arc_dir * along + outward * rise,
            )
        } else {
            let waypoint = self.route_waypoint(o, hover_post, Some(planet.index));
            let delta = waypoint - ship;
            (
                "flying to forward colonization planet",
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
#[path = "mission_colonize_tests.rs"]
mod tests;
