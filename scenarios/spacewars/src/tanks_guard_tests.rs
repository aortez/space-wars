//! A tank's guard on the proving ground, whose planet pulls as the planets
//! tanks fight on do, and the reckoning it plans by.

use engine_rapier::{cannon::bracket, world::BodyMotion};

use super::*;
use crate::tanks::fire_tests::{idle, place, planet};
use crate::tanks::{
    ShotApproach, ShotEnd, ShotFlight, ShotHarm, ShotLaunch, ShotStop, TANK_HEALTH, TargetMotion,
};
use crate::{Allegiance, PlayerId};

const FIRST: Allegiance = Allegiance::Player(PlayerId::PLAYER_1);

/// The pull of a 60-radius planet whose surface pulls 18, as the proving
/// ground's does.
const MU: f32 = 18.0 * 60.0 * 60.0;

/// A point `height` above the ground of a 60-radius planet at the origin,
/// `along` units round from +x, clockwise where `along` is positive.
fn ground(along: f32, height: f32) -> Vec2 {
    Vec2::X.rotate_radians(-along / 60.0) * (60.0 + height)
}

/// How a round falls from a pivot 2.375 above the ground on +x, with up along
/// +x, at a target on the ground `along` units round, with the planet turning
/// at `spin` and carrying the hull with it.
fn fall(along: f32, spin: f32) -> Fall {
    let pivot = ground(0.0, 2.375);
    Fall {
        geometry: Geometry {
            pivot,
            up: Vec2::X,
            target: ground(along, 0.5),
        },
        carried: Vec2::new(-pivot.y, pivot.x) * spin,
        spin,
        mu: MU,
    }
}

/// How far past its target, along the ground, a round fired as `fall` has it
/// at `elevation` and `power` comes down to the target's height, stepped
/// sixty times a second as the game steps it, with the target turning as the
/// planet does. Infinite if the round expires first.
fn stepped(fall: Fall, elevation: f32, power: f32) -> f32 {
    let geometry = fall.geometry;
    let facing = geometry.facing();
    let direction = cannon::direction(elevation, facing, geometry.up);
    let mut position = geometry.pivot + direction * cannon::BARREL_LENGTH;
    let mut velocity = direction * power + fall.carried;
    let radius = geometry.target.length();
    for tick in 1..=cannon::ROUND_LIFETIME_TICKS {
        let r = position.length();
        velocity -= position * (fall.mu / (r * r * r) / 60.0);
        position += velocity / 60.0;
        if position.length() <= radius && position.dot(velocity) < 0.0 {
            let target = geometry
                .target
                .rotate_radians(fall.spin * tick as f32 / 60.0);
            let past = wrap(position.y.atan2(position.x) - target.y.atan2(target.x));
            return -facing * past * radius;
        }
    }
    f32::INFINITY
}

/// The power a guard reckons for a target brings its round down there as the
/// game flies it: on either side of the tank, near or far, with the planet
/// still or turning either way. A target this near takes a raised barrel.
#[test]
fn the_power_that_reaches_a_target_brings_its_round_down_there() {
    for (along, degrees) in [
        (-50.0, 50.0),
        (-20.0, 50.0),
        (10.0, 70.0),
        (30.0, 50.0),
        (50.0, 50.0),
    ] {
        let elevation = f32::to_radians(degrees);
        for spin in [0.0, 0.05, -0.05] {
            let fall = fall(along, spin);
            let Reach::Power(power) = fall.reach(elevation) else {
                panic!("{along} {spin}: some power reaches");
            };
            let past = stepped(fall, elevation, power);
            assert!(
                past.abs() < 0.6,
                "{along} {spin}: {power} lands {past} past"
            );
            // Less power falls short of it, and more carries past it.
            assert!(stepped(fall, elevation, power - 0.5) < -0.3);
            assert!(stepped(fall, elevation, power + 0.5) > 0.3);
        }
    }
}

/// Too near the tank, even the least power carries a round past the target,
/// unless the barrel is raised. Too far round, no power brings a round down
/// before it expires.
#[test]
fn a_target_can_be_too_near_or_too_far_for_an_elevation() {
    assert_eq!(fall(4.0, 0.0).reach(START_ELEVATION), Reach::TooClose);
    assert!(matches!(
        fall(4.0, 0.0).reach(MAX_RAISED_ELEVATION),
        Reach::Power(_)
    ));
    assert_eq!(fall(1.0, 0.0).reach(MAX_RAISED_ELEVATION), Reach::TooClose);
    // At 45 degrees, a round with the power to land past about 100 expires
    // in flight.
    let elevation = 45.0_f32.to_radians();
    assert!(matches!(fall(90.0, 0.0).reach(elevation), Reach::Power(_)));
    assert_eq!(fall(110.0, 0.0).reach(elevation), Reach::TooFar);
    // The rough power falls back to the cannon's least and most.
    assert_eq!(
        fall(1.0, 0.0).rough(MAX_RAISED_ELEVATION),
        cannon::MIN_POWER
    );
    assert_eq!(fall(110.0, 0.0).rough(elevation), cannon::MAX_POWER);

    // The least power reaches a target it comes down within 1.5 units past,
    // and a target nearer still is too close.
    let (mut near, mut far) = (1.0, 30.0);
    for _ in 0..40 {
        let mid = 0.5 * (near + far);
        if fall(mid, 0.0).overshoot(START_ELEVATION, cannon::MIN_POWER) > 0.0 {
            near = mid;
        } else {
            far = mid;
        }
    }
    let least = Reach::Power(cannon::MIN_POWER);
    assert_eq!(fall(far - 1.0, 0.0).reach(START_ELEVATION), least);
    assert_eq!(fall(far - 2.0, 0.0).reach(START_ELEVATION), Reach::TooClose);
}

