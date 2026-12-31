use super::*;
use engine_common::{ClockDuckOutcome, ClockFloorMode};
use events::duck::planner::Surface;

mod composition;
mod falling;
mod join;
mod rain;
mod responsive;
mod takeover;

fn ready(aspect: f32, seed: u64) -> ClockState {
    let mut state = ClockScenario::init(
        ClockConfig {
            aspect_ratio: aspect,
            event_profile: ClockEventProfile::Demo,
            // Dry movement/visual regressions have their own fixed workload.
            // Wet composition is exercised independently below.
            events: ClockEvents {
                falling: false,
                meltdown: false,
                rain: false,
                crow: false,
                explosion: false,
                aquarium: false,
                cell_swap: false,
                grass: false,
                coins: false,
                tanks: false,
                chess: false,
                snow: false,
                spider: false,
                evergreen: false,
                cocoa: false,
                life: false,
                santa: false,
                new_year: false,
                counting_sheep: false,
                calendar: false,
                night_sky: false,
                ..Default::default()
            },
            ..Default::default()
        },
        seed,
    );
    ClockScenario::step(
        &mut state,
        &[ClockAction::set_reading(
            ClockReading::new(12, 59, 59).unwrap(),
        )],
        Duration::ZERO,
    );
    state
}

fn tick(state: &mut ClockState, actions: &[Action]) {
    ClockScenario::step(state, actions, Duration::from_nanos(16_666_667));
}

fn ticks(state: &mut ClockState, count: usize) {
    for _ in 0..count {
        tick(state, &[]);
    }
}

fn toggle(state: &mut ClockState, player: u8) {
    ClockScenario::step(
        state,
        &[ClockAction::toggle_player_duck(player)],
        Duration::ZERO,
    );
}

#[test]
fn duck_polar_senses_use_world_goals_and_only_visible_doors() {
    use engine_core::Vec2;
    use engine_rapier::world::polar::policy::{CreatureContext, ObjectKind};
    for direction in [-1., 1.] {
        let mut state = ready(1.6, 42);
        toggle(&mut state, 1);
        state.duck_visit.as_mut().unwrap().face(direction);
        let sensor = state.duck_polar_sensor().unwrap();
        let context = CreatureContext {
            goal: engine_rapier::navigation::NavigationGoal::target(0, Vec2::ZERO, Vec2::ZERO),
            remaining_seconds: 20.,
            previous_move: 0.,
            previous_jump: false,
            previous_run: false,
            previous_dive: false,
        };
        assert!(state.duck_polar_observation(&sensor, context).is_err());
        ticks(&mut state, 40);
        let duck = state.duck_scene().unwrap();
        let position = duck.render_position(duck.position().unwrap());
        let before = state.duck_polar_observation(&sensor, context).unwrap();
        assert!((before.self_goal[0] + position.x / sensor.config().radial_edges[23]).abs() < 1e-5);
        assert_eq!(before.self_goal[0].signum(), direction);
        assert_eq!(&before.self_goal[19..21], &[1., 1.]);
        assert!(
            before
                .objects
                .iter()
                .any(|row| row[ObjectKind::ClockEntrance as usize] == 1.)
        );
        assert!(
            before
                .objects
                .iter()
                .all(|row| row[ObjectKind::ClockExit as usize] == 0.)
        );
        ticks(&mut state, 60);
        let later = state.duck_polar_observation(&sensor, context).unwrap();
        assert!(
            later
                .objects
                .iter()
                .any(|row| row[ObjectKind::ClockExit as usize] == 1.)
        );
    }
}

fn input(state: &ClockState, move_milli: i16, jump: bool) -> Action {
    let (session_id, player) = state.player_duck_session().unwrap();
    ClockAction::player_duck_input(ClockDuckInput {
        session_id,
        player,
        move_milli,
        jump,
        run: false,
        dive: false,
    })
}

