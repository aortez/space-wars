//! A pilot boarding its own tank and getting out of it (#250).
use super::*;
use crate::{
    Allegiance,
    tanks::{
        GUARD_PLAN_TICKS, TANK_HEALTH, TankCommand, TankDamage, TankDamageCause, TankId, TankLease,
    },
};
use engine_rapier::world::{
    BodyId, BodyKind, BodyMotion, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec,
    RayCastOptions,
};

mod acceptance;
mod ejection;

const OWN: Allegiance = Allegiance::Player(PlayerId::PLAYER_1);
const THEIRS: Allegiance = Allegiance::Player(PlayerId::PLAYER_2);

/// A two-seat round on the material planet, each pilot aboard its ship, which
/// stands landed, seat 0's at the planet's top and seat 1's at its bottom.
fn round() -> SurfaceSortieState {
    let mut state = SurfaceSortieScenario::init_material_combat_flight(42, &[]);
    state.enable_match_rules();
    idle(&mut state, 180);
    state
}

/// The one-seat material lab, its pilot aboard its landed ship.
fn lab() -> SurfaceSortieState {
    let mut state = SurfaceSortieScenario::init_material(42, 1);
    idle(&mut state, 180);
    state
}

/// Places a tank fighting for `allegiance` on the first planet's ground under
/// `up`, braked, and lets it settle there.
fn place(state: &mut SurfaceSortieState, up: Vec2, allegiance: Allegiance) -> TankId {
    let planet = state.world.planets[0];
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
        .place_tank(ground + up * 6.0, -up, allegiance)
        .expect("clear material under the tank");
    let brake = TankCommand {
        brake: true,
        ..TankCommand::default()
    };
    assert!(state.world.command_tank(tank, brake));
    idle(state, 90);
    tank
}

fn chassis(state: &SurfaceSortieState, tank: TankId) -> BodyMotion {
    state.world.tank_snapshot(tank).unwrap().assembly.chassis
}

/// Puts seat `seat`'s pilot, aboard its ship, out on foot just beyond tank
/// `tank`'s hatch on `side`, 1 or -1, and lets it settle there.
fn stand_beside(state: &mut SurfaceSortieState, seat: usize, tank: TankId, side: f32) {
    let chassis = chassis(state, tank);
    let hatch = chassis.position
        + Vec2::new((physics::tank_spec().chassis_half_width + 1.0) * side, -1.0)
            .rotate_radians(chassis.angle);
    let up = (hatch - state.world.planets[0].position).normalized();
    stand_at(state, seat, hatch + up * 0.6, up);
}

/// Puts seat `seat`'s pilot, aboard its ship, out on foot at `position`,
/// upright against `up`, and lets it settle there.
fn stand_at(state: &mut SurfaceSortieState, seat: usize, position: Vec2, up: Vec2) {
    let mut body = SpacelingAssembly::insert(
        &mut state.world.physics.world,
        pilot_physics_id(PlayerId::from_index(seat).unwrap()),
        position,
        rotation_for_direction(up),
        SurfaceSortieState::spec(),
    )
    .unwrap();
    if let Some(charge) = state.pilots[seat].jetpack_charge {
        assert!(body.equip_jetpack(charge));
    }
    state.pilots[seat].set_on_foot(body);
    idle(state, 60);
    let snapshot = state.spaceling_snapshot(seat).unwrap();
    assert!(
        snapshot.grounded() && snapshot.balance == SpacelingBalance::Balanced,
        "{:?}",
        state.observation(seat)
    );
}

/// Takes seat `seat`'s pilot on foot straight back aboard its ship.
fn back_aboard(state: &mut SurfaceSortieState, seat: usize) {
    assert!(state.pilots[seat].board(Occupancy::Ship).is_some());
    state
        .world
        .physics
        .world
        .remove_entity(pilot_physics_id(PlayerId::from_index(seat).unwrap()));
}

/// Seat 0's pilot standing settled beside its own braked tank, a quarter turn
/// round the planet from both ships.
fn beside_own_tank(mut state: SurfaceSortieState) -> (SurfaceSortieState, TankId) {
    let tank = place(&mut state, Vec2::X, OWN);
    stand_beside(&mut state, 0, tank, 1.0);
    (state, tank)
}

/// Moves seat `seat`'s pilot, aboard its ship, straight into tank `tank` as
/// boarding it would leave the pilot, for tests of what reads where a pilot
/// is.
fn ride(state: &mut SurfaceSortieState, seat: usize, tank: TankId) {
    assert!(state.pilots[seat].aboard_ship());
    let id = state.pilots[seat].id;
    let physics = &mut state.world.physics;
    assert!(
        physics
            .tanks
            .lease_to(&mut physics.world, tank, TankLease::Crewed(id))
    );
    state.pilots[seat].occupancy = Occupancy::Tank(tank);
}

/// Lifts tank `tank` off the ground at 0.8 units a second, faster than a
/// tank still enough to board moves, as the ground under it carries it.
fn lift(state: &mut SurfaceSortieState, tank: TankId) {
    let ground = motion::SurfaceFrame::read(&state.world.physics, 0);
    let up = (chassis(state, tank).position - ground.position).normalized();
    for body in state.world.tank_bodies(tank).unwrap() {
        let world = &mut state.world.physics.world;
        let at = world.motion(body).unwrap().position;
        let velocity = motion::point_velocity(ground, at) + up * 0.8;
        assert!(world.set_velocity(body, velocity, ground.angular_velocity, true));
    }
}

/// Sets tank `tank` sliding along the ground `speed` faster than it was,
/// toward its hull's −x end, away from where `beside_own_tank` stands the
/// pilot.
fn slide(state: &mut SurfaceSortieState, tank: TankId, speed: f32) {
    let away = -Vec2::X.rotate_radians(chassis(state, tank).angle);
    for body in state.world.tank_bodies(tank).unwrap() {
        let world = &mut state.world.physics.world;
        let motion = world.motion(body).unwrap();
        let velocity = motion.linear_velocity + away * speed;
        assert!(world.set_velocity(body, velocity, motion.angular_velocity, true));
    }
}

/// Turns tank `tank`'s bodies by `angle` about its hull's middle and raises
/// them `rise` along the way up there, moving as the ground beneath does.
fn turn_tank(state: &mut SurfaceSortieState, tank: TankId, angle: f32, rise: f32) {
    let hull = chassis(state, tank).position;
    let ground = motion::SurfaceFrame::read(&state.world.physics, 0);
    let up = planet_up(state, hull);
    for body in state.world.tank_bodies(tank).unwrap() {
        let world = &mut state.world.physics.world;
        let motion = world.motion(body).unwrap();
        let position = hull + (motion.position - hull).rotate_radians(angle) + up * rise;
        assert!(world.set_pose(body, position, motion.angle + angle, true));
        let velocity = motion::point_velocity(ground, position);
        assert!(world.set_velocity(body, velocity, ground.angular_velocity, true));
    }
}

