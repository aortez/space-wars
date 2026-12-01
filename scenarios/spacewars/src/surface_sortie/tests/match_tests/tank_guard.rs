//! A tank's guard (#240) on the material planet: it strikes what it sees from
//! where its tank stands, one round at a time, and turns to the next opponent
//! once one is destroyed.

use super::tank_shots::{FIRST, GOVERNMENT, field, place, shots};
use super::*;
use crate::{
    Allegiance,
    tanks::{
        GUARD_PLAN_TICKS, GUARD_RANGE, GuardHold, GuardObservation, MAX_OPPONENTS, START_ELEVATION,
        STILL_TICKS, ShotBody, TankId, TankShot,
    },
};
use engine_rapier::cannon::bracket::RAISE;

const SECOND: Allegiance = Allegiance::Player(PlayerId::PLAYER_2);

/// A government tank at arc -3 with a guard, among a first player's tank at
/// 9.5, a second player's at -22.7 and a tank of its own side at 22.7. The
/// first player's tank stands about 11.3 from the guard's, beyond the
/// clearance that keeps the blast of a round that strikes it off the guard's
/// tank.
struct Fight {
    state: SurfaceSortieState,
    guard: TankId,
    near: TankId,
    far: TankId,
    friend: TankId,
    /// The tick as the guard was given.
    armed: u64,
}

fn fight() -> Fight {
    let mut state = field();
    let guard = place(&mut state, -3.0, GOVERNMENT);
    let near = place(&mut state, 9.5, FIRST);
    let far = place(&mut state, -22.7, SECOND);
    let friend = place(&mut state, 22.7, GOVERNMENT);
    idle(&mut state, 60);
    let armed = state.world.tick;
    assert!(state.world.guard_tank(guard));
    Fight {
        state,
        guard,
        near,
        far,
        friend,
        armed,
    }
}

/// What a guard's tank did over a run.
#[derive(Debug, Default, PartialEq)]
struct Run {
    /// The records of its shots, as each ended.
    ended: Vec<TankShot>,
    /// The most of its rounds in flight at once.
    most_in_flight: usize,
    /// The guard as each step left it.
    seen: Vec<GuardObservation>,
}

/// Steps `state` for `ticks`, following `tank`'s guard and shots. The guard
/// plans once every [`GUARD_PLAN_TICKS`] steps, and no step looks along more
/// sight lines than a tank tells opponents.
fn run(state: &mut SurfaceSortieState, tank: TankId, ticks: usize) -> Run {
    let mut run = Run::default();
    let mut planned = None;
    for step in 0..ticks {
        idle(state, 1);
        let work = state.world.tank_work();
        assert!(work.guard_plans <= 1, "{work:?}");
        if work.guard_plans == 1 {
            let since = planned.map(|last| step - last);
            let every = GUARD_PLAN_TICKS as usize;
            assert!(since.is_none_or(|since| since == every), "{since:?}");
            planned = Some(step);
        }
        assert!(work.sight_casts <= MAX_OPPONENTS, "{work:?}");
        let records = shots(state, tank);
        let flying = records.iter().filter(|shot| shot.end.is_none()).count();
        run.most_in_flight = run.most_in_flight.max(flying);
        let ended = state.world.tank_shots_ended.iter();
        run.ended
            .extend(ended.filter(|shot| shot.tank == tank).cloned());
        run.seen.extend(state.world.tank_guard(tank));
    }
    run
}

/// A guard strikes the nearest opponent it sees until the opponent is
/// destroyed, then the next, one round at a time and only once its tank has
/// stood still. Its barrel rises for the near tank, which the start elevation
/// would carry past, and turns to face the far one. A tank of its own side is
/// never its target, and its rounds spare its own tank. With no opponent left
/// in sight, it holds its fire.
#[test]
fn a_guard_strikes_each_opponent_it_sees_in_turn() {
    let Fight {
        mut state,
        guard,
        near,
        far,
        friend,
        armed,
    } = fight();
    let run = run(&mut state, guard, 2400);
    assert!(state.world.tank_snapshot(near).is_none());
    assert!(state.world.tank_snapshot(far).is_none());
    assert!(state.world.tank_snapshot(friend).is_some());
    assert_eq!(run.most_in_flight, 1);

    let at = |tank| Some(ShotBody::Tank(tank));
    let (on_near, on_far): (Vec<_>, Vec<_>) =
        run.ended.iter().partition(|shot| shot.target == at(near));
    assert!(!on_near.is_empty() && !on_far.is_empty());
    assert!(on_far.iter().all(|shot| shot.target == at(far)));
    assert!(on_near[0].launch.tick >= armed + STILL_TICKS);
    assert!(on_near.last().unwrap().launch.tick < on_far[0].launch.tick);
    let aimed = |shot: &&TankShot, elevation: f32, facing: f32| {
        (shot.launch.elevation - elevation).abs() < 1e-4 && shot.launch.facing == facing
    };
    let raised = START_ELEVATION + RAISE;
    assert!(on_near.iter().all(|shot| aimed(shot, raised, 1.0)));
    assert!(on_far.iter().all(|shot| aimed(shot, START_ELEVATION, -1.0)));
    for shot in &run.ended {
        let harm = &shot.end.as_ref().unwrap().harm;
        assert!(
            harm.iter().any(|harm| Some(harm.body) == shot.target),
            "{shot:?}"
        );
        let own = Some(ShotBody::Tank(guard));
        assert!(harm.iter().all(|harm| Some(harm.body) != own), "{shot:?}");
    }

    // It learned from each of its rounds, and nothing it sees is left.
    let last = run.seen.last().unwrap();
    assert_eq!(last.fired as usize, run.ended.len());
    assert_eq!(last.learned, last.fired);
    assert_eq!((last.target, last.hold), (None, Some(GuardHold::NoTarget)));
    assert!(shots(&state, guard).iter().all(|shot| shot.end.is_some()));
}

/// A guard holds its fire at an opponent within its range that the planet
/// hides.
#[test]
fn a_guard_holds_its_fire_at_an_opponent_the_planet_hides() {
    let mut state = field();
    let guard = place(&mut state, 0.0, GOVERNMENT);
    let hidden = ShotBody::Tank(place(&mut state, -111.0, FIRST));
    idle(&mut state, 60);
    let opponents = state.world.tank_opponents(guard, GUARD_RANGE);
    assert!(opponents.iter().any(|opponent| opponent.body == hidden));
    assert!(state.world.guard_tank(guard));
    let run = run(&mut state, guard, 600);
    assert!(run.ended.is_empty() && run.most_in_flight == 0);
    let holds = |seen: &GuardObservation| seen.hold == Some(GuardHold::NoTarget);
    assert!(run.seen.iter().all(holds));
    assert!(run.seen.last().unwrap().plans > 0);
}

/// A guard fights the same way each time the same fight runs.
#[test]
fn a_guard_fights_the_same_way_each_time() {
    let runs: Vec<Run> = (0..2)
        .map(|_| {
            let mut fight = fight();
            run(&mut fight.state, fight.guard, 900)
        })
        .collect();
    assert!(!runs[0].ended.is_empty());
    assert_eq!(runs[0], runs[1]);
}
