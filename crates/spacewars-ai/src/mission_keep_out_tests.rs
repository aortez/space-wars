//! Keeping out of the reach of the tanks that oppose a ship.
use super::*;
use crate::mission_policy::MissionPolicy;
use engine_common::{DirtMode, Scenario};
use scenario_spacewars::{
    guard_fixture::{GuardCase, GuardFixture},
    surface_sortie::{
        LandingPhase, SurfaceSortieScenario, mission::MissionObstacle, pilot::PilotLandingSite,
    },
};
use std::time::Duration;

/// The first seat's pilot in a normal match once its planet counts its
/// garrison's tank, aboard its ship and flying, with no sun to answer. Also
/// the garrison's planet.
pub(in crate::mission_pilot) fn beside_a_tank()
-> (MaterialMissionPilot, MissionObservationV1, usize) {
    let mut state = SurfaceSortieScenario::init_material_match(42);
    let garrison = state.garrison().unwrap().planet.unwrap();
    let mut o = loop {
        SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        let o = state.mission_observation(0, None);
        if o.tanks.iter().any(|tank| tank.planet == Some(garrison)) {
            break o;
        }
        assert!(o.local.combat.recovery.flight.pilot.tick < 600);
    };
    o.sun = None;
    o.local.sun = None;
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.tick = 100;
    p.controls_armed = true;
    p.queries_ready = true;
    p.landing.phase = LandingPhase::Flying;
    p.landing.supported_feet = 0;
    let [tank] = o.tanks[..] else {
        panic!("{:?}", o.tanks);
    };
    assert!(tank.hostile && tank.planet == Some(garrison));
    let context = BrainReset {
        actor: p.owner,
        episode_seed: 42,
    };
    let bot = MaterialMissionPilot::with_policy(context, Default::default(), MissionPolicy::Legacy);
    (bot, o, garrison)
}

/// The garrison's planet, and up from it at the tank.
fn garrison_planet(o: &MissionObservationV1, garrison: usize) -> (PilotPlanetObservation, Vec2) {
    let planet = o
        .planets
        .iter()
        .find(|p| p.index == garrison)
        .unwrap()
        .clone();
    let up = (o.tanks[0].mount - planet.motion.position).normalized();
    (planet, up)
}

/// Puts the ship `height` above the ground under the garrison's tank,
/// straight out from the planet over the tank's barrel, nose up, closing on
/// the barrel at `closing` against the planet's turning ground.
fn over_tank(o: &mut MissionObservationV1, garrison: usize, height: f32, closing: f32) {
    let (planet, up) = garrison_planet(o, garrison);
    let ground = planet.motion.position + up * planet.radius;
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.ship.position = ground + up * height;
    p.ship.velocity = planet.velocity_at(p.ship.position) - up * closing;
    p.ship.angle = libm::atan2f(-up.x, up.y);
    p.ship.spin = 0.0;
    p.planet = planet;
}

/// How high above the ground under it the garrison's tank holds its barrel.
fn barrel_height(o: &MissionObservationV1, garrison: usize) -> f32 {
    let (planet, _) = garrison_planet(o, garrison);
    o.tanks[0].mount.distance_to(planet.motion.position) - planet.radius
}

fn next_tick(o: &mut MissionObservationV1) {
    o.local.combat.recovery.flight.pilot.tick += 1;
}

fn leaving(bot: &MaterialMissionPilot) -> bool {
    bot.telemetry.reason == Some(LEAVING)
}

/// Two tank ids of a world with several tanks, for tests of more tanks than
/// a normal match holds.
fn two_ids() -> (TankId, TankId) {
    let fixture = GuardFixture::new(42, DirtMode::Round, GuardCase::Tank);
    let ids: Vec<_> = fixture.state.tank_ids().collect();
    let [first, second, ..] = ids[..] else {
        panic!("{ids:?}");
    };
    (first, second)
}

/// An attack on `tank` under way on the garrison's planet.
fn attacking(garrison: usize, tank: TankId) -> Assault {
    Assault {
        planet: garrison,
        tank,
        started_tick: 100,
        tick: 100,
        holding: false,
        last_visible_tick: 100,
        firing_ticks: 0,
        hull: 1.0,
    }
}

#[test]
fn a_ship_within_a_tanks_reach_leaves_it_first_and_until_it_is_clear() {
    let (mut bot, mut o, garrison) = beside_a_tank();
    let barrel = barrel_height(&o, garrison);
    let tank = o.tanks[0];
    over_tank(&mut o, garrison, barrel + KEEP_OUT - 30.0, 0.0);
    bot.goal(MissionGoal::Launch, 90);
    bot.intent(&o);
    assert!(leaving(&bot));
    assert_eq!(bot.leaving, Some(Leaving { tank: tank.id }));
    // A launch under way stays under way while its ship leaves, so that it
    // goes on out of a gap afterward.
    assert_eq!(
        (bot.telemetry.goal, bot.telemetry.goal_since),
        (MissionGoal::Launch, 90)
    );
    let event = bot.telemetry.events.last().unwrap();
    assert_eq!(
        (event.kind, event.planet),
        ("leaving_reach", Some(garrison))
    );
    // Its view says so, whatever its mission.
    let goal = bot.telemetry.goal;
    bot.telemetry.goal = MissionGoal::Capture;
    assert!(bot.label().ends_with(LEAVING), "{}", bot.label());
    bot.telemetry.goal = goal;
    // Out past KEEP_OUT, it goes on until it is clear, and once it is, it
    // flies as it would there.
    for (reach, still) in [
        (KEEP_OUT + 10.0, true),
        (CLEAR - 1.0, true),
        (CLEAR + 1.0, false),
        (KEEP_OUT + 10.0, false),
    ] {
        over_tank(&mut o, garrison, barrel + reach, 0.0);
        next_tick(&mut o);
        bot.intent(&o);
        assert_eq!(leaving(&bot), still, "{reach}");
        assert_eq!(bot.leaving.is_some(), still, "{reach}");
    }
    let events = bot.telemetry.events.iter();
    assert_eq!(events.filter(|e| e.kind == "leaving_reach").count(), 1);
}

