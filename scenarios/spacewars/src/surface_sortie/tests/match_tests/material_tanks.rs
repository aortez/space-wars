//! Supplied rounds, the laser and contacts against tanks, and what a failed
//! tank leaves (#238): in the rounds' fixture, where a ship's hull fails on the
//! fourth round, and on a material planet.
use super::*;
use crate::{
    Allegiance,
    tanks::{TANK_HEALTH, TankCommand, TankDamage, TankDamageCause, TankId, TankLoss},
};
use engine_rapier::{
    rover::{RoverSpawnPose, RoverSpec},
    world::RayCastOptions,
};

const GOVERNMENT: Allegiance = Allegiance::INITIAL_GOVERNMENT;
const FIRST_SEAT: Allegiance = Allegiance::Player(PlayerId::PLAYER_1);

/// A government tank at rest and upright where the rounds' fixture puts its
/// target, 200 units over the first planet with gravity off, and seat 0's
/// ship 40 units off, facing it. Seat 1's ship waits behind the attack.
fn fixture() -> (SurfaceSortieState, TankId) {
    fixture_for(GOVERNMENT, 40.0)
}

fn fixture_for(side: Allegiance, distance: f32) -> (SurfaceSortieState, TankId) {
    let mut state = round();
    weightless(&mut state);
    let center = state.world.planets[0].position + Vec2::Y * 200.0;
    let shooter = &mut state.world.ships[0];
    shooter.position = center - Vec2::X * distance - SHIP_PIVOT;
    shooter.velocity = Vec2::ZERO;
    shooter.omega = 0.0;
    shooter.direction = Vec2::X;
    shooter.rotation_radians = rotation_for_direction(Vec2::X);
    let behind = shooter.position + Vec2::Y * 60.0;
    let ship = &mut state.world.ships[1];
    ship.position = behind;
    ship.velocity = Vec2::ZERO;
    ship.omega = 0.0;
    let spec = physics::tank_spec();
    let tank = state
        .world
        .physics
        .tanks
        .insert(
            &mut state.world.physics.world,
            RoverSpawnPose {
                // The chassis's center is where the target's would be.
                wheel_center: center
                    - Vec2::Y * (spec.suspension_rest_length - spec.suspension_anchor_height),
                up_angle: core::f32::consts::FRAC_PI_2,
            },
            spec,
            side,
        )
        .expect("room for the tank");
    state.world.physics.material_queries_dirty = true;
    idle(&mut state, 1);
    assert_eq!(health(&state, tank), TANK_HEALTH);
    (state, tank)
}

/// What is left of `tank`'s armor: none once it is destroyed.
fn health(state: &SurfaceSortieState, tank: TankId) -> f32 {
    state
        .world
        .tank_snapshot(tank)
        .map_or(0.0, |tank| tank.health)
}

/// The last hit that cost `tank` health. Its loss keeps it in the step that
/// destroys it.
fn last_damage(state: &SurfaceSortieState, tank: TankId) -> Option<TankDamage> {
    match state.world.tank_snapshot(tank) {
        Some(snapshot) => snapshot.last_damage,
        None => state
            .world
            .tank_losses
            .iter()
            .find(|loss| loss.id == tank)
            .map(|loss| loss.damage),
    }
}

/// A round from 8 units off the tank's center of mass, closing at 300, that
/// seat `owner` fired, or no seat did.
fn launch_round(state: &mut SurfaceSortieState, owner: Option<usize>) {
    let chassis = state.world.physics.tanks.bodies()[0];
    let world = &state.world.physics.world;
    let center = world.center_of_mass(chassis).unwrap();
    let velocity = world.motion(chassis).unwrap().linear_velocity;
    let mut shell = DebrisState::new_shell(
        owner.unwrap_or(0),
        state.world.tick,
        center - Vec2::X * 8.0,
        velocity + Vec2::X * 300.0,
        0.0,
    );
    shell.owner_id = owner;
    shell.inertial_mass = Some(weapons::ROUND_MASS);
    state.world.debris.push(shell);
}

