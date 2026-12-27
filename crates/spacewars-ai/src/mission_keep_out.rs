//! Keeping a mission bot's ship out of the reach of the tanks that oppose it.
//! A tank's guard fires on any opponent's ship within `GUARD_RANGE` of its
//! barrel. A pilot aboard its whole ship keeps it `KEEP_OUT` from the barrel
//! of every hostile tank that holds a planet but the one it attacks, from
//! which the attack keeps its own distance. Its routes go round a tank's
//! reach as round a planet, it lands nowhere a tank will reach, and it
//! follows no opponent into one. Should its course carry it within
//! `KEEP_OUT` all the same, it leaves before it does anything but escape the
//! sun's heat, and goes on until it is `CLEAR` of the tank. Near the ground
//! it flies on as it otherwise would, and leaves once it is higher.
use super::*;
use crate::landing_safety::distance_to_segment;
use scenario_spacewars::{
    surface_sortie::{mission::MISSION_TURRET_RANGE, pilot::LandingSiteId},
    tanks::{GUARD_RANGE, TankId},
};

/// The nearest a ship comes to the barrel of a tank that opposes it: beyond
/// the guard's range, with room to turn.
pub(super) const KEEP_OUT: f32 = GUARD_RANGE + 20.0;
/// A ship that has had to leave a tank's reach goes on until it is this far
/// from the barrel, so that it doesn't turn straight back. Routes keep this
/// far from it, and so does every entry the bot screens for tanks.
pub(super) const CLEAR: f32 = KEEP_OUT + 20.0;
/// Anti-air keep-out envelope for a hostile bedrock-anchored Planetary Start
/// `DefenseTurret` (`MISSION_TURRET_RANGE = 130 m`).
pub(super) const TURRET_KEEP_OUT: f32 = MISSION_TURRET_RANGE + 18.0;
pub(super) const TURRET_CLEAR: f32 = TURRET_KEEP_OUT + 20.0;
/// A ship starts to leave once its present course, against the tank, would
/// bring it within `KEEP_OUT` of the barrel in this many seconds.
const LOOKAHEAD: f32 = 2.0;
/// The radius a route takes a tank's reach to have, as a planet's: a route
/// keeps 65 beyond it, and turns at a waypoint 105 beyond it.
pub(super) const ROUTE_RADIUS: f32 = KEEP_OUT + 20.0 - 65.0;
pub(super) const TURRET_ROUTE_RADIUS: f32 = TURRET_CLEAR - 65.0;
/// A ship lands nowhere it would come within this of a tank's barrel within
/// `SITE_HORIZON`, while it lands and its pilot claims, should the site and
/// the tank go on as they move now.
const SITE_REACH: f32 = CLEAR;
const SITE_HORIZON: f32 = 15.0;
/// Within this height above the ground, and the height in which it can stop
/// a fall, a ship flies as it otherwise would, since turning it there to
/// leave could put it down on its side.
pub(super) const GROUND_BAND: f32 = 25.0;
/// The speed at which a ship leaves a tank's reach, against the turning
/// ground of the tank's planet.
const LEAVING_SPEED: f32 = 25.0;
/// Within this of the sun's surface, where a route turns round the sun, a
/// ship leaving a tank's reach goes round the sun rather than toward it, so
/// that the sun's heat doesn't turn it back into the reach.
const SUN_BAND: f32 = 110.0;
/// Once combat has been refused the opponent for a line that passes within
/// `CLEAR` of a barrel, the line must keep this much farther before combat
/// has the opponent again, so that a line grazing the limit doesn't pass the
/// ship back and forth.
const LINE_HYSTERESIS: f32 = 10.0;
/// A chase starts only toward an opponent this far from every guard's
/// barrel, now and for `LOOKAHEAD` on its present course, where combat could
/// have it even once held back. It ends once the opponent comes within
/// `CLEAR`, or within this while combat is held back, since a hunt hands the
/// ship to combat only while its line to the opponent keeps that far from
/// every barrel.
pub(super) const CHASE_CLEAR: f32 = CLEAR + LINE_HYSTERESIS;
/// What the pilot is doing while it leaves a tank's reach, whatever its
/// mission.
pub(super) const LEAVING: &str = "leaving a tank's reach";
/// What the pilot is doing while it leaves a hostile defense turret's reach.
pub(super) const LEAVING_TURRET: &str = "leaving a turret's reach";