/// As `fall`, at a target `height` above the ground, with the planet still.
fn fall_above(along: f32, height: f32) -> Fall {
    let mut fall = fall(along, 0.0);
    fall.geometry.target = ground(along, height);
    fall
}

/// A target above the ground is too close for each elevation at which the
/// least power that rises to its height already carries past it, and within
/// reach of one whose arc comes down on it. The power that reaches it may lie
/// above powers whose arcs never rise so high.
#[test]
fn a_target_above_the_ground_takes_an_arc_that_comes_down_on_it() {
    for (along, height, degrees) in [(3.0, 8.0, 80.0), (10.0, 12.0, 60.0), (4.0, 20.0, 80.0)] {
        let fall = fall_above(along, height);
        let mut lower = 50.0;
        while lower < degrees {
            let reach = fall.reach(f32::to_radians(lower));
            assert_eq!(reach, Reach::TooClose, "{along} {height} at {lower}");
            lower += 10.0;
        }
        let elevation = f32::to_radians(degrees);
        let Reach::Power(power) = fall.reach(elevation) else {
            panic!("{along} {height}: some power reaches at {degrees}");
        };
        let past = stepped(fall, elevation, power);
        assert!(
            past.abs() < 0.6,
            "{along} {height}: {power} lands {past} past"
        );
    }
    let least = fall_above(10.0, 12.0).overshoot(60.0_f32.to_radians(), cannon::MIN_POWER);
    assert_eq!(least, f32::NEG_INFINITY);
}

const TANK: TankId = TankId(1);
const TARGET: ShotBody = ShotBody::Tank(TankId(2));

/// The record of a round that tank 1 fired from the ground at +x at tank 2,
/// 12 units clockwise round, which ended at tick 100 at `end` with `outcome`.
fn record(end: Vec2, outcome: ShotOutcome) -> TankShot {
    let target = TargetMotion {
        position: ground(12.0, 0.5),
        velocity: Vec2::ZERO,
    };
    let pivot = ground(0.0, 2.375);
    let direction = cannon::direction(START_ELEVATION, 1.0, Vec2::X);
    TankShot {
        id: TankShotId::NONE,
        tank: TANK,
        allegiance: Allegiance::INITIAL_GOVERNMENT,
        target: Some(TARGET),
        launch: ShotLaunch {
            tick: 0,
            elevation: START_ELEVATION,
            facing: 1.0,
            power: 14.0,
            up: Vec2::X,
            hull: BodyMotion {
                position: ground(0.0, 0.5),
                angle: 0.0,
                linear_velocity: Vec2::ZERO,
                angular_velocity: 0.0,
            },
            pivot,
            direction,
            position: pivot + direction * cannon::BARREL_LENGTH,
            velocity: direction * 14.0,
            blocked: false,
            target: Some(target),
        },
        flight: ShotFlight {
            steps: 100,
            position: end,
            velocity: Vec2::ZERO,
            target: Some(target),
            closest: Some(ShotApproach {
                tick: 100,
                distance: end.distance_to(target.position),
                offset: end - target.position,
            }),
        },
        end: Some(ShotEnd {
            tick: 100,
            position: end,
            outcome,
            harm: Vec::new(),
            ledger: None,
        }),
    }
}

fn on_ground() -> ShotOutcome {
    ShotOutcome::Burst {
        on: Some(ShotStop::Ground),
    }
}

fn assessed(shot: &TankShot) -> Outcome {
    assess(shot, TANK, TARGET, 1.0, Vec2::ZERO)
}

