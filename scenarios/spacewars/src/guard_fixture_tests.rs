//! Every scene of the guard fixture passes its checks with both shapes of
//! dirt, and a second scene built from the same seed replays it sample for
//! sample.

use super::*;

fn passes(case: GuardCase) {
    for shape in [DirtMode::Round, DirtMode::Angular] {
        let mut fixture = GuardFixture::new(42, shape, case);
        let mut replay = GuardFixture::new(42, shape, case);
        let trace: Vec<GuardSample> = (0..case.steps())
            .map(|_| {
                fixture.prepare_step();
                fixture.step();
                let sample = fixture.sample();
                replay.prepare_step();
                replay.step();
                assert_eq!(sample, replay.sample(), "{case:?} {shape:?}");
                sample
            })
            .collect();
        let checks = fixture.assertions(&trace);
        let failed: Vec<&str> = checks
            .iter()
            .filter(|&(_, &passed)| !passed)
            .map(|(&name, _)| name)
            .collect();
        assert!(failed.is_empty(), "{case:?} {shape:?}: {failed:?}");
    }
}

#[test]
fn a_guard_strikes_a_spaceling() {
    passes(GuardCase::Spaceling);
}

#[test]
fn a_guard_calibrates_on_a_tank() {
    passes(GuardCase::Tank);
}

#[test]
fn a_guard_attacks_a_rover() {
    passes(GuardCase::Rover);
}

#[test]
fn a_guard_strikes_a_landed_ship() {
    passes(GuardCase::Ship);
}

#[test]
fn a_guard_fires_at_a_ship_that_passes_and_goes() {
    passes(GuardCase::Pass);
}

#[test]
fn a_guard_chooses_around_its_friend() {
    passes(GuardCase::Choice);
}

#[test]
fn a_guard_holds_its_fire_at_what_the_ground_hides() {
    passes(GuardCase::Occlusion);
}

#[test]
fn a_guard_drives_a_short_way_to_fight() {
    passes(GuardCase::Pursuit);
}

#[test]
fn a_guard_holds_before_a_gap() {
    passes(GuardCase::Gap);
}

#[test]
fn a_harried_guard_keeps_firing_within_its_bounds() {
    passes(GuardCase::Harry);
}

#[test]
fn a_crowd_of_guards_stays_within_its_budget() {
    passes(GuardCase::Crowd);
}

/// A pilot taking a guarded tank ends the move its guard was making. Once
/// the pilot lets the tank go, the guard waits for it to settle again before
/// it moves it.
#[test]
fn a_guard_drops_its_move_when_a_pilot_takes_its_tank() {
    use crate::{
        surface_sortie::SpacelingId,
        tanks::{STILL_TICKS, TankLease},
    };
    let mut fixture = GuardFixture::new(42, DirtMode::Round, GuardCase::Pursuit);
    let guard = fixture.guards[0];
    let moving = |fixture: &GuardFixture| fixture.state.tank_guard(guard).unwrap().drive.is_some();
    let step = |fixture: &mut GuardFixture| {
        fixture.prepare_step();
        fixture.step();
    };
    for _ in 0..GuardCase::Pursuit.steps() {
        if moving(&fixture) {
            break;
        }
        step(&mut fixture);
    }
    assert!(moving(&fixture));
    let pilot = SpacelingId(1);
    let physics = &mut fixture.state.physics;
    assert!(
        physics
            .tanks
            .lease_to(&mut physics.world, guard, TankLease::Crewed(pilot))
    );
    assert!(!moving(&fixture));
    for _ in 0..60 {
        step(&mut fixture);
    }
    assert!(fixture.state.physics.tanks.release_lease(guard, pilot));
    for _ in 0..STILL_TICKS {
        step(&mut fixture);
        assert!(!moving(&fixture));
    }
}

/// A guard counts its tank still afresh once a pilot lets the tank go,
/// however long the tank stood still before the pilot took it.
#[test]
fn a_guard_counts_its_tank_still_afresh_after_a_pilot_lets_it_go() {
    use crate::{
        surface_sortie::SpacelingId,
        tanks::{STILL_TICKS, TankLease},
    };
    let moving =
        |fixture: &GuardFixture, guard| fixture.state.tank_guard(guard).unwrap().drive.is_some();
    let step = |fixture: &mut GuardFixture| {
        fixture.prepare_step();
        fixture.step();
    };
    // How many steps the guard takes to set out when no pilot takes its tank.
    let mut free = GuardFixture::new(42, DirtMode::Round, GuardCase::Pursuit);
    let guard = free.guards[0];
    let mut steps = 0;
    while !moving(&free, guard) {
        assert!(steps < GuardCase::Pursuit.steps());
        step(&mut free);
        steps += 1;
    }
    // A pilot takes the tank, standing still, a few steps before then, and
    // lets it go a step later.
    let mut taken = GuardFixture::new(42, DirtMode::Round, GuardCase::Pursuit);
    for _ in 0..steps - 5 {
        step(&mut taken);
    }
    assert!(!moving(&taken, guard));
    let pilot = SpacelingId(1);
    let physics = &mut taken.state.physics;
    assert!(
        physics
            .tanks
            .lease_to(&mut physics.world, guard, TankLease::Crewed(pilot))
    );
    step(&mut taken);
    assert!(taken.state.physics.tanks.release_lease(guard, pilot));
    let fired = taken.state.tank_guard(guard).unwrap().fired;
    for _ in 0..STILL_TICKS - 1 {
        step(&mut taken);
        assert!(!moving(&taken, guard));
    }
    assert_eq!(taken.state.tank_guard(guard).unwrap().fired, fired);
}