#[test]
fn near_the_ground_a_ship_flies_on_as_it_would() {
    // Within the ground band, or above it but falling too fast to stop above
    // it, it leaves the climb to the flight it would fly anyway.
    for (height, falling, leaves) in [
        (GROUND_BAND - 10.0, 0.0, false),
        (GROUND_BAND + 10.0, 40.0, false),
        (GROUND_BAND + 10.0, 0.0, true),
    ] {
        let (mut bot, mut o, garrison) = beside_a_tank();
        over_tank(&mut o, garrison, height, falling);
        let ship = o.local.combat.recovery.flight.pilot.ship.position;
        assert!(ship.distance_to(o.tanks[0].mount) < KEEP_OUT);
        bot.intent(&o);
        assert_eq!(leaving(&bot), leaves, "{height} {falling}");
        assert_eq!(bot.leaving.is_some(), leaves, "{height} {falling}");
    }
    // A ship that comes down into the band while it leaves remembers that it
    // was leaving, and out of the band it goes on until it is clear.
    let (mut bot, mut o, garrison) = beside_a_tank();
    let barrel = barrel_height(&o, garrison);
    over_tank(&mut o, garrison, barrel + KEEP_OUT - 30.0, 0.0);
    bot.intent(&o);
    assert!(leaving(&bot));
    for (height, leaves) in [
        (GROUND_BAND - 10.0, false),
        (barrel + KEEP_OUT + 10.0, true),
    ] {
        over_tank(&mut o, garrison, height, 0.0);
        next_tick(&mut o);
        bot.intent(&o);
        assert_eq!(leaving(&bot), leaves, "{height}");
        assert!(bot.leaving.is_some(), "{height}");
    }
}

#[test]
fn a_ship_closing_fast_on_a_tank_leaves_before_it_comes_within_reach() {
    // From 50 beyond KEEP_OUT, closing at 40 brings it within KEEP_OUT
    // inside LOOKAHEAD.
    for (closing, leaves) in [(0.0, false), (40.0, true), (-40.0, false)] {
        let (mut bot, mut o, garrison) = beside_a_tank();
        let barrel = barrel_height(&o, garrison);
        over_tank(&mut o, garrison, barrel + KEEP_OUT + 50.0, closing);
        bot.intent(&o);
        assert_eq!(bot.leaving.is_some(), leaves, "{closing}");
    }
}

#[test]
fn a_ship_keeps_out_of_hostile_tanks_on_planets_but_not_of_the_tank_it_attacks() {
    let edits: [fn(&mut MissionTank); 2] = [|t| t.planet = None, |t| t.hostile = false];
    for edit in edits {
        let (mut bot, mut o, garrison) = beside_a_tank();
        let barrel = barrel_height(&o, garrison);
        over_tank(&mut o, garrison, barrel + 60.0, 0.0);
        edit(&mut o.tanks[0]);
        bot.intent(&o);
        assert!(!leaving(&bot));
        assert_eq!(bot.leaving, None);
    }
    let (mut bot, mut o, garrison) = beside_a_tank();
    let barrel = barrel_height(&o, garrison);
    over_tank(&mut o, garrison, barrel + 60.0, 0.0);
    bot.telemetry.assault = Some(attacking(garrison, o.tanks[0].id));
    assert_eq!(bot.keep_out_intent(&o), None);
    assert_eq!(bot.leaving, None);
}

#[test]
fn a_landing_in_hand_starts_its_times_again_as_its_ship_leaves() {
    let (mut bot, mut o, garrison) = beside_a_tank();
    let barrel = barrel_height(&o, garrison);
    over_tank(&mut o, garrison, barrel + KEEP_OUT - 30.0, 0.0);
    let tick = o.local.combat.recovery.flight.pilot.tick;
    let mut capture = bot.new_capture_task(&o);
    capture.base_mut().start_approach_progress(tick);
    bot.capture = Some(capture);
    assert!(bot.keep_out_intent(&o).is_some());
    assert!(!bot.capture.as_mut().unwrap().base_mut().timing_progress());
}

#[test]
fn of_several_tanks_a_ship_leaves_the_one_it_is_deepest_within_the_reach_of() {
    let (first, second) = two_ids();
    // Leaving one tank 10 within `CLEAR` of its barrel, a ship goes on
    // leaving it, though another's barrel is nearer, 5 within `KEEP_OUT`.
    let (mut bot, mut o, garrison) = beside_a_tank();
    let barrel = barrel_height(&o, garrison);
    let (_, up) = garrison_planet(&o, garrison);
    let side = Vec2::new(-up.y, up.x);
    over_tank(&mut o, garrison, barrel + CLEAR - 10.0, 0.0);
    let ship = o.local.combat.recovery.flight.pilot.ship.position;
    let mut other = o.tanks[0];
    o.tanks[0].id = first;
    other.id = second;
    other.mount = ship + side * (KEEP_OUT - 5.0);
    o.tanks.push(other);
    bot.leaving = Some(Leaving { tank: first });
    bot.intent(&o);
    assert!(leaving(&bot));
    assert_eq!(bot.leaving, Some(Leaving { tank: first }));
    // Attacking one tank, it leaves another's reach, though nearer the one
    // it attacks.
    let (mut bot, mut o, garrison) = beside_a_tank();
    over_tank(&mut o, garrison, barrel + 100.0, 0.0);
    let ship = o.local.combat.recovery.flight.pilot.ship.position;
    let mut other = o.tanks[0];
    o.tanks[0].id = first;
    other.id = second;
    other.mount = ship + side * (KEEP_OUT - 10.0);
    o.tanks.push(other);
    bot.telemetry.assault = Some(attacking(garrison, first));
    assert!(bot.keep_out_intent(&o).is_some());
    assert_eq!(bot.leaving, Some(Leaving { tank: second }));
}

