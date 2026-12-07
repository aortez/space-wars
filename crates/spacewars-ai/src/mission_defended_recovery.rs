//! Recovery near planets that opposing surface forces hold: an escape pod
//! flies off a planet where opposing ground units stand, and a recovery they
//! blocked starts over once they leave.
use super::*;
use crate::recovery_task::{OPPOSED_CAPTURE_REASON, POD_HATCH_REASON};
use scenario_spacewars::surface_sortie::pilot::PilotObservationV1;

/// How long a departure may fly before the pilot gives it up.
pub(super) const DEPARTURE_TICKS: u64 = 60 * 60;
/// How long a pilot that gave a departure up waits before it tries again,
/// while a recovery works where the pod is.
pub(super) const DEPARTURE_RETRY_TICKS: u64 = 10 * 60;
/// How high a departing pod keeps over every planet, its destination too,
/// beyond the distance it needs to stop closing on it, as a ship launching
/// for another planet does over the planet nearest it.
const DEPARTURE_CLIMB: f32 = 70.0;
/// A pod leaves a defended planet only within this distance of its surface,
/// as near as a ship's transfer hands over at. Farther off, the planet
/// nearest the pod can change as it flies. A pod whose destination becomes
/// defended on the way turns for the next however far out it is, while the
/// planet nearest it is defended and not the pilot's own.
const DEPARTURE_RANGE: f32 = 105.0;
/// A departing pod arrives once it is within `ARRIVAL_REACH` of the clear
/// point where it comes to its destination, slower than `ARRIVAL_SPEED`
/// against the destination, as a ship's transfer hands over, and nearer the
/// destination's surface by `ARRIVAL_MARGIN` than any other planet's, so
/// that the destination stays the planet the pilot observes while a recovery
/// lands the pod there, though another planet closes on it in a close pass.
/// At a clear point, the pod is nearer the destination by 20, 5 more than it
/// needs.
const ARRIVAL_REACH: f32 = 15.0;
const ARRIVAL_SPEED: f32 = 18.0;
const ARRIVAL_MARGIN: f32 = 15.0;

/// An escape pod's flight from a planet where opposing ground units stand to
/// the nearest planet where none do, first among those with a clear point to
/// come to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct PodDeparture {
    pub(super) destination: usize,
    pub(super) started_tick: u64,
}

fn owned(p: &PilotObservationV1) -> bool {
    p.planet
        .claim
        .as_ref()
        .is_some_and(|claim| claim.owner == Some(p.owner))
}

/// How far `point` is from the surface of `planet`.
fn clearance(point: Vec2, planet: &PilotPlanetObservation) -> f32 {
    point.distance_to(planet.motion.position) - planet.radius
}

fn arrived(o: &MissionObservationV1, planet: &PilotPlanetObservation) -> bool {
    let p = &o.local.combat.recovery.flight.pilot;
    let (entry, clear) = departure_entry(o, planet);
    let altitude = clearance(p.ship.position, planet);
    p.planet.index == planet.index
        && clear
        && p.ship.position.distance_to(entry) < ARRIVAL_REACH
        && (p.ship.velocity - planet.motion.velocity).length() < ARRIVAL_SPEED
        && o.planets.iter().all(|other| {
            other.index == planet.index
                || clearance(p.ship.position, other) > altitude + ARRIVAL_MARGIN
        })
}

/// Where a departing pod comes to its destination, and whether that point is
/// clear of the margins of the other planets, the sun, every tank's reach and
/// the boundary, as a learned transfer leg's entry is: `ENTRY_ALTITUDE` above
/// the destination on the pod's side while that point is clear, else the
/// clear point round the destination nearest the pod, else the pod's side
/// though blocked. A pod held at a clear point is nearer its destination than
/// any other planet, so the destination is the planet the pilot observes, as
/// arrival needs, even with another planet passing close by, and the pilot's
/// sun avoidance doesn't drive the pod off.
pub(super) fn departure_entry(
    o: &MissionObservationV1,
    destination: &PilotPlanetObservation,
) -> (Vec2, bool) {
    let p = &o.local.combat.recovery.flight.pilot;
    let radial = (p.ship.position - destination.motion.position).normalized();
    let facing = destination.motion.position
        + radial * (destination.radius + transfer_approach::ENTRY_ALTITUDE);
    if transfer_approach::clear_entry(o, destination.index, facing) {
        return (facing, true);
    }
    match transfer_approach::nearest_clear_entry(o, destination, p.ship.position, radial) {
        Some((_, entry)) => (entry, true),
        None => (facing, false),
    }
}

