//! A tank's guard: control that the game gives a tank, which runs inside the
//! game's own step. Every [`GUARD_PLAN_TICKS`] ticks a guard keeps or picks a
//! target among the opponents within [`GUARD_RANGE`] that it can fight from
//! where its tank stands, and aims at it by the shared cannon's [`Bracket`].
//! It holds the trigger once its tank has stood still for [`STILL_TICKS`] and
//! no round of its own is in flight, so it fires one round at a time. As each
//! round ends, the guard reads the round's record in the frame of the planet
//! the tank stands on, and the bracket learns from it. The guard begins
//! again, from the start elevation, whenever its target or its tank moves,
//! and once its tank settles if it began before then.
//!
//! A guard that can fight no opponent from where its settled tank stands
//! drives the tank a little way: toward a target out of reach or blocked,
//! away from one too close, or toward the nearest opponent the tank tells but
//! doesn't see. It stops a unit past where it could first fight, and drives
//! the tank no farther than [`LEASH`] from its post, where the tank first
//! settled under the guard, nor farther than [`TRAVEL`] in all. It only ever
//! gives its tank a [`TankCommand`], the command a host gives a tank it
//! drives itself.

use std::f32::consts::{PI, TAU};

use engine_core::{Vec2, constants::GRAVITY};
use engine_rapier::cannon::{
    self, Barrel, Carriage,
    bracket::{Bracket, MAX_RAISED_ELEVATION, Outcome, RAISE},
};

use super::ballistics::{self, Descent};
use super::{
    MAX_OPPONENTS, Opponent, ShotBody, ShotOutcome, ShotStop, Sight, TankCommand, TankId, TankShot,
    TankShotId,
};
use crate::SpacewarsState;

/// How often a guard plans, in ticks. Between plans its tank keeps the command
/// the guard last gave it.
pub const GUARD_PLAN_TICKS: u64 = 6;
/// How far from its barrel's pivot a guard looks for opponents.
pub const GUARD_RANGE: f32 = 120.0;
/// The most a tank's chassis may move against the ground under it, in units
/// a second, and still count as standing still.
pub const STILL_SPEED: f32 = 0.5;
/// The most a tank's chassis may turn against the planet, in radians a
/// second, and still count as standing still.
pub const STILL_SPIN: f32 = 0.2;
/// How long a tank stands still before its guard fires, in ticks.
pub const STILL_TICKS: u64 = 30;
/// The elevation a guard aims at a new target from, as Scorched's CPUs do.
pub const START_ELEVATION: f32 = 50.0_f32.to_radians();
/// How far from its center of mass a tank's hull, and the circles a blast
/// meets the tank as, reach: about 2.6. A rover's reach about as far, and a
/// pilot's on foot less.
const TANK_REACH: f32 = 2.7;
/// How far from its center of mass a ship's hull reaches: about 5.9 with its
/// wings closed, and 5.5 with them open. A pod's reaches less.
const SHIP_REACH: f32 = 6.0;
/// How long after its tank last saw its target a guard keeps the target, in
/// ticks, holding its fire, before it takes another.
pub const RETAIN_TICKS: u64 = 30;
/// How far along the ground a guard drives its tank from its post, the point
/// where the tank first settled under the guard, in the turning frame of the
/// tank's planet.
pub const LEASH: f32 = 12.0;
/// How far a guard drives its tank in all. Its post and its moves stay with
/// it whatever it targets.
pub const TRAVEL: f32 = 30.0;
/// How many moves a guard makes in all.
pub const MOVES: u32 = 8;
/// How long a guard's move lasts at most, in ticks.
pub const MOVE_TICKS: u64 = 240;
/// How near the barrel's pivot an opponent's center of mass must be for a
/// guard to drive its tank for it.
pub const PURSUIT_RANGE: f32 = 40.0;
/// How far a guard drives its tank on past where it could first fight, so
/// that a tank that creeps once it stops stands clear of the edge of reach.
const REACH_MARGIN: f32 = 1.0;
/// How far along the ground a guard's tank must move in each span of
/// [`STILL_TICKS`] of a move, counted from its start, for the move to go on.
const HEADWAY: f32 = 0.25;

// A guard plans more often than its cannon reloads, so it sees each round it
// fires before the cannon could fire another under the same command.
const _: () = assert!(GUARD_PLAN_TICKS < cannon::RELOAD_TICKS);

/// How close a round that harms its target must have come to the target's
/// center of mass, at its closest in flight, to count as a hit.
const HIT_DISTANCE: f32 = 2.5;
/// How far along the ground from its target a round may end and show nothing
/// of its power.
const NEAR: f32 = 1.5;
/// How far short of its target a round must end, and how far above the
/// target's height, to show that something stood in its arc.
const BLOCKED_SHORT: f32 = 2.0;

/// Why a guard holds its tank's fire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardHold {
    /// It sees no opponent within its range.
    NoTarget,
    /// Its tank no longer sees its target, which it keeps for a while, since
    /// the target may come back into sight.
    Hidden,
    /// Its tank hasn't stood still for long enough.
    Moving,
    /// It drives its tank where it may fight: toward its target, or away from
    /// a target too close.
    Driving,
    /// A round it fired is in flight.
    RoundInFlight,
    /// A friend of its tank stands within the target's [`friend_clearance`],
    /// where a round that strikes the target could harm the friend too.
    FriendNear,
    /// Even the least power that brings a round down at its target's height
    /// carries the round more than 1.5 past it: at the guard's elevation, as
    /// the guard reckons, or with the barrel as high as a guard raises it, as
    /// a round at the least power showed.
    TooClose,
    /// At the guard's elevation, no power the cannon has brings a round down
    /// at its target before the round expires. The guard aims from the start
    /// elevation, and raises the barrel only for a target too close or for
    /// what its rounds show.
    OutOfReach,
    /// Two rounds in a row met something in their arcs with the barrel as
    /// high as a guard raises it, so the guard holds its fire at its target
    /// while the target and the tank keep their places.
    Blocked,
}

