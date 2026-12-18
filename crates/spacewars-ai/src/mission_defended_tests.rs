//! Planets where opposing ground units stand.
use super::*;
use crate::mission_policy::MissionPolicy;
use engine_common::Scenario;
use scenario_spacewars::surface_sortie::{LandingPhase, SurfaceSortieScenario, TransferResult};
use std::time::Duration;

/// The first seat's pilot in a match's first step, aboard its ship above its
/// planet, free to choose where to go, with no planet claimed or defended,
/// no tank and no sun or opponent to answer.
fn choosing(policy: MissionPolicy) -> (MaterialMissionPilot, MissionObservationV1) {
    let mut state = SurfaceSortieScenario::init_material_match(42);
    SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
    let mut o = state.mission_observation(0, None);
    o.sun = None;
    o.local.sun = None;
    o.opponent = None;
    o.local.combat.target = None;
    o.tanks.clear();
    for planet in &mut o.planets {
        let claim = planet.claim.as_mut().unwrap();
        claim.owner = None;
        claim.opposition = Default::default();
    }
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.tick = 100;
    p.controls_armed = true;
    p.queries_ready = true;
    p.ship.position = p.planet.motion.position + Vec2::Y * (p.planet.radius + 80.0);
    p.ship.velocity = p.planet.motion.velocity;
    p.landing.phase = LandingPhase::Flying;
    p.landing.supported_feet = 0;
    let context = BrainReset {
        actor: p.owner,
        episode_seed: 42,
    };
    let bot = MaterialMissionPilot::with_policy(context, Default::default(), policy);
    (bot, o)
}

/// Puts an opposing ground unit on the planet, in the claims the pilot sees
/// of every planet and of the one below it.
fn defend(o: &mut MissionObservationV1, index: usize) {
    let below = &mut o.local.combat.recovery.flight.pilot.planet;
    for planet in o.planets.iter_mut().chain([below]) {
        if planet.index == index {
            planet.claim.as_mut().unwrap().opposition.ground_units = 1;
        }
    }
}

/// The planet a pilot with nothing defended chooses, and the other planet
/// it could have chosen.
fn first_choice() -> (usize, usize) {
    let (mut bot, o) = choosing(MissionPolicy::Legacy);
    bot.intent(&o);
    let chosen = bot.telemetry.target.unwrap();
    let start = o.local.combat.recovery.flight.pilot.planet.index;
    let other = (0..o.planets.len())
        .find(|&index| index != chosen && index != start)
        .unwrap();
    (chosen, other)
}

#[test]
fn a_pilot_never_chooses_a_defended_planet() {
    let (chosen, other) = first_choice();
    let (mut bot, mut o) = choosing(MissionPolicy::Legacy);
    defend(&mut o, chosen);
    bot.intent(&o);
    assert_eq!(bot.telemetry.target, Some(other));
}

#[test]
fn a_pilot_drops_a_destination_once_it_is_defended() {
    let (chosen, other) = first_choice();
    let (mut bot, mut o) = choosing(MissionPolicy::Legacy);
    bot.intent(&o);
    assert_eq!(bot.telemetry.target, Some(chosen));
    defend(&mut o, chosen);
    o.local.combat.recovery.flight.pilot.tick += 1;
    bot.intent(&o);
    assert_eq!(bot.telemetry.target, Some(other));
    assert!(
        bot.telemetry.events.iter().any(|event| {
            event.kind == "replan" && event.reason == Some("destination defended")
        })
    );
    // The pilot drops it without deferring it, so it can come back to the
    // planet as soon as the ground units are gone.
    assert!(bot.deferred.is_empty());
}

/// A pilot drops a destination that becomes defended even while it escapes
/// the sun, which returns before the pilot's other checks of its destination.
#[test]
fn a_pilot_drops_a_defended_destination_even_while_it_escapes_the_sun() {
    use scenario_spacewars::surface_sortie::mission::MissionObstacle;
    let (chosen, _) = first_choice();
    let (mut bot, mut o) = choosing(MissionPolicy::Legacy);
    bot.intent(&o);
    assert_eq!(bot.telemetry.target, Some(chosen));
    // Falling straight for a sun just ahead.
    let at = o.local.combat.recovery.flight.pilot.ship.position;
    o.sun = Some(MissionObstacle {
        position: at + Vec2::Y * 100.0,
        radius: 80.0,
    });
    o.local.combat.recovery.flight.pilot.ship.velocity = Vec2::Y * 50.0;
    defend(&mut o, chosen);
    o.local.combat.recovery.flight.pilot.tick += 1;
    bot.intent(&o);
    assert_eq!(bot.telemetry.goal, MissionGoal::AvoidSun);
    assert_eq!(bot.telemetry.target, None);
}

