//! Two-player projection for multi-seat Spacewars matches.
//!
//! Existing mission, capture, combat and evaluation controllers reason about a
//! single opponent and treat `p.owner` as their own side. For matches with more
//! than two seats, this adapter keeps each bot's real `PlayerId` (so shared
//! host tables keyed by seat never collide), tracks one opposing rival with
//! hysteresis, maps teammates' planet holdings onto the bot's own `PlayerId`,
//! and holds weapon fire when a teammate crosses the muzzle corridor.
//! Standard two-seat observations pass through borrowed and unchanged.

use std::borrow::Cow;

use scenario_spacewars::{
    PlayerId, ShipForm,
    surface_sortie::{
        PilotLocation, PlanetClaimObservation,
        combat::CombatTarget,
        mission::{MissionMatchContext, MissionObservationV1, MissionOpponent},
        pilot::PilotPlanetObservation,
    },
};

use crate::combat_pilot::CombatIntent;

const LASER_FRIENDLY_RANGE: f32 = 265.0;
const LASER_FRIENDLY_HALF_WIDTH: f32 = 14.0;
const CANNON_FRIENDLY_RANGE: f32 = 320.0;
const CANNON_FRIENDLY_HALF_WIDTH: f32 = 16.0;
const CANNON_LEAD_SPEED: f32 = 300.0;
const RIVAL_HYSTERESIS: f32 = 1.25;
const PURSUIT_RIVAL_HYSTERESIS: f32 = 1.35;

/// Whether `actor`'s pilot is still alive in the match context.
pub fn seat_alive(m: &MissionMatchContext, actor: PlayerId) -> bool {
    if let Some(seats) = &m.seats {
        seats.get(actor.index()).is_some_and(|seat| seat.alive)
    } else {
        m.pilots_alive.get(actor.index()).copied().unwrap_or(false)
    }
}

/// Whether this seat should stop planning because the match finished or this
/// seat was eliminated.
pub fn match_inactive(m: &MissionMatchContext, actor: PlayerId) -> bool {
    m.finished || !seat_alive(m, actor)
}

/// Whether the match can no longer continue for `actor`: the match finished,
/// `actor` was eliminated, or no opposing seat remains alive.
///
/// In standard two-seat matches (`seats.is_none()`), this is identical to
/// `m.finished || m.pilots_alive.iter().any(|alive| !alive)`.
pub fn match_unavailable(m: &MissionMatchContext, actor: PlayerId) -> bool {
    if m.finished {
        return true;
    }
    if let Some(seats) = &m.seats {
        let Some(me) = seats.get(actor.index()) else {
            return true;
        };
        !me.alive || !seats.iter().any(|seat| seat.side != me.side && seat.alive)
    } else {
        m.pilots_alive.iter().any(|alive| !alive)
    }
}

/// Total planets currently held by `actor`'s side.
pub fn side_owned_planets(m: &MissionMatchContext, actor: PlayerId) -> usize {
    if m.seats.is_some() {
        m.side_planets(m.seat_side(actor.index()))
    } else {
        m.owned_planets.get(actor.index()).copied().unwrap_or(0)
    }
}

/// Whether the planet ownership counts changed between two match contexts.
pub fn ownership_changed(a: Option<&MissionMatchContext>, b: Option<&MissionMatchContext>) -> bool {
    match (a, b) {
        (None, None) => false,
        (Some(a), Some(b)) => match (&a.seats, &b.seats) {
            (Some(sa), Some(sb)) => {
                sa.len() != sb.len()
                    || sa
                        .iter()
                        .zip(sb)
                        .any(|(x, y)| x.owned_planets != y.owned_planets || x.side != y.side)
            }
            (None, None) => a.owned_planets != b.owned_planets,
            _ => true,
        },
        _ => true,
    }
}

/// Whether `other` is a teammate on `actor`'s side (excluding `actor` itself).
///
/// Checks `match_context.seats` first so planets held by an eliminated
/// teammate still count as allied holdings for the rest of the round.
pub fn is_ally(o: &MissionObservationV1, actor: PlayerId, other: PlayerId) -> bool {
    if other == actor {
        return false;
    }
    if let Some(seats) = o.match_context.as_ref().and_then(|m| m.seats.as_ref()) {
        let my_side = seats.get(actor.index()).map(|seat| seat.side);
        let other_side = seats.get(other.index()).map(|seat| seat.side);
        return my_side.is_some() && my_side == other_side;
    }
    o.allies.iter().any(|ally| ally.owner == other)
}

/// Whether `actor` has any teammate on its side in this observation.
pub fn has_allies(o: &MissionObservationV1, actor: PlayerId) -> bool {
    if !o.allies.is_empty() {
        return true;
    }
    o.match_context
        .as_ref()
        .and_then(|m| m.seats.as_ref())
        .is_some_and(|seats| {
            let Some(me) = seats.get(actor.index()) else {
                return false;
            };
            seats
                .iter()
                .any(|seat| seat.owner != actor && seat.side == me.side)
        })
}