/// Turns tank `tank` over onto its roof where it stands, and lets it come to
/// rest there.
pub(super) fn roll_over(state: &mut SurfaceSortieState, tank: TankId) {
    let up = planet_up(state, chassis(state, tank).position);
    turn_tank(state, tank, std::f32::consts::PI, 1.0);
    idle(state, 150);
    let hull = chassis(state, tank);
    assert!(
        Vec2::Y.rotate_radians(hull.angle).dot(up) < -0.9,
        "{hull:?}"
    );
}

/// Fixes a ball of radius 1.1 at each of `places` in tank `tank`'s frame,
/// and gives the entity of each.
fn block(state: &mut SurfaceSortieState, tank: TankId, places: &[(f32, f32)]) -> Vec<PhysicsId> {
    let hull = chassis(state, tank);
    let world = &mut state.world.physics.world;
    places
        .iter()
        .enumerate()
        .map(|(index, &(x, y))| {
            let entity = PhysicsId::new(crate::terrain::FRAGMENT_ID_BASE + 990 + index as u64);
            let ball = ColliderSpec::ball(ColliderId::new(entity, ColliderRole::PRIMARY, 0), 1.1);
            let block = BodySpec {
                kind: BodyKind::Fixed,
                position: hull.position + Vec2::new(x, y).rotate_radians(hull.angle),
                ..Default::default()
            };
            assert!(world.insert_body(BodyId::new(entity, BodyRole::PRIMARY), block, &[ball]));
            entity
        })
        .collect()
}

/// The way up from the first planet's middle through `position`.
fn planet_up(state: &SurfaceSortieState, position: Vec2) -> Vec2 {
    (position - motion::SurfaceFrame::read(&state.world.physics, 0).position).normalized()
}

fn lease(state: &SurfaceSortieState, tank: TankId) -> Option<TankLease> {
    state.world.physics.tanks.lease(tank)
}

/// Fails tank `tank`'s armor outright in the coming step.
fn destroy(state: &mut SurfaceSortieState, tank: TankId) {
    let hit = TankDamage {
        tick: state.world.tick + 1,
        cause: TankDamageCause::Round,
        amount: TANK_HEALTH,
        source: None,
    };
    state.world.physics.tanks.damage(tank, hit);
}

/// A pilot beside its own tank, both still, boards it at once. The tank stops
/// driving and firing and holds its brake, keeping its aim, and takes no
/// other command while the pilot rides, and the pilot reports the tank's
/// motion. It gets out onto the floor at a hatch with the health and jetpack
/// charge it had.
#[test]
fn a_pilot_boards_its_own_still_tank_at_once_and_gets_out_as_it_was() {
    let mut state = round();
    state.pilots[0].jetpack_charge = Some(0.4);
    let (mut state, tank) = beside_own_tank(state);
    // What the pilot carries, not what it carried out of its ship, goes with
    // it into the tank.
    state.pilots[0].jetpack_charge = Some(0.9);
    state.pilots[0].vitals.as_mut().unwrap().health = 73.0;
    // The tank's own control has just told it to drive and fire.
    let free = TankCommand {
        drive: 1.0,
        fire: true,
        elevation: 0.3,
        ..TankCommand::default()
    };
    assert!(state.world.command_tank(tank, free));
    assert_eq!(state.tank_target(0), Some(tank));
    assert_eq!(state.transfer_readiness(0), TransferResult::Ready);
    let p = state.pilot_observation(0, None);
    assert_eq!(p.transfer_tank, Some(tank));
    assert!(!p.ship_transfer_ready());
    let body = state.pilots[0].body().unwrap().body();
    let charge = state.pilots[0].body().unwrap().jetpack().unwrap().charge;
    interact(&mut state);
    assert_eq!(state.pilots[0].last_transfer, TransferResult::Boarded);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    let id = state.pilots[0].id;
    assert_eq!(lease(&state, tank), Some(TankLease::Crewed(id)));
    assert!(state.world.physics.world.motion(body).is_none());
    assert_eq!(state.pilots[0].jetpack_charge, Some(charge));
    let o = state.observation(0);
    assert_eq!(o.transfers, 1);
    assert!(!o.controls_armed);
    let carried = chassis(&state, tank);
    assert_eq!(
        (o.position, o.velocity, o.angle),
        (carried.position, carried.linear_velocity, carried.angle)
    );
    assert_eq!(o.balance, "IN TANK");
    let camera = SurfaceSortieScenario::camera_target(&state, 0, false);
    assert_eq!(camera.focus, camera::CameraFocus::Vehicle);
    assert_eq!(camera.anchor, render_point(carried.position));
    let hud = state.player_hud(0);
    assert_eq!((hud.mode, hud.health.label), ("TANK", "Tank"));
    let drive = TankCommand {
        drive: 1.0,
        ..TankCommand::default()
    };
    assert!(!state.world.command_tank(tank, drive));
    idle(&mut state, 60);
    let held = state.world.tank_snapshot(tank).unwrap().command;
    assert!(held.brake && held.drive == 0.0 && !held.fire);
    assert_eq!(held.elevation, 0.3);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    assert_eq!(state.transfer_readiness(0), TransferResult::Ready);
    interact(&mut state);
    assert_eq!(state.pilots[0].last_transfer, TransferResult::Exited);
    assert_eq!(state.location(0), PilotLocation::OnFoot);
    assert_eq!(lease(&state, tank), Some(TankLease::Ai));
    assert!(state.world.command_tank(tank, drive));
    let o = state.observation(0);
    assert_eq!(o.transfers, 2);
    assert_eq!(o.pilot_vitals.unwrap().health, 73.0);
    let pack = state.pilots[0].body().unwrap().jetpack().unwrap().charge;
    assert!((pack - charge).abs() < 0.01, "{pack} {charge}");
    // It sets out moving as the turning ground under it does, give or take
    // a step's fall.
    let pilot = state.spaceling_snapshot(0).unwrap().motion;
    let ground = motion::SurfaceFrame::read(&state.world.physics, 0);
    let relative = pilot.linear_velocity - motion::point_velocity(ground, pilot.position);
    assert!(relative.length() < 0.5, "{relative:?}");
    let brake = TankCommand {
        brake: true,
        ..TankCommand::default()
    };
    assert!(state.world.command_tank(tank, brake));
    idle(&mut state, 60);
    let snapshot = state.spaceling_snapshot(0).unwrap();
    assert!(snapshot.grounded() && snapshot.balance == SpacelingBalance::Balanced);
    let from = snapshot.motion.position - chassis(&state, tank).position;
    assert!((2.3..3.0).contains(&from.length()), "{from:?}");
}

