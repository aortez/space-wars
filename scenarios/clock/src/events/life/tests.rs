use super::*;
use crate::{
    ActivityOutcome, ActivityRequest, ActivityResult, ClockAction, ClockActivity, ClockConfig,
    ClockReading, ClockScenario, arena_fixture, events::ActiveEvent, grass::PlantPlayback,
};
use engine_common::{
    ClockAfterglow, ClockEventKind, ClockEventProfile, ClockFont, ClockTimeFormat, Scenario,
};
use std::time::Duration;

fn board(size: [usize; 2], points: &[(usize, usize)]) -> Board {
    let mut b = Board::new(size, 0);
    for &(x, y) in points {
        b.seed(y * size[0] + x);
    }
    b
}

#[test]
fn simultaneous_b3_s23_and_dead_edges() {
    let mut b = board([5, 5], &[(1, 2), (2, 2), (3, 2)]);
    let vertical = board([5, 5], &[(2, 1), (2, 2), (2, 3)]);
    assert_eq!(b.evolve(), None);
    assert_eq!(b.frame(1), vertical.frame(0));
    assert_eq!(b.evolve(), None);
    assert_eq!(b.evolve(), None);
    assert_eq!(b.evolve(), Some(Ending::Cycle(2)));
    let mut corner = board([6, 6], &[(0, 0), (1, 0), (0, 1)]);
    corner.evolve();
    assert_eq!(corner.live(), 4);
    assert!(Board::occupied(corner.frame(1), 7));
    assert_eq!(corner.evolve(), None);
    assert_eq!(corner.evolve(), Some(Ending::Still));
    let mut separated = board([5, 5], &[(0, 0), (4, 0), (0, 4), (4, 4)]);
    assert_eq!(separated.evolve(), Some(Ending::Extinction));
}

#[test]
fn a_translating_glider_survives_history_wrap_and_replays() {
    let mut glider = board([32, 32], &[(2, 1), (3, 2), (1, 3), (2, 3), (3, 3)]);
    let mut replay = glider.clone();
    for g in 1..=72 {
        assert_eq!(glider.evolve(), None);
        assert_eq!(replay.evolve(), None);
        assert_eq!(glider.live(), 5);
        assert_eq!(glider.frame(g), replay.frame(g));
    }
    assert!(Board::occupied(glider.frame(72), 19 * 32 + 20));
}

fn clock(preset: Preset) -> ClockState {
    let mut state = ClockScenario::init(
        ClockConfig {
            event_profile: ClockEventProfile::Off,
            life_preset: preset,
            ..Default::default()
        },
        42,
    );
    read(&mut state, 12, 59);
    state
}

fn read(state: &mut ClockState, h: u8, m: u8) {
    ClockScenario::step(
        state,
        &[ClockAction::set_reading(
            ClockReading::new(h, m, 0).unwrap(),
        )],
        Duration::ZERO,
    );
}

fn play(state: &mut ClockState) {
    ClockScenario::step(
        state,
        &[ClockAction::preview_event(ClockEventKind::Life)],
        Duration::ZERO,
    );
    assert!(state.life_active());
}

fn advance(state: &mut ClockState, n: u64) {
    for _ in 0..n {
        ClockScenario::step(state, &[], Duration::from_nanos(16_666_667));
    }
}

fn life(state: &ClockState) -> &LifeEvent {
    let Some(ActiveEvent::Life(event)) = state.active_event.as_ref() else {
        panic!("expected Life")
    };
    event
}

#[test]
fn seed_tracks_the_actual_digits_in_each_font_format_and_layout() {
    for aspect in [800. / 480., 1024. / 768., 480. / 800.] {
        for format in [ClockTimeFormat::TwelveHour, ClockTimeFormat::TwentyFourHour] {
            for font in ClockFont::ALL {
                let mut state = clock(Preset::Bloom);
                state.set_aspect_ratio(aspect);
                let mut settings = state.settings();
                settings.fonts.selected = font;
                settings.time_format = format;
                state.configure(settings);
                let mut seeds = Vec::new();
                for (h, m) in [(1, 11), (8, 58)] {
                    read(&mut state, h, m);
                    let seed = LifeEvent::capture(&state, 19);
                    assert_eq!(seed.original.font, font);
                    let digits = seed.grid.digits(Layout::new(aspect), state.display());
                    assert!(seed.cells().all(|(i, on, _)| !on || digits[i]));
                    assert_eq!(seed.scenery_cells, 0);
                    assert!(seed.digit_cells > 0);
                    assert!(seed.grid.size.iter().all(|n| (1..=160).contains(n)));
                    let mut copy = LifeEvent::capture(&state, 19);
                    assert_eq!(seed.board.frame(0), copy.board.frame(0));
                    seeds.push(seed.board.frame(0).to_vec());
                    let mut trace = vec![copy.board.live()];
                    for _ in 0..5 {
                        let end = copy.board.evolve();
                        trace.push(copy.board.live());
                        if end.is_some() {
                            break;
                        }
                    }
                    eprintln!("{aspect:.2} {format:?} {font:?} {h}:{m} {trace:?}");
                }
                assert_ne!(seeds[0], seeds[1]);
            }
        }
    }
}

