//! Attacks on the tanks that hold a planet.
use super::super::keep_out::GROUND_BAND;
use super::*;
use crate::mission_policy::MissionPolicy;
use engine_common::Scenario;
use scenario_spacewars::surface_sortie::{LandingPhase, SurfaceSortieScenario};
use std::time::Duration;

/// The first seat's pilot in a normal match once the garrison's claim counts
/// its tank, aboard its ship above its planet, with every planet but the
/// garrison's its own and no sun or opponent to answer, so that the
/// garrison's tank is all that stands between it and another planet. Also
/// the garrison's planet.
fn attacking() -> (MaterialMissionPilot, MissionObservationV1, usize) {
    let (bot, mut o, garrison) = attacking_with_opponent();
    o.opponent = None;
    o.local.combat.target = None;
    (bot, o, garrison)
}

/// As [`attacking`], with the opponent where the match has it.
fn attacking_with_opponent() -> (MaterialMissionPilot, MissionObservationV1, usize) {
    let mut state = SurfaceSortieScenario::init_material_match(42);
    let garrison = state.garrison().unwrap().planet.unwrap();
    let mut o = loop {
        SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        let o = state.mission_observation(0, None);
        if o.planets.iter().any(|p| p.index == garrison && defended(p)) {
            break o;
        }
        assert!(o.local.combat.recovery.flight.pilot.tick < 600);
    };
    o.sun = None;
    o.local.sun = None;
    let p = &mut o.local.combat.recovery.flight.pilot;
    let owner = p.owner;
    p.tick = 100;
    p.controls_armed = true;
    p.queries_ready = true;
    p.ship.position = p.planet.motion.position + Vec2::Y * (p.planet.radius + 80.0);
    p.ship.velocity = p.planet.motion.velocity;
    p.landing.phase = LandingPhase::Flying;
    p.landing.supported_feet = 0;
    let below = &mut o.local.combat.recovery.flight.pilot.planet;
    for planet in o.planets.iter_mut().chain([below]) {
        if planet.index != garrison {
            let claim = planet.claim.as_mut().unwrap();
            claim.owner = Some(owner);
            claim.opposition = Default::default();
        }
    }
    let [tank] = o.tanks[..] else {
        panic!("{:?}", o.tanks);
    };
    assert!(tank.hostile && tank.planet == Some(garrison));
    let context = BrainReset {
        actor: owner,
        episode_seed: 42,
    };
    let bot = MaterialMissionPilot::with_policy(context, Default::default(), MissionPolicy::Legacy);
    (bot, o, garrison)
}

/// Puts the ship at rest in the garrison planet's turning frame at the post
/// straight above its tank, with the tank in sight and the nose on it.
fn at_post(o: &mut MissionObservationV1, garrison: usize) {
    let tank = &mut o.tanks[0];
    tank.visible = true;
    let planet = o.planets.iter().find(|p| p.index == garrison).unwrap();
    let up = (tank.motion.position - planet.motion.position).normalized();
    let post = tank.mount + up * POST_RANGE;
    let aim = (tank.motion.position - post).normalized();
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.ship.position = post;
    p.ship.velocity = planet.velocity_at(post);
    p.ship.angle = libm::atan2f(-aim.x, aim.y);
    p.ship.spin = 0.0;
    p.planet = planet.clone();
}

/// Starts the attack where [`attacking`] puts the ship, far from the tank.
/// A pilot nearer the tank than `KEEP_OUT` leaves its reach before it
/// attacks.
fn start_attack(bot: &mut MaterialMissionPilot, o: &mut MissionObservationV1) {
    bot.intent(o);
    assert!(bot.telemetry.assault.is_some_and(|a| !a.holding));
    next_tick(o);
}

fn next_tick(o: &mut MissionObservationV1) {
    o.local.combat.recovery.flight.pilot.tick += 1;
}

fn last_event(bot: &MaterialMissionPilot) -> (&'static str, Option<&'static str>) {
    let event = bot.telemetry.events.last().unwrap();
    (event.kind, event.reason)
}

#[test]
fn a_pilot_with_nothing_else_to_take_attacks_a_planets_defender() {
    let (mut bot, o, garrison) = attacking();
    let intent = bot.intent(&o);
    assert_eq!(bot.telemetry.goal, MissionGoal::Assault);
    let assault = bot.telemetry.assault.unwrap();
    assert_eq!((assault.planet, assault.tank), (garrison, o.tanks[0].id));
    assert_eq!(last_event(&bot), ("assault_started", None));
    assert!(bot.label().starts_with(&format!("Planet {garrison}: ")));
    // Far from its post, it holds its fire.
    assert!(!intent.weapons.laser && !intent.weapons.cannon);
    // With no tank, it hunts.
    let (mut bot, mut o, _) = attacking();
    o.tanks.clear();
    bot.intent(&o);
    assert_eq!(bot.telemetry.goal, MissionGoal::Watch);
    assert_eq!(bot.telemetry.assault, None);
    // Under fire, it starts none.
    let (mut bot, mut o, _) = attacking();
    o.local.combat.recovery.flight.pilot.tick = UNDER_FIRE_TICKS;
    o.local.combat.weapons.last_hit_taken_tick = Some(1);
    bot.intent(&o);
    assert_eq!(bot.telemetry.goal, MissionGoal::Watch);
    assert_eq!(bot.telemetry.assault, None);
    next_tick(&mut o);
    bot.intent(&o);
    assert_eq!(bot.telemetry.goal, MissionGoal::Assault);
}