/// The velocity that climbs a departing pod away from the planets it is too
/// low over for the speed it closes on them, if it is too low over any. Every
/// planet counts, the destination too: the route leaves the destination out
/// of the bodies it passes round, and the planet the pilot observes can still
/// be the one the pod left as it nears another. The climbs blend, each by how
/// far short the pod is, in the frame of the planets they climb from. Where
/// planets on either side of the pod cancel each other's climbs, as two do in
/// a close pass, the pod leaves the gap between them sideways, on the side it
/// is already on, by as much as the climbs cancel. While it closes on any of
/// those planets, the pod holds its brake, as a recovery stabilizing a pod
/// does, which slows it whichever way it faces.
pub(super) fn departure_climb(o: &MissionObservationV1) -> Option<(Vec2, bool)> {
    let p = &o.local.combat.recovery.flight.pilot;
    let mut closing = false;
    let mut total = 0.0;
    let mut frame = Vec2::ZERO;
    let mut away = Vec2::ZERO;
    // The way up from the planet the pod is most short of, and how short.
    let mut most: Option<(f32, Vec2)> = None;
    for planet in &o.planets {
        let offset = p.ship.position - planet.motion.position;
        let up = offset.normalized();
        let altitude = offset.length() - planet.radius;
        let falling = (-(p.ship.velocity - planet.motion.velocity).dot(up)).max(0.0);
        let short = DEPARTURE_CLIMB + falling * falling / 50.0 - altitude;
        if short <= 0.0 {
            continue;
        }
        closing |= falling > 0.0;
        total += short;
        frame += planet.motion.velocity * short;
        away += up * short;
        if most.is_none_or(|(most, _)| short > most) {
            most = Some((short, up));
        }
    }
    let (_, up) = most?;
    // Across the planets' line, toward the side of it the pod is on.
    let across = Vec2::new(-up.y, up.x);
    let across = across * away.dot(across).signum();
    let escape = away + across * (total - away.length()).max(0.0);
    Some((frame / total + escape.normalized() * 18.0, closing))
}

impl MaterialMissionPilot {
    /// Starts a recovery over once the opposing forces that blocked it have
    /// left the planet the pilot is on, so that the pilot can take the planet
    /// after all: every opposing surface force, for a recovery they kept from
    /// the planet's claim, or the ground units, for a pilot on foot they kept
    /// from its escape pod.
    pub(super) fn restart_unopposed_recovery(&mut self, o: &MissionObservationV1) {
        let p = &o.local.combat.recovery.flight.pilot;
        let Some(task) = self.recovery.as_ref().map(|task| task.telemetry()) else {
            return;
        };
        if task.status != TaskStatus::Blocked {
            return;
        }
        let left = match task.reason {
            Some(OPPOSED_CAPTURE_REASON) => p
                .planet
                .claim
                .as_ref()
                .is_some_and(|claim| claim.opposition.is_empty())
                .then_some("opposing surface forces left"),
            Some(POD_HATCH_REASON) => {
                (!defended(&p.planet)).then_some("opposing ground units left")
            }
            _ => None,
        };
        if let Some(reason) = left {
            self.recovery = None;
            self.event(p.tick, "replan", Some(reason));
        }
    }