#[test]
fn a_ship_leaving_a_tank_over_another_planet_never_closes_on_it() {
    let frame = Vec2::new(-8.0, 16.0);
    let away = Vec2::new(-1.0, 0.0);
    assert_eq!(
        leaving_velocity(away, frame, None, None),
        frame + away * LEAVING_SPEED
    );
    // Beside another planet, it leaves straight away and lifts from it.
    let lift = Vec2::Y;
    let leaving = leaving_velocity(away, frame, Some((lift, frame)), None) - frame;
    assert!(leaving.dot(away) > 0.9 * LEAVING_SPEED, "{leaving:?}");
    assert!(leaving.dot(lift) > 0.0, "{leaving:?}");
    // With that planet rising beneath it, it rises with the planet.
    let ground = frame + lift * 10.0;
    let leaving = leaving_velocity(away, frame, Some((lift, ground)), None);
    assert!((leaving - ground).dot(lift) >= 0.0, "{leaving:?}");
    assert!(
        (leaving - frame).dot(away) > 0.9 * LEAVING_SPEED,
        "{leaving:?}"
    );
    // Between the tank and another planet closing on the tank's, it leaves
    // sideways, never closing on the tank.
    let lift = -away;
    let ground = frame + lift * 26.0;
    let leaving = leaving_velocity(away, frame, Some((lift, ground)), None) - frame;
    assert!(leaving.dot(away) >= 0.0, "{leaving:?}");
    assert!(leaving.length() > 0.9 * LEAVING_SPEED, "{leaving:?}");
}

#[test]
fn a_ship_leaving_a_tank_beside_the_sun_moves_no_nearer_the_sun() {
    // With the sun on the side it would leave by, it slides round the sun
    // on that side, still leaving the tank.
    let frame = Vec2::new(-8.0, 16.0);
    let away = Vec2::new(0.8, 0.6);
    let sunward = Vec2::X;
    for below in [None, Some((Vec2::Y, frame))] {
        let leaving = leaving_velocity(away, frame, below, Some(sunward));
        assert!(leaving.dot(sunward) <= 1e-4, "{below:?} {leaving:?}");
        assert!((leaving - frame).dot(away) > 0.0, "{below:?} {leaving:?}");
        // What it may not move toward the sun goes to the side away from the
        // barrel.
        let straight = leaving_velocity(away, frame, below, None);
        assert!(
            (leaving - straight).dot(Vec2::Y) > 0.0,
            "{below:?} {leaving:?}"
        );
    }
    // With the sun straight beyond it from the barrel, it slides round the
    // sun at the speed it would leave by, never closing on the tank.
    let leaving = leaving_velocity(sunward, Vec2::ZERO, None, Some(sunward));
    assert!(leaving.dot(sunward).abs() <= 1e-4, "{leaving:?}");
    assert!(leaving.length() > 0.9 * LEAVING_SPEED, "{leaving:?}");
    // With the sun behind it, it leaves straight.
    assert_eq!(
        leaving_velocity(away, frame, None, Some(-sunward)),
        frame + away * LEAVING_SPEED
    );
}

#[test]
fn an_escape_from_the_sun_comes_first_and_beside_the_sun_a_ship_leaves_round_it() {
    let (mut bot, mut o, garrison) = beside_a_tank();
    let barrel = barrel_height(&o, garrison);
    let (_, up) = garrison_planet(&o, garrison);
    over_tank(&mut o, garrison, barrel + KEEP_OUT - 30.0, 0.0);
    let ship = o.local.combat.recovery.flight.pilot.ship.position;
    // A sun straight on from the barrel through the ship, `surface` from it.
    let sun = |surface: f32| MissionObstacle {
        position: ship + up * (40.0 + surface),
        radius: 40.0,
    };
    // In the sun's heat, the escape from it comes first.
    let mut hot = o.clone();
    hot.sun = Some(sun(20.0));
    let mut escaping = bot.clone();
    escaping.intent(&hot);
    assert_eq!(escaping.telemetry.goal, MissionGoal::AvoidSun);
    assert!(!leaving(&escaping));
    // Beside the sun, out of its heat, the ship steers otherwise than with no
    // sun, to slide round the sun, and farther off it steers as with none.
    let straight = bot.clone().intent(&o).flight.controls.horizontal;
    let mut beside = o.clone();
    beside.sun = Some(sun(SUN_BAND - 20.0));
    let mut round = bot.clone();
    let turned = round.intent(&beside).flight.controls.horizontal;
    assert!(leaving(&round));
    assert_ne!(round.telemetry.goal, MissionGoal::AvoidSun);
    assert!((turned - straight).abs() > 0.5, "{straight} {turned}");
    let mut far = o.clone();
    far.sun = Some(sun(SUN_BAND + 20.0));
    assert_eq!(bot.intent(&far).flight.controls.horizontal, straight);
}