#[test]
fn the_round_and_blast_that_break_the_tank_only_charge_its_armor() {
    let (mut state, tank) = fixture_for(Allegiance::Player(PlayerId::PLAYER_2), 40.0);
    let pilot = &mut state.pilots[1];
    let id = pilot.id;
    let physics = &mut state.world.physics;
    assert!(physics.tanks.lease_to(
        &mut physics.world,
        tank,
        crate::tanks::TankLease::Crewed(id)
    ));
    pilot.occupancy = Occupancy::Tank(tank);
    pilot.vitals.as_mut().unwrap().health = 63.0;
    physics.tanks.damage(
        tank,
        TankDamage {
            tick: state.world.tick,
            cause: TankDamageCause::Round,
            amount: TANK_HEALTH - 1.0,
            source: None,
        },
    );
    launch_round(&mut state, Some(0));
    state.world.debris.last_mut().unwrap().blast = Some(crate::shots::TEST_BLAST);
    for _ in 0..15 {
        idle(&mut state, 1);
        if !state.world.tank_losses.is_empty() {
            break;
        }
    }
    assert_eq!(state.world.tank_losses.len(), 1);
    assert!(
        state
            .world
            .blast_hits
            .iter()
            .any(|h| h.target == MechanicalEntity::Tank(tank.entity()))
    );
    let damage = state.damage_observation(1);
    assert_eq!(damage.hits, 1);
    assert_eq!(damage.last_source, Some("cannon"));
    assert!(!damage.last_ship_lost);
    assert_eq!(state.location(1), PilotLocation::OnFoot);
    assert_eq!(state.observation(1).spaceling, id);
    let survivor = state.pilots[1].vitals.unwrap();
    assert_eq!(survivor.health, 63.0);
    assert!(survivor.last_damage.is_none());
    assert_eq!(
        survivor.protected_until_tick,
        state.world.tick + match_rules::EJECTION_PROTECTION_TICKS
    );
}

fn shine(state: &mut SurfaceSortieState) {
    let action = combat::SurfaceWeaponAction {
        laser: true,
        cannon: false,
    }
    .encode(PlayerId::PLAYER_1);
    SurfaceSortieScenario::step(state, &[action], Duration::from_nanos(16_666_667));
}

/// A round costs a fresh tank 21.74 and fails it on the fifth hit, which
/// destroys it. Each hit names the seat whose round it was, or no side for a
/// round no seat fired.
#[test]
fn rounds_fail_a_tank_on_the_fifth_hit_and_name_the_seat_that_fired() {
    let (mut state, tank) = fixture();
    let target = MechanicalEntity::Tank(tank.entity());
    // A round shoves a tank about 13 u/s. So the tank is held where it was
    // put, at rest, before each round, for each round to meet it as the
    // first did.
    let poses: Vec<_> = state
        .world
        .physics
        .tanks
        .bodies()
        .into_iter()
        .map(|body| (body, state.world.physics.world.motion(body).unwrap()))
        .collect();
    // The first seat, the second and no seat take turns.
    let owners = [Some(0), Some(1), None];
    let mut hits = Vec::new();
    for elapsed in 0_u64..60 * 30 {
        let owner = owners[(elapsed / 120) as usize % owners.len()];
        if elapsed.is_multiple_of(120) {
            for &(body, motion) in &poses {
                let world = &mut state.world.physics.world;
                assert!(world.set_pose(body, motion.position, motion.angle, true));
                assert!(world.set_velocity(body, Vec2::ZERO, 0.0, true));
            }
            launch_round(&mut state, owner);
        }
        let before = health(&state, tank);
        idle(&mut state, 1);
        let lost = before - health(&state, tank);
        // The tank loses what the round's shot charged it, and nothing
        // besides.
        let charged = state.world.shot_hits.values();
        let charged = charged
            .filter(|hit| hit.target == target)
            .map(|hit| hit.health)
            .sum::<f32>();
        assert!(
            (lost - charged.min(before)).abs() < 1.0e-3,
            "{lost} {charged}"
        );
        if lost > 0.0 {
            hits.push(lost);
            let last = last_damage(&state, tank).unwrap();
            assert_eq!(last.cause, TankDamageCause::Round);
            let side = owner.and_then(PlayerId::from_index).map(Allegiance::Player);
            assert_eq!(last.source, side);
            assert_eq!(last.tick, state.world.tick);
            assert!((last.amount - lost).abs() < 1.0e-3);
        }
        if health(&state, tank) == 0.0 {
            break;
        }
    }
    // One hit beyond a ship's four, each but the last costing the same.
    assert_eq!(hits.len(), 5, "{hits:?}");
    let full = &hits[..4];
    assert!(
        full.iter().all(|hit| (hit - 21.74).abs() < 0.01),
        "{hits:?}"
    );
    assert!(state.world.tank_snapshot(tank).is_none());
}