/// A pilot on foot capturing a planet that becomes defended leaves the
/// capture, and on the next tick starts a recovery, which takes it back
/// aboard its ship, rather than set off on foot for another planet.
#[test]
fn a_pilot_capturing_on_foot_leaves_a_planet_once_it_is_defended() {
    use crate::recovery_task::RecoveryGoal;
    let (chosen, _) = first_choice();
    let (mut bot, mut o) = choosing(MissionPolicy::Legacy);
    bot.intent(&o);
    assert_eq!(bot.telemetry.target, Some(chosen));
    bot.capture = Some(TacticalCapturePilot::new(bot.context, bot.breaks));
    let planet = o
        .planets
        .iter()
        .find(|planet| planet.index == chosen)
        .unwrap()
        .clone();
    // Beside its landed ship, where it can board.
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.location = PilotLocation::OnFoot;
    p.ship.position = planet.motion.position + Vec2::Y * planet.radius;
    p.planet = planet;
    p.controls_armed = true;
    p.queries_ready = true;
    p.balanced = true;
    p.transfer = TransferResult::Ready;
    defend(&mut o, chosen);
    o.local.combat.recovery.flight.pilot.tick += 1;
    let intent = bot.intent(&o);
    assert_eq!(intent, CombatIntent::default());
    assert_eq!(bot.telemetry.target, None);
    assert!(bot.capture.is_none());
    o.local.combat.recovery.flight.pilot.tick += 1;
    let intent = bot.intent(&o);
    let recovery = bot.recovery.as_ref().unwrap().telemetry();
    assert_eq!(recovery.goal, RecoveryGoal::Board, "{recovery:?}");
    assert!(intent.flight.controls.interact_held);
}

#[test]
fn a_pilot_with_every_planet_defended_hunts_rather_than_waits() {
    let (mut bot, mut o) = choosing(MissionPolicy::Legacy);
    for index in 0..o.planets.len() {
        defend(&mut o, index);
    }
    bot.intent(&o);
    assert_eq!(bot.telemetry.target, None);
    // With no opponent in sight, the hunt watches for one.
    assert_eq!(bot.telemetry.goal, MissionGoal::Watch);
    // A planet it could take that is only deferred is still waited for.
    let (mut bot, mut o) = choosing(MissionPolicy::Legacy);
    let (chosen, other) = first_choice();
    let start = o.local.combat.recovery.flight.pilot.planet.index;
    defend(&mut o, start);
    defend(&mut o, other);
    bot.deferred.push((chosen, u64::MAX));
    bot.intent(&o);
    assert_eq!(bot.telemetry.target, None);
    assert_eq!(bot.telemetry.goal, MissionGoal::Patrol);
}

#[test]
fn a_destination_planner_never_switches_to_a_defended_planet() {
    let (chosen, other) = first_choice();
    let (mut bot, mut o) = choosing(MissionPolicy::DestinationPlanner);
    bot.intent(&o);
    assert_eq!(bot.telemetry.target, Some(chosen));
    assert_eq!(bot.transfer_probe_gate(&o, other), Ok(()));
    defend(&mut o, other);
    assert_eq!(
        bot.transfer_probe_gate(&o, other),
        Err("destination defended")
    );
}

/// The first seat's pilot aboard its escape pod once an asteroid has
/// destroyed its ship early in a match, and the observation it sees then,
/// with no planet claimed or defended.
fn in_pod() -> (MaterialMissionPilot, MissionObservationV1) {
    use scenario_spacewars::surface_sortie::impact::RecoveryHazard;
    let mut state = SurfaceSortieScenario::init_material_match(42);
    let step = Duration::from_nanos(16_666_667);
    SurfaceSortieScenario::step(&mut state, &[], step);
    assert!(state.spawn_recovery_hazard(0, RecoveryHazard::HeavyAsteroid, false));
    for _ in 0..240 {
        SurfaceSortieScenario::step(&mut state, &[], step);
        if state.observation(0).recovery.unwrap().ships_lost > 0 {
            break;
        }
    }
    assert!(state.observation(0).recovery.unwrap().ships_lost > 0);
    let mut o = state.mission_observation(0, None);
    for claim in o
        .planets
        .iter_mut()
        .chain([&mut o.local.combat.recovery.flight.pilot.planet])
        .filter_map(|planet| planet.claim.as_mut())
    {
        claim.owner = None;
        claim.opposition = Default::default();
    }
    let context = BrainReset {
        actor: o.local.combat.recovery.flight.pilot.owner,
        episode_seed: 42,
    };
    (MaterialMissionPilot::new(context, Default::default()), o)
}

/// The planets other than the one below the pilot, nearest first.
fn others_by_clearance(o: &MissionObservationV1) -> Vec<usize> {
    let p = &o.local.combat.recovery.flight.pilot;
    let mut others: Vec<_> = o
        .planets
        .iter()
        .filter(|planet| planet.index != p.planet.index)
        .collect();
    let clearance = |planet: &PilotPlanetObservation| {
        p.ship.position.distance_to(planet.motion.position) - planet.radius
    };
    others.sort_by(|a, b| clearance(a).total_cmp(&clearance(b)));
    others.iter().map(|planet| planet.index).collect()
}

/// Moves the pilot's observation on by one tick.
fn next_tick(o: &mut MissionObservationV1) {
    o.local.combat.recovery.flight.pilot.tick += 1;
}