#[test]
fn a_pilot_at_its_post_brakes_and_fires_its_laser_only_on_its_aim() {
    let (mut bot, mut o, garrison) = attacking();
    at_post(&mut o, garrison);
    let intent = bot.intent(&o);
    let assault = bot.telemetry.assault.unwrap();
    assert!(assault.holding);
    assert_eq!(assault.firing_ticks, 1);
    assert_eq!(bot.telemetry.reason, Some("firing on the defender"));
    let controls = intent.flight.controls;
    assert!(controls.brake_held && !controls.primary_held);
    assert!(intent.weapons.laser && !intent.weapons.cannon);
    // Off its aim, it turns back toward the tank without firing.
    next_tick(&mut o);
    o.local.combat.recovery.flight.pilot.ship.angle += 0.2;
    let intent = bot.intent(&o);
    assert!(bot.telemetry.assault.unwrap().holding);
    assert!(intent.flight.controls.brake_held);
    let p = &o.local.combat.recovery.flight.pilot;
    let to_tank = o.tanks[0].motion.position - p.ship.position;
    let error = shortest_heading_error(to_tank.rotate_radians(-p.ship.angle));
    assert!(intent.flight.controls.horizontal * error > 0.0, "{error}");
    assert!(!intent.weapons.laser && !intent.weapons.cannon);
    // On its aim with the tank out of sight, it holds its fire too.
    next_tick(&mut o);
    o.local.combat.recovery.flight.pilot.ship.angle -= 0.2;
    o.tanks[0].visible = false;
    let intent = bot.intent(&o);
    assert!(intent.flight.controls.brake_held);
    assert!(!intent.weapons.laser && !intent.weapons.cannon);
}

#[test]
fn a_pilot_holds_its_post_only_over_the_defenders_planet() {
    let (mut bot, mut o, garrison) = attacking();
    at_post(&mut o, garrison);
    let other = o
        .planets
        .iter()
        .find(|p| p.index != garrison)
        .unwrap()
        .clone();
    o.local.combat.recovery.flight.pilot.planet = other;
    let intent = bot.intent(&o);
    assert!(!bot.telemetry.assault.unwrap().holding);
    assert_eq!(bot.telemetry.reason, Some("closing on the firing post"));
    assert!(!intent.weapons.laser && !intent.weapons.cannon);
}

#[test]
fn a_pilot_holds_on_the_side_of_the_tank_it_comes_from() {
    // At rest as far from the barrel as its post, a pilot within the post's
    // swing either side of the tank's up holds where it is. Beyond the swing,
    // its post lies at the swing's edge, and it doesn't hold short of that.
    for (bearing, holds) in [(0.4, true), (-0.4, true), (0.9, false)] {
        let (mut bot, mut o, garrison) = attacking();
        at_post(&mut o, garrison);
        let tank = o.tanks[0];
        let planet = o.planets.iter().find(|p| p.index == garrison).unwrap();
        let up = (tank.motion.position - planet.motion.position).normalized();
        let position = tank.mount + up.rotate_radians(bearing) * POST_RANGE;
        let velocity = planet.velocity_at(position);
        let p = &mut o.local.combat.recovery.flight.pilot;
        p.ship.position = position;
        p.ship.velocity = velocity;
        bot.intent(&o);
        assert_eq!(bot.telemetry.assault.unwrap().holding, holds, "{bearing}");
    }
}

#[test]
fn a_pilot_holding_its_post_rides_out_a_small_drift() {
    let (mut bot, mut o, garrison) = attacking();
    at_post(&mut o, garrison);
    bot.intent(&o);
    assert!(bot.telemetry.assault.unwrap().holding);
    let tank = o.tanks[0];
    let planet = o.planets.iter().find(|p| p.index == garrison).unwrap();
    let up = (tank.motion.position - planet.motion.position).normalized();
    // Drifted 30 units toward the barrel, nearer than it would start to hold,
    // it holds on, but not once the barrel is nearer than it lets the barrel
    // come while it holds.
    for (reach, holds) in [(POST_RANGE - 30.0, true), (HOLD_KEEP_OUT - 3.0, false)] {
        next_tick(&mut o);
        o.local.combat.recovery.flight.pilot.ship.position = tank.mount + up * reach;
        bot.intent(&o);
        assert_eq!(bot.telemetry.assault.unwrap().holding, holds, "{reach}");
    }
}

#[test]
fn a_pilot_settling_onto_its_post_brakes_as_it_closes_slowly() {
    let (mut bot, mut o, garrison) = attacking();
    at_post(&mut o, garrison);
    let tank = o.tanks[0];
    let planet = o.planets.iter().find(|p| p.index == garrison).unwrap();
    let up = (tank.motion.position - planet.motion.position).normalized();
    // A little beyond its post and too fast to hold there, it means to close
    // on the post slowly.
    let position = tank.mount + up * (POST_RANGE + 12.0);
    let velocity = planet.velocity_at(position) - up * 8.0;
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.ship.position = position;
    p.ship.velocity = velocity;
    let intent = bot.intent(&o);
    assert!(!bot.telemetry.assault.unwrap().holding);
    assert_eq!(bot.telemetry.reason, Some("closing on the firing post"));
    assert!(intent.flight.controls.brake_held);
}