/// Whether an observation carries multi-seat or team state beyond a standard
/// 1v1 match.
pub fn is_multi_seat(o: &MissionObservationV1) -> bool {
    o.match_context.as_ref().is_some_and(|m| m.seats.is_some())
        || !o.opponents.is_empty()
        || !o.allies.is_empty()
        || !o.local.combat.targets.is_empty()
}

fn rewrite_allied_claim(
    claim: &mut PlanetClaimObservation,
    actor: PlayerId,
    ally: impl Fn(PlayerId) -> bool,
) {
    if claim.owner.is_some_and(&ally) {
        claim.owner = Some(actor);
    }
    if claim.claimant.is_some_and(&ally) {
        claim.claimant = Some(actor);
    }
    if let Some(flag) = &mut claim.flag
        && ally(flag.player)
    {
        flag.player = actor;
    }
    if let Some(base) = &mut claim.base
        && base.owner.is_some_and(&ally)
    {
        base.owner = Some(actor);
    }
}

fn rewrite_planet_allied_claims(
    planet: &mut PilotPlanetObservation,
    actor: PlayerId,
    ally: impl Fn(PlayerId) -> bool,
) {
    if let Some(claim) = &mut planet.claim {
        rewrite_allied_claim(claim, actor, ally);
    }
}

/// Maps teammates' planet claims onto `actor` so evaluators and planners treat
/// allied holdings as their own side's without changing opposing ownership.
///
/// Zero-cost borrow for standard 1v1 and free-for-all observations.
pub fn normalize_allied_claims<'a>(o: &'a MissionObservationV1) -> Cow<'a, MissionObservationV1> {
    let actor = o.local.combat.recovery.flight.pilot.owner;
    if !has_allies(o, actor) {
        return Cow::Borrowed(o);
    }
    let mut projected = o.clone();
    let ally = |other: PlayerId| is_ally(o, actor, other);
    for planet in &mut projected.planets {
        rewrite_planet_allied_claims(planet, actor, ally);
    }
    rewrite_planet_allied_claims(
        &mut projected.local.combat.recovery.flight.pilot.planet,
        actor,
        ally,
    );
    Cow::Owned(projected)
}

/// Per-bot rival tracker and two-player view projector.
#[derive(Debug, Clone, Default)]
pub struct MultiSeatView {
    rival: Option<PlayerId>,
}

impl MultiSeatView {
    pub fn rival(&self) -> Option<PlayerId> {
        self.rival
    }