/// A press beside the pilot's tank while it slides asks the tank to brake,
/// and the pilot boards it once it stands still.
#[test]
fn a_press_beside_a_sliding_tank_brakes_it_and_boards_once_it_is_still() {
    let (mut state, tank) = beside_own_tank(round());
    // Sliding along the ground, away from the pilot.
    slide(&mut state, tank, 1.5);
    assert_eq!(state.transfer_readiness(0), TransferResult::TankNotSettled);
    interact(&mut state);
    assert_eq!(
        state.pilots[0].last_transfer,
        TransferResult::BoardingRequested
    );
    let requested = state.pilots[0].last_transfer_tick.unwrap();
    let id = state.pilots[0].id;
    let view = state.mission_observation(0, None);
    let p = &view.local.combat.recovery.flight.pilot;
    assert_eq!(p.location, PilotLocation::OnFoot);
    assert_eq!(p.transfer_tank, Some(tank));
    assert_eq!(view.tanks[0].lease, TankLease::Boarding(id));
    assert!(
        view.tanks[0]
            .station
            .unwrap()
            .hatches
            .iter()
            .any(Option::is_some)
    );
    let opponent = state.mission_observation(1, None);
    assert!(opponent.opponent.unwrap().tank.is_none());
    assert!(opponent.local.combat.target.unwrap().tank.is_none());
    while state.location(0) == PilotLocation::OnFoot {
        assert_eq!(lease(&state, tank), Some(TankLease::Boarding(id)));
        assert!(state.world.tank_snapshot(tank).unwrap().command.brake);
        assert!(state.world.tick < requested + 120);
        idle(&mut state, 1);
    }
    assert_eq!(state.pilots[0].last_transfer, TransferResult::Boarded);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    assert_eq!(lease(&state, tank), Some(TankLease::Crewed(id)));
}

/// A request waits two seconds for the tank and the pilot to settle, then
/// gives up and returns the tank to its own control. The tank's guard plans
/// nothing while the request waits, and plans again once it has given up.
#[test]
fn a_request_gives_up_after_two_seconds_and_the_tanks_guard_waits_meanwhile() {
    let (mut state, tank) = beside_own_tank(lab());
    lift(&mut state, tank);
    interact(&mut state);
    assert_eq!(
        state.pilots[0].last_transfer,
        TransferResult::BoardingRequested
    );
    let requested = state.pilots[0].last_transfer_tick.unwrap();
    assert!(state.world.guard_tank(tank));
    let id = state.pilots[0].id;
    let mut plans = 0;
    while state.pilots[0].last_transfer == TransferResult::BoardingRequested {
        assert_eq!(lease(&state, tank), Some(TankLease::Boarding(id)));
        lift(&mut state, tank);
        idle(&mut state, 1);
        if state.pilots[0].last_transfer == TransferResult::BoardingRequested {
            plans += state.world.tank_work().guard_plans;
        }
    }
    assert_eq!(
        state.pilots[0].last_transfer,
        TransferResult::BoardingTimedOut
    );
    assert_eq!(state.pilots[0].last_transfer_tick, Some(requested + 120));
    assert_eq!(plans, 0);
    assert_eq!(lease(&state, tank), Some(TankLease::Ai));
    assert_eq!(state.pilots[0].tank_boarding, None);
    assert_eq!(state.location(0), PilotLocation::OnFoot);
    let mut plans = 0;
    for _ in 0..GUARD_PLAN_TICKS {
        idle(&mut state, 1);
        plans += state.world.tank_work().guard_plans;
    }
    assert_eq!(plans, 1);
}

/// A second press calls off a request. A pilot that walks away from the
/// hatch, or whose tank is destroyed, no longer waits either. Each returns
/// the tank, if it is left, to its own control.
#[test]
fn a_request_ends_on_a_second_press_a_walk_away_or_the_tanks_loss() {
    let (mut state, tank) = beside_own_tank(lab());
    let press = |state: &mut SurfaceSortieState| {
        lift(state, tank);
        interact(state);
        lift(state, tank);
        idle(state, 1);
    };
    press(&mut state);
    assert_eq!(
        state.pilots[0].last_transfer,
        TransferResult::BoardingRequested
    );
    press(&mut state);
    assert_eq!(
        state.pilots[0].last_transfer,
        TransferResult::BoardingCanceled
    );
    assert_eq!(lease(&state, tank), Some(TankLease::Ai));
    assert_eq!(state.pilots[0].tank_boarding, None);

    press(&mut state);
    assert_eq!(
        state.pilots[0].last_transfer,
        TransferResult::BoardingRequested
    );
    let snapshot = state.spaceling_snapshot(0).unwrap();
    let right = Vec2::new(snapshot.up.y, -snapshot.up.x);
    let side = (snapshot.motion.position - chassis(&state, tank).position).dot(right);
    let walk = SurfaceSortieAction {
        horizontal: side.signum(),
        ..SurfaceSortieAction::default()
    };
    for _ in 0..90 {
        if state.pilots[0].last_transfer != TransferResult::BoardingRequested {
            break;
        }
        lift(&mut state, tank);
        tick(&mut state, walk);
    }
    assert_eq!(state.pilots[0].last_transfer, TransferResult::TooFar);
    assert_eq!(lease(&state, tank), Some(TankLease::Ai));
    assert_eq!(state.pilots[0].tank_boarding, None);
    let prompt = state.player_hud(0).prompt.unwrap();
    assert_eq!(
        (prompt.title.as_str(), prompt.detail.as_str()),
        ("Too far to board", "Return to your tank's hatch")
    );

    idle(&mut state, 60);
    back_aboard(&mut state, 0);
    stand_beside(&mut state, 0, tank, 1.0);
    press(&mut state);
    assert_eq!(
        state.pilots[0].last_transfer,
        TransferResult::BoardingRequested
    );
    destroy(&mut state, tank);
    lift(&mut state, tank);
    idle(&mut state, 1);
    assert_eq!(state.world.tank_ids().count(), 0);
    assert_eq!(state.pilots[0].last_transfer, TransferResult::TankLost);
    let prompt = state.player_hud(0).prompt.unwrap();
    assert_eq!(prompt.title, "Tank lost");
    assert_eq!(state.pilots[0].tank_boarding, None);
    assert_eq!(state.location(0), PilotLocation::OnFoot);
}

/// A pilot boards no tank of another side, though its side holds the planet
/// the tank stands on, nor its own tank while another pilot waits to board it
/// or rides it. Its press goes to its ship, as if the tank weren't there.
#[test]
fn a_pilot_boards_no_tank_of_another_side_nor_one_another_pilot_holds() {
    // How seat 1's pilot holds the tank, if it does.
    enum Held {
        Waits,
        Rides,
    }
    for (allegiance, owned, held) in [
        (Allegiance::INITIAL_GOVERNMENT, false, None),
        (Allegiance::INITIAL_GOVERNMENT, true, None),
        (THEIRS, false, None),
        (OWN, false, Some(Held::Waits)),
        (OWN, false, Some(Held::Rides)),
    ] {
        let mut state = round();
        if owned {
            state.world.planets[0].owner_id = Some(state.pilots[0].owner.index());
        }
        let tank = place(&mut state, Vec2::X, allegiance);
        match held {
            Some(Held::Waits) => {
                let other = state.pilots[1].id;
                let physics = &mut state.world.physics;
                assert!(physics.tanks.lease_to(
                    &mut physics.world,
                    tank,
                    TankLease::Boarding(other)
                ));
            }
            Some(Held::Rides) => ride(&mut state, 1, tank),
            None => {}
        }
        let before = lease(&state, tank);
        stand_beside(&mut state, 0, tank, 1.0);
        assert_eq!(state.tank_target(0), None);
        assert_eq!(state.transfer_readiness(0), TransferResult::TooFar);
        interact(&mut state);
        assert_eq!(state.pilots[0].last_transfer, TransferResult::TooFar);
        assert_eq!(state.location(0), PilotLocation::OnFoot);
        assert_eq!(lease(&state, tank), before);
        assert_eq!(state.world.planets[0].owner_id.is_some(), owned);
    }
}

