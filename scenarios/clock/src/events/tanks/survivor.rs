//! A loser's spaceling getting out as its tank blows up, and how it leaves.
//!
//! One loser in five gets out, by a roll the fight's seed gives each side
//! from a stream of its own. Half of those the blast throws clear, tumbling,
//! and they land, settle and get up as the physics crate's spaceling does.
//! The rest ride out in an escape pod that arcs away like a shell, lands and
//! may tip. A moment after it comes to rest, it opens and the spaceling
//! climbs out.
//!
//! Each spaceling that gets out draws its ending evenly from those that fit
//! the fight, by a roll from another stream of its own. The rescue beam
//! always fits: once up, the spaceling looks around and waves, then a beam
//! comes down on it and lifts it out as the winner beams up. With a winner
//! in view, it may stow away instead: it runs to the winner, jumping where
//! it must, climbs onto the back of its roof and rides it out. Or it
//! surrenders: it raises a white flag, the winner's turret turns onto it,
//! and a beam in the winner's colors comes down on it and draws it to the
//! winner's side, to go up with the winner. Or the winner takes a parting
//! shot at it: its turret turns onto the spaceling, it plots a shot at where
//! the spaceling stands as a plotted CPU does, and fires. The spaceling
//! traces where the shell will burst, as a dodging tank does, and runs clear
//! of it. Once the shell has landed, it runs off the side of the
//! battlefield, or rises up and out of view on its jetpack. A stowaway with
//! no way to the winner, or no time left to reach it, waves for the rescue
//! beam instead, as does one still surrendering when its time runs out, one
//! the winner has no shot at and one with no way out. Or no beam comes for
//! it at all: it waves as the others do, the winner goes up without it, and
//! as the hills withdraw it is left on the clock, a visitor there for a
//! while. The empty pods stay until the hills withdraw, and go with them.
//!
//! The spacelings and the pods meet the hills, the dirt, the floor and the
//! winner, and pass the pieces of the wreck, the face and one another. One
//! that leaves the view retires there. A spaceling still down when its time
//! runs out is lifted out as it lies.
use super::*;
use engine_common::ClockTanksSurvivor;
use engine_rapier::{
    spaceling::{
        JUMP_TAKEOFF_ENERGY, SpacelingAssembly, SpacelingBalance, SpacelingBalanceSpec,
        SpacelingControl, SpacelingGetUpResult, SpacelingSpec, jetpack,
    },
    terrain::RadialImpulse,
    world::{
        BodyRole, BodySpec, ColliderId, ColliderMassProperties, ColliderRole, ColliderSpec,
        RayCastOptions,
    },
};
use rand::{Rng, SeedableRng, rngs::StdRng};
use scenario_scorched_earth::host::{Aim, HostedDuel, ShotSource, TankState};
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use wreck::Puff;

pub use engine_common::ClockTanksEjection as Ejection;
pub use engine_common::ClockTanksEnding as Ending;
pub use engine_common::ClockTanksFallback as Fallback;
pub use engine_common::ClockTanksSurvivorPhase as Phase;

/// The bodies the survivors take in the arena: each side's spaceling and its
/// pod.
pub const MAX_SURVIVOR_BODIES: usize = 4;
/// The longest the aftermath waits for a spaceling that leaves from where it
/// stands, from the end of the blow-up until the beam-up.
pub const RESCUE_BY_TICKS: u64 = 6 * FIXED_HZ as u64;
/// The longest the aftermath waits for a stowaway to reach the winner and
/// climb on, or for a spaceling that surrenders to be drawn in.
pub const AFTERMATH_TICKS: u64 = 8 * FIXED_HZ as u64;
/// The longest the aftermath lasts: as long as the winner's parting shot may
/// take to fly and land, and the spaceling to get up and flee.
pub const PARTING_TICKS: u64 = 10 * FIXED_HZ as u64;
/// The longest the aftermath waits for a spaceling to run to its tank's
/// dirt, see it crawl back into the tank and climb in.
pub const REBUILD_BY_TICKS: u64 = 12 * FIXED_HZ as u64;
/// How long a spaceling takes to climb into its rebuilt tank, up its side,
/// over the hull and down through the turret's hatch.
pub const BOARD_TICKS: u64 = 4 * FIXED_HZ as u64 / 5;
/// The suit, its nozzle and its flag are drawn on a frame twice the
/// spaceling's size.
pub const SUIT_SCALE: f32 = 0.5;
/// The pod's outline in the duel's units, around its body's origin: a flat
/// base and a domed top. The dome above the hinge's height is the hatch.
pub const POD: [Vec2; 7] = [
    Vec2::new(-0.48, -0.45),
    Vec2::new(0.48, -0.45),
    Vec2::new(0.48, 0.05),
    Vec2::new(0.34, 0.37),
    Vec2::new(0.0, 0.5),
    Vec2::new(-0.34, 0.37),
    Vec2::new(-0.48, 0.05),
];
/// The area inside [`POD`], in the duel's units.
const POD_AREA: f32 = 0.79;
/// The hatch's hinge, on the pod's outline.
pub const HINGE: Vec2 = Vec2::new(-0.48, 0.05);
/// How long the hatch takes to swing open.
pub const OPEN_TICKS: u64 = 2 * FIXED_HZ as u64 / 5;
/// How long a spaceling looks around, then waves, before its beam may come.
pub const LOOK_TICKS: u64 = FIXED_HZ as u64;
pub const WAVE_TICKS: u64 = FIXED_HZ as u64;
/// How long the rescue beam takes to come down on the spaceling.
pub const RESCUE_DESCENT_TICKS: u64 = FIXED_HZ as u64 / 2;
/// How far the beam lifts the spaceling, in the duel's units.
const RESCUE_RISE: f32 = 10.0;
/// How long a pod lies still before it opens.
const POD_WAIT_TICKS: u32 = 2 * FIXED_HZ / 5;
/// The latest a pod opens after the blast, whether it is still or not.
const POD_OPEN_BY_TICKS: u64 = 5 * FIXED_HZ as u64 / 2;
/// How long a spaceling stands still before it has found its feet.
const STAND_TICKS: u32 = FIXED_HZ / 5;
/// The least time between two of a spaceling's requests to get up.
const PRESS_TICKS: u64 = FIXED_HZ as u64 / 2;
/// How long a spaceling with no room to get up crawls one way before it
/// tries the other.
const CRAWL_TICKS: u64 = 3 * FIXED_HZ as u64 / 2;
/// How often a pod in flight leaves a puff of smoke behind it.
const POD_TRAIL_TICKS: u64 = 4;
/// A pod or a spaceling slower than this, in the duel's units a second, is
/// still.
const REST_SPEED: f32 = 0.5;
/// One turning slower than this, in radians a second, is still.
const REST_SPIN: f32 = 1.5;
/// How fast a stowaway runs, in the duel's units a second: three times the
/// spaceling's walk, a scurry that crosses most of the battlefield in a few
/// seconds.
pub const RUN_SPEED: f32 = 15.0;
/// How much time a stowaway wants in hand to set out, so it never gives up
/// as it starts.
const SET_OUT_SPARE_TICKS: u64 = FIXED_HZ as u64 / 2;
/// How long a stowaway looks toward the winner before it runs.
pub const SPOT_TICKS: u64 = FIXED_HZ as u64 / 2;
/// How long a stowaway takes to climb onto the winner's roof, and how long
/// it sits there before the winner may leave.
pub const CLIMB_TICKS: u64 = FIXED_HZ as u64 / 2;
pub const RIDE_TICKS: u64 = FIXED_HZ as u64 / 2;
/// The most the ground may rise within a unit of a stowaway's run, in the
/// duel's units, for it to jump up there.
const MAX_STEP: f32 = 1.3;
/// The deepest drop a stowaway runs off, in the duel's units: from deeper
/// it would land knocked down.
const MAX_DROP: f32 = 3.5;
/// A step ahead higher than this, in the duel's units, a stowaway jumps.
const HOP_STEP: f32 = 0.3;
/// How far ahead of a step a stowaway jumps, in the duel's units, and in
/// seconds of its run, so it is still rising as it reaches it.
const HOP_LEAD: f32 = 0.6;
const HOP_LEAD_SECONDS: f32 = 0.2;
/// How near the winner's side a stowaway climbs on from, in the duel's
/// units.
const REACH: f32 = 0.5;
/// Within this of the winner's side, in the duel's units, a stowaway slows
/// to climb on.
const SLOWING: f32 = 3.0;
/// How long a running stowaway may make no headway before it gives up, and
/// the headway that counts, in the duel's units.
const STUCK_TICKS: u64 = 3 * FIXED_HZ as u64 / 2;
const HEADWAY: f32 = 0.5;
/// How long the white flag takes to go up.
pub const FLAG_TICKS: u64 = 2 * FIXED_HZ as u64 / 5;
/// How fast the winner's turret turns onto a spaceling that surrenders, in
/// radians a second.
pub const TURRET_SPEED: f32 = 2.0;
/// How long the winner's beam takes to come down on a spaceling that
/// surrenders, and how long it takes until it has drawn it to the winner's
/// side.
pub const TAKE_DESCENT_TICKS: u64 = FIXED_HZ as u64 / 2;
pub const TAKE_TICKS: u64 = 2 * FIXED_HZ as u64;
/// Where the winner's beam holds a spaceling that surrendered, in the
/// duel's units: out from the side of the winner's hull, and up from its
/// middle.
const BESIDE: Vec2 = Vec2::new(1.0, 0.6);
/// How high the winner's beam lifts a spaceling over the straight way to
/// the winner's side, in the duel's units, where its head stays under the
/// field's top, clear of the face. Where its feet must clear the hills, the
/// dirt or anything else between, it lifts it higher.
const TAKE_ARC: f32 = 1.5;
/// How far from the winner's middle a spaceling must stand, in the duel's
/// units, for the winner to take its parting shot at it: far enough that
/// the shell's burst cannot reach the winner.
const SHOT_RANGE: f32 = 14.0;
/// How far the winner's hull may lean and still take its shot: a tank off
/// its wheels has none.
const UPRIGHT: f32 = 0.5;
/// How far a shell's burst reaches, in the duel's units, as the tanks'
/// shared cannon's blast does, and how far from a burst a spaceling's middle
/// must be for the burst to miss it.
pub const BLAST_REACH: f32 = engine_rapier::cannon::BLAST.radius;
const CLEAR: f32 = BLAST_REACH + 1.0;
/// How long after the winner fires a spaceling sees the shell coming, as a
/// dodging tank does, and how long it watches the shell burst before it
/// flees.
pub const REACTION_TICKS: u64 = FIXED_HZ as u64 / 4;
/// How much time the winner wants in hand, after the shell's flight and the
/// spaceling's escape, to take its shot.
const SHOT_SPARE_TICKS: u64 = FIXED_HZ as u64 / 2;
/// The longest a spaceling runs for the side of the battlefield. Farther
/// off, it rises out of view on its jetpack instead.
const FLEE_RUN_TICKS: u64 = 5 * FIXED_HZ as u64 / 2;
/// How long a spaceling dodging a shell keeps on without headway before it
/// stops where it is.
const DODGE_STUCK_TICKS: u64 = FIXED_HZ as u64 / 3;
/// How a parting shell's burst throws a spaceling, in the duel's units: this
/// fast at the burst, and less as far as it reaches. It knocks one standing
/// within about 6.7 units off its feet, and staggers one farther off.
const SHOVE_SPEED: f32 = 36.0;
const SHOVE_REACH: f32 = 10.0;
/// How a parting shell's burst throws the wreck's dirt and the empty pods,
/// in the duel's units, as Scorched Earth's bursts throw its own dirt.
pub const PUSH_SPEED: f32 = 16.0;
pub const PUSH_REACH: f32 = 3.5;
/// How often a jetpack leaves a puff of smoke behind it.
const JET_TRAIL_TICKS: u64 = 3;
const DT: f32 = 1.0 / FIXED_HZ as f32;

/// The endings in the order a roll picks among them: the rescue beam, which
/// always fits, then those that need a winner in view. The rebuild needs all
/// of the loser's dirt in view as well, which a loser that blows up mostly
/// leaves there. Its spaceling learns whether it does only once the dirt
/// lies still, and waves for the rescue beam if some was lost. A roll may
/// leave its spaceling stranded instead of any of them.
const ENDINGS: [Ending; 5] = [
    Ending::RescueBeam,
    Ending::Stowaway,
    Ending::Surrender,
    Ending::PartingShot,
    Ending::Rebuild,
];