/// Why a guard's move ended, or why it made none that it would have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardHalt {
    /// Its tank had driven a unit on from where the guard could first fight
    /// an opponent, and the guard could fight one still.
    Arrived,
    /// Its tank found no safe ground ahead to drive on at two of the guard's
    /// plans in a row, or moved less than a quarter unit along the ground in
    /// as long as it takes to settle, counted from the move's start.
    Route,
    /// Its tank stood as far from its post as a guard drives it.
    Leash,
    /// The move had lasted as long as one may.
    Deadline,
    /// It had driven as far, or made as many moves, as a guard may.
    Exhausted,
    /// The opponent it drove for was no longer one its tank tells within
    /// [`PURSUIT_RANGE`], or no longer stood the way the move went, or its
    /// tank stood on another planet than its post.
    Lost,
}

/// How near a friend of a guard's tank may stand to `target`, center of mass
/// to center of mass, before the guard holds its fire at the target. A round
/// that strikes the target bursts within a round's radius of its hull, and
/// the blast reaches 5 from there, so a friend this far off is beyond it. It
/// reckons the friend a tank, as the friends of a government's tank are.
pub fn friend_clearance(target: ShotBody) -> f32 {
    let reach = match target {
        ShotBody::Ship(_) => SHIP_REACH,
        _ => TANK_REACH,
    };
    cannon::BLAST.radius + cannon::ROUND_RADIUS + reach + TANK_REACH
}

/// What a guard took from a round of its own as the round ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardLesson {
    /// What the round showed of its power.
    Learned(Outcome),
    /// The round was fired at another target, from another place or at
    /// another elevation, or its target moved before it ended, so it showed
    /// nothing of the power now.
    Stale,
}

/// What a tank's guard is doing, as of its last plan.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GuardObservation {
    pub target: Option<ShotBody>,
    /// Why the guard holds its fire, if it does.
    pub hold: Option<GuardHold>,
    /// The elevation and power it aims with.
    pub elevation: f32,
    pub power: f32,
    /// Whether the last round it learned from, since it last began, struck
    /// its target.
    pub confident: bool,
    /// Its round in flight.
    pub pending: Option<TankShotId>,
    /// What it took from the last of its rounds to end.
    pub last: Option<GuardLesson>,
    /// How many of its tank's rounds it has seen fired, how many it has
    /// learned from, and how many times it has planned.
    pub fired: u32,
    pub learned: u32,
    pub plans: u32,
    /// The way it drives its tank, if it does: 1 clockwise round the planet,
    /// as a barrel facing 1 points, and -1 the other way.
    pub drive: Option<f32>,
    /// Why its last move ended, or why it made none that it would have.
    pub halt: Option<GuardHalt>,
    /// How far along the ground its tank stood from its post at its last
    /// plan on the post's planet, clockwise as a barrel facing 1 points.
    pub from_post: f32,
    /// How far it has driven its tank, and how many moves it has made.
    pub travel: f32,
    pub moves: u32,
}

/// A tank's guard.
#[derive(Debug, Clone)]
pub(super) struct Guard {
    target: Option<ShotBody>,
    bracket: Bracket,
    geometry: Option<Geometry>,
    /// Whether the tank had settled as the guard began its geometry.
    began_settled: bool,
    /// The elevation the guard began its geometry at. Only rounds raise the
    /// barrel above it.
    began_at: f32,
    /// The targets the guard holds its fire at while they and the tank keep
    /// their places, since it can't serve them from there: at most one entry
    /// for each opponent its tank tells.
    spent: Vec<Spent>,
    /// Whether the last round the guard learned from in this geometry met
    /// something with the barrel as high as a guard raises it.
    blocked_high: bool,
    /// How the guard reckoned the fall of a round fired at its last plan that
    /// held the trigger.
    aimed: Option<Fall>,
    /// The guard's round in flight, and how the guard reckoned its fall.
    pending: Option<(TankShotId, Fall)>,
    /// The newest of its tank's shots that the guard has seen.
    seen: Option<TankShotId>,
    /// The last opponent the guard chose that its tank saw, and the tick of
    /// the plan at which it saw it.
    sighted: Option<(ShotBody, u64)>,
    /// The tick from which the tank has stood still, while it does.
    still_since: Option<u64>,
    hold: Option<GuardHold>,
    last: Option<GuardLesson>,
    fired: u32,
    learned: u32,
    plans: u32,
    /// Where the tank first settled under the guard: its planet, and its
    /// center of mass in the planet's turning frame.
    post: Option<(usize, Vec2)>,
    from_post: f32,
    /// The move the guard is making, if it is.
    drive: Option<Drive>,
    halt: Option<GuardHalt>,
    /// The way a move last found no safe ground ahead, and where the tank
    /// stood then. The guard begins no move that way until the tank stands a
    /// unit from there.
    barred: Option<(f32, Vec2)>,
    travel: f32,
    moves: u32,
}

/// The frame of the planet a tank stands on, as a guard plans.
#[derive(Debug, Clone, Copy)]
struct Frame {
    /// The planet's index among the world's planets.
    planet: usize,
    center: Vec2,
    velocity: Vec2,
    /// How far the planet has turned, in radians.
    angle: f32,
    /// How fast it turns, in radians a second.
    spin: f32,
    /// The planet's pull, as gravity's inverse square: the pull at a
    /// distance from its center, times the distance squared.
    mu: f32,
}