#[test]
fn random_draws_one_performance_and_keeps_it_until_the_return() {
    let mut rng = StdRng::seed_from_u64(448);
    let mut counts = [0_i32; 4];
    for _ in 0..20_000 {
        let profile = Profile::choose(Preset::Random, &mut rng);
        assert!(profile.tick_limit() <= MAX_TICKS);
        match profile.preset {
            Preset::Bloom => counts[0] += 1,
            Preset::Quick => counts[1] += 1,
            Preset::Rewind => counts[2] += 1,
            Preset::LongRewind => counts[3] += 1,
            Preset::Random => panic!("Random must resolve to a performance"),
        }
    }
    for (draws, expected) in counts.into_iter().zip([7000, 5000, 7000, 1000]) {
        assert!((draws - expected).abs() < 300, "{counts:?}");
    }

    let mut state = clock(Preset::Random);
    play(&mut state);
    let chosen = state.life_state().unwrap();
    let mut settings = state.settings();
    for preset in Preset::ALL {
        settings.life_preset = preset;
        state.configure(settings.clone());
        advance(&mut state, SECOND);
        let live = state.life_state().unwrap();
        assert_eq!(live.preset, chosen.preset);
        assert_eq!(live.tick_limit, chosen.tick_limit);
        assert_eq!(live.seed, chosen.seed);
    }
}

#[test]
fn minute_timing_uses_the_same_random_draw_as_capture() {
    let state = clock(Preset::Random);
    for seed in 0..64 {
        let visit = LifeEvent::capture(&state, seed);
        let preset = visit.diagnostics().preset;
        for second in [20, 21, 26, 27, 36, 37, 42, 43] {
            let expected = match preset {
                Preset::Rewind => (37..=42).contains(&second),
                Preset::LongRewind => (21..=26).contains(&second),
                _ => false,
            };
            assert_eq!(rewind_near_minute(Preset::Random, seed, second), expected);
        }
    }
}

#[test]
fn presets_bound_the_visit_and_rewind_the_actual_generation_sequence() {
    for (preset, limit) in [
        (Preset::Bloom, 30),
        (Preset::Quick, 16),
        (Preset::Rewind, 30),
        (Preset::LongRewind, 52),
    ] {
        let mut state = clock(preset);
        play(&mut state);
        let profile = life(&state).profile;
        assert_eq!(profile.tick_limit(), limit * SECOND);
        let mut history = vec![life(&state).board.frame(0).to_vec()];
        advance(&mut state, TRANSITION);
        while state.event_phase() == Some(EventPhase::Evolving) {
            advance(&mut state, profile.generation_ticks);
            let event = life(&state);
            history.push(event.board.frame(event.board.generation).to_vec());
            assert!(history.len() <= profile.generations + 1);
        }
        assert_eq!(
            state.event_phase() == Some(EventPhase::Rewinding),
            profile.rewind
        );
        while state.event_phase() == Some(EventPhase::Rewinding) {
            let event = life(&state);
            assert_eq!(
                event.board.frame(event.board.generation),
                history.pop().unwrap()
            );
            let ticks = event.diagnostics().generation_ticks;
            advance(&mut state, ticks);
        }
        if profile.rewind {
            assert_eq!(history.len(), 1);
            assert_eq!(life(&state).board.frame(0), history[0]);
        }
        assert_eq!(state.event_phase(), Some(EventPhase::Reforming));
        assert!(life(&state).ending.is_some());
        advance(&mut state, TRANSITION);
        assert!(state.life_state().is_none());
        assert!(state.simulation_tick() <= limit * SECOND);
        assert_eq!(
            state.event_ready_at_tick(ClockEventKind::Life),
            state.simulation_tick() + 120 * SECOND
        );
    }
}