/// A round that ends on the ground tells how far it came down from its
/// target along the ground: short or long beyond 1.5 units, and nothing
/// nearer. One that ends well short and well above the target's height met
/// something in its arc.
#[test]
fn a_round_on_the_ground_tells_how_far_it_fell_from_its_target() {
    assert_eq!(
        assessed(&record(ground(8.0, 0.0), on_ground())),
        Outcome::Short
    );
    assert_eq!(
        assessed(&record(ground(16.0, 0.0), on_ground())),
        Outcome::Long
    );
    assert_eq!(
        assessed(&record(ground(12.8, 0.0), on_ground())),
        Outcome::Unclear
    );
    assert_eq!(
        assessed(&record(ground(8.0, 3.0), on_ground())),
        Outcome::Blocked
    );
    // Past the tank's own side of up, long is still beyond the target.
    let mirrored = |point: Vec2| Vec2::new(point.x, -point.y);
    let mut shot = record(mirrored(ground(16.0, 0.0)), on_ground());
    let aim = shot.flight.target.as_mut().unwrap();
    aim.position = mirrored(aim.position);
    assert_eq!(assess(&shot, TANK, TARGET, -1.0, Vec2::ZERO), Outcome::Long);
}

/// A round that harms its target close by strikes it. One that harms its own
/// tank more than its target, or that left a blocked barrel, met something
/// in its way. One that expires flew too far, and one that leaves the game
/// or bursts in flight tells nothing. Of rounds that stop well short and well
/// above the target's height, one that met a tank met something in its arc,
/// and one that met another round, a ship or a rover met it by chance and
/// tells nothing.
#[test]
fn a_round_tells_a_strike_a_block_or_nothing_by_how_it_ended() {
    let mut hit = record(
        ground(12.5, 0.5),
        ShotOutcome::Burst {
            on: Some(ShotStop::Body(TARGET)),
        },
    );
    hit.end.as_mut().unwrap().harm = vec![ShotHarm {
        body: TARGET,
        health: 20.0,
    }];
    assert_eq!(assessed(&hit), Outcome::Hit);
    let mut glancing = hit.clone();
    glancing.flight.closest.as_mut().unwrap().distance = 3.0;
    assert_eq!(assessed(&glancing), Outcome::Unclear);
    let mut own = hit.clone();
    let harm = &mut own.end.as_mut().unwrap().harm;
    harm.push(ShotHarm {
        body: ShotBody::Tank(TANK),
        health: 30.0,
    });
    assert_eq!(assessed(&own), Outcome::Blocked);
    let mut blocked = record(ground(16.0, 0.0), on_ground());
    blocked.launch.blocked = true;
    assert_eq!(assessed(&blocked), Outcome::Blocked);

    assert_eq!(
        assessed(&record(ground(40.0, 30.0), ShotOutcome::Expired)),
        Outcome::Long
    );
    assert_eq!(
        assessed(&record(ground(8.0, 0.0), ShotOutcome::Removed)),
        Outcome::Unclear
    );
    let in_flight = ShotOutcome::Burst { on: None };
    assert_eq!(
        assessed(&record(ground(8.0, 0.0), in_flight)),
        Outcome::Unclear
    );
    let mut flying = record(ground(8.0, 0.0), on_ground());
    flying.end = None;
    assert_eq!(assessed(&flying), Outcome::Unclear);

    let on = |body| ShotOutcome::Burst {
        on: Some(ShotStop::Body(body)),
    };
    let tank = ShotBody::Tank(TankId(3));
    assert_eq!(
        assessed(&record(ground(8.0, 3.0), on(tank))),
        Outcome::Blocked
    );
    let round = ShotBody::Debris(crate::DebrisId::from_value(7).unwrap());
    for body in [round, ShotBody::Ship(0), ShotBody::Rover(4)] {
        let shot = record(ground(8.0, 3.0), on(body));
        assert_eq!(assessed(&shot), Outcome::Unclear, "{body:?}");
    }
}

/// A round's target kept its place if, as the round ended, it stood where it
/// stood in the geometry the round was fired in, about where the planet
/// stood then and as it had turned, though the planet has moved on by the
/// time the guard reads the round.
#[test]
fn a_round_tells_whether_its_target_kept_its_place() {
    let fired_in = Geometry {
        pivot: ground(0.0, 2.375),
        up: Vec2::X,
        target: ground(12.0, 0.5),
    };
    // Six ticks after the round ended at tick 100, a planet orbiting as fast
    // as the Orbit preset's has moved 1.4 units on, and one turning at 0.3 a
    // second has carried the target 1.8 units round. Two ticks after, a
    // third of that.
    for ticks in [2, 6] {
        let since = ticks as f32 / 60.0;
        let frame = Frame {
            center: Vec2::new(14.3, 0.0) * since,
            velocity: Vec2::new(14.3, 0.0),
            angle: 0.3 * since,
            spin: 0.3,
            mu: MU,
        };
        let shot = record(ground(16.0, 0.0), on_ground());
        assert!(!moved(&shot, fired_in, frame, 100 + ticks), "{ticks}");
        let mut away = shot.clone();
        away.flight.target.as_mut().unwrap().position = ground(13.5, 0.5);
        assert!(moved(&away, fired_in, frame, 100 + ticks), "{ticks}");
    }
}