impl Frame {
    /// The frame of the planet whose surface is nearest a chassis at
    /// `position`, with the planet's own pull, as the world's gravity draws
    /// it from outside the planet. The sun's pull and other planets' are left
    /// to the bracket. None without a planet, or while the `gravity` the
    /// chassis felt doesn't pull it toward the planet.
    fn read(state: &SpacewarsState, position: Vec2, gravity: Vec2) -> Option<Self> {
        let surface =
            |planet: &crate::PlanetState| planet.position.distance_to(position) - planet.radius;
        let (index, planet) = state
            .planets
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| surface(a).total_cmp(&surface(b)))?;
        let motion = state
            .physics
            .world
            .motion(state.physics.planet_body(index))?;
        // Each step, the world's gravity changes a body's velocity by GRAVITY
        // times the planet's mass over the distance squared.
        let mu = GRAVITY * planet.mass / state.config.delta_time();
        let pulled = gravity.dot(position - motion.position) < 0.0;
        (pulled && mu.is_finite() && mu > 0.0).then_some(Self {
            planet: index,
            center: motion.position,
            velocity: motion.linear_velocity,
            angle: motion.angle,
            spin: motion.angular_velocity,
            mu,
        })
    }

    /// `point` in the planet's turning frame: from its center, turned back
    /// by how far the planet has turned.
    fn point(self, point: Vec2) -> Vec2 {
        (point - self.center).rotate_radians(-self.angle)
    }

    /// `vector` in the axes of the planet's turning frame.
    fn vector(self, vector: Vec2) -> Vec2 {
        vector.rotate_radians(-self.angle)
    }

    /// The frame as it stood `since` seconds before: the planet's center and
    /// turn taken back along its motion. A guard looks back only a few ticks,
    /// too few for the planet's motion to change.
    fn back(self, since: f32) -> Self {
        Self {
            center: self.center - self.velocity * since,
            angle: self.angle - self.spin * since,
            ..self
        }
    }

    /// The velocity the planet carries a point at, at world `point`.
    fn ground_velocity(self, point: Vec2) -> Vec2 {
        let offset = point - self.center;
        self.velocity + Vec2::new(-offset.y, offset.x) * self.spin
    }
}

/// Where a guard fires from and at, in the turning frame of its tank's
/// planet.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Geometry {
    pivot: Vec2,
    up: Vec2,
    target: Vec2,
}

impl Geometry {
    /// Whether rounds fired in `other` tell of this geometry: neither the
    /// pivot nor the target has moved a unit, and the up hasn't turned 8°, as
    /// Scorched's CPUs judge their own geometry.
    fn matches(self, other: Self) -> bool {
        self.pivot.distance_to(other.pivot) <= 1.0
            && self.target.distance_to(other.target) <= 1.0
            && self.up.dot(other.up) >= 8.0_f32.to_radians().cos()
    }

    /// The side of the tank's up that the target is on: 1 for the side
    /// clockwise of it, and -1 for the other.
    fn facing(self) -> f32 {
        let across = Vec2::new(self.up.y, -self.up.x);
        if (self.target - self.pivot).dot(across) >= 0.0 {
            1.0
        } else {
            -1.0
        }
    }
}

/// How the planet's pull would bring a guard's rounds down, from one firing
/// geometry.
#[derive(Debug, Clone, Copy)]
struct Fall {
    geometry: Geometry,
    /// The velocity the hull carries the pivot at, against the planet's
    /// center, in the axes of the planet's turning frame.
    carried: Vec2,
    spin: f32,
    mu: f32,
}

/// What power reaches a target at an elevation.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Reach {
    Power(f32),
    /// Even the least power that brings a round down at the target's height
    /// carries it more than 1.5 past.
    TooClose,
    /// No power brings a round down at it before the round expires.
    TooFar,
}

/// `angle` wrapped into (-π, π].
fn wrap(angle: f32) -> f32 {
    let wrapped = angle.rem_euclid(TAU);
    if wrapped > PI { wrapped - TAU } else { wrapped }
}

/// How far along the ground `to` stands from `from`, two points in a planet's
/// turning frame: the way a barrel facing 1 points, at `from`'s distance from
/// the planet's center.
fn along(from: Vec2, to: Vec2) -> f32 {
    -wrap(to.y.atan2(to.x) - from.y.atan2(from.x)) * from.length()
}

impl Fall {
    /// How far past the target, in radians about the planet's center, a
    /// round fired at `elevation` with `power` comes down to the target's
    /// height, with the target turning as the planet does. Negative short of
    /// it, without end if the round never rises to the target's height, and
    /// infinite if the round never comes down before it expires.
    fn overshoot(self, elevation: f32, power: f32) -> f32 {
        let geometry = self.geometry;
        let facing = geometry.facing();
        let direction = cannon::direction(elevation, facing, geometry.up);
        let muzzle = geometry.pivot + direction * cannon::BARREL_LENGTH;
        let velocity = direction * power + self.carried;
        let radius = geometry.target.length();
        let lifetime = cannon::ROUND_LIFETIME_TICKS as f32 / 60.0;
        let (sweep, time) = match ballistics::descent(muzzle, velocity, self.mu, radius) {
            Descent::Lands { sweep, time } if time <= lifetime => (sweep, time),
            Descent::Below => return f32::NEG_INFINITY,
            // A round that would come down only after it expires flies too
            // far, as one that never comes down does.
            Descent::Lands { .. } | Descent::Above => return f32::INFINITY,
        };
        // The target's angle round from the muzzle's. The sweep stays
        // unwrapped, so the overshoot grows on with the power even for a
        // round that would come down more than halfway round.
        let target = wrap(geometry.target.y.atan2(geometry.target.x) - muzzle.y.atan2(muzzle.x));
        // Facing 1 is clockwise of up, which turns the angle down.
        -facing * (sweep - self.spin * time - target)
    }