#[test]
fn a_ship_lands_nowhere_a_tank_will_reach() {
    let (_, mut o, garrison) = beside_a_tank();
    let tank = o.tanks[0];
    // Sites out along one line from the barrel, each still against the tank
    // or closing on it.
    let sites: Vec<_> = [
        (SITE_REACH - 5.0, 0.0),
        (SITE_REACH + 5.0, 0.0),
        (SITE_REACH + 100.0, 10.0),
        (SITE_REACH + 200.0, 10.0),
    ]
    .into_iter()
    .enumerate()
    .map(|(bearing, (reach, closing))| {
        let position = tank.mount + Vec2::X * reach;
        PilotLandingSite {
            hatch_has_settling_margin: true,
            id: LandingSiteId {
                planet: garrison,
                bearing: bearing as u8,
            },
            revision: 0,
            local_position: Vec2::ZERO,
            position,
            normal: Vec2::X,
            velocity: tank.motion.velocity - Vec2::X * closing,
            vehicle_position: position,
            hatch_position: position,
            boarding_hatches: [None, None],
        }
    })
    .collect();
    o.local.combat.recovery.flight.pilot.sites = sites.clone();
    // The third closes 150 in SITE_HORIZON, and the fourth stays beyond.
    assert_eq!(
        guarded_sites(&o).collect::<Vec<_>>(),
        [sites[0].id, sites[2].id]
    );
    o.tanks[0].planet = None;
    assert_eq!(guarded_sites(&o).count(), 0);
}

#[test]
fn a_capture_lands_at_no_site_a_tank_will_reach() {
    let (_, normal, _) = beside_a_tank();
    let mut state = SurfaceSortieScenario::init_material_combat(42);
    SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
    let mut o = state.mission_observation(0, None);
    o.sun = None;
    o.local.sun = None;
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.controls_armed = true;
    // A tank's barrel stands out from the site farthest from the ship, so
    // that it guards that site and those nearest it.
    let ship = p.ship.position;
    let far = p
        .sites
        .iter()
        .max_by(|a, b| {
            let a = a.vehicle_position.distance_to(ship);
            a.total_cmp(&b.vehicle_position.distance_to(ship))
        })
        .copied()
        .unwrap();
    let mut tank = normal.tanks[0];
    tank.mount = far.vehicle_position + far.normal * (SITE_REACH - 10.0);
    tank.motion.velocity = far.velocity;
    o.tanks = vec![tank];
    let p = &o.local.combat.recovery.flight.pilot;
    assert!(ship.distance_to(tank.mount) > CLEAR);
    let guarded: Vec<_> = guarded_sites(&o).collect();
    assert!(
        !guarded.is_empty() && guarded.len() < p.sites.len(),
        "{} of {}",
        guarded.len(),
        p.sites.len()
    );
    let context = BrainReset {
        actor: p.owner,
        episode_seed: 42,
    };
    let mut bot =
        MaterialMissionPilot::with_policy(context, Default::default(), MissionPolicy::Legacy);
    bot.telemetry.target = Some(p.planet.index);
    bot.capture = Some(bot.new_capture_task(&o));
    bot.intent(&o);
    let t = bot.capture.as_ref().unwrap().telemetry();
    assert_eq!(t.acquisition.unwrap().checks.guarded, guarded.len());
    assert!(!guarded.contains(&t.site.unwrap()));
}

#[test]
fn a_route_goes_round_a_tanks_reach() {
    let (mut bot, mut o, _) = beside_a_tank();
    o.planets.clear();
    let id = o.tanks[0].id;
    let mount = Vec2::new(500.0, 0.0);
    o.tanks[0].mount = mount;
    o.local.combat.recovery.flight.pilot.ship.position = Vec2::ZERO;
    let entry = Vec2::new(1000.0, 0.0);
    let waypoint = bot.route_waypoint(&o, entry, None);
    let avoidance = bot.telemetry.avoidance.unwrap();
    assert_eq!(avoidance.obstacle, MissionObstacleId::Tank(id));
    assert_eq!(avoidance.waypoint, waypoint);
    let clearance = crate::landing_safety::distance_to_segment(mount, Vec2::ZERO, waypoint);
    assert!(clearance > KEEP_OUT, "{waypoint:?}");
    assert!(waypoint.distance_to(mount) > CLEAR, "{waypoint:?}");
    // On a journey, the detour moves with the tank, as one round a planet
    // moves with the planet.
    o.tanks[0].motion.velocity = Vec2::new(3.0, -4.0);
    bot.telemetry.goal = MissionGoal::Transfer;
    let detour = bot.detour_velocity(&o, Vec2::ZERO);
    assert_eq!(detour, o.tanks[0].motion.velocity);
    // An attack's travel goes straight toward the tank it attacks, from which
    // the attack keeps its own distance.
    bot.telemetry.assault = Some(attacking(o.tanks[0].planet.unwrap(), id));
    assert_eq!(bot.route_waypoint(&o, entry, None), entry);
    assert_eq!(bot.telemetry.avoidance, None);
    bot.telemetry.assault = None;
    o.tanks[0].planet = None;
    assert_eq!(bot.route_waypoint(&o, entry, None), entry);
    assert_eq!(bot.telemetry.avoidance, None);
}