    /// Projects a multi-seat observation onto a single-opponent view centered on
    /// the tracked rival, while passing standard 1v1 observations through
    /// borrowed and untouched.
    pub fn project<'a>(
        &mut self,
        o: &'a MissionObservationV1,
        mission_target: Option<usize>,
        in_pursuit: bool,
    ) -> Cow<'a, MissionObservationV1> {
        if !is_multi_seat(o) {
            self.rival = None;
            return Cow::Borrowed(o);
        }
        let actor = o.local.combat.recovery.flight.pilot.owner;
        let selected = self.select_rival(o, actor, mission_target, in_pursuit);
        self.rival = selected.map(|op| op.owner);

        let mut projected = o.clone();
        if has_allies(o, actor) {
            let ally = |other: PlayerId| is_ally(o, actor, other);
            for planet in &mut projected.planets {
                rewrite_planet_allied_claims(planet, actor, ally);
            }
            rewrite_planet_allied_claims(
                &mut projected.local.combat.recovery.flight.pilot.planet,
                actor,
                ally,
            );
        }
        projected.opponent = selected;
        projected.local.combat.target = selected.and_then(|op| combat_target_for(o, op.owner));
        projected.opponents.clear();
        projected.allies.clear();
        projected.local.combat.targets.clear();
        Cow::Owned(projected)
    }

    fn select_rival(
        &self,
        o: &MissionObservationV1,
        actor: PlayerId,
        mission_target: Option<usize>,
        in_pursuit: bool,
    ) -> Option<MissionOpponent> {
        let p = &o.local.combat.recovery.flight.pilot;
        let origin = p.ship.position;
        let target_planet =
            mission_target.and_then(|index| o.planets.iter().find(|planet| planet.index == index));

        let candidates: Vec<MissionOpponent> = if !o.opponents.is_empty() {
            o.opponents
                .iter()
                .copied()
                .filter(|op| op.owner != actor && !is_ally(o, actor, op.owner))
                .collect()
        } else {
            o.opponent
                .into_iter()
                .filter(|op| op.owner != actor && !is_ally(o, actor, op.owner))
                .collect()
        };

        let mut best: Option<(f32, f32, usize, MissionOpponent)> = None;
        for op in candidates {
            let dist = origin.distance_to(op.motion.position);
            let combat = combat_target_for(o, op.owner);
            let mut score = 1000.0 / (dist + 120.0);
            let grounded_pre_launch = crate::mission_pilot::is_grounded_pre_launch_worker(
                o,
                op.owner,
                combat.and_then(|t| t.ship_form),
                op.tank.is_some(),
                op.motion.position,
            );

            if let Some(target) = combat
                && !grounded_pre_launch
            {
                if target.visible && !target.ground_occluded && op.tank.is_none() {
                    if dist < 300.0 {
                        score += 2.5;
                    } else if dist < 500.0 {
                        score += 0.75;
                    }
                }
                let vulnerable =
                    target.ship_form != Some(ShipForm::Ship) || target.health_fraction < 0.5;
                if vulnerable && dist < 450.0 && op.tank.is_none() {
                    score += 0.9;
                }
            }
            if grounded_pre_launch {
                score *= 0.25;
            } else if op.tank.is_some() {
                score *= 0.65;
            }
            if let Some(planet) = target_planet {
                if let Some(owner) = planet.claim.as_ref().and_then(|claim| claim.owner) {
                    if owner == op.owner {
                        score += 0.85;
                    } else if same_side_in_context(o, owner, op.owner) {
                        score += 0.35;
                    }
                }
                if op.motion.position.distance_to(planet.motion.position) < planet.radius + 160.0 {
                    score += 0.65;
                }
            }
            if let Some(m) = &o.match_context {
                let side_planets = side_owned_planets(m, op.owner).min(4) as f32;
                score += 0.35 * side_planets;
            }
            if self.rival == Some(op.owner) {
                score *= if in_pursuit {
                    PURSUIT_RIVAL_HYSTERESIS
                } else {
                    RIVAL_HYSTERESIS
                };
            }

            let replace = best.is_none_or(|(best_score, best_dist, best_seat, _)| {
                score > best_score
                    || (score == best_score
                        && (dist < best_dist
                            || (dist == best_dist && op.owner.index() < best_seat)))
            });
            if replace {
                best = Some((score, dist, op.owner.index(), op));
            }
        }
        best.map(|(_, _, _, op)| op)
    }
}

fn same_side_in_context(o: &MissionObservationV1, a: PlayerId, b: PlayerId) -> bool {
    if a == b {
        return true;
    }
    o.match_context
        .as_ref()
        .and_then(|m| m.seats.as_ref())
        .is_some_and(|seats| {
            let side_a = seats.get(a.index()).map(|seat| seat.side);
            let side_b = seats.get(b.index()).map(|seat| seat.side);
            side_a.is_some() && side_a == side_b
        })
}

fn combat_target_for(o: &MissionObservationV1, owner: PlayerId) -> Option<CombatTarget> {
    o.local
        .combat
        .targets
        .iter()
        .copied()
        .find(|target| target.owner == owner)
        .or_else(|| o.local.combat.target.filter(|target| target.owner == owner))
}

/// Holds laser or cannon fire when a living teammate occupies the forward
/// muzzle corridor, without altering flight controls or game damage rules.
pub fn suppress_friendly_fire(raw: &MissionObservationV1, intent: &mut CombatIntent) {
    if raw.allies.is_empty() || (!intent.weapons.laser && !intent.weapons.cannon) {
        return;
    }
    let p = &raw.local.combat.recovery.flight.pilot;
    if !p.ship_available || !matches!(p.location, PilotLocation::Aboard(_)) {
        return;
    }
    for ally in &raw.allies {
        let local = (ally.motion.position - p.ship.position).rotate_radians(-p.ship.angle);
        if intent.weapons.laser
            && local.y > 0.0
            && local.y <= LASER_FRIENDLY_RANGE
            && local.x.abs() <= LASER_FRIENDLY_HALF_WIDTH
        {
            intent.weapons.laser = false;
        }
        if intent.weapons.cannon {
            let in_muzzle = local.y > 0.0
                && local.y <= CANNON_FRIENDLY_RANGE
                && local.x.abs() <= CANNON_FRIENDLY_HALF_WIDTH;
            let local_vel = (ally.motion.velocity - p.ship.velocity).rotate_radians(-p.ship.angle);
            let lead = (local.y.max(0.0) / CANNON_LEAD_SPEED).min(1.0);
            let future = local + local_vel * lead;
            let in_lead = future.y > 0.0
                && future.y <= CANNON_FRIENDLY_RANGE
                && future.x.abs() <= CANNON_FRIENDLY_HALF_WIDTH;
            if in_muzzle || in_lead {
                intent.weapons.cannon = false;
            }
        }
        if !intent.weapons.laser && !intent.weapons.cannon {
            break;
        }
    }
}

#[cfg(test)]
mod tests;