#[test]
fn a_pod_over_a_defended_planet_leaves_for_the_nearest_it_can_take() {
    let (mut bot, mut o) = in_pod();
    let below = o.local.combat.recovery.flight.pilot.planet.index;
    let others = others_by_clearance(&o);
    defend(&mut o, below);
    bot.intent(&o);
    assert_eq!(bot.pod_departure.map(|d| d.destination), Some(others[0]));
    // The recovery that planned for the planet below is dropped.
    assert!(bot.recovery.is_none());
    assert_eq!(bot.telemetry.goal, MissionGoal::Recover);
    assert_eq!(bot.telemetry.reason, Some("leaving a defended planet"));
    assert_eq!(bot.label(), "leaving a defended planet");
    assert!(
        bot.telemetry
            .events
            .iter()
            .any(|event| { event.kind == "pod_departure" && event.planet == Some(others[0]) })
    );
    // With the nearest planet defended too, it makes for the next.
    let (mut bot, mut o) = in_pod();
    defend(&mut o, below);
    defend(&mut o, others[0]);
    bot.intent(&o);
    assert_eq!(bot.pod_departure.map(|d| d.destination), Some(others[1]));
    // So it does with no point clear of the sun to come to the nearest.
    let (mut bot, mut o) = in_pod();
    defend(&mut o, below);
    let nearest = o
        .planets
        .iter()
        .find(|planet| planet.index == others[0])
        .unwrap();
    o.sun = Some(
        scenario_spacewars::surface_sortie::mission::MissionObstacle {
            position: nearest.motion.position,
            radius: nearest.radius,
        },
    );
    bot.intent(&o);
    assert_eq!(bot.pod_departure.map(|d| d.destination), Some(others[1]));
}

/// A pod leaves a defended planet only once it is at the planet, as near it
/// as a pod arriving is. Farther off, the planet nearest it can change as it
/// flies, so its recovery goes on.
#[test]
fn a_pod_leaves_a_defended_planet_only_once_it_is_at_the_planet() {
    let (mut bot, mut o) = in_pod();
    let below = o.local.combat.recovery.flight.pilot.planet.clone();
    defend(&mut o, below.index);
    let p = &mut o.local.combat.recovery.flight.pilot;
    let up = (p.ship.position - below.motion.position).normalized();
    p.ship.position = below.motion.position + up * (below.radius + 110.0);
    bot.intent(&o);
    assert!(bot.pod_departure.is_none());
    assert!(bot.recovery.is_some());
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.ship.position = below.motion.position + up * (below.radius + 100.0);
    next_tick(&mut o);
    bot.intent(&o);
    assert!(bot.pod_departure.is_some());
    assert!(bot.recovery.is_none());
}

/// A pod that departs on the tick its ship is lost ends the mission the
/// ship flew, as a recovery would: the pursuit and the destination.
#[test]
fn a_departure_that_begins_as_the_ship_is_lost_ends_its_mission() {
    let (mut bot, mut o) = in_pod();
    let below = o.local.combat.recovery.flight.pilot.planet.index;
    let others = others_by_clearance(&o);
    defend(&mut o, below);
    bot.telemetry.target = Some(others[1]);
    bot.telemetry.pursuit = Some(MissionPursuit {
        started_tick: 0,
        last_visible_tick: 0,
        reason: "opponent visible",
    });
    bot.intent(&o);
    assert!(bot.pod_departure.is_some());
    assert!(bot.telemetry.pursuit.is_none());
    assert_eq!(bot.telemetry.target, None);
    assert!(bot.telemetry.events.iter().any(|event| {
        event.kind == "pursuit_ended" && event.reason == Some("ship or surface recovery required")
    }));
}

/// A departing pod climbs away from a planet it is too low over for the
/// speed it closes on it, its destination too, braking while it closes, and
/// between two planets in a close pass it moves with neither and leaves the
/// gap sideways, on the side of their line it is on, rather than climbing
/// from one into the other.
#[test]
fn a_departing_pod_keeps_clear_of_every_planet() {
    use super::defended_recovery::departure_climb;
    let (_, mut o) = in_pod();
    let (a, b) = (o.planets[0].clone(), o.planets[1].clone());
    let place = |o: &mut MissionObservationV1, position: Vec2, velocity: Vec2| {
        let ship = &mut o.local.combat.recovery.flight.pilot.ship;
        ship.position = position;
        ship.velocity = velocity;
    };
    let up = Vec2::Y;
    // Far from every planet, nothing to climb from.
    place(&mut o, a.motion.position + up * 5000.0, Vec2::ZERO);
    assert_eq!(departure_climb(&o), None);
    // Low over a planet, it climbs at 18 against it.
    place(
        &mut o,
        a.motion.position + up * (a.radius + 30.0),
        a.motion.velocity,
    );
    let (climb, braking) = departure_climb(&o).unwrap();
    assert!(climb.distance_to(a.motion.velocity + up * 18.0) < 1e-3);
    assert!(!braking);
    // Higher, it climbs only while it closes on the planet too fast to stop
    // short of the band.
    let falling = |speed: f32| a.motion.velocity - up * speed;
    place(
        &mut o,
        a.motion.position + up * (a.radius + 100.0),
        falling(30.0),
    );
    assert_eq!(departure_climb(&o), None);
    place(
        &mut o,
        a.motion.position + up * (a.radius + 100.0),
        falling(40.0),
    );
    let (climb, braking) = departure_climb(&o).unwrap();
    assert!(climb.distance_to(a.motion.velocity + up * 18.0) < 1e-3);
    assert!(braking);
    // Between two planets closing on each other, it moves with neither, and
    // leaves the gap across their line.
    let gap = up * (a.radius + 30.0);
    let other = o
        .planets
        .iter_mut()
        .find(|planet| planet.index == b.index)
        .unwrap();
    other.motion.position = a.motion.position + gap * 2.0 + up * (b.radius - a.radius);
    other.motion.velocity = a.motion.velocity - up * 20.0;
    let between = a.motion.velocity - up * 10.0;
    for side in [-1.0, 0.0, 1.0] {
        place(
            &mut o,
            a.motion.position + gap + Vec2::X * side * 5.0,
            between,
        );
        let escape = departure_climb(&o).unwrap().0 - between;
        assert!(escape.dot(up).abs() < 0.5, "{side}: {escape:?}");
        assert!((escape.length() - 18.0).abs() < 1e-3, "{side}: {escape:?}");
        // Off the line, toward the side it is on.
        assert!(escape.x * side >= 0.0, "{side}: {escape:?}");
    }
}