/// A destroyed tank puts its pilot out on foot at its first open hatch, upright
/// and moving as the hull was, with the health it had.
#[test]
fn a_destroyed_tank_puts_its_pilot_out_at_a_hatch_with_its_health() {
    let (mut state, tank) = beside_own_tank(round());
    state.pilots[0].vitals.as_mut().unwrap().health = 73.0;
    interact(&mut state);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    idle(&mut state, 30);
    destroy(&mut state, tank);
    idle(&mut state, 1);
    assert_eq!(state.world.tank_losses.len(), 1);
    let loss = state.world.tank_losses[0];
    assert_eq!(loss.id, tank);
    let hull = loss.chassis.unwrap();
    assert_eq!(state.location(0), PilotLocation::OnFoot);
    let o = state.observation(0);
    assert_eq!(o.pilot_vitals.unwrap().health, 73.0);
    assert!(!o.controls_armed);
    let pilot = state.spaceling_snapshot(0).unwrap().motion;
    let offset = pilot.position - hull.position;
    let local = offset.rotate_radians(-hull.angle);
    assert!(
        (local.x - physics::tank_spec().chassis_half_width - 0.7).abs() < 0.1,
        "{local:?}"
    );
    let up = planet_up(&state, pilot.position);
    let carried = hull.linear_velocity + Vec2::new(-offset.y, offset.x) * hull.angular_velocity;
    assert!((pilot.linear_velocity - carried).length() < 1.0e-4);
    assert!(Vec2::Y.rotate_radians(pilot.angle).dot(up) > 0.99);
    assert!((pilot.angular_velocity - hull.angular_velocity).abs() < 1.0e-5);
    idle(&mut state, 120);
    assert!(state.spaceling_snapshot(0).unwrap().grounded());
}

/// While its pilot rides a tank, a parked ship that is destroyed is lost as it
/// would be with the pilot out on foot: it leaves no pod, and the pilot must
/// stand on a planet to rebuild it, not land a pod.
#[test]
fn a_parked_ship_lost_while_its_pilot_rides_a_tank_leaves_no_pod() {
    let (mut state, tank) = beside_own_tank(round());
    interact(&mut state);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    let health = state.observation(0).pilot_vitals.unwrap().health;
    let ship = &mut state.world.ships[0];
    ship.translate_life(-ship.life_max);
    idle(&mut state, 2);
    let ship = &state.world.ships[0];
    assert!(ship.dead);
    assert_eq!(ship.form, ShipForm::Ship);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    let o = state.observation(0);
    let recovery = o.recovery.unwrap();
    assert_eq!(recovery.status, SurfaceRecoveryStatus::NeedSupport);
    assert_eq!((recovery.ships_lost, recovery.pod_ejections), (1, 0));
    assert_eq!(o.pilot_vitals.unwrap().health, health);
    assert_eq!(state.match_outcome(), None);
}

/// While its pilot rides it, the pilot's tank stands for the pilot's side on
/// the planet's surface, as it does unoccupied, and the pilot doesn't stand
/// for it a second time.
#[test]
fn a_tank_stands_for_its_side_on_the_surface_while_its_pilot_rides_it() {
    let (mut state, tank) = beside_own_tank(round());
    let ground = surface_forces::SurfaceForceId::Ground(PhysicsId::new(tank.entity()));
    let pilot = surface_forces::SurfaceForceId::Pilot(state.pilots[0].id.0);
    let present = |state: &SurfaceSortieState, force| {
        state
            .surface_force_observations()
            .iter()
            .any(|f| f.id == force && f.allegiance == OWN && f.planet == 0)
    };
    assert!(present(&state, ground) && present(&state, pilot));
    interact(&mut state);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    for _ in 0..60 {
        assert!(present(&state, ground));
        idle(&mut state, 1);
        assert!(!present(&state, pilot));
    }
    interact(&mut state);
    assert_eq!(state.location(0), PilotLocation::OnFoot);
    assert!(present(&state, ground));
    idle(&mut state, 30);
    assert!(present(&state, ground) && present(&state, pilot));
}

/// With its pilot in a tank, a ship's wings stay open whatever the wing
/// control says, and the ship senses no rounds. Aboard, the same control
/// closes them, and the ship senses rounds.
#[test]
fn a_ship_whose_pilot_rides_a_tank_keeps_its_wings_open_and_senses_no_rounds() {
    let mut state = round();
    let tank = place(&mut state, Vec2::X, OWN);
    let wings = |state: &mut SurfaceSortieState| {
        let close = flight::SurfaceWingAction { closed: true };
        SurfaceSortieScenario::step(
            state,
            &[
                SurfaceSortieAction::default().encode(PlayerId::PLAYER_1),
                close.encode(PlayerId::PLAYER_1),
            ],
            Duration::from_secs_f64(1.0 / 60.0),
        );
        state.world.ships[0].wings_closed
    };
    assert!(wings(&mut state));
    assert!(state.projectile_diagnostics(0).is_some());
    idle(&mut state, 1);
    ride(&mut state, 0, tank);
    assert!(!wings(&mut state));
    assert!(state.projectile_diagnostics(0).is_none());
}

/// Framing is for ships. The shared bot observations follow the driver.
#[test]
fn an_opponent_in_its_tank_is_one_target_at_the_chassis() {
    let mut state = round();
    let tank = place(&mut state, -Vec2::X, THEIRS);
    for player in 0..2 {
        state.pilots[player].landing.phase = LandingPhase::Flying;
    }
    assert!(SurfaceSortieScenario::camera_target(&state, 0, false).framed_opponent);
    assert!(state.combat_observation(0, None).target.is_some());
    assert!(state.mission_observation(0, None).opponent.is_some());
    ride(&mut state, 1, tank);
    assert!(!SurfaceSortieScenario::camera_target(&state, 0, false).framed_opponent);
    let o = state.mission_observation(0, None);
    let opponent = o.opponent.unwrap();
    let target = o.local.combat.target.unwrap();
    let [defender] = o.tanks.as_slice() else {
        panic!("one tank")
    };
    assert_eq!(defender.id, tank);
    assert_eq!(defender.lease, TankLease::Crewed(state.pilots[1].id));
    assert!(defender.station.is_none());
    assert_eq!(opponent.tank, Some(tank));
    assert_eq!(target.tank, Some(tank));
    assert_eq!(target.ship_form, None);
    assert_eq!(opponent.motion, defender.motion);
    assert_eq!(target.motion, defender.motion);
    assert_eq!(target.health_fraction, defender.health_fraction);
    assert_eq!(target.visible, defender.visible);
    assert_eq!(target.owner, PlayerId::PLAYER_2);
    assert_eq!(target.owner, opponent.owner);
    assert_ne!(opponent.motion.position, state.world.ships[1].position);
    destroy(&mut state, tank);
    idle(&mut state, 1);
    let released = state.mission_observation(0, None);
    assert!(released.tanks.is_empty());
    let target = released.local.combat.target.unwrap();
    assert_eq!(target.tank, None);
    assert_eq!(target.ship_form, None);
    assert_eq!(target.motion, released.opponent.unwrap().motion);
    assert_eq!(
        target.motion.position,
        state.spaceling_snapshot(1).unwrap().motion.position
    );
}