/// A payload that bursts beside a tank charges it as a round's hit does, and
/// names the seat whose round it was.
#[test]
fn a_blast_charges_a_tank_beside_it_as_a_round_and_names_the_seat_that_fired() {
    let (mut state, tank) = fixture();
    let target = MechanicalEntity::Tank(tank.entity());
    let chassis = state.world.physics.tanks.bodies()[0];
    let world = &state.world.physics.world;
    let center = world.center_of_mass(chassis).unwrap();
    let velocity = world.motion(chassis).unwrap().linear_velocity;
    // The first seat's round falls on a rock below and beside the tank, which
    // leaves the tank in the open, and bursts there.
    state.world.debris.push(DebrisState::new(
        DebrisKind::Asteroid,
        center + Vec2::new(-5.0, -3.0),
        velocity,
        1.5,
        0.01,
        Color::WHITE,
    ));
    let mut shell = DebrisState::new_shell(
        0,
        state.world.tick,
        center + Vec2::new(-5.0, 12.0),
        velocity - Vec2::Y * 300.0,
        0.0,
    );
    shell.owner_id = Some(0);
    shell.inertial_mass = Some(weapons::ROUND_MASS);
    shell.blast = Some(crate::shots::TEST_BLAST);
    state.world.debris.push(shell);
    let before = health(&state, tank);
    for _ in 0..30 {
        idle(&mut state, 1);
        if !state.world.blast_hits.is_empty() {
            break;
        }
    }
    let hits = state.world.blast_hits.iter();
    let blasted: f32 = hits
        .filter(|hit| hit.target == target)
        .map(|hit| hit.health)
        .sum();
    assert!(blasted > 0.0, "{:?}", state.world.blast_hits);
    let lost = before - health(&state, tank);
    assert!((lost - blasted).abs() < 1.0e-3, "{lost} {blasted}");
    let last = last_damage(&state, tank).unwrap();
    assert_eq!(last.cause, TankDamageCause::Round);
    assert_eq!(last.source, Some(FIRST_SEAT));
    assert_eq!(last.tick, state.world.tick);
}

/// Check the stationary comparison and the distance a bot holds off a guard.
/// A round's work grows with the depth of plate behind the face it strikes,
/// and a beam's does not.
#[test]
fn the_laser_fails_a_tank_and_names_the_seat_that_fired() {
    check_laser_loss(40.0, 5.50);
    check_laser_loss(160.0, 13.37);
}

fn check_laser_loss(distance: f32, expected_seconds: f32) {
    let (mut state, tank) = fixture_for(GOVERNMENT, distance);
    let start = state.world.tick;
    while health(&state, tank) > 0.0 {
        assert!(state.world.tick - start < 60 * 60, "the tank must fail");
        let before = health(&state, tank);
        shine(&mut state);
        // The tank loses what the beam charged it, and nothing besides.
        let lost = before - health(&state, tank);
        let charged = state.world.laser_hits.iter();
        let charged = charged
            .filter(|hit| hit.target == LaserTarget::Tank(tank))
            .map(|hit| hit.damage)
            .sum::<f32>();
        assert!(
            (lost - charged.min(before)).abs() < 1.0e-3,
            "{lost} {charged}"
        );
    }
    let seconds = (state.world.tick - start) as f32 / 60.0;
    assert!(
        (seconds - expected_seconds).abs() < 0.05,
        "{distance} m: {seconds} s"
    );
    let last = last_damage(&state, tank).unwrap();
    assert_eq!(last.cause, TankDamageCause::Laser);
    assert_eq!(last.source, Some(FIRST_SEAT));
    assert!(state.world.tank_snapshot(tank).is_none());
}