#[test]
fn player_actions_are_versioned_bounded_and_reject_stale_or_other_owner_input() {
    let mut state = ready(800.0 / 480.0, 42);
    toggle(&mut state, 2);
    let action = input(&state, -750, true);
    let decoded = ClockAction::decode(&action).unwrap();
    assert!(matches!(
        decoded,
        ClockAction::PlayerDuckInput(ClockDuckInput {
            player: 2,
            move_milli: -750,
            jump: true,
            ..
        })
    ));
    let Action::Scenario { payload, .. } = action else {
        unreachable!()
    };
    for len in 0..payload.len() {
        assert!(
            ClockAction::decode(&Action::scenario(
                CLOCK_ACTION_PLAYER_DUCK_INPUT,
                payload[..len].to_vec()
            ))
            .is_none()
        );
    }
    for (index, value) in [(0, 0), (2, 0), (2, 3), (13, 2), (14, 2), (15, 2)] {
        let mut bad = payload.clone();
        bad[index] = value;
        assert!(
            ClockAction::decode(&Action::scenario(CLOCK_ACTION_PLAYER_DUCK_INPUT, bad)).is_none()
        );
    }
    let mut invalid_axis = payload;
    invalid_axis[11..13].copy_from_slice(&1001_i16.to_le_bytes());
    assert!(
        ClockAction::decode(&Action::scenario(
            CLOCK_ACTION_PLAYER_DUCK_INPUT,
            invalid_axis
        ))
        .is_none()
    );
    for player in [0, 3] {
        assert!(ClockAction::decode(&ClockAction::toggle_player_duck(player)).is_none());
    }
    let original = state.player_duck_session().unwrap();
    toggle(&mut state, 1);
    assert_eq!(state.player_duck_session(), Some(original));
    let stale = ClockAction::player_duck_input(ClockDuckInput {
        session_id: original.0 + 1,
        player: 2,
        move_milli: 1000,
        jump: true,
        run: true,
        dive: true,
    });
    let foreign = ClockAction::player_duck_input(ClockDuckInput {
        session_id: original.0,
        player: 1,
        move_milli: 1000,
        jump: true,
        run: true,
        dive: true,
    });
    tick(&mut state, &[stale, foreign]);
    assert_eq!(state.player_duck_state().unwrap().move_milli, 0);
    assert!(!state.player_duck_state().unwrap().run_held);
    assert!(!state.player_duck_state().unwrap().dive_held);
    toggle(&mut state, 2);
    ticks(&mut state, 30);
    toggle(&mut state, 2);
    assert_ne!(state.player_duck_session().unwrap().0, original.0);
}

#[test]
fn all_player_movement_flags_round_trip_and_old_payloads_are_rejected() {
    for player in [1, 2] {
        for flags in 0..8 {
            let input = ClockDuckInput {
                session_id: 42,
                player,
                move_milli: -333,
                jump: flags & 1 != 0,
                run: flags & 2 != 0,
                dive: flags & 4 != 0,
            };
            let action = ClockAction::player_duck_input(input);
            assert!(
                matches!(ClockAction::decode(&action), Some(ClockAction::PlayerDuckInput(decoded)) if decoded == input)
            );
            let Action::Scenario { kind, mut payload } = action else {
                unreachable!()
            };
            payload[..2].copy_from_slice(&9_u16.to_le_bytes());
            assert!(ClockAction::decode(&Action::scenario(kind, payload.clone())).is_none());
            payload.truncate(14);
            assert!(ClockAction::decode(&Action::scenario(kind, payload)).is_none());
        }
    }
}

#[test]
fn player_visit_outlives_automatic_visual_events_and_keeps_live_time() {
    let mut state = ready(800.0 / 480.0, 42);
    let settings = state.settings();
    toggle(&mut state, 1);
    let session = state.player_duck_session();
    let mut seen = Vec::new();
    for _ in 0..3 * DUCK_TICKS {
        tick(&mut state, &[]);
        if let Some(kind) = state.event_kind() {
            assert!(!EVENT_CATALOG[kind as usize].uses_floor());
            seen.push(kind);
        }
    }
    assert_eq!(
        state.player_duck_session(),
        session,
        "no timed-event eviction"
    );
    assert!(seen.contains(&ClockEventKind::ColorCycle));
    assert!(seen.contains(&ClockEventKind::Marquee));
    assert!(!state.automatic_events_suspended());
    assert!(state.body_count() <= 10);
    assert!(state.player_duck_state().unwrap().duck.navigation.is_none());
    // Isolate the minute transition from any due periodic deadline.
    let mut slide_only = settings;
    slide_only.events.color_cycle = false;
    slide_only.events.marquee = false;
    state.configure(slide_only);
    state.finish_event();
    ticks(&mut state, COOLDOWN_TICKS as usize);
    let reading = ClockReading::new(13, 0, 0).unwrap();
    tick(&mut state, &[ClockAction::set_reading(reading)]);
    assert_eq!(
        state.display(),
        digits::snapshot(reading, settings.time_format)
    );
    assert_eq!(state.event_kind(), Some(ClockEventKind::DigitSlide));
    state.configure(settings);
    let before = state.player_duck_state();
    let frame = ClockScenario::render_frame(&state);
    for _ in 0..120 {
        ClockScenario::step(&mut state, &[], Duration::ZERO);
    }
    assert_eq!(state.player_duck_state(), before);
    assert_eq!(ClockScenario::render_frame(&state), frame);
    toggle(&mut state, 1);
    ticks(&mut state, 30);
    assert!(state.player_duck_session().is_none());
    assert!(!state.automatic_events_suspended());
    assert_eq!(state.body_count(), 0);
    assert_eq!(state.floor_mode(), ClockFloorMode::Closed);
    ticks(&mut state, COOLDOWN_TICKS as usize);
    assert!(state.next_event_tick().is_some());
    // An animation or a visitor, the spider included, is an admission.
    let id = state.event_id();
    for _ in 0..601 {
        tick(&mut state, &[]);
        if state.event_id() > id {
            break;
        }
    }
    assert!(state.event_id() > id, "automatic schedule resumes");
    assert_eq!(state.settings(), settings);
}