    /// The power that reaches the target at `elevation`.
    fn reach(self, elevation: f32) -> Reach {
        let over = |power| self.overshoot(elevation, power);
        let (mut short, mut long) = (cannon::MIN_POWER, cannon::MAX_POWER);
        let radius = self.geometry.target.length();
        // The least power reaches a target it comes down within NEAR of, as
        // a bisected power does.
        let least = over(short);
        if least >= 0.0 {
            return if least * radius > NEAR {
                Reach::TooClose
            } else {
                Reach::Power(short)
            };
        }
        if over(long) < 0.0 {
            return Reach::TooFar;
        }
        for _ in 0..24 {
            let mid = 0.5 * (short + long);
            if over(mid) < 0.0 {
                short = mid;
            } else {
                long = mid;
            }
        }
        // Past the last power that comes down short, a round may only expire,
        // or, at a target higher than the least power's arc rises, first
        // reach the target's height already past it.
        let past = over(long);
        if !past.is_finite() {
            Reach::TooFar
        } else if past * radius > NEAR {
            Reach::TooClose
        } else {
            Reach::Power(long)
        }
    }

    /// The rough power for `elevation`, as the bracket scales it: the power
    /// that reaches, or else the nearest the cannon has.
    fn rough(self, elevation: f32) -> f32 {
        match self.reach(elevation) {
            Reach::Power(power) => power,
            Reach::TooClose => cannon::MIN_POWER,
            Reach::TooFar => cannon::MAX_POWER,
        }
    }

    /// The elevation a guard begins a geometry at, and how its rounds reach
    /// the target from there: the start elevation, raised [`RAISE`] at a time
    /// up to the highest a guard raises the barrel, while the target is too
    /// close.
    fn begin(self) -> (f32, Reach) {
        let mut elevation = START_ELEVATION;
        let mut reach = self.reach(elevation);
        while reach == Reach::TooClose && elevation < MAX_RAISED_ELEVATION {
            elevation = (elevation + RAISE).min(MAX_RAISED_ELEVATION);
            reach = self.reach(elevation);
        }
        (elevation, reach)
    }
}

/// What the record of `shot`, fired by tank `tank` at `target` facing
/// `facing`, shows of the round's power, about the planet's `center`. A guard
/// reads a round's record within a few ticks of its end, and reads where the
/// round ended and where its target was about the same center, so the
/// planet's motion since moves both alike.
fn assess(shot: &TankShot, tank: TankId, target: ShotBody, facing: f32, center: Vec2) -> Outcome {
    if shot.launch.blocked {
        return Outcome::Blocked;
    }
    let Some(end) = &shot.end else {
        return Outcome::Unclear;
    };
    let harm = |body| {
        end.harm
            .iter()
            .find(|harm| harm.body == body)
            .map_or(0.0, |harm| harm.health)
    };
    if harm(ShotBody::Tank(tank)) > harm(target) {
        return Outcome::Blocked;
    }
    let close = shot
        .flight
        .closest
        .is_some_and(|closest| closest.distance <= HIT_DISTANCE);
    if harm(target) > 0.0 && close {
        return Outcome::Hit;
    }
    match end.outcome {
        ShotOutcome::Expired => return Outcome::Long,
        // The ground, or a tank, stays where a round met it and tells where
        // the round came down. A round that met another round, or a body that
        // moves on, met it by chance. The record names a piece of terrain that
        // broke off as the ground too, so a round that met one in flight can
        // mislead the guard.
        ShotOutcome::Burst {
            on: Some(ShotStop::Ground | ShotStop::Body(ShotBody::Tank(_))),
        } => {}
        ShotOutcome::Burst { .. } | ShotOutcome::Removed => return Outcome::Unclear,
    }
    let Some(aim) = shot.flight.target else {
        return Outcome::Unclear;
    };
    let (ended, aim) = (end.position - center, aim.position - center);
    let radius = aim.length();
    let along = -facing * wrap(ended.y.atan2(ended.x) - aim.y.atan2(aim.x)) * radius;
    if along < -BLOCKED_SHORT && ended.length() - radius > NEAR {
        Outcome::Blocked
    } else if along < -NEAR {
        Outcome::Short
    } else if along > NEAR {
        Outcome::Long
    } else {
        Outcome::Unclear
    }
}

/// An opponent a guard chose to fight, as it plans.
#[derive(Debug, Clone, Copy)]
struct Choice {
    body: ShotBody,
    /// Where its center of mass is.
    position: Vec2,
    /// Why the guard holds its fire at it, whatever its rounds would do.
    hold: Option<GuardHold>,
}

/// A target that the guard can't serve from where its tank stands: its rounds
/// showed so with the barrel as high as a guard raises it, or raised the
/// barrel past where the reckoning reaches the target.
#[derive(Debug, Clone, Copy)]
struct Spent {
    body: ShotBody,
    /// The geometry the guard began, in which it found that it can't serve the
    /// target.
    geometry: Geometry,
    /// Why the guard holds its fire at the target.
    hold: GuardHold,
}

/// A move a guard makes: it drives its tank one way round its planet, toward
/// an opponent or away from it.
#[derive(Debug, Clone, Copy)]
struct Drive {
    /// The way the tank drives: 1 the way a barrel facing 1 points, and -1
    /// the other.
    way: f32,
    /// The opponent the guard drives for, and whether toward it.
    target: ShotBody,
    toward: bool,
    /// The tick the move began.
    since: u64,
    /// Where the tank stood at the guard's last plan, in its planet's
    /// turning frame.
    last: Vec2,
    /// Whether the tank found no safe ground ahead at the guard's last plan.
    blocked: bool,
    /// Where the tank stood at the first of the guard's plans in a row, up
    /// to its last, at which the guard could fight an opponent.
    reached: Option<Vec2>,
    /// The tick of the move's start or of the guard's last check of the
    /// tank's headway, and where the tank stood then, in its planet's turning
    /// frame.
    checked: (u64, Vec2),
}