/// A tank whose armor fails leaves the world in that step, and only then. Its
/// wreckage is six ownerless fragments in its side's color that keep its
/// motion and its mass. Nothing replaces it, and the round goes on.
#[test]
fn a_failed_tank_leaves_once_as_wreckage_that_keeps_its_motion_and_the_round_goes_on() {
    let (mut state, tank) = fixture();
    assert!(state.world.debris.is_empty());
    // It flies and spins.
    let bodies = state.world.physics.tanks.bodies();
    let velocity = Vec2::new(0.0, 45.0);
    let world = &mut state.world.physics.world;
    for &body in &bodies {
        assert!(world.set_velocity(body, velocity, 1.5, true));
    }
    let masses: Vec<_> = bodies
        .iter()
        .map(|&body| world.body_mass(body).unwrap())
        .collect();
    let round = state.match_observation().unwrap();
    // How its bodies move as the step that fails it ends, from a copy whose
    // armor holds.
    let mut intact = state.clone();
    idle(&mut intact, 1);
    let motions: Vec<_> = bodies
        .iter()
        .map(|&body| intact.world.physics.world.motion(body).unwrap())
        .collect();
    // Its armor fails outright between steps. What fails it is the other
    // tests' business.
    let hit = TankDamage {
        tick: state.world.tick + 1,
        cause: TankDamageCause::Round,
        amount: TANK_HEALTH,
        source: Some(FIRST_SEAT),
    };
    state.world.physics.tanks.damage(tank, hit);
    idle(&mut state, 1);
    assert!(state.world.tank_snapshot(tank).is_none());
    assert!(!state.world.command_tank(tank, TankCommand::default()));
    for &body in &bodies {
        assert!(state.world.physics.world.motion(body).is_none());
    }
    let loss = TankLoss {
        id: tank,
        phase: crate::tanks::TankPhase::Operational { built_at: None },
        allegiance: GOVERNMENT,
        damage: hit,
        chassis: Some(motions[0]),
    };
    assert_eq!(state.world.tank_losses, [loss]);
    let wreckage = &state.world.debris;
    assert_eq!(wreckage.len(), 6);
    let mass = masses.iter().sum::<f32>();
    let carried = masses
        .iter()
        .zip(&motions)
        .fold(Vec2::ZERO, |sum, (mass, motion)| {
            sum + motion.linear_velocity * *mass
        });
    let (mut total, mut momentum) = (0.0, Vec2::ZERO);
    for fragment in wreckage {
        assert_eq!(fragment.kind, DebrisKind::Fragment);
        assert!(fragment.fragment_shape.is_some());
        assert_eq!(fragment.owner_id, None);
        assert_eq!(fragment.spawn_tick + 1, state.world.tick);
        let color = fragment.color;
        let olive = GOVERNMENT_TANK_COLOR;
        for (shade, base) in [(color.r, olive.r), (color.g, olive.g), (color.b, olive.b)] {
            assert!((shade - base).abs() <= 0.04, "{color:?}");
        }
        // It lies beside the body it came from and moves as that body's
        // point there does, spin and all.
        let (&body, motion) = bodies
            .iter()
            .zip(&motions)
            .min_by(|(_, a), (_, b)| {
                let a = a.position.distance_to(fragment.position);
                a.total_cmp(&b.position.distance_to(fragment.position))
            })
            .unwrap();
        assert!(motion.position.distance_to(fragment.position) < 1.0);
        let point = intact
            .world
            .physics
            .world
            .velocity_at_point(body, fragment.position);
        let point = point.unwrap();
        assert!(
            (fragment.velocity - point).length() < 1.0e-3,
            "{:?} {point:?}",
            fragment.velocity
        );
        assert!((fragment.velocity - motion.linear_velocity).length() > 0.1);
        let share = fragment.inertial_mass.unwrap();
        total += share;
        momentum += fragment.velocity * share;
    }
    assert!((total - mass).abs() < 1.0e-4 * mass, "{total} {mass}");
    assert!(
        (momentum - carried).length() < 1.0e-4 * carried.length(),
        "{momentum:?} {carried:?}"
    );
    // Later steps neither destroy it again nor add to its wreckage.
    for _ in 0..120 {
        idle(&mut state, 1);
        assert!(state.world.tank_losses.is_empty());
        assert_eq!(state.world.tank_ids().count(), 0);
        assert!(state.world.debris.len() <= 6);
    }
    // A tank's loss is no pilot's, and it ends nothing.
    let after = state.match_observation().unwrap();
    assert_eq!(after.reason, None);
    assert_eq!(after.outcome, None);
    assert_eq!(after.finished_tick, None);
    assert_eq!(after.owned_planets, round.owned_planets);
    assert_eq!(after.pilots, round.pilots);
}