/// One planetary anti-air guard hazard: either a hostile surface tank or an
/// anchored Planetary Start anti-air `DefenseTurret`.
#[derive(Debug, Clone, Copy)]
pub(super) struct GuardHazard {
    pub(super) obstacle: MissionObstacleId,
    pub(super) planet: usize,
    pub(super) mount: Vec2,
    pub(super) velocity: Vec2,
    pub(super) keep_out: f32,
    pub(super) clear: f32,
    pub(super) route_radius: f32,
}

/// The hostile ground weapons that hold a planet and fire on the seat: surface
/// tank guards plus anchored Planetary Start anti-air `DefenseTurret`s.
pub(super) fn guards(o: &MissionObservationV1) -> impl Iterator<Item = GuardHazard> + '_ {
    let tanks = o.tanks.iter().filter_map(|tank| {
        let planet = tank.planet.filter(|_| tank.hostile)?;
        Some(GuardHazard {
            obstacle: MissionObstacleId::Tank(tank.id),
            planet,
            mount: tank.mount,
            velocity: tank.motion.velocity,
            keep_out: KEEP_OUT,
            clear: CLEAR,
            route_radius: ROUTE_RADIUS,
        })
    });
    let turrets = o.launch_sites.iter().filter_map(|site| {
        let turret = site.turret.filter(|t| site.hostile && t.armed)?;
        Some(GuardHazard {
            obstacle: MissionObstacleId::Turret(site.owner),
            planet: site.planet,
            mount: turret.position,
            velocity: turret.velocity,
            keep_out: TURRET_KEEP_OUT,
            clear: TURRET_CLEAR,
            route_radius: TURRET_ROUTE_RADIUS,
        })
    });
    tanks.chain(turrets)
}

/// Whether `point` lies within `reach` of the barrel of a hostile tank or
/// armed defense turret that holds a planet.
pub(super) fn guarded(o: &MissionObservationV1, point: Vec2, reach: f32) -> bool {
    guards(o).any(|guard| {
        let limit = reach.max(guard.clear - CLEAR + reach);
        point.distance_to(guard.mount) < limit
    })
}

/// Whether something at `position`, moving at `velocity`, lies within
/// `reach` of a guard's barrel or would come within it in `LOOKAHEAD` on its
/// present course.
pub(super) fn nears(o: &MissionObservationV1, position: Vec2, velocity: Vec2, reach: f32) -> bool {
    guards(o).any(|guard| {
        let limit = reach.max(guard.clear - CLEAR + reach);
        approach(position, velocity, guard) < limit
    })
}

/// How near the straight line from `from` to `to` passes the nearest guard's
/// barrel, infinitely far with no guard.
pub(super) fn reach_clearance(o: &MissionObservationV1, from: Vec2, to: Vec2) -> f32 {
    guards(o)
        .map(|guard| distance_to_segment(guard.mount, from, to) - (guard.clear - CLEAR))
        .fold(f32::INFINITY, f32::min)
}

/// Whether the straight line from `from` to `to` passes within `CLEAR` of a
/// guard's barrel, nearer than a route goes by it.
pub(super) fn crosses_reach(o: &MissionObservationV1, from: Vec2, to: Vec2) -> bool {
    reach_clearance(o, from, to) < CLEAR
}

