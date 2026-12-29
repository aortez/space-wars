//! An attack on the tanks that hold a planet, such as the normal match's
//! government garrison. A bot with no planet it can take for now flies to a
//! post above the nearest hostile tank, out of the tank's reach, holds there
//! on its brake, and burns the tank with its laser until its armor fails. The
//! planet is then open, and the bot claims it as it claims any other.
use super::keep_out::{KEEP_OUT, within_ground_band};
use super::*;
use scenario_spacewars::{
    surface_sortie::{
        combat::SurfaceWeaponAction,
        mission::{MissionObstacle, MissionTank},
    },
    tanks::{GUARD_RANGE, TankId},
};

/// How far from a tank's barrel a ship holds to fire on it: beyond the tank
/// guard's range, and near enough that the laser's pulses keep most of their
/// strength.
const POST_RANGE: f32 = 160.0;
/// How far either side of the tank's up, the radial from its planet's center
/// through it, a ship's post may lie. A ship holds on the side it comes from,
/// so that one arriving from the side need not work round above the tank.
const POST_SWING: f32 = 0.6;
/// The nearest a ship lets the barrel come while it holds at its post. On
/// its way there it keeps `KEEP_OUT`, and nearer, it flies straight away
/// before anything else. Near the ground it flies on as it otherwise would,
/// and leaves once it is higher.
const HOLD_KEEP_OUT: f32 = GUARD_RANGE + 8.0;
/// A ship starts to hold once it is this near its post and this slow against
/// the planet's turning ground, and flies back to the post once it has
/// drifted this far from it.
const HOLD_REACH: f32 = 20.0;
const HOLD_SPEED: f32 = 6.0;
const HOLD_DRIFT: f32 = 40.0;
/// Within this much below its post's height, a ship outside the post's swing
/// works round the planet at that height. Farther in, it rises first.
const ARC_SLACK: f32 = 15.0;
/// Within this much beyond the post's height, a ship works round the planet.
/// Farther out, it travels toward the post as to any destination.
const ARC_REACH: f32 = 120.0;
/// Speeds against the planet's turning ground: closing on the post, rising
/// to its height, working round the planet, and traveling from afar.
const CLOSING_SPEED: f32 = 40.0;
const RISING_SPEED: f32 = 20.0;
const ARC_SPEED: f32 = 50.0;
const TRAVEL_SPEED: f32 = 55.0;
/// How far from the sun a ship working round a planet keeps, beyond where its
/// heat turns the ship away.
const SUN_MARGIN: f32 = 60.0;
/// The deceleration a ship plans on as it closes on the planet, well short of
/// what its brake gives, and the rate at which its closing speed falls as it
/// nears its post's height.
const GLIDE_DECELERATION: f32 = 12.0;
const GLIDE_GAIN: f32 = 0.7;
/// The ship fires its laser within this range of the tank, inside the 260
/// within which its seat learns whether it has the tank in sight, while its
/// heading is within `FIRE_GATE` of the line to the tank.
const FIRE_RANGE: f32 = 240.0;
const FIRE_GATE: f32 = 0.04;
/// An attack that has fired on a tank with no more than this share of its
/// health left goes on before the pilot takes up a planet that has come open.
const FINISH_HEALTH: f32 = 0.5;
/// An attack ends once it has lasted this long, or once its tank has stayed
/// hidden this long while the ship held at its post, or once the ship's hull
/// has fallen below `HULL_FLOOR` of what it was when the attack began, or once
/// the ship has been hit in the last `UNDER_FIRE_TICKS`. The bot then waits
/// `RETRY_TICKS` before it attacks again.
const ATTACK_TICKS: u64 = 120 * 60;
const HIDDEN_TICKS: u64 = 10 * 60;
const HULL_FLOOR: f32 = 0.6;
const UNDER_FIRE_TICKS: u64 = 3 * 60;
const RETRY_TICKS: u64 = 30 * 60;