/// Clock's spaceling: the physics crate's, which is Spacewars' pilot, at the
/// duel's `scale` and in its fall. In the duel's units it moves as the pilot
/// does in the same fall, so its lengths, speeds and accelerations follow
/// `scale`, and it turns as the pilot does.
pub fn spec(scale: f32) -> SpacelingSpec {
    let pilot = SpacelingSpec::default();
    SpacelingSpec {
        collision_groups: wreck::GROUPS,
        radius: pilot.radius * scale,
        half_segment: pilot.half_segment * scale,
        walk_speed: pilot.walk_speed * scale,
        ground_acceleration: pilot.ground_acceleration * scale,
        air_acceleration: pilot.air_acceleration * scale,
        jump_speed: pilot.jump_speed * scale,
        balance: SpacelingBalanceSpec {
            knockdown_velocity_change: pilot.balance.knockdown_velocity_change * scale,
            settle_speed: pilot.balance.settle_speed * scale,
            ..pilot.balance
        },
        ..pilot
    }
}

/// A stowaway's spaceling once it breaks into a run: Clock's, running at
/// [`RUN_SPEED`] and quick to reach it, in the air as on the ground. At a
/// run every bump in the dirt knocks it about, so it rights itself faster,
/// and only a knock three times as hard as one that fells a walker knocks
/// it down.
pub fn runner_spec(scale: f32) -> SpacelingSpec {
    let walker = spec(scale);
    SpacelingSpec {
        walk_speed: RUN_SPEED * scale,
        ground_acceleration: 3.0 * walker.ground_acceleration,
        air_acceleration: 3.0 * walker.air_acceleration,
        max_angular_speed: 2.0 * walker.max_angular_speed,
        angular_acceleration: 8.0 * walker.angular_acceleration,
        balance: SpacelingBalanceSpec {
            knockdown_velocity_change: 3.0 * walker.balance.knockdown_velocity_change,
            knockdown_angular_speed: 3.0 * walker.balance.knockdown_angular_speed,
            ..walker.balance
        },
        ..walker
    }
}

/// How each side's spaceling gets out if its tank blows up, or none for one
/// that does not: one in five gets out, half of those thrown clear and half
/// in a pod. Both sides roll, whatever the fight brings, from a stream of
/// their own, so neither the pairing, the dodgers nor the fight moves a
/// roll.
pub fn rolls(seed: u64) -> [Option<Ejection>; 2] {
    let mut rng = StdRng::seed_from_u64(seed ^ 0x5350_4143_454c_494e);
    std::array::from_fn(|_| {
        let out = rng.random_ratio(1, 5);
        let pod = rng.random::<bool>();
        out.then_some(if pod { Ejection::Pod } else { Ejection::Thrown })
    })
}

/// Each side's roll for its spaceling's ending, from another stream of their
/// own: a fraction that picks evenly among the endings that fit the fight.
pub fn ending_rolls(seed: u64) -> [f64; 2] {
    let mut rng = StdRng::seed_from_u64(seed ^ 0x454e_4449_4e47_5321);
    std::array::from_fn(|_| rng.random::<f64>())
}

/// The ending a `roll` draws, evenly from those that fit the fight: any of
/// [`ENDINGS`] with a winner in view, and the rescue beam alone without one.
/// With room on the clock for a spaceling to be `stranded`, the hills leave
/// it there as often as it draws each of the others: the roll picks among
/// the others, and how far into its pick it falls says whether no beam
/// comes instead.
pub fn ending(roll: f64, winner_in_view: bool, stranded: bool) -> Ending {
    let fit = if winner_in_view { ENDINGS.len() } else { 1 };
    let scaled = roll * fit as f64;
    let pick = (scaled as usize).min(fit - 1);
    if stranded && scaled - pick as f64 >= fit as f64 / (fit + 1) as f64 {
        Ending::Stranded
    } else {
        ENDINGS[pick]
    }
}

/// The winner as it stands, for a stowaway running to it and a spaceling
/// surrendering to it.
#[derive(Debug, Clone, Copy)]
pub struct Winner {
    pub slot: usize,
    pub hull: BodyMotion,
    /// Half its hull box's width and height.
    pub half: Vec2,
    /// The lowest and highest corners of its hull and wheels.
    pub bounds: [Vec2; 2],
    /// Its barrel's pivot and muzzle.
    pub barrel: [Vec2; 2],
}

impl Winner {
    /// How far `x` lies outside the winner's hull and wheels, across.
    fn gap(&self, x: f32) -> f32 {
        (self.bounds[0].x - x).max(x - self.bounds[1].x).max(0.0)
    }
}

/// The direction a turret turns its `barrel` to in a tick, toward `target`
/// and no further than the turret turns in that time. It turns over the
/// top, never down through the hull.
pub fn turn_barrel([pivot, muzzle]: [Vec2; 2], target: Vec2) -> Vec2 {
    let over = |v: Vec2| {
        let angle = v.y.atan2(v.x);
        if angle < -FRAC_PI_2 {
            angle + TAU
        } else {
            angle
        }
    };
    let from = over(muzzle - pivot);
    let to = over(target - pivot);
    let most = TURRET_SPEED * DT;
    Vec2::from_radians(from + (to - from).clamp(-most, most))
}

/// Whether a `barrel` points at `target`, near enough.
fn on_target([pivot, muzzle]: [Vec2; 2], target: Vec2) -> bool {
    let along = (muzzle - pivot).normalized();
    along.dot((target - pivot).normalized()) > 0.05_f32.cos()
}

/// What a stowaway finds under a point on its way.
enum Ground {
    /// Ground at this height.
    At(f32),
    /// Ground higher than it steps or jumps up to.
    Wall,
    /// No ground within the deepest drop it runs off.
    Pit,
}

/// Collision groups for survivor ground/sky probes: everything a spaceling
/// meets, minus flying cannon rounds so a parting shell cannot spoof a floor
/// or block the sky.
pub(super) const PROBE_GROUPS: CollisionGroups = CollisionGroups {
    memberships: wreck::GROUPS.memberships,
    filter: wreck::GROUPS.filter & !scenario_scorched_earth::host::SHELL,
};

/// The ground under `x` for a spaceling whose feet stand at `feet`. The ray
/// comes down from just above the highest step it could take, so the face
/// high above never answers. It finds only what a spaceling meets, and never
/// the `spaceling` itself.
fn ground(world: &PhysicsWorld, x: f32, feet: f32, scale: f32, spaceling: PhysicsId) -> Ground {
    let above = (MAX_STEP + 0.2) * scale;
    let hit = world.cast_ray(
        Vec2::new(x, feet + above),
        Vec2::new(0.0, -1.0),
        RayCastOptions {
            max_distance: above + MAX_DROP * scale,
            collision_groups: PROBE_GROUPS,
            exclude_entity: Some(spaceling),
            ..Default::default()
        },
    );
    match hit {
        Some(hit) if hit.distance <= 1e-3 * scale => Ground::Wall,
        Some(hit) => Ground::At(hit.point.y),
        None => Ground::Pit,
    }
}

/// Whether a stowaway with its feet at `feet` has a way over the hills to
/// `to`, beside the winner: within each unit of its run the ground rises no
/// higher than it jumps, it drops no deeper than it lands from on its feet,
/// and nothing stands in its way.
fn way_clear(world: &PhysicsWorld, feet: Vec2, to: f32, scale: f32, spaceling: PhysicsId) -> bool {
    const PER_UNIT: usize = 4;
    let step = scale / PER_UNIT as f32;
    let dir = (to - feet.x).signum();
    let mut behind = [feet.y; PER_UNIT];
    let (mut x, mut height) = (feet.x, feet.y);
    let mut index = 0;
    loop {
        x += dir * step;
        if (to - x) * dir <= 0.0 {
            return true;
        }
        let Ground::At(y) = ground(world, x, height, scale, spaceling) else {
            return false;
        };
        let lowest = behind.iter().copied().fold(f32::INFINITY, f32::min);
        if y - lowest > MAX_STEP * scale {
            return false;
        }
        behind[index % PER_UNIT] = y;
        height = y;
        index += 1;
    }
}

/// Whether a running stowaway with its feet at `feet`, running at `speed`
/// across toward `dir`, jumps now: just ahead, short of `clear` on, lies a
/// step steeper than it runs up, or something in its way. It runs up the
/// slopes it can, and jumps late enough to keep its speed and early enough
/// to be rising still as it reaches the step.
fn hop(
    world: &PhysicsWorld,
    feet: Vec2,
    dir: f32,
    speed: f32,
    clear: f32,
    scale: f32,
    spaceling: PhysicsId,
) -> bool {
    let reach = (HOP_LEAD * scale + speed * HOP_LEAD_SECONDS).min(clear);
    let step = 0.25 * scale;
    let mut last = feet.y;
    for ahead in (1..)
        .map(|index| index as f32 * step)
        .take_while(|&ahead| ahead <= reach)
    {
        match ground(world, feet.x + dir * ahead, last, scale, spaceling) {
            // A face steeper than a slope it runs up, rising to a step.
            Ground::At(y) if y - last > step && y - feet.y > HOP_STEP * scale => return true,
            Ground::At(y) => last = y,
            Ground::Wall => return true,
            Ground::Pit => return false,
        }
    }
    false
}

/// Whether a stowaway `gap` from the winner's side at `tick`, running, can
/// reach it and climb on before the aftermath ends at `deadline`, with
/// `spare` ticks to spare.
fn in_time(gap: f32, scale: f32, tick: u64, deadline: u64, spare: u64) -> bool {
    let run = (gap / (RUN_SPEED * scale) * FIXED_HZ as f32) as u64;
    tick + run + CLIMB_TICKS + FIXED_HZ as u64 / 4 + spare <= deadline
}

/// Where a stowaway is `ticks` into its climb onto the winner, along its
/// `path` in the frame of the winner's hull: from where it set out, up the
/// hull's side to the edge of its roof, over the turret if it must, and onto
/// the roof behind the turret. A spaceling climbing into its rebuilt tank
/// climbs up its side, onto the turret and down through the hatch. The climb
/// takes `duration`.
fn climbing(path: [Vec2; 4], ticks: u64, duration: u64) -> Vec2 {
    let ease = |u: f32| u * u * (3.0 - 2.0 * u);
    let lengths = [0, 1, 2].map(|leg| path[leg].distance_to(path[leg + 1]));
    let total: f32 = lengths.iter().sum();
    let mut along = ease((ticks as f32 / duration as f32).min(1.0)) * total;
    for (leg, length) in lengths.into_iter().enumerate() {
        if along <= length && length > 0.0 {
            return path[leg] + (path[leg + 1] - path[leg]) * (along / length);
        }
        along -= length;
    }
    path[3]
}

/// What the winner's beam draws a spaceling over: the highest thing under
/// it at even steps along its way, in the world, a quarter of a unit
/// apart, and how high its middle may go for its head to stay under the
/// field's top.
#[derive(Clone, Debug, PartialEq)]
pub struct Way {
    pub ground: Vec<Vec2>,
    pub ceiling: f32,
}

/// How far past the winner's side, in the duel's units, the beam looks
/// over the way, for a winner still rolling as it draws a spaceling in.
const TAKE_BEYOND: f32 = 10.0;

/// Where a spaceling the winner's beam takes is `ticks` into it: where it
/// stood, `from`, while the beam comes down on it, then drawn across to
/// `beside` the winner and lifted over `way` as [`take_lift`] answers.
fn taking(from: Vec2, beside: Vec2, ticks: u64, way: &Way, scale: f32) -> Vec2 {
    let ease = |u: f32| u * u * (3.0 - 2.0 * u);
    let u = (ticks.saturating_sub(TAKE_DESCENT_TICKS) as f32
        / (TAKE_TICKS - TAKE_DESCENT_TICKS) as f32)
        .min(1.0);
    let across = ease(u);
    from + (beside - from) * across + Vec2::Y * take_lift(from, beside, way, across, scale)
}