/// A tipped pod whose pilot rides a tank can't lift itself upright.
#[test]
fn a_tipped_pod_whose_pilot_rides_a_tank_cannot_lift() {
    let mut state = SurfaceSortieScenario::init_material(42, 1);
    let planet = state.world.planets[0];
    let ship = &mut state.world.ships[0];
    ship.change_to_escape_pod();
    ship.position = planet.position + Vec2::Y * (SURFACE_RADIUS + 1.0) - POD_PIVOT;
    ship.rotation_radians = std::f32::consts::FRAC_PI_2;
    ship.direction = -Vec2::X;
    ship.velocity = Vec2::ZERO;
    ship.omega = 0.0;
    let eligible = |state: &SurfaceSortieState| {
        state
            .recovery_task_observation(0, None)
            .pod_righting
            .unwrap()
            .eligible
    };
    for _ in 0..300 {
        idle(&mut state, 1);
        if eligible(&state) {
            break;
        }
    }
    assert!(eligible(&state));
    let tank = place(&mut state, Vec2::X, OWN);
    assert!(eligible(&state));
    ride(&mut state, 0, tank);
    assert!(!eligible(&state));
}

/// A tank has one pilot at a time. Another pilot can't take its lease, nor
/// release it, and the tank can't be taken out of the world while a pilot
/// holds it.
#[test]
fn a_tank_has_one_pilot_at_a_time_and_stays_while_one_holds_it() {
    let mut state = lab();
    let tank = place(&mut state, Vec2::X, OWN);
    let (first, second) = (SpacelingId(1), SpacelingId(2));
    let take = |state: &mut SurfaceSortieState, lease| {
        let physics = &mut state.world.physics;
        physics.tanks.lease_to(&mut physics.world, tank, lease)
    };
    assert!(!take(&mut state, TankLease::Ai));
    assert!(take(&mut state, TankLease::Boarding(first)));
    assert!(!take(&mut state, TankLease::Boarding(second)));
    assert!(!take(&mut state, TankLease::Crewed(second)));
    assert!(take(&mut state, TankLease::Crewed(first)));
    assert!(!state.world.physics.tanks.release_lease(tank, second));
    assert_eq!(lease(&state, tank), Some(TankLease::Crewed(first)));
    assert!(!state.world.remove_tank(tank));
    assert_eq!(state.world.tank_ids().count(), 1);
    assert!(state.world.physics.tanks.release_lease(tank, first));
    assert_eq!(lease(&state, tank), Some(TankLease::Ai));
    assert!(state.world.remove_tank(tank));
}

/// A pilot on foot nearer one of its ship's entrances than any of its tank's
/// hatches boards its ship.
#[test]
fn a_pilot_nearer_its_ships_entrance_than_its_tanks_hatch_boards_its_ship() {
    let mut state = round();
    let tank = place(&mut state, Vec2::X, OWN);
    disembark(&mut state);
    assert_eq!(lease(&state, tank), Some(TankLease::Ai));
    assert_eq!(state.tank_target(0), None);
    interact(&mut state);
    assert_eq!(state.pilots[0].last_transfer, TransferResult::Boarded);
    let ship = state.pilots[0].vehicle;
    assert_eq!(state.location(0), PilotLocation::Aboard(ship));
}

/// A pilot boards its tank only from within 2 units of the floor at one of
/// its hatches, nearer than the 3 units a ship's entrance reaches. Until
/// then, the HUD doesn't prompt it to board.
#[test]
fn a_pilot_boards_its_tank_only_from_within_two_units_of_a_hatch() {
    let mut state = round();
    // The pilot's side holds the planet, so no prompt to claim it shows.
    state.world.planets[0].owner_id = Some(state.pilots[0].owner.index());
    let tank = place(&mut state, Vec2::X, OWN);
    // Out a little over 2 units beyond hatch 0's floor.
    stand_beside(&mut state, 0, tank, 1.6);
    let exclude = Some(pilot_physics_id(PlayerId::PLAYER_1));
    let floor = state.tank_hatches(tank, exclude).unwrap().1[0].unwrap();
    let pilot = state.spaceling_snapshot(0).unwrap().motion.position;
    let reach = pilot.distance_to(floor.point);
    assert!(reach > 2.0 && reach < 3.0, "{reach}");
    assert_eq!(state.tank_target(0), Some(tank));
    assert_eq!(state.player_hud(0).prompt.map(|prompt| prompt.title), None);
    interact(&mut state);
    assert_eq!(state.pilots[0].last_transfer, TransferResult::TooFar);
    assert_eq!(state.location(0), PilotLocation::OnFoot);
    assert_eq!(lease(&state, tank), Some(TankLease::Ai));
}

/// A press from a pilot hopping beside its still tank asks the tank to wait,
/// and the pilot boards once it has landed and settled.
#[test]
fn a_pilot_hopping_beside_its_tank_boards_once_it_has_landed() {
    let (mut state, tank) = beside_own_tank(round());
    let body = state.pilots[0].body().unwrap().body();
    let ground = motion::SurfaceFrame::read(&state.world.physics, 0);
    let world = &mut state.world.physics.world;
    let pilot = world.motion(body).unwrap();
    let up = (pilot.position - ground.position).normalized();
    let hop = motion::point_velocity(ground, pilot.position) + up * 4.0;
    assert!(world.set_velocity(body, hop, pilot.angular_velocity, true));
    assert_eq!(state.transfer_readiness(0), TransferResult::MustBeSupported);
    interact(&mut state);
    assert_eq!(
        state.pilots[0].last_transfer,
        TransferResult::BoardingRequested
    );
    let requested = state.pilots[0].last_transfer_tick.unwrap();
    let mut airborne = false;
    while state.location(0) == PilotLocation::OnFoot {
        assert_eq!(
            state.pilots[0].last_transfer,
            TransferResult::BoardingRequested
        );
        assert!(state.world.tick < requested + 120);
        airborne |= !state.spaceling_snapshot(0).unwrap().grounded();
        idle(&mut state, 1);
    }
    assert!(airborne);
    assert_eq!(state.pilots[0].last_transfer, TransferResult::Boarded);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
}