#[test]
fn rewind_fills_in_the_original_digits_before_the_current_time_takes_over() {
    use crate::render::{ACTIVE_CELL_LAYER, filled_polygons_with_alpha};
    let cells = |state: &ClockState| {
        filled_polygons_with_alpha(&ClockScenario::render_frame(state), ACTIVE_CELL_LAYER)
    };
    for preset in [Preset::Rewind, Preset::LongRewind] {
        let mut state = clock(preset);
        play(&mut state);
        advance(&mut state, TRANSITION);
        let seed = cells(&state);
        read(&mut state, 13, 0);
        while !life(&state).restoring_seed() {
            assert!(state.simulation_tick() < MAX_TICKS);
            advance(&mut state, 1);
        }
        let start = cells(&state);
        advance(&mut state, SECOND / 2);
        let midway = cells(&state);
        assert!(midway != start && midway != seed);
        assert_eq!(state.life_state().unwrap().generation, 1);
        ClockScenario::step(&mut state, &[], Duration::ZERO);
        assert!(cells(&state) == midway);

        // At least the last tenth of a second shows the complete old face.
        advance(&mut state, SECOND / 2 - SECOND / 10);
        assert!(cells(&state) == seed);
        advance(&mut state, SECOND / 10);
        assert_eq!(state.event_phase(), Some(EventPhase::Reforming));
        assert!(cells(&state) == seed);
        advance(&mut state, TRANSITION / 2);
        assert!(cells(&state) != seed);
        advance(&mut state, TRANSITION / 2);
        assert!(!state.life_active());
        assert_eq!(state.reading(), ClockReading::new(13, 0, 0));
    }
}

#[test]
fn stable_places_settle_before_the_carry_and_stay_still() {
    use crate::render::{ACTIVE_CELL_LAYER, filled_polygons_with_alpha};
    let places = |state: &ClockState| {
        let layout = Layout::new(state.aspect_ratio());
        let cells =
            filled_polygons_with_alpha(&ClockScenario::render_frame(state), ACTIVE_CELL_LAYER);
        std::array::from_fn::<_, 4, _>(|slot| {
            let origin = layout.digit_origin(slot);
            // The normal face walks segments, Life walks glyph rows. Compare
            // the actual lit polygons and their opacity in spatial order.
            let mut shapes = cells
                .iter()
                .filter(|(points, _)| {
                    (origin.x..origin.x + 6.0 * layout.pitch).contains(&points[0].x)
                        && (origin.y..origin.y + 9.0 * layout.pitch).contains(&points[0].y)
                })
                .cloned()
                .collect::<Vec<_>>();
            shapes.sort_by(|a, b| {
                a.0[0]
                    .y
                    .total_cmp(&b.0[0].y)
                    .then(a.0[0].x.total_cmp(&b.0[0].x))
            });
            shapes
        })
    };
    for (start, end, changed) in [
        ((12, 34), (12, 34), [false; 4]),
        ((12, 34), (12, 35), [false, false, false, true]),
        ((12, 59), (13, 0), [false, true, true, true]),
        ((23, 59), (0, 0), [true; 4]),
    ] {
        let mut state = clock(Preset::Rewind);
        read(&mut state, start.0, start.1);
        play(&mut state);
        read(&mut state, end.0, end.1);
        while state.event_phase() != Some(EventPhase::Reforming) {
            assert!(state.simulation_tick() < MAX_TICKS);
            advance(&mut state, 1);
        }
        assert_eq!(life(&state).target.changing, changed);
        let original = places(&state);
        advance(&mut state, 7);
        if changed == [true; 4] {
            let first = places(&state);
            assert!(first[..3] == original[..3]);
            assert!(first[3] != original[3]);
        }
        advance(&mut state, 35);
        let settled = places(&state);
        advance(&mut state, 30);
        let midway = places(&state);
        advance(&mut state, TRANSITION - 72);
        let final_face = places(&state);
        assert!(!state.life_active());
        for slot in 0..4 {
            if !changed.contains(&true) {
                assert!(settled[slot] != original[slot] && settled[slot] != final_face[slot]);
            } else if !changed[slot] {
                assert!(
                    settled[slot] == midway[slot],
                    "{start:?} {slot} moved during the carry"
                );
                assert!(
                    settled[slot] == final_face[slot],
                    "{start:?} {slot} moved at the handoff"
                );
            } else if changed.contains(&false) {
                assert!(settled[slot] == original[slot]);
                assert!(midway[slot] != original[slot]);
            }
        }
    }
}