#[test]
fn no_pursuit_follows_an_opponent_into_a_tanks_reach() {
    let (mut bot, mut o, garrison) = beside_a_tank();
    let barrel = barrel_height(&o, garrison);
    over_tank(&mut o, garrison, barrel + CLEAR + 200.0, 0.0);
    let (_, up) = garrison_planet(&o, garrison);
    let mount = o.tanks[0].mount;
    let tank = o.tanks[0].motion.velocity;
    // A weakened opponent in sight straight above the barrel, `reach` from
    // it and 360 less that from the ship, rising from it at `rising`.
    let place = |o: &mut MissionObservationV1, reach: f32, rising: f32| {
        let target = o.local.combat.target.as_mut().unwrap();
        target.motion.position = mount + up * reach;
        target.motion.velocity = tank + up * rising;
        target.visible = true;
        target.health_fraction = 0.3;
    };
    // No chase starts toward one near the barrel, or on its way there.
    for (reach, rising) in [
        (KEEP_OUT - 20.0, 0.0),
        (CHASE_CLEAR - 5.0, 0.0),
        (CHASE_CLEAR + 20.0, -20.0),
    ] {
        place(&mut o, reach, rising);
        assert!(!bot.pursuit_opportunity(&o, false), "{reach} {rising}");
        assert_eq!(bot.telemetry.pursuit, None);
    }
    place(&mut o, CHASE_CLEAR + 20.0, 20.0);
    assert!(bot.pursuit_opportunity(&o, false));
    assert!(bot.telemetry.pursuit.is_some());
    // The chase goes on while a hunt could still hand the ship to combat,
    // but not once combat has been held back, as it then is till the line
    // keeps `CHASE_CLEAR`.
    place(&mut o, CLEAR + 5.0, 0.0);
    next_tick(&mut o);
    let tick = o.local.combat.recovery.flight.pilot.tick;
    let mut held = bot.clone();
    let mut lapsed = bot.clone();
    assert!(bot.pursuit_opportunity(&o, false));
    held.combat_withheld = Some(tick - 1);
    assert!(!held.pursuit_opportunity(&o, false));
    // A hold lapses unless the line is checked again the next tick.
    lapsed.combat_withheld = Some(tick - 2);
    assert!(lapsed.pursuit_opportunity(&o, false));
    place(&mut o, CLEAR - 5.0, 0.0);
    next_tick(&mut o);
    assert!(!bot.pursuit_opportunity(&o, false));
    assert_eq!(bot.telemetry.pursuit, None);
    let event = bot.telemetry.events.last().unwrap();
    assert_eq!(
        (event.kind, event.reason),
        ("pursuit_ended", Some("opponent within a tank's reach"))
    );
}

#[test]
fn a_chase_that_has_to_leave_a_tanks_reach_ends_and_waits_to_start_again() {
    let (mut bot, mut o, garrison) = beside_a_tank();
    let barrel = barrel_height(&o, garrison);
    over_tank(&mut o, garrison, barrel + CLEAR + 200.0, 0.0);
    let (_, up) = garrison_planet(&o, garrison);
    let mount = o.tanks[0].mount;
    let target = o.local.combat.target.as_mut().unwrap();
    target.motion.position = mount + up * (CLEAR + 100.0);
    target.visible = true;
    target.health_fraction = 0.3;
    assert!(bot.pursuit_opportunity(&o, false));
    // The chase brings the ship within the tank's reach.
    over_tank(&mut o, garrison, barrel + KEEP_OUT - 30.0, 0.0);
    next_tick(&mut o);
    bot.intent(&o);
    assert!(leaving(&bot));
    assert_eq!(bot.telemetry.pursuit, None);
    let tick = o.local.combat.recovery.flight.pilot.tick;
    assert_eq!(bot.next_pursuit_tick, tick + PURSUIT_RETRY_TICKS);
    let event = bot
        .telemetry
        .events
        .iter()
        .find(|e| e.kind == "pursuit_ended")
        .unwrap();
    assert_eq!((event.tick, event.reason), (tick, Some(LEAVING)));
}

#[test]
fn a_hunt_waits_beside_a_tanks_reach_for_an_opponent_within_it() {
    let (mut bot, mut o, garrison) = beside_a_tank();
    let barrel = barrel_height(&o, garrison);
    let (planet, up) = garrison_planet(&o, garrison);
    let mount = o.tanks[0].mount;
    // The ship 230 above an opponent in sight 100 above the barrel, both
    // straight out from the planet over the tank.
    over_tank(&mut o, garrison, barrel + 330.0, 0.0);
    let opponent = mount + up * 100.0;
    let velocity = planet.velocity_at(opponent);
    let target = o.local.combat.target.as_mut().unwrap();
    target.motion.position = opponent;
    target.motion.velocity = velocity;
    target.visible = true;
    target.ground_occluded = false;
    let seen = o.opponent.as_mut().expect("the opponent");
    seen.motion.position = opponent;
    seen.motion.velocity = velocity;
    // With no tank, combat takes the ship at the opponent.
    let mut open = o.clone();
    open.tanks.clear();
    let mut hunter = bot.clone();
    hunter.hunt(&open);
    assert!(hunter.telemetry.combat.is_some());
    // With the tank there, the ship flies to wait beside its reach, on a
    // route that needn't go round it.
    bot.hunt(&o);
    assert_eq!(bot.telemetry.goal, MissionGoal::Hunt);
    assert_eq!(bot.telemetry.combat, None);
    assert!(
        bot.telemetry
            .avoidance
            .is_none_or(|a| !matches!(a.obstacle, MissionObstacleId::Tank(_))),
        "{:?}",
        bot.telemetry.avoidance
    );
}