/// How high the winner's beam lifts a spaceling over the straight way from
/// `from` to `to`, `across` it. Each step of `way` between needs the
/// spaceling's feet to clear what stands there, and an arc [`TAKE_ARC`]
/// high where its head stays under the field's top. The lift is the least
/// concave one over every step's need, so the beam draws it over the hills
/// in one sweep, no higher than the highest need. It looks again each tick,
/// as a winner still rolling moves the way's end.
fn take_lift(from: Vec2, to: Vec2, way: &Way, across: f32, scale: f32) -> f32 {
    let clear = spec(scale).half_height() + 0.2 * scale;
    let span = to.x - from.x;
    // The upper hull of the needs, across the way and over the straight
    // way: each step it keeps lies over the chord between its neighbors.
    let mut hull: Vec<Vec2> = Vec::with_capacity(way.ground.len() + 2);
    let mut keep = |need: Vec2| {
        while let [.., a, b] = hull[..] {
            if (b.y - a.y) * (need.x - a.x) <= (need.y - a.y) * (b.x - a.x) {
                hull.pop();
            } else {
                break;
            }
        }
        hull.push(need);
    };
    keep(Vec2::ZERO);
    for ground in &way.ground {
        let at = (ground.x - from.x) / span;
        if !(at > 0.0 && at < 1.0) {
            continue;
        }
        let line = from.y + (to.y - from.y) * at;
        let arc = (TAKE_ARC * scale * (PI * at).sin())
            .min(way.ceiling - line)
            .max(0.0);
        keep(Vec2::new(at, arc.max(ground.y + clear - line)));
    }
    keep(Vec2::new(1.0, 0.0));
    hull.windows(2)
        .find(|pair| across <= pair[1].x)
        .map_or(0.0, |pair| {
            let [a, b] = [pair[0], pair[1]];
            a.y + (b.y - a.y) * ((across - a.x) / (b.x - a.x)).clamp(0.0, 1.0)
        })
}

/// What the winner's beam draws a spaceling over from `from` to `to`, and
/// on past it for a winner still rolling: what a ray down from `top`, the
/// field's top, meets at each step.
fn take_way(world: &PhysicsWorld, from: Vec2, to: Vec2, top: f32, scale: f32) -> Way {
    let step = 0.25 * scale;
    let toward = (to.x - from.x).signum();
    let steps = (((to.x - from.x).abs() + TAKE_BEYOND * scale) / step).ceil() as usize;
    let ground = (1..=steps)
        .filter_map(|index| {
            let x = from.x + toward * step * index as f32;
            world
                .cast_ray(
                    Vec2::new(x, top),
                    Vec2::new(0.0, -1.0),
                    RayCastOptions {
                        collision_groups: PROBE_GROUPS,
                        ..Default::default()
                    },
                )
                .map(|hit| hit.point)
        })
        .collect();
    Way {
        ground,
        ceiling: top - spec(scale).half_height(),
    }
}

/// Plan a diagonal exit, past the side or over the canopy. Allow for the
/// acceleration from rest. Only the suit decides how far it actually travels.
fn hop_ticks(layout: Layout, at: Vec2, away: f32, scale: f32) -> u64 {
    let walker = spec(scale);
    let rise = layout.canopy_y + walker.half_height() - at.y;
    let across = layout.bounds_max.x - layout.frame_width + walker.radius - away * at.x;
    let vertical = rise / jetpack::RISE_SPEED;
    let horizontal =
        across / jetpack::AIR_SPEED + 0.5 * jetpack::AIR_SPEED / jetpack::AIR_ACCELERATION;
    (vertical.min(horizontal).max(0.) * FIXED_HZ as f32).ceil() as u64
}

/// How long a spaceling takes to run `distance` on the level, in the world's
/// units.
fn run_ticks(distance: f32, scale: f32) -> u64 {
    (distance / (RUN_SPEED * scale) * FIXED_HZ as f32).ceil() as u64
}

/// Whether a spaceling whose middle is at `at` has gone wholly out of view:
/// past the frame's side or its top, or below the hills.
fn out_of_view(layout: Layout, at: Vec2, scale: f32) -> bool {
    let walker = spec(scale);
    let half = walker.half_height();
    at.x.abs() - walker.radius > layout.bounds_max.x - layout.frame_width
        || at.y - half > layout.canopy_y
        || at.y + half < layout.floor_y
}

/// How a spaceling with its middle at `at` runs clear of a shell bursting at
/// `burst`: `away` from the winner, the way it will flee, past the burst if
/// the burst lies that way, or toward the winner if that way is blocked,
/// until its middle stands [`CLEAR`] from the burst. There is no dodge if it
/// stands clear already, or has no way clear.
fn dodge(
    world: &PhysicsWorld,
    at: Vec2,
    burst: Vec2,
    away: f32,
    scale: f32,
    spaceling: PhysicsId,
) -> Option<Dodge> {
    let clear = CLEAR * scale;
    let rise = at.y - burst.y;
    let across = (clear * clear - rise * rise).max(0.0).sqrt();
    let off = at.x - burst.x;
    if off.abs() >= across {
        return None;
    }
    let feet = at - Vec2::Y * spec(scale).half_height();
    [away, -away].into_iter().find_map(|direction| {
        let needed = across - off * direction;
        way_clear(world, feet, at.x + direction * needed, scale, spaceling).then_some(Dodge {
            direction,
            from: at.x,
            needed,
            stopped: false,
        })
    })
}

/// Look up and away for a clear way out of view, past the hills and any
/// standing clock digits. Once underway the suit can still hit anything moving
/// into its path.
fn sky_clear(
    world: &PhysicsWorld,
    layout: Layout,
    at: Vec2,
    away: f32,
    scale: f32,
    spaceling: PhysicsId,
) -> bool {
    let direction = Vec2::new(away * jetpack::AIR_SPEED, jetpack::RISE_SPEED).normalized();
    let side = layout.bounds_max.x - layout.frame_width;
    let to_top = (layout.canopy_y - at.y) / direction.y;
    let to_side = (side - away * at.x) / (away * direction.x);
    let reach = to_top.min(to_side);
    reach <= 0.0
        || world
            .cast_ray(
                at,
                direction,
                RayCastOptions {
                    max_distance: reach + spec(scale).half_height(),
                    collision_groups: PROBE_GROUPS,
                    exclude_entity: Some(spaceling),
                    ..Default::default()
                },
            )
            .is_none_or(|hit| hit.distance >= reach)
}

/// For a spaceling rebuilding its tank: where it stands beside the tank's
/// dirt, across, and where the rebuilt tank's hull will stand, and once the
/// dirt has set off, when the last cell is home.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pile {
    pub stand: f32,
    pub hull: Vec2,
    pub done: Option<u64>,
    /// Whether the winner saw the spaceling set off back to its dirt, and
    /// has yet to turn on it.
    pub watched: bool,
}

/// The winner's parting shot at a spaceling, and how the spaceling dodges
/// it, or its shot at a rebuilding tank's dirt.
pub struct Shot {
    /// The winner's aim at where the spaceling stood.
    pub aim: Aim,
    /// Which way the spaceling flees: away from the winner.
    pub away: f32,
    /// The shell, once the winner has fired it, and the event's tick it did.
    pub fired: Option<(ShotSource, u64)>,
    /// Where the spaceling traced the shell to burst, once it saw it coming,
    /// if it would burst within its reach.
    pub burst: Option<Vec2>,
    /// The spaceling's dodge, if it found the room to make one.
    pub dodge: Option<Dodge>,
    /// Where the shell burst, if it struck anything, and the event's tick it
    /// landed on.
    pub landed: Option<(Option<Vec2>, u64)>,
}

/// A spaceling's run clear of where a shell will burst.
#[derive(Debug, Clone, Copy)]
pub struct Dodge {
    /// Which way it runs, from where across, and how far it must go.
    pub direction: f32,
    pub from: f32,
    pub needed: f32,
    /// Whether it has stopped, clear of the burst or out of headway.
    pub stopped: bool,
}

/// A loser's spaceling that got out.
pub struct Survivor {
    /// The tank it came from.
    pub slot: usize,
    pub ejection: Ejection,
    /// The ending its roll drew.
    pub drawn: Ending,
    /// The ending it is on: the one it drew, or the rescue beam once that
    /// one falls back, and why it did.
    pub ending: Ending,
    pub fallback: Option<Fallback>,
    pub phase: Phase,
    /// The event's tick its tank blew up on.
    pub blast_tick: u64,
    /// The event's tick it began its phase on.
    pub since: u64,
    /// The spaceling, once it is out: thrown clear, or out of its pod.
    pub spaceling: Option<SpacelingAssembly>,
    /// Its pod, from the blast until the hills withdraw.
    pub pod: Option<BodyId>,
    /// Which way it faces: 1 to the right, -1 to the left.
    pub facing: f32,
    /// Where it last was: the spaceling, or its pod while it is sealed in.
    pub position: Vec2,
    /// What the beam lifts, and where from: the spaceling, or a pod it never
    /// climbed out of.
    pub lifted: Option<(BodyId, BodyMotion)>,
    /// For a spaceling the winner's beam takes: where it stood as the beam
    /// came, where the beam holds it, from the middle of the winner's hull,
    /// and what it draws it over.
    pub taken: Option<(BodyMotion, Vec2, Way)>,
    /// For a stowaway: its climb onto the winner's roof, in the frame of the
    /// winner's hull, from where it climbs on to where it rides. For a
    /// spaceling climbing into its rebuilt tank: its climb in, in the frame
    /// of that tank's hull.
    pub climb: Option<[Vec2; 4]>,
    /// For a spaceling the winner takes its parting shot at: the shot, from
    /// the winner's aim to where its shell burst. For one rebuilding its
    /// tank: the winner's shot at the dirt.
    pub shot: Option<Shot>,
    /// For a spaceling rebuilding its tank: where, and how far it has gone,
    /// and once the tank is whole, its hull.
    pub pile: Option<Pile>,
    pub tank: Option<BodyId>,
    /// Whether it has stood up since it got out.
    pub stood_up: bool,
    /// Whether it set out for the winner, so it runs on once back up.
    ran: bool,
    /// The tick it last made headway on, and where across it was.
    headway: (u64, f32),
    /// Whether it held its jump last tick, to jump a step.
    hopped: bool,
    /// The ticks its pod has lain still for, then it has stood still for.
    still: u32,
    /// Whether its pod has come down since it flew out.
    landed: bool,
    /// Whether the spaceling was already grounded on the previous step, so
    /// landing impacts are classified under the runner spec before switching
    /// to the walker spec.
    grounded: bool,
    /// The event's tick of its last request to get up.
    pressed: Option<u64>,
    /// The event's tick it found it had no room to get up on.
    blocked: Option<u64>,
}

impl Survivor {
    fn enter(&mut self, phase: Phase, tick: u64) {
        self.phase = phase;
        self.since = tick;
        self.still = 0;
    }

    /// Settles on the winner's roof at `tick`, facing the turret.
    fn ride(&mut self, tick: u64) {
        if let Some([.., deck]) = self.climb {
            self.facing = -deck.x.signum();
        }
        self.enter(Phase::Riding, tick);
    }

    /// Gives up its own ending for the rescue beam, `why`, and waves for it.
    fn fall_back(&mut self, why: Fallback, tick: u64) {
        self.ending = Ending::RescueBeam;
        self.fallback = Some(why);
        self.enter(Phase::Waving, tick);
    }

    /// Gives its spaceling a walker's gait again, after a run.
    fn walk(&mut self, scale: f32) {
        if let Some(spaceling) = &mut self.spaceling {
            assert!(spaceling.set_spec(spec(scale)), "a walker's spec");
        }
    }

    /// Gives its spaceling a runner's gait, to run from `x` across at `tick`.
    fn run(&mut self, scale: f32, x: f32, tick: u64) {
        if let Some(spaceling) = &mut self.spaceling {
            assert!(spaceling.set_spec(runner_spec(scale)), "a runner's spec");
        }
        self.headway = (tick, x);
    }

    /// Runs on at `tick` to stand beside its tank's dirt, or stands there
    /// already, facing where the tank will stand.
    fn return_to_pile(&mut self, scale: f32, tick: u64) {
        let pile = self.pile.expect("dirt to return to");
        let at = self.position.x;
        if (pile.stand - at).abs() <= REACH * scale {
            self.walk(scale);
            self.facing = (pile.hull.x - at).signum();
            self.enter(Phase::Rebuilding, tick);
        } else {
            self.facing = (pile.stand - at).signum();
            self.run(scale, at, tick);
            self.enter(Phase::Returning, tick);
        }
    }

    /// How far it has sunk from view through its rebuilt tank's hatch, from
    /// not at all to gone, at `tick`: over the last leg of its climb in.
    pub fn boarded(&self, tick: u64) -> f32 {
        match (self.phase, self.climb) {
            (Phase::Boarding, Some(path)) => {
                let lengths = [0, 1, 2].map(|leg| path[leg].distance_to(path[leg + 1]));
                let total: f32 = lengths.iter().sum();
                let u = (tick.saturating_sub(self.since) as f32 / BOARD_TICKS as f32).min(1.0);
                let along = u * u * (3.0 - 2.0 * u) * total;
                ((along - lengths[0] - lengths[1]) / lengths[2].max(f32::EPSILON)).clamp(0.0, 1.0)
            }
            (Phase::Aboard, _) => 1.0,
            _ => 0.0,
        }
    }