/// A guard reckons by its planet's own pull, as the world's gravity draws it,
/// whatever else pulls its tank. It reckons nothing while its tank feels no
/// pull toward the planet.
#[test]
fn a_guard_reckons_by_its_planets_own_pull() {
    let mut state = planet();
    let tank = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    idle(&mut state, 30);
    let chassis = state.physics.tanks.actors[&tank].assembly.bodies()[0];
    let position = state.physics.world.motion(chassis).unwrap().position;
    let felt = state.physics.tanks.actors[&tank].gravity[0];
    let own = 60.0 * engine_core::constants::GRAVITY * state.planets[0].mass;
    for gravity in [felt, felt * 1.05 + Vec2::new(0.8, 0.0)] {
        let frame = Frame::read(&state, position, gravity).unwrap();
        assert!((frame.mu - own).abs() <= own * 1e-6, "{} {own}", frame.mu);
    }
    assert!(Frame::read(&state, position, -felt).is_none());
}

/// The guard of `tank`, while it has one.
fn guard_of(state: &mut SpacewarsState, tank: TankId) -> &mut Guard {
    let tank = state.physics.tanks.actors.get_mut(&tank).unwrap();
    tank.guard.as_deref_mut().unwrap()
}

/// A guard whose power carries its rounds long ranges back by what its
/// rounds show: each long round bounds the power from above and steps it
/// down, until the bracket closes on the target and strikes it.
#[test]
fn a_guard_ranges_back_from_a_power_that_carries_long() {
    let mut state = planet();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    let target = place(&mut state, Vec2::Y, 16.0, FIRST);
    idle(&mut state, 60);
    assert!(state.guard_tank(guard));
    idle(&mut state, GUARD_PLAN_TICKS as usize);
    let rough = {
        let guard = guard_of(&mut state, guard);
        assert_eq!(guard.target, Some(ShotBody::Tank(target)));
        assert_eq!(guard.hold, Some(GuardHold::Moving));
        // The tank stays where the geometry began, so the guard keeps the
        // power it is told rather than reckoning it again as the tank settles.
        guard.began_settled = true;
        guard.bracket.power += 7.0;
        guard.bracket.power - 7.0
    };
    let mut lessons = Vec::new();
    let mut learned = 0;
    let mut pending = None;
    for _ in 0..3000 {
        idle(&mut state, 1);
        let Some(seen) = state.tank_guard(guard) else {
            break;
        };
        if seen.pending.is_some() {
            pending = seen.pending;
        }
        if seen.learned > learned {
            learned = seen.learned;
            let shot = state
                .tank_shots(guard)
                .find(|shot| Some(shot.id) == pending);
            lessons.push((seen.last.unwrap(), shot.unwrap().launch.power));
        }
        if state.tank_snapshot(target).is_none() {
            break;
        }
    }
    // Each long round steps the power down, until the bracket strikes.
    assert!(state.tank_snapshot(target).is_none(), "{lessons:?}");
    let long = lessons
        .iter()
        .take_while(|(lesson, _)| *lesson == GuardLesson::Learned(Outcome::Long))
        .count();
    assert!(long >= 2, "{lessons:?}");
    for (n, &(_, power)) in lessons[..long].iter().enumerate() {
        assert_eq!(power, rough + 7.0 - bracket::STEP * n as f32);
    }
    let strikes = &lessons[long..];
    assert!(strikes[0].1 < lessons[long - 1].1, "{lessons:?}");
    let struck = |&(lesson, power): &(GuardLesson, f32)| {
        lesson == GuardLesson::Learned(Outcome::Hit) && power == strikes[0].1
    };
    assert!(strikes.iter().all(struck), "{lessons:?}");
}

/// What a guard took from one of its rounds, with the round's power and
/// elevation.
type Lesson = (GuardLesson, f32, f32);

/// Steps `state` for at most `ticks`, calling `before` ahead of each step,
/// until `done` holds, and gathers what `guard` took from each of its rounds.
fn lessons(
    state: &mut SpacewarsState,
    guard: TankId,
    ticks: usize,
    mut before: impl FnMut(&mut SpacewarsState),
    done: impl Fn(&SpacewarsState, &[Lesson]) -> bool,
) -> Vec<Lesson> {
    let mut lessons = Vec::new();
    let mut pending = None;
    for _ in 0..ticks {
        before(state);
        idle(state, 1);
        let seen = state.tank_guard(guard).unwrap();
        if let Some(id) = pending.filter(|&id| seen.pending != Some(id)) {
            let shot = state.tank_shots(guard).find(|shot| shot.id == id).unwrap();
            let launch = &shot.launch;
            lessons.push((seen.last.unwrap(), launch.power, launch.elevation));
        }
        pending = seen.pending;
        if done(state, &lessons) {
            break;
        }
    }
    lessons
}

/// Whether a guard's rounds have struck their target.
fn struck(_: &SpacewarsState, lessons: &[Lesson]) -> bool {
    let hit = GuardLesson::Learned(Outcome::Hit);
    lessons.iter().any(|lesson| lesson.0 == hit)
}