/// A departing pod comes to its destination at a point `ENTRY_ALTITUDE`
/// above it that is clear of the margins of the other planets and the sun:
/// the point on the pod's side of the destination while that is clear, and
/// otherwise the clear one round the destination nearest the pod, so that
/// held there it is nearer the destination than any other planet. With no
/// point clear, it is the one on the pod's side.
#[test]
fn a_departing_pod_comes_to_its_destination_clear_of_other_bodies() {
    use super::defended_recovery::departure_entry;
    use super::transfer_approach::ENTRY_ALTITUDE;
    use scenario_spacewars::surface_sortie::mission::MissionObstacle;
    let (_, mut o) = in_pod();
    o.sun = None;
    let p = &o.local.combat.recovery.flight.pilot;
    let (pod, below) = (p.ship.position, p.planet.index);
    let destination = o
        .planets
        .iter()
        .find(|planet| planet.index != below)
        .unwrap()
        .clone();
    let center = destination.motion.position;
    let radial = (pod - center).normalized();
    let altitude = destination.radius + ENTRY_ALTITUDE;
    let facing = center + radial * altitude;
    let (entry, clear) = departure_entry(&o, &destination);
    assert!(clear && entry.distance_to(facing) < 1e-3, "{entry:?}");
    // Another planet beside that point moves it round the destination, clear
    // of the planet's margin, to the clear point nearest the pod.
    let third = o
        .planets
        .iter()
        .position(|planet| planet.index != below && planet.index != destination.index)
        .unwrap();
    let home = o.planets[third].motion.position;
    let radius = o.planets[third].radius;
    o.planets[third].motion.position = facing + radial * (radius + 50.0);
    let (entry, clear) = departure_entry(&o, &destination);
    let other = o.planets[third].motion.position;
    assert!(clear, "{entry:?}");
    assert!((entry.distance_to(center) - altitude).abs() < 1e-2);
    assert!(entry.distance_to(other) >= radius + 105.0 - 1e-3);
    for turn in 1..32 {
        let point =
            center + radial.rotate_radians(core::f32::consts::TAU * turn as f32 / 32.0) * altitude;
        if point.distance_to(other) >= radius + 105.0 {
            assert!(pod.distance_to(entry) <= pod.distance_to(point) + 1e-3);
        }
    }
    // So does the sun.
    o.planets[third].motion.position = home;
    o.sun = Some(MissionObstacle {
        position: facing + radial * 90.0,
        radius: 40.0,
    });
    let (entry, clear) = departure_entry(&o, &destination);
    assert!(clear, "{entry:?}");
    assert!(entry.distance_to(o.sun.unwrap().position) >= 40.0 + 110.0 - 1e-3);
    // With the sun round the whole destination, no point is clear.
    o.sun = Some(MissionObstacle {
        position: center,
        radius: destination.radius,
    });
    let (entry, clear) = departure_entry(&o, &destination);
    assert!(!clear && entry.distance_to(facing) < 1e-3, "{entry:?}");
}

/// A departing pod still low over a planet and closing on it climbs from it,
/// braking, before it routes for its destination.
#[test]
fn a_departing_pod_low_over_a_planet_climbs_before_it_routes() {
    let (mut bot, mut o) = in_pod();
    let below = o.local.combat.recovery.flight.pilot.planet.index;
    defend(&mut o, below);
    o.local.combat.recovery.flight.pilot.controls_armed = true;
    bot.intent(&o);
    assert!(bot.pod_departure.is_some());
    // At rest 30 over the planet it leaves, which closes on it at 5. The
    // route's guidance brakes only a pod faster than it asks for, so only
    // the climb brakes a pod at rest.
    let planet = o
        .planets
        .iter_mut()
        .find(|planet| planet.index == below)
        .unwrap();
    planet.motion.velocity = Vec2::Y * 5.0;
    let position = planet.motion.position + Vec2::Y * (planet.radius + 30.0);
    let ship = &mut o.local.combat.recovery.flight.pilot.ship;
    ship.position = position;
    ship.velocity = Vec2::ZERO;
    next_tick(&mut o);
    let controls = bot.intent(&o).flight.controls;
    assert!(bot.pod_departure.is_some());
    assert!(controls.brake_held);
}