/// A pilot can't get out of its tank while the tank moves, and stays in it.
#[test]
fn a_pilot_cannot_get_out_of_a_moving_tank() {
    let (mut state, tank) = beside_own_tank(round());
    interact(&mut state);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    idle(&mut state, 1);
    lift(&mut state, tank);
    assert_eq!(state.transfer_readiness(0), TransferResult::TankNotSettled);
    interact(&mut state);
    assert_eq!(
        state.pilots[0].last_transfer,
        TransferResult::TankNotSettled
    );
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    let id = state.pilots[0].id;
    assert_eq!(lease(&state, tank), Some(TankLease::Crewed(id)));
}

/// A pilot gets out of its tank through the other hatch while another pilot
/// stands at the first.
#[test]
fn a_pilot_gets_out_through_the_other_hatch_while_another_stands_at_one() {
    let (mut state, tank) = beside_own_tank(round());
    interact(&mut state);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    stand_beside(&mut state, 1, tank, 1.0);
    interact(&mut state);
    assert_eq!(state.pilots[0].last_transfer, TransferResult::Exited);
    let hull = chassis(&state, tank);
    let right = Vec2::X.rotate_radians(hull.angle);
    let other = state.spaceling_snapshot(1).unwrap().motion.position;
    let out = state.spaceling_snapshot(0).unwrap().motion.position;
    assert!((other - hull.position).dot(right) > 0.0);
    assert!((out - hull.position).dot(right) < 0.0);
}

/// A pilot whose tank's hatches are both blocked stays in while another
/// pilot stands on the roof nearer the room over the hull than a pilot's
/// height, though clear of it, and gets out there once the other has gone.
#[test]
fn a_pilot_stays_in_while_another_stands_beside_the_room_over_its_hull() {
    let (mut state, tank) = beside_own_tank(round());
    interact(&mut state);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    let spec = SurfaceSortieState::spec();
    let roof = physics::tank_spec().chassis_half_height;
    // Where a pilot gets out over the hull, which stands upright, the way up
    // there, and the way across the hull.
    let over = |state: &SurfaceSortieState| {
        let hull = chassis(state, tank);
        let up = planet_up(state, hull.position);
        let spot = hull.position + up * (roof + spec.half_height() + 0.12);
        (spot, up, Vec2::new(up.y, -up.x))
    };
    let (spot, up, across) = over(&state);
    stand_at(&mut state, 1, spot + across * 0.6, up);
    // The blocks stay fixed as the planet turns, so they go beyond the hull's
    // ends only now, steps before the ground could carry the tank against one.
    block(&mut state, tank, &[(3.5, -0.4), (-3.5, -0.4)]);
    idle(&mut state, 2);
    let (spot, up, across) = over(&state);
    let other = state.spaceling_snapshot(1).unwrap().motion.position;
    let apart = (other - spot).dot(across).abs();
    assert!(apart > spec.radius * 2.0 + 0.04, "{apart}");
    assert!(
        other.distance_to(spot) < spec.half_height() * 2.0,
        "{other:?}"
    );
    assert!(state.world.physics.world.capsule_is_clear(
        spot,
        rotation_for_direction(up),
        spec.half_segment,
        spec.radius + 0.04,
        spec.collision_groups,
    ));
    interact(&mut state);
    assert_eq!(state.pilots[0].last_transfer, TransferResult::ExitBlocked);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    back_aboard(&mut state, 1);
    idle(&mut state, 2);
    interact(&mut state);
    assert_eq!(state.pilots[0].last_transfer, TransferResult::Exited);
    let (spot, _, across) = over(&state);
    let out = state.spaceling_snapshot(0).unwrap().motion.position;
    assert!((out - spot).dot(across).abs() < 0.5, "{out:?}");
}

/// A destroyed tank lying on its roof has an open hatch too.
#[test]
fn a_destroyed_tank_on_its_roof_puts_its_pilot_out_at_a_hatch() {
    let mut state = round();
    let tank = place(&mut state, Vec2::X, OWN);
    roll_over(&mut state, tank);
    ride(&mut state, 0, tank);
    destroy(&mut state, tank);
    idle(&mut state, 1);
    assert_eq!(state.location(0), PilotLocation::OnFoot);
    let hull = state.world.tank_losses[0].chassis.unwrap();
    let pilot = state.spaceling_snapshot(0).unwrap().motion;
    let local = (pilot.position - hull.position).rotate_radians(-hull.angle);
    assert!(
        local.x.abs() > physics::tank_spec().chassis_half_width,
        "{local:?}"
    );
    assert!(
        Vec2::Y
            .rotate_radians(pilot.angle)
            .dot(planet_up(&state, pilot.position))
            > 0.99
    );
    idle(&mut state, 120);
    let snapshot = state.spaceling_snapshot(0).unwrap();
    assert!(snapshot.grounded(), "{:?}", state.observation(0));
}

/// A pilot gets out of its tank lying still on its roof, and boards it
/// again there.
#[test]
fn a_pilot_gets_out_of_its_tank_lying_on_its_roof() {
    let mut state = round();
    let tank = place(&mut state, Vec2::X, OWN);
    roll_over(&mut state, tank);
    ride(&mut state, 0, tank);
    assert_eq!(state.transfer_readiness(0), TransferResult::Ready);
    interact(&mut state);
    assert_eq!(state.pilots[0].last_transfer, TransferResult::Exited);
    assert_eq!(lease(&state, tank), Some(TankLease::Ai));
    idle(&mut state, 60);
    let snapshot = state.spaceling_snapshot(0).unwrap();
    assert!(
        snapshot.grounded() && snapshot.balance == SpacelingBalance::Balanced,
        "{:?}",
        state.observation(0)
    );
    assert_eq!(state.tank_target(0), Some(tank));
    assert_eq!(state.transfer_readiness(0), TransferResult::Ready);
    interact(&mut state);
    assert_eq!(state.pilots[0].last_transfer, TransferResult::Boarded);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
}

/// A tank resting on its end has no floor beside either hatch, so its pilot
/// gets out over its hull but can't board it again.
#[test]
fn a_pilot_gets_out_of_its_tank_resting_on_its_end_but_cannot_board_it() {
    let mut state = round();
    state.world.planets[0].wrapper_omega = 0.0;
    let tank = place(&mut state, Vec2::X, OWN);
    turn_tank(&mut state, tank, std::f32::consts::FRAC_PI_2, 0.65);
    // The wheel extends beyond the end plate. Prop the roof against rock
    // so the tank can rest on its end without rolling onto its roof.
    block(&mut state, tank, &[(1.0, 1.15), (-1.0, -2.4)]);
    idle(&mut state, 300);
    let hull = chassis(&state, tank);
    let up = planet_up(&state, hull.position);
    let roof = Vec2::Y.rotate_radians(hull.angle);
    assert!(roof.dot(up).abs() < 0.1, "{hull:?}");
    assert!(state.tank_still(tank, false));
    assert!(
        state
            .tank_hatches(tank, None)
            .unwrap()
            .1
            .iter()
            .all(Option::is_none)
    );
    ride(&mut state, 0, tank);
    interact(&mut state);
    assert_eq!(state.pilots[0].last_transfer, TransferResult::Exited);
    let out = state.spaceling_snapshot(0).unwrap().motion.position;
    let reach = physics::tank_spec().chassis_half_width;
    assert!((out - hull.position).dot(up) > reach, "{out:?}");
    idle(&mut state, 60);
    assert_eq!(state.tank_target(0), None);
    interact(&mut state);
    assert_eq!(state.location(0), PilotLocation::OnFoot);
    assert_eq!(lease(&state, tank), Some(TankLease::Ai));
}

