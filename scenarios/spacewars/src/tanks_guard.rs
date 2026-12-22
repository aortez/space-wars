//! A tank's guard: control that the game gives a tank, which runs inside the
//! game's own step. Every [`GUARD_PLAN_TICKS`] ticks a guard keeps or picks a
//! target among the opponents within [`GUARD_RANGE`] that it can fight from
//! where its tank stands, and aims at it by the shared cannon's [`Bracket`].
//! It holds the trigger once its tank has stood still for [`STILL_TICKS`] and
//! no round of its own is in flight, so it fires one round at a time. As each
//! round ends, the guard reads the round's record in the frame of the planet
//! the tank stands on, and the bracket learns from it. The guard begins
//! again, from the start elevation, whenever its target or its tank moves,
//! and once its tank settles if it began before then. It aims ahead of an
//! opponent that flies, where the opponent would stand once the round came
//! down if it moved on as it moves now. It seeks that point from where the
//! opponent stands, and aims there if it finds one that a round reaches,
//! within [`LEAD_LIMIT`] and no lower than the surface, or than the opponent if
//! it is lower already. Otherwise it aims where the opponent stands. It holds
//! its fire as too close where a round's blast would reach its own tank: where
//! the round strikes its target, which it can meet where the target stands or
//! where the guard aims ahead of it, where it meets another opponent on its
//! way out from the muzzle, or where it comes down if it meets nothing.
//!
//! A guard that can fight no opponent from where its settled tank stands
//! drives the tank a little way: toward a target out of reach or blocked,
//! away from one too close or from another opponent in its round's way, or
//! toward the nearest opponent the tank tells but doesn't see. It stops a
//! unit past where it could first fight, and drives the tank no farther than
//! [`LEASH`] from its post, where the tank first settled under the guard, nor
//! farther than [`TRAVEL`] in all. It only ever gives its tank a
//! [`TankCommand`], the command a host gives a tank it drives itself.

use std::f32::consts::{PI, TAU};

use engine_core::{Vec2, constants::GRAVITY};
use engine_rapier::cannon::{
    self, Barrel, Carriage,
    bracket::{Bracket, MAX_RAISED_ELEVATION, Outcome, RAISE},
};

use super::ballistics::{self, Descent};
use super::{
    MAX_OPPONENTS, MAX_TANKS, Opponent, ShotBody, ShotOutcome, ShotStop, Sight, TankCommand,
    TankId, TankLease, TankShot, TankShotId, Tanks,
};
use crate::SpacewarsState;

/// How often a guard plans, in ticks. Between plans its tank keeps the command
/// the guard last gave it.
pub const GUARD_PLAN_TICKS: u64 = 6;
/// The most guards that plan in one step. A world holds at most [`MAX_TANKS`]
/// tanks, and each guard takes a turn that the fewest others plan on, so the
/// cost of a step's plans is bounded.
pub const GUARD_PLANS_PER_STEP: usize = MAX_TANKS.div_ceil(GUARD_PLAN_TICKS as usize);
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
/// How far a guard aims ahead of an opponent that flies: where the opponent
/// would stand once the round came down to it, if it moved on as it moves
/// now. For one that would move farther while the round flew, the guard aims
/// where it stands. A ship flying 3 a second goes this far in the 10 seconds a
/// round lasts.
pub const LEAD_LIMIT: f32 = 30.0;
/// How near to where an opponent that flies would stand as a round came down a
/// guard's aim ahead of the opponent must come.
const LEAD_ERROR: f32 = 0.5;
/// How many rounds a guard reckons at most, after the one to where an opponent
/// that flies stands, as it seeks where to aim ahead of the opponent.
const LEAD_STEPS: usize = 8;
/// Allow room around ground units. A tank reaches 2.13 m at full extension,
/// leaving a margin for a guard to move while its round flies.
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
/// Start braking one plan before the leash. The wheels can carry the tank
/// this much farther by the next plan even before the brakes take hold.
const LEASH_MARGIN: f32 = engine_rapier::tank::DRIVE_SPEED * GUARD_PLAN_TICKS as f32 / 60.0;
/// Five seconds at stock speed lets a guard reach its leash from rest.
pub const MOVE_TICKS: u64 = 300;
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
    /// a target too close or from another opponent in its round's way.
    Driving,
    /// A round it fired is in flight.
    RoundInFlight,
    /// A friend of its tank stands within the target's [`friend_clearance`]
    /// of the target, or of where the guard aims ahead of it, where a round
    /// that strikes the target could harm the friend too.
    FriendNear,
    /// Even the least power that brings a round down at its target's height
    /// carries the round more than 1.5 past it: at the guard's elevation, as
    /// the guard reckons, or with the barrel as high as a guard raises it, as
    /// a round at the least power showed. Or the round the guard would fire
    /// would burst within its blast's reach of the guard's own tank: where it
    /// struck the target, where it met another opponent on its way out from
    /// the muzzle, or where it came down if it met nothing.
    TooClose,
    /// At the guard's elevation, no power the cannon has brings a round down
    /// at its target before the round expires. The guard aims from the start
    /// elevation, and raises the barrel only for a target too close, to aim
    /// ahead of one that flies, or for what its rounds show.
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