/// A departing pod passes round a body in the body's own frame, as a ship's
/// transfer does, rather than carrying its destination's velocity round it.
#[test]
fn a_departing_pod_passes_round_a_body_in_its_frame() {
    let (mut bot, mut o) = in_pod();
    let below = o.local.combat.recovery.flight.pilot.planet.index;
    defend(&mut o, below);
    bot.intent(&o);
    let destination = bot.pod_departure.unwrap().destination;
    let velocity = |index: usize| {
        o.planets
            .iter()
            .find(|planet| planet.index == index)
            .unwrap()
            .motion
            .velocity
    };
    let passing = |obstacle| MissionAvoidance {
        obstacle,
        waypoint: Vec2::ZERO,
    };
    bot.telemetry.avoidance = Some(passing(MissionObstacleId::Sun));
    assert_eq!(bot.detour_velocity(&o, velocity(destination)), Vec2::ZERO);
    bot.telemetry.avoidance = Some(passing(MissionObstacleId::Planet(below)));
    assert_eq!(
        bot.detour_velocity(&o, velocity(destination)),
        velocity(below)
    );
}

#[test]
fn a_pod_over_a_planet_it_can_take_recovers_there() {
    let (mut bot, mut o) = in_pod();
    let nearest = others_by_clearance(&o)[0];
    defend(&mut o, nearest);
    bot.intent(&o);
    assert!(bot.pod_departure.is_none());
    assert!(bot.recovery.is_some());
}

/// A departure ends once the pod reaches the clear point where it comes to
/// its destination, slow against the destination and nearer it by 15 than
/// any other planet, with the pilot observing the destination, and a
/// recovery starts there.
#[test]
fn a_departure_ends_where_the_pod_arrives_and_a_recovery_starts_there() {
    use super::transfer_approach::ENTRY_ALTITUDE;
    use scenario_spacewars::surface_sortie::mission::MissionObstacle;
    let (mut bot, mut o) = in_pod();
    let below = o.local.combat.recovery.flight.pilot.planet.index;
    defend(&mut o, below);
    bot.intent(&o);
    let destination = bot.pod_departure.unwrap().destination;
    let planet = o
        .planets
        .iter()
        .find(|planet| planet.index == destination)
        .unwrap()
        .clone();
    let other = o
        .planets
        .iter()
        .position(|other| other.index != destination)
        .unwrap();
    let home = o.planets[other].motion.position;
    let entry = planet.motion.position + Vec2::Y * (planet.radius + ENTRY_ALTITUDE);
    let third = o
        .planets
        .iter()
        .find(|other| other.index != destination && other.index != below)
        .unwrap()
        .clone();
    let pod = entry + Vec2::Y * 12.0;
    let mut observing = |o: &mut MissionObservationV1,
                         position: Vec2,
                         velocity: Vec2,
                         observed: &PilotPlanetObservation| {
        let p = &mut o.local.combat.recovery.flight.pilot;
        p.ship.position = position;
        p.ship.velocity = planet.motion.velocity + velocity;
        p.planet = observed.clone();
        next_tick(o);
        bot.intent(o);
        bot.pod_departure.is_none()
    };
    // Within reach of it and slow, but while the pilot observes another
    // planet, where a recovery would work instead.
    assert!(!observing(&mut o, pod, Vec2::ZERO, &third));
    let mut at = |o: &mut MissionObservationV1, position: Vec2, velocity: Vec2| {
        observing(o, position, velocity, &planet)
    };
    // Too fast against the destination to hand over.
    assert!(!at(&mut o, entry, Vec2::X * 30.0));
    // Short of its entry.
    assert!(!at(&mut o, entry + Vec2::Y * 20.0, Vec2::ZERO));
    // Within reach of it, but beside another planet in a close pass, not
    // nearer the destination by 15.
    o.planets[other].motion.position = pod + Vec2::Y * (o.planets[other].radius + 108.0);
    assert!(!at(&mut o, pod, Vec2::ZERO));
    o.planets[other].motion.position = home;
    // At it, with the sun round the whole destination, so no point is clear.
    o.sun = Some(MissionObstacle {
        position: planet.motion.position,
        radius: planet.radius,
    });
    assert!(!at(&mut o, entry, Vec2::ZERO));
    o.sun = None;
    assert!(at(&mut o, pod, Vec2::ZERO));
    assert!(bot.telemetry.events.iter().any(|event| {
        event.kind == "pod_departure_ended"
            && event.planet == Some(destination)
            && event.reason == Some("arrived")
    }));
    assert!(bot.recovery.is_some());
}