#[test]
fn a_pilot_inside_its_margin_flies_out_of_the_defenders_reach() {
    let (mut bot, mut o, garrison) = attacking();
    start_attack(&mut bot, &mut o);
    at_post(&mut o, garrison);
    let tank = o.tanks[0];
    let planet = o.planets.iter().find(|p| p.index == garrison).unwrap();
    let up = (tank.motion.position - planet.motion.position).normalized();
    let position = tank.mount + up * (GUARD_RANGE + 10.0);
    let velocity = planet.velocity_at(position) - up * 5.0;
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.ship.position = position;
    p.ship.velocity = velocity;
    let intent = bot.intent(&o);
    assert!(!bot.telemetry.assault.unwrap().holding);
    assert_eq!(bot.telemetry.reason, Some("leaving the defender's reach"));
    // It sinks toward the tank, so it brakes as it turns away.
    assert!(intent.flight.controls.brake_held);
    assert!(!intent.weapons.laser && !intent.weapons.cannon);
}

#[test]
fn a_pilot_leaving_over_a_fast_planet_brakes_only_while_it_closes_on_the_tank() {
    let (mut bot, mut o, garrison) = attacking();
    start_attack(&mut bot, &mut o);
    at_post(&mut o, garrison);
    let tank = o.tanks[0];
    // The defender's planet moves straight away from the ship at 20 units a
    // second, so the ship leaves the tank at 25 against its ground with only
    // 5 against the stars.
    let planet = o.planets.iter_mut().find(|p| p.index == garrison).unwrap();
    let up = (tank.motion.position - planet.motion.position).normalized();
    planet.motion.velocity = -up * 20.0;
    planet.motion.spin = 0.0;
    let planet = planet.clone();
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.planet = planet;
    p.ship.position = tank.mount + up * (GUARD_RANGE + 10.0);
    // Moving with the ground, it leaves without its brake. Closing on the
    // tank against the ground, it brakes.
    for (closing, brakes) in [(0.0, false), (5.0, true)] {
        next_tick(&mut o);
        o.local.combat.recovery.flight.pilot.ship.velocity = -up * (20.0 + closing);
        let intent = bot.intent(&o);
        assert_eq!(bot.telemetry.reason, Some("leaving the defender's reach"));
        assert_eq!(intent.flight.controls.brake_held, brakes, "{closing}");
    }
}

#[test]
fn a_pilot_low_beside_the_defender_rises_before_it_leaves_its_reach() {
    let (mut bot, mut o, garrison) = attacking();
    at_post(&mut o, garrison);
    let tank = o.tanks[0];
    let planet = o.planets.iter_mut().find(|p| p.index == garrison).unwrap();
    planet.motion.velocity = Vec2::ZERO;
    planet.motion.spin = 0.0;
    let planet = planet.clone();
    let center = planet.motion.position;
    let up = (tank.motion.position - center).normalized();
    // Low beside the tank and lower than its barrel's pivot, the way
    // straight from the barrel leads down into the ground.
    let across = Vec2::new(-up.y, up.x);
    let ship = tank.mount + across * 15.0 - up * 8.0;
    let lift = (ship - center).normalized();
    let away = (ship - tank.mount).normalized();
    assert!(away.dot(lift) < -0.1, "{away:?} {lift:?}");
    // The ship is at rest, its nose on that way.
    let angle = libm::atan2f(-away.x, away.y);
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.planet = planet.clone();
    p.gravity = Vec2::ZERO;
    p.ship.position = ship;
    p.ship.velocity = Vec2::ZERO;
    p.ship.angle = angle;
    p.ship.spin = 0.0;
    let intent = bot.intent(&o);
    // Within the ground band, it rises as it would anywhere below its post,
    // and turns its nose up from the ground.
    assert_eq!(bot.telemetry.reason, Some("rising above the defender"));
    let rising = shortest_heading_error(lift.rotate_radians(-angle));
    let turn = intent.flight.controls.horizontal;
    assert!(turn * rising.signum() > 0.05, "{turn} {rising}");
    // Above the band, still within the tank's reach, it leaves.
    next_tick(&mut o);
    let higher = center + lift * (planet.radius + GROUND_BAND + 10.0);
    assert!(higher.distance_to(tank.mount) < KEEP_OUT);
    o.local.combat.recovery.flight.pilot.ship.position = higher;
    bot.intent(&o);
    assert_eq!(bot.telemetry.reason, Some("leaving the defender's reach"));
}

#[test]
fn near_the_ground_of_another_planet_a_pilot_within_the_defenders_reach_flies_on() {
    let (mut bot, mut o, garrison) = attacking();
    start_attack(&mut bot, &mut o);
    at_post(&mut o, garrison);
    let tank = o.tanks[0];
    let planet = o.planets.iter_mut().find(|p| p.index == garrison).unwrap();
    planet.motion.velocity = Vec2::ZERO;
    planet.motion.spin = 0.0;
    let up = (tank.motion.position - planet.motion.position).normalized();
    let across = Vec2::new(-up.y, up.x);
    let ship = tank.mount + up * (GUARD_RANGE + 10.0);
    let mut other = o
        .planets
        .iter()
        .find(|p| p.index != garrison)
        .unwrap()
        .clone();
    other.motion.velocity = Vec2::ZERO;
    other.motion.spin = 0.0;
    // Within the ground band of another planet beside the ship, or above the
    // band but falling too fast to stop above it, the pilot climbs clear of
    // that planet. Higher, it leaves the tank's reach.
    let climb = "climbing clear of a planet";
    for (height, falling, reason) in [
        (GROUND_BAND - 10.0, 0.0, climb),
        (GROUND_BAND + 10.0, 40.0, climb),
        (GROUND_BAND + 10.0, 0.0, "leaving the defender's reach"),
    ] {
        next_tick(&mut o);
        let mut below = other.clone();
        below.motion.position = ship - across * (below.radius + height);
        let p = &mut o.local.combat.recovery.flight.pilot;
        p.planet = below;
        p.gravity = Vec2::ZERO;
        p.ship.position = ship;
        p.ship.velocity = -across * falling;
        p.ship.angle = libm::atan2f(-across.x, across.y);
        p.ship.spin = 0.0;
        bot.intent(&o);
        assert_eq!(bot.telemetry.reason, Some(reason), "{height} {falling}");
    }
}

