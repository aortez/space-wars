//! A tank's guard on the proving ground, whose planet pulls as the planets
//! tanks fight on do, and the reckoning it plans by.

use engine_rapier::{
    cannon::bracket,
    world::{
        BodyMotion, PhysicsId, RayCastOptions,
        weapon::{Recipient, body_circles},
    },
};
use engine_terrain::{Brush, EditMode, TerrainEdit, TerrainSurface};

use super::*;
use crate::tanks::fire_tests::{idle, place, planet};
use crate::tanks::{
    ShotApproach, ShotEnd, ShotFlight, ShotHarm, ShotLaunch, ShotStop, TANK_HEALTH, TargetMotion,
};
use crate::{Allegiance, PlayerId, ShipForm};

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
        radius: 60.0,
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
    let least = cannon::MIN_POWER;
    assert_eq!(
        fall(4.0, 0.0).reach(START_ELEVATION),
        Reach::TooClose(least)
    );
    assert!(matches!(
        fall(4.0, 0.0).reach(MAX_RAISED_ELEVATION),
        Reach::Power(_)
    ));
    assert_eq!(
        fall(1.0, 0.0).reach(MAX_RAISED_ELEVATION),
        Reach::TooClose(least)
    );
    // At 45 degrees, a round with the power to land past about 100 expires
    // in flight.
    let elevation = 45.0_f32.to_radians();
    assert!(matches!(fall(90.0, 0.0).reach(elevation), Reach::Power(_)));
    assert_eq!(fall(110.0, 0.0).reach(elevation), Reach::TooFar);
    // The rough power falls back to the power whose round comes down
    // nearest: on the ground, the cannon's least and most.
    assert_eq!(fall(1.0, 0.0).rough(MAX_RAISED_ELEVATION), least);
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
    let reach = |along: f32| fall(along, 0.0).reach(START_ELEVATION);
    assert_eq!(reach(far - 1.0), Reach::Power(least));
    assert_eq!(reach(far - 2.0), Reach::TooClose(least));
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
/// above powers whose arcs never rise so high. Too close, the reckoning tells
/// that least power, whose round comes down nearest the target.
#[test]
fn a_target_above_the_ground_takes_an_arc_that_comes_down_on_it() {
    for (along, height, degrees) in [(3.0, 8.0, 80.0), (10.0, 12.0, 60.0), (4.0, 20.0, 80.0)] {
        let fall = fall_above(along, height);
        let radius = fall.geometry.target.length();
        let mut lower = 50.0;
        while lower < degrees {
            let low = f32::to_radians(lower);
            let Reach::TooClose(nearest) = fall.reach(low) else {
                panic!("{along} {height}: too close at {lower}");
            };
            assert!(fall.overshoot(low, nearest) * radius > NEAR);
            // A little less power never rises to the target's height.
            let less = fall.overshoot(low, nearest - 0.01);
            assert!(
                nearest == cannon::MIN_POWER || less == f32::NEG_INFINITY,
                "{along} {height} at {lower}: {nearest} {less}"
            );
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
    // Nearly overhead, the cannon's least power never rises to the target.
    let overhead = fall_above(4.0, 20.0).reach(MAX_RAISED_ELEVATION - RAISE);
    assert!(matches!(overhead, Reach::TooClose(power) if power > cannon::MIN_POWER));
}

/// A round comes down where the reckoning tells it comes down to a height, as
/// the game flies it, short of its target, on it or past it, with the planet
/// still or turning. A round that leaves the planet comes down nowhere.
#[test]
fn a_round_comes_down_where_the_reckoning_tells() {
    for (along, degrees, spin) in [(16.0, 80.0, 0.0), (30.0, 50.0, 0.05), (-20.0, 60.0, -0.05)] {
        let fall = fall(along, spin);
        let elevation = f32::to_radians(degrees);
        let Reach::Power(reaching) = fall.reach(elevation) else {
            panic!("{along}: some power reaches");
        };
        let target = fall.geometry.target;
        let radius = target.length();
        for power in [reaching - 3.0, reaching, reaching + 3.0] {
            let landing = fall.lands(elevation, power, radius).unwrap();
            let turn = wrap(landing.y.atan2(landing.x) - target.y.atan2(target.x));
            let past = -fall.geometry.facing() * turn * radius;
            let flown = stepped(fall, elevation, power);
            assert!(
                (past - flown).abs() < 0.6,
                "{along} {power}: {past} {flown}"
            );
        }
    }
    let fall = fall(16.0, 0.0);
    let height = fall.geometry.target.length();
    assert_eq!(fall.lands(START_ELEVATION, cannon::MAX_POWER, height), None);
}

/// A guard's round spares the guard's own tank where its blast stays off the
/// tank: it strikes a target that stands farther from the tank than the
/// clearance, both where the guard aims and where the target stands now, and
/// comes down beyond a blast's reach of the tank where it meets nothing on its
/// way. With the barrel at 80°, a round at the cannon's least power comes down
/// about 4 from the tank.
#[test]
fn a_round_spares_its_own_tank_where_its_blast_stays_off_it() {
    let tank = ground(0.0, 0.5);
    let clearance = friend_clearance(TARGET);
    let high = MAX_RAISED_ELEVATION;
    let reaching = |fall: Fall| match fall.reach(high) {
        Reach::Power(power) => power,
        reach => panic!("{reach:?}"),
    };
    let far = fall(16.0, 0.0);
    let away = far.geometry.target;
    assert!(far.spares(high, reaching(far), tank, away, clearance));
    let least = far.lands(high, cannon::MIN_POWER, tank.length()).unwrap();
    assert!((3.0..5.0).contains(&least.distance_to(tank)), "{least:?}");
    assert!(!far.spares(high, cannon::MIN_POWER, tank, away, clearance));
    // A target 8 along, which the power that reaches it strikes, stands too
    // near the tank.
    let near = fall(8.0, 0.0);
    let beside = near.geometry.target;
    assert!(beside.distance_to(tank) < clearance);
    assert!(!near.spares(high, reaching(near), tank, beside, clearance));
    // A round that leaves the planet never comes down on the tank, so it
    // spares the tank where it would strike its target clear of it, both
    // where the guard aims and where the target stands now: a round can meet
    // a target that flies before the aim.
    let leaves =
        |aim: Fall, at: Vec2| aim.spares(START_ELEVATION, cannon::MAX_POWER, tank, at, clearance);
    assert!(leaves(far, away));
    assert!(!leaves(far, beside));
    assert!(!leaves(near, away));
}

/// A guard's round meets a body beside the guard's tank where the body stands
/// in the round's way out from the muzzle, or comes into it, while the round is
/// still within a blast's reach of the tank. With the barrel at 80° and the
/// least power, a round toward a target 16 along meets a ship hanging 10 above
/// the ground 5 along, and one flying back over the tank at 20 a second from
/// 7.5 above the ground 8 along, which it would pass standing still there, or
/// at 30 a second from 7.5 above the ground 13 along, farther from the tank
/// than a blast and the ship's hull reach. A round the other way passes the
/// hanging ship. At the most power, a round meets a ship 13 above the ground 3
/// along the other way only 9 from the tank. On a planet turning at 0.3 a
/// second, the round passes 4.9 from a body as small as a tank 7.5 above the
/// ground 3.5 along the other way, which it would pass within half a unit of if
/// the body stood still against the stars.
#[test]
fn a_round_meets_a_body_in_its_way_beside_its_tank() {
    let tank = ground(0.0, 0.5);
    let meets = |fall: Fall, power, body, velocity, reach| {
        fall.meets_beside(MAX_RAISED_ELEVATION, power, tank, body, velocity, reach)
    };
    let (least, toward) = (cannon::MIN_POWER, fall(16.0, 0.0));
    let (still, ship) = (Vec2::ZERO, SHIP_REACH);
    let hanging = ground(5.0, 10.0);
    assert!(meets(toward, least, hanging, still, ship));
    assert!(!meets(fall(-16.0, 0.0), least, hanging, still, ship));
    let flying = ground(8.0, 7.5);
    let back = Vec2::new(0.0, 20.0);
    assert!(meets(toward, least, flying, back, ship));
    assert!(!meets(toward, least, flying, still, ship));
    let reach = SHIP_REACH + cannon::ROUND_RADIUS;
    let far = ground(13.0, 7.5);
    assert!(far.distance_to(tank) > GROUND_CLEARANCE + reach);
    assert!(meets(toward, least, far, Vec2::new(0.0, 30.0), ship));
    let high = ground(-3.0, 13.0);
    assert!(!meets(toward, cannon::MAX_POWER, high, still, ship));
    let beside = ground(-3.5, 7.5);
    assert!(!meets(fall(16.0, 0.3), least, beside, still, TANK_REACH));
}

/// A guard aims ahead of a target that flies where it will stand as the round
/// there comes down, though the round to where it stands now may fly far longer
/// or shorter than that one.
#[test]
fn a_guard_aims_where_a_flying_target_will_stand_as_its_round_comes_down() {
    for (along, height, velocity, degrees) in [
        // Flying off, and coming over.
        (20.0, 8.0, Vec2::new(0.0, -3.0), 50.0),
        (20.0, 8.0, Vec2::new(0.0, 3.0), 70.0),
        // Coming in level, toward the top of the planet, so fast that the round
        // to where it stands now flies about twice as long as the one that
        // meets it, and reckoning each round to where the last would meet it
        // swings to and fro without settling.
        (
            40.0,
            8.0,
            Vec2::new((40.0_f32 / 60.0).sin(), (40.0_f32 / 60.0).cos()) * 14.0,
            50.0,
        ),
        // Coming in close overhead, where a step of the search lands where no
        // round reaches, and it halves back.
        (
            12.0,
            8.0,
            Vec2::new((12.0_f32 / 60.0).sin(), (12.0_f32 / 60.0).cos()) * 5.0,
            70.0,
        ),
    ] {
        let fall = fall_above(along, height);
        let elevation = f32::to_radians(degrees);
        let Some((aimed, _)) = fall.lead(elevation, velocity) else {
            panic!("{velocity:?}: a round reaches");
        };
        let Reach::Power(power) = aimed.reach(elevation) else {
            panic!("{velocity:?}: some power reaches");
        };
        let time = aimed.flight(elevation, power).unwrap();
        let there = fall.geometry.target + velocity * time;
        let aim = aimed.geometry.target;
        assert!(aim.distance_to(fall.geometry.target) > 5.0, "{velocity:?}");
        // The aim comes within half a unit of where the target will stand.
        assert!(
            aim.distance_to(there) <= 0.51,
            "{velocity:?}: {aim:?} {there:?}"
        );
        let past = stepped(aimed, elevation, power);
        assert!(past.abs() < 0.6, "{velocity:?}: {past}");
    }
}

/// A guard aims no farther ahead than [`LEAD_LIMIT`]: it takes a target where
/// it stands if a round would meet the target only farther on than that.
#[test]
fn a_guard_aims_no_farther_ahead_than_its_limit() {
    let fall = fall_above(10.0, 8.0);
    let elevation = 60.0_f32.to_radians();
    let lead = |speed: f32| {
        let velocity = Vec2::new(0.0, -speed);
        let (aimed, _) = fall.lead(elevation, velocity)?;
        Some(aimed.geometry.target.distance_to(fall.geometry.target))
    };
    let near = lead(6.25);
    assert!(near.is_some_and(|lead| lead > 25.0), "{near:?}");
    // At 6.7 a second, a round meets the target about 35.3 on, past the limit.
    assert_eq!(lead(6.7), None);
    let mut there = fall;
    there.geometry.target = fall.geometry.target + Vec2::new(0.0, -35.3);
    let Reach::Power(power) = there.reach(elevation) else {
        panic!("some power reaches past the limit");
    };
    let flight = there.flight(elevation, power).unwrap();
    assert!((flight - 35.3 / 6.7).abs() * 6.7 < 0.5, "{flight}");
    assert_eq!(
        fall.ahead(elevation, Vec2::new(0.0, -6.7)).geometry,
        fall.geometry
    );
}

/// A guard aims no lower than the planet's surface ahead of a target that comes
/// down: it takes the target where it stands if a round would meet it only
/// below the ground. A target lower than the surface already, as in a crater,
/// it still leads where that takes it no lower than it is.
#[test]
fn a_guard_aims_no_lower_than_the_ground() {
    let fall = fall_above(20.0, 8.0);
    let velocity = Vec2::new(-3.0, 0.0);
    let elevation = 70.0_f32.to_radians();
    assert!(fall.lead(elevation, velocity).is_none());
    let open = Fall {
        radius: 0.0,
        ..fall
    };
    let (aimed, _) = open.lead(elevation, velocity).expect("a round reaches");
    let below = aimed.geometry.target.length();
    assert!(below < 59.0, "{below}");
    let sunk = fall_above(20.0, -4.0);
    let (aimed, _) = sunk
        .lead(60.0_f32.to_radians(), Vec2::new(0.0, -1.0))
        .expect("a round reaches");
    let at = aimed.geometry.target.length();
    assert!(
        at < 60.0 && at > sunk.geometry.target.length(),
        "{at} {:?}",
        sunk.geometry.target.length()
    );
}

/// A guard begins a geometry for a flying target with the barrel at the first
/// of its elevations at which it can aim ahead of the target, raising it for
/// one that would come too close, and aims where the target stands if it can
/// lead it at none.
#[test]
fn a_guard_raises_its_barrel_to_aim_ahead_and_else_aims_where_its_target_stands() {
    // Coming close: the guard can aim ahead only from a raised barrel, though
    // it reaches the target where it stands from the start elevation.
    let fall = fall_above(16.0, 16.0);
    let velocity = Vec2::new(0.0, 3.0);
    assert_eq!(fall.begin(Vec2::ZERO).0, START_ELEVATION);
    assert!(fall.lead(START_ELEVATION, velocity).is_none());
    let (elevation, aimed, reach) = fall.begin(velocity);
    assert!(elevation > START_ELEVATION);
    assert_eq!(
        Some(aimed.geometry),
        fall.lead(elevation, velocity).map(|(led, _)| led.geometry)
    );
    assert!(matches!(reach, Reach::Power(_)));
    // Coming over high: no barrel reaches where the target would stand, and the
    // guard aims where it stands, from the elevation that does.
    let fall = fall_above(8.0, 45.0);
    assert!(elevations().all(|elevation| fall.lead(elevation, velocity).is_none()));
    let (elevation, aimed, reach) = fall.begin(velocity);
    assert_eq!(elevation, fall.begin(Vec2::ZERO).0);
    assert_eq!(aimed.geometry, fall.geometry);
    assert!(matches!(reach, Reach::Power(_)), "{elevation}");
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
            planet: 0,
            center: Vec2::new(14.3, 0.0) * since,
            radius: 60.0,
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

/// A frame places a point of its turning frame in the world where it reads the
/// point, on a planet turned well round.
#[test]
fn a_frame_places_a_point_of_its_turning_frame_where_it_reads_it() {
    let frame = Frame {
        planet: 0,
        center: Vec2::new(14.3, 2.0),
        radius: 60.0,
        velocity: Vec2::ZERO,
        angle: 1.7,
        spin: 0.3,
        mu: MU,
    };
    let point = Vec2::new(3.0, 61.0);
    let read = frame.point(frame.world(point));
    assert!(read.distance_to(point) < 1e-4, "{read:?}");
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

/// Gives `tank` a guard that has made all its moves, so that it fights from
/// where the tank stands. The proving ground stops a tank that drives within
/// about 3 units of its post, so the tests of how a guard holds its fire
/// there hold it to its post.
fn hold_post(state: &mut SpacewarsState, tank: TankId) {
    assert!(state.guard_tank(tank));
    guard_of(state, tank).moves = MOVES;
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
    let mut stay = pin(&state, target);
    let mut lessons = Vec::new();
    let mut learned = 0;
    let mut pending = None;
    for _ in 0..3000 {
        stay(&mut state);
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
/// and aims from the start elevation again once the target has moved off. A
/// ship hanging 9.25 above the ground 8 round the planet takes the barrel at
/// 60°, and 25 round, the start elevation. On the proving ground, a tank too
/// near for the start elevation stands nearer the guard's tank than a round's
/// blast allows.
#[test]
fn a_guard_lowers_its_barrel_again_for_a_target_that_moves_off() {
    let mut state = planet();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    idle(&mut state, 60);
    assert!(state.guard_tank(guard));
    let fired = |_: &SpacewarsState, lessons: &[Lesson]| !lessons.is_empty();
    let near = lessons(
        &mut state,
        guard,
        600,
        |state| hang_ship(state, 8.0, 9.25),
        fired,
    );
    assert!(
        !near.is_empty() && near.iter().all(|lesson| lesson.2 > START_ELEVATION),
        "{near:?}"
    );
    let lowered = |_: &SpacewarsState, lessons: &[Lesson]| {
        lessons
            .iter()
            .any(|lesson| (lesson.2 - START_ELEVATION).abs() < 1e-4)
    };
    let off = |state: &mut SpacewarsState| hang_ship(state, 25.0, 10.0);
    let far = lessons(&mut state, guard, 1200, off, lowered);
    assert!(lowered(&state, &far), "{far:?}");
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
/// planet carries round while the round flies. The planet starts turning only
/// after the guard's tank is placed on it, so the tank, unbraked until its
/// guard begins, slides against the turning ground until the guard brakes it,
/// and the round carries the hull's motion only from then on.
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
    let first = place(&mut state, Vec2::Y, 16.0, FIRST);
    let second = place(&mut state, Vec2::Y, -23.0, FIRST);
    idle(&mut state, 60);
    assert!(state.guard_tank(guard));
    idle(&mut state, GUARD_PLAN_TICKS as usize);
    let target = |state: &SpacewarsState| state.tank_guard(guard).unwrap().target;
    assert_eq!(target(&state), Some(ShotBody::Tank(first)));
    carry(&mut state, second, 11.0);
    idle(&mut state, 30);
    let opponents = state.tank_opponents(guard, GUARD_RANGE);
    assert_eq!(opponents[0].body, ShotBody::Tank(second));
    assert_eq!(target(&state), Some(ShotBody::Tank(first)));
}

/// A guard's round at the cannon's least power that comes down past its
/// target raises the barrel, as a round that met something does, since the
/// bracket would only fire the least power again. With the barrel as high as
/// it rises, the guard holds its fire at the target as too close: after such
/// a round there too, or before it fires one, if the power the bracket gives
/// there would bring the round down within its blast of the guard's own tank.
#[test]
fn a_round_at_the_least_power_that_passes_its_target_raises_the_barrel() {
    // How far along the smooth ground the target stands, and how many rounds
    // the guard fires at it. The rounds scale the bracket's power down as far
    // as it goes. For the target at 15, that power would bring a round at 80°
    // down beside the guard's tank. For the target at 19, near the most along
    // that a round at 80° reaches before it expires, it would not.
    for (along, rounds) in [(15.0, 3), (19.0, 4)] {
        let mut state = smooth();
        let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
        let target = place(&mut state, Vec2::Y, along, FIRST);
        idle(&mut state, 60);
        hold_post(&mut state, guard);
        // The target stays where it settled, though the guard's first round
        // comes down on it. As each of the guard's rounds ends, its record
        // reads as a round at the least power that came down 3 units past its
        // target.
        let mut stay = pin(&state, target);
        let mut rewritten = None;
        let rewrite = |state: &mut SpacewarsState| {
            stay(state);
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
            lessons.len() >= rounds
        });
        let long = GuardLesson::Learned(Outcome::Long);
        assert_eq!(lessons.len(), rounds, "{along}: {lessons:?}");
        for (n, &(lesson, power, elevation)) in lessons.iter().enumerate() {
            let raised = START_ELEVATION + RAISE * n as f32;
            assert_eq!((lesson, power), (long, cannon::MIN_POWER), "{lessons:?}");
            assert!((elevation - raised).abs() < 1e-4, "{lessons:?}");
        }
        let fired = state.tank_guard(guard).unwrap().fired;
        for _ in 0..600 {
            stay(&mut state);
            idle(&mut state, 1);
        }
        let seen = state.tank_guard(guard).unwrap();
        let held = (Some(GuardHold::TooClose), fired, MAX_RAISED_ELEVATION);
        assert_eq!((seen.hold, seen.fired, seen.elevation), held, "{along}");
    }
}

/// A guard's round that met something in its arc raises the barrel, and with
/// the barrel as high as it rises, two in a row that met something hold the
/// guard's fire rather than firing the same round again, until the target
/// moves off.
#[test]
fn a_round_that_met_something_with_the_barrel_highest_holds_the_guards_fire() {
    let mut state = planet();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    let target = place(&mut state, Vec2::Y, 16.0, FIRST);
    idle(&mut state, 60);
    hold_post(&mut state, guard);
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
        hold_post(&mut state, guard);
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

/// Hangs ship 0 still, `height` above the ground and `along` round the planet
/// from the top, clockwise where `along` is positive, and makes it whole.
fn hang_ship(state: &mut SpacewarsState, along: f32, height: f32) {
    let planet = state.planets[0];
    let up = Vec2::Y.rotate_radians(-along / planet.radius);
    let ship = &mut state.ships[0];
    ship.position = planet.position + up * (planet.radius + height);
    ship.velocity = Vec2::ZERO;
    ship.life = ship.life_max;
}

/// Hangs ship `n` as [`hang_ship`] hangs ship 0, and nose down, without
/// turning. A ship's center of mass stands off its position: about 1.7
/// clockwise round the planet as it hangs so.
fn hang(state: &mut SpacewarsState, n: usize, along: f32, height: f32) {
    let planet = state.planets[0];
    let up = Vec2::Y.rotate_radians(-along / planet.radius);
    let ship = &mut state.ships[n];
    ship.position = planet.position + up * (planet.radius + height);
    ship.velocity = Vec2::ZERO;
    ship.direction = -up;
    ship.rotation_radians = crate::rotation_for_direction(-up);
    ship.omega = 0.0;
    ship.life = ship.life_max;
}

/// Holds ship `n` still where the proving ground parks it, far from the
/// planet.
fn park(state: &mut SpacewarsState, n: usize) {
    let ship = &mut state.ships[n];
    ship.position = [Vec2::new(250.0, 850.0), Vec2::new(750.0, 850.0)][n];
    ship.velocity = Vec2::ZERO;
}

/// The fall a guard reckons from the barrel as it began its geometry, on the
/// proving ground's still planet with its tank at rest, at ship 0 where it
/// hangs now.
fn toward_ship(state: &mut SpacewarsState, guard: TankId) -> Fall {
    let planet = state.planets[0].position;
    let ship = state.shot_target_motion(ShotBody::Ship(0)).unwrap();
    let mut fall = fall(0.0, 0.0);
    fall.geometry = Geometry {
        target: ship.position - planet,
        ..guard_of(state, guard).geometry.unwrap()
    };
    fall
}

/// A guard that holds its fire at a target too close for every elevation it
/// tries fires once the target comes within reach, though the target moves
/// less than a unit. A ship hanging 17.55 above the ground 2 round the planet is
/// too close, and 16.65 above, within reach of the barrel at 80°. The guard
/// retains its aiming geometry across the 0.9 m drop and fires its first round
/// there with about the power that reaches the ship, since it kept the least
/// power that brought a round up to the ship's height, and its rounds spare its
/// own tank.
#[test]
fn a_guard_fires_at_a_target_that_comes_within_reach() {
    let mut state = planet();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    idle(&mut state, 60);
    hold_post(&mut state, guard);
    for _ in 0..120 {
        hang_ship(&mut state, 2.0, 17.55);
        idle(&mut state, 1);
    }
    let seen = state.tank_guard(guard).unwrap();
    let too_close = (Some(ShotBody::Ship(0)), Some(GuardHold::TooClose));
    assert_eq!((seen.target, seen.hold), too_close);
    assert!((seen.elevation - MAX_RAISED_ELEVATION).abs() < 1e-4);
    assert_eq!(state.tank_shots(guard).count(), 0);
    let held_geometry = guard_of(&mut state, guard).geometry;
    assert!(held_geometry.is_some());
    let mut first = None;
    let hang = |state: &mut SpacewarsState, _| {
        hang_ship(state, 2.0, 16.65);
        if first.is_none()
            && let Some(id) = state.tank_guard(guard).unwrap().pending
        {
            assert_eq!(
                guard_of(state, guard).geometry,
                held_geometry,
                "0.9 m drop should retain aiming geometry without reset"
            );
            let launch = &state.physics.tanks.shots[&id].launch;
            let (elevation, power) = (launch.elevation, launch.power);
            first = Some((elevation, power, toward_ship(state, guard).reach(elevation)));
        }
    };
    let (rounds, _) = engage(&mut state, guard, ShotBody::Tank(guard), 600, hang);
    let Some((elevation, power, Reach::Power(reaching))) = first else {
        panic!("{first:?}");
    };
    assert!((elevation - MAX_RAISED_ELEVATION).abs() < 1e-4);
    assert!((power - reaching).abs() < 1.0, "{power} {reaching}");
    assert!(!rounds.is_empty(), "{rounds:?}");
    assert!(rounds.iter().all(|&(_, harmed)| !harmed), "{rounds:?}");
    let shots = state.tank_shots(guard);
    let elevations: Vec<f32> = shots.map(|shot| shot.launch.elevation).collect();
    let high = |elevation: &f32| (elevation - MAX_RAISED_ELEVATION).abs() < 1e-4;
    assert!(
        !elevations.is_empty() && elevations.iter().all(high),
        "{elevations:?}"
    );
}

/// A guard holds its fire as too close, though the reckoning reaches its
/// target, where the power it would fire would bring its round down beside
/// its own tank. Here the bracket gives the cannon's least power, as rounds
/// that came down long can leave it, as a ship too close, 17.55 above the
/// ground 2 round the planet, comes within reach of the barrel at 80°, 16.65
/// above. A round at 80° and that power comes down about 4 from the tank. The
/// guard spends the ship, so it strikes a tank that comes instead, though the
/// ship stays nearer.
#[test]
fn a_guard_holds_its_fire_where_its_round_would_come_down_beside_its_tank() {
    let mut state = planet();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    idle(&mut state, 60);
    hold_post(&mut state, guard);
    for _ in 0..120 {
        hang_ship(&mut state, 2.0, 17.55);
        idle(&mut state, 1);
    }
    guard_of(&mut state, guard).bracket.power = cannon::MIN_POWER;
    let hang = |state: &mut SpacewarsState| hang_ship(state, 2.0, 16.65);
    let watched = watch(&mut state, guard, 600, hang);
    let fall = toward_ship(&mut state, guard);
    let reach = fall.reach(MAX_RAISED_ELEVATION);
    assert!(matches!(reach, Reach::Power(_)), "{reach:?}");
    let tank = located(&state, guard) - state.planets[0].position;
    let least = fall.lands(MAX_RAISED_ELEVATION, cannon::MIN_POWER, tank.length());
    let beside = least.map(|landing| landing.distance_to(tank));
    assert!(
        beside.is_some_and(|beside| (3.0..5.0).contains(&beside)),
        "{beside:?}"
    );
    let held = |seen: &GuardObservation| {
        seen.target == Some(ShotBody::Ship(0))
            && seen.hold == Some(GuardHold::TooClose)
            && seen.power == cannon::MIN_POWER
    };
    assert!(watched.iter().all(held), "{:?}", watched.last());
    assert_eq!(state.tank_shots(guard).count(), 0);
    let other = place(&mut state, Vec2::Y, -23.0, FIRST);
    let nearest = state.tank_opponents(guard, GUARD_RANGE)[0].body;
    assert_eq!(nearest, ShotBody::Ship(0));
    let hang = |state: &mut SpacewarsState, _| hang_ship(state, 2.0, 17.1);
    let (rounds, _) = engage(&mut state, guard, ShotBody::Tank(other), 600, hang);
    let at = Some(ShotBody::Tank(other));
    assert!(
        !rounds.is_empty() && rounds.iter().all(|&(target, _)| target == at),
        "{rounds:?}"
    );
    assert!(rounds.iter().any(|&(_, struck)| struck), "{rounds:?}");
}

/// A guard chooses an opponent by the round it would begin with for it, with
/// the power its rounds have scaled. Rounds at 80° at a ship hanging 17.1
/// above the ground 2 round the planet spare the guard's tank, but here each
/// reads as long, so the bracket steps the power down. Once the power the
/// bracket would begin with for the ship would bring a round down beside the
/// tank, the guard turns to a tank it can fight, without first holding its
/// fire at the ship.
#[test]
fn a_guard_chooses_by_the_power_its_rounds_have_scaled() {
    let mut state = smooth();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    let other = place(&mut state, Vec2::Y, -23.0, FIRST);
    idle(&mut state, 60);
    hold_post(&mut state, guard);
    hang_ship(&mut state, 2.0, 16.65);
    idle(&mut state, 1);
    let nearest = state.tank_opponents(guard, GUARD_RANGE)[0].body;
    assert_eq!(nearest, ShotBody::Ship(0));
    // Each round at the ship reads as one that expired, as a long one does.
    let ship = Some(ShotBody::Ship(0));
    let mut rewritten = Vec::new();
    let mut stay = pin(&state, other);
    let hang = |state: &mut SpacewarsState, _| {
        // Keep the alternative in sight and alive for the full choice test.
        stay(state);
        state.physics.tanks.actors.get_mut(&other).unwrap().health = TANK_HEALTH;
        hang_ship(state, 2.0, 16.65);
        let Some(id) = state.tank_guard(guard).unwrap().pending else {
            return;
        };
        let shot = state.physics.tanks.shots.get_mut(&id).unwrap();
        if shot.target != ship || rewritten.contains(&id) {
            return;
        }
        let Some(end) = shot.end.as_mut() else {
            return;
        };
        end.outcome = ShotOutcome::Expired;
        end.harm.clear();
        shot.flight.closest = None;
        rewritten.push(id);
    };
    let (rounds, watched) = engage(&mut state, guard, ShotBody::Tank(other), 900, hang);
    let at = Some(ShotBody::Tank(other));
    let (at_ship, at_other): (Vec<Round>, Vec<Round>) =
        rounds.iter().partition(|&&(target, _)| target == ship);
    assert!(!at_ship.is_empty() && !at_other.is_empty(), "{rounds:?}");
    assert!(
        at_other.iter().all(|&(target, _)| target == at),
        "{rounds:?}"
    );
    assert!(at_other.iter().any(|&(_, struck)| struck), "{rounds:?}");
    let held =
        |seen: &&GuardObservation| seen.target == ship && seen.hold == Some(GuardHold::TooClose);
    assert_eq!(watched.iter().find(held), None);
    let health = state.tank_snapshot(guard).unwrap().health;
    assert_eq!(health, TANK_HEALTH);
}

/// A guard begins again for a target that moves less than a unit, to where no
/// power reaches it from the barrel as the guard began it, if a new beginning
/// reaches it. A ship hanging 9.25 above the ground 8 round the planet takes the
/// barrel at 60°, and 0.75 higher, at 70°.
#[test]
fn a_guard_begins_again_for_a_target_that_moves_past_its_barrels_reach() {
    let mut state = planet();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    idle(&mut state, 60);
    assert!(state.guard_tank(guard));
    // Once the guard has fired at the ship, the ship rises 0.75.
    let mut rounds: Vec<(TankShotId, f32)> = Vec::new();
    for _ in 0..600 {
        let height = if rounds.is_empty() { 9.25 } else { 10.0 };
        hang_ship(&mut state, 8.0, height);
        idle(&mut state, 1);
        for shot in state.tank_shots(guard) {
            if rounds.iter().all(|&(id, _)| id != shot.id) {
                rounds.push((shot.id, shot.launch.elevation.to_degrees().round()));
            }
        }
    }
    let elevations: Vec<f32> = rounds.iter().map(|&(_, elevation)| elevation).collect();
    assert!(
        elevations.len() > 1 && elevations[0] == 60.0,
        "{elevations:?}"
    );
    assert!(
        elevations[1..].iter().all(|&elevation| elevation == 70.0),
        "{elevations:?}"
    );
    let seen = state.tank_guard(guard).unwrap();
    assert_eq!(seen.target, Some(ShotBody::Ship(0)));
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

/// Whether `tank`'s guard plans in the next step.
fn plans_next(state: &mut SpacewarsState, tank: TankId) -> bool {
    state.tick % GUARD_PLAN_TICKS == guard_of(state, tank).turn
}

/// Steps `state` until the next step is one in which `tank`'s guard plans.
fn to_plan(state: &mut SpacewarsState, tank: TankId) {
    while !plans_next(state, tank) {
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
            let plans = plans_next(state, guard);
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
    for (orbit, spin, along) in [(-0.065, 0.035, -12.0), (0.065, -0.035, 15.0)] {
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
            // Keep the target for all four lessons, even after three hits.
            |state| state.physics.tanks.actors.get_mut(&target).unwrap().health = TANK_HEALTH,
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

/// Where the center of mass of `tank` is.
fn located(state: &SpacewarsState, tank: TankId) -> Vec2 {
    let body = ShotBody::Tank(tank);
    state.shot_target_motion(body).unwrap().position
}

/// A guard fights an opponent it can reach before a nearer one it can't, and
/// doesn't take the nearer one as its target even for a plan. A ship whose
/// center of mass hangs 14 above the ground over the guard's tank is too
/// close for every elevation the guard tries, so the guard holds its fire at
/// the ship while it is the only opponent, and otherwise strikes a tank 16
/// along the ground.
#[test]
fn a_guard_fights_an_opponent_it_can_reach_before_a_nearer_one_it_cannot() {
    for with_tank in [false, true] {
        let mut state = planet();
        let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
        let tank = with_tank.then(|| place(&mut state, Vec2::Y, 16.0, FIRST));
        let planet = state.planets[0];
        let rotation = state.ships[0].rotation_radians;
        let hang_at = |state: &mut SpacewarsState, at: Vec2| {
            state.ships[0].position = at;
            state.ships[0].velocity = Vec2::ZERO;
            state.ships[0].rotation_radians = rotation;
        };
        // The ship's center of mass rides off its position, so the ship hangs
        // first to show how far.
        let over = planet.position + Vec2::Y * (planet.radius + 14.0);
        for _ in 0..2 {
            hang_at(&mut state, over);
            idle(&mut state, 1);
        }
        let offset = state
            .shot_target_motion(ShotBody::Ship(0))
            .unwrap()
            .position
            - over;
        let hang = |state: &mut SpacewarsState| hang_at(state, over - offset);
        for _ in 0..60 {
            hang(&mut state);
            idle(&mut state, 1);
        }
        let ship = state
            .shot_target_motion(ShotBody::Ship(0))
            .unwrap()
            .position;
        assert!(ship.distance_to(over) < 0.1, "{with_tank}: {ship:?}");
        let nearest = state.tank_opponents(guard, GUARD_RANGE)[0].body;
        assert_eq!(nearest, ShotBody::Ship(0), "{with_tank}");
        hold_post(&mut state, guard);
        let Some(tank) = tank else {
            for _ in 0..120 {
                hang(&mut state);
                idle(&mut state, 1);
            }
            let seen = state.tank_guard(guard).unwrap();
            let too_close = (Some(ShotBody::Ship(0)), Some(GuardHold::TooClose));
            assert_eq!((seen.target, seen.hold), too_close);
            assert_eq!(state.tank_shots(guard).count(), 0);
            continue;
        };
        let mut targets = Vec::new();
        let watch = |state: &mut SpacewarsState| {
            hang(state);
            targets.push(state.tank_guard(guard).unwrap().target);
        };
        let lessons = lessons(&mut state, guard, 900, watch, struck);
        assert!(struck(&state, &lessons), "{lessons:?}");
        let at = Some(ShotBody::Tank(tank));
        assert!(state.tank_shots(guard).all(|shot| shot.target == at));
        let taken = |target: &Option<ShotBody>| target.is_none() || *target == at;
        assert!(targets.iter().all(taken), "{targets:?}");
    }
}

/// A guard holds its fire at an opponent with a friend of its tank beside it,
/// where a round that struck the opponent could harm the friend, and makes no
/// move for it. It fights another opponent instead, though the one beside the
/// friend is nearer.
#[test]
fn a_guard_holds_its_fire_at_an_opponent_beside_a_friend() {
    for alone in [true, false] {
        let mut state = planet();
        let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
        let beside = place(&mut state, Vec2::Y, 16.0, FIRST);
        let friend = place(&mut state, Vec2::Y, 23.0, Allegiance::INITIAL_GOVERNMENT);
        let other = (!alone).then(|| place(&mut state, Vec2::Y, -19.0, FIRST));
        idle(&mut state, 60);
        let clearance = friend_clearance(ShotBody::Tank(beside));
        let near = state.tank_friend_near(guard, located(&state, beside), clearance);
        assert_eq!(near, Some(ShotBody::Tank(friend)));
        let nearest = state.tank_opponents(guard, GUARD_RANGE)[0].body;
        assert_eq!(nearest, ShotBody::Tank(beside));
        assert!(state.guard_tank(guard));
        let Some(other) = other else {
            idle(&mut state, 300);
            let seen = state.tank_guard(guard).unwrap();
            let held = (Some(ShotBody::Tank(beside)), Some(GuardHold::FriendNear), 0);
            assert_eq!((seen.target, seen.hold, seen.moves), held);
            assert_eq!(state.tank_shots(guard).count(), 0);
            continue;
        };
        let lessons = lessons(&mut state, guard, 900, |_| {}, struck);
        assert!(struck(&state, &lessons), "{lessons:?}");
        let at = Some(ShotBody::Tank(other));
        assert!(state.tank_shots(guard).all(|shot| shot.target == at));
    }
}

/// A guard keeps its target until its tank hasn't seen the target for
/// [`RETAIN_TICKS`], holding its fire though the tank sees another opponent,
/// and fights the target on once the tank sees it again. A target hidden for
/// longer it lets go, and it fights the other. Here the target drives off
/// beyond the horizon, where the planet hides it.
#[test]
fn a_guard_keeps_a_target_hidden_for_a_moment() {
    for back in [true, false] {
        let mut state = planet();
        let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
        let near = place(&mut state, Vec2::Y, 16.0, FIRST);
        let other = place(&mut state, Vec2::Y, -19.0, FIRST);
        idle(&mut state, 60);
        assert!(state.guard_tank(guard));
        let target = |state: &SpacewarsState| state.tank_guard(guard).unwrap().target;
        // At each plan, the tank sees its target.
        for _ in 0..3 {
            to_plan(&mut state, guard);
            let planned = state.tick;
            idle(&mut state, 1);
            assert_eq!(target(&state), Some(ShotBody::Tank(near)), "{back}");
            let sighted = guard_of(&mut state, guard).sighted;
            assert_eq!(sighted, Some((ShotBody::Tank(near), planned)), "{back}");
        }
        let (_, seen_at) = guard_of(&mut state, guard).sighted.unwrap();
        // Before the guard's tank has stood still for long enough to fire,
        // its target drives off beyond the horizon, still within the guard's
        // range.
        carry(&mut state, near, 40.0 - 16.0);
        idle(&mut state, 1);
        let opponents = state.tank_opponents(guard, GUARD_RANGE);
        assert!(
            opponents
                .iter()
                .any(|opponent| opponent.body == ShotBody::Tank(near))
        );
        let sight = state.tank_sight(guard, ShotBody::Tank(near));
        assert!(
            matches!(
                sight,
                Some(Sight::Blocked {
                    by: ShotStop::Ground,
                    ..
                })
            ),
            "{back}: {sight:?}"
        );
        let seen = state.tank_sight(guard, ShotBody::Tank(other));
        assert_eq!(seen, Some(Sight::Clear), "{back}");
        // Through the last plan before the guard would let its target go, it
        // keeps the target, and once its tank has stood still, it holds its
        // fire as it no longer sees the target.
        while state.tick <= seen_at + RETAIN_TICKS - GUARD_PLAN_TICKS {
            idle(&mut state, 1);
            assert_eq!(target(&state), Some(ShotBody::Tank(near)), "{back}");
        }
        let hold = state.tank_guard(guard).unwrap().hold;
        assert_eq!(hold, Some(GuardHold::Hidden), "{back}");
        assert_eq!(state.tank_shots(guard).count(), 0, "{back}");
        let fought = if back {
            carry(&mut state, near, 16.0 - 40.0);
            near
        } else {
            other
        };
        let lessons = lessons(
            &mut state,
            guard,
            900,
            |_| {},
            |_, lessons| !lessons.is_empty(),
        );
        let first = lessons.first().map(|lesson| lesson.0);
        assert_eq!(first, Some(GuardLesson::Learned(Outcome::Hit)), "{back}");
        let at = Some(ShotBody::Tank(fought));
        let aimed = state.tank_shots(guard).all(|shot| shot.target == at);
        assert!(aimed, "{back}");
    }
}

/// A friend beyond a target's [`friend_clearance`] stands beyond the blast of
/// a round that strikes the target. The round bursts within a round's radius
/// of the target's hull, and its blast meets a friend only within 5 of the
/// friend's hull or of the circles a blast meets the friend as. A ship's hull
/// reaches farthest, with its wings closed, and a tank's, a rover's or a
/// pilot's on foot no farther than [`TANK_REACH`].
#[test]
fn a_friend_beyond_the_clearance_stands_beyond_a_rounds_blast() {
    let mut state = planet();
    let tank = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    idle(&mut state, 60);
    // How far a unit's hull, and the circles a blast meets it as, reach from
    // its center of mass, as the world holds the unit.
    let reach = |body: ShotBody, entity: PhysicsId| {
        let center = state.shot_target_motion(body).unwrap().position;
        let world = &state.physics.world;
        let recipient = Recipient::Body { key: 0, entity };
        let bodies = world.entity_bodies(entity).iter();
        let circles = bodies.flat_map(|&body| body_circles(world, body, recipient, 1.0));
        let circles = circles.map(|circle| circle.center.distance_to(center) + circle.radius);
        let options = RayCastOptions {
            max_distance: 60.0,
            ..RayCastOptions::default()
        };
        let hull = (0..1440).filter_map(|n| {
            let along = Vec2::X.rotate_radians(n as f32 * TAU / 1440.0);
            let ray = world.cast_ray_keeping(center + along * 30.0, -along, options, |collider| {
                collider.entity == entity
            });
            ray.map(|hit| hit.point.distance_to(center))
        });
        circles.chain(hull).fold(0.0, f32::max)
    };
    let tank_entity = state.physics.tanks.actors[&tank].assembly.entity();
    let tank = reach(ShotBody::Tank(tank), tank_entity);
    let rover = state.rovers[0].id;
    let rover = reach(ShotBody::Rover(rover), crate::physics::rover_entity(rover));
    let pilot = crate::spaceling_geometry::HALF_SEGMENT + crate::spaceling_geometry::RADIUS;
    assert!(tank > 1.85 && rover > 2.5, "{tank} {rover}");
    assert!(
        tank.max(rover).max(pilot) <= TANK_REACH,
        "{tank} {rover} {pilot}"
    );
    // A ship's hull and its feet, from the hull's centroid, where its center
    // of mass is, in each form and at each angle of its wings.
    let mut ship: f32 = 0.0;
    for form in [ShipForm::Ship, ShipForm::EscapePod] {
        for step in 0..=16 {
            let wings = crate::MAX_WING_THETA * step as f32 / 16.0;
            let hull = crate::physics::ship_collision_hull_for(form, wings);
            let edges = (0..hull.len()).map(|n| (hull[n], hull[(n + 1) % hull.len()]));
            let (area, moment) = edges.fold((0.0, Vec2::ZERO), |(area, moment), (a, b)| {
                let cross = a.x * b.y - b.x * a.y;
                (area + cross, moment + (a + b) * cross)
            });
            let centroid = moment * (1.0 / (3.0 * area));
            let (feet, radius) = crate::physics::surface_landing_geometry(form);
            let feet = feet.iter().map(|foot| foot.distance_to(centroid) + radius);
            let hull = hull.iter().map(|point| point.distance_to(centroid));
            ship = hull.chain(feet).fold(ship, f32::max);
        }
    }
    assert!(ship > 5.0 && ship <= SHIP_REACH, "{ship}");
    let burst = cannon::BLAST.radius + cannon::ROUND_RADIUS;
    assert!(friend_clearance(ShotBody::Ship(0)) >= burst + ship + tank);
    let ground = [
        ShotBody::Tank(TankId(0)),
        ShotBody::Rover(0),
        ShotBody::Spaceling(0),
    ];
    for target in ground {
        assert!(friend_clearance(target) >= burst + tank.max(rover).max(pilot) + tank);
    }
}

/// Rewrites the record of `guard`'s round that has just ended, if `met` says
/// so of its target, as that of a round that stopped on the ground 4 short of
/// its target and 3 above the target's height: a round that met something in
/// its arc. `rewritten` holds the last round it rewrote.
fn meet_something(
    state: &mut SpacewarsState,
    guard: TankId,
    met: impl Fn(Option<ShotBody>) -> bool,
    rewritten: &mut Option<TankShotId>,
) {
    let Some(id) = state.tank_guard(guard).unwrap().pending else {
        return;
    };
    let center = state.planets[0].position;
    let shot = state.physics.tanks.shots.get_mut(&id).unwrap();
    let aimed = met(shot.target) && *rewritten != Some(id);
    let (Some(end), Some(aim), true) = (shot.end.as_mut(), shot.flight.target, aimed) else {
        return;
    };
    let aim = aim.position - center;
    let short = shot.launch.facing * 4.0 / aim.length();
    let high = (aim.length() + 3.0) / aim.length();
    end.position = center + aim.rotate_radians(short) * high;
    end.outcome = on_ground();
    end.harm.clear();
    shot.flight.closest = None;
    *rewritten = Some(id);
}

/// A guard whose rounds raised its barrel to an elevation that no power
/// reaches its target from holds its fire at the target while the target and
/// the tank keep their places, and fights another opponent once one comes.
/// Here rounds at a tank 23 along read as ones that met something, which
/// raises the barrel to 80°, where no power reaches that far.
#[test]
fn a_guard_turns_from_a_target_its_raised_barrel_cannot_reach() {
    let mut state = smooth();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    let far = place(&mut state, Vec2::Y, 23.0, FIRST);
    idle(&mut state, 60);
    hold_post(&mut state, guard);
    let at_far = Some(ShotBody::Tank(far));
    let mut rewritten = None;
    let mut stay = pin(&state, far);
    let rewrite = |state: &mut SpacewarsState| {
        stay(state);
        state.physics.tanks.actors.get_mut(&far).unwrap().health = TANK_HEALTH;
        meet_something(state, guard, |target| target == at_far, &mut rewritten);
    };
    let held = |state: &SpacewarsState, _: &[Lesson]| {
        let seen = state.tank_guard(guard).unwrap();
        seen.hold == Some(GuardHold::OutOfReach)
    };
    let raised = lessons(&mut state, guard, 3000, rewrite, held);
    let blocked = GuardLesson::Learned(Outcome::Blocked);
    assert_eq!(raised.len(), 3, "{raised:?}");
    for (n, &(lesson, _, elevation)) in raised.iter().enumerate() {
        let at = START_ELEVATION + RAISE * n as f32;
        assert_eq!(lesson, blocked, "{raised:?}");
        assert!((elevation - at).abs() < 1e-4, "{raised:?}");
    }
    let seen = state.tank_guard(guard).unwrap();
    assert!((seen.elevation - MAX_RAISED_ELEVATION).abs() < 1e-4);
    // With no other opponent, it holds its fire at the target.
    idle(&mut state, 300);
    let fired = seen.fired;
    let seen = state.tank_guard(guard).unwrap();
    let held = (seen.target, seen.hold, seen.fired);
    assert_eq!(held, (at_far, Some(GuardHold::OutOfReach), fired));
    // Another opponent comes, which it strikes.
    let last = state.tank_shots(guard).map(|shot| shot.id).max().unwrap();
    let other = place(&mut state, Vec2::Y, -16.0, FIRST);
    let lessons = lessons(&mut state, guard, 900, |_| {}, struck);
    assert!(struck(&state, &lessons), "{lessons:?}");
    let at_other = Some(ShotBody::Tank(other));
    let at = |shot: &TankShot| shot.target == at_other;
    let since: Vec<&TankShot> = state
        .tank_shots(guard)
        .filter(|shot| shot.id > last)
        .collect();
    assert!(
        !since.is_empty() && since.iter().all(|shot| at(shot)),
        "{since:?}"
    );
}

/// A guard turns from a target its rounds show, with the barrel at 80°, that
/// it can't serve from where its tank stands, to another opponent it can
/// fight. Should its rounds show that it can serve neither, it holds its
/// fire, rather than turning from one to the other and firing the same
/// rounds again.
#[test]
fn a_guard_turns_from_a_target_its_rounds_cannot_serve() {
    for both in [false, true] {
        let mut state = planet();
        let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
        let near = place(&mut state, Vec2::Y, 12.0, FIRST);
        let other = place(&mut state, Vec2::Y, -16.0, FIRST);
        idle(&mut state, 60);
        hold_post(&mut state, guard);
        // The players' ships hang where they are, beyond the guard's range, as
        // the fight runs on.
        let ships = [state.ships[0].position, state.ships[1].position];
        let hang = |state: &mut SpacewarsState| {
            for (ship, at) in state.ships.iter_mut().zip(ships) {
                ship.position = at;
                ship.velocity = Vec2::ZERO;
            }
        };
        // The guard's rounds strike the tanks, which stay whole, and each
        // record of a round at the near tank, or at either if `both`, reads as
        // a round that stopped on the ground 4 short of its target and 3 above
        // its height. The world keeps only the newest records, so the test
        // notes each round's target as the round flies.
        let (at_near, at_other) = (Some(ShotBody::Tank(near)), Some(ShotBody::Tank(other)));
        let met = |target| target == at_near || both && target == at_other;
        let mut rewritten = None;
        let mut fired = Vec::new();
        let rewrite = |state: &mut SpacewarsState| {
            hang(state);
            for tank in [near, other] {
                state.physics.tanks.actors.get_mut(&tank).unwrap().health = TANK_HEALTH;
            }
            if let Some(id) = state.tank_guard(guard).unwrap().pending
                && fired.last().is_none_or(|&(last, _)| last != id)
            {
                fired.push((id, state.physics.tanks.shots[&id].target));
            }
            meet_something(state, guard, met, &mut rewritten);
        };
        let held = |state: &SpacewarsState| {
            state.tank_guard(guard).unwrap().hold == Some(GuardHold::Blocked)
        };
        let lessons = lessons(&mut state, guard, 6000, rewrite, |state, lessons| {
            struck(state, lessons) || held(state)
        });
        let targets: Vec<Option<ShotBody>> = fired.iter().map(|&(_, target)| target).collect();
        let first = targets
            .iter()
            .take_while(|&&target| target == at_near)
            .count();
        assert!(first >= 2, "{both} {targets:?}");
        assert!(
            targets[first..].iter().all(|&target| target == at_other),
            "{both} {targets:?}"
        );
        // The rounds at each target that the guard can't serve end with two in
        // a row that met something with the barrel at 80°.
        let blocked = GuardLesson::Learned(Outcome::Blocked);
        let spent = |lessons: &[Lesson]| {
            let highest = |lesson: &Lesson| (lesson.2 - MAX_RAISED_ELEVATION).abs() < 1e-4;
            lessons.len() >= 2
                && lessons.iter().all(|lesson| lesson.0 == blocked)
                && lessons[lessons.len() - 2..].iter().all(highest)
        };
        let (on_near, on_other) = lessons.split_at(first);
        assert!(spent(on_near), "{both} {lessons:?}");
        if both {
            assert!(spent(on_other), "{lessons:?}");
            // Each plan looks along a line to each opponent but the near tank,
            // whose rounds spent it, and along none twice.
            let fired = state.tank_guard(guard).unwrap().fired;
            for _ in 0..1200 {
                hang(&mut state);
                idle(&mut state, 1);
                let casts = state.tank_work().sight_casts;
                let told = state.tank_opponents(guard, GUARD_RANGE).len();
                assert!(casts < told, "{casts} {told}");
            }
            let seen = state.tank_guard(guard).unwrap();
            assert_eq!((seen.hold, seen.fired), (Some(GuardHold::Blocked), fired));
            assert_eq!(seen.target, at_other);
            // Once the other leaves the game, its mark goes with it, and the
            // guard holds its fire at the near tank, which is still spent.
            state.remove_tank(other);
            to_plan(&mut state, guard);
            idle(&mut state, 1);
            let seen = state.tank_guard(guard).unwrap();
            assert_eq!(
                (seen.target, seen.hold),
                (at_near, Some(GuardHold::Blocked))
            );
            let marks = |state: &mut SpacewarsState| {
                let spent = guard_of(state, guard).spent.iter();
                spent.map(|spent| spent.body).collect::<Vec<_>>()
            };
            assert_eq!(marks(&mut state), [ShotBody::Tank(near)]);
            // Once the guard's tank moves, the near tank's mark goes too, and
            // the guard fights it again.
            carry(&mut state, guard, -2.0);
            to_plan(&mut state, guard);
            idle(&mut state, 1);
            assert_eq!(marks(&mut state), []);
            for _ in 0..300 {
                hang(&mut state);
                idle(&mut state, 1);
            }
            assert!(state.tank_guard(guard).unwrap().fired > fired);
        } else {
            let hit = GuardLesson::Learned(Outcome::Hit);
            assert_eq!(
                on_other.last().map(|lesson| lesson.0),
                Some(hit),
                "{lessons:?}"
            );
        }
    }
}

/// The proving ground with the smooth surface that the surface games'
/// planets have, where a tank drives anywhere round the planet. The planet is
/// nobody's, so no player's rover drives about on it.
fn smooth() -> SpacewarsState {
    let mut state = planet();
    state.planets[0].owner_id = None;
    state.terrain.planets.remove(&0);
    state.terrain.surface = TerrainSurface::Interpolated;
    state.enable_planet_terrain(0).unwrap();
    idle(&mut state, 1);
    state
}

/// How far round the planet the center of mass of `tank` stands from the
/// planet's top as the planet began, clockwise where positive, in the
/// planet's turning frame.
fn along_of(state: &SpacewarsState, tank: TankId) -> f32 {
    let planet = state.physics.world.motion(state.physics.planet_body(0));
    let planet = planet.unwrap();
    let at = (located(state, tank) - planet.position).rotate_radians(-planet.angle);
    -wrap(at.y.atan2(at.x) - PI / 2.0) * state.planets[0].radius
}

/// Holds `tank` still on the ground with its brakes.
fn brake(state: &mut SpacewarsState, tank: TankId) {
    let command = TankCommand {
        brake: true,
        ..TankCommand::default()
    };
    assert!(state.command_tank(tank, command));
}

/// Cuts the material out of a circle of `radius` cells, centered a unit under
/// the ground `along` round the planet from the top, and completes the steps
/// the cut takes.
fn cut(state: &mut SpacewarsState, along: f32, radius: u32) {
    let planet = state.planets[0];
    let local = Vec2::Y.rotate_radians(-along / planet.radius) * (planet.radius - 1.0);
    let center = state.terrain.planets[&0]
        .field
        .local_to_cell(local)
        .unwrap();
    let brush = Brush::Circle { center, radius };
    let mode = EditMode::Remove;
    state
        .queue_planet_edit(0, TerrainEdit { brush, mode })
        .unwrap();
    idle(state, 2);
}

/// Steps the world `ticks` times, doing `before` before each step, and tells
/// what `guard`'s guard was doing after each.
fn watch(
    state: &mut SpacewarsState,
    guard: TankId,
    ticks: usize,
    mut before: impl FnMut(&mut SpacewarsState),
) -> Vec<GuardObservation> {
    (0..ticks)
        .map(|_| {
            before(state);
            idle(state, 1);
            state.tank_guard(guard).unwrap()
        })
        .collect()
}

/// The ticks over which the guard drove, move by move, as `watched` shows. A
/// move ends where the guard no longer drives, or makes another move.
fn moves_in(watched: &[GuardObservation]) -> Vec<std::ops::Range<usize>> {
    let mut moves = Vec::new();
    let mut began: Option<(usize, u32)> = None;
    for (tick, seen) in watched.iter().enumerate() {
        if let Some((start, made)) = began
            && (seen.drive.is_none() || seen.moves != made)
        {
            moves.push(start..tick);
            began = None;
        }
        if began.is_none() && seen.drive.is_some() {
            began = Some((tick, seen.moves));
        }
    }
    moves
}

/// Holds `tank` where it stands, as ground its wheels can't climb would, by
/// setting each of its bodies back where it stood, and still, before each
/// step.
fn pin(state: &SpacewarsState, tank: TankId) -> impl FnMut(&mut SpacewarsState) + use<> {
    let bodies = state.physics.tanks.actors[&tank].assembly.bodies();
    let world = &state.physics.world;
    let poses = bodies.map(|body| world.motion(body).unwrap());
    move |state| {
        for (body, motion) in bodies.into_iter().zip(poses) {
            let world = &mut state.physics.world;
            assert!(world.set_pose(body, motion.position, motion.angle, true));
            assert!(world.set_velocity(body, Vec2::ZERO, 0.0, true));
        }
    }
}

/// A guard drives its tank toward an opponent beyond its horizon, which
/// stands about 27 along the ground on the smooth proving ground, stops once
/// the tank sees the opponent, and strikes it from there once the tank has
/// settled, on a planet that turns or not.
#[test]
fn a_guard_drives_toward_an_opponent_beyond_its_horizon_and_strikes_it() {
    for spin in [0.0, 0.035] {
        let mut state = smooth();
        state.planets[0].wrapper_omega = spin;
        let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
        let other = place(&mut state, Vec2::Y, 37.0, FIRST);
        // A planet that turns starts turning only after the guard's tank is
        // placed on it, so the ground slides under that tank until it brakes.
        brake(&mut state, guard);
        brake(&mut state, other);
        idle(&mut state, 120);
        let sight = state.tank_sight(guard, ShotBody::Tank(other));
        assert!(matches!(sight, Some(Sight::Blocked { .. })), "{spin}");
        assert!(state.guard_tank(guard));
        let mut apart = Vec::new();
        let watched = watch(&mut state, guard, 600, |state| {
            apart.push(along_of(state, other) - along_of(state, guard));
        });
        let hit = Some(GuardLesson::Learned(Outcome::Hit));
        let struck = watched.iter().position(|seen| seen.last == hit);
        let struck = struck.unwrap_or_else(|| panic!("{spin} {watched:?}"));
        let moves = moves_in(&watched[..struck]);
        assert_eq!(moves.len(), 1, "{spin}");
        let target = Some(ShotBody::Tank(other));
        let drove = &watched[moves[0].clone()];
        assert!(
            drove
                .iter()
                .all(|seen| seen.drive == Some(1.0) && seen.target == target)
        );
        let stopped = moves[0].end;
        assert_eq!(watched[stopped].halt, Some(GuardHalt::Arrived), "{spin}");
        let moved = watched[stopped].from_post;
        assert!(
            moved > 2.0 && (25.0..28.0).contains(&apart[stopped]),
            "{spin} {moved} {apart:?}"
        );
        let fired = watched.iter().position(|seen| seen.fired > 0).unwrap();
        assert!(fired >= stopped + STILL_TICKS as usize, "{spin}");
    }
}

/// A guard drives its tank away from a ship hanging too close above it for
/// every elevation, with the barrel raised to 80°, to a unit past where the
/// reckoning first reaches the ship. It fires at the ship once the tank has
/// settled there. Once the tank creeps half a unit back toward the ship, the
/// guard fires on from there, and makes no other move.
#[test]
fn a_guard_drives_away_from_a_ship_too_close_to_where_it_reaches() {
    let mut state = smooth();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    idle(&mut state, 60);
    assert!(state.guard_tank(guard));
    let hang = |state: &mut SpacewarsState| hang_ship(state, 1.0, 24.0);
    let mut watched = Vec::new();
    while watched
        .last()
        .is_none_or(|seen: &GuardObservation| seen.fired == 0)
    {
        assert!(watched.len() < 900);
        watched.extend(watch(&mut state, guard, 1, hang));
    }
    let fired = watched.len() - 1;
    carry(&mut state, guard, 0.5);
    watched.extend(watch(&mut state, guard, 600, hang));
    let moves = moves_in(&watched);
    assert_eq!(moves.len(), 1, "{watched:?}");
    let ship = Some(ShotBody::Ship(0));
    let raised = |seen: &GuardObservation| (seen.elevation - MAX_RAISED_ELEVATION).abs() < 1.0e-4;
    let drove = &watched[moves[0].clone()];
    assert!(
        drove
            .iter()
            .all(|seen| seen.drive == Some(-1.0) && seen.target == ship)
    );
    assert!(drove.iter().all(raised));
    let stopped = watched[moves[0].end];
    assert_eq!(stopped.halt, Some(GuardHalt::Arrived));
    assert!(stopped.from_post < -1.0, "{stopped:?}");
    assert!(fired >= moves[0].end + STILL_TICKS as usize);
    let last = watched.last().unwrap();
    let again = last.fired > watched[fired].fired;
    assert!(again && raised(last), "{last:?}");
}

/// A guard holds its fire as too close at an opponent nearer its own tank
/// than [`friend_clearance`], whose blast where a round struck it would reach
/// the tank, though the reckoning reaches it and a round that missed it would
/// come down beyond the blast's reach of the tank. The guard drives away from
/// an opponent 9.5 along the smooth proving ground to a unit past where the
/// opponent first stands clear of the tank, and strikes it from there with
/// rounds that spare the tank. Held to its post, it holds its fire.
#[test]
fn a_guard_drives_away_from_an_opponent_beside_its_tank() {
    for held in [false, true] {
        let mut state = smooth();
        let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
        let opponent = place(&mut state, Vec2::Y, 9.5, FIRST);
        idle(&mut state, 60);
        assert!(state.guard_tank(guard));
        if held {
            hold_post(&mut state, guard);
        }
        let clearance = friend_clearance(ShotBody::Tank(opponent));
        let apart =
            |state: &SpacewarsState| located(state, guard).distance_to(located(state, opponent));
        assert!(apart(&state) < clearance, "{}", apart(&state));
        // The opponent stays whole, so the guard fights it throughout.
        let parked = |state: &mut SpacewarsState, _| {
            park(state, 0);
            park(state, 1);
            state
                .physics
                .tanks
                .actors
                .get_mut(&opponent)
                .unwrap()
                .health = TANK_HEALTH;
        };
        let (rounds, watched) = engage(&mut state, guard, ShotBody::Tank(opponent), 600, parked);
        let body = Some(ShotBody::Tank(opponent));
        let mut planned = watched.iter().skip_while(|seen| seen.target.is_none());
        assert!(planned.all(|seen| seen.target == body), "{watched:?}");
        let health = state.tank_snapshot(guard).unwrap().health;
        assert_eq!(health, TANK_HEALTH, "{rounds:?}");
        let moves = moves_in(&watched);
        if held {
            let too_close = |seen: &GuardObservation| seen.hold == Some(GuardHold::TooClose);
            assert!(watched[60..].iter().all(too_close), "{watched:?}");
            assert!(moves.is_empty() && rounds.is_empty(), "{rounds:?}");
            // A round fired at the opponent from the elevation the guard
            // began at would come down beyond the blast's reach of the tank if
            // it met nothing.
            let elevation = watched.last().unwrap().elevation;
            let mut fall = fall(0.0, 0.0);
            fall.geometry = guard_of(&mut state, guard).geometry.unwrap();
            let Reach::Power(power) = fall.reach(elevation) else {
                panic!("some power reaches");
            };
            let tank = located(&state, guard) - state.planets[0].position;
            let landing = fall.lands(elevation, power, tank.length()).unwrap();
            assert!(landing.distance_to(tank) > GROUND_CLEARANCE, "{landing:?}");
            continue;
        }
        assert_eq!(moves.len(), 1, "{watched:?}");
        let drove = &watched[moves[0].clone()];
        assert!(drove.iter().all(|seen| seen.drive == Some(-1.0)));
        assert_eq!(watched[moves[0].end].halt, Some(GuardHalt::Arrived));
        assert!(apart(&state) > clearance + 0.5, "{}", apart(&state));
        assert!(rounds.len() >= 3, "{rounds:?}");
        assert!(
            rounds.iter().all(|&(target, _)| target == body),
            "{rounds:?}"
        );
        assert!(rounds.iter().any(|&(_, struck)| struck), "{rounds:?}");
    }
}

/// A guard ends a move once its tank has moved less than a quarter unit along
/// the ground in as long as it takes to settle, as against ground its wheels
/// can't climb, and makes no other move that way from there. Once the move
/// ends, the guard holds its fire until the tank has settled again. Here the
/// tank drives away from a ship hanging too close above it, and is held where
/// it stands, either as it sets out or once it has driven 36 ticks. In the
/// second case it also shakes up and down as it drives, faster than the guard
/// counts as standing still.
#[test]
fn a_guard_ends_a_move_that_makes_no_headway() {
    for (driven, shaking) in [(0, false), (36, true)] {
        let mut state = smooth();
        let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
        idle(&mut state, 60);
        assert!(state.guard_tank(guard));
        let hang = |state: &mut SpacewarsState| hang_ship(state, 1.0, 24.0);
        let mut watched = Vec::new();
        while watched
            .last()
            .is_none_or(|seen: &GuardObservation| seen.drive.is_none())
        {
            assert!(watched.len() < 600);
            watched.extend(watch(&mut state, guard, 1, hang));
        }
        let began = watched.len() - 1;
        watched.extend(watch(&mut state, guard, driven, hang));
        let free = watched.len() - 1;
        let mut pinned = pin(&state, guard);
        let up = (located(&state, guard) - state.planets[0].position).normalized();
        let mut shake = 0.6;
        watched.extend(watch(&mut state, guard, 600, |state| {
            hang(state);
            pinned(state);
            if shaking && state.tank_guard(guard).unwrap().drive.is_some() {
                push(state, guard, up * shake);
                shake = -shake;
            }
        }));
        let moves = moves_in(&watched);
        assert_eq!(moves.len(), 1, "{driven} {moves:?}");
        assert_eq!(moves[0].start, began, "{driven} {moves:?}");
        let ended = moves[0].end;
        let halt = watched[ended].halt;
        assert_eq!(
            halt,
            Some(GuardHalt::Route),
            "{driven} {:?}",
            watched[ended]
        );
        // The guard checks the tank's headway every 30 ticks from the start of
        // the move, so it ends the move within two checks of the hold.
        let took = ended - free;
        let least = if driven == 0 { STILL_TICKS } else { 0 } as usize;
        let most = (2 * STILL_TICKS + GUARD_PLAN_TICKS) as usize;
        assert!((least..=most).contains(&took), "{driven} {took}");
        let settling = &watched[ended..ended + STILL_TICKS as usize];
        let moving = |seen: &GuardObservation| seen.hold == Some(GuardHold::Moving);
        assert!(settling.iter().all(moving), "{driven} {settling:?}");
        let last = watched.last().unwrap();
        let held = (last.hold, last.halt, last.moves);
        let refused = (Some(GuardHold::TooClose), Some(GuardHalt::Route), 1);
        assert_eq!(held, refused, "{driven} {last:?}");
    }
}

/// A guard's tank refuses to drive into a gap cut in the ground between it
/// and an opponent beyond its horizon. The guard stops the tank short of the
/// gap, where the ground still holds it up, and makes no other move that way
/// from there. Once the tank stands 3 back, the guard drives that way again,
/// and stops short of the gap again.
#[test]
fn a_guard_stops_short_of_a_gap_and_holds_its_ground() {
    let mut state = smooth();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    place(&mut state, Vec2::Y, 37.0, FIRST);
    idle(&mut state, 60);
    // The gap runs from about 7 to 13 along the ground.
    cut(&mut state, 10.0, 3);
    assert!(state.guard_tank(guard));
    let mut refused = 0;
    let mut watch_refusals = |state: &mut SpacewarsState, ticks| {
        watch(state, guard, ticks, |state| {
            refused += usize::from(state.tank_snapshot(guard).unwrap().drive_blocked);
        })
    };
    let mut watched = watch_refusals(&mut state, 600);
    assert_eq!(moves_in(&watched).len(), 1, "{watched:?}");
    carry(&mut state, guard, -3.0);
    watched.extend(watch_refusals(&mut state, 600));
    assert!(refused > 0);
    let moves = moves_in(&watched);
    let halts: Vec<_> = moves.iter().map(|span| watched[span.end].halt).collect();
    assert_eq!(halts, [Some(GuardHalt::Route); 2], "{moves:?}");
    for span in &moves {
        assert!(
            watched[span.clone()]
                .iter()
                .all(|seen| seen.drive == Some(1.0))
        );
    }
    let last = watched.last().unwrap();
    let held = (last.hold, last.halt, last.moves);
    assert_eq!(held, (Some(GuardHold::NoTarget), Some(GuardHalt::Route), 2));
    // The tank's hull reaches about 2.6 from its center of mass.
    assert!((1.0..4.4).contains(&along_of(&state, guard)), "{last:?}");
    assert!(state.tank_snapshot(guard).unwrap().support.is_some());
}

/// A guard drives its tank toward a target that its rounds show it can't
/// serve from where the tank stands, and strikes the target from where the
/// tank stops, since the target's mark goes with the tank's move. Each round
/// reads as one that met something in its arc until the guard drives. At a
/// tank 16 along, the rounds raise the barrel to 80°, where two in a row
/// spend the target as blocked; at one 23 along, they raise the barrel past
/// where the reckoning reaches the target.
#[test]
fn a_guard_drives_toward_a_target_it_cannot_serve_from_where_it_stands() {
    for at in [16.0, 23.0] {
        let mut state = smooth();
        let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
        let other = place(&mut state, Vec2::Y, at, FIRST);
        brake(&mut state, other);
        idle(&mut state, 60);
        assert!(state.guard_tank(guard));
        let target = Some(ShotBody::Tank(other));
        let mut rewritten = None;
        let watched = watch(&mut state, guard, 3000, |state| {
            state.physics.tanks.actors.get_mut(&other).unwrap().health = TANK_HEALTH;
            if state.tank_guard(guard).unwrap().moves == 0 {
                meet_something(state, guard, |aimed| aimed == target, &mut rewritten);
            }
        });
        let hit = Some(GuardLesson::Learned(Outcome::Hit));
        let struck = watched.iter().position(|seen| seen.last == hit);
        let struck = struck.unwrap_or_else(|| panic!("{at} {watched:?}"));
        let moves = moves_in(&watched[..struck]);
        assert_eq!(moves.len(), 1, "{at} {moves:?}");
        // The guard set out as it learned from a round that met something.
        let began = watched[moves[0].start];
        let blocked = Some(GuardLesson::Learned(Outcome::Blocked));
        let raised = (began.elevation - MAX_RAISED_ELEVATION).abs() < 1.0e-4;
        assert!(began.last == blocked && raised, "{at} {began:?}");
        let drove = &watched[moves[0].clone()];
        assert!(
            drove
                .iter()
                .all(|seen| seen.drive == Some(1.0) && seen.target == target)
        );
        let stopped = watched[moves[0].end];
        assert_eq!(stopped.halt, Some(GuardHalt::Arrived), "{at}");
        assert!(stopped.from_post < 3.0, "{at} {stopped:?}");
    }
}

/// A guard whose tank stands within a unit of its leash makes no move that
/// way, though its target calls for one: a ship hangs too close above the
/// tank, on its post's side, with the tank 11.5 from its post.
#[test]
fn a_guard_makes_no_move_within_a_unit_of_its_leash() {
    let mut state = smooth();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    idle(&mut state, 60);
    assert!(state.guard_tank(guard));
    // The guard takes its post once the tank has settled under it.
    while guard_of(&mut state, guard).post.is_none() {
        idle(&mut state, 1);
    }
    carry(&mut state, guard, 11.5);
    let watched = watch(&mut state, guard, 300, |state| {
        let along = along_of(state, guard) - 4.0;
        hang(state, 0, along, 24.0);
    });
    let last = watched.last().unwrap();
    let held = (last.hold, last.halt, last.moves);
    assert_eq!(
        held,
        (Some(GuardHold::TooClose), Some(GuardHalt::Leash), 0),
        "{last:?}"
    );
    assert!((11.0..12.0).contains(&last.from_post), "{last:?}");
}

/// A guard drives its tank no farther from its post than its leash, nor
/// farther in all than its travel, whatever it targets. A ship that hangs too
/// close above the tank wherever the tank goes keeps the guard driving away
/// from it to the leash. Once the other ship hangs too close on the tank's
/// other side, the guard drives back past
/// its post, until it has driven as far as it may, and then it makes no move
/// for either ship. It settles between its moves. Each ship's center of mass
/// hangs about 3 round the planet from the tank's.
#[test]
fn a_guard_drives_no_farther_than_its_leash_and_its_travel() {
    let mut state = smooth();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    idle(&mut state, 60);
    assert!(state.guard_tank(guard));
    let mut watched = Vec::new();
    for (ship, off, ticks) in [(0, 2.0, 600), (1, -4.0, 700), (0, 2.0, 300)] {
        watched.extend(watch(&mut state, guard, ticks, |state| {
            park(state, 1 - ship);
            let along = along_of(state, guard) + off;
            hang(state, ship, along, 24.0);
        }));
    }
    let moves = moves_in(&watched);
    let halts: Vec<_> = moves.iter().map(|span| watched[span.end].halt).collect();
    use GuardHalt::{Deadline, Exhausted, Leash};
    assert_eq!(halts, [Leash, Deadline, Exhausted].map(Some), "{moves:?}");
    for pair in moves.windows(2) {
        assert!(
            pair[1].start >= pair[0].end + STILL_TICKS as usize,
            "{moves:?}"
        );
    }
    for span in &moves {
        assert!(
            span.len() <= (MOVE_TICKS + GUARD_PLAN_TICKS) as usize,
            "{moves:?}"
        );
    }
    for seen in &watched {
        assert!(seen.from_post.abs() <= LEASH + 0.5, "{seen:?}");
        assert!(seen.travel <= TRAVEL + 0.5, "{seen:?}");
    }
    let last = watched.last().unwrap();
    let held = (last.hold, last.halt, last.moves);
    assert_eq!(held, (Some(GuardHold::TooClose), Some(Exhausted), 3));
}

/// A guard makes no more moves than it may, though its target keeps calling
/// for them, and it settles before each. An opponent beyond the tank's
/// horizon moves to the tank's other side as each move goes on, so that the
/// guard ends the move and, once the tank has settled, drives the other way.
#[test]
fn a_guard_makes_no_more_moves_than_it_may() {
    let mut state = smooth();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    let other = place(&mut state, Vec2::Y, 38.0, FIRST);
    idle(&mut state, 60);
    assert!(state.guard_tank(guard));
    let mut watched = watch(&mut state, guard, 100, |_| {});
    for turn in 0..MOVES + 1 {
        let side = if turn % 2 == 0 { -1.0 } else { 1.0 };
        let by = along_of(&state, guard) + 38.0 * side - along_of(&state, other);
        carry(&mut state, other, by);
        watched.extend(watch(&mut state, guard, 100, |_| {}));
    }
    let moves = moves_in(&watched);
    assert_eq!(moves.len(), MOVES as usize, "{moves:?}");
    for (n, span) in moves.iter().enumerate() {
        assert_eq!(watched[span.end].halt, Some(GuardHalt::Lost), "{n}");
        let way = if n % 2 == 0 { 1.0 } else { -1.0 };
        assert!(
            watched[span.clone()]
                .iter()
                .all(|seen| seen.drive == Some(way))
        );
    }
    for pair in moves.windows(2) {
        assert!(
            pair[1].start >= pair[0].end + STILL_TICKS as usize,
            "{moves:?}"
        );
    }
    let last = watched.last().unwrap();
    let held = (last.hold, last.halt, last.moves);
    assert_eq!(
        held,
        (Some(GuardHold::NoTarget), Some(GuardHalt::Exhausted), MOVES)
    );
    assert!(last.travel < TRAVEL, "{last:?}");
}

/// A guard waits for its round in flight to end before it drives toward an
/// opponent the tank no longer sees, since the round may yet strike it. Here
/// the guard's target moves beyond the tank's horizon as the guard's first
/// round leaves the barrel, and the round flies on for longer than the guard
/// keeps a hidden target.
#[test]
fn a_guard_waits_for_its_round_before_it_drives() {
    let mut state = smooth();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    let other = place(&mut state, Vec2::Y, 20.0, FIRST);
    idle(&mut state, 60);
    assert!(state.guard_tank(guard));
    let mut watched = Vec::new();
    while watched
        .last()
        .is_none_or(|seen: &GuardObservation| seen.pending.is_none())
    {
        assert!(watched.len() < 600);
        watched.extend(watch(&mut state, guard, 1, |_| {}));
    }
    let fired = watched.len();
    carry(&mut state, other, 17.0);
    watched.extend(watch(&mut state, guard, 600, |_| {}));
    let moves = moves_in(&watched);
    // The round ended stale, since its target had moved.
    let began = watched[moves[0].start];
    let stale = Some(GuardLesson::Stale);
    let round = (began.pending, began.last, began.fired);
    assert_eq!(round, (None, stale, 1), "{began:?}");
    let ended = watched.iter().position(|seen| seen.last.is_some()).unwrap();
    assert!(ended > fired + RETAIN_TICKS as usize, "{fired} {ended}");
}

/// A guard drives its tank only on the planet of its post. Here, in the middle
/// of a move toward an opponent beyond the horizon, the guard takes its post
/// to stand on another planet than the tank, as it would once the tank stood
/// nearest another planet's surface. It ends the move at its next plan, counts
/// none of the way the tank went since its last plan, and makes no other
/// move.
#[test]
fn a_guard_drives_only_on_the_planet_of_its_post() {
    let mut state = smooth();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    place(&mut state, Vec2::Y, 37.0, FIRST);
    idle(&mut state, 60);
    assert!(state.guard_tank(guard));
    let mut watched = watch(&mut state, guard, 60, |_| {});
    let driving = *watched.last().unwrap();
    assert_eq!(
        (driving.drive, driving.moves),
        (Some(1.0), 1),
        "{driving:?}"
    );
    assert!(driving.travel > 0.5, "{driving:?}");
    guard_of(&mut state, guard).post.as_mut().unwrap().0 += 1;
    watched.extend(watch(&mut state, guard, 300, |_| {}));
    let ended = watched
        .iter()
        .rposition(|seen| seen.drive.is_some())
        .unwrap()
        + 1;
    let ended = watched[ended];
    assert_eq!(ended.halt, Some(GuardHalt::Lost), "{ended:?}");
    let last = watched.last().unwrap();
    let kept = (last.travel, last.from_post, last.moves);
    assert_eq!(kept, (driving.travel, driving.from_post, 1), "{last:?}");
}

/// A guard whose tank is carried back out of sight of its opponent as each of
/// its rounds ends, as blasts might push it, drives back toward the opponent
/// and fires again from where it stops. The pushes reset neither its post nor
/// how far it has driven, so it has driven as far as it may in all before it
/// has made all its moves, and then holds the tank where the last push left
/// it. The opponent is held where it stands, so the guard's rounds don't push
/// it, and the players' ships far off.
#[test]
fn a_guard_pushed_back_again_and_again_drives_no_farther_than_it_may() {
    let mut state = smooth();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    let other = place(&mut state, Vec2::Y, 37.0, FIRST);
    idle(&mut state, 60);
    assert!(state.guard_tank(guard));
    while guard_of(&mut state, guard).post.is_none() {
        idle(&mut state, 1);
    }
    let post = guard_of(&mut state, guard).post;
    let mut pinned = pin(&state, other);
    let mut pushed = None;
    let mut pushes = 0;
    let watched = watch(&mut state, guard, 6000, |state| {
        pinned(state);
        park(state, 0);
        park(state, 1);
        state.physics.tanks.actors.get_mut(&other).unwrap().health = TANK_HEALTH;
        let ended = state.tank_shots(guard).filter(|shot| shot.end.is_some());
        let ended = ended.map(|shot| shot.id).max();
        if ended.is_some() && ended != pushed {
            assert!(state.tank_guard(guard).unwrap().drive.is_none());
            carry(state, guard, -5.0);
            pushed = ended;
            pushes += 1;
        }
    });
    let moves = moves_in(&watched);
    for pair in moves.windows(2) {
        let (ended, began) = (watched[pair[0].end], watched[pair[1].start]);
        assert!(began.fired > ended.fired, "{ended:?} {began:?}");
    }
    let last = watched.last().unwrap();
    let made = (last.halt, last.moves as usize);
    assert_eq!(made, (Some(GuardHalt::Exhausted), moves.len()), "{moves:?}");
    assert!(
        moves.len() >= 4 && pushes >= moves.len() - 1,
        "{pushes} {moves:?}"
    );
    let travel = TRAVEL..=TRAVEL + 0.5;
    assert!(
        last.moves < MOVES && travel.contains(&last.travel),
        "{last:?}"
    );
    assert_eq!(guard_of(&mut state, guard).post, post);
}

/// A guard driving toward an opponent its tank doesn't see stops once it can
/// fight another opponent the tank sees, though the tank first saw that one
/// where the guard couldn't fight it. Here a ship hangs too close above the
/// tank as it drives toward a tank beyond the horizon, and then 14 ahead of
/// it and 4 above the ground, where the guard can fight it.
#[test]
fn a_guard_driving_for_an_unseen_opponent_stops_for_one_it_can_fight() {
    let mut state = smooth();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    place(&mut state, Vec2::Y, 37.0, FIRST);
    idle(&mut state, 60);
    assert!(state.guard_tank(guard));
    let mut watched = Vec::new();
    while watched
        .last()
        .is_none_or(|seen: &GuardObservation| seen.drive.is_none())
    {
        assert!(watched.len() < 600);
        watched.extend(watch(&mut state, guard, 1, |state| park(state, 0)));
    }
    let above = 2 * GUARD_PLAN_TICKS as usize;
    watched.extend(watch(&mut state, guard, above, |state| {
        let along = along_of(state, guard) + 1.0;
        hang_ship(state, along, 24.0);
    }));
    let ahead = along_of(&state, guard) + 14.0;
    let hung = watched.len();
    watched.extend(watch(&mut state, guard, 600, |state| {
        hang_ship(state, ahead, 4.0);
    }));
    let moves = moves_in(&watched);
    assert_eq!(moves.len(), 1, "{moves:?}");
    let ended = watched[moves[0].end];
    assert_eq!(ended.halt, Some(GuardHalt::Arrived), "{ended:?}");
    // The tank drives a unit on before the guard stops it.
    assert!(moves[0].end - hung <= 60, "{hung} {moves:?}");
    let last = watched.last().unwrap();
    let fought = (last.target, last.fired > 0);
    assert_eq!(fought, (Some(ShotBody::Ship(0)), true), "{last:?}");
}

/// A guard that could fight an opponent for only a moment as its tank drives
/// drives on, and stops only once it has been able to fight one while the
/// tank drove a unit. Here a ship hangs where the guard can fight it for a
/// plan as the tank drives toward a tank beyond the horizon, then leaves. The
/// guard drives on until the tank sees the tank, and strikes it.
#[test]
fn a_guard_drives_on_past_an_opponent_it_could_fight_for_a_moment() {
    let mut state = smooth();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    let other = place(&mut state, Vec2::Y, 37.0, FIRST);
    brake(&mut state, other);
    idle(&mut state, 60);
    assert!(state.guard_tank(guard));
    let mut watched = Vec::new();
    while watched
        .last()
        .is_none_or(|seen: &GuardObservation| seen.drive.is_none())
    {
        assert!(watched.len() < 600);
        watched.extend(watch(&mut state, guard, 1, |state| park(state, 0)));
    }
    let ahead = along_of(&state, guard) + 14.0;
    watched.extend(watch(
        &mut state,
        guard,
        GUARD_PLAN_TICKS as usize,
        |state| {
            hang_ship(state, ahead, 4.0);
        },
    ));
    watched.extend(watch(&mut state, guard, 600, |state| {
        state.physics.tanks.actors.get_mut(&other).unwrap().health = TANK_HEALTH;
        park(state, 0);
    }));
    let hit = Some(GuardLesson::Learned(Outcome::Hit));
    let struck = watched.iter().position(|seen| seen.last == hit);
    let struck = struck.unwrap_or_else(|| panic!("{watched:?}"));
    let moves = moves_in(&watched[..struck]);
    assert_eq!(moves.len(), 1, "{moves:?}");
    let ended = watched[moves[0].end];
    assert_eq!(ended.halt, Some(GuardHalt::Arrived), "{ended:?}");
    // The tank sees the other tank from about 10 along.
    assert!(ended.from_post > 3.0, "{ended:?}");
}

/// Lifts `tank` `by` units straight up from the planet's center.
fn lift(state: &mut SpacewarsState, tank: TankId, by: f32) {
    let up = (located(state, tank) - state.planets[0].position).normalized();
    let bodies = state.physics.tanks.actors[&tank].assembly.bodies();
    let world = &mut state.physics.world;
    for body in bodies {
        let motion = world.motion(body).unwrap();
        assert!(world.set_pose(body, motion.position + up * by, motion.angle, true));
    }
}

/// A guard given to a tank in the air takes its post where the tank first
/// settles on the ground, so that its leash runs along the ground.
#[test]
fn a_guard_takes_its_post_where_its_tank_first_settles() {
    let mut state = smooth();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    idle(&mut state, 60);
    lift(&mut state, guard, 1.0);
    assert!(state.guard_tank(guard));
    let mut ticks = 0;
    while guard_of(&mut state, guard).post.is_none() {
        assert!(ticks < 600);
        idle(&mut state, 1);
        ticks += 1;
    }
    idle(&mut state, 120);
    let (_, post) = guard_of(&mut state, guard).post.unwrap();
    let planet = state.physics.world.motion(state.physics.planet_body(0));
    let planet = planet.unwrap();
    let here = (located(&state, guard) - planet.position).rotate_radians(-planet.angle);
    assert!(post.distance_to(here) < 0.1, "{ticks} {post:?} {here:?}");
}

/// A guard ends a move once the opponent it drives for stands the other way,
/// and drives for it that way once the tank has settled. It ends that move
/// once the opponent stands beyond its pursuit range, and then holds the tank
/// where it stands, though the tank still tells the opponent.
#[test]
fn a_guard_ends_a_move_once_its_target_is_lost() {
    let mut state = smooth();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    let other = place(&mut state, Vec2::Y, 37.0, FIRST);
    idle(&mut state, 60);
    assert!(state.guard_tank(guard));
    let mut watched = watch(&mut state, guard, 60, |_| {});
    assert_eq!(watched.last().unwrap().drive, Some(1.0));
    carry(&mut state, other, -74.0);
    watched.extend(watch(&mut state, guard, 150, |_| {}));
    assert_eq!(watched.last().unwrap().drive, Some(-1.0));
    let by = along_of(&state, guard) - 60.0 - along_of(&state, other);
    carry(&mut state, other, by);
    watched.extend(watch(&mut state, guard, 300, |_| {}));
    let moves = moves_in(&watched);
    let halts: Vec<_> = moves.iter().map(|span| watched[span.end].halt).collect();
    assert_eq!(halts, [Some(GuardHalt::Lost); 2], "{moves:?}");
    let last = watched.last().unwrap();
    let held = (last.hold, last.drive, last.halt, last.moves);
    assert_eq!(
        held,
        (Some(GuardHold::NoTarget), None, Some(GuardHalt::Lost), 2)
    );
    let told = state.tank_opponents(guard, GUARD_RANGE);
    assert!(
        told.len() == 1 && told[0].distance > PURSUIT_RANGE,
        "{told:?}"
    );
}

/// Puts ship 0 `at`, in units right of and above the top of the proving
/// ground's planet, moving at `velocity`, nose right, and makes it whole.
fn fly(state: &mut SpacewarsState, at: Vec2, velocity: Vec2) {
    let planet = state.planets[0];
    let ship = &mut state.ships[0];
    ship.position = planet.position + Vec2::new(0.0, planet.radius) + at;
    ship.velocity = velocity;
    ship.direction = Vec2::X;
    ship.rotation_radians = crate::rotation_for_direction(Vec2::X);
    ship.omega = 0.0;
    ship.life = ship.life_max;
}

/// Holds ship 0's center of mass `at`, in units right of and above the top of
/// the proving ground's planet, while its player holds the turn key `turn`
/// down, and makes it whole.
fn spin(state: &mut SpacewarsState, at: Vec2, turn: f32) {
    let planet = state.planets[0];
    let body = state.physics.ship_body(0);
    let world = &state.physics.world;
    let motion = world.motion(body).unwrap();
    let center = world.center_of_mass(body).unwrap();
    // Where the center of mass stands in the ship's own frame.
    let offset = (center - motion.position).rotate_radians(-motion.angle);
    let pivot = crate::physics::ship_pivot(ShipForm::Ship);
    let ship = &mut state.ships[0];
    let at = planet.position + Vec2::new(0.0, planet.radius) + at;
    ship.position = at - pivot - offset.rotate_radians(ship.rotation_radians);
    ship.velocity = Vec2::ZERO;
    ship.turn = turn;
    ship.life = ship.life_max;
}

/// What one of a guard's rounds was fired at, and whether it harmed the body a
/// test watches.
type Round = (Option<ShotBody>, bool);

/// Steps `state` `ticks` times, doing `before` ahead of each step, which it
/// tells how many came before. Tells of each of the guard's rounds, in the
/// order they were fired, with whether each harmed `target`, and what the guard
/// was doing after each step.
fn engage(
    state: &mut SpacewarsState,
    guard: TankId,
    target: ShotBody,
    ticks: usize,
    mut before: impl FnMut(&mut SpacewarsState, usize),
) -> (Vec<Round>, Vec<GuardObservation>) {
    let mut rounds = std::collections::BTreeMap::new();
    let watched = (0..ticks)
        .map(|tick| {
            before(state, tick);
            idle(state, 1);
            for shot in state.tank_shots(guard) {
                let harmed = shot.end.as_ref().is_some_and(|end| {
                    let harm = |harm: &ShotHarm| harm.body == target && harm.health > 0.0;
                    end.harm.iter().any(harm)
                });
                let round = rounds.entry(shot.id).or_insert((shot.target, false));
                round.1 |= harmed;
            }
            state.tank_guard(guard).unwrap()
        })
        .collect();
    (rounds.into_values().collect(), watched)
}

/// A guard aims ahead of a ship that flies off, whether it crosses or climbs,
/// and strikes it while its rounds reach it. Once the ship is gone it holds its
/// fire: it carries nothing from one round to the next that would keep it
/// firing after the ship.
#[test]
fn a_guard_strikes_a_ship_as_it_flies_off_and_stops_once_it_is_gone() {
    for (start, velocity, ticks, hits) in [
        (Vec2::new(15.0, 20.0), Vec2::new(2.0, 0.0), 4200, 6),
        (Vec2::new(30.0, 5.0), Vec2::new(0.0, 3.0), 3000, 3),
    ] {
        let mut state = planet();
        let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
        idle(&mut state, 60);
        hold_post(&mut state, guard);
        let passing = |state: &mut SpacewarsState, tick: usize| {
            fly(state, start + velocity * (tick as f32 / 60.0), velocity);
            park(state, 1);
        };
        let (rounds, seen) = engage(&mut state, guard, ShotBody::Ship(0), ticks, passing);
        let struck = rounds.iter().filter(|&&(_, hit)| hit).count();
        assert!(struck >= hits, "{velocity:?}: {rounds:?}");
        assert!(seen.iter().all(|seen| seen.lead <= LEAD_LIMIT));
        let led = |seen: &&GuardObservation| seen.hold.is_none() && seen.lead > 5.0;
        assert!(seen.iter().filter(led).count() >= hits, "{velocity:?}");
        let fired = seen.last().unwrap().fired;
        let quiet = (Some(GuardHold::NoTarget), None, 0.0, fired);
        for seen in &seen[ticks - 600..] {
            let doing = (seen.hold, seen.target, seen.lead, seen.fired);
            assert_eq!(doing, quiet, "{velocity:?}");
        }
    }
}

/// A guard holds its fire at a ship flying low past its tank while the ship
/// stands within [`friend_clearance`] of the tank, though it would aim ahead of
/// the ship clear of it: a round can meet the ship before the aim and burst
/// beside the tank. It strikes the ship with rounds that spare the tank. Here
/// the ship flies level 6 above the top of the proving ground at 4.5 a second,
/// either way. A guard that judged only its aim would harm its tank with a
/// round at 70° that burst on the ship about 5 from the tank.
#[test]
fn a_guard_holds_its_fire_at_a_ship_flying_low_beside_its_tank() {
    for way in [1.0, -1.0] {
        let mut state = planet();
        let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
        idle(&mut state, 60);
        hold_post(&mut state, guard);
        let (start, velocity) = (Vec2::new(-30.0 * way, 6.0), Vec2::new(4.5 * way, 0.0));
        let flying = |state: &mut SpacewarsState, tick: usize| {
            fly(state, start + velocity * (tick as f32 / 60.0), velocity);
            park(state, 1);
        };
        let ship = ShotBody::Ship(0);
        let (rounds, _) = engage(&mut state, guard, ship, 1400, flying);
        let at_ship = rounds.iter().all(|&(target, _)| target == Some(ship));
        assert!(rounds.len() >= 3 && at_ship, "{way}: {rounds:?}");
        assert!(
            rounds.iter().any(|&(_, struck)| struck),
            "{way}: {rounds:?}"
        );
        let health = state.tank_snapshot(guard).unwrap().health;
        assert_eq!(health, TANK_HEALTH, "{way}: {rounds:?}");
    }
}

/// A guard holds its fire at a tank while a ship beside its own tank stands in
/// its round's way, since the round would burst on the ship within a blast's
/// reach of the guard's tank, and strikes the tank once the ship is out of the
/// way. Here the ship hangs 13 left of and 7.25 above the top of the proving
/// ground, toward a tank 16 along, and drifts back over the guard's tank at a
/// unit a second, or flies in level 6 above the top from 30 right of it, over a
/// tank 23 along, at 2 a second. A guard that judged only its target and where
/// it aims harmed its tank with 5 rounds, and with 3, that burst on the ship.
#[test]
fn a_guard_holds_its_fire_where_its_round_would_meet_a_ship_beside_its_tank() {
    for (along, start, velocity) in [
        (-16.0, Vec2::new(-13.0, 7.25), Vec2::new(1.0, 0.0)),
        (23.0, Vec2::new(24.0, 6.0), Vec2::new(-2.0, 0.0)),
    ] {
        let mut state = smooth();
        let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
        let opponent = place(&mut state, Vec2::Y, along, FIRST);
        idle(&mut state, 60);
        hold_post(&mut state, guard);
        // A tank that rounds destroy leaves the game, and its health then reads
        // as none, which falls below any.
        let health = |state: &SpacewarsState| state.tank_snapshot(opponent).map(|tank| tank.health);
        let mut healths = Vec::new();
        let passing = |state: &mut SpacewarsState, tick: usize| {
            healths.push(health(state));
            fly(state, start + velocity * (tick as f32 / 60.0), velocity);
            park(state, 1);
        };
        let (rounds, seen) = engage(&mut state, guard, ShotBody::Tank(guard), 1200, passing);
        let tank = Some(ShotBody::Tank(opponent));
        let too_close = Some(GuardHold::TooClose);
        let held = seen
            .iter()
            .position(|seen| seen.target == tank && seen.hold == too_close);
        let held = held.unwrap_or_else(|| panic!("{along}: {rounds:?}"));
        let struck = health(&state) < healths[held];
        assert!(struck, "{along}: {rounds:?}");
        let health = state.tank_snapshot(guard).unwrap().health;
        assert_eq!(health, TANK_HEALTH, "{along}: {rounds:?}");
    }
}

/// A guard chooses only an opponent it can fight with a round that meets no
/// other opponent beside its tank. Here a ship hangs 9 left of and 8 above the
/// top of the proving ground, its center of mass 12.7 from the tank's, too
/// near to fight and in the way of rounds at a tank 16 along that way, and the
/// guard strikes a tank 23 along the other way instead. A guard that chose by
/// its target alone would choose the nearer tank and hold its fire at it.
#[test]
fn a_guard_strikes_a_tank_clear_of_a_ship_beside_its_tank() {
    let mut state = planet();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    let near = place(&mut state, Vec2::Y, -16.0, FIRST);
    let far = place(&mut state, Vec2::Y, 19.0, FIRST);
    idle(&mut state, 60);
    hold_post(&mut state, guard);
    let hanging = |state: &mut SpacewarsState, _| {
        fly(state, Vec2::new(-9.0, 8.0), Vec2::ZERO);
        park(state, 1);
    };
    let (rounds, _) = engage(&mut state, guard, ShotBody::Tank(far), 600, hanging);
    let at_far = rounds
        .iter()
        .all(|&(target, _)| target == Some(ShotBody::Tank(far)));
    assert!(rounds.len() >= 2 && at_far, "{rounds:?}");
    // The far tank may already have broken up.
    assert!(rounds.iter().any(|&(_, struck)| struck), "{rounds:?}");
    let health = |tank| state.tank_snapshot(tank).unwrap().health;
    assert_eq!(health(near), TANK_HEALTH, "{rounds:?}");
    assert_eq!(health(guard), TANK_HEALTH, "{rounds:?}");
}

/// A guard takes the hull of a ship beside its tank to fill all the hull
/// reaches from the ship's center of mass, since the ship may turn as a round
/// comes by. Here a ship hangs with its center of mass 2 left of and 10 above
/// the top of the proving ground while its player turns it, and the guard's
/// rounds at a tank 16 along that way would pass within the ship's reach. The
/// guard strikes a tank 23 along the other way instead, unharmed. A guard that
/// judged the ship's hull as it stands would fire at the nearer tank too, and
/// the turning hull would meet one of those rounds beside the guard's tank.
#[test]
fn a_guard_strikes_a_tank_clear_of_the_reach_of_a_turning_ship() {
    for turn in [1.0, -1.0] {
        let mut state = planet();
        let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
        let _near = place(&mut state, Vec2::Y, -16.0, FIRST);
        let far = place(&mut state, Vec2::Y, 19.0, FIRST);
        idle(&mut state, 60);
        hold_post(&mut state, guard);
        let turning = |state: &mut SpacewarsState, _| {
            spin(state, Vec2::new(-2.0, 10.0), turn);
            park(state, 1);
        };
        let (rounds, _) = engage(&mut state, guard, ShotBody::Tank(guard), 900, turning);
        let target = Some(ShotBody::Tank(far));
        let at_far = rounds.iter().all(|&(at, _)| at == target);
        assert!(at_far && !rounds.is_empty(), "{turn}: {rounds:?}");
        let health = |tank| state.tank_snapshot(tank).map_or(0.0, |tank| tank.health);
        assert!(health(far) < TANK_HEALTH, "{turn}: {rounds:?}");
        assert_eq!(health(guard), TANK_HEALTH, "{turn}: {rounds:?}");
    }
}

/// A guard judges which opponents stand in the way of the round it would fire
/// at the target it keeps, the bracket's, not of the one it would begin with
/// there. Here a ship hangs 4 left of and 9.25 above the top of the proving
/// ground, and the guard's first round at a tank 16 along that way reads as
/// one that met something, which raises the barrel. The guard's next round
/// there would come within the ship's reach beside its tank, though one from
/// where it began passes clear of it, and the guard strikes a tank 23 along
/// the other way instead, firing no other round at the nearer tank while that
/// one stands. A guard that judged the round it would begin with would keep
/// the nearer tank as its target and hold its fire at it for good.
#[test]
fn a_guard_turns_from_a_target_whose_raised_round_meets_a_ship_beside_its_tank() {
    let mut state = planet();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    let near = place(&mut state, Vec2::Y, -16.0, FIRST);
    let far = place(&mut state, Vec2::Y, 19.0, FIRST);
    idle(&mut state, 60);
    hold_post(&mut state, guard);
    let mut rewritten = None;
    // How many rounds the guard had fired while the far tank stood. Its
    // rounds can fail the far tank, and it then begins again at the nearer
    // one, where a round from where it begins passes clear of the ship.
    let mut standing = 0;
    let hanging = |state: &mut SpacewarsState, _| {
        if state.tank_snapshot(far).is_some() {
            standing = state.tank_guard(guard).unwrap().fired;
        }
        if rewritten.is_none() {
            let at_near = |target| target == Some(ShotBody::Tank(near));
            meet_something(state, guard, at_near, &mut rewritten);
        }
        fly(state, Vec2::new(-4.0, 9.25), Vec2::ZERO);
        park(state, 1);
    };
    let (rounds, seen) = engage(&mut state, guard, ShotBody::Tank(guard), 900, hanging);
    let blocked = Some(GuardLesson::Learned(Outcome::Blocked));
    assert!(seen.iter().any(|seen| seen.last == blocked), "{rounds:?}");
    let at_near = Some(ShotBody::Tank(near));
    let fired = rounds.iter().take(standing as usize);
    let at_near = fired.filter(|&&(at, _)| at == at_near).count();
    assert_eq!(at_near, 1, "{standing} {rounds:?}");
    let health = |tank| state.tank_snapshot(tank).map_or(0.0, |tank| tank.health);
    assert!(health(far) < TANK_HEALTH, "{rounds:?}");
    assert_eq!(health(guard), TANK_HEALTH, "{rounds:?}");
}

/// A guard drives away from a ship flying low past its tank by where the ship
/// stands, not by where it aims ahead of it, since a move goes on only while
/// its target stands on the side of the tank it stood on as the move began.
/// Here the ship flies as in the test above, over ground rebuilt smooth, and
/// the guard is free to drive. A guard that took a move's way from its aim
/// would set out toward the ship while it aimed beyond the tank, and the move
/// would end lost at the next plan, one of the guard's moves spent.
#[test]
fn a_guard_drives_away_from_where_a_low_ship_stands() {
    for way in [1.0, -1.0] {
        let mut state = smooth();
        let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
        idle(&mut state, 60);
        assert!(state.guard_tank(guard));
        let (start, velocity) = (Vec2::new(-30.0 * way, 6.0), Vec2::new(4.5 * way, 0.0));
        let flying = |state: &mut SpacewarsState, tick: usize| {
            fly(state, start + velocity * (tick as f32 / 60.0), velocity);
            park(state, 1);
        };
        let (_, seen) = engage(&mut state, guard, ShotBody::Ship(0), 1200, flying);
        let begun: Vec<usize> = (1..seen.len())
            .filter(|&tick| seen[tick].moves > seen[tick - 1].moves)
            .collect();
        assert!(!begun.is_empty(), "{way}");
        // Each move goes on past the next plan after it begins.
        let plan = GUARD_PLAN_TICKS as usize + 2;
        for &tick in &begun {
            let next = &seen[tick..(tick + plan).min(seen.len())];
            let lost = next.iter().any(|seen| seen.halt == Some(GuardHalt::Lost));
            assert!(!lost, "{way}: the move begun at {tick} was lost");
        }
        let health = state.tank_snapshot(guard).unwrap().health;
        assert_eq!(health, TANK_HEALTH, "{way}");
    }
}

/// A guard drives away from an opponent in its round's way, rather than from
/// its target, so it drives even for a target beyond its pursuit range. Here
/// the guard, free to drive over ground rebuilt smooth, fights a ship hanging
/// 20 above the ground 45 along, and then a second ship comes to hang 3 right
/// of and 7 above the top of the planet, beside its tank and in the way of its
/// rounds. The guard drives away from the second ship, and fights again from
/// where it stops, unharmed. A guard that drove away from its target would not
/// set out for one beyond its pursuit range, and would hold its fire.
#[test]
fn a_guard_drives_away_from_an_opponent_in_its_rounds_way() {
    let mut state = smooth();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    idle(&mut state, 60);
    assert!(state.guard_tank(guard));
    let scene = |state: &mut SpacewarsState, tick: usize| {
        if tick >= 400 {
            fly(state, Vec2::new(3.0, 7.0), Vec2::ZERO);
        } else {
            park(state, 0);
        }
        hang(state, 1, 45.0, 20.0);
    };
    let (rounds, seen) = engage(&mut state, guard, ShotBody::Tank(guard), 1600, scene);
    let away = seen.iter().position(|seen| {
        seen.target == Some(ShotBody::Ship(0)) && seen.hold == Some(GuardHold::Driving)
    });
    let away = away.unwrap_or_else(|| panic!("{rounds:?}"));
    assert!(away >= 400, "{away}");
    assert!(rounds.len() > seen[away].fired as usize, "{rounds:?}");
    let health = state.tank_snapshot(guard).unwrap().health;
    assert_eq!(health, TANK_HEALTH, "{rounds:?}");
}

/// A guard fights a ship that brakes to hang clear of its tank, though it held
/// its fire as too close while the ship came in, since it judges afresh at
/// each plan whether the ship, or where it aims ahead of the ship, stands too
/// near the tank. Here the ship flies in at 3.5 a second, 7.25 above the top of
/// the proving ground, and brakes at 2.5 a second² to hang 12 along, clear of
/// the tank, within a unit of where the guard last aimed ahead of it too near
/// the tank. A guard that spent the ship for that aim would hold its fire at
/// it for good.
#[test]
fn a_guard_fights_a_ship_that_comes_to_hang_clear_of_its_tank() {
    let mut state = planet();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    idle(&mut state, 60);
    hold_post(&mut state, guard);
    let ship = ShotBody::Ship(0);
    // It flies 25.55 from 40 along, then brakes over 2.45, hanging from tick
    // 522.
    let cruise = 25.55 / 3.5;
    let mut spends = false;
    let braking = |state: &mut SpacewarsState, tick: usize| {
        let t = tick as f32 / 60.0;
        let braked = (t - cruise).clamp(0.0, 1.4);
        let along = -40.0 + 3.5 * t.min(cruise) + 3.5 * braked - 1.25 * braked * braked;
        fly(
            state,
            Vec2::new(along, 7.25),
            Vec2::new(3.5 - 2.5 * braked, 0.0),
        );
        park(state, 1);
        spends |= guard_of(state, guard)
            .spent
            .iter()
            .any(|spent| spent.body == ship);
    };
    let (rounds, seen) = engage(&mut state, guard, ship, 1122, braking);
    assert!(!spends, "{rounds:?}");
    let too_close = seen[..522]
        .iter()
        .any(|seen| seen.hold == Some(GuardHold::TooClose));
    assert!(too_close, "{rounds:?}");
    let hanging = seen[1121].fired - seen[522].fired;
    assert!(hanging >= 3, "{hanging}: {rounds:?}");
    assert!(rounds.iter().any(|&(_, struck)| struck), "{rounds:?}");
    let health = state.tank_snapshot(guard).unwrap().health;
    assert_eq!(health, TANK_HEALTH, "{rounds:?}");
}

/// A guard raises its barrel for a ship that will come too close while its
/// round flies, and fires ahead of it from higher than it fires at the ship
/// where it hangs still.
#[test]
fn a_guard_raises_its_barrel_to_lead_a_ship_coming_close() {
    let mut fired = Vec::new();
    for speed in [0.0, 3.0] {
        let mut state = planet();
        let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
        idle(&mut state, 60);
        hold_post(&mut state, guard);
        // Held where it hangs, coming in toward the top of the planet.
        let coming = |state: &mut SpacewarsState, _| {
            hang_ship(state, 12.0, 12.0);
            let planet = state.planets[0];
            let up = (state.ships[0].position - planet.position).normalized();
            state.ships[0].velocity = Vec2::new(-up.y, up.x) * speed;
        };
        let (rounds, seen) = engage(&mut state, guard, ShotBody::Ship(0), 300, coming);
        assert!(!rounds.is_empty(), "{speed}");
        let firing = seen.iter().filter(|seen| seen.hold.is_none());
        let aims: Vec<(f32, bool)> = firing
            .map(|seen| (seen.elevation.to_degrees().round(), seen.lead > 2.0))
            .collect();
        assert!(
            aims.iter().all(|&(_, led)| led == (speed > 0.0)),
            "{speed}: {aims:?}"
        );
        fired.push(aims[0].0);
        // With the ship gone, the guard tells no lead.
        park(&mut state, 0);
        idle(&mut state, GUARD_PLAN_TICKS as usize);
        let seen = state.tank_guard(guard).unwrap();
        let gone = (Some(GuardHold::NoTarget), 0.0);
        assert_eq!((seen.hold, seen.lead), gone, "{speed}");
    }
    assert!(fired[1] > fired[0], "{fired:?}");
}

/// A guard keeps a geometry while where it aims ahead of a ship stays within a
/// unit, and the power it brackets with it, as for a target that stands still,
/// with the barrel at 50° and with it raised.
#[test]
fn a_guard_keeps_its_aim_ahead_of_a_ship_while_it_holds() {
    // How far along and high the ship hangs, and how fast it flies clockwise
    // and toward the top of the planet.
    for (along, height, clockwise, toward_top) in [(8.0, 5.25, 3.0, 0.0), (12.0, 12.0, 0.0, 3.0)] {
        let mut state = planet();
        let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
        idle(&mut state, 60);
        hold_post(&mut state, guard);
        // Held where it hangs, so the aim ahead of it holds.
        let flying = |state: &mut SpacewarsState| {
            hang_ship(state, along, height);
            let planet = state.planets[0];
            let up = (state.ships[0].position - planet.position).normalized();
            let right = Vec2::new(up.y, -up.x);
            state.ships[0].velocity = right * (clockwise - toward_top);
        };
        for _ in 0..120 {
            flying(&mut state);
            idle(&mut state, 1);
        }
        let raised = state.tank_guard(guard).unwrap().elevation > START_ELEVATION;
        assert_eq!(raised, toward_top > 0.0, "{along}");
        // A power the reckoning didn't give, which the guard holds while it
        // keeps the geometry.
        guard_of(&mut state, guard).bracket.power += 3.0;
        let power = state.tank_guard(guard).unwrap().power;
        for _ in 0..60 {
            flying(&mut state);
            idle(&mut state, 1);
            let seen = state.tank_guard(guard).unwrap();
            assert!(seen.lead > 2.0, "{seen:?}");
            assert_eq!(seen.power, power, "{along}");
        }
    }
}

/// A guard whose barrel no longer reaches a ship begins again, ahead of the
/// ship where it can. Here a ship that hung still sets off toward the top of
/// the planet while the barrel stands at 50°, below any that reaches it.
#[test]
fn a_guard_begins_again_ahead_of_a_ship_its_barrel_no_longer_reaches() {
    let mut state = planet();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    idle(&mut state, 60);
    hold_post(&mut state, guard);
    let hang = |state: &mut SpacewarsState, speed: f32| {
        hang_ship(state, 12.0, 12.0);
        let planet = state.planets[0];
        let up = (state.ships[0].position - planet.position).normalized();
        state.ships[0].velocity = Vec2::new(-up.y, up.x) * speed;
    };
    for _ in 0..120 {
        hang(&mut state, 0.0);
        idle(&mut state, 1);
    }
    while !plans_next(&mut state, guard) {
        hang(&mut state, 0.0);
        idle(&mut state, 1);
    }
    // The guard stands as if it had begun the geometry with the barrel at 50°,
    // with no round in flight.
    let own = guard_of(&mut state, guard);
    own.bracket.elevation = START_ELEVATION;
    own.began_at = START_ELEVATION;
    own.pending = None;
    hang(&mut state, 3.0);
    idle(&mut state, 1);
    let seen = state.tank_guard(guard).unwrap();
    assert!(seen.elevation > START_ELEVATION + RAISE, "{seen:?}");
    assert!(seen.lead > 2.0, "{seen:?}");
}

/// A guard holds its fire at a ship beside a friend of its tank, or where it
/// would aim ahead of the ship, though the friend stands clear of the other. It
/// fights another opponent instead, and fires at the ship where no friend
/// stands near.
#[test]
fn a_guard_holds_its_fire_at_a_ship_a_friend_stands_near() {
    // Where the friend stands along the ground, if one does, whether it stands
    // near where the guard aims rather than near the ship, how far along and
    // high the ship hangs and how fast it flies clockwise, and whether another
    // opponent stands behind the guard.
    for (friend, ahead, (along, height, speed), other) in [
        (Some(24.0), true, (8.0, 5.25, 6.0), false),
        (Some(24.0), true, (8.0, 5.25, 6.0), true),
        (Some(-6.0), false, (1.0, 4.55, 4.0), false),
        (None, false, (8.0, 5.25, 6.0), false),
    ] {
        let mut state = smooth();
        let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
        let friend =
            friend.map(|at| place(&mut state, Vec2::Y, at, Allegiance::INITIAL_GOVERNMENT));
        let other = other.then(|| place(&mut state, Vec2::Y, -16.0, FIRST));
        idle(&mut state, 60);
        hold_post(&mut state, guard);
        // Held where it hangs, flying clockwise.
        let flying = |state: &mut SpacewarsState, _| {
            hang_ship(state, along, height);
            let planet = state.planets[0];
            let up = (state.ships[0].position - planet.position).normalized();
            state.ships[0].velocity = Vec2::new(up.y, -up.x) * speed;
        };
        // With no other opponent, the guard's first plan lays its aim for the
        // ship, which shows where the friend stands.
        if other.is_none() {
            let (_, seen) = engage(&mut state, guard, ShotBody::Ship(0), 6, flying);
            assert_eq!(seen.last().unwrap().target, Some(ShotBody::Ship(0)));
            let planet = state.planets[0];
            let ship = state.shot_target_motion(ShotBody::Ship(0)).unwrap();
            let aim = guard_of(&mut state, guard).geometry.unwrap().target;
            let aim = planet.position + aim;
            assert!(aim.distance_to(ship.position) > 5.0, "{ahead}");
            let clearance = friend_clearance(ShotBody::Ship(0));
            let near = |point| state.tank_friend_near(guard, point, clearance);
            if let Some(friend) = friend {
                let (beside, clear) = if ahead {
                    (aim, ship.position)
                } else {
                    (ship.position, aim)
                };
                assert_eq!(near(beside), Some(ShotBody::Tank(friend)), "{ahead}");
                assert_eq!(near(clear), None, "{ahead}");
            }
        }
        let watched = other.map_or(ShotBody::Ship(0), ShotBody::Tank);
        let (rounds, seen) = engage(&mut state, guard, watched, 600, flying);
        let last = seen.last().unwrap();
        let fought = |at| rounds.iter().all(|&(target, _)| target == Some(at));
        match (friend, other) {
            (Some(_), None) => {
                let held = (Some(ShotBody::Ship(0)), Some(GuardHold::FriendNear));
                assert_eq!((last.target, last.hold), held, "{ahead}");
                assert!(rounds.is_empty(), "{ahead}: {rounds:?}");
            }
            (Some(_), Some(other)) => {
                assert!(fought(ShotBody::Tank(other)), "{rounds:?}");
                assert!(rounds.iter().any(|&(_, hit)| hit), "{rounds:?}");
            }
            (None, _) => {
                assert!(!rounds.is_empty());
                assert!(fought(ShotBody::Ship(0)));
                let led = |seen: &GuardObservation| seen.hold.is_none() && seen.lead > 5.0;
                assert!(seen.iter().any(led));
            }
        }
    }
}

/// A guard holds its fire for a friend near the aim it keeps ahead of a ship,
/// though it chose the ship by an aim that stands clear of the friend.
#[test]
fn a_guard_holds_its_fire_for_a_friend_beside_the_aim_it_keeps() {
    let mut state = smooth();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    let friend = place(&mut state, Vec2::Y, 29.0, Allegiance::INITIAL_GOVERNMENT);
    idle(&mut state, 60);
    hold_post(&mut state, guard);
    // Held where it hangs, flying down and away from the guard toward the
    // friend.
    let diving = |state: &mut SpacewarsState| {
        hang_ship(state, 8.0, 9.25);
        let planet = state.planets[0];
        let up = (state.ships[0].position - planet.position).normalized();
        state.ships[0].velocity = Vec2::new(up.y, -up.x) * 3.0 - up * 3.0;
    };
    for _ in 0..120 {
        diving(&mut state);
        idle(&mut state, 1);
    }
    while !plans_next(&mut state, guard) {
        diving(&mut state);
        idle(&mut state, 1);
    }
    diving(&mut state);
    // The aim at 70°, which the guard would keep, on a planet that stands
    // still, for the ship where the next step's plan meets it.
    let planet = state.planets[0];
    let velocity = state.ships[0].velocity;
    let ship = state.shot_target_motion(ShotBody::Ship(0)).unwrap();
    let ship = ship.position - velocity / 60.0;
    let mut fall = guard_of(&mut state, guard).aimed.expect("a round fired");
    fall.geometry.target = ship - planet.position;
    let raised = START_ELEVATION + 2.0 * RAISE;
    let (kept, power) = fall.lead(raised, velocity).unwrap();
    let fresh = fall.begin(velocity).1;
    let clearance = friend_clearance(ShotBody::Ship(0));
    let near = |target: Vec2| state.tank_friend_near(guard, planet.position + target, clearance);
    assert_eq!(near(kept.geometry.target), Some(ShotBody::Tank(friend)));
    assert_eq!(near(fresh.geometry.target), None);
    assert_eq!(near(ship - planet.position), None);
    // The guard stands as if it had begun at 70°, with no round in flight.
    let own = guard_of(&mut state, guard);
    own.bracket.elevation = raised;
    own.bracket.power = power;
    own.began_at = raised;
    own.geometry = Some(kept.geometry);
    own.pending = None;
    idle(&mut state, 1);
    let seen = state.tank_guard(guard).unwrap();
    assert_eq!(seen.elevation, raised, "{seen:?}");
    assert_eq!(seen.hold, Some(GuardHold::FriendNear), "{seen:?}");
}

/// A guard holds its fire for a friend near the aim it would choose a ship by,
/// though the aim it keeps ahead of the ship stands clear of the friend.
#[test]
fn a_guard_holds_its_fire_for_a_friend_beside_the_aim_it_chooses_by() {
    let mut state = smooth();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    idle(&mut state, 60);
    hold_post(&mut state, guard);
    // Held where it hangs, diving past the guard.
    let diving = |state: &mut SpacewarsState| {
        hang_ship(state, 14.0, 9.55);
        let planet = state.planets[0];
        let up = (state.ships[0].position - planet.position).normalized();
        state.ships[0].velocity = Vec2::new(up.y, -up.x) * 5.0 - up * 2.0;
    };
    for _ in 0..120 {
        diving(&mut state);
        idle(&mut state, 1);
    }
    // A friend comes to stand on the side the ship dives toward.
    let friend = place(&mut state, Vec2::Y, 24.0, Allegiance::INITIAL_GOVERNMENT);
    for _ in 0..60 {
        diving(&mut state);
        idle(&mut state, 1);
    }
    while !plans_next(&mut state, guard) {
        diving(&mut state);
        idle(&mut state, 1);
    }
    diving(&mut state);
    // The aim at 60°, which the guard would keep, on a planet that stands
    // still, for the ship where the next step's plan meets it.
    let planet = state.planets[0];
    let velocity = state.ships[0].velocity;
    let ship = state.shot_target_motion(ShotBody::Ship(0)).unwrap();
    let ship = ship.position - velocity / 60.0;
    let mut fall = guard_of(&mut state, guard).aimed.expect("a round fired");
    fall.geometry.target = ship - planet.position;
    let raised = START_ELEVATION + RAISE;
    let (kept, power) = fall.lead(raised, velocity).unwrap();
    let fresh = fall.begin(velocity).1;
    let clearance = friend_clearance(ShotBody::Ship(0));
    let near = |target: Vec2| state.tank_friend_near(guard, planet.position + target, clearance);
    assert_eq!(near(fresh.geometry.target), Some(ShotBody::Tank(friend)));
    assert_eq!(near(kept.geometry.target), None);
    assert_eq!(near(ship - planet.position), None);
    // The guard stands as if it had begun at 60°, with no round in flight.
    let own = guard_of(&mut state, guard);
    own.bracket.elevation = raised;
    own.bracket.power = power;
    own.began_at = raised;
    own.geometry = Some(kept.geometry);
    own.pending = None;
    idle(&mut state, 1);
    let seen = state.tank_guard(guard).unwrap();
    assert_eq!(seen.elevation, raised, "{seen:?}");
    assert_eq!(seen.hold, Some(GuardHold::FriendNear), "{seen:?}");
}

/// A guard leads a ship by how it moves against the ground of the planet its
/// tank stands on, in the planet's turning frame, on a planet turned well
/// round: one that the ground carries along with it not at all, and one that
/// flies over the ground the way it flies.
#[test]
fn a_guard_leads_a_ship_by_how_it_moves_over_its_turning_ground() {
    for over in [Vec2::ZERO, Vec2::new(0.0, 3.0), Vec2::new(-3.0, 0.0)] {
        let mut state = planet();
        state.planets[0].wrapper_omega = 0.035;
        let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
        idle(&mut state, 60);
        hold_post(&mut state, guard);
        idle(&mut state, 2700);
        let ground = |state: &SpacewarsState| {
            let body = state.physics.planet_body(0);
            state.physics.world.motion(body).unwrap()
        };
        let planet = ground(&state);
        assert!(planet.angle > 1.5, "{}", planet.angle);
        // The ship's center of mass starts 16 along the ground from the tank
        // and 12 above it, as the planet's turning frame has it.
        let tank = (located(&state, guard) - planet.position).rotate_radians(-planet.angle);
        let start = tank.normalized().rotate_radians(-16.0 / 60.0) * 72.0;
        idle(&mut state, 1);
        let com = state
            .shot_target_motion(ShotBody::Ship(0))
            .unwrap()
            .position;
        let offset = com - state.ships[0].position;
        let flying = |state: &mut SpacewarsState, tick: usize| {
            let planet = ground(state);
            let local = start + over * (tick as f32 / 60.0);
            let com = planet.position + local.rotate_radians(planet.angle);
            let from = com - planet.position;
            let carried =
                planet.linear_velocity + Vec2::new(-from.y, from.x) * planet.angular_velocity;
            let ship = &mut state.ships[0];
            ship.position = com - offset;
            ship.velocity = carried + over.rotate_radians(planet.angle);
            ship.life = ship.life_max;
        };
        let (_, seen) = engage(&mut state, guard, ShotBody::Ship(0), 120, flying);
        let planet = ground(&state);
        let com = state
            .shot_target_motion(ShotBody::Ship(0))
            .unwrap()
            .position;
        let com = (com - planet.position).rotate_radians(-planet.angle);
        let aim = guard_of(&mut state, guard).geometry.unwrap().target;
        let led: Vec<f32> = seen
            .iter()
            .filter(|s| s.target.is_some())
            .map(|s| s.lead)
            .collect();
        if over == Vec2::ZERO {
            assert!(led.iter().all(|&lead| lead < 0.5), "{led:?}");
        } else {
            assert!(led.iter().all(|&lead| lead > 2.0), "{over:?}: {led:?}");
            let way = (aim - com).normalized().dot(over.normalized());
            assert!(way > 0.95, "{over:?}: {way}");
        }
    }
}

/// A guard leads only what flies: it fights a tank that drives where it stands.
#[test]
fn a_guard_fights_a_driving_tank_where_it_stands() {
    let mut state = smooth();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    let other = place(&mut state, Vec2::Y, 20.0, FIRST);
    idle(&mut state, 60);
    hold_post(&mut state, guard);
    let mut fastest = 0.0f32;
    let driving = |state: &mut SpacewarsState, tick: usize| {
        let Some(motion) = state.shot_target_motion(ShotBody::Tank(other)) else {
            // The guard can destroy the moving target before the run ends.
            assert!(state.tank_snapshot(other).is_none());
            return;
        };
        let drive = if (tick / 100) % 2 == 0 { -1.0 } else { 1.0 };
        let command = TankCommand {
            drive,
            ..TankCommand::default()
        };
        assert!(state.command_tank(other, command));
        fastest = fastest.max(motion.velocity.length());
    };
    let (rounds, seen) = engage(&mut state, guard, ShotBody::Tank(other), 600, driving);
    assert!(rounds.iter().any(|&(_, struck)| struck), "{rounds:?}");
    assert!(fastest > 2.0, "{fastest}");
    let at = Some(ShotBody::Tank(other));
    assert!(seen.iter().filter(|seen| seen.target == at).count() > 300);
    assert!(seen.iter().all(|seen| seen.lead == 0.0));
}

/// Which of `guards` planned in each of the next `steps` steps. Each step's
/// work counts as many plans.
fn planners(state: &mut SpacewarsState, guards: &[TankId], steps: u64) -> Vec<Vec<TankId>> {
    (0..steps)
        .map(|_| {
            let plans = |state: &SpacewarsState, id| state.tank_guard(id).unwrap().plans;
            let before: Vec<u32> = guards.iter().map(|&id| plans(state, id)).collect();
            idle(state, 1);
            let planned: Vec<TankId> = guards
                .iter()
                .zip(before)
                .filter(|&(&id, before)| plans(state, id) > before)
                .map(|(&id, _)| id)
                .collect();
            assert_eq!(state.tank_work().guard_plans, planned.len());
            planned
        })
        .collect()
}

/// Each guard plans on the turn that the fewest other guards plan on, its
/// tank id's if that is one, so guards spread over the steps however their
/// tanks are numbered, and no step plans more than [`GUARD_PLANS_PER_STEP`]
/// of them.
#[test]
fn guards_spread_their_plans_over_the_steps() {
    let mut state = smooth();
    let tanks: Vec<TankId> = (0..MAX_TANKS)
        .map(|n| {
            place(
                &mut state,
                Vec2::Y,
                n as f32 * 23.0,
                Allegiance::INITIAL_GOVERNMENT,
            )
        })
        .collect();
    idle(&mut state, 60);
    // By their ids alone, the first, seventh and thirteenth tanks' guards
    // would all plan on the same steps.
    let colliding = [tanks[0], tanks[6], tanks[12]];
    for id in colliding {
        assert_eq!(id.0 % GUARD_PLAN_TICKS, tanks[0].0 % GUARD_PLAN_TICKS);
        assert!(state.guard_tank(id));
    }
    // A guard that begins again keeps its turn, since its own turn is free
    // but for itself.
    assert!(state.guard_tank(colliding[0]));
    let start = state.tick;
    let planned = planners(&mut state, &colliding, 2 * GUARD_PLAN_TICKS);
    let own = colliding[0].0 % GUARD_PLAN_TICKS;
    for (tick, planned) in (start..).zip(planned) {
        let turn = tick % GUARD_PLAN_TICKS;
        let expected: Vec<TankId> = (0..)
            .zip(colliding)
            .filter(|&(n, _)| turn == (own + n) % GUARD_PLAN_TICKS)
            .map(|(_, id)| id)
            .collect();
        assert_eq!(planned, expected, "tick {tick}");
    }

    // Every tank guarded, no step plans more than three guards, and each
    // plans once every six steps.
    for &id in &tanks {
        assert!(state.guard_tank(id));
    }
    let check = |state: &mut SpacewarsState, guards: &[TankId]| {
        let planned = planners(state, guards, GUARD_PLAN_TICKS);
        let most = planned.iter().map(Vec::len).max().unwrap();
        let even = guards.len().div_ceil(GUARD_PLAN_TICKS as usize);
        assert_eq!(most, even, "{planned:?}");
        let mut all: Vec<TankId> = planned.concat();
        all.sort_unstable();
        assert_eq!(all, guards);
    };
    assert_eq!(GUARD_PLANS_PER_STEP, 3);
    check(&mut state, &tanks);
    // Guards that begin again as others are gone spread out as before.
    for &id in &tanks[..8] {
        assert!(state.remove_tank(id));
    }
    idle(&mut state, 1);
    let rest = &tanks[8..];
    for &id in rest {
        assert!(state.guard_tank(id));
    }
    check(&mut state, rest);
}

/// A guard holds its fire at a high target when a round that misses would come
/// down within [`GROUND_CLEARANCE`] of a friend along the surface, even though
/// the target and aim point stand well above the friend (#825).
#[test]
fn a_guard_holds_its_fire_where_a_missed_round_would_come_down_beside_a_friend() {
    let mut base = smooth();
    let guard = place(&mut base, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    idle(&mut base, 60);
    hold_post(&mut base, guard);
    let hang = |state: &mut SpacewarsState, _| {
        hang_ship(state, 18.0, 22.0);
    };
    let (rounds, seen) = engage(&mut base, guard, ShotBody::Ship(0), 60, hang);
    assert!(
        !rounds.is_empty(),
        "expected guard to fire when no friend stands at the landing zone"
    );
    let shot = seen
        .iter()
        .find(|obs| obs.hold.is_none() && obs.target == Some(ShotBody::Ship(0)))
        .expect("guard fired at hanging ship");
    let planet = base.planets[0];
    let here = located(&base, guard) - planet.position;
    let fall = guard_of(&mut base, guard).aimed.expect("a round fired");
    let landing = fall
        .lands(shot.elevation, shot.power, here.length())
        .expect("missed round descends to tank height");
    let landing_arc = (landing.y.atan2(landing.x) - std::f32::consts::FRAC_PI_2) * -planet.radius;

    // Place a friendly tank right where the missed round comes down: well clear
    // of the elevated ship itself, yet within GROUND_CLEARANCE of the landing.
    let mut shielded = smooth();
    let guard = place(&mut shielded, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    let friend = place(
        &mut shielded,
        Vec2::Y,
        landing_arc,
        Allegiance::INITIAL_GOVERNMENT,
    );
    idle(&mut shielded, 60);
    hold_post(&mut shielded, guard);
    hang(&mut shielded, 0);
    let ship_pos = shielded
        .shot_target_motion(ShotBody::Ship(0))
        .unwrap()
        .position;
    assert_eq!(
        shielded.tank_friend_near(guard, ship_pos, friend_clearance(ShotBody::Ship(0))),
        None,
        "friend must sit clear of the elevated ship so only the landing check triggers"
    );
    assert_eq!(
        shielded.tank_friend_near(guard, planet.position + landing, GROUND_CLEARANCE),
        Some(ShotBody::Tank(friend))
    );
    let (rounds, seen) = engage(&mut shielded, guard, ShotBody::Ship(0), 120, hang);
    assert!(
        rounds.is_empty(),
        "guard fired over friend at landing zone: {rounds:?}"
    );
    assert_eq!(seen.last().unwrap().hold, Some(GuardHold::FriendNear));
}

/// A guard holds its fire (`OutOfReach`) rather than lobbing an unled round at
/// a fast-moving ship that will move past its hull reach before an unled round
/// could arrive (#825).
#[test]
fn a_guard_holds_its_fire_at_a_fast_ship_it_cannot_lead() {
    let mut state = smooth();
    let guard = place(&mut state, Vec2::Y, 0.0, Allegiance::INITIAL_GOVERNMENT);
    idle(&mut state, 60);
    hold_post(&mut state, guard);
    let fast_pass = |state: &mut SpacewarsState, _| {
        hang_ship(state, 20.0, 35.0);
        let planet = state.planets[0];
        let up = (state.ships[0].position - planet.position).normalized();
        // Fast enough (~12 m/s at height 35) that no elevation can lead within LEAD_LIMIT.
        state.ships[0].velocity = Vec2::new(up.y, -up.x) * 12.0;
    };
    let (rounds, seen) = engage(&mut state, guard, ShotBody::Ship(0), 180, fast_pass);
    assert!(
        rounds.is_empty(),
        "guard fired unled rounds at unleadable fast ship: {rounds:?}"
    );
    assert_eq!(seen.last().unwrap().target, Some(ShotBody::Ship(0)));
    assert_eq!(seen.last().unwrap().hold, Some(GuardHold::OutOfReach));
}