/// Carries `tank` `along` units round the planet, clockwise where `along` is
/// positive, as if it had driven there.
fn carry(state: &mut SpacewarsState, tank: TankId, along: f32) {
    let planet = state.planets[0];
    let turn = -along / planet.radius;
    let bodies = state.physics.tanks.actors[&tank].assembly.bodies();
    let world = &mut state.physics.world;
    for body in bodies {
        let motion = world.motion(body).unwrap();
        let position = planet.position + (motion.position - planet.position).rotate_radians(turn);
        assert!(world.set_pose(body, position, motion.angle + turn, true));
    }
}

/// A guard raises its barrel for a target too near for the start elevation,
/// and aims from the start elevation again once the target has moved off past
/// the raised barrel's reach.
#[test]
fn a_guard_lowers_its_barrel_again_for_a_target_that_moves_off() {
    let mut state = planet();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    let target = place(&mut state, Vec2::Y, 6.0, FIRST);
    idle(&mut state, 60);
    assert!(state.guard_tank(guard));
    let near = lessons(&mut state, guard, 600, |_| {}, struck);
    assert!(
        near.iter().all(|lesson| lesson.2 > START_ELEVATION),
        "{near:?}"
    );
    // At 80 degrees, no power reaches past 20 units.
    carry(&mut state, target, 17.0);
    let far = lessons(&mut state, guard, 1200, |_| {}, struck);
    let hit = GuardLesson::Learned(Outcome::Hit);
    assert_eq!(
        far.last(),
        Some(&(hit, far.last().unwrap().1, START_ELEVATION)),
        "{far:?}"
    );
}

/// A round whose target moves off while it flies teaches its guard nothing.
#[test]
fn a_round_whose_target_moves_off_while_it_flies_teaches_nothing() {
    let mut state = planet();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    let target = place(&mut state, Vec2::Y, 16.0, FIRST);
    idle(&mut state, 60);
    assert!(state.guard_tank(guard));
    let mut carried = false;
    let carry_once = |state: &mut SpacewarsState| {
        if !carried && state.tank_guard(guard).unwrap().pending.is_some() {
            carry(state, target, 7.0);
            carried = true;
        }
    };
    let lessons = lessons(&mut state, guard, 900, carry_once, |_, lessons| {
        !lessons.is_empty()
    });
    assert_eq!(
        lessons.first().map(|lesson| lesson.0),
        Some(GuardLesson::Stale)
    );
    assert_eq!(state.tank_guard(guard).unwrap().learned, 0);
}

/// On a turning planet, a guard's first round strikes a target that the
/// planet carries round while the round flies. The guard's tank, unbraked
/// until its guard begins, slides against the turning ground until the guard
/// brakes it, and the round carries the hull's motion only from then on.
#[test]
fn a_guard_on_a_turning_planet_strikes_with_its_first_round() {
    for spin in [0.035, -0.035] {
        let mut state = planet();
        state.planets[0].wrapper_omega = spin;
        let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
        place(&mut state, Vec2::Y, 16.0, FIRST);
        idle(&mut state, 60);
        assert!(state.guard_tank(guard));
        let lessons = lessons(
            &mut state,
            guard,
            600,
            |_| {},
            |_, lessons| !lessons.is_empty(),
        );
        let first = lessons.first().map(|lesson| lesson.0);
        assert_eq!(first, Some(GuardLesson::Learned(Outcome::Hit)), "{spin}");
    }
}

/// A guard keeps its target while it still sees it, though another opponent
/// comes nearer.
#[test]
fn a_guard_keeps_its_target_while_another_comes_nearer() {
    let mut state = planet();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    let first = place(&mut state, Vec2::Y, 11.0, FIRST);
    let second = place(&mut state, Vec2::Y, -16.0, FIRST);
    idle(&mut state, 60);
    assert!(state.guard_tank(guard));
    idle(&mut state, GUARD_PLAN_TICKS as usize);
    let target = |state: &SpacewarsState| state.tank_guard(guard).unwrap().target;
    assert_eq!(target(&state), Some(ShotBody::Tank(first)));
    carry(&mut state, second, 10.0);
    idle(&mut state, 30);
    let opponents = state.tank_opponents(guard, GUARD_RANGE);
    assert_eq!(opponents[0].body, ShotBody::Tank(second));
    assert_eq!(target(&state), Some(ShotBody::Tank(first)));
}