/// A departure whose destination becomes defended ends. Nearest a defended
/// planet, the one it left or the destination, the pod leaves at once for the
/// next planet it can take, however far out it is. Nearest a planet it can
/// take, a recovery starts there instead.
#[test]
fn a_departure_turns_for_another_planet_once_its_destination_is_defended() {
    for case in 0..3 {
        let (mut bot, mut o) = in_pod();
        let below = o.local.combat.recovery.flight.pilot.planet.index;
        let others = others_by_clearance(&o);
        defend(&mut o, below);
        bot.intent(&o);
        assert_eq!(bot.pod_departure.map(|d| d.destination), Some(others[0]));
        // Still at the planet it left, out between that planet and the
        // destination, or out beyond the next planet.
        let nearest = [below, others[0], others[1]][case];
        if case > 0 {
            let planet = |index: usize| {
                let planet = o.planets.iter().find(|planet| planet.index == index);
                planet.unwrap().clone()
            };
            let (left, next) = (planet(below), planet(others[1]));
            let position = if case == 1 {
                (left.motion.position + planet(others[0]).motion.position) * 0.5
            } else {
                let out = (next.motion.position - left.motion.position).normalized();
                next.motion.position + out * (next.radius + 150.0)
            };
            let clearance = |planet: &PilotPlanetObservation| {
                position.distance_to(planet.motion.position) - planet.radius
            };
            let observed = planet(nearest);
            assert!(clearance(&observed) > 105.0, "{case}");
            assert!(o.planets.iter().all(|other| {
                other.index == nearest || clearance(other) > clearance(&observed) + 15.0
            }));
            let p = &mut o.local.combat.recovery.flight.pilot;
            p.ship.position = position;
            p.planet = observed;
        }
        defend(&mut o, others[0]);
        next_tick(&mut o);
        bot.intent(&o);
        assert!(bot.telemetry.events.iter().any(|event| {
            event.kind == "pod_departure_ended" && event.reason == Some("destination defended")
        }));
        if case < 2 {
            let destination = bot.pod_departure.map(|d| d.destination);
            assert_eq!(destination, Some(others[1]), "{case}");
        } else {
            assert_eq!(bot.pod_departure, None);
            assert!(bot.recovery.is_some());
        }
    }
}

#[test]
fn a_departure_gives_up_after_its_budget_and_tries_again_later() {
    use super::defended_recovery::{DEPARTURE_RETRY_TICKS, DEPARTURE_TICKS};
    let (mut bot, mut o) = in_pod();
    let below = o.local.combat.recovery.flight.pilot.planet.index;
    defend(&mut o, below);
    bot.intent(&o);
    let started = bot.pod_departure.unwrap().started_tick;
    let mut at = |bot: &mut MaterialMissionPilot, tick: u64| {
        o.local.combat.recovery.flight.pilot.tick = tick;
        bot.intent(&o);
        bot.pod_departure.is_some()
    };
    assert!(at(&mut bot, started + DEPARTURE_TICKS));
    assert!(!at(&mut bot, started + DEPARTURE_TICKS + 1));
    assert!(bot.telemetry.events.iter().any(|event| {
        event.kind == "pod_departure_ended" && event.reason == Some("departure exceeded its budget")
    }));
    // A recovery works where the pod is until the pilot tries again; fast
    // return must respect the retry cooldown instead of overriding it.
    assert!(bot.recovery.is_some());
    assert_eq!(bot.pod_survival.fast_return, None);
    assert!(
        bot.recovery
            .as_ref()
            .unwrap()
            .telemetry()
            .started_tick
            .is_some()
    );
    let given_up = started + DEPARTURE_TICKS + 1;
    assert!(!at(&mut bot, given_up + DEPARTURE_RETRY_TICKS - 1));
    assert_eq!(bot.pod_survival.fast_return, None);
    assert!(
        bot.recovery
            .as_ref()
            .unwrap()
            .telemetry()
            .started_tick
            .is_some()
    );
    assert!(at(&mut bot, given_up + DEPARTURE_RETRY_TICKS));
    assert!(bot.recovery.is_none());
}

#[test]
fn a_landed_pod_keeps_its_pilot_aboard_until_the_opposing_forces_leave() {
    use crate::recovery_task::{OPPOSED_CAPTURE_REASON, RecoveryGoal};
    // With every planet defended, the pod has nowhere to go.
    let (mut bot, mut o) = in_pod();
    for index in 0..o.planets.len() {
        defend(&mut o, index);
    }
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.controls_armed = true;
    p.queries_ready = true;
    p.landing.phase = LandingPhase::Landed;
    p.transfer = TransferResult::Ready;
    let intent = bot.intent(&o);
    assert!(bot.pod_departure.is_none());
    let task = bot.recovery.as_ref().unwrap().telemetry();
    assert_eq!(task.status, TaskStatus::Blocked);
    assert_eq!(task.reason, Some(OPPOSED_CAPTURE_REASON));
    assert!(!intent.flight.controls.interact_held);
    // While they stay, the recovery stays blocked rather than start over.
    let left = |bot: &MaterialMissionPilot| {
        bot.telemetry.events.iter().any(|event| {
            event.kind == "replan" && event.reason == Some("opposing surface forces left")
        })
    };
    for _ in 0..3 {
        next_tick(&mut o);
        bot.intent(&o);
    }
    assert!(!left(&bot));
    let task = bot.recovery.as_ref().unwrap().telemetry();
    assert_eq!(task.status, TaskStatus::Blocked);
    // Nor does it while an opposing pilot stays once the units have gone, as
    // in a match without them.
    for planet in o
        .planets
        .iter_mut()
        .chain([&mut o.local.combat.recovery.flight.pilot.planet])
    {
        let opposition = &mut planet.claim.as_mut().unwrap().opposition;
        opposition.ground_units = 0;
        opposition.pilots = 1;
    }
    next_tick(&mut o);
    bot.intent(&o);
    assert!(!left(&bot));
    assert!(bot.pod_departure.is_none());
    // Once every opposing force leaves, the recovery starts over and the
    // pilot gets out.
    for planet in o
        .planets
        .iter_mut()
        .chain([&mut o.local.combat.recovery.flight.pilot.planet])
    {
        planet.claim.as_mut().unwrap().opposition = Default::default();
    }
    next_tick(&mut o);
    let intent = bot.intent(&o);
    assert!(left(&bot));
    let task = bot.recovery.as_ref().unwrap().telemetry();
    assert_eq!(task.status, TaskStatus::Running);
    assert_eq!(task.goal, RecoveryGoal::ExitPod);
    assert!(intent.flight.controls.interact_held);
}