/// The material planet with its spin off, and the seats' ships at world +Y and
/// -Y, clear of the tanks' side.
fn ground() -> SurfaceSortieState {
    let mut state = SurfaceSortieScenario::init_material(42, 2);
    state.world.planets[0].wrapper_omega = 0.0;
    idle(&mut state, 60);
    state
}

/// Places a government tank on the material under `up` and completes the step
/// that the next placement needs.
fn place(state: &mut SurfaceSortieState, up: Vec2) -> TankId {
    let planet = state.world.planets[0];
    let tank = state
        .world
        .place_tank(
            planet.position + up * (planet.radius + 6.0),
            -up,
            GOVERNMENT,
        )
        .expect("clear material under the tank");
    idle(state, 1);
    tank
}

/// A tank placed on a match planet, which orbits the sun as it turns, and
/// braked there holds on its wheels where it was put. A tank placed at rest in
/// the world would have the ground run under it at 15 to 18 units a second at
/// these four places, and end on its back.
#[test]
fn a_tank_placed_on_an_orbiting_planet_holds_on_its_wheels_where_it_was_put() {
    for seed in [5, 6, 7, 9] {
        let mut state = SurfaceSortieScenario::init_material_match(seed);
        idle(&mut state, 1);
        // The second planet, where no seat starts.
        let planet = state.world.planets[1];
        let up = Vec2::Y.rotate_radians(seed as f32 * std::f32::consts::TAU / 16.0);
        let above = planet.radius * 1.5 + 20.0;
        let ground = state
            .world
            .physics
            .world
            .cast_ray(
                planet.position + up * above,
                -up,
                RayCastOptions {
                    max_distance: above,
                    collision_groups: physics::tank_material_groups(),
                    ..Default::default()
                },
            )
            .expect("material under the tank")
            .point;
        let tank = state
            .world
            .place_tank(ground + up * 6.0, -up, GOVERNMENT)
            .expect("clear material under the tank");
        let brake = TankCommand {
            brake: true,
            ..TankCommand::default()
        };
        assert!(state.world.command_tank(tank, brake));
        // Where the chassis stands in the planet's moving frame, and how far
        // it stands above its wheels, out from the planet.
        let local = |state: &SurfaceSortieState| {
            let frame = motion::SurfaceFrame::read(&state.world.physics, 1);
            let tank = state.world.tank_snapshot(tank).unwrap().assembly;
            let chassis = tank.chassis.position;
            let wheels = (tank.wheels[0].position + tank.wheels[1].position) * 0.5;
            let out = (chassis - frame.position).normalized();
            let local = (chassis - frame.position).rotate_radians(-frame.angle);
            (local, (chassis - wheels).dot(out))
        };
        idle(&mut state, 1);
        let (put, _) = local(&state);
        idle(&mut state, 600);
        let (now, above_wheels) = local(&state);
        let moved = now.distance_to(put);
        assert!(moved < 0.5, "{seed} {moved}");
        assert!(
            above_wheels > physics::tank_spec().chassis_half_height,
            "{seed} {above_wheels}"
        );
        let tank = state.world.tank_snapshot(tank).unwrap();
        assert_eq!(tank.assembly.grounded_wheel_count(), 2, "{seed}");
    }
}

/// Sets the whole tank moving straight out from the planet at `speed`.
fn launch(state: &mut SurfaceSortieState, tank: TankId, speed: f32) {
    let index = state.world.tank_ids().position(|id| id == tank).unwrap();
    let chassis = state.world.tank_snapshot(tank).unwrap().assembly.chassis;
    let out = (chassis.position - state.world.planets[0].position).normalized();
    for body in &state.world.physics.tanks.bodies()[index * 3..index * 3 + 3] {
        let world = &mut state.world.physics.world;
        assert!(world.set_velocity(*body, out * speed, 0.0, true));
    }
}

/// The impacts charges priced in the last step that `tank` was in, with its
/// side's slot in each.
fn impacts(state: &SurfaceSortieState, tank: TankId) -> impl Iterator<Item = (&ContactHit, usize)> {
    let hits = state.world.contact_hits.iter();
    hits.filter(|hit| hit.unpriced.is_none())
        .flat_map(move |hit| (0..2).map(move |side| (hit, side)))
        .filter(move |(hit, side)| hit.entities[*side] == tank.entity())
}