/// An attack under way.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Assault {
    pub planet: usize,
    pub tank: TankId,
    pub started_tick: u64,
    /// The last tick the attack flew.
    pub tick: u64,
    pub holding: bool,
    /// The last tick the tank was in sight, or the ship began to hold, if
    /// later.
    pub last_visible_tick: u64,
    pub firing_ticks: u64,
    /// The ship's hull when the attack began.
    pub hull: f32,
}

impl MaterialMissionPilot {
    /// Flies an attack on the hostile tanks that hold a planet while the pilot
    /// is aboard its whole ship under the match's rules: the attack under way,
    /// or, if `start`, a new one, unless the ship is under fire or the bot has
    /// given up an attack in the last `RETRY_TICKS`.
    pub(super) fn assault_intent(
        &mut self,
        o: &MissionObservationV1,
        start: bool,
    ) -> Option<CombatIntent> {
        let c = &o.local.combat;
        let p = &c.recovery.flight.pilot;
        let under_fire = c
            .weapons
            .last_hit_taken_tick
            .is_some_and(|tick| p.tick.saturating_sub(tick) < UNDER_FIRE_TICKS);
        if !o.match_rules
            || !p.ship_available
            || p.ship_form != ShipForm::Ship
            || !matches!(p.location, PilotLocation::Aboard(_))
        {
            return None;
        }
        let mut assault = match self.telemetry.assault {
            Some(assault) => assault,
            None => {
                if !start
                    || p.tick < self.next_assault_tick
                    || !p.ship_health.is_finite()
                    || under_fire
                {
                    return None;
                }
                let (planet, tank) = assault_target(o)?;
                let assault = Assault {
                    planet,
                    tank,
                    started_tick: p.tick,
                    tick: p.tick,
                    holding: false,
                    last_visible_tick: p.tick,
                    firing_ticks: 0,
                    hull: p.ship_health,
                };
                self.telemetry.assault = Some(assault);
                self.planet_event(p.tick, Some(planet), "assault_started", None);
                assault
            }
        };
        let Some(tank) = o.tanks.iter().find(|t| t.id == assault.tank) else {
            self.end_assault(p.tick, "defender destroyed", false);
            return self.assault_intent(o, start);
        };
        let planet = o
            .planets
            .iter()
            .find(|planet| planet.index == assault.planet);
        let Some(planet) = planet.filter(|planet| {
            tank.planet == Some(planet.index)
                && defended(planet)
                && planet
                    .claim
                    .as_ref()
                    .is_none_or(|claim| claim.owner != Some(p.owner))
        }) else {
            self.end_assault(p.tick, "defender left its planet", false);
            return self.assault_intent(o, start);
        };
        if tank.visible {
            assault.last_visible_tick = p.tick;
        }
        let reason = if p.tick.saturating_sub(assault.started_tick) >= ATTACK_TICKS {
            Some("attack ran out of time")
        } else if assault.holding
            && p.tick.saturating_sub(assault.last_visible_tick) >= HIDDEN_TICKS
        {
            Some("defender stayed hidden")
        } else if p.ship_health < assault.hull * HULL_FLOOR {
            Some("hull ran low")
        } else if under_fire {
            Some("came under fire")
        } else {
            None
        };
        if let Some(reason) = reason {
            self.end_assault(p.tick, reason, true);
            return None;
        }
        self.goal(MissionGoal::Assault, p.tick);
        let intent = self.assault_flight(o, planet, tank, assault);
        Some(intent)
    }

    /// Flies on an attack that has fired on its tank, once the tank is down to
    /// `FINISH_HEALTH` or less, before the pilot looks for a planet to take.
    /// Should that attack end, the pilot starts no other here.
    pub(super) fn finishing_assault_intent(
        &mut self,
        o: &MissionObservationV1,
    ) -> Option<CombatIntent> {
        let assault = self
            .telemetry
            .assault
            .filter(|assault| assault.firing_ticks > 0)?;
        o.tanks
            .iter()
            .find(|tank| tank.id == assault.tank)
            .filter(|tank| tank.health_fraction <= FINISH_HEALTH)?;
        self.assault_intent(o, false)
    }