#[test]
fn a_first_generation_extinction_still_gently_restores_the_seed() {
    let mut state = clock(Preset::Rewind);
    play(&mut state);
    let Some(ActiveEvent::Life(event)) = &mut state.active_event else {
        unreachable!()
    };
    event.board = board(event.grid.size, &[(3, 3)]);
    let first = event.profile.generation_ticks;
    advance(&mut state, TRANSITION + first);
    let playback = state.life_state().unwrap();
    assert_eq!(playback.ending, Some(Ending::Extinction));
    assert_eq!(playback.generation_ticks, SECOND);
    assert_eq!(playback.live, 0);
    advance(&mut state, SECOND - 1);
    assert!(life(&state).restoring_seed());
    advance(&mut state, 1);
    assert_eq!(state.event_phase(), Some(EventPhase::Reforming));
    assert_eq!(state.life_state().unwrap().live, 1);
}

#[test]
fn early_endings_use_the_full_return_without_reseeding() {
    for (cells, end, generations) in [
        (vec![(3, 3)], Ending::Extinction, 1),
        (vec![(2, 2), (3, 2), (2, 3), (3, 3)], Ending::Still, 2),
        (vec![(2, 2), (3, 2), (4, 2)], Ending::Cycle(2), 4),
    ] {
        let mut state = clock(Preset::Bloom);
        play(&mut state);
        let Some(ActiveEvent::Life(event)) = &mut state.active_event else {
            unreachable!()
        };
        event.board = board(event.grid.size, &cells);
        advance(&mut state, TRANSITION + generations * 6);
        assert_eq!(state.life_state().unwrap().ending, Some(end));
        assert_eq!(state.event_phase(), Some(EventPhase::Reforming));
        advance(&mut state, TRANSITION - 1);
        assert_eq!(life(&state).board.generation, generations as usize);
        advance(&mut state, 1);
        assert!(!state.life_active());
    }
}

#[test]
fn suspended_garden_and_rolling_body_resume_one_tick_at_a_time() {
    let mut state = clock(Preset::Rewind);
    state.set_plant_playback(PlantPlayback::OnePerSecond);
    state.admit_soil();
    state.set_plant_conditions(1000, [1000; 2]);
    state.plant_grass(10).unwrap();
    advance(&mut state, 60);
    let ball = state.rolling_arena_ball(3., 2.);
    state.admit_arena_fixture(&[ball]).unwrap();
    advance(&mut state, 1);
    let balls = state.arena_fixtures();
    let garden = state.grass_state();
    let surfaces = state.digit_surfaces();
    let identity = state.arena_state().accounting;
    play(&mut state);
    assert!(life(&state).scenery_cells > 0);
    advance(&mut state, 300);
    let frozen = state.life_state();
    let frame = ClockScenario::render_frame(&state);
    for _ in 0..120 {
        ClockScenario::step(&mut state, &[], Duration::ZERO);
    }
    assert_eq!(frozen, state.life_state());
    assert_eq!(frame, ClockScenario::render_frame(&state));
    for _ in 0..MAX_TICKS {
        if !state.life_active() {
            break;
        }
        advance(&mut state, 1);
    }
    assert!(!state.life_active());
    assert_eq!(state.arena_fixtures(), balls);
    assert_eq!(state.arena_state().accounting, identity);
    assert_eq!(state.grass_state(), garden);
    assert_eq!(state.digit_surfaces(), surfaces);
    advance(&mut state, 1);
    let after = state.arena_fixtures();
    assert_eq!(after[0].index, balls[0].index);
    let dx = after[0].balls[0].position.x - balls[0].balls[0].position.x;
    assert!(dx > 0.0 && dx < 0.25, "one step, dx={dx}");
}

#[test]
fn a_tree_contributes_without_being_consumed() {
    let mut state = ClockScenario::init(
        ClockConfig {
            arena_fixture: arena_fixture::FixtureStart::Evergreen,
            ..Default::default()
        },
        42,
    );
    read(&mut state, 10, 15);
    let trees = state.evergreens();
    play(&mut state);
    assert!(life(&state).scenery_cells > 0);
    advance(&mut state, 123);
    assert_eq!(trees, state.evergreens());
    state.set_aspect_ratio(0.6);
    assert!(!state.life_active());
    assert_eq!(state.evergreens().len(), trees.len());
}