#[test]
fn settling_driving_braking_bumps_and_hops_cost_a_tank_nothing() {
    let mut state = ground();
    // Two tanks on one block of the surface, each settling down the block's
    // flat top toward its middle.
    let radius = state.world.planets[0].radius;
    let tanks = [-3.2, 3.2].map(|arc| place(&mut state, Vec2::X.rotate_radians(arc / radius)));
    let driver = tanks[0];
    // Check every priced contact and count ground hits and bumps separately.
    let run = |state: &mut SurfaceSortieState, ticks: usize, tanks: &[TankId]| {
        let (mut ground, mut bumps) = (0, 0);
        for _ in 0..ticks {
            idle(state, 1);
            for &tank in tanks {
                for (hit, side) in impacts(state, tank) {
                    assert_eq!(hit.health[side], 0.0, "{hit:?}");
                    let against = hit.entities[1 - side];
                    if tanks.iter().any(|other| other.entity() == against) {
                        bumps += 1;
                    } else {
                        ground += 1;
                    }
                }
            }
        }
        (ground, bumps)
    };
    let (landed, bumped) = run(&mut state, 120, &tanks);
    assert!(landed > 0 && bumped > 0, "settling: {landed} {bumped}");
    let command = TankCommand {
        drive: 1.0,
        ..TankCommand::default()
    };
    assert!(state.world.command_tank(driver, command));
    let (_, bumped) = run(&mut state, 240, &tanks);
    assert!(bumped > 0, "the tanks bump again while driving");
    for tank in tanks {
        assert_eq!(health(&state, tank), TANK_HEALTH);
        assert_eq!(last_damage(&state, tank), None);
    }

    // Give the driver a clear run in both directions and room to land on
    // the ground without landing on the other tank.
    let mut state = ground();
    let driver = place(&mut state, Vec2::X);
    run(&mut state, 120, &[driver]);
    let hull =
        |state: &SurfaceSortieState| state.world.tank_snapshot(driver).unwrap().assembly.chassis;
    for drive in [1.0, -1.0] {
        let start = hull(&state).position;
        assert!(state.world.command_tank(
            driver,
            TankCommand {
                drive,
                ..Default::default()
            }
        ));
        run(&mut state, 60, &[driver]);
        let moved = start.y - hull(&state).position.y;
        assert!(moved * drive > 1.5, "driving {drive}: {moved}");
        assert!(state.world.command_tank(
            driver,
            TankCommand {
                brake: true,
                ..Default::default()
            }
        ));
        run(&mut state, 60, &[driver]);
        let stopped = hull(&state).linear_velocity.length();
        assert!(stopped < 0.5, "braking from {drive}: {stopped}");
    }
    for speed in [4.0, 8.0, 12.0, 16.0] {
        launch(&mut state, driver, speed);
        let (landed, _) = run(&mut state, 150, &[driver]);
        assert!(landed > 0, "the hop at {speed}");
    }
    assert_eq!(health(&state, driver), TANK_HEALTH);
    assert_eq!(last_damage(&state, driver), None);
}

/// A tank thrown down onto the planet at 50 u/s loses 11.11, what its charges
/// priced, and its last hit names a contact and no side.
#[test]
fn a_hard_landing_wears_a_tank_by_what_its_charges_priced() {
    let mut state = ground();
    let tank = place(&mut state, Vec2::X);
    idle(&mut state, 120);
    // Clear of the ground, then thrown back down onto it.
    launch(&mut state, tank, 20.0);
    idle(&mut state, 10);
    launch(&mut state, tank, -50.0);
    let mut charged = 0.0;
    for _ in 0..120 {
        idle(&mut state, 1);
        charged += impacts(&state, tank)
            .map(|(hit, side)| hit.health[side])
            .sum::<f32>();
    }
    let lost = TANK_HEALTH - health(&state, tank);
    assert!((lost - 11.11).abs() < 0.01, "{lost}");
    assert!((lost - charged).abs() < 1.0e-3, "{lost} {charged}");
    let last = last_damage(&state, tank).unwrap();
    assert_eq!(last.cause, TankDamageCause::Contact);
    assert_eq!(last.source, None);
    assert_eq!(
        state.world.tank_snapshot(tank).unwrap().frame_integrity,
        1.0
    );
}