    /// Ends the attack under way, if any, for `reason`. One given up for a
    /// cause holds the next off for `RETRY_TICKS`.
    pub(super) fn end_assault(&mut self, tick: u64, reason: &'static str, retry_later: bool) {
        if let Some(assault) = self.telemetry.assault.take() {
            self.planet_event(tick, Some(assault.planet), "assault_ended", Some(reason));
            if retry_later {
                self.next_assault_tick = tick + RETRY_TICKS;
            }
        }
    }

    /// Ends an attack that the step's decision passed over, naming what took
    /// its place. One that strayed into the sun's heat waits `RETRY_TICKS`
    /// before the next, since the planet may have to move on first.
    pub(super) fn end_passed_over_assault(&mut self, o: &MissionObservationV1) {
        let p = &o.local.combat.recovery.flight.pilot;
        let Some(assault) = self.telemetry.assault else {
            return;
        };
        if assault.tick == p.tick {
            return;
        }
        let (reason, retry_later) = if o.tanks.iter().all(|t| t.id != assault.tank) {
            ("defender destroyed", false)
        } else {
            match self.telemetry.goal {
                MissionGoal::AvoidSun => ("escaping solar heat", true),
                MissionGoal::Hunt | MissionGoal::Watch | MissionGoal::Disengage => {
                    ("opponent takes priority", false)
                }
                MissionGoal::Recover | MissionGoal::Blocked => ("recovery required", false),
                MissionGoal::Select
                | MissionGoal::Launch
                | MissionGoal::Transfer
                | MissionGoal::Capture => ("a planet to take", false),
                MissionGoal::Patrol
                | MissionGoal::Assault
                | MissionGoal::Raid
                | MissionGoal::Repair
                | MissionGoal::Colonize
                | MissionGoal::TankTrip => ("flight interrupted", false),
            }
        };
        self.end_assault(p.tick, reason, retry_later);
    }