impl Drive {
    /// A move for `target`, toward it in `geometry` or away from it as
    /// `toward` tells, that begins at `tick` with the tank `at` that point.
    fn new(target: ShotBody, geometry: Geometry, toward: bool, tick: u64, at: Vec2) -> Self {
        Self {
            way: Self::way(geometry, toward),
            target,
            toward,
            since: tick,
            last: at,
            blocked: false,
            reached: None,
            checked: (tick, at),
        }
    }

    /// The way a move toward its target goes in `geometry`, or away from it.
    fn way(geometry: Geometry, toward: bool) -> f32 {
        if toward {
            geometry.facing()
        } else {
            -geometry.facing()
        }
    }
}

/// Whether the target of `shot` had moved a unit over the ground, by the
/// time the round ended, from where it stood in the `geometry` the round was
/// fired in. `frame`, read at `tick`, tells where the planet stood and how it
/// had turned as the round ended, a few ticks before.
fn moved(shot: &TankShot, geometry: Geometry, frame: Frame, tick: u64) -> bool {
    let (Some(target), Some(end)) = (shot.flight.target, &shot.end) else {
        return false;
    };
    let since = tick.saturating_sub(end.tick) as f32 / 60.0;
    frame
        .back(since)
        .point(target.position)
        .distance_to(geometry.target)
        > 1.0
}

impl Guard {
    /// A guard that has seen its tank's shots up to `seen`.
    pub(super) fn new(seen: Option<TankShotId>) -> Self {
        Self {
            target: None,
            bracket: Bracket::new(START_ELEVATION, cannon::MIN_POWER),
            geometry: None,
            began_settled: false,
            began_at: START_ELEVATION,
            spent: Vec::new(),
            blocked_high: false,
            aimed: None,
            pending: None,
            seen,
            sighted: None,
            still_since: None,
            hold: Some(GuardHold::NoTarget),
            last: None,
            fired: 0,
            learned: 0,
            plans: 0,
            post: None,
            from_post: 0.0,
            drive: None,
            halt: None,
            barred: None,
            travel: 0.0,
            moves: 0,
        }
    }

    pub(super) fn observe(&self) -> GuardObservation {
        GuardObservation {
            target: self.target,
            hold: self.hold,
            elevation: self.bracket.elevation,
            power: self.bracket.power,
            confident: self.bracket.confident,
            pending: self.pending.map(|(id, _)| id),
            last: self.last,
            fired: self.fired,
            learned: self.learned,
            plans: self.plans,
            drive: self.drive.map(|drive| drive.way),
            halt: self.halt,
            from_post: self.from_post,
            travel: self.travel,
            moves: self.moves,
        }
    }