/// Puts a tank built to `spec` on the material under `up`, where `place` puts
/// a tank, and completes the step that the next placement needs.
fn place_built(state: &mut SurfaceSortieState, up: Vec2, spec: RoverSpec) -> TankId {
    let planet = state.world.planets[0];
    let origin = planet.position + up * (planet.radius + 6.0);
    // Where a placed tank's wheels' midpoint is, and its up.
    let mut placed = state.clone();
    let tank = placed.world.place_tank(origin, -up, GOVERNMENT).unwrap();
    let world = &placed.world.physics.world;
    let [chassis, wheel, other] = placed.world.tank_bodies(tank).unwrap();
    let at = |body| world.motion(body).unwrap().position;
    let wheel_center = (at(wheel) + at(other)) * 0.5;
    let rise = at(chassis) - wheel_center;
    let pose = RoverSpawnPose {
        wheel_center,
        up_angle: libm::atan2f(rise.y, rise.x),
    };
    let physics = &mut state.world.physics;
    let tank = physics
        .tanks
        .insert(&mut physics.world, pose, spec, GOVERNMENT);
    physics.material_queries_dirty = true;
    idle(state, 1);
    tank.expect("room for the tank")
}

/// The same rock strikes 60° or 65° from straight down. The steeper
/// strike pins the stock tank against the planet. On a glancing hit the
/// stock tank survives on the ground. Both throw the lighter tank clear.
#[test]
fn a_rock_that_throws_a_light_tank_can_pin_and_crush_the_stock_one() {
    let light = physics::light_tank_spec();
    let stock = physics::tank_spec();
    for (spec, angle, thrown, crushed) in [
        (light, 60.0_f32, true, false),
        (stock, 60.0, false, true),
        (light, 65.0, true, false),
        (stock, 65.0, false, false),
    ] {
        let mut state = ground();
        let tank = place_built(&mut state, Vec2::X, spec);
        idle(&mut state, 120);
        let planet = state.world.planets[0];
        let chassis = state.world.tank_snapshot(tank).unwrap().assembly.chassis;
        let down = (planet.position - chassis.position).normalized();
        let travel = down.rotate_radians(-angle.to_radians());
        state.world.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            chassis.position - travel * 9.5,
            travel * 80.0,
            1.5,
            crate::ASTEROID_DAMAGE_SCALAR,
            Color::WHITE,
        ));
        let altitude = |point: Vec2| point.distance_to(planet.position) - planet.radius;
        let mut peak = altitude(chassis.position);
        let mut charged = 0.0;
        for _ in 0..600 {
            idle(&mut state, 1);
            charged += impacts(&state, tank)
                .map(|(hit, side)| hit.health[side])
                .sum::<f32>();
            let Some(snapshot) = state.world.tank_snapshot(tank) else {
                break;
            };
            peak = peak.max(altitude(snapshot.assembly.chassis.position));
        }
        assert!(charged > 0.0 && charged < TANK_HEALTH, "{charged}");
        let hit = last_damage(&state, tank).unwrap();
        if crushed {
            assert_eq!(hit.cause, TankDamageCause::Crush);
            assert_eq!(hit.source, None);
            assert!(
                (hit.amount + charged - TANK_HEALTH).abs() < 0.001,
                "{hit:?} {charged}"
            );
            assert_eq!(state.world.tank_losses.len(), 1);
            assert_eq!(state.world.tank_losses[0].id, tank);
            assert!(state.world.tank_bodies(tank).is_none());
            idle(&mut state, 1);
            assert!(state.world.tank_losses.is_empty());
        } else {
            let snapshot = state.world.tank_snapshot(tank).unwrap();
            assert_eq!(hit.cause, TankDamageCause::Contact);
            assert!((snapshot.health + charged - TANK_HEALTH).abs() < 0.001);
            if !thrown {
                assert!((0.0..1.0).contains(&snapshot.frame_integrity));
            }
        }
        if thrown {
            assert!(peak > 19.0, "{peak}");
        } else {
            assert!(peak < 5.0, "{peak}");
        }
    }
}