    fn assault_flight(
        &mut self,
        o: &MissionObservationV1,
        planet: &PilotPlanetObservation,
        tank: &MissionTank,
        mut assault: Assault,
    ) -> CombatIntent {
        let c = &o.local.combat;
        let p = &c.recovery.flight.pilot;
        let ship = p.ship.position;
        let center = planet.motion.position;
        let up = (tank.motion.position - center).normalized();
        let bearing = signed_angle(up, (ship - tank.mount).normalized());
        let post =
            tank.mount + up.rotate_radians(bearing.clamp(-POST_SWING, POST_SWING)) * POST_RANGE;
        let frame = planet.velocity_at(ship);
        let relative = p.ship.velocity - frame;
        let reach = ship.distance_to(tank.mount);
        // The brake works in the frame of the planet below the ship, so the
        // ship holds on it only while over the defender's planet. Over
        // another, the brake would carry the ship with that planet, which may
        // be closing on the defender's.
        let over = p.planet.index == planet.index;
        let was_holding = assault.holding;
        assault.holding = over
            && if assault.holding {
                reach >= HOLD_KEEP_OUT && ship.distance_to(post) < HOLD_DRIFT
            } else {
                reach >= KEEP_OUT
                    && ship.distance_to(post) < HOLD_REACH
                    && relative.length() < HOLD_SPEED
            };
        // The tank's time out of sight counts from when the ship began to
        // hold, whatever it was on the way.
        if assault.holding && !was_holding {
            assault.last_visible_tick = p.tick;
        }
        assault.tick = p.tick;
        if assault.holding {
            let to_tank = tank.motion.position - ship;
            let error = shortest_heading_error(to_tank.rotate_radians(-p.ship.angle));
            let laser = c.laser_available
                && tank.visible
                && error.abs() < FIRE_GATE
                && to_tank.length() <= FIRE_RANGE;
            assault.firing_ticks += u64::from(laser);
            self.telemetry.assault = Some(assault);
            self.telemetry.reason = Some("firing on the defender");
            return CombatIntent {
                tank: None,
                flight: FlightIntent {
                    controls: SurfaceSortieAction {
                        horizontal: crate::combat_pilot::turn(c, to_tank),
                        primary_held: false,
                        brake_held: true,
                        interact_held: false,
                        claim_held: false,
                    },
                    ..Default::default()
                },
                weapons: SurfaceWeaponAction {
                    laser,
                    cannon: false,
                },
            };
        }
        self.telemetry.assault = Some(assault);
        let altitude = ship.distance_to(p.planet.motion.position) - p.planet.radius;
        let lift = (ship - p.planet.motion.position).normalized();
        let falling = (-(p.ship.velocity - p.planet.motion.velocity).dot(lift)).max(0.0);
        let low = altitude < 70.0 + falling * falling / 50.0;
        // The brake slows a fall at once, whatever the ship's heading, where
        // thrust must wait for the nose to come round. So near the defender's
        // planet, the ship also brakes while it falls toward the planet below
        // too fast to turn and stop above the ground, even over a planet that
        // may carry it toward the tank. A fall slower than 2 units a second,
        // such as a settle into a crater below the planet's radius, is no
        // plunge.
        let limits = c.recovery.flight.flight.limits;
        let turn = shortest_heading_error(lift.rotate_radians(-p.ship.angle)).abs();
        let turning = turn / limits.turn_speed.max(0.1)
            + limits.turn_speed / limits.turn_acceleration.max(0.1);
        let plunging = falling > 2.0 && altitude < falling * turning + falling * falling / 50.0;
        let away = (ship - tank.mount).normalized();
        // Near the ground, a turn to leave could put the ship down on its
        // side, as near any other tank.
        if reach < KEEP_OUT && !within_ground_band(o) {
            self.telemetry.reason = Some("leaving the defender's reach");
            return self.leave_reach(o, tank.mount, planet);
        }
        let radial = ship - center;
        let outward = radial.normalized();
        // Outside the post's swing, a ship as high over the planet's center as
        // its post keeps at least `POST_RANGE` from the barrel.
        let height = post.distance_to(center);
        // Near the defender's planet, the ship brakes only over that planet,
        // against its ground, or while plunging. Farther out, it brakes as on
        // any other journey.
        let near = radial.length() < height + ARC_REACH;
        if low && !over {
            self.telemetry.reason = Some("climbing clear of a planet");
            let defender = near.then_some((frame, away));
            let desired = climbing_velocity(p.planet.motion.velocity, lift, defender);
            if near {
                return self.steer(o, desired, plunging);
            }
            return self.guide(o, desired);
        }
        let (reason, mut desired) = if near && bearing.abs() <= POST_SWING {
            // Within the swing, the ship closes on its post along the line
            // from the barrel through it.
            let delta = post - ship;
            (
                "closing on the firing post",
                planet.velocity_at(post)
                    + delta.normalized() * (delta.length() * 0.7).min(CLOSING_SPEED),
            )
        } else if radial.length() < height - ARC_SLACK {
            let rise = ((height - radial.length()) * 0.7).min(RISING_SPEED);
            ("rising above the defender", frame + outward * rise)
        } else if near {
            // The ship works round the shorter way unless only the longer
            // keeps out of the sun's heat.
            let short = signed_angle(outward, (post - center).normalized());
            let long = short - std::f32::consts::TAU.copysign(short);
            let hot = |angle| {
                o.sun
                    .is_some_and(|sun| crosses_heat(center, height, outward, angle, sun))
            };
            let to_go = if hot(short) && !hot(long) {
                long
            } else {
                short
            };
            let tangent = Vec2::new(-outward.y, outward.x) * to_go.signum();
            let along = (to_go.abs() * radial.length() * 0.7).min(ARC_SPEED);
            let rise = ((height - radial.length()) * 0.7).clamp(-ARC_SPEED, RISING_SPEED);
            (
                "working round to the firing post",
                frame + tangent * along + outward * rise,
            )
        } else {
            let waypoint = self.route_waypoint(o, post, Some(planet.index));
            let delta = waypoint - ship;
            (
                "travelling to the defender's planet",
                self.detour_velocity(o, planet.velocity_at(post))
                    + delta.normalized() * (delta.length() * 0.7).min(TRAVEL_SPEED),
            )
        };
        self.telemetry.reason = Some(reason);
        // The ship comes no lower than its post while it works toward it,
        // and closes on the planet no faster than it can stop by then.
        let above = (radial.length() - height + 5.0).max(0.0);
        let limit = (2.0 * GLIDE_DECELERATION * above)
            .sqrt()
            .min(GLIDE_GAIN * above);
        let inward = -(desired - frame).dot(outward);
        if inward > limit {
            desired += outward * (inward - limit);
        }
        // Over the defender's planet, the ship brakes whenever it closes on
        // the planet, moves faster than it means to, or means to move slowly.
        let wanted = (desired - frame).length();
        let brake = over
            && (-relative.dot(outward) > limit + 3.0
                || relative.length() > wanted + 4.0
                || wanted < 10.0);
        if near {
            return self.steer(o, desired, brake || plunging);
        }
        self.guide_with_brake(o, desired, brake)
    }
}