    /// Whether it has made no headway for `ticks`, having moved on from `x`
    /// at `tick`.
    fn stuck(&mut self, scale: f32, x: f32, tick: u64, ticks: u64) -> bool {
        if (x - self.headway.1).abs() >= HEADWAY * scale {
            self.headway = (tick, x);
        }
        tick - self.headway.0 >= ticks
    }

    /// How far its pod's hatch has swung open, from shut to wide open.
    pub fn hatch(&self, tick: u64) -> f32 {
        match self.phase {
            Phase::Sealed => 0.0,
            Phase::Opening => ((tick - self.since) as f32 / OPEN_TICKS as f32).min(1.0),
            // A pod the beam lifts out sealed stays shut.
            Phase::BeamedUp if self.pod_lifted() => 0.0,
            _ => 1.0,
        }
    }

    /// Whether the beam is lifting out the pod itself, still sealed.
    pub fn pod_lifted(&self) -> bool {
        self.lifted.is_some_and(|(body, _)| self.pod == Some(body))
    }

    /// How far its white flag is up at `tick`, from down to all the way.
    pub fn flag(&self, tick: u64) -> f32 {
        match self.phase {
            Phase::Surrendering => ((tick - self.since) as f32 / FLAG_TICKS as f32).min(1.0),
            Phase::Taken => 1.0,
            _ => 0.0,
        }
    }

    /// How far it has faded from view `phase_tick` ticks into the beam-up,
    /// from not at all to gone: as its own beam lifts it out, or as the
    /// winner it rides or goes with fades.
    pub fn fade(&self, phase_tick: u64) -> f32 {
        match self.phase {
            Phase::Riding | Phase::Taken => phase_tick as f32 / BEAM_UP_TICKS as f32,
            Phase::BeamedUp => Survivors::rescued(phase_tick),
            _ => 0.0,
        }
    }
}

/// The losers' spacelings that got out, from the blast until they leave.
pub struct Survivors {
    /// How each side's spaceling gets out if its tank blows up.
    pub rolls: [Option<Ejection>; 2],
    /// Each side's roll for its spaceling's ending.
    pub ending_rolls: [f64; 2],
    /// Whether the winner sees a spaceling go back to its tank's dirt.
    pub watched: bool,
    pub out: Vec<Survivor>,
    /// The smoke the pods left behind them as they flew.
    pub puffs: Vec<Puff>,
    /// Host units per duel unit.
    scale: f32,
    /// The launches' own stream, so they never move a roll.
    rng: StdRng,
    /// The spacelings knocked down since they got out, kept for the
    /// diagnostics once the beam takes them.
    knockdowns: [u64; 2],
}

impl Survivors {
    pub fn new(seed: u64, scale: f32) -> Self {
        Self {
            rolls: rolls(seed),
            ending_rolls: ending_rolls(seed),
            watched: rebuild::watched(seed),
            out: Vec::new(),
            puffs: Vec::new(),
            scale,
            rng: StdRng::seed_from_u64(seed ^ 0x4c41_554e_4348_4553),
            knockdowns: [0; 2],
        }
    }

    /// The survivor from the tank in `slot`, if its spaceling got out.
    pub fn get(&self, slot: usize) -> Option<&Survivor> {
        self.out.iter().find(|survivor| survivor.slot == slot)
    }

    /// The spaceling of the loser in `slot`, blowing up at `tick` as `tank`
    /// last stood, gets out if its roll says so, and draws its ending from
    /// those that fit, whether or not there is a winner in view. The clock
    /// has room for one stranded spaceling, so only one of a fight's two may
    /// draw that. It leaves toward the middle of the view.
    pub fn eject(
        &mut self,
        world: &mut PhysicsWorld,
        slot: usize,
        tank: &TankState,
        winner_in_view: bool,
        tick: u64,
    ) {
        let Some(ejection) = self.rolls[slot] else {
            return;
        };
        let scale = self.scale;
        let room = !self
            .out
            .iter()
            .any(|survivor| survivor.drawn == Ending::Stranded);
        let drawn = ending(self.ending_rolls[slot], winner_in_view, room);
        let hull = tank.motion;
        let [hatch, _] = tank.barrel;
        let arm = hatch - hull.position;
        let carried = hull.linear_velocity + Vec2::new(-arm.y, arm.x) * hull.angular_velocity;
        let inward = if hull.position.x > 0.0 { -1.0 } else { 1.0 };
        let mut survivor = Survivor {
            slot,
            ejection,
            drawn,
            ending: drawn,
            fallback: None,
            phase: Phase::Flying,
            blast_tick: tick,
            since: tick,
            spaceling: None,
            pod: None,
            facing: inward,
            position: hatch,
            lifted: None,
            taken: None,
            climb: None,
            shot: None,
            pile: None,
            tank: None,
            stood_up: false,
            ran: false,
            headway: (tick, hatch.x),
            hopped: false,
            still: 0,
            landed: false,
            grounded: false,
            pressed: None,
            blocked: None,
        };
        match ejection {
            Ejection::Thrown => {
                // Thrown up and away from the blast, past where most of the
                // pieces land, tumbling faster than the spaceling can keep
                // its feet, so it lands knocked down.
                let launch = carried
                    + Vec2::new(
                        inward * self.rng.random_range(7.0..10.0),
                        self.rng.random_range(9.0..12.0),
                    ) * scale;
                let spin =
                    self.rng.random_range(16.0..20.0) * if self.rng.random() { 1.0 } else { -1.0 };
                let angle = self.rng.random_range(-1.0..1.0);
                let motion = BodyMotion {
                    position: hatch,
                    angle,
                    linear_velocity: launch,
                    angular_velocity: spin,
                };
                survivor.spaceling = Some(self.insert_spaceling(world, slot, motion));
            }
            Ejection::Pod => {
                // Fired off like a shell, in a lower, shorter arc, and
                // turning slowly, so it mostly comes down on its base.
                let launch = carried
                    + Vec2::new(
                        inward * self.rng.random_range(7.0..10.0),
                        self.rng.random_range(11.0..14.0),
                    ) * scale;
                let motion = BodyMotion {
                    position: hatch,
                    angle: hull.angle,
                    linear_velocity: launch,
                    angular_velocity: self.rng.random_range(-1.2..1.2),
                };
                survivor.pod = Some(self.insert_pod(world, slot, motion));
                survivor.phase = Phase::Sealed;
            }
        }
        self.out.push(survivor);
    }

    /// Where a body `half` across fits clear of the hills, the dirt and the
    /// winner, from `position` up.
    fn clear_of(world: &PhysicsWorld, position: Vec2, half: Vec2) -> Vec2 {
        (0..=10)
            .map(|step| position + Vec2::Y * (step as f32 * 0.2 * half.y))
            .find(|&at| world.current_cuboid_is_clear(at, 0.0, half, wreck::GROUPS, &[]))
            .unwrap_or(position + Vec2::Y * (2.0 * half.y))
    }

    /// The spaceling from the tank in `slot`, set off with `motion`.
    fn insert_spaceling(
        &self,
        world: &mut PhysicsWorld,
        slot: usize,
        motion: BodyMotion,
    ) -> SpacelingAssembly {
        let spec = spec(self.scale);
        let position = Self::clear_of(
            world,
            motion.position,
            Vec2::new(spec.radius, spec.half_height()),
        );
        let entity = PhysicsId::new(canonical::TANKS_SURVIVORS.start + slot as u64);
        let spaceling = SpacelingAssembly::insert(world, entity, position, motion.angle, spec)
            .expect("the room kept for a survivor");
        world.set_velocity(
            spaceling.body(),
            motion.linear_velocity,
            motion.angular_velocity,
            true,
        );
        spaceling
    }

    fn insert_pod(&self, world: &mut PhysicsWorld, slot: usize, motion: BodyMotion) -> BodyId {
        let scale = self.scale;
        let position = Self::clear_of(world, motion.position, Vec2::new(0.48, 0.5) * scale);
        let entity = PhysicsId::new(canonical::TANKS_SURVIVORS.start + 2 + slot as u64);
        let mut shell = ColliderSpec::convex_polygon(
            ColliderId::new(entity, ColliderRole::PRIMARY, 0),
            POD.map(|corner| corner * scale).to_vec(),
        );
        shell.collision_groups = wreck::GROUPS;
        shell.friction = 0.6;
        shell.restitution = 0.0;
        // Its weight lies in its base, so it takes a steep landing to tip it
        // over, as a weighted toy's does.
        let mass = POD_AREA * scale * scale;
        shell.mass_properties = Some(ColliderMassProperties {
            center: Vec2::new(0.0, -0.3) * scale,
            mass,
            inertia: mass * 0.15 * scale * scale,
        });
        let body = BodyId::new(entity, BodyRole::PRIMARY);
        assert!(
            world.insert_body(
                body,
                BodySpec {
                    position,
                    angle: motion.angle,
                    linear_velocity: motion.linear_velocity,
                    angular_velocity: motion.angular_velocity,
                    linear_damping: 0.1,
                    // A pod that lands on its base soon stops rocking.
                    angular_damping: 1.5,
                    ccd_enabled: true,
                    ..BodySpec::default()
                },
                &[shell],
            ),
            "the room kept for a survivor"
        );
        body
    }