#[test]
fn a_pilot_on_foot_on_a_defended_planet_boards_its_pod_again() {
    use crate::recovery_task::RecoveryGoal;
    let (mut bot, mut o) = in_pod();
    let below = o.local.combat.recovery.flight.pilot.planet.index;
    defend(&mut o, below);
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.location = PilotLocation::OnFoot;
    p.controls_armed = true;
    p.queries_ready = true;
    p.balanced = true;
    p.transfer = TransferResult::Ready;
    let intent = bot.intent(&o);
    assert_eq!(
        bot.recovery.as_ref().unwrap().telemetry().goal,
        RecoveryGoal::Board
    );
    assert!(intent.flight.controls.interact_held);
}

/// A pilot partway through a crossing on a defended planet makes for its
/// pod's hatch from there too, so a crossing that fails blocks the recovery
/// as kept from its pod, to start over once the ground units leave.
#[test]
fn a_crossing_on_a_defended_planet_makes_for_the_pods_hatch() {
    use crate::ground_task::{GroundDestination, GroundNavigationTask};
    use crate::recovery_task::POD_HATCH_REASON;
    let (mut bot, mut o) = in_pod();
    let below = o.local.combat.recovery.flight.pilot.planet.index;
    defend(&mut o, below);
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.location = PilotLocation::OnFoot;
    p.controls_armed = true;
    p.queries_ready = true;
    p.balanced = true;
    p.transfer = TransferResult::Ready;
    let context = BrainReset {
        actor: p.owner,
        episode_seed: 42,
    };
    bot.intent(&o);
    // A crossing begun for the planet's flag before the units came, which
    // fails: with no spaceling observed, it can't go on.
    let crossing = GroundNavigationTask::settling_from_crossing(context, GroundDestination::Flag);
    bot.recovery.as_mut().unwrap().set_ground_task(crossing);
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.transfer = TransferResult::TooFar;
    p.actor = None;
    next_tick(&mut o);
    bot.intent(&o);
    let task = bot.recovery.as_ref().unwrap().telemetry();
    assert_eq!(
        task.ground.as_ref().map(|ground| ground.destination),
        Some(GroundDestination::Hatch)
    );
    assert_eq!(task.status, TaskStatus::Blocked);
    assert_eq!(task.reason, Some(POD_HATCH_REASON));
}

/// A pilot on foot that can't get back into its pod on a defended planet
/// blocks after 15 seconds without progress, and starts its recovery over
/// once the ground units leave, to take the planet after all.
#[test]
fn a_pilot_kept_from_its_pod_starts_over_once_the_ground_units_leave() {
    use crate::recovery_task::POD_HATCH_REASON;
    let (mut bot, mut o) = in_pod();
    let below = o.local.combat.recovery.flight.pilot.planet.index;
    defend(&mut o, below);
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.location = PilotLocation::OnFoot;
    p.controls_armed = true;
    p.queries_ready = true;
    p.balanced = true;
    p.transfer = TransferResult::Ready;
    let started = p.tick;
    let blocked = |bot: &MaterialMissionPilot| {
        bot.recovery.as_ref().unwrap().telemetry().reason == Some(POD_HATCH_REASON)
    };
    // The hatch is in reach, but in this observation the pod never takes
    // the pilot.
    bot.intent(&o);
    while !blocked(&bot) && o.local.combat.recovery.flight.pilot.tick < started + 1000 {
        next_tick(&mut o);
        bot.intent(&o);
    }
    assert_eq!(o.local.combat.recovery.flight.pilot.tick, started + 901);
    let left = |bot: &MaterialMissionPilot| {
        bot.telemetry.events.iter().any(|event| {
            event.kind == "replan" && event.reason == Some("opposing ground units left")
        })
    };
    next_tick(&mut o);
    bot.intent(&o);
    assert!(blocked(&bot) && !left(&bot));
    for planet in o
        .planets
        .iter_mut()
        .chain([&mut o.local.combat.recovery.flight.pilot.planet])
    {
        planet.claim.as_mut().unwrap().opposition = Default::default();
    }
    next_tick(&mut o);
    bot.intent(&o);
    assert!(left(&bot));
    assert!(!blocked(&bot));
}

