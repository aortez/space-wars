use super::*;

fn ready(profile: ClockEventProfile) -> ClockState {
    let mut state = ClockScenario::init(
        ClockConfig {
            event_profile: profile,
            ..Default::default()
        },
        42,
    );
    ClockScenario::step(
        &mut state,
        &[ClockAction::set_reading(
            ClockReading::new(8, 8, 0)
                .unwrap()
                .with_date(ClockDate::new(2026, 10, 16).unwrap()),
        )],
        Duration::ZERO,
    );
    state
}

fn next(state: &mut ClockState) {
    ClockScenario::step(state, &[ClockAction::next_event()], Duration::ZERO);
}

#[test]
fn next_event_action_has_strict_versioned_decoding() {
    assert_eq!(
        ClockAction::decode(&ClockAction::next_event()),
        Some(ClockAction::NextEvent)
    );
    assert_eq!(
        ClockAction::decode(&Action::scenario(CLOCK_ACTION_NEXT_EVENT, vec![])),
        None
    );
    assert_eq!(
        ClockAction::decode(&Action::scenario(CLOCK_ACTION_NEXT_EVENT, vec![0, 0])),
        None
    );
    let mut payload = CLOCK_ACTION_VERSION.to_le_bytes().to_vec();
    payload.push(0);
    assert_eq!(
        ClockAction::decode(&Action::scenario(CLOCK_ACTION_NEXT_EVENT, payload)),
        None
    );
}

#[test]
fn next_cycles_enabled_events_in_all_profiles_without_changing_preferences() {
    for profile in [
        ClockEventProfile::Off,
        ClockEventProfile::Calm,
        ClockEventProfile::Demo,
    ] {
        let mut state = ready(profile);
        let settings = state.settings();
        // The spider, Tanks and Chess wait for the duck and the crow, which
        // visit throughout.
        let enabled: Vec<_> = ClockEventKind::ALL
            .into_iter()
            .filter(|kind| {
                settings.events.enabled(*kind)
                    && !matches!(
                        kind,
                        ClockEventKind::Spider
                            | ClockEventKind::Tanks
                            | ClockEventKind::Chess
                            | ClockEventKind::Cocoa
                            | ClockEventKind::Life
                            | ClockEventKind::Santa
                            | ClockEventKind::CountingSheep
                            | ClockEventKind::Calendar
                    )
            })
            .collect();
        let repeated = enabled
            .iter()
            .filter(|kind| !matches!(kind, ClockEventKind::Duck | ClockEventKind::Crow));
        for kind in enabled.iter().chain(repeated) {
            next(&mut state);
            assert_eq!(state.last_started_event, Some(*kind));
            if *kind == ClockEventKind::Duck {
                assert!(state.duck_state().is_some());
                assert_eq!(state.event_kind(), None);
            } else if *kind == ClockEventKind::Crow {
                assert!(state.crow_state().is_some());
                assert_eq!(state.event_kind(), Some(ClockEventKind::Rain));
            } else {
                assert_eq!(state.event_kind(), Some(*kind));
            }
            assert_eq!(state.settings(), settings);
        }
    }
}

#[test]
fn no_enabled_events_is_a_bounded_noop_and_feedback_expires_only_while_running() {
    let mut state = ready(ClockEventProfile::Off);
    state.config.events = ClockEvents {
        falling: false,
        color_cycle: false,
        meltdown: false,
        duck: false,
        marquee: false,
        digit_slide: false,
        rain: false,
        crow: false,
        explosion: false,
        aquarium: false,
        cell_swap: false,
        grass: false,
        slot_machine: false,
        spider: false,
        coins: false,
        tanks: false,
        chess: false,
        snow: false,
        evergreen: false,
        cocoa: false,
        life: false,
        santa: false,
        new_year: false,
        counting_sheep: false,
        calendar: false,
        night_sky: false,
    };
    next(&mut state);
    assert_eq!(state.event_id(), 0);
    assert_eq!(state.event_kind(), None);
    assert_eq!(state.event_notice.unwrap().0, "No events enabled");
    let frame = ClockScenario::render_frame(&state);
    for _ in 0..180 {
        ClockScenario::step(&mut state, &[], Duration::ZERO);
    }
    assert_eq!(ClockScenario::render_frame(&state), frame);
    for _ in 0..120 {
        ClockScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
    }
    assert!(state.event_notice.is_none());
}