/// A guard's round at the cannon's least power that comes down past its
/// target raises the barrel, as a round that met something does, since the
/// bracket would only fire the least power again. With the barrel as high as
/// it rises, the guard holds its fire at the target as too close.
#[test]
fn a_round_at_the_least_power_that_passes_its_target_raises_the_barrel() {
    let mut state = planet();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    place(&mut state, Vec2::Y, 16.0, FIRST);
    idle(&mut state, 60);
    assert!(state.guard_tank(guard));
    // As each of the guard's rounds ends, its record reads as a round at the
    // least power that came down 3 units past its target.
    let mut rewritten = None;
    let rewrite = |state: &mut SpacewarsState| {
        let Some(id) = state.tank_guard(guard).unwrap().pending else {
            return;
        };
        let center = state.planets[0].position;
        let shot = state.physics.tanks.shots.get_mut(&id).unwrap();
        let (Some(end), Some(aim)) = (shot.end.as_mut(), shot.flight.target) else {
            return;
        };
        if rewritten == Some(id) {
            return;
        }
        let aim = aim.position - center;
        let past = -shot.launch.facing * 3.0 / aim.length();
        end.position = center + aim.rotate_radians(past);
        end.outcome = on_ground();
        end.harm.clear();
        shot.flight.closest = None;
        shot.launch.power = cannon::MIN_POWER;
        rewritten = Some(id);
    };
    let lessons = lessons(&mut state, guard, 3000, rewrite, |_, lessons| {
        lessons.len() >= 4
    });
    let long = GuardLesson::Learned(Outcome::Long);
    assert_eq!(lessons.len(), 4, "{lessons:?}");
    for (n, &(lesson, power, elevation)) in lessons.iter().enumerate() {
        let raised = START_ELEVATION + RAISE * n as f32;
        assert_eq!((lesson, power), (long, cannon::MIN_POWER), "{lessons:?}");
        assert!((elevation - raised).abs() < 1e-4, "{lessons:?}");
    }
    let fired = state.tank_guard(guard).unwrap().fired;
    idle(&mut state, 600);
    let seen = state.tank_guard(guard).unwrap();
    assert_eq!((seen.hold, seen.fired), (Some(GuardHold::TooClose), fired));
}

/// A guard's round that met something in its arc raises the barrel, and with
/// the barrel as high as it rises, two in a row that met something hold the
/// guard's fire rather than firing the same round again, until the guard
/// begins again.
#[test]
fn a_round_that_met_something_with_the_barrel_highest_holds_the_guards_fire() {
    let mut state = planet();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    let target = place(&mut state, Vec2::Y, 16.0, FIRST);
    idle(&mut state, 60);
    assert!(state.guard_tank(guard));
    // The guard's rounds strike the target, which stays whole. As each round
    // ends, its record reads as a round that stopped on the ground 4 short of
    // the target and 3 above its height.
    let mut rewritten = None;
    let rewrite = |state: &mut SpacewarsState| {
        state.physics.tanks.actors.get_mut(&target).unwrap().health = TANK_HEALTH;
        let Some(id) = state.tank_guard(guard).unwrap().pending else {
            return;
        };
        let center = state.planets[0].position;
        let shot = state.physics.tanks.shots.get_mut(&id).unwrap();
        let (Some(end), Some(aim)) = (shot.end.as_mut(), shot.flight.target) else {
            return;
        };
        if rewritten == Some(id) {
            return;
        }
        let aim = aim.position - center;
        let short = shot.launch.facing * 4.0 / aim.length();
        let high = (aim.length() + 3.0) / aim.length();
        end.position = center + aim.rotate_radians(short) * high;
        end.outcome = on_ground();
        end.harm.clear();
        shot.flight.closest = None;
        rewritten = Some(id);
    };
    let lessons = lessons(&mut state, guard, 3000, rewrite, |_, lessons| {
        lessons.len() >= 5
    });
    let blocked = GuardLesson::Learned(Outcome::Blocked);
    assert_eq!(lessons.len(), 5, "{lessons:?}");
    for (n, &(lesson, _, elevation)) in lessons.iter().enumerate() {
        let raised = (START_ELEVATION + RAISE * n as f32).min(MAX_RAISED_ELEVATION);
        assert_eq!(lesson, blocked, "{lessons:?}");
        assert!((elevation - raised).abs() < 1e-4, "{lessons:?}");
    }
    let fired = state.tank_guard(guard).unwrap().fired;
    idle(&mut state, 600);
    let seen = state.tank_guard(guard).unwrap();
    assert_eq!((seen.hold, seen.fired), (Some(GuardHold::Blocked), fired));
    // Once its target has moved off, the guard begins again, from the start
    // elevation, and fires.
    carry(&mut state, target, 2.0);
    for _ in 0..120 {
        idle(&mut state, 1);
        if state.tank_guard(guard).unwrap().fired > fired {
            break;
        }
    }
    assert!(state.tank_guard(guard).unwrap().fired > fired);
    let newest = state.tank_shots(guard).max_by_key(|shot| shot.id).unwrap();
    assert!((newest.launch.elevation - START_ELEVATION).abs() < 1e-4);
}