/// Whether the ship lies within the `GROUND_BAND` above the ground of the
/// planet below it, plus the height in which it can stop its fall toward that
/// ground, where a turn to leave a tank's reach could put it down on its side.
pub(super) fn within_ground_band(o: &MissionObservationV1) -> bool {
    let p = &o.local.combat.recovery.flight.pilot;
    let ship = p.ship.position;
    let altitude = ship.distance_to(p.planet.motion.position) - p.planet.radius;
    let lift = (ship - p.planet.motion.position).normalized();
    let falling = (-(p.ship.velocity - p.planet.motion.velocity).dot(lift)).max(0.0);
    altitude < GROUND_BAND + falling * falling / 50.0
}

/// A launch goes back across a gap only while the directions to the ship
/// from the two planets' centers have a cosine below this, about 134
/// degrees apart. Going back sinks the ship toward both planets, and
/// farther round either one, the launch's turn out of the gap would hold it
/// within the ground band, where nothing takes it out of a tank's reach.
const WAY_BACK_COSINE: f32 = -0.7;

/// Which way a launch from `ship` leaves a gap between two planets, the
/// ship `up` from the one and `across` from the other: along `direction`,
/// or back across the gap and out by its other side, should the first
/// `CLEAR` units along `direction` pass within `CLEAR` of a guard's barrel
/// and the way back keep farther from every one. Going back, the ship sinks
/// toward both planets alike. Only a ship well between the two goes back.
pub(super) fn gap_side(
    o: &MissionObservationV1,
    ship: Vec2,
    up: Vec2,
    across: Vec2,
    direction: Vec2,
) -> Vec2 {
    if up.dot(across) >= WAY_BACK_COSINE {
        return direction;
    }
    let clearance = |way: Vec2| reach_clearance(o, ship, ship + way * CLEAR);
    let ahead = clearance(direction);
    if ahead < CLEAR && clearance(-direction) > ahead {
        -direction
    } else {
        direction
    }
}

/// The landing sites the seat sees where a parked ship would come within
/// `SITE_REACH` of a guard's barrel within `SITE_HORIZON`.
pub(super) fn guarded_sites(o: &MissionObservationV1) -> impl Iterator<Item = LandingSiteId> + '_ {
    let p = &o.local.combat.recovery.flight.pilot;
    p.sites
        .iter()
        .filter(move |site| {
            guards(o).any(|guard| {
                let offset = site.vehicle_position - guard.mount;
                let relative = site.velocity - guard.velocity;
                let reach = SITE_REACH.max(guard.clear);
                closest(offset, relative, SITE_HORIZON) < reach
            })
        })
        .map(|site| site.id)
}

/// The leaving state the pilot keeps: the tank whose reach its ship is
/// leaving.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Leaving {
    pub(super) tank: TankId,
}

impl MaterialMissionPilot {
    /// Whether combat, which flies at an opponent in sight knowing nothing of
    /// tanks, may have the one at `opponent`: while the line from the ship to
    /// it keeps `CLEAR` of every guard's barrel, and once refused, only once
    /// the line keeps `LINE_HYSTERESIS` farther.
    pub(super) fn combat_line_clear(&mut self, o: &MissionObservationV1, opponent: Vec2) -> bool {
        let p = &o.local.combat.recovery.flight.pilot;
        let limit = if self.combat_held(p.tick) {
            CLEAR + LINE_HYSTERESIS
        } else {
            CLEAR
        };
        let refused = reach_clearance(o, p.ship.position, opponent) < limit;
        self.combat_withheld = refused.then_some(p.tick);
        !refused
    }

    /// Whether combat was held back from the opponent this tick or the one
    /// before, so that the hold lasts only while the line is checked tick by
    /// tick.
    pub(super) fn combat_held(&self, tick: u64) -> bool {
        self.combat_withheld.is_some_and(|held| held + 1 >= tick)
    }