/// The velocity at which a ship climbs clear of the planet below it, which
/// moves at `below` and from which the ship's up is `lift`. Near the
/// defender's planet, `defender`, given as that planet's turning ground at the
/// ship and the way to the ship from the tank's barrel, it climbs no nearer
/// the tank, as far as it can without sinking toward the ground below. Where
/// it can't do both, it holds its height and lets that planet carry it toward
/// the tank.
fn climbing_velocity(below: Vec2, lift: Vec2, defender: Option<(Vec2, Vec2)>) -> Vec2 {
    let mut desired = below + lift * 18.0;
    if let Some((frame, away)) = defender {
        let closing = -(desired - frame).dot(away);
        if closing > 0.0 {
            desired += away * closing;
        }
        let sinking = -(desired - below).dot(lift);
        if sinking > 0.0 {
            desired += lift * sinking;
        }
    }
    desired
}

/// Whether a ship working round a planet's center `center` at `height`, from
/// the direction `from` through `angle`, would pass within `SUN_MARGIN` of
/// the sun.
fn crosses_heat(center: Vec2, height: f32, from: Vec2, angle: f32, sun: MissionObstacle) -> bool {
    let steps = (angle.abs() / 0.1).ceil().max(1.0);
    (0..=steps as u32).any(|step| {
        let point = center + from.rotate_radians(angle * step as f32 / steps) * height;
        point.distance_to(sun.position) < sun.radius + SUN_MARGIN
    })
}

/// The angle from `from` to `to`, counterclockwise positive.
fn signed_angle(from: Vec2, to: Vec2) -> f32 {
    libm::atan2f(from.x * to.y - from.y * to.x, from.dot(to))
}

/// The planet and hostile tank to attack: prefer hostile tanks on planets
/// without an opposing pilot already holding `OpposingSurfaceForces` on foot
/// so destroying the tank actually opens the planet for capture, breaking ties
/// by distance from the ship.
fn assault_target(o: &MissionObservationV1) -> Option<(usize, TankId)> {
    let p = &o.local.combat.recovery.flight.pilot;
    o.planets
        .iter()
        .filter(|planet| {
            defended(planet)
                && planet
                    .claim
                    .as_ref()
                    .is_none_or(|claim| claim.owner != Some(p.owner))
        })
        .flat_map(|planet| {
            let pilot_opposed = planet
                .claim
                .as_ref()
                .is_some_and(|claim| claim.opposition.pilots > 0);
            o.tanks
                .iter()
                .filter(move |tank| tank.hostile && tank.planet == Some(planet.index))
                .map(move |tank| (planet.index, pilot_opposed, tank))
        })
        .min_by(|a, b| {
            let distance = |tank: &MissionTank| tank.motion.position.distance_to(p.ship.position);
            a.1.cmp(&b.1)
                .then_with(|| distance(a.2).total_cmp(&distance(b.2)))
        })
        .map(|(planet, _, tank)| (planet, tank.id))
}

#[cfg(test)]
#[path = "mission_assault_tests.rs"]
mod tests;
