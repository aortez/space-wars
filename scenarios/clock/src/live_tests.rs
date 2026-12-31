use super::*;

fn ready() -> ClockState {
    let mut state = ClockScenario::init(ClockConfig::default(), 4242);
    ClockScenario::step(
        &mut state,
        &[ClockAction::set_reading(
            ClockReading::new(23, 58, 0).unwrap(),
        )],
        Duration::ZERO,
    );
    state
}

fn ticks(state: &mut ClockState, count: u64) {
    for _ in 0..count {
        ClockScenario::step(state, &[], Duration::from_secs_f64(1.0 / 60.0));
    }
}

#[test]
fn settings_actions_round_trip_all_values_and_reject_malformed_payloads() {
    for time_format in [ClockTimeFormat::TwelveHour, ClockTimeFormat::TwentyFourHour] {
        for event_profile in [
            ClockEventProfile::Off,
            ClockEventProfile::Calm,
            ClockEventProfile::Demo,
        ] {
            for bits in (0..2048)
                .chain((11..ClockEventKind::ALL.len()).map(|i| 1 << i))
                .chain([(1 << ClockEventKind::ALL.len()) - 1])
            {
                for marquee_preset in ClockMarqueePreset::ALL {
                    let settings = ClockSettings {
                        fonts: Default::default(),
                        time_format,
                        show_date: bits % 2 != 0,
                        week_start: ClockWeekStart::ALL[(bits >> 3) % ClockWeekStart::ALL.len()],
                        event_profile,
                        marquee_preset,
                        rain_amount: ClockRainAmount::ALL[bits % ClockRainAmount::ALL.len()],
                        snow_amount: ClockSnowAmount::ALL[(bits >> 5) % ClockSnowAmount::ALL.len()],
                        crow_water_tolerance: ClockCrowWaterTolerance::ALL
                            [bits % ClockCrowWaterTolerance::ALL.len()],
                        crow_brains: ClockCrowBrainMode::ALL
                            [(bits >> 6) % ClockCrowBrainMode::ALL.len()],
                        tank_brains: ClockTankBrainMode::ALL
                            [(bits >> 7) % ClockTankBrainMode::ALL.len()],
                        duck_brains: ClockDuckBrainMode::ALL
                            [(bits >> 2) % ClockDuckBrainMode::ALL.len()],
                        lamps: ClockLampMode::ALL[(bits >> 3) % ClockLampMode::ALL.len()],
                        afterglow: ClockAfterglow::ALL[bits % ClockAfterglow::ALL.len()],
                        life_preset: ClockLifePreset::ALL[bits % ClockLifePreset::ALL.len()],
                        theme: ClockThemeChoice::ALL[(bits >> 4) % ClockThemeChoice::ALL.len()],
                        bedtime: engine_common::ClockBedtimeSettings::default(),
                        marquee_message: "Hi, it's 12:34!".parse().unwrap(),
                        events: ClockEvents {
                            falling: bits & 1 != 0,
                            color_cycle: bits & 2 != 0,
                            meltdown: bits & 4 != 0,
                            duck: bits & 8 != 0,
                            marquee: bits & 16 != 0,
                            digit_slide: bits & 32 != 0,
                            rain: bits & 64 != 0,
                            crow: bits & 128 != 0,
                            explosion: bits & 256 != 0,
                            aquarium: bits & 512 != 0,
                            cell_swap: bits & 1024 != 0,
                            grass: bits & 2048 != 0,
                            slot_machine: bits & 4096 != 0,
                            spider: bits & 8192 != 0,
                            coins: bits & 16384 != 0,
                            tanks: bits & 32768 != 0,
                            chess: bits & 65536 != 0,
                            snow: bits & 131072 != 0,
                            evergreen: bits & 262144 != 0,
                            cocoa: bits & 524288 != 0,
                            life: bits & 1048576 != 0,
                            santa: bits & 2097152 != 0,
                            new_year: bits & 4194304 != 0,
                            counting_sheep: bits & 8388608 != 0,
                            calendar: bits & 16777216 != 0,
                            night_sky: bits & 33554432 != 0,
                        },
                    };
                    assert_eq!(
                        ClockAction::decode(&ClockAction::configure(settings)),
                        Some(ClockAction::Configure(settings))
                    );
                }
            }
        }
    }
    for payload in [
        vec![],
        vec![4, 0],
        vec![1, 0, 24, 1, 3],
        vec![2, 0, 24, 1, 3, 0],
        vec![3, 0, 24, 1, 3, 0, b'A'], // valid old encoding is rejected
        vec![4, 0, 24, 1, 3, 0, b'A'],
        vec![8, 0, 24, 1, 255, 0, 0, 0, b'A'], // pre-u16 event mask
        vec![5, 0, 13, 1, 3, 0, 0, b'A'],
        vec![5, 0, 24, 3, 3, 0, 0, b'A'],
        vec![5, 0, 24, 1, 128, 0, 0, b'A'],
        vec![5, 0, 24, 1, 3, 0, 4, b'A'],
        vec![5, 0, 24, 1, 3, 7, 0, b'A'],
        vec![5, 0, 24, 1, 3, 0, 0],
        vec![5, 0, 24, 1, 3, 0, 0, b' '],
        vec![5, 0, 24, 1, 3, 0, 0, 0xff],
        vec![5, 0, 24, 1, 3, 0, 0, b'A', b'\n'],
        [vec![5, 0, 24, 1, 3, 0, 0], vec![b'A'; 33]].concat(),
    ] {
        assert_eq!(
            ClockAction::decode(&Action::scenario(CLOCK_ACTION_CONFIGURE, payload)),
            None
        );
    }
    for kind in ClockEventKind::ALL {
        assert_eq!(
            ClockAction::decode(&ClockAction::preview_event(kind)),
            Some(ClockAction::PreviewEvent(kind))
        );
    }
    let Action::Scenario { kind, payload } = ClockAction::configure(ClockSettings::default())
    else {
        panic!()
    };
    let longest = ClockSettings {
        marquee_message: "A"
            .repeat(engine_common::MAX_CLOCK_MESSAGE_BYTES)
            .parse()
            .unwrap(),
        ..ClockSettings::default()
    };
    assert_eq!(
        ClockAction::decode(&ClockAction::configure(longest)),
        Some(ClockAction::Configure(longest))
    );
    let mut pre_calendar = payload.clone();
    pre_calendar[0] = 22;
    pre_calendar.remove(21);
    assert_eq!(
        ClockAction::decode(&Action::scenario(kind, pre_calendar)),
        None
    );
    // Version 15 carried the switches in 16 bits.
    let mut previous_version = payload.clone();
    previous_version[0] = 15;
    previous_version.drain(6..8);
    assert_eq!(
        ClockAction::decode(&Action::scenario(kind, previous_version)),
        None
    );
    // Exercise the current encoding too, rather than rejecting these merely
    // because they have an older version prefix. A switch bit that names no
    // event is refused as well.
    for (offset, invalid) in [
        (2, 13),
        (3, 3),
        (7, 4),
        (7, 0x80),
        (8, 255),
        (9, 4),
        (10, 2),
        (11, 0xff),
        (14, 3),
        (15, 2),
        (16, 3),
        (18, 3),
        (19, ClockAfterglow::ALL.len() as u8),
        (20, ClockLifePreset::ALL.len() as u8),
        (21, ClockWeekStart::ALL.len() as u8),
    ] {
        let mut bytes = payload.clone();
        bytes[offset] = invalid;
        assert_eq!(ClockAction::decode(&Action::scenario(kind, bytes)), None);
    }
    for payload in [
        vec![4, 0],
        vec![4, 0, 6],
        vec![5, 0, 7],
        vec![1, 0, 0],
        vec![2, 0, 0],
        vec![3, 0, 0],
        vec![4, 0, 0, 0],
    ] {
        assert_eq!(
            ClockAction::decode(&Action::scenario(CLOCK_ACTION_PREVIEW_EVENT, payload)),
            None
        );
    }
}