#[test]
fn replacing_each_live_event_recovers_its_resources_and_keeps_the_latest_time() {
    for kind in ClockEventKind::ALL {
        let mut state = ready(ClockEventProfile::Off);
        ClockScenario::step(
            &mut state,
            &[ClockAction::preview_event(kind)],
            Duration::ZERO,
        );
        for _ in 0..90 {
            ClockScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        }
        let reading = ClockReading::new(13, 42, 15)
            .unwrap()
            .with_date(ClockDate::new(2026, 10, 16).unwrap());
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(reading)],
            Duration::ZERO,
        );
        // Select one appearance-only successor to expose any leaked world state.
        let mut settings = state.settings();
        settings.events = ClockEvents {
            falling: false,
            color_cycle: true,
            meltdown: false,
            duck: false,
            marquee: false,
            digit_slide: false,
            rain: false,
            crow: false,
            explosion: false,
            aquarium: false,
            cell_swap: false,
            grass: false,
            slot_machine: false,
            spider: false,
            coins: false,
            tanks: false,
            chess: false,
            snow: false,
            evergreen: false,
            cocoa: false,
            life: false,
            santa: false,
            new_year: false,
            counting_sheep: false,
            calendar: false,
            night_sky: false,
        };
        ClockScenario::step(
            &mut state,
            &[ClockAction::configure(settings)],
            Duration::ZERO,
        );
        if matches!(
            kind,
            ClockEventKind::Life | ClockEventKind::CountingSheep | ClockEventKind::Calendar
        ) {
            next(&mut state);
            assert_eq!(state.event_kind(), None);
            assert_eq!(state.reading(), Some(reading));
        }
        if kind == ClockEventKind::Chess {
            // Switched off, Chess sends the birds at the board home, and Next
            // waits for them and their board to go.
            assert!(state.chess_visit().unwrap().packing());
            next(&mut state);
            assert_eq!(state.event_kind(), Some(ClockEventKind::Chess));
            assert_eq!(
                state.event_notice.unwrap().0,
                "The birds are packing up their chess board"
            );
            let mut ticked = 0;
            while state.chess_visit().is_some() {
                ClockScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
                ticked += 1;
                assert!(ticked < 60 * 60, "the birds never left");
            }
        }
        next(&mut state);
        assert_eq!(
            state.event_kind(),
            Some(ClockEventKind::ColorCycle),
            "replacing {kind:?}"
        );
        if kind == ClockEventKind::Duck {
            assert!(
                state.duck_state().is_some(),
                "next event preserves the visit"
            );
            assert_eq!(
                state.body_count(),
                state.arena.world().unwrap().body_count()
            );
        } else if kind == ClockEventKind::Spider {
            assert!(
                state.spider_state().is_some(),
                "next event preserves the visit"
            );
            assert_eq!(
                state.body_count(),
                state.arena.world().unwrap().body_count()
            );
        } else if kind == ClockEventKind::Crow {
            // The crow is a body in the arena, with its perches and the
            // floor kept under it.
            assert!(
                state.crow_state().is_some(),
                "next event preserves the visit"
            );
            assert_eq!(state.arena.owners(), [arena::Owner::Crow]);
            assert_eq!(
                state.body_count(),
                state.arena.world().unwrap().body_count()
            );
        } else {
            crate::event_tests::assert_cleanup(&state, kind);
        }
        assert!(state.meltdown_state().is_none());
        assert!(state.rain_state().is_none());
        assert!(
            state
                .segments()
                .iter()
                .all(|segment| segment.representation == SegmentRepresentation::Anchored)
        );
        assert_eq!(state.reading(), Some(reading));
        assert_eq!(state.event_notice.unwrap().0, "Color Cycle");
        assert_eq!(
            state.floor_mode(),
            if kind == ClockEventKind::Duck {
                engine_common::ClockFloorMode::EventOwned
            } else {
                engine_common::ClockFloorMode::Closed
            }
        );
    }
}

#[test]
fn next_after_automatic_or_preview_events_follows_the_last_started_kind() {
    for kind in ClockEventKind::ALL {
        let mut state = ready(ClockEventProfile::Off);
        state.config.events = ClockEvents {
            falling: true,
            color_cycle: true,
            meltdown: true,
            duck: true,
            marquee: true,
            digit_slide: true,
            rain: true,
            crow: true,
            explosion: true,
            aquarium: true,
            cell_swap: true,
            grass: true,
            slot_machine: true,
            spider: true,
            coins: true,
            tanks: true,
            chess: true,
            snow: true,
            evergreen: true,
            cocoa: true,
            life: true,
            santa: true,
            new_year: true,
            counting_sheep: true,
            calendar: true,
            night_sky: true,
        };
        ClockScenario::step(
            &mut state,
            &[ClockAction::preview_event(kind)],
            Duration::ZERO,
        );
        next(&mut state);
        // The spider waits for the Slot Machine before it in the catalog, so
        // Next moves on to Coins, and Falling waits for the spider. Chess
        // waits for Tanks in the same way. Next sends the birds at the chess
        // board home, and starts nothing else.
        let expected = match kind {
            ClockEventKind::SlotMachine => ClockEventKind::Coins,
            ClockEventKind::Spider => ClockEventKind::ColorCycle,
            ClockEventKind::Tanks => ClockEventKind::Snow,
            ClockEventKind::Chess => ClockEventKind::Chess,
            ClockEventKind::Cocoa => ClockEventKind::Santa,
            ClockEventKind::Life | ClockEventKind::CountingSheep | ClockEventKind::Calendar => kind,
            ClockEventKind::Santa => ClockEventKind::NewYear,
            ClockEventKind::NewYear => ClockEventKind::NightSky,
            _ => ClockEventKind::ALL[(kind as usize + 1) % ClockEventKind::ALL.len()],
        };
        assert_eq!(state.last_started_event, Some(expected), "after {kind:?}");
        assert_eq!(
            state.chess_visit().is_some_and(chess::Visit::packing),
            kind == ClockEventKind::Chess,
            "after {kind:?}"
        );
    }
}
