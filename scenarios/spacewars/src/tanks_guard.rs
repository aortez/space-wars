//! A tank's guard: control that the game gives a tank, which runs inside the
//! game's own step. A guard fights from where its tank stands. Every
//! [`GUARD_PLAN_TICKS`] ticks it keeps or picks a target, the nearest
//! opponent it sees within [`GUARD_RANGE`], and aims at it by the shared
//! cannon's [`Bracket`]. It holds the trigger once its tank has stood still
//! for [`STILL_TICKS`] and no round of its own is in flight, so it fires one
//! round at a time. As each round ends, the guard reads the round's record in
//! the frame of the planet the tank stands on, and the bracket learns from
//! it. The guard begins again, from the start elevation, whenever its target
//! or its tank moves, and once its tank settles if it began before then. It
//! only ever gives its tank a [`TankCommand`], the command a host gives a tank
//! it drives itself.

use std::f32::consts::{PI, TAU};

use engine_core::{Vec2, constants::GRAVITY};
use engine_rapier::cannon::{
    self, Barrel, Carriage,
    bracket::{Bracket, MAX_RAISED_ELEVATION, Outcome, RAISE},
};

use super::ballistics::{self, Descent};
use super::{ShotBody, ShotOutcome, ShotStop, Sight, TankCommand, TankId, TankShot, TankShotId};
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
    /// Its tank hasn't stood still for long enough.
    Moving,
    /// A round it fired is in flight.
    RoundInFlight,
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
    /// high as a guard raises it, so the guard holds its fire until it begins
    /// again.
    Blocked,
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
}

/// A tank's guard.
#[derive(Debug, Clone)]
pub(super) struct Guard {
    target: Option<ShotBody>,
    bracket: Bracket,
    geometry: Option<Geometry>,
    /// Whether the tank had settled as the guard began its geometry.
    began_settled: bool,
    /// Why the guard holds its fire for the rest of this geometry, once a
    /// round has shown that the barrel would have to rise higher than a
    /// guard raises it.
    spent: Option<GuardHold>,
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
    /// The tick from which the tank has stood still, while it does.
    still_since: Option<u64>,
    hold: Option<GuardHold>,
    last: Option<GuardLesson>,
    fired: u32,
    learned: u32,
    plans: u32,
}

/// The frame of the planet a tank stands on, as a guard plans.
#[derive(Debug, Clone, Copy)]
struct Frame {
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
            spent: None,
            blocked_high: false,
            aimed: None,
            pending: None,
            seen,
            still_since: None,
            hold: Some(GuardHold::NoTarget),
            last: None,
            fired: 0,
            learned: 0,
            plans: 0,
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
        }
    }

    /// Plans tank `id`'s next command. None while the world holds no body
    /// for the tank or its planet's pull isn't known yet.
    pub(super) fn plan(&mut self, state: &mut SpacewarsState, id: TankId) -> Option<TankCommand> {
        self.plans += 1;
        let tank = state.physics.tanks.actors.get(&id)?;
        let chassis = tank.assembly.bodies()[0];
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
        let settled = self
            .still_since
            .is_some_and(|since| state.tick >= since + STILL_TICKS);

        self.follow(state, id, frame);

        let Some((target, position)) = self.choose(state, id) else {
            self.target = None;
            self.geometry = None;
            self.hold = Some(GuardHold::NoTarget);
            return Some(TankCommand {
                brake: true,
                ..TankCommand::default()
            });
        };
        if self.target != Some(target) {
            self.target = Some(target);
            self.geometry = None;
        }
        let geometry = Geometry {
            pivot: frame.point(pivot),
            up: frame.vector(up),
            target: frame.point(position),
        };
        let rough = |elevation| fall(geometry).rough(elevation);
        // Each geometry begins from the start elevation, and the barrel rises
        // as it begins only while the target is too close. So the barrel comes
        // down again once its target no longer needs it raised, and between
        // beginnings it moves only for what rounds show. The hull's motion as
        // the tank fires carries the round, so a geometry begun before the
        // tank settled begins again once it has.
        let resettled = settled && !self.began_settled;
        if resettled || self.geometry.is_none_or(|old| !old.matches(geometry)) {
            self.geometry = Some(geometry);
            self.began_settled = settled;
            self.spent = None;
            self.blocked_high = false;
            self.bracket.elevation = START_ELEVATION;
            self.bracket.restart(rough, cannon::MAX_POWER);
            while fall(geometry).reach(self.bracket.elevation) == Reach::TooClose
                && self.bracket.elevation < MAX_RAISED_ELEVATION
            {
                self.bracket.elevation = (self.bracket.elevation + RAISE).min(MAX_RAISED_ELEVATION);
                self.bracket.restart(rough, cannon::MAX_POWER);
            }
        }
        let reach = fall(geometry).reach(self.bracket.elevation);

        self.hold = if !settled {
            Some(GuardHold::Moving)
        } else if self.pending.is_some() {
            Some(GuardHold::RoundInFlight)
        } else if self.spent.is_some() {
            self.spent
        } else {
            match reach {
                Reach::Power(_) => None,
                Reach::TooClose => Some(GuardHold::TooClose),
                Reach::TooFar => Some(GuardHold::OutOfReach),
            }
        };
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
        // holds the guard's fire until it begins again, rather than firing the
        // same round again, and so do two in a row that met something, since
        // one may have met something only in passing.
        let least_long = outcome == Outcome::Long && shot.launch.power <= cannon::MIN_POWER;
        let blocked_high = highest && outcome == Outcome::Blocked;
        if blocked_high && self.blocked_high {
            self.spent = Some(GuardHold::Blocked);
        } else if highest && least_long {
            self.spent = Some(GuardHold::TooClose);
        } else if least_long {
            self.bracket.elevation = (self.bracket.elevation + RAISE).min(MAX_RAISED_ELEVATION);
            self.bracket.restart(rough, cannon::MAX_POWER);
        }
        self.blocked_high = blocked_high;
        self.learned += 1;
        self.last = Some(GuardLesson::Learned(outcome));
    }

    /// The target the guard fights, and where its center of mass is: the one
    /// it had while that still opposes its tank within range and the tank
    /// sees it, or else the nearest such opponent.
    fn choose(&self, state: &mut SpacewarsState, id: TankId) -> Option<(ShotBody, Vec2)> {
        let opponents = state.tank_opponents(id, GUARD_RANGE);
        let kept = self.target.and_then(|target| {
            opponents
                .iter()
                .position(|opponent| opponent.body == target)
        });
        let order = kept
            .into_iter()
            .chain((0..opponents.len()).filter(|&n| Some(n) != kept));
        for n in order {
            let opponent = opponents[n];
            if state.tank_sight(id, opponent.body) == Some(Sight::Clear) {
                return Some((opponent.body, opponent.motion.position));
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