/// A pilot whose tank's hatches are both blocked gets out over its hull, and
/// stays in the tank while that is blocked too.
#[test]
fn a_pilot_gets_out_over_the_hull_when_both_hatches_are_blocked() {
    let (mut state, tank) = beside_own_tank(round());
    interact(&mut state);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    // A block beyond each end of the hull, and one over its roof.
    let blocks = block(&mut state, tank, &[(3.5, -0.4), (-3.5, -0.4), (0.0, 2.1)]);
    idle(&mut state, 2);
    assert_eq!(state.transfer_readiness(0), TransferResult::ExitBlocked);
    interact(&mut state);
    assert_eq!(state.pilots[0].last_transfer, TransferResult::ExitBlocked);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    assert_eq!(state.player_hud(0).prompt.unwrap().title, "Exit blocked");
    let view = state.mission_observation(0, None);
    let p = &view.local.combat.recovery.flight.pilot;
    assert_eq!(p.transfer_tank, Some(tank));
    assert_eq!(p.transfer, TransferResult::ExitBlocked);
    assert_eq!(view.tanks[0].station.unwrap().hatches, [None; 2]);
    // The pilot hears as much while its ship stands anything but landed.
    state.pilots[0].landing.phase = LandingPhase::Flying;
    assert_eq!(state.player_hud(0).prompt.unwrap().title, "Exit blocked");
    assert!(state.world.physics.world.remove_entity(blocks[2]));
    idle(&mut state, 2);
    assert_eq!(state.transfer_readiness(0), TransferResult::Ready);
    assert_eq!(state.player_hud(0).prompt.unwrap().title, "In your tank");
    interact(&mut state);
    assert_eq!(state.pilots[0].last_transfer, TransferResult::Exited);
    let hull = chassis(&state, tank);
    let up = planet_up(&state, hull.position);
    let pilot = state.spaceling_snapshot(0).unwrap().motion;
    let offset = pilot.position - hull.position;
    let roof = physics::tank_spec().chassis_half_height;
    assert!(offset.dot(up) > roof + SurfaceSortieState::spec().half_height());
    assert!(offset.dot(Vec2::new(up.y, -up.x)).abs() < 0.5, "{offset:?}");
}

/// A request waits on through steps in which the ground changes, though no
/// floor can be found at the tank's hatches until each change is indexed.
#[test]
fn a_request_waits_through_changes_to_the_ground() {
    let (mut state, tank) = beside_own_tank(lab());
    lift(&mut state, tank);
    interact(&mut state);
    assert_eq!(
        state.pilots[0].last_transfer,
        TransferResult::BoardingRequested
    );
    for _ in 0..10 {
        state.world.physics.material_queries_dirty = true;
        lift(&mut state, tank);
        idle(&mut state, 1);
        assert_eq!(
            state.pilots[0].last_transfer,
            TransferResult::BoardingRequested
        );
    }
    for _ in 0..100 {
        if state.location(0) != PilotLocation::OnFoot {
            break;
        }
        idle(&mut state, 1);
    }
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
}

/// A pilot riding a still tank rests where the tank does, not where its ship
/// stands.
#[test]
fn a_pilot_riding_a_still_tank_rests_where_the_tank_does() {
    let (mut state, tank) = beside_own_tank(round());
    interact(&mut state);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    idle(&mut state, 60);
    let (on_foot, anchor) = state.pilots[0].idle_anchor.unwrap();
    assert!(!on_foot);
    let frame = state.planet_motion(0);
    let local = (chassis(&state, tank).position - frame.position).rotate_radians(-frame.angle);
    assert!(local.distance_to(anchor) < 0.05, "{local:?} {anchor:?}");
    assert!(state.pilots[0].motion_metrics.idle_drift < 0.05);
    // Once the tank slides, the pilot no longer rests.
    slide(&mut state, tank, 1.5);
    idle(&mut state, 1);
    assert_eq!(state.pilots[0].idle_anchor, None);
}

/// A pilot can't get out of its tank in a step in which the ground changed,
/// as no floor can be found at the tank's hatches until the change is
/// indexed, and gets out in the next.
#[test]
fn a_pilot_cannot_get_out_in_a_step_in_which_the_ground_changed() {
    let (mut state, tank) = beside_own_tank(round());
    interact(&mut state);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    idle(&mut state, 30);
    state.world.physics.material_queries_dirty = true;
    assert_eq!(state.transfer_readiness(0), TransferResult::ExitBlocked);
    interact(&mut state);
    assert_eq!(state.pilots[0].last_transfer, TransferResult::ExitBlocked);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    idle(&mut state, 1);
    interact(&mut state);
    assert_eq!(state.pilots[0].last_transfer, TransferResult::Exited);
}

/// A pilot in a moving tank hears in a step in which the ground changed that
/// its exit is blocked, as it would in a resting tank, whose contacts with
/// the changed ground can't be found in that step.
#[test]
fn a_pilot_in_a_moving_tank_hears_its_exit_is_blocked_as_the_ground_changes() {
    let (mut state, tank) = beside_own_tank(round());
    interact(&mut state);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    idle(&mut state, 30);
    lift(&mut state, tank);
    assert_eq!(state.transfer_readiness(0), TransferResult::TankNotSettled);
    state.world.physics.material_queries_dirty = true;
    assert_eq!(state.transfer_readiness(0), TransferResult::ExitBlocked);
    interact(&mut state);
    assert_eq!(state.pilots[0].last_transfer, TransferResult::ExitBlocked);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    assert_eq!(state.player_hud(0).prompt.unwrap().title, "Exit blocked");
    idle(&mut state, 1);
    lift(&mut state, tank);
    assert_eq!(state.transfer_readiness(0), TransferResult::TankNotSettled);
    assert_eq!(state.player_hud(0).prompt.unwrap().title, "Tank moving");
}

/// A pilot can't get out of its tank in the air, though the tank hangs still
/// at the top of its flight.
#[test]
fn a_pilot_cannot_get_out_of_its_tank_in_the_air() {
    let mut state = round();
    let tank = place(&mut state, Vec2::X, OWN);
    ride(&mut state, 0, tank);
    idle(&mut state, 30);
    assert_eq!(state.transfer_readiness(0), TransferResult::Ready);
    turn_tank(&mut state, tank, 0.0, 3.0);
    idle(&mut state, 1);
    let hull = chassis(&state, tank);
    let ground = motion::SurfaceFrame::read(&state.world.physics, 0);
    let falling = hull.linear_velocity - motion::point_velocity(ground, hull.position);
    assert!(falling.length() < crate::tanks::STILL_SPEED, "{falling:?}");
    assert_eq!(state.transfer_readiness(0), TransferResult::TankNotSettled);
}