#[test]
fn afterglow_follows_the_minute_but_supports_change_only_once_at_the_end() {
    let mut state = clock(Preset::Rewind);
    let mut settings = state.settings();
    settings.afterglow = ClockAfterglow::GhostDigits;
    state.configure(settings);
    let old = state.digit_surfaces();
    play(&mut state);
    advance(&mut state, 200);
    let before = ClockScenario::render_frame(&state);
    read(&mut state, 0, 0);
    assert_ne!(before, ClockScenario::render_frame(&state));
    assert_eq!(state.digit_surfaces(), old);
    let mut budget = MAX_TICKS;
    while state.event_phase() != Some(EventPhase::Reforming) {
        assert!(budget > 0);
        advance(&mut state, 1);
        budget -= 1;
    }
    advance(&mut state, 90);
    read(&mut state, 12, 58);
    assert_eq!(state.digit_surfaces(), old);
    assert_eq!(state.phase_tick(), 90);
    advance(&mut state, 30);
    assert!(!state.life_active());
    let mut control = clock(Preset::Rewind);
    read(&mut control, 12, 58);
    assert_eq!(state.display(), control.display());
    assert_eq!(state.segments(), control.segments());
    assert_eq!(state.digit_surfaces(), control.digit_surfaces());
    assert_eq!(state.surface_accounting(), control.surface_accounting());
}

#[test]
fn losing_then_regaining_time_retargets_the_return_without_extending_it() {
    let mut state = clock(Preset::LongRewind);
    play(&mut state);
    advance(&mut state, TRANSITION + SECOND);
    let held = state.digit_surfaces();
    ClockScenario::step(
        &mut state,
        &[ClockAction::set_time_unknown()],
        Duration::ZERO,
    );
    assert!(state.display().is_unknown());
    assert_eq!(state.event_phase(), Some(EventPhase::Reforming));
    assert_eq!(
        state.life_state().unwrap().ending,
        Some(Ending::TimeUnknown)
    );
    advance(&mut state, TRANSITION - 6);
    let mut settings = state.settings();
    settings.fonts.selected = ClockFont::Serif;
    settings.time_format = ClockTimeFormat::TwelveHour;
    state.configure(settings.clone());
    read(&mut state, 13, 0);
    advance(&mut state, 5);
    assert_eq!(state.digit_surfaces(), held);
    assert_eq!(state.phase_tick(), TRANSITION - 1);
    let _ = ClockScenario::render_frame(&state);
    advance(&mut state, 1);
    assert!(!state.life_active());
    let mut expected = clock(Preset::LongRewind);
    expected.configure(settings);
    read(&mut expected, 13, 0);
    assert_eq!(state.display(), expected.display());
    assert_eq!(state.segments(), expected.segments());
    assert_eq!(state.active_font(), ClockFont::Serif);
}

#[test]
fn solo_guards_cover_actions_player_visitors_and_the_activity_chooser() {
    let mut state = clock(Preset::Quick);
    let request = ClockAction::activity(ActivityRequest {
        serial: 1,
        activity: ClockActivity::Event(ClockEventKind::Life),
        expected: Some(ActivityOutcome::Start),
    });
    ClockScenario::step(&mut state, &[request.clone(), request], Duration::ZERO);
    assert_eq!(
        state.activity_result(1),
        Some(ActivityResult::Accepted(ActivityOutcome::Start))
    );
    assert_eq!(state.event_id(), 1);
    for kind in ClockEventKind::ALL {
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::preview_event(kind),
                ClockAction::trigger_event(kind),
            ],
            Duration::ZERO,
        );
        assert!(state.life_active());
    }
    ClockScenario::step(
        &mut state,
        &[ClockAction::toggle_player_duck(1)],
        Duration::ZERO,
    );
    assert!(
        state.duck_state().is_none()
            && state.crow_state().is_none()
            && state.spider_state().is_none()
    );
    assert_eq!(state.event_id(), 1);
    ClockScenario::step(&mut state, &[ClockAction::next_event()], Duration::ZERO);
    assert!(!state.life_active());
    for kind in [
        ClockEventKind::DigitSlide,
        ClockEventKind::Duck,
        ClockEventKind::Crow,
        ClockEventKind::Spider,
    ] {
        let mut state = clock(Preset::Quick);
        state.preview_event(kind);
        state.preview_event(ClockEventKind::Life);
        assert!(!state.life_active());
        assert_eq!(state.event_id(), 1);
    }
}
