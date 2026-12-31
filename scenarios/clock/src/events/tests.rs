use super::*;

fn advance(schedule: &mut EventSchedule, ticks: u64) {
    for _ in 0..ticks {
        schedule.advance_tick();
    }
}

#[test]
fn catalog_covers_every_kind_once_and_has_bounded_timing() {
    for (kind, definition) in ClockEventKind::ALL.into_iter().zip(EVENT_CATALOG.iter()) {
        assert_eq!(definition.kind, kind);
        assert_eq!(EVENT_CATALOG[kind as usize].kind, kind);
        let max_duration = match definition.kind {
            ClockEventKind::Duck => 68 * 60,
            ClockEventKind::Crow => 33 * 60,
            ClockEventKind::Tanks => tanks::MAX_TICKS,
            ClockEventKind::Snow => snow::DEEP_TICKS,
            ClockEventKind::Evergreen => 50 * 60,
            ClockEventKind::Rain => 66 * 60,
            ClockEventKind::Meltdown => 19 * 60,
            ClockEventKind::Aquarium => 81 * 60,
            ClockEventKind::Spider => 65 * 60,
            ClockEventKind::Coins => 45 * 60,
            ClockEventKind::Chess => 10 * 60 * 60,
            ClockEventKind::Cocoa => cocoa::VISIT_TICKS,
            ClockEventKind::Life => life::MAX_TICKS,
            ClockEventKind::Santa => santa::VISIT_TICKS,
            ClockEventKind::NewYear => new_year::TOTAL_TICKS,
            ClockEventKind::CountingSheep => sheep::VISIT_TICKS,
            ClockEventKind::Calendar => month::TOTAL_TICKS,
            ClockEventKind::NightSky => night_sky::NIGHT_SKY_TICKS,
            _ => 12 * 60,
        };
        assert!(definition.duration_ticks > 0 && definition.duration_ticks <= max_duration);
        assert!(definition.cooldown_ticks >= COOLDOWN_TICKS);
    }
}

#[test]
fn one_global_cadence_selects_one_event_and_avoids_eligible_repeats() {
    let mut schedule = EventSchedule::new(ClockEventProfile::Calm, ClockEvents::default(), 42);
    let mut previous = None;
    for _ in 0..6 {
        let wait = schedule.next_event_tick.unwrap() - schedule.tick;
        assert!((45 * 60..=75 * 60).contains(&wait));
        advance(&mut schedule, wait - 1);
        assert_eq!(schedule.due_event(true), None);
        advance(&mut schedule, 1);
        assert_eq!(schedule.due_event(false), None);
        let kind = schedule.due_event(true).unwrap();
        assert_ne!(Some(kind), previous);
        schedule.start(kind);
        assert_eq!(schedule.due_event(true), None);
        advance(&mut schedule, EVENT_CATALOG[kind as usize].duration_ticks);
        schedule.finish(kind);
        assert_eq!(schedule.due_event(true), None);
        advance(&mut schedule, COOLDOWN_TICKS);
        previous = Some(kind);
    }
}

