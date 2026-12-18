use super::*;
use crate::rain::RAINING_TICKS;
use engine_common::{ClockFont, ClockFontSettings, ClockLampMode, ClockRainAmount};

/// The fight leaves its own visitor, with the ordinary rolls for getting
/// out and staying. Let it finish landing before the shower.
fn shower(font: ClockFont, seed: u64, time: [u8; 3]) -> ClockState {
    shower_with_amount(font, seed, time, ClockRainAmount::Varied)
}

fn shower_with_amount(
    font: ClockFont,
    seed: u64,
    time: [u8; 3],
    rain_amount: ClockRainAmount,
) -> ClockState {
    let mut state = ClockScenario::init(
        ClockConfig {
            aspect_ratio: 4. / 3.,
            fonts: ClockFontSettings {
                selected: font,
                rotate: false,
                ..Default::default()
            },
            lamps: ClockLampMode::Steady,
            event_profile: ClockEventProfile::Off,
            rain_amount,
            ..Default::default()
        },
        seed,
    );
    read(&mut state, time);
    act(
        &mut state,
        ClockAction::preview_event(ClockEventKind::Tanks),
    );
    while state.event_kind().is_some() {
        tick(&mut state);
    }
    for _ in 0..3 * SECOND {
        tick(&mut state);
    }
    act(&mut state, ClockAction::preview_event(ClockEventKind::Rain));
    assert_eq!(state.event_kind(), Some(ClockEventKind::Rain));
    until_phase(&mut state, Phase::Sheltering, flight::TRIP_TICKS + 1);
    state
}

fn wet_at(state: &ClockState, at: Vec2) -> bool {
    let Some(ActiveEvent::Rain(rain)) = &state.active_event else {
        panic!("expected rain");
    };
    rain.water.sample(at).is_some()
}

fn wet_boot(state: &ClockState) -> bool {
    let pilot = spaceling(state);
    wet_at(
        state,
        pilot.feet + Vec2::Y.rotate_radians(pilot.angle) * 0.05,
    )
}

/// Expect it to stay put. Measure the longest stretch of wet boots
/// and whether the water ever reached its waist.
fn wait_in_place(state: &mut ClockState) -> (u64, bool) {
    let flights = spaceling(state).flights;
    let mut wet = 0;
    let mut longest = 0;
    let mut waist = false;
    for _ in 0..RAINING_TICKS {
        tick(state);
        wet = if wet_boot(state) { wet + 1 } else { 0 };
        longest = longest.max(wet);
        let pilot = spaceling(state);
        waist |= wet_at(state, pilot.motion().position);
        assert_eq!(pilot.flights, flights);
    }
    (longest, waist)
}

#[test]
fn the_visitor_flies_from_a_flooding_perch_to_dry_cover() {
    // At 08:08, on the right side of the zero after the colon, the
    // roof sheds its water onto the pilot. The other side stays dry.
    let mut state = shower(ClockFont::Classic, 1, [8, 8, 50]);
    let first = spaceling(&state).place.block().unwrap();
    let flights = spaceling(&state).flights;
    assert_eq!(first.key, [2, 5, 3]);

    let mut wet_ticks = 0;
    let mut wet_in_flight = 0;
    let mut waiting_charge = None;
    let mut thrust = false;
    let mut landed = false;
    // A slow approach can put the boots straight into a puddle on the
    // very tick that shower() observes the landing.
    for i in 0..=RAINING_TICKS {
        if i > 0 {
            tick(&mut state);
        }
        let wet = wet_boot(&state);
        if wet {
            assert!(!landed);
            wet_ticks += 1;
            if wet_ticks == 1 {
                // Synchronizing the face while paused cannot hasten takeoff.
                let before = spaceling(&state).diagnostics();
                for _ in 0..SECOND {
                    ClockScenario::step(&mut state, &[], Duration::ZERO);
                }
                assert_eq!(spaceling(&state).diagnostics(), before);
            }
        }
        let pilot = spaceling(&state);
        assert_eq!(pilot.swim.breath_used, 0);
        assert_ne!(pilot.phase, Phase::Swimming);
        if wet_ticks < SECOND / 2 {
            assert_eq!(pilot.place, Place::Block(first));
            continue;
        }
        let here = pilot.place.block().unwrap();
        assert_eq!(here.key, [2, 0, 3]);
        assert_eq!(here.headroom, first.headroom);
        assert_eq!(pilot.flights, flights + 1);
        if pilot.phase == Phase::Sheltering {
            landed = true;
        } else {
            assert!(!landed);
            assert_eq!(pilot.phase, Phase::Flying);
            if pilot.flight.unwrap().launched {
                thrust |= pilot.jet().is_some();
                wet_in_flight += u64::from(wet);
            } else {
                // The decision comes after half a second. A depleted
                // pilot must keep its footing to recharge before lift.
                assert_eq!(pilot.perch, Some(first));
                let charge = pilot.spaceling.energy();
                if let Some(previous) = waiting_charge.replace(charge) {
                    assert!(charge > previous);
                }
            }
        }
    }
    assert!(thrust && landed);
    assert!(wet_in_flight < SECOND / 2, "{wet_in_flight}");
}