    /// Steers the spacelings before the arena's step at `tick`, in the fall
    /// the duel gives its bodies, `gravity`. Each stands where it is, and one
    /// that lies settled asks to get up, at most twice a second. One with no
    /// room to get up, under the dirt or a ledge, crawls out from under it,
    /// the way it faces and then back the other way. A stowaway runs for the
    /// `winner`, slowing as it comes up to it, and jumps the steps ahead of
    /// it. Climbing on, and on the winner's roof, it goes where the hull
    /// carries it. One the winner's beam has taken goes where the beam draws
    /// it. One dodging a parting shot runs clear of its burst, and one
    /// fleeing runs for the side, jumping the steps as a stowaway does, or
    /// rises on its jetpack.
    pub fn control(
        &mut self,
        world: &mut PhysicsWorld,
        gravity: Vec2,
        tick: u64,
        winner: Option<Winner>,
    ) {
        let scale = self.scale;
        let walker = spec(scale);
        for survivor in &mut self.out {
            let Some(spaceling) = &mut survivor.spaceling else {
                continue;
            };
            // Where it is once the arena has stepped: the event's tick has
            // moved on by then.
            let ticks = tick + 1 - survivor.since;
            match survivor.phase {
                Phase::BeamedUp | Phase::Fled | Phase::Lost => continue,
                Phase::Hopping => {
                    // Give a fresh press if a landing consumed the last
                    // one, including a touchdown just after starting up.
                    let grounded = spaceling.snapshot(world).unwrap().grounded();
                    survivor.hopped = ticks > 1 && !(grounded && survivor.hopped);
                    spaceling.apply_control(
                        world,
                        SpacelingControl {
                            walk: survivor.facing,
                            jump_held: survivor.hopped,
                        },
                        gravity,
                        DT,
                    );
                    continue;
                }
                Phase::Boarding => {
                    if let (Some(tank), Some(climb)) = (survivor.tank, survivor.climb)
                        && let Some(hull) = world.motion(tank)
                    {
                        let local = climbing(climb, ticks, BOARD_TICKS);
                        world.set_next_kinematic_pose(
                            spaceling.body(),
                            hull.position + local.rotate_radians(hull.angle),
                            hull.angle,
                        );
                    }
                    continue;
                }
                Phase::Climbing | Phase::Riding => {
                    if let (Some(winner), Some(climb)) = (winner, survivor.climb) {
                        let local = if survivor.phase == Phase::Riding {
                            climb[3]
                        } else {
                            climbing(climb, ticks, CLIMB_TICKS)
                        };
                        world.set_next_kinematic_pose(
                            spaceling.body(),
                            winner.hull.position + local.rotate_radians(winner.hull.angle),
                            winner.hull.angle,
                        );
                    }
                    continue;
                }
                Phase::Taken => {
                    if let (Some(winner), Some((from, beside, way))) = (winner, &survivor.taken) {
                        // Where the winner will be once the arena has
                        // stepped, should it still be rolling.
                        let hull =
                            winner.hull.position + winner.hull.linear_velocity / FIXED_HZ as f32;
                        world.set_next_kinematic_pose(
                            spaceling.body(),
                            taking(from.position, hull + *beside, ticks, way, scale),
                            from.angle,
                        );
                    }
                    continue;
                }
                _ => (),
            }
            let snapshot = spaceling.snapshot(world).expect("a survivor's spaceling");
            let press = snapshot.needs_get_up()
                && snapshot.contacts > 0
                && snapshot.motion.linear_velocity.length() < walker.balance.settle_speed
                && snapshot.motion.angular_velocity.abs() < walker.balance.settle_angular_speed
                && survivor
                    .pressed
                    .is_none_or(|pressed| tick - pressed >= PRESS_TICKS);
            if press {
                survivor.pressed = Some(tick);
            }
            let mut walk = if snapshot.needs_get_up()
                && snapshot.get_up_result == SpacelingGetUpResult::Blocked
            {
                let since = *survivor.blocked.get_or_insert(tick);
                if ((tick - since) / CRAWL_TICKS).is_multiple_of(2) {
                    survivor.facing
                } else {
                    -survivor.facing
                }
            } else {
                survivor.blocked = None;
                0.0
            };
            let mut hopping = false;
            let at = snapshot.motion.position;
            // Which way a runner runs, how fast, and how far it has to go: a
            // stowaway to the winner, and one rebuilding its tank to its
            // dirt, slowing as it comes up to it, and one dodging or fleeing
            // a parting shot as fast as it can.
            let run = match (survivor.phase, &survivor.shot) {
                (Phase::Running, _) => winner.map(|winner| {
                    let gap = winner.gap(at.x);
                    (
                        (winner.hull.position.x - at.x).signum(),
                        (gap / (SLOWING * scale)).clamp(0.3, 1.0),
                        gap - REACH * scale,
                    )
                }),
                (Phase::Returning, _) => survivor.pile.and_then(|pile| {
                    let gap = (pile.stand - at.x).abs();
                    // Once grounded within reach of the stand, brake in the
                    // runner's stance rather than keep pushing or hopping past
                    // it. Preserve directional steering while still airborne.
                    (!snapshot.grounded() || gap > REACH * scale).then(|| {
                        (
                            (pile.stand - at.x).signum(),
                            (gap / (SLOWING * scale)).clamp(0.3, 1.0),
                            gap,
                        )
                    })
                }),
                (Phase::Dodging, Some(shot)) => {
                    shot.dodge.filter(|dodge| !dodge.stopped).map(|dodge| {
                        let travel = (at.x - dodge.from).abs();
                        (dodge.direction, 1.0, dodge.needed - travel)
                    })
                }
                (Phase::Fleeing, Some(shot)) => Some((shot.away, 1.0, f32::INFINITY)),
                _ => None,
            };
            // A runner knocked about but not down rights itself as it runs.
            if let Some((dir, speed, clear)) = run
                && snapshot.balance == SpacelingBalance::Balanced
            {
                survivor.facing = dir;
                walk = dir * speed;
                if snapshot.grounded() {
                    hopping = hop(
                        world,
                        at - Vec2::Y * walker.half_height(),
                        dir,
                        snapshot.motion.linear_velocity.x.abs(),
                        clear,
                        scale,
                        spaceling.body().entity,
                    );
                }
            }
            // A jump takes a fresh press, so it lets go between jumps; hold
            // through ascent so fleeing survivors clear full-height obstacles.
            let jump = hopping && !survivor.hopped
                || survivor.hopped && snapshot.motion.linear_velocity.y > 0.0;
            survivor.hopped = jump;
            spaceling.apply_control(
                world,
                SpacelingControl {
                    walk,
                    jump_held: press || jump,
                },
                gravity,
                DT,
            );
        }
    }

    /// Notes where and when each shell the winner fired at a survivor or its
    /// dirt landed, once it has, after the `duel`'s step at `tick`, whatever
    /// the spaceling is doing and whatever the event's phase. One still
    /// dodging stops where it is, and it takes the blast at a walk.
    pub fn land(&mut self, duel: &HostedDuel, tick: u64) {
        let scale = self.scale;
        for survivor in &mut self.out {
            if let Some(shot) = &mut survivor.shot
                && let Some((source, _)) = shot.fired
                && shot.landed.is_none()
                && !duel.shells().any(|shell| shell.source == source)
            {
                let burst = duel.impacts().iter().find(|impact| impact.source == source);
                shot.landed = Some((burst.map(|impact| impact.point), tick));
                if let Some(dodge) = &mut shot.dodge {
                    dodge.stopped = true;
                }
                if survivor.phase == Phase::Dodging {
                    survivor.walk(scale);
                }
            }
        }
    }

    /// Follows the survivors after the arena's step at `tick`, with the
    /// `winner` as it stands and the aftermath at the latest over by
    /// `deadline`. A pod opens once it has lain still a moment, and its
    /// spaceling climbs out. A spaceling that has found its feet looks
    /// around, then waves for its beam. One that surrenders raises its white
    /// flag instead, and once it has held it up a moment with the winner's
    /// turret on it, the winner's beam takes it. A stowaway looks toward the
    /// winner, then runs to it if it has a way and the time, and climbs onto
    /// its roof. Without a winner, a way or the time, either waves for the
    /// rescue beam. The winner takes a parting shot at one that drew it with
    /// the `duel`, and the spaceling dodges, then flees. A spaceling, or a
    /// pod with its spaceling still in it, that leaves the view retires
    /// there.
    pub fn observe(
        &mut self,
        world: &mut PhysicsWorld,
        duel: &mut HostedDuel,
        layout: Layout,
        tick: u64,
        winner: Option<Winner>,
        deadline: u64,
    ) {
        let scale = self.scale;
        let outside =
            |point: Vec2| point.y < layout.bounds_min.y || point.x.abs() > layout.bounds_max.x;
        self.land(duel, tick);
        for index in 0..self.out.len() {
            let survivor = &mut self.out[index];
            let mut run = false;
            let mut climb = false;
            let mut take = false;
            let mut parting = false;
            match survivor.phase {
                Phase::Sealed | Phase::Opening => {
                    let pod = survivor.pod.expect("a sealed pod");
                    let motion = world.motion(pod).expect("a pod");
                    survivor.position = motion.position;
                    if outside(motion.position) {
                        world.remove_entity(pod.entity);
                        survivor.pod = None;
                        survivor.enter(Phase::Lost, tick);
                        continue;
                    }
                    if survivor.phase == Phase::Opening {
                        if tick - survivor.since >= OPEN_TICKS {
                            self.climb_out(world, index, motion, tick);
                        }
                        continue;
                    }
                    survivor.landed |= world
                        .surface_contacts(ColliderId::new(pod.entity, ColliderRole::PRIMARY, 0))
                        .next()
                        .is_some();
                    if motion.linear_velocity.length() < REST_SPEED * scale
                        && motion.angular_velocity.abs() < REST_SPIN
                    {
                        survivor.still += 1;
                    } else {
                        survivor.still = 0;
                    }
                    if survivor.still >= POD_WAIT_TICKS
                        || tick - survivor.blast_tick >= POD_OPEN_BY_TICKS
                    {
                        survivor.enter(Phase::Opening, tick);
                    } else if !survivor.landed
                        && (tick - survivor.blast_tick).is_multiple_of(POD_TRAIL_TICKS)
                    {
                        // From the base, where it was fired from.
                        let base = motion.position
                            + (Vec2::Y * (-0.45 * scale)).rotate_radians(motion.angle);
                        self.puffs.push(Puff { point: base, tick });
                    }
                }
                Phase::Climbing | Phase::Riding | Phase::Taken => {
                    let spaceling = survivor.spaceling.as_ref().expect("a spaceling carried");
                    survivor.position = world
                        .motion(spaceling.body())
                        .expect("a spaceling carried")
                        .position;
                    if survivor.phase == Phase::Climbing && tick - survivor.since >= CLIMB_TICKS {
                        survivor.ride(tick);
                    }
                }
                // Down through the hatch, it is in its tank.
                Phase::Boarding => {
                    let spaceling = survivor.spaceling.as_ref().expect("a spaceling boarding");
                    let body = spaceling.body();
                    survivor.position = world.motion(body).expect("a spaceling boarding").position;
                    if tick - survivor.since >= BOARD_TICKS {
                        world.remove_entity(body.entity);
                        survivor.spaceling = None;
                        survivor.enter(Phase::Aboard, tick);
                    }
                }
                // Its jetpack leaves a trail of smoke, and it is gone once
                // it has risen out of view.
                Phase::Hopping => {
                    let spaceling = survivor.spaceling.as_ref().expect("a spaceling hopping");
                    let suit = spaceling.snapshot(world).expect("a spaceling hopping");
                    let at = suit.motion.position;
                    self.knockdowns[survivor.slot] = suit.knockdowns;
                    survivor.position = at;
                    if out_of_view(layout, at, scale) || outside(at) {
                        world.remove_entity(spaceling.body().entity);
                        survivor.spaceling = None;
                        survivor.enter(Phase::Fled, tick);
                    } else if suit.needs_get_up()
                        || (suit.energy <= 0. && suit.motion.linear_velocity.dot(suit.up) <= 0.)
                    {
                        // A last puff may still carry it out. Ask for help
                        // only once that upward momentum is gone.
                        survivor.fall_back(Fallback::NoWay, tick);
                    } else if spaceling.jetpack().is_some_and(|pack| pack.active)
                        && (tick - survivor.since).is_multiple_of(JET_TRAIL_TICKS)
                    {
                        let nozzle =
                            Vec2::new(-survivor.facing * 0.33, -0.9) * (SUIT_SCALE * scale);
                        self.puffs.push(Puff {
                            point: at + nozzle,
                            tick,
                        });
                    }
                }
                Phase::Flying
                | Phase::GettingUp
                | Phase::ClimbingOut
                | Phase::LookingAround
                | Phase::Waving
                | Phase::Running
                | Phase::Surrendering
                | Phase::Covered
                | Phase::Dodging
                | Phase::Fleeing
                | Phase::Returning
                | Phase::Rebuilding => {
                    let spaceling = survivor.spaceling.as_ref().expect("a spaceling out");
                    let snapshot = spaceling.snapshot(world).expect("a survivor's spaceling");
                    let was_grounded = survivor.grounded;
                    survivor.grounded = snapshot.grounded();
                    let at = snapshot.motion.position;
                    survivor.position = at;
                    self.knockdowns[survivor.slot] = snapshot.knockdowns;
                    // One running from a parting shot gets away once it is
                    // out of view.
                    let fleeing = matches!(survivor.phase, Phase::Dodging | Phase::Fleeing);
                    if outside(at) || fleeing && out_of_view(layout, at, scale) {
                        world.remove_entity(spaceling.body().entity);
                        survivor.spaceling = None;
                        survivor.enter(if fleeing { Phase::Fled } else { Phase::Lost }, tick);
                        continue;
                    }
                    let standing = snapshot.balance == SpacelingBalance::Balanced
                        && snapshot.grounded()
                        && !snapshot.needs_get_up()
                        && snapshot.relative_speed.abs() < REST_SPEED * scale
                        && snapshot.motion.angular_velocity.abs() < REST_SPIN;
                    // A runner knocked about but not down rights itself as
                    // it goes.
                    let fallen = if survivor.ran || fleeing || survivor.phase == Phase::Returning {
                        snapshot.balance != SpacelingBalance::Balanced
                    } else {
                        snapshot.needs_get_up()
                    };
                    survivor.still = if standing { survivor.still + 1 } else { 0 };
                    let toward = winner.map(|winner| (winner.hull.position.x - at.x).signum());
                    match survivor.phase {
                        Phase::Flying | Phase::GettingUp | Phase::ClimbingOut
                            if survivor.still >= STAND_TICKS =>
                        {
                            survivor.stood_up = true;
                            if survivor.ending == Ending::Stowaway {
                                // A stowaway eyes the winner, and once it has
                                // set out, runs on.
                                survivor.facing = toward.unwrap_or(survivor.facing);
                                run = survivor.ran;
                            }
                            // Up again under fire, it dodges on, or flees
                            // once the shell has landed. Knocked down before
                            // the winner fired, it is aimed at afresh.
                            if survivor.ending == Ending::PartingShot {
                                parting = survivor
                                    .shot
                                    .as_ref()
                                    .is_some_and(|shot| shot.fired.is_some());
                                if !parting {
                                    survivor.shot = None;
                                }
                            }
                            // Up again on its way to its dirt, or beside it,
                            // it carries on.
                            let rebuilding =
                                survivor.ending == Ending::Rebuild && survivor.pile.is_some();
                            if rebuilding {
                                survivor.return_to_pile(scale, tick);
                            } else if !run && !parting {
                                survivor.enter(Phase::LookingAround, tick);
                            }
                        }
                        Phase::Flying if snapshot.contacts > 0 => {
                            survivor.enter(Phase::GettingUp, tick);
                        }
                        // Knocked over again, it gets up again.
                        Phase::LookingAround
                        | Phase::Waving
                        | Phase::Running
                        | Phase::Surrendering
                        | Phase::Covered
                        | Phase::Dodging
                        | Phase::Fleeing
                        | Phase::Returning
                        | Phase::Rebuilding
                            if fallen =>
                        {
                            survivor.enter(Phase::GettingUp, tick);
                        }
                        Phase::LookingAround if survivor.ending == Ending::PartingShot => {
                            parting = true;
                        }
                        Phase::Covered | Phase::Dodging | Phase::Fleeing => parting = true,
                        // It runs to stand beside its dirt, if it can be
                        // there with time to rebuild its tank and climb in.
                        Phase::Returning => {
                            let pile = survivor.pile.expect("dirt to return to");
                            let gap = (pile.stand - at.x).abs();
                            let left = pile
                                .done
                                .map_or(rebuild::REBUILD_TICKS, |done| done.saturating_sub(tick));
                            let walker = spec(scale);
                            // Wait until a full grounded controller update has
                            // classified any landing impact under the runner
                            // spec, and the survivor is upright and slowed to a
                            // walk, before dropping out of its runner's stance.
                            let travel = if gap <= REACH * scale {
                                0
                            } else {
                                2 * run_ticks(gap, scale)
                            };
                            if gap <= REACH * scale
                                && was_grounded
                                && snapshot.grounded()
                                && !snapshot.needs_get_up()
                                && snapshot.relative_speed.abs() <= walker.walk_speed
                                && snapshot.motion.linear_velocity.x.abs() <= walker.walk_speed
                                && snapshot.motion.angular_velocity.abs()
                                    < walker.balance.settle_angular_speed
                            {
                                survivor.walk(scale);
                                survivor.facing = (pile.hull.x - at.x).signum();
                                survivor.enter(Phase::Rebuilding, tick);
                            } else if survivor.stuck(scale, at.x, tick, STUCK_TICKS) {
                                survivor.fall_back(Fallback::NoWay, tick);
                            } else if tick + travel + left + BOARD_TICKS > deadline {
                                survivor.fall_back(Fallback::OutOfTime, tick);
                            }
                        }
                        Phase::LookingAround => {
                            let looked = tick - survivor.since;
                            match (survivor.ending, toward) {
                                (Ending::Stowaway, _) => run = looked >= SPOT_TICKS,
                                // One that rebuilds its tank waits, looking
                                // about, until the tank is all dirt.
                                (Ending::Rebuild, _) => {
                                    if looked > 0 && looked.is_multiple_of(LOOK_TICKS / 3) {
                                        survivor.facing = -survivor.facing;
                                    }
                                }
                                (Ending::Surrender, Some(toward)) if looked >= LOOK_TICKS => {
                                    survivor.facing = toward;
                                    if tick + FLAG_TICKS + WAVE_TICKS + TAKE_TICKS <= deadline {
                                        survivor.enter(Phase::Surrendering, tick);
                                    } else {
                                        survivor.fall_back(Fallback::OutOfTime, tick);
                                    }
                                }
                                (Ending::Surrender, None) if looked >= LOOK_TICKS => {
                                    survivor.fall_back(Fallback::NoWay, tick);
                                }
                                _ if looked >= LOOK_TICKS => survivor.enter(Phase::Waving, tick),
                                _ if looked == LOOK_TICKS / 3 || looked == 2 * LOOK_TICKS / 3 => {
                                    survivor.facing = -survivor.facing;
                                }
                                _ => (),
                            }
                        }
                        Phase::Running => match winner {
                            None => survivor.fall_back(Fallback::NoWay, tick),
                            Some(winner) => {
                                let gap = winner.gap(at.x);
                                if (at.x - survivor.headway.1).abs() >= HEADWAY * scale {
                                    survivor.headway = (tick, at.x);
                                }
                                if gap <= REACH * scale {
                                    climb = true;
                                } else if tick - survivor.headway.0 >= STUCK_TICKS {
                                    survivor.fall_back(Fallback::NoWay, tick);
                                } else if !in_time(gap, scale, tick, deadline, 0) {
                                    survivor.fall_back(Fallback::OutOfTime, tick);
                                }
                            }
                        },
                        // Its flag held up a moment with the winner's turret
                        // on it, the winner's beam takes it, if there is
                        // still time for it to.
                        Phase::Surrendering => match winner {
                            None => survivor.fall_back(Fallback::NoWay, tick),
                            Some(_) if tick + TAKE_TICKS > deadline => {
                                survivor.fall_back(Fallback::OutOfTime, tick);
                            }
                            Some(winner) => {
                                take = tick - survivor.since >= FLAG_TICKS + WAVE_TICKS
                                    && on_target(winner.barrel, at);
                            }
                        },
                        _ => (),
                    }
                }
                Phase::BeamedUp | Phase::Fled | Phase::Lost | Phase::Aboard | Phase::Stranded => (),
            }
            if parting {
                self.parting(world, duel, index, layout, tick, winner, deadline);
            } else if run {
                self.set_out(world, index, winner, tick, deadline);
            } else if climb {
                self.climb_on(world, index, winner.expect("a winner to climb"), tick);
            } else if take {
                self.take(
                    world,
                    index,
                    layout,
                    winner.expect("a winner to take it"),
                    tick,
                );
            }
            // The winner's shot at a tank's dirt goes on whatever its
            // spaceling is doing.
            let survivor = &self.out[index];
            if survivor.ending == Ending::Rebuild && survivor.pile.is_some() {
                self.race(world, duel, index, tick, winner);
            }
        }
    }