#[test]
fn a_pilot_over_another_planet_leaves_the_defender_however_that_planet_moves() {
    let (mut bot, mut o, garrison) = attacking();
    start_attack(&mut bot, &mut o);
    at_post(&mut o, garrison);
    let tank = o.tanks[0];
    let planet = o.planets.iter_mut().find(|p| p.index == garrison).unwrap();
    planet.motion.velocity = Vec2::ZERO;
    planet.motion.spin = 0.0;
    let up = (tank.motion.position - planet.motion.position).normalized();
    let across = Vec2::new(-up.y, up.x);
    let ship = tank.mount + up * (GUARD_RANGE + 10.0);
    // The planet whose ground the pilot reckons its flight against lies well
    // off to one side, and moves toward the defender's planet faster than the
    // ship leaves.
    let mut other = o
        .planets
        .iter()
        .find(|p| p.index != garrison)
        .unwrap()
        .clone();
    other.motion.position = ship + across * (other.radius + 200.0);
    other.motion.velocity = -up * 40.0;
    other.motion.spin = 0.0;
    // The ship moves with the other planet toward the tank, its nose along
    // the defender's planet.
    let angle = libm::atan2f(-across.x, across.y);
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.planet = other;
    p.gravity = Vec2::ZERO;
    p.ship.position = ship;
    p.ship.velocity = -up * 40.0;
    p.ship.angle = angle;
    p.ship.spin = 0.0;
    let intent = bot.intent(&o);
    assert_eq!(bot.telemetry.reason, Some("leaving the defender's reach"));
    // It turns away from the tank rather than go along with the other planet,
    // and doesn't brake against that planet's ground.
    let away = shortest_heading_error(up.rotate_radians(-angle));
    assert_eq!(intent.flight.controls.horizontal.signum(), away.signum());
    assert!(!intent.flight.controls.brake_held);
}

#[test]
fn a_pilot_climbing_clear_of_another_planet_comes_no_nearer_the_defender() {
    let (mut bot, mut o, garrison) = attacking();
    at_post(&mut o, garrison);
    let tank = o.tanks[0];
    let planet = o.planets.iter_mut().find(|p| p.index == garrison).unwrap();
    planet.motion.velocity = Vec2::ZERO;
    planet.motion.spin = 0.0;
    let up = (tank.motion.position - planet.motion.position).normalized();
    let across = Vec2::new(-up.y, up.x);
    // Low over another planet, whose up leans toward the tank.
    let ship = tank.mount + up * (KEEP_OUT + 10.0);
    let lift = (across - up).normalized();
    let mut other = o
        .planets
        .iter()
        .find(|p| p.index != garrison)
        .unwrap()
        .clone();
    other.motion.position = ship - lift * (other.radius + 40.0);
    other.motion.velocity = Vec2::ZERO;
    other.motion.spin = 0.0;
    // The ship is at rest, its nose between the way along the defender's
    // planet and the way straight up from the other.
    let nose = (across * 2.0 - up).normalized();
    let angle = libm::atan2f(-nose.x, nose.y);
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.planet = other;
    p.gravity = Vec2::ZERO;
    p.ship.position = ship;
    p.ship.velocity = Vec2::ZERO;
    p.ship.angle = angle;
    p.ship.spin = 0.0;
    let intent = bot.intent(&o);
    assert_eq!(bot.telemetry.reason, Some("climbing clear of a planet"));
    // It climbs along the defender's planet rather than toward the tank.
    let along = shortest_heading_error(across.rotate_radians(-angle));
    assert_eq!(intent.flight.controls.horizontal.signum(), along.signum());
    // Carried toward the tank by the other planet, it holds its height over
    // that planet's ground rather than sink toward it, so it turns toward the
    // way halfway between the way along the defender's planet and the way away
    // from the tank, from a nose on either side of it. It doesn't brake
    // against that planet's ground.
    for nose in [across + up * 1.7, across * 3.0 + up] {
        next_tick(&mut o);
        let nose = nose.normalized();
        let angle = libm::atan2f(-nose.x, nose.y);
        let p = &mut o.local.combat.recovery.flight.pilot;
        p.planet.motion.velocity = -up * 40.0;
        p.ship.velocity = -up * 40.0;
        p.ship.angle = angle;
        let intent = bot.intent(&o);
        assert_eq!(bot.telemetry.reason, Some("climbing clear of a planet"));
        let halfway = shortest_heading_error((across + up).normalized().rotate_radians(-angle));
        assert_eq!(intent.flight.controls.horizontal.signum(), halfway.signum());
        assert!(!intent.flight.controls.brake_held);
    }
}