/// A round whose target had moved off by the time the round ended teaches
/// its guard nothing, though the guard reads the round before it has seen
/// the target anywhere new.
#[test]
fn a_round_whose_target_had_moved_as_it_ended_teaches_nothing() {
    let mut state = planet();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    place(&mut state, Vec2::Y, 16.0, FIRST);
    idle(&mut state, 60);
    assert!(state.guard_tank(guard));
    // As the guard's first round ends, its record tells of a target 2 units
    // farther on than the guard aimed at.
    let mut rewritten = false;
    let rewrite = |state: &mut SpacewarsState| {
        let Some(id) = state.tank_guard(guard).unwrap().pending else {
            return;
        };
        let center = state.planets[0].position;
        let shot = state.physics.tanks.shots.get_mut(&id).unwrap();
        let facing = shot.launch.facing;
        let (Some(_), Some(aim), false) = (&shot.end, shot.flight.target.as_mut(), rewritten)
        else {
            return;
        };
        let offset = aim.position - center;
        aim.position = center + offset.rotate_radians(-facing * 2.0 / offset.length());
        rewritten = true;
    };
    let lessons = lessons(&mut state, guard, 900, rewrite, |_, lessons| {
        !lessons.is_empty()
    });
    assert!(rewritten);
    assert_eq!(
        lessons.first().map(|lesson| lesson.0),
        Some(GuardLesson::Stale)
    );
}

/// A guard holds its fire at a ship it sees but no round strikes. Hanging 30
/// above its tank, the ship is too close for any elevation it aims at, since
/// each arc that rises to the ship's height meets it only past the ship. Seen
/// 50 above the ground and 75 round the planet, the ship is out of reach,
/// since each round that would come down there expires first.
#[test]
fn a_guard_holds_its_fire_at_a_ship_too_close_or_out_of_reach() {
    for (along, height, hold) in [
        (2.0, 30.0, GuardHold::TooClose),
        (75.0, 50.0, GuardHold::OutOfReach),
    ] {
        let mut state = planet();
        let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
        idle(&mut state, 60);
        assert!(state.guard_tank(guard));
        let planet = state.planets[0];
        let up = Vec2::Y.rotate_radians(-along / planet.radius);
        let hanging = planet.position + up * (planet.radius + height);
        for _ in 0..120 {
            state.ships[0].position = hanging;
            state.ships[0].velocity = Vec2::ZERO;
            idle(&mut state, 1);
        }
        let seen = state.tank_guard(guard).unwrap();
        assert_eq!(seen.target, Some(ShotBody::Ship(0)), "{along}");
        assert_eq!(seen.hold, Some(hold), "{along}");
        assert_eq!(state.tank_shots(guard).count(), 0, "{along}");
    }
}

/// Sets each of `tank`'s bodies moving `by` faster.
fn push(state: &mut SpacewarsState, tank: TankId, by: Vec2) {
    for body in state.physics.tanks.actors[&tank].assembly.bodies() {
        let world = &mut state.physics.world;
        let motion = world.motion(body).unwrap();
        let velocity = motion.linear_velocity + by;
        assert!(world.set_velocity(body, velocity, motion.angular_velocity, true));
    }
}

/// Steps `state` until the next step is one in which `tank`'s guard plans.
fn to_plan(state: &mut SpacewarsState, tank: TankId) {
    while state.tick % GUARD_PLAN_TICKS != tank.0 % GUARD_PLAN_TICKS {
        idle(state, 1);
    }
}

/// Two guards that face each other fire rounds that meet in the air. Neither
/// reads a round that met the other's as one that met something in its arc,
/// so neither barrel rises for it.
#[test]
fn guards_whose_rounds_meet_in_the_air_keep_their_barrels() {
    let mut state = planet();
    let a = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    let b = place(&mut state, Vec2::Y, 16.0, FIRST);
    idle(&mut state, 60);
    assert!(state.guard_tank(a) && state.guard_tank(b));
    let mut met = 0;
    for _ in 0..900 {
        idle(&mut state, 1);
        met += state
            .tank_shots_ended
            .iter()
            .filter(|shot| {
                matches!(
                    shot.end.as_ref().unwrap().outcome,
                    ShotOutcome::Burst {
                        on: Some(ShotStop::Body(ShotBody::Debris(_)))
                    }
                )
            })
            .count();
        for tank in [a, b] {
            let seen = state.tank_guard(tank).unwrap();
            assert_eq!(seen.elevation, START_ELEVATION, "{seen:?}");
            let unclear = GuardLesson::Learned(Outcome::Unclear);
            assert!(seen.last.is_none_or(|last| last == unclear), "{seen:?}");
        }
    }
    assert!(met >= 4, "{met}");
}