    /// Plans tank `id`'s next command. None while the world holds no body
    /// for the tank or its planet's pull isn't known yet.
    pub(super) fn plan(&mut self, state: &mut SpacewarsState, id: TankId) -> Option<TankCommand> {
        self.plans += 1;
        let tank = state.physics.tanks.actors.get(&id)?;
        let chassis = tank.assembly.bodies()[0];
        let blocked = tank.blocked;
        let world = &state.physics.world;
        let (motion, center) = (world.motion(chassis)?, world.center_of_mass(chassis)?);
        let frame = Frame::read(state, motion.position, tank.gravity[0])?;
        let up = tank.up(motion.angle);
        let pivot = Barrel::new(motion.position, motion.angle, up).pivot;
        let carried = Carriage::new(motion, center).velocity_at(pivot) - frame.velocity;
        let fall = |geometry| Fall {
            geometry,
            carried: frame.vector(carried),
            spin: frame.spin,
            mu: frame.mu,
        };

        let ground = frame.ground_velocity(center);
        let still = (motion.linear_velocity - ground).length() <= STILL_SPEED
            && (motion.angular_velocity - frame.spin).abs() <= STILL_SPIN;
        if still {
            self.still_since.get_or_insert(state.tick);
        } else {
            self.still_since = None;
        }
        let mut settled = self
            .still_since
            .is_some_and(|since| state.tick >= since + STILL_TICKS);

        self.follow(state, id, frame);

        // The guard takes its post where its tank first settles, and drives
        // the tank only on the planet of its post.
        let here = frame.point(center);
        if settled {
            self.post.get_or_insert((frame.planet, here));
        }
        let post = self.post.filter(|&(planet, _)| planet == frame.planet);
        let home = post.is_some();
        if let Some((_, post)) = post {
            self.from_post = along(post, here);
        }
        let aim = |position| Geometry {
            pivot: frame.point(pivot),
            up: frame.vector(up),
            target: frame.point(position),
        };
        // The guard reaches an opponent if the elevation it would begin at for
        // the opponent reaches it, with the tank at rest where it stands, so
        // that the ground under the barrel's pivot carries the round.
        let resting = frame.vector(frame.ground_velocity(pivot) - frame.velocity);
        let reaches = |geometry| {
            let fall = Fall {
                carried: resting,
                ..fall(geometry)
            };
            matches!(fall.begin().1, Reach::Power(_))
        };
        let opponents = state.tank_opponents(id, GUARD_RANGE);
        let choice = self.choose(state, id, &opponents, aim, reaches);
        // The tank sees every target the guard chooses but a hidden one.
        if let Some(choice) = choice.filter(|choice| choice.hold != Some(GuardHold::Hidden)) {
            self.sighted = Some((choice.body, state.tick));
        }

        if let Some(mut drive) = self.drive.take() {
            if home {
                self.travel += here.distance_to(drive.last);
            }
            drive.last = here;
            // The move goes on while the tank tells its target within pursuit
            // range, the way the move goes.
            let geometry = opponents
                .iter()
                .find(|opponent| {
                    opponent.body == drive.target && opponent.distance <= PURSUIT_RANGE
                })
                .map(|opponent| aim(opponent.motion.position))
                .filter(|&geometry| home && Drive::way(geometry, drive.toward) == drive.way);
            // The move drives on a unit past where the guard could first fight
            // an opponent.
            let fights =
                choice.is_some_and(|choice| choice.hold.is_none() && reaches(aim(choice.position)));
            drive.reached = if fights {
                drive.reached.or(Some(here))
            } else {
                None
            };
            let arrived = drive
                .reached
                .is_some_and(|at| at.distance_to(here) >= REACH_MARGIN);
            // The tank makes no headway if it moved less than a quarter unit
            // along the ground in as long as it takes to settle, however it
            // shakes where it stands.
            let (checked, from) = drive.checked;
            let due = state.tick >= checked + STILL_TICKS;
            let stalled = due && along(from, here).abs() < HEADWAY;
            if due {
                drive.checked = (state.tick, here);
            }
            let halt = match geometry {
                _ if arrived => GuardHalt::Arrived,
                None => GuardHalt::Lost,
                Some(_) if (blocked && drive.blocked) || stalled => GuardHalt::Route,
                Some(_) if self.from_post * drive.way >= LEASH => GuardHalt::Leash,
                Some(_) if self.travel >= TRAVEL => GuardHalt::Exhausted,
                Some(_) if state.tick >= drive.since + MOVE_TICKS => GuardHalt::Deadline,
                Some(geometry) => {
                    drive.blocked = blocked;
                    return Some(self.drive_on(drive, geometry));
                }
            };
            self.halt = Some(halt);
            if halt == GuardHalt::Route {
                self.barred = Some((drive.way, here));
            }
            // The tank settles again before the guard fires or makes another
            // move.
            self.still_since = self.still_since.map(|_| state.tick);
            settled = false;
        }

        let Some(choice) = choice else {
            self.target = None;
            self.geometry = None;
            self.hold = Some(GuardHold::NoTarget);
            // The guard drives toward the nearest opponent the tank tells,
            // which it doesn't see.
            if settled
                && self.pending.is_none()
                && let Some(nearest) = opponents.first()
            {
                let geometry = aim(nearest.motion.position);
                let drive = Drive::new(nearest.body, geometry, true, state.tick, here);
                if let Some(command) = self.set_out(drive, geometry, nearest.distance, home) {
                    return Some(command);
                }
            }
            return Some(TankCommand {
                brake: true,
                ..TankCommand::default()
            });
        };
        let target = choice.body;
        if self.target != Some(target) {
            self.target = Some(target);
            self.geometry = None;
        }
        let geometry = aim(choice.position);
        // Each geometry begins from the start elevation, and the barrel rises
        // as it begins only while the target is too close. So the barrel comes
        // down again once its target no longer needs it raised, and between
        // beginnings it moves only for what rounds show. The hull's motion as
        // the tank fires carries the round, so a geometry begun before the
        // tank settled begins again once it has.
        let resettled = settled && !self.began_settled;
        if resettled || self.geometry.is_none_or(|old| !old.matches(geometry)) {
            self.begin(fall(geometry), settled);
        }
        let mut reach = fall(geometry).reach(self.bracket.elevation);

        self.hold = if !settled {
            Some(GuardHold::Moving)
        } else if self.pending.is_some() {
            Some(GuardHold::RoundInFlight)
        } else if choice.hold.is_some() {
            choice.hold
        } else {
            // Only rounds raise the barrel above where the guard began it,
            // once they show that the elevations below don't serve.
            let raised = self.bracket.elevation > self.began_at;
            // A target that moves less than a unit can move to where no power
            // reaches it from the barrel as the guard began it. Then the guard
            // begins again if a new beginning reaches the target.
            let reached = matches!(reach, Reach::Power(_));
            if !raised && !reached && reaches(geometry) {
                self.begin(fall(geometry), settled);
                reach = fall(geometry).reach(self.bracket.elevation);
            }
            let hold = match reach {
                Reach::Power(_) => None,
                Reach::TooClose => Some(GuardHold::TooClose),
                Reach::TooFar => Some(GuardHold::OutOfReach),
            };
            // Rounds raised the barrel past where the reckoning reaches the
            // target, so the guard can't serve the target from here.
            if raised && let (Some(hold), Some(begun)) = (hold, self.geometry) {
                self.spend(target, begun, hold);
            }
            hold
        };
        // The guard drives toward a target out of reach or blocked, and away
        // from one too close.
        let toward = match self.hold {
            Some(GuardHold::OutOfReach | GuardHold::Blocked) => Some(true),
            Some(GuardHold::TooClose) => Some(false),
            _ => None,
        };
        if let Some(toward) = toward {
            let drive = Drive::new(target, geometry, toward, state.tick, here);
            let distance = pivot.distance_to(choice.position);
            if let Some(command) = self.set_out(drive, geometry, distance, home) {
                return Some(command);
            }
        }
        // A round fired now tells of the geometry the guard began, with the
        // hull's motion as the tank fires it.
        if self.hold.is_none() {
            self.aimed = self.geometry.map(fall);
        }
        Some(TankCommand {
            drive: 0.0,
            brake: true,
            elevation: self.bracket.elevation,
            facing: geometry.facing(),
            power: self.bracket.power,
            fire: self.hold.is_none(),
            target: Some(target),
        })
    }