#[test]
fn a_pilot_climbing_clear_of_another_planet_never_sinks_toward_its_ground() {
    // The tank's barrel lies straight above the ship, away from the ground
    // below, whose planet carries the ship toward the barrel against the
    // defender's turning ground. The pilot holds its height over that ground,
    // and so closes on the tank only as fast as that planet carries it there.
    let lift = Vec2::Y;
    let frame = Vec2::new(3.0, 0.0);
    for carried in [0.0, 10.0, 40.0] {
        let below = frame + lift * carried;
        let desired = climbing_velocity(below, lift, Some((frame, -Vec2::Y)));
        assert!((desired - below).length() < 1e-4, "{carried} {desired:?}");
    }
    // With the barrel above and off to one side, and the planet below still,
    // it climbs away from the tank, coming no nearer it.
    let away = Vec2::new(1.0, -1.0).normalized();
    let desired = climbing_velocity(frame, lift, Some((frame, away)));
    assert!((desired - frame).dot(lift) > 5.0, "{desired:?}");
    assert!((desired - frame).dot(away) > -1e-4, "{desired:?}");
}

#[test]
fn a_pilot_near_the_defender_brakes_a_fall_too_fast_to_turn_and_stop() {
    let (mut bot, mut o, garrison) = attacking();
    start_attack(&mut bot, &mut o);
    at_post(&mut o, garrison);
    let tank = o.tanks[0];
    let planet = o.planets.iter_mut().find(|p| p.index == garrison).unwrap();
    planet.motion.velocity = Vec2::ZERO;
    planet.motion.spin = 0.0;
    let defender = planet.clone();
    let center = defender.motion.position;
    let up = (tank.motion.position - center).normalized();
    let across = Vec2::new(-up.y, up.x);
    let mut other = o
        .planets
        .iter()
        .find(|p| p.index != garrison)
        .unwrap()
        .clone();
    other.motion.velocity = Vec2::ZERO;
    other.motion.spin = 0.0;
    let beside = |ship: Vec2, height: f32| {
        let mut other = other.clone();
        other.motion.position = ship - across * (other.radius + height);
        other
    };
    // Beside the tank and 80 above the defender's planet, the ship falls at
    // 40 units a second while it moves away from the tank faster still.
    let lift = up.rotate_radians(0.5);
    let leaving = center + lift * (defender.radius + 80.0);
    let sliding = Vec2::new(-lift.y, lift.x) * 60.0 - lift * 40.0;
    assert!(sliding.dot((leaving - tank.mount).normalized()) > 0.0);
    // Above the tank, it falls at 40 toward another planet 60 below it, or
    // at 50 toward one 130 below it, too high to climb clear of it.
    let above = tank.mount + up * (GUARD_RANGE + 10.0);
    let higher = tank.mount + up * (KEEP_OUT + 10.0);
    let leave = "leaving the defender's reach";
    let climb = "climbing clear of a planet";
    let close = "closing on the firing post";
    let cases = [
        (leave, defender, leaving, sliding),
        (leave, beside(above, 60.0), above, -across * 40.0),
        (climb, beside(higher, 60.0), higher, -across * 40.0),
        (close, beside(higher, 130.0), higher, -across * 50.0),
    ];
    let mut fly = |below: &PilotPlanetObservation, ship: Vec2, velocity: Vec2, nose: Vec2| {
        next_tick(&mut o);
        let p = &mut o.local.combat.recovery.flight.pilot;
        p.planet = below.clone();
        p.gravity = Vec2::ZERO;
        p.ship.position = ship;
        p.ship.velocity = velocity;
        p.ship.angle = libm::atan2f(-nose.x, nose.y);
        p.ship.spin = 0.0;
        let intent = bot.intent(&o);
        (bot.telemetry.reason, intent.flight.controls.brake_held)
    };
    for (reason, below, ship, velocity) in cases {
        // With its nose on the ground, it brakes. With its nose up, its
        // thrust stops the fall in time.
        let lift = (ship - below.motion.position).normalized();
        for (nose, brakes) in [(-lift, true), (lift, false)] {
            let flight = fly(&below, ship, velocity, nose);
            assert_eq!(flight, (Some(reason), brakes), "{reason}");
        }
    }
    // Settling at 1.5 units a second into a crater, below another planet's
    // radius, it climbs clear without its brake, whatever its heading.
    let crater = beside(above, -5.0);
    for nose in [-across, across] {
        let flight = fly(&crater, above, -across * 1.5, nose);
        assert_eq!(flight, (Some(climb), false));
    }
}