/// A destroyed tank lying half over puts its pilot out clear of the debris of
/// the wheel that rises beside the line up through its hull.
#[test]
fn a_destroyed_tank_lying_half_over_puts_its_pilot_out_clear_of_its_wheels() {
    let mut state = round();
    let tank = place(&mut state, Vec2::X, OWN);
    turn_tank(&mut state, tank, 0.75 * std::f32::consts::PI, 4.0);
    // Both wheels hang at the far end of their travel, where the upper one's
    // debris comes nearest the pilot.
    let hull = chassis(&state, tank);
    let rover = physics::tank_spec();
    let length = rover.suspension_rest_length + rover.suspension_travel;
    for &body in &state.world.tank_bodies(tank).unwrap()[1..] {
        let world = &mut state.world.physics.world;
        let motion = world.motion(body).unwrap();
        let side = (motion.position - hull.position)
            .rotate_radians(-hull.angle)
            .x
            .signum();
        let end = Vec2::new(
            side * rover.wheel_offset,
            rover.suspension_anchor_height - length,
        );
        let position = hull.position + end.rotate_radians(hull.angle);
        assert!(world.set_pose(body, position, motion.angle, true));
    }
    ride(&mut state, 0, tank);
    let world = &state.world.physics.world;
    let wheels: Vec<Vec2> = state.world.tank_bodies(tank).unwrap()[1..]
        .iter()
        .map(|&body| world.motion(body).unwrap().position)
        .collect();
    destroy(&mut state, tank);
    idle(&mut state, 1);
    assert_eq!(state.location(0), PilotLocation::OnFoot);
    let pilot = state.spaceling_snapshot(0).unwrap().motion;
    let spec = SurfaceSortieState::spec();
    let segment = Vec2::Y.rotate_radians(pilot.angle) * spec.half_segment;
    for wheel in wheels {
        // The point of the pilot's segment nearest the wheel's middle.
        let along =
            ((wheel - pilot.position).dot(segment) / segment.length_squared()).clamp(-1.0, 1.0);
        // Even the whole wheel clears the pilot.
        let gap = wheel.distance_to(pilot.position + segment * along)
            - spec.radius
            - physics::tank_spec().wheel_radius;
        assert!(gap > 0.0, "{gap}");
    }
}

/// A destroyed tank with no room over its hull puts its pilot out at a
/// hatch.
#[test]
fn a_destroyed_tank_with_no_room_over_its_hull_puts_its_pilot_out_at_a_hatch() {
    let (mut state, tank) = beside_own_tank(round());
    interact(&mut state);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    block(&mut state, tank, &[(0.0, 2.1)]);
    idle(&mut state, 2);
    destroy(&mut state, tank);
    idle(&mut state, 1);
    assert_eq!(state.location(0), PilotLocation::OnFoot);
    let hull = state.world.tank_losses[0].chassis.unwrap();
    let pilot = state.spaceling_snapshot(0).unwrap().motion;
    let local = (pilot.position - hull.position).rotate_radians(-hull.angle);
    assert!(
        local.x.abs() > physics::tank_spec().chassis_half_width,
        "{local:?}"
    );
}

/// A pilot boards at the nearest entrance or hatch it stands within reach
/// of, or if it stands within reach of none, at the one it stands nearest to
/// reaching. Of two as near, it boards its ship, then the tank weighed
/// first.
#[test]
fn a_pilot_boards_the_nearest_within_reach_or_else_the_nearest_to_reaching() {
    use super::super::tank_access::{Approach, TANK_BOARDING_RANGE};
    let ship = |distance| Approach::new(distance, BOARDING_RANGE);
    let tank = |distance| Approach::new(distance, TANK_BOARDING_RANGE);
    // Nearer a hatch beyond its reach than an entrance within its own.
    assert!(ship(2.6).before(tank(2.4)));
    // Within reach of both, and nearer the hatch.
    assert!(tank(1.0).before(ship(1.9)));
    assert!(!ship(1.9).before(tank(1.0)));
    // Within reach of neither, and nearer reaching the entrance, then the
    // hatch.
    assert!(ship(3.2).before(tank(2.5)));
    assert!(tank(2.1).before(ship(3.5)));
    // Of two as near, neither comes before the other.
    assert!(!tank(1.5).before(ship(1.5)));
    assert!(!tank(2.5).before(ship(3.5)));
    assert!(!tank(1.0).before(tank(1.0)));
    // The press goes to the tank that comes before the ship and every other
    // tank, or else to the ship. Of two as near, the ship comes first, then
    // the tank weighed first.
    let choose = |ship, tanks: &[(Approach, u8)]| Approach::choose(ship, tanks.iter().copied());
    assert_eq!(
        choose(Some(ship(1.5)), &[(tank(1.0), 1), (tank(0.5), 2)]),
        Some(2)
    );
    assert_eq!(choose(Some(ship(0.5)), &[(tank(1.0), 1)]), None);
    assert_eq!(choose(None, &[(tank(2.5), 1)]), Some(1));
    assert_eq!(choose(Some(ship(1.5)), &[(tank(1.5), 1)]), None);
    assert_eq!(choose(None, &[(tank(1.0), 1), (tank(1.0), 2)]), Some(1));
}

/// A pilot sliding along the ground beside its tank must settle before it
/// can board it.
#[test]
fn a_pilot_sliding_beside_its_tank_must_settle_to_board_it() {
    let (mut state, _) = beside_own_tank(round());
    assert_eq!(state.transfer_readiness(0), TransferResult::Ready);
    let body = state.pilots[0].body().unwrap().body();
    let ground = motion::SurfaceFrame::read(&state.world.physics, 0);
    let world = &mut state.world.physics.world;
    let pilot = world.motion(body).unwrap();
    let up = (pilot.position - ground.position).normalized();
    let sliding = motion::point_velocity(ground, pilot.position) + Vec2::new(up.y, -up.x) * 3.0;
    assert!(world.set_velocity(body, sliding, pilot.angular_velocity, true));
    let snapshot = state.spaceling_snapshot(0).unwrap();
    assert!(snapshot.grounded() && snapshot.balance == SpacelingBalance::Balanced);
    assert_eq!(state.transfer_readiness(0), TransferResult::MustBeSupported);
}

#[test]
fn atmosphere_observation_follows_the_pilot_from_foot_to_moving_chassis() {
    let (mut state, tank) = beside_own_tank(round());
    state.world.atmospheres =
        vec![crate::atmosphere::Profile::Thick; state.planets().len()].into_boxed_slice();
    let walking = state.pilot_observation(0, None);
    assert_eq!(walking.location, PilotLocation::OnFoot);
    let air = walking.atmosphere.unwrap();
    assert!(air.density > 0.);
    interact(&mut state);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    slide(&mut state, tank, 8.0);
    let riding = state.pilot_observation(0, None);
    assert_eq!(riding.flight_acceleration(), riding.gravity);
    let tank_air = riding.atmosphere.unwrap();
    assert_ne!(tank_air.body, air.body);
    assert!(tank_air.relative_velocity.length() > 7.);
    assert!(tank_air.acceleration.dot(tank_air.relative_velocity) < 0.);
}
