use super::*;
use crate::{
    ActivityOutcome, ActivityOutlook, ActivityRefusal, ActivityRequest, ActivityResult,
    ClockAction, ClockActivity, ClockConfig, ClockDate, ClockScenario, ClockState,
    digit_surface_tests::only, events::EventLifecycle,
};
use engine_common::{
    Action, ClockCalendarBlock as Block,
    ClockEventKind::{self, Calendar as KIND},
    ClockEventProfile as Profile, ClockLampMode, RenderPrimitive, Scenario,
};
use std::time::Duration;

const DT: Duration = Duration::from_nanos(16_666_667);
const ACTIVITY: ClockActivity = ClockActivity::Event(KIND);

fn dated(year: u16, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> ClockReading {
    ClockReading::new(hour, minute, second)
        .unwrap()
        .with_date(ClockDate::new(year, month, day).unwrap())
}

fn clock(profile: Profile) -> ClockState {
    let mut state = ClockScenario::init(
        ClockConfig {
            event_profile: profile,
            events: only(KIND),
            lamps: ClockLampMode::Steady,
            ..Default::default()
        },
        186,
    );
    act(
        &mut state,
        ClockAction::set_reading(dated(2024, 9, 30, 23, 59, 59)),
    );
    state
}

fn act(state: &mut ClockState, action: Action) {
    ClockScenario::step(state, &[action], Duration::ZERO);
}

fn advance(state: &mut ClockState, ticks: u64) {
    for _ in 0..ticks {
        ClockScenario::step(state, &[], DT);
    }
}

fn choose(
    state: &mut ClockState,
    serial: u64,
    expected: Option<ActivityOutcome>,
) -> ActivityResult {
    act(
        state,
        ClockAction::activity(ActivityRequest {
            serial,
            activity: ACTIVITY,
            expected,
        }),
    );
    state.activity_result(serial).unwrap()
}

#[test]
fn fifteen_seconds_include_both_fades_and_return_to_the_latest_face() {
    let mut state = clock(Profile::Off);
    let mut settings = state.settings();
    settings.show_date = true;
    settings.events.calendar = false;
    settings.time_format = ClockTimeFormat::TwelveHour;
    act(&mut state, ClockAction::configure(settings));
    assert_eq!(state.next_event_tick(), None);
    assert_eq!(
        choose(&mut state, 1, Some(ActivityOutcome::Start)),
        ActivityResult::Accepted(ActivityOutcome::Start)
    );
    let id = state.event_id();
    for (tick, phase, phase_tick, opacity) in [
        (0, EventPhase::Opening, 0, 0),
        (30, EventPhase::Opening, 30, 500),
        (59, EventPhase::Opening, 59, 999),
        (60, EventPhase::Presenting, 0, 1000),
        (839, EventPhase::Presenting, 779, 1000),
        (840, EventPhase::Closing, 0, 1000),
        (870, EventPhase::Closing, 30, 500),
        (899, EventPhase::Closing, 59, 1),
    ] {
        let elapsed = state.simulation_tick();
        advance(&mut state, tick - elapsed);
        let shown = state.calendar_state().unwrap();
        assert_eq!((shown.ticks, shown.opacity_milli), (tick, opacity));
        assert_eq!(state.event_phase(), Some(phase));
        assert_eq!(shown.phase, phase.as_str());
        assert_eq!(state.phase_tick(), phase_tick);
        assert_eq!(state.settings(), settings);
        assert_eq!(state.event_id(), id);
        let frozen = ClockScenario::render_frame(&state);
        assert!(
            frozen
                .layers
                .iter()
                .flat_map(|l| &l.primitives)
                .all(|p| !matches!(p, RenderPrimitive::Text(_)))
        );
        ClockScenario::step(&mut state, &[], Duration::ZERO);
        assert_eq!(ClockScenario::render_frame(&state), frozen);
    }
    let next = dated(2024, 10, 1, 0, 0, 0);
    ClockScenario::step(&mut state, &[ClockAction::set_reading(next)], DT);
    assert_eq!(state.simulation_tick(), 900);
    assert_eq!(state.calendar_state(), None);
    assert_eq!(state.event_kind(), None);
    assert_eq!(state.event_ready_at_tick(KIND), 4500);
    assert_eq!(state.lifecycle(), EventLifecycle::Cooldown);
    let mut reference = clock(Profile::Off);
    act(&mut reference, ClockAction::configure(settings));
    act(&mut reference, ClockAction::set_reading(next));
    assert_eq!(state.display(), reference.display());
    assert_eq!(state.segments(), reference.segments());
    assert_eq!(
        ClockScenario::render_frame(&state),
        ClockScenario::render_frame(&reference)
    );
    advance(&mut state, 4700);
    assert_eq!(state.next_event_tick(), None);
    assert_eq!(state.event_id(), id);
}

#[test]
fn calendar_reflows_in_each_phase_without_restarting_or_catching_up() {
    for age in [17, 450, 879] {
        let mut state = clock(Profile::Demo);
        let mut settings = state.settings();
        settings.events.digit_slide = true;
        act(&mut state, ClockAction::configure(settings));
        act(&mut state, ClockAction::trigger_event(KIND));
        advance(&mut state, age);
        let id = state.event_id();
        let phase = state.event_phase();
        let now = state.simulation_tick();
        let mut shown = state.calendar_state().unwrap();
        assert_eq!((shown.today_index, shown.time.as_str()), (35, "23:59"));
        for (reading, label) in [
            (dated(2024, 10, 1, 0, 0, 0), "00:00"),
            (dated(2024, 12, 31, 23, 59, 59), "23:59"),
            (dated(2025, 1, 1, 0, 0, 0), "00:00"),
            (dated(2024, 2, 29, 7, 1, 5), "07:01"),
            (dated(2024, 3, 10, 1, 59, 59), "01:59"),
            (dated(2024, 3, 10, 3, 0, 0), "03:00"),
            (dated(2024, 11, 3, 1, 59, 59), "01:59"),
            (dated(2024, 11, 3, 1, 0, 0), "01:00"),
            (dated(2024, 9, 30, 23, 59, 59), "23:59"),
        ] {
            act(&mut state, ClockAction::set_reading(reading));
            let current = state.calendar_state().unwrap();
            assert_eq!(current.date, reading.date().unwrap().parts());
            assert_eq!(current.time, label);
            assert_eq!(current.ticks, age);
            assert_eq!(current.opacity_milli, shown.opacity_milli);
            assert_eq!(
                state.display(),
                crate::digits::snapshot(reading, state.time_format())
            );
        }
        settings.time_format = ClockTimeFormat::TwelveHour;
        settings.week_start = ClockWeekStart::Sunday;
        settings.show_date = !settings.show_date;
        settings.events.calendar = false;
        act(&mut state, ClockAction::configure(settings));
        shown = state.calendar_state().unwrap();
        assert_eq!(shown.week_start, ClockWeekStart::Sunday);
        assert_eq!((shown.today_index, shown.time.as_str()), (29, "11:59 PM"));
        for (width, height) in [(800., 480.), (480., 800.), (1024., 768.), (512., 384.)] {
            state.set_viewport(width, height);
            assert_eq!(state.calendar_state().unwrap(), shown);
            assert_eq!(
                (
                    state.simulation_tick(),
                    state.event_phase(),
                    state.event_id()
                ),
                (now, phase, id)
            );
            let _ = ClockScenario::render_frame(&state);
        }
        advance(&mut state, TOTAL_TICKS - age);
        assert_eq!(state.event_kind(), None);
        assert_eq!(state.event_id(), id);
        assert_eq!(state.simulation_tick(), TOTAL_TICKS);
    }
}

#[test]
fn time_and_date_loss_hide_the_card_instantly_and_recovery_never_replays_it() {
    for age in [1, 120, 899] {
        for unknown in [false, true] {
            let mut state = clock(Profile::Demo);
            let time_only = ClockReading::new(13, 52, 0).unwrap();
            let mut settings = state.settings();
            settings.time_format = ClockTimeFormat::TwelveHour;
            settings.show_date = true;
            act(&mut state, ClockAction::configure(settings));
            act(&mut state, ClockAction::preview_event(KIND));
            advance(&mut state, age);
            let id = state.event_id();
            let lost = if unknown {
                ClockAction::set_time_unknown()
            } else {
                ClockAction::set_reading(time_only)
            };
            act(&mut state, lost.clone());
            assert_eq!(state.calendar_state(), None);
            assert_eq!(state.event_kind(), None);
            assert_eq!(state.date_label(), None);
            assert_eq!(state.display().is_unknown(), unknown);
            if unknown {
                assert!(state.display().meridiem.is_none());
            }
            let mut reference = clock(Profile::Demo);
            act(&mut reference, ClockAction::configure(settings));
            act(&mut reference, lost);
            assert_eq!(
                ClockScenario::render_frame(&state),
                ClockScenario::render_frame(&reference)
            );
            let available = state.event_ready_at_tick(KIND);
            assert_eq!(available, age + 3600);
            let reason = if unknown {
                ActivityRefusal::TimeUnknown
            } else {
                ActivityRefusal::Calendar(Block::NoDate)
            };
            assert_eq!(
                choose(&mut state, 1, None),
                ActivityResult::Unavailable(reason)
            );
            for request in [
                ClockAction::trigger_event(KIND),
                ClockAction::preview_event(KIND),
                ClockAction::next_event(),
            ] {
                act(&mut state, request);
                assert_eq!(state.event_id(), id);
                assert_eq!(state.event_ready_at_tick(KIND), available);
            }
            advance(&mut state, 3700);
            assert_eq!(state.next_event_tick(), None);
            act(
                &mut state,
                ClockAction::set_reading(dated(2026, 1, 1, 14, 5, 0)),
            );
            let due = state.next_event_tick().unwrap();
            assert!((360..=600).contains(&(due - state.simulation_tick())));
            assert!(state.calendar_state().is_none());
            assert_eq!(state.event_id(), id);
        }
    }
}

#[test]
fn automatic_visits_obey_the_shared_cadence_and_reuse_delay_after_finish_or_cancellation() {
    assert_eq!(KIND as u8, 24);
    assert_eq!(ClockEventKind::CountingSheep as u8, 23);
    let mut disabled = clock(Profile::Off);
    advance(&mut disabled, 4600);
    assert_eq!(disabled.event_id(), 0);
    act(&mut disabled, ClockAction::next_event());
    assert_eq!(disabled.event_kind(), Some(KIND));

    for (profile, waits) in [(Profile::Calm, 2700..=4500), (Profile::Demo, 360..=600)] {
        for cancel in [false, true] {
            let mut state = clock(profile);
            let due = state.next_event_tick().unwrap();
            assert!(waits.contains(&due));
            advance(&mut state, due - 1);
            assert_eq!(state.event_id(), 0);
            advance(&mut state, 1);
            assert_eq!(state.event_id(), 1);
            assert_eq!(state.calendar_state().unwrap().ticks, 0);
            if cancel {
                advance(&mut state, 45);
                act(&mut state, ClockAction::next_event());
            } else {
                advance(&mut state, TOTAL_TICKS);
            }
            assert_eq!(state.event_kind(), None);
            let ready = state.simulation_tick() + 3600;
            assert_eq!(state.event_ready_at_tick(KIND), ready);
            advance(&mut state, 3599);
            assert_eq!(state.event_id(), 1);
            let next = state.next_event_tick().unwrap();
            assert!(next >= ready);
            let remaining = next - state.simulation_tick();
            advance(&mut state, remaining);
            assert_eq!(state.event_id(), 2);
            assert_eq!(state.event_kind(), Some(KIND));
        }
    }
}

#[test]
fn calendar_requests_leave_visitors_players_and_ongoing_performances_in_place() {
    use ClockEventKind::{Duck, Rain, Spider, Tanks};
    for occupant in [
        Duck,
        Spider,
        Rain,
        Tanks,
        ClockEventKind::Crow,
        ClockEventKind::Chess,
    ] {
        let mut state = clock(Profile::Off);
        if occupant == ClockEventKind::Crow {
            assert!(state.preview_crows(crate::crow::MAX_CROWS));
        } else {
            act(&mut state, ClockAction::preview_event(occupant));
        }
        assert!(state.room_busy(), "{occupant:?}");
        assert_eq!(state.calendar_block(KIND), Some(Block::Busy));
        let before = (
            state.event_id(),
            state.event_kind(),
            state.arena_accounting(),
            state.phase_tick(),
        );
        assert!(matches!(
            choose(&mut state, 1, None),
            ActivityResult::Busy(_)
        ));
        for action in [
            ClockAction::trigger_event(KIND),
            ClockAction::preview_event(KIND),
            ClockAction::next_event(),
        ] {
            act(&mut state, action);
            assert_eq!(
                (
                    state.event_id(),
                    state.event_kind(),
                    state.arena_accounting(),
                    state.phase_tick()
                ),
                before
            );
            assert!(state.calendar_state().is_none());
            assert!(
                !state
                    .chess_visit()
                    .is_some_and(crate::chess::Visit::packing)
            );
        }
    }

    let mut held = clock(Profile::Demo);
    act(&mut held, ClockAction::toggle_player_duck(1));
    let player = held.player_duck_session().unwrap();
    let id = held.event_id();
    assert!(matches!(
        choose(&mut held, 1, None),
        ActivityResult::Busy(_)
    ));
    act(&mut held, ClockAction::next_event());
    advance(&mut held, 1200);
    assert_eq!(held.player_duck_session(), Some(player));
    assert_eq!(held.event_id(), id);
    assert_eq!(held.next_event_tick(), None);
    assert_eq!(held.calendar_state(), None);
}

#[test]
fn repeated_requests_cannot_restart_a_month_or_admit_a_visitor_beside_it() {
    let mut state = clock(Profile::Off);
    act(&mut state, ClockAction::preview_event(KIND));
    advance(&mut state, 310);
    let displayed = state.calendar_state().unwrap();
    assert_eq!(
        choose(&mut state, 1, None),
        ActivityResult::Busy(ActivityRefusal::Calendar(Block::Active))
    );
    for kind in [
        KIND,
        ClockEventKind::Duck,
        ClockEventKind::Crow,
        ClockEventKind::Spider,
        ClockEventKind::Chess,
    ] {
        assert!(matches!(
            state.activity_outlook(ClockActivity::Event(kind)),
            ActivityOutlook::Refused(_)
        ));
        act(&mut state, ClockAction::trigger_event(kind));
        act(&mut state, ClockAction::preview_event(kind));
    }
    assert!(!state.preview_crows(crate::crow::MAX_CROWS));
    assert!(matches!(
        state.activity_outlook(ClockActivity::PreviewSpaceling),
        ActivityOutlook::Refused(_)
    ));
    for player in [1, 2] {
        assert!(matches!(
            state.activity_outlook(ClockActivity::PlayDuck(player)),
            ActivityOutlook::Refused(_)
        ));
        act(&mut state, ClockAction::toggle_player_duck(player));
    }
    assert_eq!(state.event_id(), 1);
    assert_eq!(state.calendar_state(), Some(displayed));
    assert_eq!(state.arena_accounting().claims, 0);
    assert_eq!(state.player_duck_session(), None);
    assert_eq!(
        state.activity_outlook(ClockActivity::Event(ClockEventKind::Rain)),
        ActivityOutlook::Ready(ActivityOutcome::Replace(KIND))
    );
    act(&mut state, ClockAction::preview_event(ClockEventKind::Rain));
    assert_eq!(state.calendar_state(), None);
    assert_eq!(state.event_kind(), Some(ClockEventKind::Rain));
    assert_eq!(state.event_id(), 2);
    assert_eq!(state.event_ready_at_tick(KIND), 3910);
    act(&mut state, ClockAction::preview_event(KIND));
    assert_eq!(state.event_kind(), Some(ClockEventKind::Rain));
}

#[test]
fn a_tiny_viewport_declines_and_a_same_aspect_resize_removes_only_the_card() {
    let mut state = clock(Profile::Demo);
    state.set_viewport(640., 480.);
    let balls = state.default_arena_fixture();
    let index = state.admit_arena_fixture(&balls).unwrap();
    act(&mut state, ClockAction::preview_event(KIND));
    advance(&mut state, 55);
    let alive = state.arena_fixture(index).unwrap();
    let owners = state.arena_accounting();
    state.set_viewport(320., 240.);
    assert_eq!(state.event_kind(), None);
    assert_eq!(state.arena_fixture(index).unwrap(), alive);
    assert_eq!(state.arena_accounting(), owners);
    assert_eq!(state.calendar_block(KIND), Some(Block::TooSmall));
    assert_eq!(
        choose(&mut state, 1, None),
        ActivityResult::Unavailable(ActivityRefusal::Calendar(Block::TooSmall))
    );
    act(&mut state, ClockAction::trigger_event(KIND));
    act(&mut state, ClockAction::preview_event(KIND));
    act(&mut state, ClockAction::next_event());
    assert_eq!(state.event_id(), 1);
    advance(&mut state, 3800);
    assert_eq!(state.event_id(), 1);
    state.set_viewport(360., 320.);
    assert_eq!(state.calendar_block(KIND), None);
    assert!(state.next_event_tick().unwrap() > state.simulation_tick());
    act(&mut state, ClockAction::preview_event(KIND));
    assert_eq!(state.event_kind(), Some(KIND));
}

#[test]
fn retained_scenery_has_the_same_identity_and_motion_as_a_clock_without_the_card() {
    let scene = || {
        let mut state = clock(Profile::Off);
        state.admit_evergreen().unwrap();
        let balls = state.default_arena_fixture();
        state.admit_arena_fixture(&balls).unwrap();
        state
    };
    let mut shown = scene();
    let mut normal = scene();
    let held = shown.arena_accounting();
    assert_eq!(held.worlds, 1);
    let surfaces = shown.digit_surfaces();
    act(&mut shown, ClockAction::preview_event(KIND));
    assert_eq!(shown.event_kind(), Some(KIND));
    assert_eq!(shown.digit_surfaces(), surfaces);
    let midnight = ClockAction::set_reading(dated(2024, 10, 1, 0, 0, 0));
    for tick in 1..=TOTAL_TICKS {
        if tick == 480 {
            act(&mut shown, midnight.clone());
            act(&mut normal, midnight.clone());
            assert_ne!(shown.digit_surfaces(), surfaces);
        }
        let cached = shown.published.as_ptr();
        advance(&mut shown, 1);
        advance(&mut normal, 1);
        assert_eq!(shown.published.as_ptr(), cached);
        assert_eq!(shown.published_anchored, normal.published_anchored);
        assert_eq!(shown.arena_accounting().steps, held.steps + tick);
        assert_eq!(shown.arena_accounting(), normal.arena_accounting());
        if tick % 60 == 0 {
            assert_eq!(shown.arena_fixtures(), normal.arena_fixtures());
            assert_eq!(shown.evergreens(), normal.evergreens());
            assert_eq!(shown.digit_surfaces(), normal.digit_surfaces());
            assert_eq!(shown.arena.owners(), normal.arena.owners());
        }
    }
    assert_eq!(shown.event_kind(), None);
    assert_eq!(
        ClockScenario::render_frame(&shown),
        ClockScenario::render_frame(&normal)
    );
}

#[test]
fn an_open_ceiling_or_outstanding_invitation_cannot_be_cleared_for_calendar() {
    let mut state = clock(Profile::Off);
    assert!(state.ceiling.start(186));
    for request in [
        ClockAction::trigger_event(KIND),
        ClockAction::preview_event(KIND),
        ClockAction::next_event(),
    ] {
        act(&mut state, request);
        assert_eq!(state.event_kind(), None);
        assert_eq!(state.ceiling.phase, crate::ceiling::Phase::Opening);
    }
    // With a choice of events, Next may close the ceiling for an ordinary
    // preview. Calendar must still wait until a subsequent choice.
    state.config.events.color_cycle = true;
    state.last_started_event = Some(ClockEventKind::CountingSheep);
    act(&mut state, ClockAction::next_event());
    assert_eq!(state.event_kind(), Some(ClockEventKind::ColorCycle));
    let mut state = clock(Profile::Demo);
    state.chess_invite_pending_until = Some(1200);
    for request in [
        ClockAction::trigger_event(KIND),
        ClockAction::preview_event(KIND),
        ClockAction::next_event(),
    ] {
        act(&mut state, request);
        assert_eq!(state.event_kind(), None);
        assert_eq!(state.chess_invite_pending_until, Some(1200));
    }
    advance(&mut state, 900);
    assert_eq!(state.event_id(), 0);
}

#[test]
fn ordinary_periodic_deadline_survives_changes_to_calendar_eligibility() {
    let mut state = clock(Profile::Demo);
    let mut settings = state.settings();
    settings.events.color_cycle = true;
    act(&mut state, ClockAction::configure(settings));
    let wait = state.next_event_tick().unwrap();
    let dated = state.reading().unwrap();
    let time_only = ClockReading::new(23, 59, 59).unwrap();
    for reading in [time_only, dated, time_only, dated] {
        act(&mut state, ClockAction::set_reading(reading));
        assert_eq!(state.next_event_tick(), Some(wait));
    }
    for (width, height) in [(320., 240.), (640., 480.), (320., 240.)] {
        state.set_viewport(width, height);
        assert_eq!(state.next_event_tick(), Some(wait));
    }
    advance(&mut state, wait);
    assert_eq!(state.event_kind(), Some(ClockEventKind::ColorCycle));
}

#[test]
fn grass_keeps_growing_with_the_same_material_and_light_while_the_card_is_visible() {
    let plant = || {
        let mut state = clock(Profile::Off);
        state.set_plant_playback(crate::grass::PlantPlayback::OnePerSecond);
        state.admit_soil();
        state.set_plant_conditions(1000, [1000; 2]);
        state.plant_grass(160).unwrap();
        state
    };
    let mut normal = plant();
    let mut shown = plant();
    act(&mut shown, ClockAction::preview_event(KIND));
    assert_eq!(shown.event_kind(), Some(KIND));
    for _ in 0..15 {
        advance(&mut normal, 60);
        advance(&mut shown, 60);
        assert_eq!(
            shown.plants().plants.observe(),
            normal.plants().plants.observe()
        );
        assert_eq!(shown.grass_state(), normal.grass_state());
        assert_eq!(shown.arena_accounting(), normal.arena_accounting());
    }
    let grown = shown.plants().plants.observe();
    assert_eq!(grown.tick, 15);
    assert!(grown.tissues.len() > 1);
    assert_eq!(shown.event_kind(), None);
}