#[test]
fn it_can_reach_a_neighbor_but_does_not_hop_back_when_the_landing_floods() {
    for (seed, time, first, last, floods) in [
        (3243, [8, 18, 50], [1, 0, 3], [0, 0, 3], false),
        (6889, [20, 8, 50], [2, 5, 3], [2, 0, 3], true),
    ] {
        let mut state = shower(ClockFont::Classic, seed, time);
        let flights = spaceling(&state).flights;
        assert_eq!(spaceling(&state).diagnostics().perch, Some(first));
        let mut wet_again = 0;
        for _ in 0..RAINING_TICKS {
            tick(&mut state);
            let pilot = spaceling(&state);
            if pilot.phase == Phase::Sheltering && pilot.flights > flights && wet_boot(&state) {
                wet_again += 1;
            }
        }
        let visitor = spaceling(&state);
        assert_eq!(visitor.flights, flights + 1);
        assert_eq!(visitor.phase, Phase::Sheltering);
        assert_eq!(visitor.diagnostics().perch, Some(last));
        assert_eq!(wet_again >= SECOND / 2, floods);
    }
}

#[test]
fn a_short_soaking_is_not_worth_a_long_flight() {
    let mut state = shower(ClockFont::Classic, 15029, [8, 0, 50]);
    let pilot = spaceling(&state);
    assert_eq!(pilot.diagnostics().perch, Some([2, 0, 3]));
    // The far side of the next zero looks dry, but the puddle underfoot
    // will have cleared before it could get there.
    let across = blocks_of(&state)
        .into_iter()
        .find(|b| b.key == [3, 5, 3])
        .unwrap();
    let crossing = Flight::crossing_ticks(across.feet - pilot.feet);
    assert!(crossing > SECOND);
    let (longest, waist) = wait_in_place(&mut state);
    assert!(waist);
    assert!((SECOND..crossing).contains(&longest));
}

#[test]
fn shallow_water_alone_does_not_send_it_across_digits() {
    let mut state = shower(ClockFont::Classic, 7484, [8, 8, 50]);
    let (longest, waist) = wait_in_place(&mut state);
    assert!(!waist);
    assert!(longest >= SECOND);
}

#[test]
fn it_will_cross_a_long_gap_if_the_water_persists() {
    let mut state = shower_with_amount(
        ClockFont::Classic,
        11304,
        [20, 8, 50],
        ClockRainAmount::Heavy,
    );
    assert_eq!(spaceling(&state).diagnostics().perch, Some([2, 5, 3]));
    let across = blocks_of(&state)
        .into_iter()
        .find(|b| b.key == [1, 5, 3])
        .unwrap();
    let mut wet = 0;
    for _ in 0..RAINING_TICKS {
        tick(&mut state);
        wet = if wet_boot(&state) { wet + 1 } else { 0 };
        let pilot = spaceling(&state);
        let crossing = Flight::crossing_ticks(across.feet - pilot.feet);
        assert!(crossing > SECOND);
        // The water can fall below the waist just as the wait expires.
        // Leave on the first tick that satisfies both conditions.
        if wet < crossing || !wet_at(&state, pilot.motion().position) {
            assert!(pilot.flight.is_none());
            continue;
        }
        assert!(pilot.flight.is_some());
        assert_eq!(pilot.place, Place::Block(across));
        until_phase(&mut state, Phase::Sheltering, flight::TRIP_TICKS);
        assert_eq!(spaceling(&state).perch, Some(across));
        return;
    }
    panic!("expected a flight");
}

#[test]
fn a_dry_landing_is_not_enough_when_runoff_is_on_its_way() {
    for (font, time, perch) in [
        // The roof of the lower ledge already holds water.
        (ClockFont::Matrix, [20, 50, 50], [3, 4, 5]),
        // Drops have passed under the roof on the next one over.
        (ClockFont::Sans, [11, 11, 50], [3, 1, 0]),
    ] {
        let mut state = shower(font, 6889, time);
        let (longest, _) = wait_in_place(&mut state);
        assert!(longest >= SECOND / 2);
        assert_eq!(spaceling(&state).diagnostics().perch, Some(perch));
    }
}

#[test]
fn a_new_shower_finds_it_under_cover_and_it_can_move_again() {
    // The second shower sends it back to the ledge that flooded in the
    // first. Both the move and the memory of runoff reset between them.
    let mut state = shower(ClockFont::Classic, 1522, [20, 50, 50]);
    let start = spaceling(&state).diagnostics();
    assert_eq!(start.perch, Some([3, 0, 3]));
    while state.event_kind().is_some() {
        tick(&mut state);
    }
    tick(&mut state);
    let first = spaceling(&state).diagnostics();
    assert_eq!(first.phase, Phase::Standing);
    assert_eq!(first.perch, Some([3, 5, 3]));
    assert_eq!(first.flights, start.flights + 1);

    act(&mut state, ClockAction::preview_event(ClockEventKind::Rain));
    tick(&mut state);
    let under_cover = spaceling(&state).diagnostics();
    assert_eq!(under_cover.phase, Phase::Sheltering);
    assert_eq!(under_cover.flights, first.flights);
    for _ in 0..RAINING_TICKS {
        tick(&mut state);
    }
    let last = spaceling(&state).diagnostics();
    assert_eq!(last.phase, Phase::Sheltering);
    assert_eq!(last.perch, start.perch);
    assert_eq!(last.flights, first.flights + 1);
}

#[test]
fn a_change_of_time_can_take_the_roof_without_using_the_runoff_flight() {
    let mut state = shower(ClockFont::Classic, 1, [8, 8, 50]);
    let here = spaceling(&state).place.block().unwrap();
    assert_eq!(here.key, [2, 5, 3]);
    assert!(here.covered);

    // The five has a lower right stroke at the same spot, with a new
    // surface and no roof. Losing the old perch prompts its own flight.
    read(&mut state, [8, 58, 0]);
    assert!(
        blocks_of(&state)
            .iter()
            .any(|b| b.key == here.key && !b.covered)
    );
    let pilot = spaceling(&state);
    assert_eq!(pilot.phase, Phase::Flying);
    assert!(pilot.place.block().unwrap().covered);
    assert!(!pilot.shelter.moved);
}