    /// The guards whose reach the ship keeps out of: all but the tank the
    /// pilot attacks or the launch site it is actively raiding.
    pub(super) fn opposing_guards<'a>(
        &self,
        o: &'a MissionObservationV1,
    ) -> impl Iterator<Item = GuardHazard> + use<'a> {
        let attacked_tank = self.telemetry.assault.map(|assault| assault.tank);
        let raided_owner = self.raided_site_owner(o);
        guards(o).filter(move |guard| match guard.obstacle {
            MissionObstacleId::Tank(id) => Some(id) != attacked_tank,
            MissionObstacleId::Turret(owner) => Some(owner) != raided_owner,
            MissionObstacleId::Planet(_) | MissionObstacleId::Sun => true,
        })
    }

    /// Flies the ship out of the reach of a hostile tank or armed defense
    /// turret that holds a planet, while the pilot is aboard its whole ship
    /// and would come within `keep_out` within `LOOKAHEAD` on its present
    /// course, or has yet to get `clear` since it last had to leave.
    pub(super) fn keep_out_intent(&mut self, o: &MissionObservationV1) -> Option<CombatIntent> {
        let c = &o.local.combat;
        let p = &c.recovery.flight.pilot;
        let leaving = self.leaving.take();
        let leaving_turret = self.leaving_turret.take();
        if !o.match_rules
            || !p.controls_armed
            || !p.ship_available
            || p.ship_form != ShipForm::Ship
            || !matches!(p.location, PilotLocation::Aboard(_))
        {
            return None;
        }
        let (guard, _) = self
            .opposing_guards(o)
            .map(|guard| {
                let is_same = match guard.obstacle {
                    MissionObstacleId::Tank(id) => leaving.is_some_and(|l| l.tank == id),
                    MissionObstacleId::Turret(owner) => leaving_turret == Some(owner),
                    MissionObstacleId::Planet(_) | MissionObstacleId::Sun => false,
                };
                let limit = if is_same { guard.clear } else { guard.keep_out };
                (
                    guard,
                    approach(p.ship.position, p.ship.velocity, guard) - limit,
                )
            })
            .filter(|&(_, margin)| margin < 0.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        let planet = o.planets.iter().find(|q| q.index == guard.planet)?;
        if within_ground_band(o) {
            self.leaving = leaving;
            self.leaving_turret = leaving_turret;
            return None;
        }
        if leaving.is_none() && leaving_turret.is_none() {
            self.planet_event(p.tick, Some(guard.planet), "leaving_reach", None);
        }
        let reason = match guard.obstacle {
            MissionObstacleId::Turret(owner) => {
                self.leaving_turret = Some(owner);
                LEAVING_TURRET
            }
            MissionObstacleId::Tank(id) => {
                self.leaving = Some(Leaving { tank: id });
                LEAVING
            }
            MissionObstacleId::Planet(_) | MissionObstacleId::Sun => LEAVING,
        };
        self.end_pursuit(p.tick, reason);
        if let Some(capture) = &mut self.capture {
            capture.restart_progress();
        }
        self.telemetry.reason = Some(reason);
        Some(self.leave_reach(o, guard.mount, planet))
    }

    /// Flies the ship straight away from a guard barrel `mount`, against the
    /// turning ground of `planet`. Low over a planet, the ship slides round
    /// it as it goes, and within `SUN_BAND` of the sun, it goes round the sun.
    /// Over the guard's planet, it brakes while it closes on the barrel, and
    /// over any planet, while it falls toward the ground too fast to turn and
    /// stop above it.
    pub(super) fn leave_reach(
        &mut self,
        o: &MissionObservationV1,
        mount: Vec2,
        planet: &PilotPlanetObservation,
    ) -> CombatIntent {
        let c = &o.local.combat;
        let p = &c.recovery.flight.pilot;
        let ship = p.ship.position;
        let frame = planet.velocity_at(ship);
        let relative = p.ship.velocity - frame;
        let over = p.planet.index == planet.index;
        let altitude = ship.distance_to(p.planet.motion.position) - p.planet.radius;
        let lift = (ship - p.planet.motion.position).normalized();
        let falling = (-(p.ship.velocity - p.planet.motion.velocity).dot(lift)).max(0.0);
        let low = altitude < 70.0 + falling * falling / 50.0;
        // The brake slows a fall at once, whatever the ship's heading, where
        // thrust must wait for the nose to come round.
        let limits = c.recovery.flight.flight.limits;
        let turn = shortest_heading_error(lift.rotate_radians(-p.ship.angle)).abs();
        let turning = turn / limits.turn_speed.max(0.1)
            + limits.turn_speed / limits.turn_acceleration.max(0.1);
        let plunging = falling > 2.0 && altitude < falling * turning + falling * falling / 50.0;
        let away = (ship - mount).normalized();
        let below = low.then(|| (lift, p.planet.velocity_at(ship)));
        let sunward = o
            .sun
            .filter(|sun| ship.distance_to(sun.position) < sun.radius + SUN_BAND)
            .map(|sun| (sun.position - ship).normalized());
        let brake = over && relative.dot(away) < 0.0 || plunging;
        self.steer(o, leaving_velocity(away, frame, below, sunward), brake)
    }
}