/// Whether a body whose hull reaches `reach` from its center of mass, which
/// stands at `body` and moves at `body_velocity` against the ground, stands
/// near enough the tank whose center of mass stands at `tank` that a round on
/// its way out from the muzzle could meet it within [`MEET_TIME`], while the
/// round is still within [`GROUND_CLEARANCE`] of the tank.
fn may_meet_beside(tank: Vec2, body: Vec2, body_velocity: Vec2, reach: f32) -> bool {
    let meets = reach + cannon::ROUND_RADIUS;
    let reaches = GROUND_CLEARANCE + meets + body_velocity.length() * MEET_TIME;
    body.distance_to(tank) <= reaches
}

/// How near a friend of a guard's tank may stand to `target`, center of mass
/// to center of mass, before the guard holds its fire at the target. The guard
/// holds it too for a friend that near where it aims ahead of the target. A
/// round that strikes the target bursts within a round's radius of its hull,
/// and the blast reaches 5 from there, so a friend this far off is beyond it.
/// It reckons the friend a tank, as the friends of a government's tank are.
/// The guard's own tank stands no nearer than this to where the guard aims,
/// or the guard holds its fire as too close.
pub fn friend_clearance(target: ShotBody) -> f32 {
    cannon::BLAST.radius + cannon::ROUND_RADIUS + hull_reach(target) + TANK_REACH
}

/// How far the hull of `body` reaches from its center of mass, reckoned a
/// tank's for any but a ship.
fn hull_reach(body: ShotBody) -> f32 {
    match body {
        ShotBody::Ship(_) => SHIP_REACH,
        _ => TANK_REACH,
    }
}

/// How far from a guard's tank's center of mass a round that meets nothing
/// must come down to the tank's height, or the guard holds its fire as too
/// close. Such a round bursts within a round's radius of the ground, and the
/// blast reaches 5 from there, so the tank's hull stands beyond it: about 8.
const GROUND_CLEARANCE: f32 = cannon::BLAST.radius + cannon::ROUND_RADIUS + TANK_REACH;

/// How long a step a guard takes as it follows a round out from the muzzle,
/// to tell whether the round meets another body beside its tank, in seconds.
const MEET_STEP: f32 = 1.0 / 120.0;

/// How long a guard follows a round out from the muzzle, in seconds: far
/// longer than a round takes to fly beyond [`GROUND_CLEARANCE`] of the tank,
/// unless it comes down beside the tank.
const MEET_TIME: f32 = 1.0;

/// What a guard took from a round of its own as the round ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardLesson {
    /// What the round showed of its power.
    Learned(Outcome),
    /// The round was fired at another target, from another place or at
    /// another elevation, or its target stood more than a unit from where the
    /// round was aimed as it ended, so it showed nothing of the power now.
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
    /// How far ahead of its target it laid its aim at its last plan: 0 where
    /// it aimed at the target where it stood, and where it drove its tank or
    /// had no target.
    pub lead: f32,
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
    /// The guard plans on the steps whose tick leaves this remainder by
    /// [`GUARD_PLAN_TICKS`].
    turn: u64,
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
    lead: f32,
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
    radius: f32,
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
            radius: planet.radius,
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

    /// Where `point` of the planet's turning frame stands in the world.
    fn world(self, point: Vec2) -> Vec2 {
        self.center + point.rotate_radians(self.angle)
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
            && self.up.dot(other.up) >= libm::cosf(8.0_f32.to_radians())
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
    /// The planet's radius.
    radius: f32,
}

/// What power reaches a target at an elevation.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Reach {
    Power(f32),
    /// Even the least power that brings a round down at the target's height
    /// carries it more than 1.5 past: that power.
    TooClose(f32),
    /// No power brings a round down at it before the round expires.
    TooFar,
}

/// The elevations a guard begins a geometry at: [`START_ELEVATION`], raised
/// [`RAISE`] at a time up to the highest a guard raises the barrel.
fn elevations() -> impl Iterator<Item = f32> {
    let raised = |&elevation: &f32| {
        (elevation < MAX_RAISED_ELEVATION).then(|| (elevation + RAISE).min(MAX_RAISED_ELEVATION))
    };
    std::iter::successors(Some(START_ELEVATION), raised)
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
    -wrap(libm::atan2f(to.y, to.x) - libm::atan2f(from.y, from.x)) * from.length()
}

impl Fall {
    /// Where a round fired at `elevation` with `power` leaves the muzzle,
    /// from the planet's center, and its velocity against the center, both in
    /// the axes of the planet's turning frame.
    fn launch(self, elevation: f32, power: f32) -> (Vec2, Vec2) {
        let geometry = self.geometry;
        let direction = cannon::direction(elevation, geometry.facing(), geometry.up);
        let muzzle = geometry.pivot + direction * cannon::BARREL_LENGTH;
        (muzzle, direction * power + self.carried)
    }