    /// The survivor that drew the rebuild and is still on it, if any.
    pub fn rebuilding(&self) -> Option<usize> {
        self.out
            .iter()
            .position(|survivor| survivor.ending == Ending::Rebuild)
    }

    /// Sends the spaceling of survivor `index`, which rebuilds its tank, to
    /// stand at `stand` across beside the tank's dirt at `tick`, the tank's
    /// hull to stand at `hull`. It runs there if it has a way over the hills,
    /// and the time to get there, see the tank rebuilt and climb in before
    /// `deadline`. Otherwise it waves for the rescue beam.
    pub fn send_to_pile(
        &mut self,
        world: &PhysicsWorld,
        index: usize,
        (hull, stand): (Vec2, f32),
        tick: u64,
        deadline: u64,
    ) {
        let scale = self.scale;
        let walker = spec(scale);
        let watched = self.watched;
        let survivor = &mut self.out[index];
        let spaceling = survivor.spaceling.as_ref().expect("a spaceling rebuilding");
        let at = survivor.position;
        let gap = (stand - at.x).abs();
        let feet = at - Vec2::Y * walker.half_height();
        if !way_clear(world, feet, stand, scale, spaceling.body().entity) {
            survivor.fall_back(Fallback::NoWay, tick);
        } else if tick
            + 2 * run_ticks(gap, scale)
            + rebuild::REBUILD_TICKS
            + BOARD_TICKS
            + SET_OUT_SPARE_TICKS
            > deadline
        {
            survivor.fall_back(Fallback::OutOfTime, tick);
        } else {
            survivor.pile = Some(Pile {
                stand,
                hull,
                done: None,
                watched,
            });
            survivor.return_to_pile(scale, tick);
        }
    }

    /// The dirt of survivor `index`'s tank has set off home, and the last
    /// cell will be home on the event's tick `done`.
    pub fn crawling(&mut self, index: usize, done: u64) {
        let pile = self.out[index].pile.as_mut().expect("dirt crawling home");
        pile.done = Some(done);
    }

    /// Survivor `index` gives up rebuilding its tank at `tick`, `why`, and
    /// waves for the rescue beam.
    pub fn give_up(&mut self, index: usize, why: Fallback, tick: u64) {
        let survivor = &mut self.out[index];
        if survivor.ending == Ending::Rebuild {
            survivor.fall_back(why, tick);
        }
    }

    /// The winner's shot at the dirt of survivor `index`'s tank, at `tick`.
    /// A `winner` that saw the spaceling go back to its dirt, standing on its
    /// wheels and far enough off, turns on where the tank will stand and
    /// plots a shot there with the `duel`, a share of the arcs each tick, as
    /// it does a parting shot. A moment after the dirt sets off, once its
    /// barrel lies along the arc it chose, it fires, if its shell will land
    /// before the last cell is home. Otherwise it holds its fire.
    fn race(
        &mut self,
        world: &mut PhysicsWorld,
        duel: &mut HostedDuel,
        index: usize,
        tick: u64,
        winner: Option<Winner>,
    ) {
        let scale = self.scale;
        let survivor = &mut self.out[index];
        let pile = survivor.pile.as_mut().expect("dirt to rebuild from");
        let upright = |winner: &Winner| winner.hull.angle.cos() >= UPRIGHT;
        if pile.watched {
            pile.watched = false;
            if let Some(winner) = winner.filter(|winner| {
                upright(winner) && winner.hull.position.distance_to(pile.hull) >= SHOT_RANGE * scale
            }) {
                let ground = pile.hull - Vec2::Y * (rebuild::RESTS * scale);
                survivor.shot = Some(Shot {
                    aim: duel.aim_at(world, winner.slot, ground),
                    away: survivor.facing,
                    fired: None,
                    burst: None,
                    dodge: None,
                    landed: None,
                });
            }
            return;
        }
        let Some(shot) = survivor.shot.as_mut().filter(|shot| shot.fired.is_none()) else {
            return;
        };
        let Some(winner) = winner.filter(upright) else {
            survivor.shot = None;
            return;
        };
        duel.plot(world, &mut shot.aim);
        let Some(done) = pile.done.filter(|&done| {
            tick >= done - rebuild::REBUILD_TICKS + REACTION_TICKS && shot.aim.plotted()
        }) else {
            return;
        };
        match (shot.aim.direction(), shot.aim.flight_ticks()) {
            (Some(direction), Some(flight))
                if tick + u64::from(flight) + REACTION_TICKS <= done =>
            {
                if on_target(winner.barrel, winner.barrel[0] + direction) {
                    match duel.fire_aim(world, &shot.aim) {
                        Some(source) => shot.fired = Some((source, tick)),
                        None => survivor.shot = None,
                    }
                }
            }
            _ => survivor.shot = None,
        }
    }

    /// The spaceling of survivor `index` climbs into its rebuilt tank, whose
    /// hull is `tank` with `half` its extents, at `tick`: up the hull's side
    /// to the edge of its roof, onto the turret and down through its hatch.
    /// From here the hull carries it, and it pushes nothing.
    pub fn board(
        &mut self,
        world: &mut PhysicsWorld,
        index: usize,
        tank: BodyId,
        half: Vec2,
        tick: u64,
    ) {
        let scale = self.scale;
        let walker = spec(scale);
        let survivor = &mut self.out[index];
        let spaceling = survivor.spaceling.as_ref().expect("a spaceling boarding");
        let body = spaceling.body();
        let at = world.motion(body).expect("a spaceling boarding").position;
        let hull = world.motion(tank).expect("a rebuilt tank");
        let local = (at - hull.position).rotate_radians(-hull.angle);
        let side = if local.x < 0.0 { -1.0 } else { 1.0 };
        let edge = Vec2::new(
            side * (half.x + walker.radius + 0.05 * scale),
            half.y + walker.half_height() + 0.05 * scale,
        );
        let pivot = rebuild::PIVOT * scale;
        let top = Vec2::new(
            0.0,
            pivot + wreck::TURRET_RADIUS * scale + walker.half_height() + 0.05 * scale,
        );
        let hatch = Vec2::new(0.0, pivot);
        world.set_body_kind(body, BodyKind::KinematicPosition, true);
        world.set_collision_groups(spaceling.collider(), CollisionGroups::NONE);
        survivor.climb = Some([local, edge, top, hatch]);
        survivor.tank = Some(tank);
        survivor.facing = -side;
        survivor.enter(Phase::Boarding, tick);
    }