    /// Follows tank `id`'s shots: takes the newest it hasn't seen for the
    /// round it fired, and learns from that round once it ends. A round fired
    /// in the geometry the guard last began for, at the bracket's elevation,
    /// at a target that kept its place on the ground, shows the bracket of
    /// its power, against the fall the guard reckoned as it fired the round.
    /// Any other is stale.
    fn follow(&mut self, state: &SpacewarsState, id: TankId, frame: Frame) {
        let newest = state.tank_shots(id).map(|shot| shot.id).max();
        if newest > self.seen {
            self.seen = newest;
            if let (Some(shot), Some(aimed)) = (newest, self.aimed) {
                self.pending = Some((shot, aimed));
                self.fired += 1;
            }
        }
        let Some((shot_id, aimed)) = self.pending else {
            return;
        };
        let fired_in = aimed.geometry;
        let Some(shot) = state.tank_shots(id).find(|shot| shot.id == shot_id) else {
            self.pending = None;
            return;
        };
        if shot.end.is_none() {
            return;
        }
        self.pending = None;
        let current = self.geometry == Some(fired_in)
            && self.bracket.fired_at(shot.launch.elevation)
            && !moved(shot, fired_in, frame, state.tick);
        let Some(target) = shot.target.filter(|_| current) else {
            self.bracket.confident = false;
            self.last = Some(GuardLesson::Stale);
            return;
        };
        let outcome = assess(shot, id, target, fired_in.facing(), frame.center);
        // The round carried the hull's motion as the tank fired it, not as the
        // guard reads it, so it tells of the power against the fall reckoned
        // then.
        let rough = |elevation| aimed.rough(elevation);
        let highest = self.bracket.elevation >= MAX_RAISED_ELEVATION;
        self.bracket
            .learn(outcome, shot.launch.power, rough, cannon::MAX_POWER);
        // The bracket raises the barrel after a round that met something. It
        // keeps its power within the cannon's, so a round at the least power
        // that passed the target would only come again, and the barrel rises
        // for that too. With the barrel as high as it rises, such a round
        // spends the target, holding the guard's fire at it rather than firing
        // the same round again, and so do two in a row that met something,
        // since one may have met something only in passing.
        let least_long = outcome == Outcome::Long && shot.launch.power <= cannon::MIN_POWER;
        let blocked_high = highest && outcome == Outcome::Blocked;
        let spent = if blocked_high && self.blocked_high {
            Some(GuardHold::Blocked)
        } else if highest && least_long {
            Some(GuardHold::TooClose)
        } else {
            None
        };
        if let Some(hold) = spent {
            self.spend(target, fired_in, hold);
        } else if least_long {
            self.bracket.elevation = (self.bracket.elevation + RAISE).min(MAX_RAISED_ELEVATION);
            self.bracket.restart(rough, cannon::MAX_POWER);
        }
        self.blocked_high = blocked_high;
        self.learned += 1;
        self.last = Some(GuardLesson::Learned(outcome));
    }

    /// Begins the geometry `fall` comes down in: aims from the start
    /// elevation, raised while the target is too close, and brackets the
    /// power afresh. `settled` tells whether the tank has settled.
    fn begin(&mut self, fall: Fall, settled: bool) {
        self.geometry = Some(fall.geometry);
        self.began_settled = settled;
        self.blocked_high = false;
        self.bracket.elevation = fall.begin().0;
        self.began_at = self.bracket.elevation;
        let rough = |elevation| fall.rough(elevation);
        self.bracket.restart(rough, cannon::MAX_POWER);
    }

    /// Sets out on `drive`, with the barrel turned toward the move's target in
    /// `geometry`, whose center of mass stands `distance` from the barrel's
    /// pivot. The guard doesn't set out for a target beyond [`PURSUIT_RANGE`],
    /// nor while the tank stands on another planet than its post, which
    /// `home` tells, nor once it has made all its moves or driven as far as
    /// it may, nor while the tank stands within a unit of its leash the way
    /// the move goes, nor where a move that way found no safe ground. Then it
    /// notes why, but for a target beyond the pursuit range, and gives None.
    fn set_out(
        &mut self,
        drive: Drive,
        geometry: Geometry,
        distance: f32,
        home: bool,
    ) -> Option<TankCommand> {
        if distance > PURSUIT_RANGE {
            return None;
        }
        let barred = self
            .barred
            .is_some_and(|(way, at)| way == drive.way && at.distance_to(drive.last) < 1.0);
        let halt = if !home {
            Some(GuardHalt::Lost)
        } else if self.moves >= MOVES || self.travel >= TRAVEL {
            Some(GuardHalt::Exhausted)
        } else if self.from_post * drive.way > LEASH - 1.0 {
            Some(GuardHalt::Leash)
        } else if barred {
            Some(GuardHalt::Route)
        } else {
            None
        };
        if let Some(halt) = halt {
            self.halt = Some(halt);
            return None;
        }
        self.moves += 1;
        self.halt = None;
        Some(self.drive_on(drive, geometry))
    }

    /// Drives the tank on `drive`, with the barrel turned toward the move's
    /// target in `geometry`.
    fn drive_on(&mut self, drive: Drive, geometry: Geometry) -> TankCommand {
        self.drive = Some(drive);
        self.hold = Some(GuardHold::Driving);
        self.target = Some(drive.target);
        TankCommand {
            drive: drive.way,
            brake: false,
            elevation: self.bracket.elevation,
            facing: geometry.facing(),
            power: self.bracket.power,
            fire: false,
            target: Some(drive.target),
        }
    }