#[test]
fn a_ship_waiting_to_retry_a_landing_follows_no_opponent_into_a_tanks_reach() {
    let (mut bot, mut o, garrison) = beside_a_tank();
    let barrel = barrel_height(&o, garrison);
    let (planet, up) = garrison_planet(&o, garrison);
    let mount = o.tanks[0].mount;
    // The ship 230 above an opponent in sight 100 above the barrel, with
    // every planet it could take held back for now and no attack to start.
    over_tank(&mut o, garrison, barrel + 330.0, 0.0);
    let opponent = mount + up * 100.0;
    let velocity = planet.velocity_at(opponent);
    let target = o.local.combat.target.as_mut().unwrap();
    target.motion.position = opponent;
    target.motion.velocity = velocity;
    target.visible = true;
    target.ground_occluded = false;
    let tick = o.local.combat.recovery.flight.pilot.tick;
    bot.telemetry.target = None;
    bot.next_assault_tick = tick + 60 * 60;
    bot.next_pursuit_tick = tick + 60 * 60;
    bot.deferred = o
        .planets
        .iter()
        .map(|planet| (planet.index, tick + 60 * 60))
        .collect();
    let waiting = Some("waiting before another landing attempt");
    // With no tank, combat takes the ship at the opponent.
    let mut open = o.clone();
    open.tanks.clear();
    let mut fighter = bot.clone();
    fighter.intent(&open);
    assert_eq!(fighter.telemetry.reason, waiting);
    assert_eq!(fighter.patrol.telemetry().goal, "engage ship");
    // With the tank there, it waits as with no opponent in sight.
    bot.intent(&o);
    assert_eq!(bot.telemetry.reason, waiting);
    assert_eq!(bot.patrol.telemetry().goal, "patrol / opponent recovering");
    // Having waited so, it fights again only once the line to the opponent
    // keeps `LINE_HYSTERESIS` more than combat needs at first.
    let rise = |o: &mut MissionObservationV1, reach: f32| {
        o.local.combat.target.as_mut().unwrap().motion.position = mount + up * reach;
        next_tick(o);
    };
    rise(&mut o, CLEAR + 5.0);
    fighter.intent(&o);
    assert_eq!(fighter.patrol.telemetry().goal, "engage ship");
    bot.intent(&o);
    assert_eq!(bot.patrol.telemetry().goal, "patrol / opponent recovering");
    rise(&mut o, CLEAR + LINE_HYSTERESIS + 5.0);
    bot.intent(&o);
    assert_eq!(bot.patrol.telemetry().goal, "engage ship");
}

/// Makes the planets still and sets another planet's ground 40 from the
/// garrison's, across from the garrison's center along its up at the tank
/// turned by `skew` sideways, so that the tank stands off the line between
/// the centers. The ship is to launch from the other planet. Returns the
/// bearing of the other planet from the garrison's.
fn across_a_gap(o: &mut MissionObservationV1, garrison: usize, skew: f32) -> Vec2 {
    let (tank_planet, up) = garrison_planet(o, garrison);
    let bearing = (up + Vec2::new(-up.y, up.x) * skew).normalized();
    let index = o
        .planets
        .iter()
        .find(|q| q.index != garrison)
        .unwrap()
        .index;
    let p = &mut o.local.combat.recovery.flight.pilot;
    for planet in o.planets.iter_mut() {
        planet.motion.velocity = Vec2::ZERO;
        planet.motion.spin = 0.0;
        if planet.index == index {
            planet.motion.position =
                tank_planet.motion.position + bearing * (tank_planet.radius + 40.0 + planet.radius);
            p.planet = planet.clone();
        }
    }
    p.ship.velocity = Vec2::ZERO;
    bearing
}

#[test]
fn a_launch_beside_a_tank_climbs_out_of_the_gap_on_the_side_away_from_it() {
    for skew in [0.3, -0.3] {
        let (mut bot, mut o, garrison) = beside_a_tank();
        let bearing = across_a_gap(&mut o, garrison, skew);
        let (tank_planet, _) = garrison_planet(&o, garrison);
        // Off the ground in the middle of the gap, on the line between the
        // centers, where a launch has turned out of the gap.
        let ship = tank_planet.motion.position + bearing * (tank_planet.radius + 20.0);
        o.local.combat.recovery.flight.pilot.ship.position = ship;
        let mut unturned = bot.clone();
        let climb = bot.launch_velocity(&o);
        assert!((climb.length() - 18.0).abs() < 1e-2, "{skew} {climb:?}");
        assert!(climb.dot(bearing).abs() < 1e-2, "{skew} {climb:?}");
        assert!(climb.dot(o.tanks[0].mount - ship) < 0.0, "{skew} {climb:?}");
        // With no tank there, a launch climbs straight up from its planet,
        // here toward the other.
        o.tanks.clear();
        assert!((unturned.launch_velocity(&o) + bearing * 18.0).length() < 1e-3);
    }
}