#[test]
fn automatic_selection_respects_enablement_and_each_events_reuse_delay() {
    for kind in ClockEventKind::ALL {
        if EVENT_CATALOG[kind as usize].trigger != ClockEventTrigger::Periodic {
            continue;
        }
        let enabled = ClockEvents {
            falling: kind == ClockEventKind::Falling,
            color_cycle: kind == ClockEventKind::ColorCycle,
            meltdown: kind == ClockEventKind::Meltdown,
            duck: kind == ClockEventKind::Duck,
            marquee: kind == ClockEventKind::Marquee,
            digit_slide: false,
            rain: kind == ClockEventKind::Rain,
            crow: kind == ClockEventKind::Crow,
            explosion: kind == ClockEventKind::Explosion,
            aquarium: kind == ClockEventKind::Aquarium,
            cell_swap: kind == ClockEventKind::CellSwap,
            grass: kind == ClockEventKind::Grass,
            slot_machine: kind == ClockEventKind::SlotMachine,
            spider: kind == ClockEventKind::Spider,
            coins: kind == ClockEventKind::Coins,
            tanks: kind == ClockEventKind::Tanks,
            chess: kind == ClockEventKind::Chess,
            snow: kind == ClockEventKind::Snow,
            evergreen: kind == ClockEventKind::Evergreen,
            cocoa: kind == ClockEventKind::Cocoa,
            life: kind == ClockEventKind::Life,
            santa: kind == ClockEventKind::Santa,
            new_year: kind == ClockEventKind::NewYear,
            counting_sheep: kind == ClockEventKind::CountingSheep,
            calendar: kind == ClockEventKind::Calendar,
            night_sky: kind == ClockEventKind::NightSky,
        };
        let mut schedule = EventSchedule::new(ClockEventProfile::Demo, enabled, 2);
        let wait = schedule.next_event_tick.unwrap();
        advance(&mut schedule, wait);
        assert_eq!(schedule.due_event(true), Some(kind));
        schedule.start(kind);
        advance(&mut schedule, EVENT_CATALOG[kind as usize].duration_ticks);
        schedule.finish(kind);
        let ready_at = schedule.ready_at[kind as usize];
        advance(&mut schedule, COOLDOWN_TICKS);
        let wait = schedule.next_event_tick.unwrap() - schedule.tick;
        advance(&mut schedule, wait);
        assert_eq!(schedule.due_event(true), None);
        assert_eq!(schedule.next_event_tick, Some(ready_at));
        let remaining = ready_at - schedule.tick;
        advance(&mut schedule, remaining - 1);
        assert_eq!(schedule.due_event(true), None);
        advance(&mut schedule, 1);
        assert_eq!(schedule.due_event(true), Some(kind));
    }
}