/// A guard whose tank is pushed while its round flies keeps its barrel where
/// it was and learns from the round, then strikes with its next once its tank
/// has settled again. Only the start of a geometry raises the barrel for a
/// target too close, and only the hull's motion as the tank fires carries a
/// round.
#[test]
fn a_guard_whose_tank_is_pushed_keeps_its_barrel_and_its_round() {
    for by in [3.0, -3.0] {
        let mut state = planet();
        let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
        place(&mut state, Vec2::Y, 16.0, FIRST);
        idle(&mut state, 60);
        assert!(state.guard_tank(guard));
        let first = lessons(
            &mut state,
            guard,
            900,
            |_| {},
            |_, lessons| !lessons.is_empty(),
        );
        assert_eq!(first[0].0, GuardLesson::Learned(Outcome::Hit), "{by}");
        // The guard fired its next round as it learned from its first.
        let flying = state.tank_shots(guard).any(|shot| shot.end.is_none());
        assert!(flying, "{by}");
        to_plan(&mut state, guard);
        push(&mut state, guard, Vec2::X * by);
        let after = lessons(
            &mut state,
            guard,
            1200,
            |_| {},
            |_, lessons| lessons.len() >= 2,
        );
        let hit = GuardLesson::Learned(Outcome::Hit);
        assert_eq!(after.len(), 2, "{by}: {after:?}");
        for &(lesson, _, elevation) in &after {
            assert_eq!(
                (lesson, elevation),
                (hit, START_ELEVATION),
                "{by}: {after:?}"
            );
        }
    }
}

/// A guard whose tank is pushed as it learns from a round that struck begins
/// its next geometry from the power that struck, as the reckoning scales it,
/// and strikes there with its first round.
#[test]
fn a_guard_pushed_as_it_learns_strikes_again_once_it_begins_again() {
    for by in [3.0, -3.0] {
        let mut state = planet();
        let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
        let target = place(&mut state, Vec2::Y, 16.0, FIRST);
        idle(&mut state, 60);
        assert!(state.guard_tank(guard));
        // Once its first round has ended, the guard's tank is pushed just
        // before the plan that learns from it.
        let mut pushed = false;
        let jolt = |state: &mut SpacewarsState| {
            let Some(id) = state.tank_guard(guard).unwrap().pending else {
                return;
            };
            let ended = state
                .tank_shots(guard)
                .any(|shot| shot.id == id && shot.end.is_some());
            let plans = state.tick % GUARD_PLAN_TICKS == guard.0 % GUARD_PLAN_TICKS;
            if ended && plans && !pushed {
                push(state, guard, Vec2::X * by);
                pushed = true;
            }
        };
        let first = lessons(&mut state, guard, 900, jolt, |_, lessons| {
            !lessons.is_empty()
        });
        assert!(pushed, "{by}");
        assert_eq!(first[0].0, GuardLesson::Learned(Outcome::Hit), "{by}");
        // While the pushed tank settles, holding its fire, its target moves 2
        // units on, so the guard begins again.
        assert!(state.tank_shots(guard).all(|shot| shot.end.is_some()));
        carry(&mut state, target, 2.0);
        let after = lessons(
            &mut state,
            guard,
            900,
            |_| {},
            |_, lessons| !lessons.is_empty(),
        );
        let hit = GuardLesson::Learned(Outcome::Hit);
        assert_eq!(
            after.first().map(|lesson| lesson.0),
            Some(hit),
            "{by}: {after:?}"
        );
    }
}

/// A guard on a planet that orbits the sun learns from each of its rounds,
/// and keeps its barrel, while the planet turns its tank toward the sun and
/// away. The sun's pull, which the tank feels too, changes nothing of the
/// planet's own that the guard reckons by.
#[test]
fn a_guard_on_a_planet_that_orbits_the_sun_learns_from_each_round() {
    for (orbit, spin, along) in [(-0.065, 0.035, -12.0), (0.065, -0.035, 16.0)] {
        let mut state = planet();
        let center = state.planets[0].position;
        let planet = &mut state.planets[0];
        planet.wrapper_omega = spin;
        planet.orbit_radius = 220.0;
        planet.orbit_omega = orbit;
        planet.orbit_angle = 0.0;
        // The sun pulls as hard as the planet's orbit about it needs.
        let mass = orbit * orbit * 220.0_f32.powi(3) / (60.0 * engine_core::constants::GRAVITY);
        state.sun = Some(crate::SunState {
            position: center - Vec2::X * 220.0,
            radius: 20.0,
            mass,
            color: engine_core::Color::YELLOW,
        });
        let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
        let target = place(&mut state, Vec2::Y, along, FIRST);
        // Both tanks move as the ground under them does.
        for tank in [guard, target] {
            let planet = state.planets[0];
            for body in state.physics.tanks.actors[&tank].assembly.bodies() {
                let world = &mut state.physics.world;
                let center = world.center_of_mass(body).unwrap();
                let velocity = crate::planet_surface_velocity(&planet, center);
                assert!(world.set_velocity(body, velocity, spin, true));
            }
        }
        idle(&mut state, 60);
        assert!(state.guard_tank(guard));
        let lessons = lessons(
            &mut state,
            guard,
            2400,
            |_| {},
            |_, lessons| lessons.len() >= 4,
        );
        assert_eq!(lessons.len(), 4, "{orbit}: {lessons:?}");
        for &(lesson, _, elevation) in &lessons {
            let learned = matches!(lesson, GuardLesson::Learned(_));
            assert!(learned, "{orbit}: {lessons:?}");
            assert_eq!(elevation, lessons[0].2, "{orbit}: {lessons:?}");
        }
    }
}