    /// Marks `body` spent in `geometry`, where the guard holds its fire at it
    /// for `hold`.
    fn spend(&mut self, body: ShotBody, geometry: Geometry, hold: GuardHold) {
        self.spent.retain(|spent| spent.body != body);
        self.spent.push(Spent {
            body,
            geometry,
            hold,
        });
    }

    /// The opponent the guard fights, of the `opponents` its tank tells. The
    /// guard prefers one its tank sees, that `reaches` in the geometry `aim`
    /// gives from where the tank stands, that isn't spent, and with no friend
    /// of the tank within its [`friend_clearance`]. Of those, it keeps its
    /// target, though another comes nearer, or else takes the nearest. It also
    /// keeps its target until the tank hasn't seen it for [`RETAIN_TICKS`].
    /// Failing all that, it fights its target or else the nearest opponent the
    /// tank sees, and holds its fire if a friend stands near or the opponent is
    /// spent. The tank looks along a sight line only to an opponent the guard
    /// would choose by it, and along each at most once.
    fn choose(
        &mut self,
        state: &mut SpacewarsState,
        id: TankId,
        opponents: &[Opponent],
        aim: impl Fn(Vec2) -> Geometry,
        reaches: impl Fn(Geometry) -> bool,
    ) -> Option<Choice> {
        // A target stays spent while it and the tank keep their places.
        self.spent.retain(|spent| {
            opponents.iter().any(|opponent| {
                let geometry = aim(opponent.motion.position);
                opponent.body == spent.body && spent.geometry.matches(geometry)
            })
        });
        let spent = |n: usize| {
            let body = opponents[n].body;
            let spent = self.spent.iter().find(|spent| spent.body == body);
            spent.map(|spent| spent.hold)
        };
        let friend_near = |state: &SpacewarsState, n: usize| {
            let opponent = &opponents[n];
            let clearance = friend_clearance(opponent.body);
            let position = opponent.motion.position;
            state.tank_friend_near(id, position, clearance).is_some()
        };
        let kept = self.target.and_then(|target| {
            opponents
                .iter()
                .position(|opponent| opponent.body == target)
        });
        let open: Vec<bool> = (0..opponents.len())
            .map(|n| {
                let geometry = aim(opponents[n].motion.position);
                spent(n).is_none() && reaches(geometry) && !friend_near(state, n)
            })
            .collect();
        let mut sight = [None; MAX_OPPONENTS];
        let mut sees = |state: &mut SpacewarsState, n: usize| {
            *sight[n].get_or_insert_with(|| {
                state.tank_sight(id, opponents[n].body) == Some(Sight::Clear)
            })
        };
        let choice = |n: usize, hold| Choice {
            body: opponents[n].body,
            position: opponents[n].motion.position,
            hold,
        };
        if let Some(n) = kept {
            if sees(state, n) {
                if open[n] {
                    return Some(choice(n, None));
                }
            } else if self.sighted.is_some_and(|(body, at)| {
                body == opponents[n].body && state.tick < at + RETAIN_TICKS
            }) {
                return Some(choice(n, Some(GuardHold::Hidden)));
            }
        }
        if let Some(n) = (0..opponents.len()).find(|&n| open[n] && sees(state, n)) {
            return Some(choice(n, None));
        }
        let order = kept
            .into_iter()
            .chain((0..opponents.len()).filter(|&n| Some(n) != kept));
        for n in order {
            if sees(state, n) {
                let near = friend_near(state, n).then_some(GuardHold::FriendNear);
                return Some(choice(n, near.or(spent(n))));
            }
        }
        None
    }
}

impl SpacewarsState {
    /// Gives tank `id` a guard, which commands the tank from its first plan
    /// on: within [`GUARD_PLAN_TICKS`] steps, once the tank has felt its
    /// planet's pull. A guard the tank had begins again. False if there is no
    /// such tank. Guards are meant for the tanks of one side: two guards that
    /// face each other fire along nearly the same arc, so their rounds meet
    /// in the air and neither strikes the other.
    pub fn guard_tank(&mut self, id: TankId) -> bool {
        let seen = self.tank_shots(id).map(|shot| shot.id).max();
        let Some(tank) = self.physics.tanks.actors.get_mut(&id) else {
            return false;
        };
        tank.guard = Some(Box::new(Guard::new(seen)));
        true
    }

    /// What tank `id`'s guard is doing, if the tank has one.
    pub fn tank_guard(&self, id: TankId) -> Option<GuardObservation> {
        let guard = self.physics.tanks.actors.get(&id)?.guard.as_ref()?;
        Some(guard.observe())
    }

    /// Lets each guard whose turn it is plan its tank's command, in id order.
    /// A guard plans on the ticks whose remainder by [`GUARD_PLAN_TICKS`] is
    /// its tank id's, so guards of tanks whose ids differ by less than that
    /// plan on different ticks.
    pub(crate) fn guard_tanks(&mut self) {
        self.physics.tanks.work.guard_plans = 0;
        let due: Vec<TankId> = self
            .physics
            .tanks
            .actors
            .iter()
            .filter(|(id, tank)| {
                tank.guard.is_some() && self.tick % GUARD_PLAN_TICKS == id.0 % GUARD_PLAN_TICKS
            })
            .map(|(&id, _)| id)
            .collect();
        for id in due {
            let tank = self.physics.tanks.actors.get_mut(&id);
            let Some(mut guard) = tank.and_then(|tank| tank.guard.take()) else {
                continue;
            };
            let command = guard.plan(self, id);
            self.physics.tanks.work.guard_plans += 1;
            if let Some(tank) = self.physics.tanks.actors.get_mut(&id) {
                tank.guard = Some(guard);
            }
            if let Some(command) = command {
                self.command_tank(id, command);
            }
        }
    }
}

#[cfg(test)]
#[path = "tanks_guard_tests.rs"]
mod tests;