    /// The spaceling of survivor `index` climbs out of its pod, lying at
    /// `pod` with its hatch wide open, at `tick`. It hops out over the side
    /// it faces.
    fn climb_out(&mut self, world: &mut PhysicsWorld, index: usize, pod: BodyMotion, tick: u64) {
        let scale = self.scale;
        let survivor = &self.out[index];
        let (slot, facing) = (survivor.slot, survivor.facing);
        let up = Vec2::Y.rotate_radians(pod.angle);
        let spec = spec(scale);
        let hatch = pod.position + up * (0.5 * scale) + Vec2::Y * spec.half_height();
        let motion = BodyMotion {
            position: hatch,
            angle: 0.0,
            linear_velocity: (up * 1.5 + Vec2::new(facing * 1.5, 2.5)) * scale,
            angular_velocity: 0.0,
        };
        let spaceling = self.insert_spaceling(world, slot, motion);
        let survivor = &mut self.out[index];
        survivor.position = world.motion(spaceling.body()).unwrap().position;
        survivor.spaceling = Some(spaceling);
        survivor.enter(Phase::ClimbingOut, tick);
    }

    /// The stowaway of survivor `index` sets out for the `winner` at `tick`,
    /// at a run, if it has a way over the hills to it and the time to get
    /// there before `deadline`, and waves for the rescue beam if it has not.
    fn set_out(
        &mut self,
        world: &PhysicsWorld,
        index: usize,
        winner: Option<Winner>,
        tick: u64,
        deadline: u64,
    ) {
        let scale = self.scale;
        let half_height = spec(scale).half_height();
        let survivor = &mut self.out[index];
        let spaceling = survivor.spaceling.as_mut().expect("a stowaway");
        let at = survivor.position;
        let clear = winner.is_some_and(|winner| {
            // Only a winner standing on its wheels has a roof to ride.
            if winner.hull.angle.cos() < 0.8 {
                return false;
            }
            let near = if at.x < winner.hull.position.x {
                winner.bounds[0].x - REACH * scale
            } else {
                winner.bounds[1].x + REACH * scale
            };
            way_clear(
                world,
                at - Vec2::Y * half_height,
                near,
                scale,
                spaceling.body().entity,
            )
        });
        if !clear {
            survivor.fall_back(Fallback::NoWay, tick);
        } else if winner.is_some_and(|winner| {
            !in_time(winner.gap(at.x), scale, tick, deadline, SET_OUT_SPARE_TICKS)
        }) {
            survivor.fall_back(Fallback::OutOfTime, tick);
        } else {
            assert!(spaceling.set_spec(runner_spec(scale)), "a runner's spec");
            survivor.ran = true;
            survivor.headway = (tick, at.x);
            survivor.enter(Phase::Running, tick);
        }
    }

    /// The stowaway of survivor `index`, beside the `winner` at `tick`,
    /// climbs onto its roof, behind the turret, clear of the barrel. One that
    /// came up on the barrel's side climbs over the turret. From here the
    /// hull carries it, and it pushes nothing.
    fn climb_on(&mut self, world: &mut PhysicsWorld, index: usize, winner: Winner, tick: u64) {
        let scale = self.scale;
        let walker = spec(scale);
        let survivor = &mut self.out[index];
        let spaceling = survivor.spaceling.as_ref().expect("a stowaway");
        let body = spaceling.body();
        let at = world.motion(body).expect("a stowaway").position;
        let local = |point: Vec2| (point - winner.hull.position).rotate_radians(-winner.hull.angle);
        let side = (at.x - winner.hull.position.x).signum();
        let [pivot, muzzle] = winner.barrel.map(local);
        let aim = muzzle.x - pivot.x;
        let back = if aim.abs() < 0.1 * scale {
            side
        } else {
            -aim.signum()
        };
        let roof = winner.half.y + walker.half_height();
        let edge = Vec2::new(
            side * (winner.half.x + walker.radius + 0.05 * scale),
            roof + 0.05 * scale,
        );
        let over = if back == side {
            edge
        } else {
            Vec2::new(
                pivot.x,
                pivot.y + wreck::TURRET_RADIUS * scale + walker.half_height() + 0.1 * scale,
            )
        };
        // On the roof between the turret and its back edge.
        let deck = Vec2::new(back * (winner.half.x - 0.55 * scale), roof + 0.02 * scale);
        world.set_body_kind(body, BodyKind::KinematicPosition, true);
        world.set_collision_groups(spaceling.collider(), CollisionGroups::NONE);
        survivor.climb = Some([local(at), edge, over, deck]);
        survivor.facing = -side;
        survivor.enter(Phase::Climbing, tick);
    }

    /// The `winner`'s beam takes the spaceling of survivor `index`, which
    /// surrendered to it, at `tick`, to draw it to the winner's side under
    /// the face of `layout`. From here the beam carries it, and it pushes
    /// nothing.
    fn take(
        &mut self,
        world: &mut PhysicsWorld,
        index: usize,
        layout: Layout,
        winner: Winner,
        tick: u64,
    ) {
        let scale = self.scale;
        let survivor = &mut self.out[index];
        let spaceling = survivor
            .spaceling
            .as_ref()
            .expect("a spaceling that surrendered");
        let body = spaceling.body();
        let from = world.motion(body).expect("a spaceling that surrendered");
        let side = (from.position.x - winner.hull.position.x).signum();
        world.set_body_kind(body, BodyKind::KinematicPosition, true);
        world.set_collision_groups(spaceling.collider(), CollisionGroups::NONE);
        let beside = Vec2::new(side * (winner.half.x + BESIDE.x * scale), BESIDE.y * scale);
        let way = take_way(
            world,
            from.position,
            winner.hull.position + beside,
            super::field_top(layout),
            scale,
        );
        survivor.taken = Some((from, beside, way));
        survivor.enter(Phase::Taken, tick);
    }

    /// The winner's parting shot at survivor `index`, and the spaceling's
    /// dodge, at `tick`. Having looked around a moment, it sees the
    /// `winner`'s turret turn onto it, as the winner plots a shot at where
    /// it stands with the `duel`, a share of the arcs each tick. Once the
    /// barrel lies along the arc it chose, the winner fires, if the shell's
    /// flight and an escape still fit before `deadline`. A moment later the
    /// spaceling sees the shell coming, traces where it will burst and runs
    /// clear of it. A moment after the shell lands, it flees. With no shot or
    /// no time for one, it waves for the rescue beam instead. Knocked down
    /// before the winner fires, it is aimed at afresh once it is up.
    #[allow(clippy::too_many_arguments)]
    fn parting(
        &mut self,
        world: &mut PhysicsWorld,
        duel: &mut HostedDuel,
        index: usize,
        layout: Layout,
        tick: u64,
        winner: Option<Winner>,
        deadline: u64,
    ) {
        let scale = self.scale;
        let survivor = &mut self.out[index];
        let entity = survivor
            .spaceling
            .as_ref()
            .expect("a spaceling out")
            .body()
            .entity;
        let at = survivor.position;
        let Some(shot) = &mut survivor.shot else {
            let looked = tick - survivor.since;
            if looked == SPOT_TICKS / 2 {
                survivor.facing = -survivor.facing;
            }
            if looked < SPOT_TICKS {
                return;
            }
            match winner {
                Some(winner)
                    if winner.hull.angle.cos() >= UPRIGHT
                        && winner.hull.position.distance_to(at) >= SHOT_RANGE * scale =>
                {
                    survivor.facing = (winner.hull.position.x - at.x).signum();
                    survivor.shot = Some(Shot {
                        aim: duel.aim_at(world, winner.slot, at),
                        away: -survivor.facing,
                        fired: None,
                        burst: None,
                        dodge: None,
                        landed: None,
                    });
                    survivor.enter(Phase::Covered, tick);
                }
                _ => survivor.fall_back(Fallback::NoShot, tick),
            }
            return;
        };
        match (shot.fired, shot.landed) {
            // Covered, as the winner plots its shot and its turret turns
            // onto the arc.
            (None, _) => {
                let Some(winner) = winner.filter(|winner| winner.hull.angle.cos() >= UPRIGHT)
                else {
                    survivor.fall_back(Fallback::NoShot, tick);
                    return;
                };
                duel.plot(world, &mut shot.aim);
                if !shot.aim.plotted() {
                    return;
                }
                let (Some(direction), Some(flight)) =
                    (shot.aim.direction(), shot.aim.flight_ticks())
                else {
                    survivor.fall_back(Fallback::NoShot, tick);
                    return;
                };
                let side = shot.away * (layout.bounds_max.x - layout.frame_width);
                let escape = hop_ticks(layout, at, shot.away, scale)
                    .min(2 * run_ticks((side - at.x).abs(), scale));
                if tick + u64::from(flight) + REACTION_TICKS + escape + SHOT_SPARE_TICKS > deadline
                {
                    survivor.fall_back(Fallback::OutOfTime, tick);
                } else if on_target(winner.barrel, winner.barrel[0] + direction) {
                    match duel.fire_aim(world, &shot.aim) {
                        Some(source) => shot.fired = Some((source, tick)),
                        None => survivor.fall_back(Fallback::NoShot, tick),
                    }
                }
            }
            (Some((source, fired)), None) => {
                if survivor.phase == Phase::Dodging {
                    // It runs until it stands clear, or makes no headway,
                    // and stops at a runner's pace.
                    if let Some(dodge) = shot.dodge.filter(|dodge| !dodge.stopped)
                        && ((at.x - dodge.from) * dodge.direction >= dodge.needed
                            || survivor.stuck(scale, at.x, tick, DODGE_STUCK_TICKS))
                        && let Some(dodge) = &mut survivor.shot.as_mut().expect("a shot").dodge
                    {
                        dodge.stopped = true;
                    }
                } else if tick - fired >= REACTION_TICKS {
                    // It sees the shell coming, and traces where it bursts,
                    // passing through it, as a dodging CPU's trace passes
                    // through its own hull.
                    shot.burst = duel.landing(world, source, Some(entity));
                    shot.dodge = shot
                        .burst
                        .and_then(|burst| dodge(world, at, burst, shot.away, scale, entity));
                    if let Some(dodge) = shot.dodge {
                        survivor.facing = dodge.direction;
                        survivor.run(scale, at.x, tick);
                    }
                    survivor.enter(Phase::Dodging, tick);
                }
            }
            (Some(_), Some((_, landed))) => {
                if survivor.phase == Phase::Fleeing {
                    if survivor.stuck(scale, at.x, tick, STUCK_TICKS) {
                        survivor.fall_back(Fallback::NoWay, tick);
                    }
                } else if tick - landed >= REACTION_TICKS {
                    self.flee(world, index, layout, tick, deadline);
                }
            }
        }
    }

    /// The spaceling of survivor `index` flees at `tick`, once the winner's
    /// parting shell has landed: off the side of the battlefield, away from
    /// the winner, if it has a way there and can get there soon, or else up
    /// and out of view on its jetpack. A run that would take too long it
    /// takes only when the sky is not clear. With no way out, or no time
    /// before `deadline`, it waves for the rescue beam.
    fn flee(
        &mut self,
        world: &mut PhysicsWorld,
        index: usize,
        layout: Layout,
        tick: u64,
        deadline: u64,
    ) {
        let scale = self.scale;
        let walker = spec(scale);
        let survivor = &mut self.out[index];
        let away = survivor.shot.as_ref().expect("a parting shot").away;
        let spaceling = survivor.spaceling.as_ref().expect("a spaceling out");
        let body = spaceling.body();
        let at = survivor.position;
        let feet = at - Vec2::Y * walker.half_height();
        // Just short of the frame, where the hills end. Over the hills it
        // may take twice as long as on the level.
        let side = away * (layout.bounds_max.x - layout.frame_width - scale);
        let run = run_ticks((side - at.x).abs(), scale);
        let runs = way_clear(world, feet, side, scale, body.entity)
            && tick + 2 * run + SHOT_SPARE_TICKS <= deadline;
        let hop = hop_ticks(layout, at, away, scale);
        let lift = world.gravity().length() * hop as f32 * DT
            + (jetpack::RISE_SPEED - walker.jump_speed).max(0.);
        let charge = JUMP_TAKEOFF_ENERGY + lift / (jetpack::THRUST * jetpack::BURN_SECONDS);
        let hops = tick + hop + SHOT_SPARE_TICKS <= deadline
            && spaceling.energy() >= charge
            && sky_clear(world, layout, at, away, scale, body.entity);
        survivor.facing = away;
        if runs && (run <= FLEE_RUN_TICKS || !hops) {
            survivor.run(scale, at.x, tick);
            survivor.enter(Phase::Fleeing, tick);
        } else if hops {
            survivor.walk(scale);
            let suit = survivor.spaceling.as_mut().expect("a spaceling out");
            assert!(suit.equip_jetpack(suit.energy()));
            survivor.enter(Phase::Hopping, tick);
        } else {
            let time = tick + hop.min(2 * run) + SHOT_SPARE_TICKS <= deadline;
            survivor.fall_back(
                if time {
                    Fallback::NoWay
                } else {
                    Fallback::OutOfTime
                },
                tick,
            );
        }
    }