    /// How far past the target, in radians about the planet's center, a
    /// round fired at `elevation` with `power` comes down to the target's
    /// height, with the target turning as the planet does. Negative short of
    /// it, without end if the round never rises to the target's height, and
    /// infinite if the round never comes down before it expires.
    fn overshoot(self, elevation: f32, power: f32) -> f32 {
        let geometry = self.geometry;
        let facing = geometry.facing();
        let (muzzle, velocity) = self.launch(elevation, power);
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
        let target = wrap(
            libm::atan2f(geometry.target.y, geometry.target.x) - libm::atan2f(muzzle.y, muzzle.x),
        );
        // Facing 1 is clockwise of up, which turns the angle down.
        -facing * (sweep - self.spin * time - target)
    }

    /// How long a round fired at `elevation` with `power` flies before it
    /// comes down to the target's height, in seconds, if it comes down.
    fn flight(self, elevation: f32, power: f32) -> Option<f32> {
        let (muzzle, velocity) = self.launch(elevation, power);
        let radius = self.geometry.target.length();
        match ballistics::descent(muzzle, velocity, self.mu, radius) {
            Descent::Lands { time, .. } => Some(time),
            Descent::Below | Descent::Above => None,
        }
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
                Reach::TooClose(short)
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
            Reach::TooClose(long)
        } else {
            Reach::Power(long)
        }
    }

    /// The rough power for `elevation`, as the bracket scales it: the power
    /// that reaches. For a target too close, it is the least power that brings
    /// a round down at the target's height, whose round comes down nearest the
    /// target, so a guard that holds its fire at a target too close begins
    /// from about the power that reaches it once it comes within reach by less
    /// than a unit. The least the cannon has may not rise to a target overhead
    /// at all. For a target too far, it is the most the cannon has.
    fn rough(self, elevation: f32) -> f32 {
        match self.reach(elevation) {
            Reach::Power(power) | Reach::TooClose(power) => power,
            Reach::TooFar => cannon::MAX_POWER,
        }
    }

    /// Where a round fired at `elevation` with `power` first comes down to
    /// `height` from the planet's center, in the planet's turning frame, if it
    /// does before it expires.
    fn lands(self, elevation: f32, power: f32, height: f32) -> Option<Vec2> {
        let (muzzle, velocity) = self.launch(elevation, power);
        let lifetime = cannon::ROUND_LIFETIME_TICKS as f32 / 60.0;
        match ballistics::descent(muzzle, velocity, self.mu, height) {
            // The ground turns on beneath the round as it flies.
            Descent::Lands { sweep, time } if time <= lifetime => {
                let below = muzzle.normalized() * height;
                Some(below.rotate_radians(sweep - self.spin * time))
            }
            _ => None,
        }
    }

    /// Whether the blast of a round fired at `elevation` with `power` spares
    /// the tank that fires it, whose center of mass stands at `tank`: where
    /// the round strikes the opponent it is fired at, and where it comes down
    /// to the tank's height if it meets nothing on its way. A round strikes
    /// the opponent clear of the tank where both the aim and `opponent`, where
    /// the opponent stands now, lie farther from the tank than `clearance`,
    /// since a round can meet an opponent that flies before the aim.
    fn spares(
        self,
        elevation: f32,
        power: f32,
        tank: Vec2,
        opponent: Vec2,
        clearance: f32,
    ) -> bool {
        let near = |point: Vec2| point.distance_to(tank) < clearance;
        if near(self.geometry.target) || near(opponent) {
            return false;
        }
        !self.comes_down_beside(elevation, power, tank)
    }

    /// Whether a round fired at `elevation` with `power` would come down to
    /// the height of the tank whose center of mass stands at `tank` within
    /// [`GROUND_CLEARANCE`] of it, if it met nothing on its way.
    fn comes_down_beside(self, elevation: f32, power: f32, tank: Vec2) -> bool {
        let landing = self.lands(elevation, power, tank.length());
        landing.is_some_and(|at| at.distance_to(tank) < GROUND_CLEARANCE)
    }

    /// Whether a round fired at `elevation` with `power` could meet a body
    /// whose hull reaches `reach` from its center of mass, which stands at
    /// `body` and moves at `body_velocity` against the ground, while the round
    /// is still within [`GROUND_CLEARANCE`] of the tank whose center of mass
    /// stands at `tank`, so that the round's blast would reach the tank. The
    /// round could meet the hull wherever it comes within the hull's reach,
    /// since the hull may turn about its center of mass as the round flies.
    /// The guard follows the round out from the muzzle a [`MEET_STEP`] at a
    /// time, for at most [`MEET_TIME`].
    fn meets_beside(
        self,
        elevation: f32,
        power: f32,
        tank: Vec2,
        body: Vec2,
        body_velocity: Vec2,
        reach: f32,
    ) -> bool {
        if !may_meet_beside(tank, body, body_velocity, reach) {
            return false;
        }
        let meets = reach + cannon::ROUND_RADIUS;
        let (mut position, mut velocity) = self.launch(elevation, power);
        let mut time = 0.0;
        while time < MEET_TIME {
            // The round flies on as the planet turns beneath it.
            let at = position.rotate_radians(-self.spin * time);
            if at.distance_to(tank) >= GROUND_CLEARANCE {
                return false;
            }
            if at.distance_to(body + body_velocity * time) < meets {
                return true;
            }
            velocity -= position * (self.mu / position.length().powi(3) * MEET_STEP);
            position += velocity * MEET_STEP;
            time += MEET_STEP;
        }
        false
    }

    /// This fall with its target moved on to where an opponent moving at
    /// `velocity` against the ground, in the axes of the planet's turning
    /// frame, would stand as a round fired at `elevation` came down there, and
    /// the power that takes the round there. The guard seeks how long that
    /// takes by the secant method, in at most [`LEAD_STEPS`] rounds after the
    /// one to the opponent where it stands. None unless it finds a round that
    /// reaches within [`LEAD_ERROR`] of where the opponent would stand as it
    /// came down, no farther than [`LEAD_LIMIT`] from where the opponent stands
    /// now, and no lower than the planet's surface, or than the opponent if it
    /// is lower already.
    fn lead(self, elevation: f32, velocity: Vec2) -> Option<(Self, f32)> {
        let speed = velocity.length();
        // This fall aimed where the opponent would stand after `time`, the
        // power that reaches there, and how long that round flies.
        let toward = |time: f32| {
            let mut aimed = self;
            aimed.geometry.target = self.geometry.target + velocity * time;
            let Reach::Power(power) = aimed.reach(elevation) else {
                return None;
            };
            Some((aimed, power, aimed.flight(elevation, power)?))
        };
        // The gap is how much longer the round to a point flies than the
        // opponent takes to get there.
        let longest = LEAD_LIMIT / speed;
        let (mut last, mut gap) = (0.0, toward(0.0)?.2);
        let mut time = gap.min(longest);
        for _ in 0..LEAD_STEPS {
            let Some((aimed, power, flight)) = toward(time) else {
                // No round reaches there, so the guard tries halfway back.
                time = 0.5 * (time + last);
                continue;
            };
            let next_gap = flight - time;
            if next_gap.abs() * speed <= LEAD_ERROR {
                let floor = self.radius.min(self.geometry.target.length());
                let above = aimed.geometry.target.length() >= floor;
                return above.then_some((aimed, power));
            }
            let next = time - next_gap * (time - last) / (next_gap - gap);
            let next = next.clamp(0.0, longest);
            // The search goes nowhere once the gap stays the same, or the next
            // time would be past the longest again.
            if next_gap == gap || next == time {
                break;
            }
            (last, gap, time) = (time, next_gap, next);
        }
        None
    }

    /// The elevation a guard begins at for a target where it stands, and how
    /// its rounds reach the target from there: the first of its [`elevations`]
    /// at which the target isn't too close, or else the highest.
    fn rise(self) -> (f32, Reach) {
        let mut tried = (START_ELEVATION, Reach::TooFar);
        for elevation in elevations() {
            tried = (elevation, self.reach(elevation));
            if !matches!(tried.1, Reach::TooClose(_)) {
                break;
            }
        }
        tried
    }

    /// This fall as a guard aims it at `elevation` at a target moving at
    /// `velocity` against the ground: ahead of the target, as [`Self::lead`]
    /// does, if it can, and otherwise at the target where it stands.
    fn ahead(self, elevation: f32, velocity: Vec2) -> Self {
        if velocity == Vec2::ZERO {
            return self;
        }
        self.lead(elevation, velocity)
            .map_or(self, |(aimed, _)| aimed)
    }

    /// The elevation a guard begins a geometry at for a target moving at
    /// `velocity` against the ground, the fall it aims in there, as
    /// [`Self::ahead`] aims it, and how its rounds reach there. For a target
    /// that flies, that is the first of its [`elevations`] at which it can aim
    /// ahead of the target. Failing one, and for one that stands still, it is
    /// the elevation [`Self::rise`] finds for the target where it stands.
    fn begin(self, velocity: Vec2) -> (f32, Self, Reach) {
        let leading = (velocity != Vec2::ZERO).then(|| {
            elevations().find_map(|elevation| {
                let (aimed, power) = self.lead(elevation, velocity)?;
                Some((elevation, aimed, Reach::Power(power)))
            })
        });
        leading.flatten().unwrap_or_else(|| {
            let (elevation, reach) = self.rise();
            (elevation, self, reach)
        })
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
    let along =
        -facing * wrap(libm::atan2f(ended.y, ended.x) - libm::atan2f(aim.y, aim.x)) * radius;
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
    /// How it moves against the ground, in the axes of the planet's turning
    /// frame, as the guard leads it: still for one that doesn't fly.
    velocity: Vec2,
    /// Why the guard holds its fire at it, whatever its rounds would do.
    hold: Option<GuardHold>,
}