#[test]
fn a_pilot_works_round_the_long_way_when_the_short_way_passes_the_sun() {
    let (mut bot, mut o, garrison) = attacking();
    at_post(&mut o, garrison);
    let tank = o.tanks[0];
    let planet = o.planets.iter_mut().find(|p| p.index == garrison).unwrap();
    planet.motion.velocity = Vec2::ZERO;
    planet.motion.spin = 0.0;
    let planet = planet.clone();
    let center = planet.motion.position;
    let up = (tank.motion.position - center).normalized();
    // A quarter turn counterclockwise round the planet from the tank, the
    // ship's post lies at the counterclockwise edge of its swing. The ship is
    // as high as its post and at rest, its nose pointing out.
    let post = tank.mount + up.rotate_radians(POST_SWING) * POST_RANGE;
    let height = post.distance_to(center);
    let outward = up.rotate_radians(std::f32::consts::FRAC_PI_2);
    let counterclockwise = Vec2::new(-outward.y, outward.x);
    let angle = libm::atan2f(-outward.x, outward.y);
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.planet = planet;
    p.gravity = Vec2::ZERO;
    p.ship.position = center + outward * height;
    p.ship.velocity = Vec2::ZERO;
    p.ship.angle = angle;
    p.ship.spin = 0.0;
    let turn = |direction: Vec2| shortest_heading_error(direction.rotate_radians(-angle)).signum();
    let intent = bot.intent(&o);
    assert_eq!(
        bot.telemetry.reason,
        Some("working round to the firing post")
    );
    assert_eq!(
        intent.flight.controls.horizontal.signum(),
        turn(-counterclockwise)
    );
    // With the sun halfway along the short way, clockwise, it goes the long
    // way.
    let halfway = (outward + (post - center).normalized()).normalized();
    o.sun = Some(MissionObstacle {
        position: center + halfway * height,
        radius: 30.0,
    });
    next_tick(&mut o);
    let intent = bot.intent(&o);
    assert_eq!(
        bot.telemetry.reason,
        Some("working round to the firing post")
    );
    assert_eq!(
        intent.flight.controls.horizontal.signum(),
        turn(counterclockwise)
    );
}

/// Off a solar detour, an attack's travel to the defender's planet keeps that
/// planet's velocity round a body it passes, rather than take the body's
/// frame as a transfer does.
#[test]
fn a_pilot_travelling_to_attack_keeps_its_destinations_velocity_round_a_body() {
    let (mut bot, o, garrison) = attacking();
    bot.intent(&o);
    assert_eq!(bot.telemetry.goal, MissionGoal::Assault);
    let velocity = |index: usize| {
        o.planets
            .iter()
            .find(|planet| planet.index == index)
            .unwrap()
            .motion
            .velocity
    };
    let below = o.local.combat.recovery.flight.pilot.planet.index;
    assert_ne!(velocity(garrison), Vec2::ZERO);
    assert_ne!(velocity(garrison), velocity(below));
    for obstacle in [MissionObstacleId::Sun, MissionObstacleId::Planet(below)] {
        bot.telemetry.avoidance = Some(MissionAvoidance {
            obstacle,
            waypoint: Vec2::ZERO,
        });
        assert_eq!(
            bot.detour_velocity(&o, velocity(garrison)),
            velocity(garrison)
        );
    }
}

#[test]
fn a_pilot_travelling_to_attack_brakes_as_on_any_other_journey() {
    let (mut bot, mut o, garrison) = attacking();
    start_attack(&mut bot, &mut o);
    let planet = o.planets.iter().find(|p| p.index == garrison).unwrap();
    let (center, velocity) = (planet.motion.position, planet.motion.velocity);
    let tank = o.tanks[0];
    let up = (tank.motion.position - center).normalized();
    // High over the tank, it falls toward the planet far faster than it
    // means to travel.
    let p = &mut o.local.combat.recovery.flight.pilot;
    assert_ne!(p.planet.index, garrison);
    p.ship.position = tank.mount + up * (POST_RANGE + 2.0 * ARC_REACH);
    p.ship.velocity = velocity - up * 150.0;
    let intent = bot.intent(&o);
    assert_eq!(
        bot.telemetry.reason,
        Some("travelling to the defender's planet")
    );
    assert!(intent.flight.controls.brake_held);
    // Its route goes straight to its post, which lies at the edge of a
    // route's margin round the tank it attacks.
    assert_eq!(bot.telemetry.avoidance, None);
}

#[test]
fn a_pilot_climbing_clear_far_from_the_defender_brakes_as_on_any_other_journey() {
    let (mut bot, mut o, garrison) = attacking();
    let planet = o.planets.iter().find(|p| p.index == garrison).unwrap();
    let (center, radius) = (planet.motion.position, planet.radius);
    // Low over its own planet, far from the defender's, it falls toward the
    // ground far faster than it means to climb.
    let p = &mut o.local.combat.recovery.flight.pilot;
    assert_ne!(p.planet.index, garrison);
    let below = p.planet.motion;
    let lift = (p.ship.position - below.position).normalized();
    p.ship.position = below.position + lift * (p.planet.radius + 30.0);
    p.ship.velocity = below.velocity - lift * 150.0;
    let far = radius + POST_RANGE + 2.0 * ARC_REACH;
    assert!(p.ship.position.distance_to(center) > far);
    let intent = bot.intent(&o);
    assert_eq!(bot.telemetry.reason, Some("climbing clear of a planet"));
    assert!(intent.flight.controls.brake_held);
}

#[test]
fn a_pilot_closing_on_its_post_over_a_fast_planet_brakes_only_against_its_ground() {
    let (mut bot, mut o, garrison) = attacking();
    let tank = o.tanks[0];
    let planet = o.planets.iter_mut().find(|p| p.index == garrison).unwrap();
    let up = (tank.motion.position - planet.motion.position).normalized();
    // The defender's planet moves out along the tank's up faster than the
    // ship means to close on its post against the planet's ground.
    planet.motion.velocity = up * 40.0;
    planet.motion.spin = 0.0;
    at_post(&mut o, garrison);
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.ship.position = tank.mount + up * (POST_RANGE + 30.0);
    p.ship.velocity = up * 40.0;
    let intent = bot.intent(&o);
    assert_eq!(bot.telemetry.reason, Some("closing on the firing post"));
    // At rest on that ground, it closes without its brake.
    assert!(!intent.flight.controls.brake_held);
}