#[test]
fn a_launch_beside_a_tank_lifts_off_straight_up_and_turns_as_it_rises() {
    let (mut bot, mut o, garrison) = beside_a_tank();
    let bearing = across_a_gap(&mut o, garrison, 0.3);
    let mount = o.tanks[0].mount;
    // Standing on the other planet's ground, 35 from the garrison's.
    let p = &mut o.local.combat.recovery.flight.pilot;
    let ship = p.planet.motion.position - bearing * (p.planet.radius + 5.0);
    p.ship.position = ship;
    p.landing.supported_feet = 2;
    assert!((bot.launch_velocity(&o) + bearing * 18.0).length() < 1e-3);
    // Off the ground, a quarter of the way to the middle of the gap, it has
    // turned a quarter of the way out of the gap, away from the barrel.
    o.local.combat.recovery.flight.pilot.landing.supported_feet = 0;
    let climb = bot.launch_velocity(&o);
    let rising = climb.dot(-bearing);
    let across = climb + bearing * rising;
    assert!((rising - 13.5).abs() < 1e-2, "{climb:?}");
    assert!((across.length() - 4.5).abs() < 1e-2, "{climb:?}");
    assert!(across.dot(mount - ship) < 0.0, "{climb:?}");
}

#[test]
fn a_launch_that_has_turned_out_of_a_gap_goes_on_out_of_it() {
    let (mut bot, mut o, garrison) = beside_a_tank();
    let bearing = across_a_gap(&mut o, garrison, 0.3);
    let (tank_planet, _) = garrison_planet(&o, garrison);
    let ship = tank_planet.motion.position + bearing * (tank_planet.radius + 20.0);
    o.local.combat.recovery.flight.pilot.ship.position = ship;
    bot.goal(
        MissionGoal::Launch,
        o.local.combat.recovery.flight.pilot.tick,
    );
    bot.launch_velocity(&o);
    // Later in the same launch, after ticks spent leaving a tank's reach, it
    // goes on out of the gap, though its climb straight up no longer passes
    // a tank's reach.
    o.tanks.clear();
    for _ in 0..30 {
        next_tick(&mut o);
    }
    let climb = bot.launch_velocity(&o);
    assert!((climb.length() - 18.0).abs() < 1e-2, "{climb:?}");
    assert!(climb.dot(bearing).abs() < 1e-2, "{climb:?}");
    // A new launch climbs straight up.
    let tick = o.local.combat.recovery.flight.pilot.tick;
    bot.goal(MissionGoal::Transfer, tick);
    bot.goal(MissionGoal::Launch, tick);
    assert!((bot.launch_velocity(&o) + bearing * 18.0).length() < 1e-3);
}

#[test]
fn a_launch_goes_back_across_a_gap_from_well_within_it_to_keep_off_a_tank() {
    let (_, mut o, _) = beside_a_tank();
    let ship = o.local.combat.recovery.flight.pilot.ship.position;
    // The ship in a gap, right of the line between the centers of the planet
    // below it and the one above it, which lie 143 degrees apart as seen
    // from it, about to climb out of the gap to the right, past a barrel.
    let up = Vec2::new(1.0, 3.0).normalized();
    let across = Vec2::new(1.0, -3.0).normalized();
    let out = (up + across).normalized();
    o.tanks[0].mount = ship + out * 60.0 + Vec2::Y * 20.0;
    // It goes back the way it came.
    assert_eq!(gap_side(&o, ship, up, across, out), -out);
    let mut no_tank = o.clone();
    no_tank.tanks.clear();
    assert_eq!(gap_side(&no_tank, ship, up, across, out), out);
    // Farther round the planets, their centers 127 degrees apart as seen from
    // it, it keeps its way out, since going back would sink it too low to
    // leave the tank's reach.
    let up = Vec2::new(1.0, 2.0).normalized();
    let across = Vec2::new(1.0, -2.0).normalized();
    assert_eq!(gap_side(&o, ship, up, across, out), out);
    // So it does above the gap, both planets below it, where the way back
    // would lead down into the gap.
    let up = Vec2::new(-1.0, 4.0).normalized();
    let across = Vec2::new(1.0, 4.0).normalized();
    let out = (up + across).normalized();
    o.tanks[0].mount = ship + out * 60.0 + Vec2::X * 20.0;
    assert_eq!(gap_side(&o, ship, up, across, out), out);
}

#[test]
fn only_a_launch_goes_back_across_a_gap_away_from_a_tank() {
    let mut back = 0;
    for skew in [0.3, -0.3] {
        let (mut bot, mut o, garrison) = beside_a_tank();
        let bearing = across_a_gap(&mut o, garrison, skew);
        let (tank_planet, _) = garrison_planet(&o, garrison);
        let ship = tank_planet.motion.position + bearing * (tank_planet.radius + 20.0);
        o.local.combat.recovery.flight.pilot.ship.position = ship;
        let index = o.local.combat.recovery.flight.pilot.planet.index;
        // A chase's climb, and the climb a learned host is given, go out of
        // the gap their usual way past the tank, having no lift-off to hold
        // the ship off the ground as it goes back.
        let mut no_tank = o.clone();
        no_tank.tanks.clear();
        let chase = bot.pursuit_climb_velocity(&o, index);
        assert_eq!(chase, bot.pursuit_climb_velocity(&no_tank, index));
        assert_eq!(
            bot.climb_direction(&o, index),
            bot.climb_direction(&no_tank, index)
        );
        if (bot.launch_velocity(&o) + chase).length() < 1e-3 {
            back += 1;
        }
    }
    // A launch from the middle of the gap goes back on the side where the
    // chase's climb would pass the barrel.
    assert_eq!(back, 1);
}

#[test]
fn no_entry_within_a_tanks_reach_is_clear() {
    let (_, mut o, garrison) = beside_a_tank();
    let (_, up) = garrison_planet(&o, garrison);
    let mount = o.tanks[0].mount;
    let near = mount + up * (CLEAR - 10.0);
    let far = mount + up * (CLEAR + 10.0);
    assert!(!transfer_approach::clear_entry(&o, garrison, near));
    assert!(transfer_approach::clear_entry(&o, garrison, far));
    o.tanks.clear();
    assert!(transfer_approach::clear_entry(&o, garrison, near));
}

