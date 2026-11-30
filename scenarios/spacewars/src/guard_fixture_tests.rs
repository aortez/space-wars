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