    /// Whether every survivor is ready to leave at `tick`, or lost, so the
    /// aftermath can end: one has waved long enough for its beam, sat on
    /// the winner's roof a moment, been drawn to the winner's side or fled.
    /// A parting shell still in the air holds the aftermath until it lands,
    /// even once its spaceling has fled. Without a survivor, it can.
    pub fn ready(&self, tick: u64) -> bool {
        self.out.iter().all(|survivor| {
            let flying = survivor
                .shot
                .as_ref()
                .is_some_and(|shot| shot.fired.is_some() && shot.landed.is_none());
            !flying
                && match survivor.phase {
                    Phase::Lost
                    | Phase::BeamedUp
                    | Phase::Fled
                    | Phase::Aboard
                    | Phase::Stranded => true,
                    Phase::Waving => tick - survivor.since >= WAVE_TICKS,
                    Phase::Riding => tick - survivor.since >= RIDE_TICKS,
                    Phase::Taken => tick - survivor.since >= TAKE_TICKS,
                    _ => false,
                }
        })
    }

    /// The longest the aftermath waits for the survivors: long enough for
    /// the longest ending any of them drew, or for a spaceling that waves
    /// for the rescue beam.
    pub fn aftermath_ticks(&self) -> u64 {
        self.out
            .iter()
            .map(|survivor| match survivor.drawn {
                Ending::RescueBeam | Ending::Stranded => RESCUE_BY_TICKS,
                Ending::Stowaway | Ending::Surrender => AFTERMATH_TICKS,
                Ending::PartingShot => PARTING_TICKS,
                Ending::Rebuild => REBUILD_BY_TICKS,
            })
            .max()
            .unwrap_or(RESCUE_BY_TICKS)
    }

    /// The survivors the winner's beam carries up with its hull, with their
    /// bodies as they stand: the stowaways on its roof, or still climbing
    /// on, and those it has taken.
    pub fn riders(&mut self, world: &PhysicsWorld, tick: u64) -> Vec<(BodyId, BodyMotion)> {
        let mut riders = Vec::new();
        for survivor in &mut self.out {
            if !matches!(
                survivor.phase,
                Phase::Climbing | Phase::Riding | Phase::Taken
            ) {
                continue;
            }
            if survivor.phase == Phase::Climbing {
                survivor.ride(tick);
            }
            let body = survivor.spaceling.as_ref().expect("a rider").body();
            riders.push((body, world.motion(body).expect("a rider")));
        }
        riders
    }

    /// Starts the beams that lift out the survivors still in view at `tick`
    /// that the winner's beam does not carry: each spaceling standing or as
    /// it lies, or in its pod if it never climbed out. One whose own ending
    /// had not finished falls back to the rescue beam: out of time, or with
    /// no way once the `winner` has gone. No beam comes for one that drew
    /// none and has waved for it: it turns to watch the winner go. Answers
    /// whether there are any beams.
    pub fn begin_rescue(
        &mut self,
        world: &mut PhysicsWorld,
        tick: u64,
        winner: Option<Winner>,
    ) -> bool {
        let mut any = false;
        for survivor in &mut self.out {
            if matches!(
                survivor.phase,
                Phase::Lost
                    | Phase::BeamedUp
                    | Phase::Fled
                    | Phase::Climbing
                    | Phase::Riding
                    | Phase::Taken
                    | Phase::Aboard
                    | Phase::Stranded
            ) {
                continue;
            }
            if survivor.ending == Ending::Stranded && survivor.phase == Phase::Waving {
                if let Some(winner) = winner {
                    survivor.facing = (winner.hull.position.x - survivor.position.x).signum();
                }
                survivor.enter(Phase::Stranded, tick);
                continue;
            }
            if survivor.ending != Ending::RescueBeam {
                // One left behind that never found its feet ran out of time.
                let stranded = survivor.ending == Ending::Stranded;
                survivor.ending = Ending::RescueBeam;
                survivor.fallback = Some(if winner.is_some() || stranded {
                    Fallback::OutOfTime
                } else {
                    Fallback::NoWay
                });
            }
            let body = survivor
                .spaceling
                .as_ref()
                .map(SpacelingAssembly::body)
                .or(survivor.pod)
                .expect("a survivor in view");
            let motion = world.motion(body).expect("a survivor's body");
            world.set_body_kind(body, BodyKind::KinematicPosition, true);
            survivor.lifted = Some((body, motion));
            survivor.enter(Phase::BeamedUp, tick);
            any = true;
        }
        any
    }

    /// Lifts each survivor `phase_tick` ticks into the beam-up, before the
    /// arena's step: its own beam comes down on it, then lifts it up below the
    /// standing digits. Those the winner's beam carries, it follows as they go.
    pub fn lift(&mut self, world: &mut PhysicsWorld, layout: Layout, phase_tick: u64) {
        let rise = BEAM_UP_TICKS - RESCUE_DESCENT_TICKS;
        let ceiling = super::digits::bottom(layout) - 0.25 * self.scale;
        let half_height = spec(self.scale).half_height();
        for survivor in &mut self.out {
            if let (Phase::Riding | Phase::Taken, Some(spaceling)) =
                (survivor.phase, &survivor.spaceling)
            {
                survivor.position = world.motion(spaceling.body()).expect("a rider").position;
            }
            let Some((body, from)) = survivor.lifted else {
                continue;
            };
            let t = ((phase_tick + 1).saturating_sub(RESCUE_DESCENT_TICKS) as f32 / rise as f32)
                .min(1.0);
            let body_top = from.position.y
                + if survivor.pod_lifted() {
                    0.5 * self.scale
                } else {
                    half_height
                };
            let distance = (RESCUE_RISE * self.scale).min((ceiling - body_top).max(0.0));
            let position = from.position + Vec2::Y * (distance * t);
            world.set_next_kinematic_pose(body, position, from.angle);
            survivor.position = position;
        }
    }

    /// A spaceling left behind stands where it is through the beam-up, in
    /// the fall the duel gives its bodies, `gravity`.
    pub fn stand(&mut self, world: &mut PhysicsWorld, gravity: Vec2) {
        for survivor in &mut self.out {
            if let (Phase::Stranded, Some(spaceling)) = (survivor.phase, &mut survivor.spaceling) {
                spaceling.apply_control(world, SpacelingControl::default(), gravity, DT);
            }
        }
    }

    /// As the hills withdraw, the spaceling they leave behind is the
    /// fight's no longer: answers it as it stands, falling as the duel's
    /// bodies do by `fall`, with the fight's `seed`, for the clock to take.
    pub fn strand(
        &mut self,
        world: &mut PhysicsWorld,
        fall: f32,
        seed: u64,
    ) -> Option<crate::stranded::Strand> {
        let survivor = self
            .out
            .iter_mut()
            .find(|survivor| survivor.phase == Phase::Stranded && survivor.spaceling.is_some())?;
        let pilot = survivor.spaceling.take()?;
        let body = pilot.body();
        let motion = world.motion(body)?;
        world.remove_entity(body.entity);
        survivor.position = motion.position;
        Some(crate::stranded::Strand {
            slot: survivor.slot,
            motion,
            facing: survivor.facing,
            scale: self.scale,
            fall,
            energy: pilot.energy(),
            seed,
        })
    }

    /// How far into the beam-up a survivor its own beam lifts rises and
    /// fades, at `phase_tick` ticks: none while its beam comes down, to
    /// gone.
    pub fn rescued(phase_tick: u64) -> f32 {
        let rise = BEAM_UP_TICKS - RESCUE_DESCENT_TICKS;
        (phase_tick.saturating_sub(RESCUE_DESCENT_TICKS) as f32 / rise as f32).min(1.0)
    }

    /// Where the winner's turret turns, about its barrel's `pivot`: onto a
    /// spaceling that surrenders, from when its flag goes up, and as the
    /// winner's beam draws it in; onto one it covers for its parting shot,
    /// then along the arc it plots; and onto where a tank its dirt is
    /// rebuilding will stand, then along the arc it plots, until it fires.
    pub fn target(&self, pivot: Vec2) -> Option<Vec2> {
        self.out.iter().find_map(|survivor| match survivor.phase {
            Phase::Surrendering | Phase::Taken => Some(survivor.position),
            Phase::Covered => Some(
                survivor
                    .shot
                    .as_ref()
                    .and_then(|shot| shot.aim.direction())
                    .map_or(survivor.position, |direction| pivot + direction),
            ),
            _ if survivor.ending == Ending::Rebuild => {
                let pile = survivor.pile?;
                let shot = survivor.shot.as_ref().filter(|shot| shot.fired.is_none())?;
                Some(
                    shot.aim
                        .direction()
                        .map_or(pile.hull, |direction| pivot + direction),
                )
            }
            _ => None,
        })
    }

    /// Throws the spacelings and pods about a parting shell's `burst`: a pod
    /// as the duel's bursts throw its dirt, and a spaceling hard enough near
    /// the burst to knock it off its feet. Those carried, hopping, climbing
    /// into a tank or lifted stay as they are.
    pub fn shove(&self, world: &mut PhysicsWorld, burst: Vec2) {
        let scale = self.scale;
        let free = || {
            self.out.iter().filter(|survivor| {
                survivor.lifted.is_none()
                    && !matches!(
                        survivor.phase,
                        Phase::Climbing
                            | Phase::Riding
                            | Phase::Taken
                            | Phase::Hopping
                            | Phase::Boarding
                    )
            })
        };
        RadialImpulse {
            center: burst,
            radius: SHOVE_REACH * scale,
            speed: SHOVE_SPEED * scale,
        }
        .apply(
            world,
            free().filter_map(|survivor| survivor.spaceling.as_ref().map(SpacelingAssembly::body)),
        );
        RadialImpulse {
            center: burst,
            radius: PUSH_REACH * scale,
            speed: PUSH_SPEED * scale,
        }
        .apply(world, free().filter_map(|survivor| survivor.pod));
    }

    /// Whether a parting shell is in the air, or landed within `ticks` of
    /// `tick`.
    pub fn shelling(&self, tick: u64, ticks: u64) -> bool {
        self.out.iter().any(|survivor| {
            survivor
                .shot
                .as_ref()
                .is_some_and(|shot| match (shot.fired, shot.landed) {
                    (Some(_), None) => true,
                    (_, Some((_, landed))) => tick < landed + ticks,
                    _ => false,
                })
        })
    }

    /// The spaceling the winner's beam has taken, if any.
    pub fn taken(&self) -> Option<&Survivor> {
        self.out
            .iter()
            .find(|survivor| survivor.phase == Phase::Taken)
    }

    /// As the hills withdraw, the survivors have gone up the beams. Answers
    /// the empty pods, which go with the hills.
    pub fn withdraw(&mut self, world: &mut PhysicsWorld) -> Vec<BodyId> {
        let mut pods = Vec::new();
        for survivor in &mut self.out {
            if let Some(spaceling) = survivor.spaceling.take() {
                world.remove_entity(spaceling.body().entity);
            }
            if survivor.pod_lifted()
                && let Some(pod) = survivor.pod.take()
            {
                world.remove_entity(pod.entity);
            }
            pods.extend(survivor.pod);
        }
        pods
    }

    /// Removes the spacelings and pods still here, for a fight cut short.
    pub fn release(&mut self, world: &mut PhysicsWorld) {
        for survivor in &mut self.out {
            if let Some(spaceling) = survivor.spaceling.take() {
                world.remove_entity(spaceling.body().entity);
            }
            if let Some(pod) = survivor.pod.take() {
                world.remove_entity(pod.entity);
            }
        }
    }

    /// The spacelings and pods in the arena.
    pub fn bodies(&self) -> usize {
        self.out
            .iter()
            .map(|survivor| {
                usize::from(survivor.spaceling.is_some()) + usize::from(survivor.pod.is_some())
            })
            .sum()
    }

    /// The survivor from the tank in `slot`, for `clock state`.
    pub fn state(&self, slot: usize) -> Option<ClockTanksSurvivor> {
        let survivor = self.get(slot)?;
        Some(ClockTanksSurvivor {
            ejection: survivor.ejection,
            ending: survivor.ending,
            drawn: survivor.drawn,
            fallback: survivor.fallback,
            phase: survivor.phase,
            position_milli: [survivor.position.x, survivor.position.y]
                .map(|v| (v * 1000.0).round() as i32),
            stood_up: survivor.stood_up,
            knockdowns: self.knockdowns[slot] as u32,
        })
    }
}
