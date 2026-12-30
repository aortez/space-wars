//! A normal match with its garrison (#232), played through once in each dirt
//! shape. Its seats are scripted rather than bots, so no bot's choices steer
//! it, and it checks only what small differences between hosts leave alone.
//! The test sets the ships down, or flies them, where the match needs them,
//! and plays the pilots' claims with the ordinary controls. The tank's damage
//! comes from the test too.

use super::garrison::{admitted, ground, ground_units, way_out};
use super::*;
use crate::{
    Allegiance,
    surface_sortie::{garrison::GarrisonStatus, surface_forces::SurfaceOpposition},
    tanks::{
        GuardObservation, LEASH, MAX_OPPONENTS, MOVES, ShotBody, TANK_HEALTH, TRAVEL, TankDamage,
        TankDamageCause, TankId, TankShot, TankShotId,
    },
};
use engine_common::DirtMode;
use engine_terrain::{Brush, EditMode, TerrainEdit};
use std::collections::BTreeMap;

const P1: PlayerId = PlayerId::PLAYER_1;
const P2: PlayerId = PlayerId::PLAYER_2;
const NEUTRAL: SurfaceSortieAction = SurfaceSortieAction {
    horizontal: 0.0,
    primary_held: false,
    interact_held: false,
    brake_held: false,
    claim_held: false,
};
const INTERACT: SurfaceSortieAction = SurfaceSortieAction {
    interact_held: true,
    ..NEUTRAL
};
const GOVERNMENT: Allegiance = Allegiance::INITIAL_GOVERNMENT;
const FIRST: Allegiance = Allegiance::Player(P1);
/// The match's length, which the sequence fits within on both seeds.
const LIMIT: Duration = Duration::from_secs(75);

fn step(state: &mut SurfaceSortieState, actions: [SurfaceSortieAction; 2]) {
    SurfaceSortieScenario::step(
        state,
        &[actions[0].encode(P1), actions[1].encode(P2)],
        Duration::from_secs_f64(1.0 / 60.0),
    );
}

/// A normal match on `seed` with dirt of `shape`, before its first step.
fn normal_match(seed: u64, shape: DirtMode) -> SurfaceSortieState {
    let mut state = SurfaceSortieScenario::init_material_match(seed);
    state.set_match_time_limit(Some(LIMIT));
    state.enable_dirt_mode(shape);
    state
}

/// A normal match, its garrison's tank, and the records of the shots the tank
/// fired.
struct Match {
    state: SurfaceSortieState,
    tank: TankId,
    shots: BTreeMap<TankShotId, TankShot>,
}

impl Match {
    fn step(&mut self, actions: [SurfaceSortieAction; 2]) {
        step(&mut self.state, actions);
        self.watch();
    }

    fn idle(&mut self, ticks: usize) {
        for _ in 0..ticks {
            self.step([NEUTRAL; 2]);
        }
    }

    /// Checks after each step that the match holds one tank at most, that the
    /// tank's guard plans and looks no more than a step allows and keeps one
    /// round in flight at most, and that it drives its tank only as far and as
    /// often as it may. The guard finds its tank at its leash at its next plan,
    /// up to 6 ticks late, and the tank brakes from there, so it may stop a
    /// little beyond. Keeps the records of the tank's shots.
    fn watch(&mut self) {
        let world = &self.state.world;
        let tick = world.tick;
        assert!(world.tank_ids().count() <= 1, "{tick}");
        let work = world.tank_work();
        assert!(work.guard_plans <= 1, "{tick} {work:?}");
        assert!(work.sight_casts <= MAX_OPPONENTS, "{tick} {work:?}");
        let records: Vec<_> = world.tank_shots(self.tank).cloned().collect();
        let flying = records.iter().filter(|shot| shot.end.is_none()).count();
        assert!(flying <= 1, "{tick}");
        for shot in records {
            self.shots.insert(shot.id, shot);
        }
        if let Some(guard) = world.tank_guard(self.tank) {
            assert!(guard.from_post.abs() <= LEASH + 1.0, "{tick} {guard:?}");
            assert!(guard.travel <= TRAVEL + 0.5, "{tick} {guard:?}");
            assert!(guard.moves <= MOVES, "{tick} {guard:?}");
        }
    }