/// A pilot on foot on a defended planet whose way back to its pod fails for
/// any reason blocks as kept from its pod, and starts its recovery over once
/// the ground units leave.
#[test]
fn a_pilot_whose_way_back_to_its_pod_fails_starts_over_once_the_ground_units_leave() {
    use crate::recovery_task::POD_HATCH_REASON;
    let (mut bot, mut o) = in_pod();
    let below = o.local.combat.recovery.flight.pilot.planet.index;
    defend(&mut o, below);
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.location = PilotLocation::OnFoot;
    p.controls_armed = true;
    p.queries_ready = true;
    p.balanced = true;
    p.transfer = TransferResult::TooFar;
    // With no spaceling observed to walk, the way to the hatch fails at once.
    p.actor = None;
    bot.intent(&o);
    let task = bot.recovery.as_ref().unwrap().telemetry();
    assert_eq!(task.status, TaskStatus::Blocked);
    assert_eq!(task.reason, Some(POD_HATCH_REASON));
    for planet in o
        .planets
        .iter_mut()
        .chain([&mut o.local.combat.recovery.flight.pilot.planet])
    {
        planet.claim.as_mut().unwrap().opposition = Default::default();
    }
    next_tick(&mut o);
    bot.intent(&o);
    assert!(bot.telemetry.events.iter().any(|event| {
        event.kind == "replan" && event.reason == Some("opposing ground units left")
    }));
}

/// A pilot on foot on a defended planet whose pod has come down on another
/// planet has no way back to it. That too blocks the recovery as kept from
/// its pod, rather than give the pod up as a recovery gives up a ship it
/// can't reach, since nothing replaces a pod.
#[test]
fn a_pilot_whose_pod_lies_on_another_planet_blocks_rather_than_give_it_up() {
    use crate::recovery_task::POD_HATCH_REASON;
    use scenario_spacewars::surface_sortie::pilot::PilotMotion;
    let (mut bot, mut o) = in_pod();
    let below = o.local.combat.recovery.flight.pilot.planet.index;
    let elsewhere = o
        .planets
        .iter()
        .find(|planet| planet.index != below)
        .unwrap()
        .index;
    defend(&mut o, below);
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.location = PilotLocation::OnFoot;
    p.controls_armed = true;
    p.queries_ready = true;
    p.balanced = true;
    p.transfer = TransferResult::TooFar;
    p.actor = Some(PilotMotion {
        position: p.ship.position,
        velocity: Vec2::ZERO,
        angle: 0.0,
        spin: 0.0,
    });
    p.supported_planet = Some(below);
    p.landing.phase = LandingPhase::Landed;
    p.landing.supported_feet = 2;
    p.landing.planet = Some(elsewhere);
    bot.intent(&o);
    let task = bot.recovery.as_ref().unwrap().telemetry();
    assert_eq!(task.status, TaskStatus::Blocked);
    assert_eq!(task.reason, Some(POD_HATCH_REASON));
}

/// Opposing ground units on the pilot's own planet don't keep it from its
/// claim, so its pod stays there, and once it lands the pilot gets out to
/// rebuild its ship.
#[test]
fn a_pod_on_its_own_defended_planet_stays_and_lets_its_pilot_out() {
    use crate::recovery_task::RecoveryGoal;
    let (mut bot, mut o) = in_pod();
    let p = &o.local.combat.recovery.flight.pilot;
    let (below, owner) = (p.planet.index, p.owner);
    defend(&mut o, below);
    let below_planet = &mut o.local.combat.recovery.flight.pilot.planet;
    for planet in o.planets.iter_mut().chain([below_planet]) {
        if planet.index == below {
            planet.claim.as_mut().unwrap().owner = Some(owner);
        }
    }
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.controls_armed = true;
    p.queries_ready = true;
    p.landing.phase = LandingPhase::Landed;
    p.transfer = TransferResult::Ready;
    let intent = bot.intent(&o);
    assert!(bot.pod_departure.is_none());
    let task = bot.recovery.as_ref().unwrap().telemetry();
    assert_eq!(task.status, TaskStatus::Running);
    assert_eq!(task.goal, RecoveryGoal::ExitPod);
    assert!(intent.flight.controls.interact_held);
}

/// A departing pod that lies on its side rights itself before it climbs,
/// with the short outward burn a recovery's stabilization makes: thrust and
/// brake held together.
#[test]
fn a_departing_pod_on_its_side_rights_itself_first() {
    use scenario_spacewars::surface_sortie::pod_righting::PodRightingObservation;
    let (mut bot, mut o) = in_pod();
    let below = o.local.combat.recovery.flight.pilot.planet.index;
    defend(&mut o, below);
    o.local.combat.recovery.flight.pilot.controls_armed = true;
    let climbing = bot.intent(&o).flight.controls;
    assert!(bot.pod_departure.is_some());
    assert!(!climbing.brake_held);
    o.local.combat.recovery.pod_righting = Some(PodRightingObservation {
        eligible: true,
        remaining_seconds: 0.0,
        lifts: 0,
        needs_release: false,
    });
    next_tick(&mut o);
    let righting = bot.intent(&o).flight.controls;
    assert!(bot.pod_departure.is_some());
    assert!(righting.primary_held && righting.brake_held);
}