    /// Starts, keeps or ends the flight of the pilot's escape pod off a
    /// planet where opposing ground units stand. They hold the planet's
    /// claim, so a recovery can't take it, and they fight a pilot who walks
    /// out there. While the flight lasts, the pilot has no recovery under
    /// way; a new one starts wherever the flight ends.
    pub(super) fn update_pod_departure(&mut self, o: &MissionObservationV1) {
        let p = &o.local.combat.recovery.flight.pilot;
        let aboard = p.ship_available
            && p.ship_form == ShipForm::EscapePod
            && p.location == PilotLocation::Aboard(p.vehicle);
        let mut turning = false;
        if let Some(departure) = self.pod_departure {
            let destination = o
                .planets
                .iter()
                .find(|planet| planet.index == departure.destination);
            let ended = if !aboard {
                Some("pilot no longer aboard its pod")
            } else if destination.is_none_or(defended) {
                Some("destination defended")
            } else if destination.is_some_and(|planet| arrived(o, planet)) {
                Some("arrived")
            } else if p.tick.saturating_sub(departure.started_tick) > DEPARTURE_TICKS {
                self.pod_departure_retry_tick = p.tick + DEPARTURE_RETRY_TICKS;
                Some("departure exceeded its budget")
            } else {
                None
            };
            let Some(reason) = ended else {
                return;
            };
            turning = reason == "destination defended";
            self.pod_departure = None;
            self.planet_event(
                p.tick,
                Some(departure.destination),
                "pod_departure_ended",
                Some(reason),
            );
        }
        if !aboard
            || p.tick < self.pod_departure_retry_tick
            || !defended(&p.planet)
            || owned(p)
            || !turning && clearance(p.ship.position, &p.planet) > DEPARTURE_RANGE
        {
            return;
        }
        // The nearest planet none hold, first among those with a clear point
        // to come to.
        let Some((_, _, destination)) = o
            .planets
            .iter()
            .filter(|planet| planet.index != p.planet.index && !defended(planet))
            .map(|planet| {
                let clear = departure_entry(o, planet).1;
                (!clear, clearance(p.ship.position, planet), planet)
            })
            .min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
        else {
            return;
        };
        self.pod_departure = Some(PodDeparture {
            destination: destination.index,
            started_tick: p.tick,
        });
        self.recovery = None;
        self.planet_event(
            p.tick,
            Some(destination.index),
            "pod_departure",
            Some("planet defended"),
        );
    }

    /// Flies the escape pod toward its departure's destination while one is
    /// under way. It climbs away from any planet it is too low over for the
    /// speed it closes on it, then routes round the bodies in its way, as a
    /// ship's transfer does, to the point where it comes to the destination.
    pub(super) fn pod_departure_intent(
        &mut self,
        o: &MissionObservationV1,
    ) -> Option<CombatIntent> {
        let departure = self.pod_departure?;
        let p = &o.local.combat.recovery.flight.pilot;
        let destination = o
            .planets
            .iter()
            .find(|planet| planet.index == departure.destination)?;
        self.goal(MissionGoal::Recover, p.tick);
        self.telemetry.reason = Some("leaving a defended planet");
        if !p.controls_armed {
            return Some(CombatIntent::default());
        }
        if let Some(righting) = o.local.combat.recovery.pod_righting
            && (righting.remaining_seconds > 0.0 || righting.eligible)
        {
            // A pod on its side frees itself with a short outward burn while
            // the pilot holds thrust and brake, as a recovery's stabilization
            // does.
            let below = &p.planet;
            let up = (p.ship.position - below.motion.position).normalized();
            let mut intent = self.guide(o, below.motion.velocity + up * 18.0);
            let controls = &mut intent.flight.controls;
            controls.primary_held = righting.remaining_seconds > 0.0 || !righting.needs_release;
            controls.brake_held = true;
            return Some(intent);
        }
        if let Some((velocity, closing)) = departure_climb(o) {
            return Some(self.guide_with_brake(o, velocity, closing));
        }
        let (entry, _) = departure_entry(o, destination);
        let waypoint = self.route_waypoint(o, entry, Some(destination.index));
        let delta = waypoint - p.ship.position;
        let velocity = self.detour_velocity(o, destination.motion.velocity)
            + delta.normalized() * (delta.length() * 0.7).min(55.0);
        Some(self.guide(o, velocity))
    }
}