#[test]
fn a_launch_in_a_narrow_gap_beside_a_tank_climbs_out_without_stalling_or_touching_back_down() {
    for (r_tank, r_launch, single_planet_gravity) in [
        (50.0_f32, 50.0_f32, false),
        (25.0, 100.0, false),
        (25.0, 100.0, true),
    ] {
        for gap in [15.0_f32, 18.0, 20.0, 25.0, 30.0] {
            let (mut bot, mut o, garrison) = beside_a_tank();
            let (tank_planet, tank_up) = garrison_planet(&o, garrison);
            let bearing = (tank_up + Vec2::new(-tank_up.y, tank_up.x) * 0.25).normalized();
            let launch_idx = o
                .planets
                .iter()
                .find(|p| p.index != garrison)
                .unwrap()
                .index;
            let launch_center = tank_planet.motion.position + bearing * (r_tank + gap + r_launch);
            for planet in o.planets.iter_mut() {
                planet.motion.velocity = Vec2::ZERO;
                planet.motion.spin = 0.0;
                if planet.index == garrison {
                    planet.radius = r_tank;
                } else if planet.index == launch_idx {
                    planet.motion.position = launch_center;
                    planet.radius = r_launch;
                    if let Some(claim) = planet.claim.as_mut() {
                        claim.owner = Some(PlayerId::PLAYER_1);
                    }
                } else {
                    planet.motion.position =
                        tank_planet.motion.position + Vec2::new(-bearing.y, bearing.x) * 500.0;
                    if let Some(claim) = planet.claim.as_mut() {
                        claim.owner = None;
                    }
                }
            }
            let up = -bearing;
            let p_tank = o
                .planets
                .iter()
                .find(|p| p.index == garrison)
                .unwrap()
                .clone();
            let p_launch = o
                .planets
                .iter()
                .find(|p| p.index == launch_idx)
                .unwrap()
                .clone();
            let mut pos = launch_center + up * (r_launch + 5.0);
            let mut vel = Vec2::ZERO;
            let mut angle = libm::atan2f(-up.x, up.y);
            let mut spin = 0.0_f32;
            let mut prev_feet = 2;
            let mut liftoffs = 0;
            let mut touchdowns = 0;
            let mut min_other = f32::INFINITY;
            let dt = 1.0_f32 / 60.0;
            let tangent = Vec2::new(-up.y, up.x);
            let start = pos;
            for step in 0..300_u64 {
                let alt = pos.distance_to(launch_center) - r_launch;
                let other = pos.distance_to(tank_planet.motion.position) - r_tank;
                min_other = min_other.min(other);
                let feet = if alt <= 5.01 && vel.dot(up) <= 0.1 {
                    2
                } else {
                    0
                };
                if prev_feet > 0 && feet == 0 {
                    liftoffs += 1;
                } else if prev_feet == 0 && feet > 0 && liftoffs > 0 {
                    touchdowns += 1;
                }
                prev_feet = feet;
                let to_launch = launch_center - pos;
                let to_tank = tank_planet.motion.position - pos;
                let g = to_launch.normalized() * (18.0 * (r_launch / to_launch.length()).powi(2))
                    + if single_planet_gravity {
                        Vec2::ZERO
                    } else {
                        to_tank.normalized() * (18.0 * (r_tank / to_tank.length()).powi(2))
                    };
                {
                    let p = &mut o.local.combat.recovery.flight.pilot;
                    p.tick = 100 + step;
                    p.ship.position = pos;
                    p.ship.velocity = vel;
                    p.ship.angle = angle;
                    p.ship.spin = spin;
                    p.gravity = g;
                    p.landing.supported_feet = feet;
                    p.landing.phase = if feet > 0 {
                        LandingPhase::Landed
                    } else {
                        LandingPhase::Flying
                    };
                    p.planet = if other < alt {
                        p_tank.clone()
                    } else {
                        p_launch.clone()
                    };
                }
                let intent = bot.intent(&o);
                let controls = intent.flight.controls;
                let target_spin = -controls.horizontal.clamp(-1.0, 1.0) * 1.8;
                spin += (target_spin - spin).clamp(-6.0 * dt, 6.0 * dt);
                angle += spin * dt;
                let nose = Vec2::Y.rotate_radians(angle);
                let thrust = if controls.primary_held {
                    nose * 45.0
                } else {
                    Vec2::ZERO
                };
                let brake = if controls.brake_held {
                    -vel.normalized() * (vel.length() * 4.0).min(40.0)
                } else {
                    Vec2::ZERO
                };
                vel += (g + thrust + brake) * dt;
                pos += vel * dt;
                if pos.distance_to(launch_center) - r_launch < 5.0 {
                    let n = (pos - launch_center).normalized();
                    pos = launch_center + n * (r_launch + 5.0);
                    if vel.dot(n) < 0.0 {
                        vel -= n * vel.dot(n);
                    }
                }
            }
            let lateral = (pos - start).dot(tangent).abs();
            assert_eq!(
                (liftoffs, touchdowns),
                (1, 0),
                "gap={gap} r_tank={r_tank} r_launch={r_launch} single={single_planet_gravity}"
            );
            assert!(
                min_other > 4.0,
                "gap={gap} approached opposite planet: min_other={min_other}"
            );
            assert!(
                lateral > 45.0,
                "gap={gap} failed to clear gap: lateral={lateral}"
            );
        }
    }
}