/// How near a ship at `position`, moving at `velocity`, comes to `guard`'s
/// barrel within `LOOKAHEAD` on its present course against the guard.
fn approach(position: Vec2, velocity: Vec2, guard: GuardHazard) -> f32 {
    closest(position - guard.mount, velocity - guard.velocity, LOOKAHEAD)
}

/// How near a point at `offset` from another, moving at `relative` against
/// it, comes to it within `horizon` seconds.
fn closest(offset: Vec2, relative: Vec2, horizon: f32) -> f32 {
    let time = (-offset.dot(relative) / relative.length_squared().max(0.01)).clamp(0.0, horizon);
    (offset + relative * time).length()
}

/// The velocity at which a ship leaves a tank's reach: straight `away` from
/// the barrel, against the tank's planet's turning ground, `frame`. Low over
/// a planet, `below`, given as the ship's up from that planet and that
/// planet's ground velocity at the ship, it slides round that planet where
/// leaving straight would take it into the ground, and lifts as it goes. It
/// never closes on the tank, and rises from the planet below as far as it can
/// without doing so, should that be another planet closing on the tank's.
/// Near the sun, `sunward` from the ship, it moves no nearer the sun, and
/// slides round it on the side away from the barrel instead, which comes
/// before keeping off the ground or the tank.
fn leaving_velocity(
    away: Vec2,
    frame: Vec2,
    below: Option<(Vec2, Vec2)>,
    sunward: Option<Vec2>,
) -> Vec2 {
    let mut desired = frame + away * LEAVING_SPEED;
    if let Some((lift, ground)) = below {
        let slide = away - lift * away.dot(lift).min(0.0);
        let slide = if slide.length() > 0.2 {
            slide.normalized()
        } else {
            Vec2::new(-lift.y, lift.x)
        };
        desired = frame + (slide + lift * 0.3).normalized() * LEAVING_SPEED;
        let sinking = -(desired - ground).dot(lift);
        if sinking > 0.0 {
            desired += lift * sinking;
        }
        let closing = -(desired - frame).dot(away);
        if closing > 0.0 {
            desired += away * closing;
        }
    }
    if let Some(sunward) = sunward {
        let inward = desired.dot(sunward);
        if inward > 0.0 {
            let side = Vec2::new(-sunward.y, sunward.x);
            let side = if side.dot(away) < 0.0 { -side } else { side };
            desired += side * inward.min(LEAVING_SPEED) - sunward * inward;
        }
    }
    desired
}

#[cfg(test)]
use scenario_spacewars::surface_sortie::mission::MissionTank;
#[cfg(test)]
#[path = "mission_keep_out_tests.rs"]
pub(super) mod tests;