#[test]
fn live_settings_preserve_falling_physics_and_reform_to_the_new_format() {
    let mut state = ready();
    ClockScenario::step(
        &mut state,
        &[ClockAction::trigger_event(ClockEventKind::Falling)],
        Duration::ZERO,
    );
    ticks(&mut state, 30);
    let segments = state.segments().to_vec();
    let counts = (state.body_count(), state.collider_count());
    let settings = ClockSettings {
        fonts: Default::default(),
        time_format: ClockTimeFormat::TwelveHour,
        show_date: true,
        week_start: ClockWeekStart::Sunday,
        event_profile: ClockEventProfile::Off,
        bedtime: engine_common::ClockBedtimeSettings::default(),
        events: ClockEvents {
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
        },
        marquee_preset: ClockMarqueePreset::default(),
        rain_amount: ClockRainAmount::Varied,
        snow_amount: ClockSnowAmount::Varied,
        crow_water_tolerance: ClockCrowWaterTolerance::Varied,
        crow_brains: ClockCrowBrainMode::Scripted,
        tank_brains: ClockTankBrainMode::Scripted,
        duck_brains: ClockDuckBrainMode::Scripted,
        lamps: ClockLampMode::Steady,
        afterglow: ClockAfterglow::GhostDigits,
        life_preset: ClockLifePreset::Rewind,
        theme: ClockThemeChoice::Christmas,
        marquee_message: ClockMarqueeMessage::default(),
    };
    ClockScenario::step(
        &mut state,
        &[ClockAction::configure(settings)],
        Duration::ZERO,
    );
    assert_eq!(state.settings(), settings);
    assert_eq!(state.segments(), segments);
    assert_eq!((state.body_count(), state.collider_count()), counts);
    assert_eq!(state.phase_tick(), 30);
    assert_eq!(state.simulation_tick(), 30);
    assert_eq!(state.event_id(), 1);
    assert_eq!(state.display().digits, [Some(1), Some(1), Some(5), Some(8)]);
    ticks(
        &mut state,
        FALLING_TICKS + REFORMING_TICKS + COOLDOWN_TICKS - 30,
    );
    assert_eq!(state.lifecycle(), EventLifecycle::Idle);
    assert_eq!((state.body_count(), state.collider_count()), (0, 0));
    assert_eq!(state.next_event_tick(), None);
    assert!(
        state
            .segments()
            .iter()
            .all(|segment| segment.representation == SegmentRepresentation::Anchored)
    );
    ticks(&mut state, 6000);
    assert_eq!(state.event_id(), 1);
}

