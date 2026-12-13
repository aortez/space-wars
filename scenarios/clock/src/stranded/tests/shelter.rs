use super::*;
use crate::rain::RAINING_TICKS;
use engine_common::{ClockFont, ClockFontSettings, ClockLampMode};

/// The fight leaves its own visitor, with the ordinary rolls for getting
/// out and staying. Let it finish landing before the shower.
fn shower(font: ClockFont, seed: u64, time: [u8; 3]) -> ClockState {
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
    state
}

fn wet_boot(state: &ClockState) -> bool {
    let Some(ActiveEvent::Rain(rain)) = &state.active_event else {
        panic!("expected rain");
    };
    let pilot = spaceling(state);
    rain.water
        .sample(pilot.feet + Vec2::Y.rotate_radians(pilot.angle) * 0.05)
        .is_some()
}

#[test]
fn the_visitor_flies_from_a_flooding_perch_to_dry_cover() {
    // At 08:08, on the right side of the zero after the colon, the
    // roof sheds its water onto the pilot. The other side stays dry.
    let mut state = shower(ClockFont::Classic, 9715, [8, 8, 50]);
    until_phase(&mut state, Phase::Sheltering, FLIGHT_TICKS[1] + 1);
    let first = spaceling(&state).place.block().unwrap();
    let flights = spaceling(&state).flights;
    assert_eq!(first.key, [2, 5, 3]);

    let mut wet_ticks = 0;
    let mut landed = false;
    for _ in 0..RAINING_TICKS {
        tick(&mut state);
        if wet_boot(&state) {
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
        }
    }
    assert!(landed);
    assert!((SECOND / 2..SECOND).contains(&wet_ticks), "{wet_ticks}");
}

#[test]
fn it_can_reach_a_neighbor_but_does_not_hop_back_when_the_landing_floods() {
    for (seed, time, first, last, floods) in [
        (3243, [8, 8, 50], [1, 0, 3], [0, 0, 3], false),
        (9715, [20, 50, 50], [3, 0, 3], [3, 5, 3], true),
    ] {
        let mut state = shower(ClockFont::Classic, seed, time);
        until_phase(&mut state, Phase::Sheltering, FLIGHT_TICKS[1] + 1);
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
fn a_dry_landing_is_not_enough_when_runoff_is_on_its_way() {
    for (font, time, perch) in [
        // The roof of the lower ledge already holds water.
        (ClockFont::Matrix, [20, 50, 50], [3, 4, 5]),
        // Drops have passed under the roof on the next one over.
        (ClockFont::Sans, [11, 11, 50], [3, 1, 0]),
    ] {
        let mut state = shower(font, 6889, time);
        until_phase(&mut state, Phase::Sheltering, FLIGHT_TICKS[1] + 1);
        let flights = spaceling(&state).flights;
        let mut wet = 0;
        let mut longest = 0;
        for _ in 0..RAINING_TICKS {
            tick(&mut state);
            wet = if wet_boot(&state) { wet + 1 } else { 0 };
            longest = longest.max(wet);
        }
        assert!(longest >= SECOND / 2);
        let pilot = spaceling(&state);
        assert_eq!(pilot.flights, flights);
        assert_eq!(pilot.diagnostics().perch, Some(perch));
    }
}

#[test]
fn a_new_shower_finds_it_under_cover_and_it_can_move_again() {
    let mut state = shower(ClockFont::Classic, 3243, [8, 8, 50]);
    while state.event_kind().is_some() {
        tick(&mut state);
    }
    tick(&mut state);
    let first = spaceling(&state).diagnostics();
    assert_eq!(first.phase, Phase::Standing);
    assert_eq!(first.perch, Some([0, 0, 3]));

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
    assert_eq!(last.perch, Some([1, 5, 3]));
    assert_eq!(last.flights, first.flights + 1);
}

#[test]
fn a_change_of_time_can_take_the_roof_without_using_the_runoff_flight() {
    let mut state = shower(ClockFont::Classic, 9715, [8, 8, 50]);
    until_phase(&mut state, Phase::Sheltering, FLIGHT_TICKS[1] + 1);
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