#[test]
fn a_pilot_gives_up_an_attack_for_cause_and_waits_before_the_next() {
    for cause in [
        "hull ran low",
        "came under fire",
        "defender stayed hidden",
        "attack ran out of time",
    ] {
        let (mut bot, mut o, garrison) = attacking();
        at_post(&mut o, garrison);
        o.local.combat.recovery.flight.pilot.tick = ATTACK_TICKS;
        bot.intent(&o);
        let hull = bot.telemetry.assault.unwrap().hull;
        next_tick(&mut o);
        let tick = o.local.combat.recovery.flight.pilot.tick;
        let assault = bot.telemetry.assault.as_mut().unwrap();
        match cause {
            "hull ran low" => {
                o.local.combat.recovery.flight.pilot.ship_health = hull * (HULL_FLOOR - 0.01);
            }
            "came under fire" => o.local.combat.weapons.last_hit_taken_tick = Some(tick),
            "defender stayed hidden" => {
                o.tanks[0].visible = false;
                assault.last_visible_tick = tick - HIDDEN_TICKS;
            }
            _ => assault.started_tick = tick - ATTACK_TICKS,
        }
        let intent = bot.intent(&o);
        assert_eq!(bot.telemetry.assault, None, "{cause}");
        assert_eq!(last_event(&bot), ("assault_ended", Some(cause)));
        assert!(!intent.weapons.laser && !intent.weapons.cannon);
        // It hunts rather than attack again until the wait is over, whatever
        // put the attack off.
        o.local.combat.recovery.flight.pilot.ship_health = hull;
        o.tanks[0].visible = true;
        o.local.combat.recovery.flight.pilot.tick = tick + RETRY_TICKS - 1;
        bot.intent(&o);
        assert_eq!(bot.telemetry.goal, MissionGoal::Watch, "{cause}");
        assert_eq!(bot.telemetry.assault, None, "{cause}");
        o.local.combat.recovery.flight.pilot.tick = tick + RETRY_TICKS;
        bot.intent(&o);
        assert_eq!(bot.telemetry.goal, MissionGoal::Assault, "{cause}");
    }
}

#[test]
fn a_pilot_gives_a_hidden_defender_its_full_time_once_it_holds() {
    let (mut bot, mut o, garrison) = attacking();
    o.tanks[0].visible = false;
    bot.intent(&o);
    // The tank stays out of sight all the long way in.
    o.local.combat.recovery.flight.pilot.tick += 2 * HIDDEN_TICKS;
    at_post(&mut o, garrison);
    o.tanks[0].visible = false;
    bot.intent(&o);
    assert!(bot.telemetry.assault.unwrap().holding);
    let held = o.local.combat.recovery.flight.pilot.tick;
    next_tick(&mut o);
    bot.intent(&o);
    assert!(bot.telemetry.assault.unwrap().holding);
    // The tank comes back into sight just as its time runs out, and the
    // attack goes on.
    o.local.combat.recovery.flight.pilot.tick = held + HIDDEN_TICKS;
    o.tanks[0].visible = true;
    bot.intent(&o);
    assert!(bot.telemetry.assault.unwrap().holding);
    // The pilot gives up once the tank stays hidden that long again.
    o.local.combat.recovery.flight.pilot.tick = held + 2 * HIDDEN_TICKS;
    o.tanks[0].visible = false;
    bot.intent(&o);
    assert_eq!(bot.telemetry.assault, None);
    assert_eq!(
        last_event(&bot),
        ("assault_ended", Some("defender stayed hidden"))
    );
}

#[test]
fn a_pilot_that_breaks_off_for_the_suns_heat_waits_before_it_attacks_again() {
    use scenario_spacewars::surface_sortie::mission::MissionObstacle;
    let (mut bot, mut o, _) = attacking();
    bot.intent(&o);
    assert_eq!(bot.telemetry.goal, MissionGoal::Assault);
    // Falling straight for a sun just ahead.
    let at = o.local.combat.recovery.flight.pilot.ship.position;
    o.sun = Some(MissionObstacle {
        position: at + Vec2::Y * 100.0,
        radius: 80.0,
    });
    o.local.combat.recovery.flight.pilot.ship.velocity = Vec2::Y * 50.0;
    next_tick(&mut o);
    bot.intent(&o);
    assert_eq!(bot.telemetry.goal, MissionGoal::AvoidSun);
    assert_eq!(bot.telemetry.assault, None);
    assert!(
        bot.telemetry
            .events
            .iter()
            .any(|e| e.kind == "assault_ended" && e.reason == Some("escaping solar heat"))
    );
    let tick = o.local.combat.recovery.flight.pilot.tick;
    assert_eq!(bot.next_assault_tick, tick + RETRY_TICKS);
}