    fn claim(&self, planet: usize, seat: usize) -> PlanetClaimObservation {
        self.state.claim_observation(planet, seat).unwrap()
    }

    /// The tank's shots at `body` fired from tick `since` on.
    fn fired_at(&self, body: ShotBody, since: u64) -> Vec<&TankShot> {
        let shots = self.shots.values();
        shots
            .filter(|shot| shot.target == Some(body) && shot.launch.tick >= since)
            .collect()
    }

    /// Checks that the match hasn't ended, as the sequence needs until its last
    /// step.
    fn playing(&self) {
        let tick = self.state.world.tick;
        let outcome = self.state.match_outcome();
        assert_eq!(outcome, None, "the match ended early, by {tick}");
    }

    /// Steps until seat `seat`'s ship has settled, in a match still being
    /// played.
    fn settle(&mut self, seat: usize) {
        for ticks in 0.. {
            assert!(ticks < 300, "{:?}", self.state.observation(seat));
            self.idle(1);
            self.playing();
            if self.state.vehicle_settled(seat) {
                return;
            }
        }
    }

    /// Steps seat `seat` out of its ship, or into it.
    fn transfer(&mut self, seat: usize, to: PilotLocation) {
        let mut actions = [NEUTRAL; 2];
        actions[seat] = INTERACT;
        self.step(actions);
        assert_eq!(self.state.location(seat), to);
    }

    fn aboard(&self, seat: usize) -> PilotLocation {
        PilotLocation::Aboard(self.state.pilots[seat].vehicle)
    }

    /// Puts seat `seat`'s ship, its pilot aboard, with its center at `center`
    /// and its nose along `nose`, moving at `velocity` and turning at `spin`.
    fn put(&mut self, seat: usize, center: Vec2, nose: Vec2, velocity: Vec2, spin: f32) {
        let vehicle = self.state.pilots[seat].vehicle.0;
        let ship = &mut self.state.world.ships[vehicle];
        ship.position = center - physics::ship_pivot(ship.form);
        ship.rotation_radians = crate::rotation_for_direction(nose);
        ship.direction = nose;
        ship.velocity = velocity;
        ship.omega = physics::control_angular_velocity(ship, spin);
        let ship = self.state.world.ships[vehicle].clone();
        let physics = &mut self.state.world.physics;
        physics.reconcile_surface_vehicle(vehicle, &ship);
    }

    /// Sets seat `seat`'s ship, its pilot aboard, down on the ground of planet
    /// `index` under `up`, at rest on that ground, and waits for it to settle
    /// there.
    fn land(&mut self, seat: usize, index: usize, up: Vec2) {
        let at = ground(&self.state, index, up).expect("ground under the ship");
        let center = at + up * 5.8;
        let physics = &self.state.world.physics;
        let planet = physics.planet_body(index);
        let velocity = physics.world.velocity_at_point(planet, center).unwrap();
        let spin = physics.world.motion(planet).unwrap().angular_velocity;
        self.put(seat, center, up, velocity, spin);
        self.settle(seat);
        assert_eq!(self.state.pilots[seat].planet, index);
    }

    /// Flies seat `seat`'s ship, its pilot aboard, `height` from planet
    /// `index`'s center, round it from bearing `from` to bearing `to` in the
    /// planet's turning frame, at `speed` against its ground, in a match still
    /// being played. `each` checks the match after every step.
    fn pass(
        &mut self,
        seat: usize,
        index: usize,
        height: f32,
        [from, to]: [f32; 2],
        speed: f32,
        mut each: impl FnMut(&Match),
    ) {
        let turn = speed / height * (to - from).signum();
        let ticks = ((to - from) / turn * 60.0).round() as usize;
        for tick in 0..ticks {
            let frame = motion::SurfaceFrame::read(&self.state.world.physics, index);
            let bearing = from + turn * tick as f32 / 60.0 + frame.angle;
            let out = Vec2::Y.rotate_radians(bearing);
            let along = Vec2::new(-out.y, out.x) * turn.signum();
            let offset = out * height;
            let ground =
                frame.linear_velocity + Vec2::new(-offset.y, offset.x) * frame.angular_velocity;
            let center = frame.position + offset;
            let velocity = ground + along * speed;
            self.put(seat, center, along, velocity, frame.angular_velocity);
            let mut inputs = [NEUTRAL; 2];
            if self.state.location(1 - seat) == PilotLocation::OnFoot
                && self.state.pilots[1 - seat].controls_armed
                && self.state.world.planets[index].owner_id != Some(1 - seat)
            {
                inputs[1 - seat].claim_held = true;
            }
            self.step(inputs);
            self.playing();
            each(self);
        }
    }
}