#[test]
fn off_and_an_empty_enabled_set_never_schedule_automatic_events() {
    for (profile, enabled) in [
        (ClockEventProfile::Off, ClockEvents::default()),
        (
            ClockEventProfile::Demo,
            ClockEvents {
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
        ),
    ] {
        let mut schedule = EventSchedule::new(profile, enabled, 3);
        advance(&mut schedule, 90 * 60);
        assert_eq!(schedule.next_event_tick, None);
        assert_eq!(schedule.due_event(true), None);
        // A preview still finishes cleanly without enabling automatic events.
        schedule.start(ClockEventKind::ColorCycle);
        schedule.finish(ClockEventKind::ColorCycle);
        advance(&mut schedule, COOLDOWN_TICKS);
        assert_eq!(schedule.next_event_tick, None);
    }
}

#[test]
fn time_change_events_preserve_periodic_deadlines_and_rng() {
    let mut a = EventSchedule::new(ClockEventProfile::Calm, ClockEvents::default(), 42);
    let mut b = EventSchedule::new(ClockEventProfile::Calm, ClockEvents::default(), 42);
    let deadline = a.next_event_tick.unwrap();
    assert_eq!(a.time_change_event(), Some(ClockEventKind::DigitSlide));
    a.start(ClockEventKind::DigitSlide);
    assert_eq!(a.time_change_event(), None);
    advance(&mut a, DIGIT_SLIDE_TICKS);
    a.finish(ClockEventKind::DigitSlide);
    advance(&mut a, COOLDOWN_TICKS);
    assert_eq!(a.next_event_tick, Some(deadline));
    let remaining = deadline - a.tick;
    advance(&mut a, remaining);
    advance(&mut b, deadline);
    assert_eq!(a.due_event(true), b.due_event(true));
    assert_ne!(a.due_event(true), Some(ClockEventKind::DigitSlide));
}

#[test]
fn slide_only_configuration_never_schedules_periodic_work() {
    let mut events = ClockEvents {
        falling: false,
        color_cycle: false,
        meltdown: false,
        duck: false,
        marquee: false,
        digit_slide: true,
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
    let mut schedule = EventSchedule::new(ClockEventProfile::Calm, events, 4);
    assert_eq!(schedule.next_event_tick, None);
    advance(&mut schedule, 36000);
    assert_eq!(schedule.due_event(true), None);
    assert_eq!(
        schedule.time_change_event(),
        Some(ClockEventKind::DigitSlide)
    );
    events.digit_slide = false;
    schedule.configure(ClockEventProfile::Calm, events);
    assert_eq!(schedule.time_change_event(), None);
    schedule.configure(ClockEventProfile::Off, ClockEvents::default());
    assert_eq!(schedule.time_change_event(), None);
}

#[test]
fn a_replacing_slide_preview_restarts_the_periodic_schedule_and_respects_reconfiguration() {
    let mut schedule = EventSchedule::new(ClockEventProfile::Calm, ClockEvents::default(), 4);
    schedule.start(ClockEventKind::Falling);
    schedule.finish(ClockEventKind::Falling);
    schedule.start(ClockEventKind::DigitSlide);
    assert!(schedule.next_event_tick.is_some());
    schedule.configure(ClockEventProfile::Off, ClockEvents::default());
    assert_eq!(schedule.next_event_tick, None);
    schedule.finish(ClockEventKind::DigitSlide);
    advance(&mut schedule, COOLDOWN_TICKS);
    assert_eq!(schedule.next_event_tick, None);
    schedule.configure(ClockEventProfile::Demo, ClockEvents::default());
    assert!(schedule.next_event_tick.is_some());
}

#[test]
fn random_marquee_is_seeded_concrete_and_preserves_explicit_recipes() {
    use engine_common::ClockMarqueePreset;
    let choices: Vec<_> = (0..128)
        .map(|seed| {
            let choice = resolve_marquee_preset(ClockMarqueePreset::Random, seed);
            assert_eq!(
                choice,
                resolve_marquee_preset(ClockMarqueePreset::Random, seed)
            );
            assert!(ClockMarqueePreset::CONCRETE.contains(&choice));
            for preset in ClockMarqueePreset::CONCRETE {
                assert_eq!(resolve_marquee_preset(preset, seed), preset);
            }
            choice
        })
        .collect();
    for preset in ClockMarqueePreset::CONCRETE {
        assert!(choices.contains(&preset));
    }
    assert!(choices.windows(2).any(|pair| pair[0] == pair[1]));
}

#[test]
fn demo_smoke_seed_resident_id_does_not_imply_active_lifecycle() {
    let enabled = ClockEvents {
        duck: false,
        digit_slide: false,
        spider: false,
        coins: false,
        tanks: false,
        chess: false,
        snow: false,
        evergreen: false,
        cocoa: false,
        life: false,
        counting_sheep: false,
        calendar: false,
        night_sky: false,
        ..ClockEvents::default()
    };
    let mut schedule = EventSchedule::new(ClockEventProfile::Demo, enabled, 4242);
    advance(&mut schedule, 420);
    assert_eq!(schedule.due_event(true), Some(ClockEventKind::ColorCycle));
    schedule.start(ClockEventKind::ColorCycle);
    advance(
        &mut schedule,
        EVENT_CATALOG[ClockEventKind::ColorCycle as usize].duration_ticks,
    );
    schedule.finish(ClockEventKind::ColorCycle);
    advance(&mut schedule, COOLDOWN_TICKS);
    assert_eq!(schedule.next_event_tick, Some(1320));
    advance(&mut schedule, 420);
    assert_eq!(schedule.due_event(true), Some(ClockEventKind::Crow));
    schedule.admit_resident(ClockEventKind::Crow);
    assert_eq!(schedule.event_id, 2);
    assert_eq!(schedule.lifecycle, EventLifecycle::Cooldown);
}

#[test]
fn demo_timed_catalog_keeps_bounded_automatic_cadence() {
    let mut enabled = ClockEvents::default();
    enabled.duck = false;
    enabled.crow = false;
    enabled.digit_slide = false;
    let mut schedule = EventSchedule::new(ClockEventProfile::Demo, enabled, 4242);
    let mut seen = std::collections::BTreeSet::new();
    let mut previous = None;
    for id in 1..=100 {
        let wait = schedule.next_event_tick.unwrap() - schedule.tick;
        assert!((360..=600).contains(&wait));
        advance(&mut schedule, wait);
        let kind = schedule.due_event(true).unwrap();
        assert!(!matches!(
            kind,
            ClockEventKind::Duck | ClockEventKind::Crow | ClockEventKind::DigitSlide
        ));
        assert_ne!(Some(kind), previous);
        seen.insert(kind as u8);
        schedule.start(kind);
        assert_eq!(schedule.event_id, id);
        assert_eq!(schedule.lifecycle, EventLifecycle::Active);
        advance(&mut schedule, EVENT_CATALOG[kind as usize].duration_ticks);
        schedule.finish(kind);
        advance(&mut schedule, COOLDOWN_TICKS);
        assert_eq!(schedule.lifecycle, EventLifecycle::Idle);
        previous = Some(kind);
    }
    for kind in ClockEventKind::ALL {
        if enabled.enabled(kind)
            && EVENT_CATALOG[kind as usize].trigger == ClockEventTrigger::Periodic
        {
            assert!(
                seen.contains(&(kind as u8)),
                "expanded timed catalog missed {kind:?}"
            );
        }
    }
}

#[test]
fn rollover_only_weights_an_eligible_rewind_at_an_existing_deadline() {
    use ClockEventKind::{ColorCycle, Life};
    use ClockLifePreset::{Bloom, LongRewind, Quick, Rewind};

    // Two eligible events make the ordinary and three-to-one draws easy
    // to distinguish. Every run starts with the same Demo cadence.
    let draw = |seed, second, preset| {
        let mut schedule =
            EventSchedule::new(ClockEventProfile::Demo, ClockEvents::default(), seed);
        let reading = ClockReading::new(12, 59, second);
        let deadline = schedule.next_event_tick.unwrap();
        schedule.ready_at.fill(deadline + 1);
        schedule.ready_at[ColorCycle as usize] = 0;
        schedule.ready_at[Life as usize] = 0;
        schedule.tick = deadline - 1;
        assert_eq!(schedule.due_event_at(true, reading, preset, false), None);
        schedule.advance_tick();
        schedule.due_event_at(true, reading, preset, false).unwrap()
    };
    let mut ordinary = 0;
    let mut weighted = 0;
    for seed in 0..1000 {
        let normal = draw(seed, 0, Rewind);
        let near = draw(seed, 40, Rewind);
        assert_eq!(draw(seed, 40, Bloom), normal);
        assert_eq!(draw(seed, 40, Quick), normal);
        assert_eq!(draw(seed, 40, LongRewind), normal);
        assert_eq!(draw(seed, 23, LongRewind), near);
        ordinary += usize::from(normal == Life);
        weighted += usize::from(near == Life);
    }
    assert!((430..570).contains(&ordinary), "{ordinary}");
    assert!((680..820).contains(&weighted), "{weighted}");

    for seed in 0..64 {
        let mut schedule =
            EventSchedule::new(ClockEventProfile::Calm, ClockEvents::default(), seed);
        schedule.tick = schedule.next_event_tick.unwrap();
        let reading = ClockReading::new(23, 59, 40);
        schedule.last_kind = Some(Life);
        assert_ne!(
            schedule.due_event_at(true, reading, Rewind, false),
            Some(Life)
        );
        schedule.last_kind = None;
        schedule.ready_at[Life as usize] = schedule.tick + 1;
        assert_ne!(
            schedule.due_event_at(true, reading, Rewind, false),
            Some(Life)
        );
        schedule.ready_at[Life as usize] = 0;
        schedule.enabled.life = false;
        schedule.enabled.counting_sheep = false;
        assert_ne!(
            schedule.due_event_at(true, reading, Rewind, false),
            Some(Life)
        );
    }
}

#[test]
fn december_scheduling_weights_snow_and_cocoa_higher_without_blocking_other_events() {
    let december = ClockReading::new(12, 0, 0)
        .unwrap()
        .with_date(crate::ClockDate::new(2026, 12, 1).unwrap());
    let mut dec_winter = 0usize;
    let mut normal_winter = 0usize;
    let mut dec_other = 0usize;
    for seed in 0..300u64 {
        let mut dec = EventSchedule::new(ClockEventProfile::Demo, ClockEvents::default(), seed);
        let dec_wait = dec.next_event_tick.unwrap();
        advance(&mut dec, dec_wait);
        let dk = dec
            .due_event_at(true, Some(december), ClockLifePreset::Random, false)
            .unwrap();
        if matches!(dk, ClockEventKind::Snow | ClockEventKind::Cocoa) {
            dec_winter += 1;
        } else {
            dec_other += 1;
        }
        let mut reg = EventSchedule::new(ClockEventProfile::Demo, ClockEvents::default(), seed);
        let reg_wait = reg.next_event_tick.unwrap();
        advance(&mut reg, reg_wait);
        let rk = reg.due_event(true).unwrap();
        if matches!(rk, ClockEventKind::Snow | ClockEventKind::Cocoa) {
            normal_winter += 1;
        }
    }
    assert!(
        dec_other > 100,
        "other events must still run in December: {dec_other}"
    );
    assert!(
        dec_winter > normal_winter + 25,
        "December should favor Snow/Cocoa: dec={dec_winter} normal={normal_winter}"
    );
}