#[test]
fn disabled_events_and_off_profile_do_not_disable_player_visits_or_change_preferences() {
    let mut state = ready(800.0 / 480.0, 42);
    let mut settings = state.settings();
    settings.event_profile = ClockEventProfile::Off;
    settings.events = ClockEvents {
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
    ClockScenario::step(
        &mut state,
        &[ClockAction::configure(settings)],
        Duration::ZERO,
    );
    toggle(&mut state, 1);
    ticks(&mut state, 90);
    assert!(state.player_duck_state().is_some());
    let session = state.player_duck_session();
    ClockScenario::step(&mut state, &[ClockAction::next_event()], Duration::ZERO);
    assert_eq!(
        state.player_duck_session(),
        session,
        "nothing enabled means no replacement"
    );
    assert_eq!(state.settings(), settings);
    toggle(&mut state, 1);
    ticks(&mut state, 1000);
    assert_eq!(state.player_duck_session(), None);
    assert_eq!(state.next_event_tick(), None);
    assert_eq!(state.event_id(), 0);
    assert_eq!(state.settings(), settings);
}

#[test]
fn player_jump_needs_a_fresh_grounded_press_and_never_auto_hops_or_buffers() {
    let mut state = ready(800.0 / 480.0, 42);
    toggle(&mut state, 1);
    let held = input(&state, 0, true);
    tick(&mut state, std::slice::from_ref(&held));
    ticks(&mut state, 90);
    assert_eq!(
        state.player_duck_state().unwrap().duck.jumps,
        0,
        "opening press is not buffered"
    );
    let release = input(&state, 0, false);
    tick(&mut state, std::slice::from_ref(&release));
    tick(&mut state, std::slice::from_ref(&held));
    assert_eq!(state.player_duck_state().unwrap().duck.jumps, 1);
    ticks(&mut state, 5);
    tick(&mut state, &[release]);
    tick(&mut state, std::slice::from_ref(&held));
    for _ in 0..240 {
        tick(&mut state, std::slice::from_ref(&held));
    }
    let duck = state.player_duck_state().unwrap().duck;
    assert!(duck.grounded);
    assert_eq!(
        duck.jumps, 1,
        "airborne re-press/held landing does not jump"
    );
    let release = input(&state, 0, false);
    tick(&mut state, &[release]);
    tick(&mut state, &[held]);
    assert_eq!(state.player_duck_state().unwrap().duck.jumps, 2);
}

#[test]
fn screen_relative_movement_back_wall_and_real_exit_work_in_both_directions() {
    let mut directions = [false; 2];
    for aspect in [800.0 / 480.0, 1024.0 / 768.0, 480.0 / 800.0] {
        for seed in 0..6 {
            let mut state = ready(aspect, seed);
            toggle(&mut state, 1);
            let scene = state.duck_visit.as_mut().unwrap();
            let direction = scene.direction;
            directions[usize::from(direction > 0.0)] = true;
            // A flat authored fixture isolates entry, screen mirroring and exit
            // from obstacle planning. Movement still goes through real Rapier.
            scene.terrain.course.as_mut().unwrap().surfaces = vec![Surface::column(
                -scene.radius * 8.0,
                scene.width + scene.radius * 8.0,
                0.0,
            )];
            ticks(&mut state, 90);
            let initial_x = state
                .player_duck_state()
                .unwrap()
                .duck
                .position_milli
                .unwrap()[0];
            let back = input(&state, (-direction * 1000.0) as i16, false);
            tick(&mut state, &[back]);
            ticks(&mut state, 90);
            let at_wall = state.player_duck_state().unwrap();
            let x = at_wall.duck.position_milli.unwrap()[0];
            assert!((x - initial_x) as f32 * direction < 0.0);
            assert_eq!(
                at_wall.duck.outcome, None,
                "physical rear wall keeps player on screen"
            );
            state.preview_event(ClockEventKind::Marquee);
            let forward = input(&state, (direction * 1000.0) as i16, false);
            tick(&mut state, &[forward]);
            let mut exited = false;
            for _ in 0..state.duck_ticks(600) {
                if let Some(player) = state.player_duck_state() {
                    exited |= player.duck.outcome == Some(ClockDuckOutcome::Exited);
                } else {
                    break;
                }
                tick(&mut state, &[]);
            }
            assert!(exited, "seed={seed} aspect={aspect}");
            assert!(state.player_duck_state().is_none());
            assert_eq!(state.event_kind(), Some(ClockEventKind::Marquee));
            assert_eq!((state.body_count(), state.collider_count()), (0, 0));
        }
    }
    assert_eq!(directions, [true, true]);
}

#[test]
fn missing_a_gap_falls_and_releases_player_resources() {
    let mut state = ready(800.0 / 480.0, 3);
    toggle(&mut state, 1);
    let scene = state.duck_visit.as_mut().unwrap();
    let axis = (scene.direction * 1000.0) as i16;
    scene.terrain.course.as_mut().unwrap().surfaces = vec![
        Surface::column(-64.0, scene.width * 0.3, 0.0),
        Surface::column(scene.width * 0.7, scene.width + 64.0, 0.0),
    ];
    ticks(&mut state, 90);
    state.preview_event(ClockEventKind::Marquee);
    let forward = input(&state, axis, false);
    tick(&mut state, &[forward]);
    let mut fell = false;
    for _ in 0..300 {
        if let Some(player) = state.player_duck_state() {
            fell |= player.duck.outcome == Some(ClockDuckOutcome::Fell);
        } else {
            break;
        }
        tick(&mut state, &[]);
    }
    assert!(fell);
    assert!(state.player_duck_state().is_none());
    assert_eq!(state.event_kind(), Some(ClockEventKind::Marquee));
    assert_eq!(state.floor_mode(), ClockFloorMode::Closed);
    assert_eq!(state.body_count(), 0);
}

#[test]
fn replacing_events_and_player_visits_resize_and_repeated_cleanup_are_bounded() {
    let mut state = ready(800.0 / 480.0, 42);
    for _ in 0..3 {
        for event in ClockEventKind::ALL
            .into_iter()
            .filter(|k| *k != ClockEventKind::Tanks)
        {
            ClockScenario::step(
                &mut state,
                &[ClockAction::preview_event(event)],
                Duration::ZERO,
            );
            ticks(&mut state, 90);
            let event_id = state.event_id();
            let active_at_spawn = state.event_kind();
            if event == ClockEventKind::Spider {
                // A player's duck shares the arena beside the spider's visit.
                toggle(&mut state, 1);
                assert_eq!(state.event_notice.unwrap().0, "Player 1 duck");
                assert!(state.player_duck_state().is_some());
                assert!(state.spider_state().is_some());
                ticks(&mut state, 60);
                assert!(state.player_duck_state().is_some());
                assert!(state.spider_state().is_some());
                toggle(&mut state, 1);
                ticks(&mut state, 30);
                assert!(state.player_duck_state().is_none());
                assert!(state.spider_state().is_some());
                state.finish_spider_visit();
                assert!(state.spider_state().is_none());
                continue;
            }
            toggle(&mut state, 1);
            assert_eq!(
                state.event_id(),
                event_id,
                "player is not a scheduler event"
            );
            assert_eq!(
                state.event_kind(),
                active_at_spawn.filter(|kind| {
                    !matches!(
                        kind,
                        ClockEventKind::Duck | ClockEventKind::Cocoa | ClockEventKind::Santa
                    )
                })
            );
            assert_eq!(
                state.rain_state().is_some(),
                active_at_spawn == Some(ClockEventKind::Rain)
            );
            assert_eq!(
                state.meltdown_state().is_some(),
                active_at_spawn == Some(ClockEventKind::Meltdown)
            );
            let max_bodies = if active_at_spawn == Some(ClockEventKind::Snow) {
                crate::events::snow::BUDGET.bodies + 64
            } else {
                128
            };
            assert!(
                state.body_count() <= max_bodies,
                "existing physical events are adopted"
            );
            ticks(&mut state, 60);
            assert!(state.body_count() <= max_bodies);
            ClockScenario::step(&mut state, &[ClockAction::next_event()], Duration::ZERO);
            assert!(state.player_duck_state().is_some());
            assert_eq!(state.event_id(), event_id + 1);
            assert!(!EVENT_CATALOG[state.event_kind().unwrap() as usize].uses_floor());
            toggle(&mut state, 1);
            ticks(&mut state, 30);
            assert!(state.player_duck_state().is_none());
        }
    }
    toggle(&mut state, 1);
    ticks(&mut state, 60);
    state.set_aspect_ratio(0.6);
    assert!(state.player_duck_state().is_none());
    crate::event_tests::assert_cleanup(&state, ClockEventKind::Evergreen);
    assert_eq!(state.floor_mode(), ClockFloorMode::Closed);
}