/// The bearing of `way`, a way out from planet `index`'s center, in the
/// planet's turning frame.
fn bearing(state: &SurfaceSortieState, index: usize, way: Vec2) -> f32 {
    let frame = motion::SurfaceFrame::read(&state.world.physics, index);
    libm::atan2f(way.y, way.x) - core::f32::consts::FRAC_PI_2 - frame.angle
}

/// Plays a normal match on `seed`, with dirt of `shape`, through #232's
/// sequence, and returns the guard as it was before the first seat's ship
/// landed near its tank, and as the tank fired its first round at that ship:
///
/// - Before play, the match plans its garrison for the planet where no seat
///   starts. Its second step admits the tank, whole and the government's, and
///   once its wheels touch the ground, its planet is defended against both
///   seats and the other two are not. Both seats' observations list the tank.
/// - The second seat claims its own planet, which no tank holds.
/// - The first seat lands on the far side of the tank's planet: beyond the
///   guard's reach on a large planet, and on a small one hidden from the tank
///   by the ground, a little farther off than the guard sets out for an
///   opponent it can't see. The live tank blocks its claim from there, and
///   fires at neither its pilot nor its ship.
/// - The first seat lands 27 units round the planet from the tank, and the
///   tank fires on its ship unprovoked. The first seat lands on the far side
///   again.
/// - The test charges a quarter of the tank's health to the first seat's
///   laser. The second seat's flag then loses its footing, and its planet goes
///   neutral, while the tank keeps its side and damage and goes on holding its
///   own planet.
/// - The second seat's ship flies past over the tank, and the tank fires on
///   it, while the first seat's claim stays blocked.
/// - The test charges the rest of the tank's health to the first seat's
///   laser, which destroys it. Nothing replaces it, and the match goes on.
///   The first seat's claim takes its ordinary course with the second seat's
///   ship flying low beside it.
/// - At the time limit, the first seat wins by the planet it took from the
///   garrison, and a rematch on the seed admits a fresh garrison where this
///   one stood.
fn play(seed: u64, shape: DirtMode) -> [GuardObservation; 2] {
    let mut state = normal_match(seed, shape);
    let garrison = state.garrison().unwrap();
    assert_eq!(garrison.planet, Some(1));
    assert_eq!(garrison.status, GarrisonStatus::Planned);
    step(&mut state, [NEUTRAL; 2]);
    step(&mut state, [NEUTRAL; 2]);
    let (tank, site) = admitted(&state);
    let admission = state.garrison().unwrap().status;
    let snapshot = state.world.tank_snapshot(tank).unwrap();
    assert_eq!(site, 0);
    assert_eq!(snapshot.allegiance, GOVERNMENT);
    assert_eq!(snapshot.health, TANK_HEALTH);
    let mut game = Match {
        state,
        tank,
        shots: BTreeMap::new(),
    };
    let mut steps = 0;
    while (0..2).any(|seat| ground_units(&game.state, 1, seat) == 0) {
        assert!(steps < 15);
        game.idle(1);
        steps += 1;
    }
    for seat in 0..2 {
        let o = game.state.mission_observation(seat, None);
        assert_eq!(o.tanks.len(), 1);
        let seen = o.tanks[0];
        assert_eq!((seen.id, seen.hostile, seen.planet), (tank, true, Some(1)));
        assert_eq!(seen.health_fraction, 1.0);
        for planet in [0, 2] {
            assert_eq!(ground_units(&game.state, planet, seat), 0);
        }
    }

    game.settle(1);
    game.transfer(1, PilotLocation::OnFoot);
    game.idle(1);
    let mut ticks = 0;
    while game.state.world.planets[2].owner_id.is_none() {
        assert!(ticks < 600, "{:?}", game.claim(2, 1));
        game.step([
            NEUTRAL,
            SurfaceSortieAction {
                claim_held: true,
                ..NEUTRAL
            },
        ]);
        ticks += 1;
    }
    game.idle(1);
    assert_eq!(game.state.world.planets[2].owner_id, Some(1));
    let base = game.state.base_project(2).unwrap();
    assert_eq!(base.owner, Some(P2));
    assert!(base.id.is_some() || game.state.base_search(2).is_some());
    game.transfer(1, game.aboard(1));

    game.land(0, 1, -way_out(&game.state, 1, tank));
    game.transfer(0, PilotLocation::OnFoot);
    let hidden = game.state.world.tick;
    game.idle(300);
    let claim = game.claim(1, 0);
    assert_eq!(claim.status, PlanetClaimStatus::OpposingSurfaceForces);
    assert_eq!(
        claim.opposition,
        SurfaceOpposition {
            ground_units: 1,
            ..Default::default()
        }
    );
    assert_eq!((claim.progress, claim.flag), (0.0, None));
    assert_eq!(game.state.world.planets[1].owner_id, None);
    assert_eq!(
        game.state.base_project(1).unwrap().phase,
        BasePhase::WaitingForClaim
    );
    assert!(game.state.base_search(1).is_none());
    assert!(game.fired_at(ShotBody::Spaceling(0), hidden).is_empty());
    assert!(game.fired_at(ShotBody::Ship(0), hidden).is_empty());

    game.transfer(0, game.aboard(0));
    let before = game.state.world.tank_guard(tank).unwrap();
    // On the small planet the ground hides a ship this far round from the
    // tank, which sees it after a drive well short of its leash.
    let near = 27.0 / game.state.world.planets[1].radius;
    game.land(0, 1, way_out(&game.state, 1, tank).rotate_radians(near));
    let landed = game.state.world.tick;
    let mut fired = None;
    let mut ticks = 0;
    while game
        .fired_at(ShotBody::Ship(0), landed)
        .first()
        .is_none_or(|shot| shot.end.is_none())
    {
        assert!(ticks < 1200, "{:?}", game.state.world.tank_guard(tank));
        game.idle(1);
        if fired.is_none() && !game.fired_at(ShotBody::Ship(0), landed).is_empty() {
            fired = game.state.world.tank_guard(tank);
        }
        ticks += 1;
    }
    game.land(0, 1, -way_out(&game.state, 1, tank));
    game.transfer(0, PilotLocation::OnFoot);

    let worn = TankDamage {
        tick: game.state.world.tick + 1,
        cause: TankDamageCause::Laser,
        amount: 25.0,
        source: Some(FIRST),
    };
    game.state.world.physics.tanks.damage(tank, worn);
    game.idle(1);
    // The cell the flag stands on, found as a pilot's footing is.
    let flag = game.claim(2, 1).flag.unwrap();
    let frame = motion::SurfaceFrame::read(&game.state.world.physics, 2);
    let terrain = &game.state.world.terrain.planets[&2];
    let footing = terrain.geometry.contact_cell(
        &terrain.field,
        (flag.position - frame.position).rotate_radians(-frame.angle),
        flag.normal.rotate_radians(-frame.angle),
    );
    let edit = TerrainEdit {
        brush: Brush::Circle {
            center: footing.unwrap(),
            radius: 1,
        },
        mode: EditMode::Remove,
    };
    game.state.world.queue_planet_edit(2, edit).unwrap();
    game.idle(240);
    assert_eq!(game.state.world.planets[2].owner_id, None);
    assert_eq!(game.claim(2, 1).neutralizations, 1);
    let snapshot = game.state.world.tank_snapshot(tank).unwrap();
    assert_eq!(snapshot.allegiance, GOVERNMENT);
    assert_eq!(
        (snapshot.health, snapshot.last_damage),
        (TANK_HEALTH - 25.0, Some(worn))
    );
    assert!(game.state.world.tank_guard(tank).is_some());
    for seat in 0..2 {
        assert_eq!(ground_units(&game.state, 1, seat), 1);
    }

    // The pass runs 50 above the barrel's pivot, round the planet 0.6 radians
    // either side of the tank.
    let over = bearing(&game.state, 1, way_out(&game.state, 1, tank));
    let center = game.state.world.planets[1].position;
    let height = snapshot.mount_position.distance_to(center) + 50.0;
    let passing = game.state.world.tick;
    game.pass(1, 1, height, [over - 0.6, over + 0.6], 6.0, |game| {
        let claim = game.claim(1, 0);
        assert_eq!((claim.progress, claim.owner), (0.0, None), "{claim:?}");
        let opposition = SurfaceOpposition {
            ground_units: 1,
            ..Default::default()
        };
        assert_eq!(claim.opposition, opposition, "{claim:?}");
    });
    assert!(!game.fired_at(ShotBody::Ship(1), passing).is_empty());
    game.land(1, 2, Vec2::Y);

    let health = game.state.world.tank_snapshot(tank).unwrap().health;
    let destroyed = TankDamage {
        tick: game.state.world.tick + 1,
        cause: TankDamageCause::Laser,
        amount: health,
        source: Some(FIRST),
    };
    game.state.world.physics.tanks.damage(tank, destroyed);
    game.idle(1);
    assert_eq!(game.state.world.tank_ids().count(), 0);
    let losses = &game.state.world.tank_losses;
    assert_eq!(losses.len(), 1);
    assert_eq!((losses[0].id, losses[0].damage), (tank, destroyed));
    assert_eq!(game.state.match_outcome(), None);
    // The second seat's ship flies 20 above the planet's radius, round it 0.3
    // radians either side of the first seat's pilot.
    let pilot = game.state.spaceling_snapshot(0).unwrap().motion.position;
    let center = game.state.world.planets[1].position;
    let beside = bearing(&game.state, 1, (pilot - center).normalized());
    let low = game.state.world.planets[1].radius + 20.0;
    let mut claimed = false;
    game.pass(1, 1, low, [beside - 0.3, beside + 0.3], 4.0, |game| {
        assert!(game.claim(1, 0).opposition.is_empty());
        claimed |= game.state.world.planets[1].owner_id == Some(0);
    });
    assert!(claimed);
    assert_eq!(game.state.base_project(1).unwrap().owner, Some(P1));
    assert!(game.state.base(1).is_some() || game.state.base_search(1).is_some());
    game.land(1, 2, Vec2::Y);
    while game.state.match_outcome().is_none() {
        game.idle(1);
        assert_eq!(game.state.world.tank_ids().count(), 0);
        assert_eq!(game.state.garrison().unwrap().status, admission);
    }
    let round = game.state.match_observation().unwrap();
    assert_eq!(round.outcome, Some(MatchOutcome::Winner(P1)));
    assert_eq!(round.reason, Some(match_rules::MatchEndReason::TimeLimit));
    assert_eq!(round.owned_planets, [1, 0]);

    let mut rematch = normal_match(seed, shape);
    step(&mut rematch, [NEUTRAL; 2]);
    step(&mut rematch, [NEUTRAL; 2]);
    assert_eq!(admitted(&rematch), (tank, site));
    assert!(rematch.world.tank_losses.is_empty());
    let fresh = rematch.world.tank_snapshot(tank).unwrap();
    assert_eq!(fresh.health, TANK_HEALTH);
    assert_eq!(rematch.world.planets[1].owner_id, None);
    [before, fired.unwrap()]
}

/// The whole sequence with round grains, on a planet of radius 68, where the
/// tank fires on the ship landed near it from where it was placed.
#[test]
fn a_garrison_holds_its_planet_until_destroyed_in_a_match_with_round_grains() {
    let [_, fired] = play(2, DirtMode::Round);
    assert_eq!((fired.moves, fired.travel), (0, 0.0));
}

/// The whole sequence with angular grains, on a planet of radius 20, so small
/// that the tank drives to get its shot at the ship landed near it.
#[test]
fn a_garrison_holds_its_planet_until_destroyed_in_a_match_with_angular_grains() {
    let [before, fired] = play(4, DirtMode::Angular);
    assert!(fired.moves > before.moves, "{before:?} {fired:?}");
    assert!(fired.travel > before.travel, "{before:?} {fired:?}");
}