#[test]
fn live_cadence_changes_reschedule_only_when_needed_and_preserve_cooldowns() {
    let mut state = ready();
    let deadline = state.next_event_tick();
    let mut settings = state.settings();
    settings.time_format = ClockTimeFormat::TwelveHour;
    ClockScenario::step(
        &mut state,
        &[ClockAction::configure(settings)],
        Duration::ZERO,
    );
    assert_eq!(state.next_event_tick(), deadline);
    settings.event_profile = ClockEventProfile::Off;
    ClockScenario::step(
        &mut state,
        &[ClockAction::configure(settings)],
        Duration::ZERO,
    );
    assert_eq!(state.next_event_tick(), None);
    ticks(&mut state, 600);
    settings.event_profile = ClockEventProfile::Demo;
    settings.events.falling = false;
    settings.events.meltdown = false;
    settings.events.duck = false;
    settings.events.marquee = false;
    settings.events.rain = false;
    settings.events.aquarium = false;
    settings.events.cell_swap = false;
    settings.events.crow = false;
    settings.events.explosion = false;
    settings.events.spider = false;
    settings.events.coins = false;
    settings.events.tanks = false;
    settings.events.chess = false;
    settings.events.snow = false;
    settings.events.evergreen = false;
    settings.events.cocoa = false;
    settings.events.life = false;
    settings.events.counting_sheep = false;
    settings.events.calendar = false;
    settings.events.night_sky = false;
    ClockScenario::step(
        &mut state,
        &[ClockAction::configure(settings)],
        Duration::ZERO,
    );
    let deadline = state.next_event_tick().unwrap();
    assert!((960..=1200).contains(&deadline));
    ticks(&mut state, deadline - 600);
    assert_eq!(state.event_kind(), Some(ClockEventKind::ColorCycle));
    ticks(&mut state, COLOR_CYCLE_TICKS);
    let ready_at = state.event_ready_at_tick(ClockEventKind::ColorCycle);
    settings.event_profile = ClockEventProfile::Calm;
    ClockScenario::step(
        &mut state,
        &[ClockAction::configure(settings)],
        Duration::ZERO,
    );
    assert_eq!(state.lifecycle(), EventLifecycle::Cooldown);
    assert_eq!(
        state.event_ready_at_tick(ClockEventKind::ColorCycle),
        ready_at
    );
    ticks(&mut state, COOLDOWN_TICKS);
    assert!(state.next_event_tick().unwrap() >= state.simulation_tick() + 45 * 60);
}

#[test]
fn repeated_previews_replace_every_phase_without_leaking_resources_or_resetting_ids() {
    for interrupted_tick in [30, FALLING_TICKS + 30, FALLING_TICKS + REFORMING_TICKS + 30] {
        let mut state = ready();
        ClockScenario::step(
            &mut state,
            &[ClockAction::preview_event(ClockEventKind::Falling)],
            Duration::ZERO,
        );
        ticks(&mut state, interrupted_tick);
        for id in 2..=12 {
            let kind = if id % 2 == 0 {
                ClockEventKind::ColorCycle
            } else {
                ClockEventKind::Falling
            };
            ClockScenario::step(
                &mut state,
                &[ClockAction::preview_event(kind)],
                Duration::ZERO,
            );
            assert_eq!(state.event_id(), id);
            assert_eq!(state.event_kind(), Some(kind));
            assert_eq!(state.simulation_tick(), interrupted_tick);
            assert_eq!(state.phase_tick(), 0);
            if kind == ClockEventKind::ColorCycle {
                assert_eq!((state.body_count(), state.collider_count()), (0, 0));
                assert!(
                    state
                        .segments()
                        .iter()
                        .all(|segment| segment.representation == SegmentRepresentation::Anchored)
                );
            } else {
                assert!(state.body_count() <= 32 && state.collider_count() <= 100);
            }
        }
    }
}

#[test]
fn preview_before_time_sync_is_a_noop() {
    let mut state = ClockScenario::init(ClockConfig::default(), 0);
    ClockScenario::step(
        &mut state,
        &[ClockAction::preview_event(ClockEventKind::Falling)],
        Duration::ZERO,
    );
    assert_eq!(state.event_id(), 0);
    assert_eq!(state.body_count(), 0);
}