#[test]
fn a_pilot_breaks_off_an_attack_to_chase_its_opponent_or_to_recover() {
    let ended = |bot: &MaterialMissionPilot, reason: &str| {
        bot.telemetry
            .events
            .iter()
            .any(|e| e.kind == "assault_ended" && e.reason == Some(reason))
    };
    // A wounded opponent comes into sight nearby.
    let (mut bot, mut o, _) = attacking_with_opponent();
    bot.intent(&o);
    assert_eq!(bot.telemetry.goal, MissionGoal::Assault);
    let ship = o.local.combat.recovery.flight.pilot.ship;
    let target = o.local.combat.target.as_mut().unwrap();
    target.motion.position = ship.position + Vec2::X * 200.0;
    target.motion.velocity = ship.velocity;
    target.ship_form = Some(ShipForm::Ship);
    target.health = 40.0;
    target.health_fraction = 0.4;
    target.visible = true;
    target.ground_occluded = false;
    let motion = target.motion;
    o.opponent.as_mut().unwrap().motion = motion;
    next_tick(&mut o);
    bot.intent(&o);
    assert_eq!(bot.telemetry.assault, None);
    assert!(
        ended(&bot, "opponent takes priority"),
        "{:?}",
        bot.telemetry.goal
    );
    // Its ship lost, it recovers.
    let (mut bot, mut o, _) = attacking();
    bot.intent(&o);
    next_tick(&mut o);
    o.local.combat.recovery.flight.pilot.ship_form = ShipForm::EscapePod;
    bot.intent(&o);
    assert_eq!(bot.telemetry.assault, None);
    assert!(ended(&bot, "recovery required"), "{:?}", bot.telemetry.goal);
}

#[test]
fn a_pilot_finishes_a_worn_defender_before_it_takes_a_planet_that_comes_open() {
    let (mut bot, mut o, garrison) = attacking();
    at_post(&mut o, garrison);
    bot.intent(&o);
    let start = o.local.combat.recovery.flight.pilot.planet.index;
    let open = (0..o.planets.len())
        .find(|&index| index != garrison && index != start)
        .unwrap();
    for planet in &mut o.planets {
        if planet.index == open {
            planet.claim.as_mut().unwrap().owner = None;
        }
    }
    o.tanks[0].health_fraction = FINISH_HEALTH;
    next_tick(&mut o);
    let intent = bot.intent(&o);
    assert_eq!(bot.telemetry.goal, MissionGoal::Assault);
    assert!(intent.weapons.laser);
    // A defender with more left to it waits for another time.
    o.tanks[0].health_fraction = FINISH_HEALTH + 0.1;
    next_tick(&mut o);
    bot.intent(&o);
    assert_eq!(bot.telemetry.target, Some(open));
    assert_eq!(bot.telemetry.assault, None);
    assert!(
        bot.telemetry
            .events
            .iter()
            .any(|e| e.kind == "assault_ended" && e.reason == Some("a planet to take"))
    );
}

#[test]
fn a_pilot_leaves_a_defender_that_others_wore_down_for_a_planet_that_comes_open() {
    let (mut bot, mut o, garrison) = attacking();
    bot.intent(&o);
    assert_eq!(bot.telemetry.assault.unwrap().firing_ticks, 0);
    let start = o.local.combat.recovery.flight.pilot.planet.index;
    let open = (0..o.planets.len())
        .find(|&index| index != garrison && index != start)
        .unwrap();
    for planet in &mut o.planets {
        if planet.index == open {
            planet.claim.as_mut().unwrap().owner = None;
        }
    }
    o.tanks[0].health_fraction = FINISH_HEALTH;
    next_tick(&mut o);
    bot.intent(&o);
    assert_eq!(bot.telemetry.target, Some(open));
    assert_eq!(bot.telemetry.assault, None);
}

#[test]
fn a_pilot_finishing_a_defender_starts_no_other_attack_before_it_takes_a_planet() {
    let (mut bot, mut o, garrison) = attacking();
    at_post(&mut o, garrison);
    bot.intent(&o);
    assert!(bot.telemetry.assault.unwrap().firing_ticks > 0);
    // The worn tank turns up counted on another planet, which it now holds,
    // as a third planet comes open.
    let others: Vec<usize> = (0..o.planets.len())
        .filter(|&index| index != garrison)
        .collect();
    let [held, open] = [others[0], others[1]];
    for planet in &mut o.planets {
        let claim = planet.claim.as_mut().unwrap();
        if planet.index == held {
            claim.owner = None;
            claim.opposition.ground_units = 1;
        } else if planet.index == open {
            claim.owner = None;
        }
    }
    o.tanks[0].planet = Some(held);
    o.tanks[0].health_fraction = FINISH_HEALTH;
    next_tick(&mut o);
    bot.intent(&o);
    assert_eq!(bot.telemetry.assault, None);
    assert_eq!(bot.telemetry.target, Some(open));
}

#[test]
fn a_pilot_takes_the_planet_once_its_defender_is_destroyed() {
    let (mut bot, mut o, garrison) = attacking();
    at_post(&mut o, garrison);
    bot.intent(&o);
    o.tanks.clear();
    let below = &mut o.local.combat.recovery.flight.pilot.planet;
    for planet in o.planets.iter_mut().chain([below]) {
        if planet.index == garrison {
            planet.claim.as_mut().unwrap().opposition = Default::default();
        }
    }
    next_tick(&mut o);
    bot.intent(&o);
    assert_eq!(bot.telemetry.assault, None);
    assert_eq!(bot.telemetry.target, Some(garrison));
    assert!(
        bot.telemetry
            .events
            .iter()
            .any(|e| e.kind == "assault_ended" && e.reason == Some("defender destroyed"))
    );
    // Destroying a defender is no cause to wait.
    assert_eq!(bot.next_assault_tick, 0);
}