/// A target that the guard can't serve from where its tank stands: its rounds
/// showed so with the barrel as high as a guard raises it, or raised the
/// barrel past where the reckoning reaches the target, or the power the
/// bracket gives would bring a round down beside the guard's own tank.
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

/// Whether the target of `shot` stood more than a unit from where the round
/// was aimed in `geometry`, the geometry it was fired in, by the time the
/// round ended: from where the target stood, or for one that flies, from
/// where the guard reckoned it would stand. `frame`, read at `tick`, tells
/// where the planet stood and how it had turned as the round ended, a few
/// ticks before.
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
    /// A guard that plans on `turn` and has seen its tank's shots up to
    /// `seen`.
    pub(super) fn new(turn: u64, seen: Option<TankShotId>) -> Self {
        Self {
            turn,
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
            lead: 0.0,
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

    /// Drops the move the guard is making, if it is, and forgets how long
    /// its tank has stood still, so that the tank settles again before the
    /// guard fires or moves it.
    pub(super) fn interrupt(&mut self) {
        self.drive = None;
        self.still_since = None;
    }

    pub(super) fn observe(&self) -> GuardObservation {
        GuardObservation {
            target: self.target,
            hold: self.hold,
            elevation: self.bracket.elevation,
            power: self.bracket.power,
            lead: self.lead,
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
        self.lead = 0.0;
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
            radius: frame.radius,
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
        // How an opponent moves against the ground.
        let moves = |opponent: &Opponent| {
            let motion = opponent.motion;
            frame.vector(motion.velocity - frame.ground_velocity(motion.position))
        };
        // The guard leads an opponent that flies by how it moves, and fights
        // others where they stand.
        let velocity = |opponent: &Opponent| match opponent.body {
            ShotBody::Ship(_) => moves(opponent),
            _ => Vec2::ZERO,
        };
        let opponents = state.tank_opponents(id, GUARD_RANGE);
        // A round bursts on what it meets first, so it harms the tank where it
        // would meet an opponent other than its target on its way out, within
        // a blast's reach of the tank. A ship may turn its hull as a round
        // passes it, so the guard takes each hull to fill its reach, which
        // bounds the hull however it turns. The tank may fire up to a plan
        // after the guard judges, so the guard gives each hull the room its
        // opponent moves in that time at its speed now. `in_the_way` tells the
        // first such opponent, and works out the `round` only once an opponent
        // stands near enough to meet it.
        let in_the_way = |round: &dyn Fn() -> (Fall, f32, f32), target| {
            let mut fired = None;
            let mut others = opponents.iter().filter(|opponent| opponent.body != target);
            others.find(|opponent| {
                let (at, moving) = (frame.point(opponent.motion.position), moves(opponent));
                let room = moving.length() * GUARD_PLAN_TICKS as f32 / 60.0;
                let reach = hull_reach(opponent.body) + room;
                if !may_meet_beside(here, at, moving, reach) {
                    return false;
                }
                let (fall, elevation, power) = *fired.get_or_insert_with(round);
                fall.meets_beside(elevation, power, here, at, moving, reach)
            })
        };
        // The guard reaches an opponent moving at a velocity if the elevation
        // it would begin at for the opponent reaches where it would aim, with
        // the tank at rest where it stands, so that the ground under the
        // barrel's pivot carries the round, and the round spares the tank: the
        // round with the power the bracket would begin with there, as the
        // guard's rounds have scaled its powers. `aims` tells where that is.
        // At the target it keeps, while the geometry it began there holds and
        // a power reaches the target from the bracket's elevation, the guard
        // fires the bracket's round instead, so there it judges which
        // opponents stand in that round's way. Where no power reaches it, the
        // guard begins again, as `aims` judges, unless rounds have raised the
        // barrel. Then it holds its fire and spends the target.
        let resting = frame.vector(frame.ground_velocity(pivot) - frame.velocity);
        let bracket = self.bracket.clone();
        // The target the guard keeps, and the geometry it began there. One
        // begun before the tank settled begins again once it has.
        let began = self.geometry.filter(|_| self.began_settled || !settled);
        let keeps = self.target.zip(began);
        let aims = |geometry: Geometry, velocity, body| {
            let unled = fall(geometry);
            let begins = Fall {
                carried: resting,
                ..unled
            };
            let (elevation, aimed, reach) = begins.begin(velocity);
            let Reach::Power(power) = reach else {
                return None;
            };
            let mut begun = bracket.clone();
            begun.restart(|_| power, cannon::MAX_POWER);
            let unleadable = velocity != Vec2::ZERO
                && begins.lead(elevation, velocity).is_none()
                && aimed
                    .flight(elevation, begun.power)
                    .is_some_and(|flight| velocity.length() * flight > SHIP_REACH);
            if unleadable {
                return None;
            }
            let clearance = friend_clearance(body);
            let round = || {
                let kept = keeps.filter(|&(target, _)| target == body);
                let fired = kept.and_then(|(_, began)| {
                    let aimed = unled.ahead(bracket.elevation, velocity);
                    let reached = matches!(aimed.reach(bracket.elevation), Reach::Power(_));
                    let round = (aimed, bracket.elevation, bracket.power);
                    (began.matches(aimed.geometry) && reached).then_some(round)
                });
                fired.unwrap_or((aimed, elevation, begun.power))
            };
            let spares = aimed.spares(elevation, begun.power, here, geometry.target, clearance)
                && in_the_way(&round, body).is_none();
            spares.then(|| {
                let (fired, fired_elevation, fired_power) = round();
                let landing = fired
                    .lands(fired_elevation, fired_power, here.length())
                    .map(|at| frame.world(at));
                (frame.world(aimed.geometry.target), landing)
            })
        };
        let reaches = |geometry, velocity, body| aims(geometry, velocity, body).is_some();
        let choice = self.choose(state, id, &opponents, aim, velocity, aims);
        // The tank sees every target the guard chooses but a hidden one.
        if let Some(choice) = choice.filter(|choice| choice.hold != Some(GuardHold::Hidden)) {
            self.sighted = Some((choice.body, state.tick));
        }

        if let Some(mut drive) = self.drive.take() {
            if home {
                self.travel += here.distance_to(drive.last);
            }
            drive.last = here;
            // The move goes on while the tank tells the opponent it drives for
            // within pursuit range, the way the move goes.
            let geometry = opponents
                .iter()
                .find(|opponent| {
                    opponent.body == drive.target && opponent.distance <= PURSUIT_RANGE
                })
                .map(|opponent| aim(opponent.motion.position))
                .filter(|&geometry| home && Drive::way(geometry, drive.toward) == drive.way);
            // The move drives on a unit past where the guard could first fight
            // an opponent.
            let fights = choice.is_some_and(|choice| {
                let geometry = aim(choice.position);
                choice.hold.is_none() && reaches(geometry, choice.velocity, choice.body)
            });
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
                Some(_) if self.from_post * drive.way >= LEASH - LEASH_MARGIN => GuardHalt::Leash,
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
        let unled = fall(aim(choice.position));
        // Each geometry begins from the start elevation, and the barrel rises
        // as it begins only while the target is too close, or until the guard
        // can aim ahead of one that flies. So the barrel comes down again once
        // its target no longer needs it raised, and between beginnings it moves
        // only for what rounds show. The hull's motion as the tank fires
        // carries the round, so a geometry begun before the tank settled begins
        // again once it has.
        let resettled = settled && !self.began_settled;
        // The aim the guard keeps while the geometry it began holds: ahead of a
        // target that flies by the flight of a round fired at the bracket's
        // elevation.
        let kept = self.geometry.filter(|_| !resettled).and_then(|begun| {
            let aimed = unled.ahead(self.bracket.elevation, choice.velocity);
            begun.matches(aimed.geometry).then_some(aimed)
        });
        let mut aimed = match kept {
            Some(aimed) => aimed,
            None => self.begin(unled, choice.velocity, settled),
        };
        let mut reach = aimed.reach(self.bracket.elevation);

        let mut in_way = None;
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
            if !raised && !reached && reaches(unled.geometry, choice.velocity, target) {
                aimed = self.begin(unled, choice.velocity, settled);
                reach = aimed.reach(self.bracket.elevation);
            }
            // The round the guard would fire, with the hull's motion now,
            // spares its own tank, and meets no other opponent on its way out,
            // which the guard would drive away from.
            let (elevation, power) = (self.bracket.elevation, self.bracket.power);
            let (opponent, clearance) = (unled.geometry.target, friend_clearance(target));
            let unleadable = choice.velocity != Vec2::ZERO
                && unled.lead(elevation, choice.velocity).is_none()
                && aimed
                    .flight(elevation, power)
                    .is_some_and(|flight| choice.velocity.length() * flight > SHIP_REACH);
            let hold = match reach {
                Reach::Power(_) if unleadable => Some(GuardHold::OutOfReach),
                Reach::Power(_) if !aimed.spares(elevation, power, here, opponent, clearance) => {
                    Some(GuardHold::TooClose)
                }
                Reach::Power(_) => {
                    in_way = in_the_way(&|| (aimed, elevation, power), target);
                    in_way.map(|_| GuardHold::TooClose)
                }
                Reach::TooClose(_) => Some(GuardHold::TooClose),
                Reach::TooFar => Some(GuardHold::OutOfReach),
            };
            // Rounds raised the barrel past where the reckoning reaches the
            // target, or the power the bracket gives would bring the round
            // down beside the tank, so the guard can't serve the target from
            // here until it begins again. Whether the target, or where the
            // guard aims ahead of it, stands too near the tank, the guard
            // judges afresh at each plan, so it doesn't spend the target for
            // that.
            let spends = match reach {
                Reach::Power(_) => aimed.comes_down_beside(elevation, power, here),
                Reach::TooClose(_) | Reach::TooFar => raised,
            };
            if spends && let (Some(hold), Some(begun)) = (hold, self.geometry) {
                self.spend(target, begun, hold);
            }
            // An aim the guard keeps ahead of its target may lie elsewhere than
            // the one it judged as it chose, and a round that misses comes down
            // at tank height elsewhere along the planet, so it looks for a
            // friend near either point (#825).
            hold.or_else(|| {
                let aimed_world = frame.world(aimed.geometry.target);
                let near_aim = state.tank_friend_near(id, aimed_world, friend_clearance(target));
                let near_landing = aimed
                    .lands(elevation, power, here.length())
                    .and_then(|at| state.tank_friend_near(id, frame.world(at), GROUND_CLEARANCE));
                near_aim.or(near_landing).map(|_| GuardHold::FriendNear)
            })
        };
        let geometry = aimed.geometry;
        // The guard drives toward a target out of reach or blocked, and away
        // from one too close, or from another opponent in its round's way.
        let toward = match self.hold {
            Some(GuardHold::OutOfReach | GuardHold::Blocked) => Some(true),
            Some(GuardHold::TooClose) => Some(false),
            _ => None,
        };
        if let Some(toward) = toward {
            // The move takes its way from where the opponent it drives for
            // stands, not from where the guard aims ahead of it, since it goes
            // on only while that opponent stands on that side of the tank.
            let away = in_way.map(|opponent| (opponent.body, opponent.motion.position));
            let (body, position) = away.unwrap_or((target, choice.position));
            let stands = aim(position);
            let drive = Drive::new(body, stands, toward, state.tick, here);
            // The barrel turns toward the opponent the move is for: where the
            // guard aims at its target, or where another opponent in its
            // round's way stands.
            let facing = away.map_or(geometry, |_| stands);
            let distance = pivot.distance_to(position);
            if let Some(command) = self.set_out(drive, facing, distance, home) {
                return Some(command);
            }
        }
        self.lead = geometry.target.distance_to(unled.geometry.target);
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
    /// at a target that came within a unit of where the guard aimed, shows the
    /// bracket of its power, against the fall the guard reckoned as it fired
    /// the round. Any other is stale.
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

    /// Begins a geometry for the target `fall` comes down at, moving at
    /// `velocity` against the ground: aims as [`Fall::begin`] does, brackets
    /// the power afresh and gives the fall it aims in. `settled` tells whether
    /// the tank has settled.
    fn begin(&mut self, fall: Fall, velocity: Vec2, settled: bool) -> Fall {
        let (elevation, fall, _) = fall.begin(velocity);
        self.geometry = Some(fall.geometry);
        self.began_settled = settled;
        self.blocked_high = false;
        self.bracket.elevation = elevation;
        self.began_at = elevation;
        let rough = |elevation| fall.rough(elevation);
        self.bracket.restart(rough, cannon::MAX_POWER);
        fall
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
    /// guard prefers one its tank sees that isn't spent, that it reaches from
    /// where the tank stands with a round that spares the tank, and with no
    /// friend of the tank within its [`friend_clearance`] of it or of where the
    /// guard would aim at it. `aims` gives that point, if the guard reaches it
    /// so, in the geometry `aim` gives, for an opponent of the body it names
    /// moving as `velocity` tells the guard leads it. Of those opponents, it
    /// keeps its target, though another comes nearer, or else takes the
    /// nearest. It also keeps its target until the tank hasn't seen it for
    /// [`RETAIN_TICKS`]. Failing all that, it fights its target or else the
    /// nearest opponent the tank sees, and holds its fire if a friend stands
    /// near or the opponent is spent. The tank looks along a sight line only to
    /// an opponent the guard would choose by it, and along each at most once.
    /// Where to aim takes many flights to reckon for an opponent that flies, so
    /// the guard reckons it only for an opponent it judges, and for each at
    /// most once.
    fn choose(
        &mut self,
        state: &mut SpacewarsState,
        id: TankId,
        opponents: &[Opponent],
        aim: impl Fn(Vec2) -> Geometry,
        velocity: impl Fn(&Opponent) -> Vec2,
        aims: impl Fn(Geometry, Vec2, ShotBody) -> Option<(Vec2, Option<Vec2>)>,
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
        // Where the guard would aim at each opponent it isn't spent on, and
        // where a round that misses would come down, if it reaches the
        // opponent with a round that spares the tank.
        let mut aimed_at = [None; MAX_OPPONENTS];
        let mut ahead = |n: usize| {
            *aimed_at[n].get_or_insert_with(|| {
                let opponent = &opponents[n];
                let aimed = || {
                    let geometry = aim(opponent.motion.position);
                    aims(geometry, velocity(opponent), opponent.body)
                };
                spent(n).is_none().then(aimed).flatten()
            })
        };
        let friend_near =
            |state: &SpacewarsState, n: usize, ahead: Option<(Vec2, Option<Vec2>)>| {
                let opponent = &opponents[n];
                let clearance = friend_clearance(opponent.body);
                let (aimed, landing) = ahead.map_or((None, None), |(a, l)| (Some(a), l));
                let near_target = [Some(opponent.motion.position), aimed]
                    .into_iter()
                    .flatten()
                    .any(|point| state.tank_friend_near(id, point, clearance).is_some());
                let near_landing = landing.is_some_and(|point| {
                    state
                        .tank_friend_near(id, point, GROUND_CLEARANCE)
                        .is_some()
                });
                near_target || near_landing
            };
        let kept = self.target.and_then(|target| {
            opponents
                .iter()
                .position(|opponent| opponent.body == target)
        });
        // An opponent is open to the guard if it reaches it and no friend
        // stands near.
        let mut open = |state: &SpacewarsState, n: usize| {
            ahead(n).is_some_and(|at| !friend_near(state, n, Some(at)))
        };
        let mut sight = [None; MAX_OPPONENTS];
        let mut sees = |state: &mut SpacewarsState, n: usize| {
            *sight[n].get_or_insert_with(|| {
                state.tank_sight(id, opponents[n].body) == Some(Sight::Clear)
            })
        };
        let choice = |n: usize, hold| Choice {
            body: opponents[n].body,
            position: opponents[n].motion.position,
            velocity: velocity(&opponents[n]),
            hold,
        };
        if let Some(n) = kept {
            if sees(state, n) {
                if open(state, n) {
                    return Some(choice(n, None));
                }
            } else if self.sighted.is_some_and(|(body, at)| {
                body == opponents[n].body && state.tick < at + RETAIN_TICKS
            }) {
                return Some(choice(n, Some(GuardHold::Hidden)));
            }
        }
        if let Some(n) = (0..opponents.len()).find(|&n| open(state, n) && sees(state, n)) {
            return Some(choice(n, None));
        }
        let order = kept
            .into_iter()
            .chain((0..opponents.len()).filter(|&n| Some(n) != kept));
        for n in order {
            if sees(state, n) {
                let near = friend_near(state, n, ahead(n)).then_some(GuardHold::FriendNear);
                return Some(choice(n, near.or(spent(n))));
            }
        }
        None
    }
}

impl Tanks {
    /// The turn a new guard of tank `id` takes: of the turns that the fewest
    /// other tanks' guards plan on, the first from the one that the id leaves
    /// as a remainder by [`GUARD_PLAN_TICKS`].
    fn guard_turn(&self, id: TankId) -> u64 {
        let mut guards = [0; GUARD_PLAN_TICKS as usize];
        for (_, tank) in self.actors.iter().filter(|&(&other, _)| other != id) {
            if let Some(guard) = &tank.guard {
                guards[guard.turn as usize] += 1;
            }
        }
        let turns = (0..GUARD_PLAN_TICKS).map(|n| (id.0 + n) % GUARD_PLAN_TICKS);
        // The first of the turns with the fewest.
        let fewest = turns.min_by_key(|&turn| guards[turn as usize]);
        fewest.expect("there are turns")
    }
}

impl SpacewarsState {
    /// Gives tank `id` a guard, which commands the tank from its first plan
    /// on: within [`GUARD_PLAN_TICKS`] steps, once the tank has felt its
    /// planet's pull. A guard plans once every [`GUARD_PLAN_TICKS`] steps, on
    /// the turn that the fewest other guards plan on: the one its tank's id
    /// leaves as a remainder if that is one, and else the next that is, so no
    /// step has more than [`GUARD_PLANS_PER_STEP`] guards plan. A guard the
    /// tank had begins again. An absent or unfinished tank refuses. Guards are meant
    /// for the tanks of one side: two guards that face each other fire along
    /// nearly the same arc, so their rounds meet in the air and neither strikes
    /// the other.
    pub fn guard_tank(&mut self, id: TankId) -> bool {
        let seen = self.tank_shots(id).map(|shot| shot.id).max();
        let turn = self.physics.tanks.guard_turn(id);
        let Some(tank) = self.physics.tanks.actors.get_mut(&id) else {
            return false;
        };
        if !tank.phase.operational() {
            return false;
        }
        tank.guard = Some(Box::new(Guard::new(turn, seen)));
        true
    }

    /// Starts the guard's next local patrol at the crew's exit position.
    /// Shot records, reload time and the guard's learned history survive.
    pub(crate) fn resume_tank_defense(&mut self, id: TankId) {
        let Some(tank) = self.physics.tanks.actors.get(&id) else {
            return;
        };
        if tank.guard.is_none() {
            return;
        }
        let chassis = tank.assembly.bodies()[0];
        let post = self
            .physics
            .world
            .center_of_mass(chassis)
            .and_then(|center| {
                let frame = Frame::read(self, center, tank.gravity[0])?;
                Some((frame.planet, frame.point(center)))
            });
        let guard = self
            .physics
            .tanks
            .actors
            .get_mut(&id)
            .unwrap()
            .guard
            .as_mut()
            .unwrap();
        guard.post = post;
        guard.from_post = 0.0;
        guard.travel = 0.0;
        guard.moves = 0;
        guard.barred = None;
        guard.sighted = None;
        guard.spent.clear();
        guard.aimed = None;
        guard.target = None;
        guard.geometry = None;
    }

    /// What tank `id`'s guard is doing, if the tank has one.
    pub fn tank_guard(&self, id: TankId) -> Option<GuardObservation> {
        let guard = self.physics.tanks.actors.get(&id)?.guard.as_ref()?;
        Some(guard.observe())
    }

    /// Lets each guard whose turn it is plan its tank's command, in id order.
    /// A guard waits while a pilot holds its tank's lease.
    pub(crate) fn guard_tanks(&mut self) {
        self.physics.tanks.work.guard_plans = 0;
        let turn = self.tick % GUARD_PLAN_TICKS;
        let actors = self.physics.tanks.actors.iter();
        let due: Vec<TankId> = actors
            .filter(|(_, tank)| tank.lease == TankLease::Ai)
            .filter(|(_, tank)| tank.guard.as_ref().is_some_and(|guard| guard.turn == turn))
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
