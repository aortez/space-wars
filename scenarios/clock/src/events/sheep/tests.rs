use super::{
    actor::{Intent, Sheep},
    *,
};
use crate::{
    ActivityOutcome, ActivityOutlook, ActivityRefusal, ActivityRequest, ActivityResult,
    ClockAction, ClockActivity, ClockConfig, ClockReading, ClockScenario, ClockState,
    arena::{ids::canonical::ARENA_FLOOR, mechanics_config},
    arena_fixture::FixtureBall,
    events::ActiveEvent,
    layout::Layout,
};
use engine_common::{ClockEventProfile, ClockFont, ClockTimeFormat, Scenario};
use std::time::Duration;

mod performances;

const KIND: ClockEventKind = ClockEventKind::CountingSheep;

fn fixture(direction: f32) -> (PhysicsWorld, Course) {
    let layout = Layout::new(800.0 / 480.0);
    let course = Course {
        fence_x: 0.0,
        edge: layout.bounds_max.x,
        ground: layout.floor_y,
        direction,
        high: true,
    };
    let mut world = PhysicsWorld::new(mechanics_config(layout));
    wall(
        &mut world,
        ARENA_FLOOR.start,
        Vec2::new(0.0, course.ground - 1.0),
        Vec2::new(course.edge, 1.0),
    );
    course.place_fence(&mut world, FENCE_HEIGHT);
    (world, course)
}

fn wall(world: &mut PhysicsWorld, number: u64, position: Vec2, half: Vec2) {
    let entity = PhysicsId::new(number);
    assert!(world.insert_body(
        BodyId::new(entity, BodyRole::PRIMARY),
        BodySpec {
            position,
            kind: BodyKind::Fixed,
            ..BodySpec::default()
        },
        &[ColliderSpec::cuboid(
            ColliderId::new(entity, ColliderRole::PRIMARY, 0),
            half.x,
            half.y
        )],
    ));
}

#[test]
fn two_walk_wait_jump_land_and_leave_at_host_rate() {
    for hz in [30, 60, 120] {
        for direction in [-1.0, 1.0] {
            let (mut world, course) = fixture(direction);
            let dt = 1.0 / hz as f32;
            let mut a = Sheep::enter(&mut world, course, 0, Style::Steady);
            let mut b = None;
            let mut max_feet = 0.0f32;
            let mut held = None;
            for tick in 0..18 * hz {
                if tick == hz {
                    b = Some(Sheep::enter(&mut world, course, 1, Style::Steady));
                }
                for s in std::iter::once(&mut a).chain(b.iter_mut()) {
                    let intent = if s.cleared {
                        Intent::Leave
                    } else if s.id.entity.value() != crate::arena::ids::canonical::SHEEP.start
                        && (2 * hz..4 * hz).contains(&tick)
                    {
                        if tick >= 3 * hz {
                            assert!((s.at.x - *held.get_or_insert(s.at.x)).abs() < 0.02);
                        }
                        Intent::Wait
                    } else if course.along(s.at.x) < -20.0 {
                        Intent::Walk
                    } else {
                        Intent::Jump
                    };
                    s.drive(&mut world, course, intent, dt);
                }
                world.step(dt);
                for s in std::iter::once(&mut a).chain(b.iter_mut()) {
                    if s.exited {
                        continue;
                    }
                    let old = *s;
                    s.observe(&world, course, dt);
                    let feet = s.at.y - HALF.y - course.ground;
                    max_feet = max_feet.max(feet);
                    // The bell trails the launch and swings ahead on impact.
                    if s.airborne && s.velocity.y > old.velocity.y {
                        assert!(s.bell() < old.bell(), "takeoff at {hz} Hz");
                    }
                    if s.landed && !old.landed {
                        assert!(s.bell() > old.bell(), "landing at {hz} Hz");
                    }
                    if s.cleared && !old.cleared {
                        assert!(feet > FENCE_HEIGHT && course.along(s.at.x) >= FENCE_HALF + HALF.x);
                        assert!(s.airborne && !s.grounded);
                    }
                    if s.exited {
                        assert!(s.landed && s.cleared && s.attempts == 1, "{hz} {s:?}");
                        world.remove_entity(s.id.entity);
                        assert!(world.motion(s.id).is_none());
                    }
                }
                if let Some(b) = b
                    && !a.exited
                {
                    assert!((a.at.x - b.at.x) * direction > 2.0 * HALF.x);
                    assert!(!a.airborne || !b.airborne);
                }
            }
            assert!(a.exited && b.unwrap().exited, "{hz} {a:?} {b:?}");
            assert!((4.2..=4.8).contains(&max_feet));
            assert!(held.is_some());
        }
    }
}

const DT: f32 = 1.0 / super::super::FIXED_HZ as f32;

#[test]
fn a_physical_miss_needs_another_takeoff_and_attempts_are_bounded() {
    // The sprinter needs more space to get back to takeoff speed.
    for (style, misses) in [
        (Style::Steady, 1),
        (Style::Steady, 2),
        (Style::Peek, 1),
        (Style::Peek, 2),
    ] {
        let (mut world, course) = fixture(1.0);
        let mut s = Sheep::enter(&mut world, course, 0, style);
        let mut failed = 0;
        let mut hit_rail = false;
        for _ in 0..18 * 60 {
            let before = s.attempts;
            s.drive(&mut world, course, Intent::Jump, DT);
            if before < s.attempts && failed < misses {
                // An opposing impulse spoils the launch. The actual solid
                // rail stops the sheep and it has to back away on foot.
                world.apply_velocity_delta(s.id, Vec2::new(0.0, -10.0), true);
                failed += 1;
            }
            world.step(DT);
            s.observe(&world, course, DT);
            hit_rail |= s.blocked && s.at.x < 0.0 && s.at.x > -5.5;
            if s.attempts <= misses {
                assert!(!s.cleared);
            }
            if s.exited {
                break;
            }
        }
        assert!(hit_rail, "{s:?}");
        assert_eq!(s.attempts, 2);
        assert_eq!(s.cleared && s.landed && s.exited, misses == 1, "{s:?}");
        assert_eq!(s.blocked, misses == 2);
    }
}

#[test]
fn support_a_clear_landing_and_positive_time_are_required() {
    let (mut world, course) = fixture(1.0);
    let mut s = Sheep::enter(&mut world, course, 0, Style::Steady);
    assert!((world.body_mass(s.id).unwrap() - 0.12).abs() < 1e-4);
    let end = PhysicsId::new(9000);
    wall(
        &mut world,
        end.value(),
        Vec2::new(9.0, course.ground + 2.0),
        Vec2::splat(1.0),
    );
    for _ in 0..7 * 60 {
        s.drive(&mut world, course, Intent::Jump, DT);
        world.step(DT);
        s.observe(&world, course, DT);
        assert_eq!(s.attempts, 0);
    }
    let held = world.motion(s.id).unwrap();
    for dt in [0.0, f32::NAN, -1.0, f32::INFINITY] {
        s.drive(&mut world, course, Intent::Wait, dt);
        s.observe(&world, course, dt);
        assert_eq!(held, world.motion(s.id).unwrap());
    }
    world.remove_entity(end);
    for _ in 0..9 * 60 {
        s.drive(&mut world, course, Intent::Jump, DT);
        world.step(DT);
        s.observe(&world, course, DT);
        if s.cleared {
            break;
        }
    }
    assert!(s.cleared && s.attempts == 1);
    // Rock across the very same threshold, while still off the ground.
    for vx in [-ORDINARY.pace, ORDINARY.pace] {
        world.apply_velocity_delta(s.id, Vec2::new(vx - s.velocity.x, 0.0), true);
        for _ in 0..2 {
            world.step(DT);
            s.observe(&world, course, DT);
            s.observe(&world, course, DT);
            assert!(s.cleared && s.attempts == 1);
        }
        assert_eq!(s.at.x >= HALF.x + FENCE_HALF, vx > 0.0);
    }
}

#[test]
fn an_approach_barrier_stops_the_body() {
    let (mut world, course) = fixture(1.0);
    wall(
        &mut world,
        9000,
        Vec2::new(-20.0, course.ground + 1.0),
        Vec2::splat(1.0),
    );
    let mut s = Sheep::enter(&mut world, course, 0, Style::Steady);
    for _ in 0..6 * 60 {
        s.drive(&mut world, course, Intent::Walk, DT);
        world.step(DT);
        s.observe(&world, course, DT);
    }
    assert!(s.blocked && !s.cleared && s.at.x + HALF.x < -20.9);
}

fn clock(aspect_ratio: f32, seed: u64) -> ClockState {
    let mut state = ClockScenario::init(
        ClockConfig {
            aspect_ratio,
            event_profile: ClockEventProfile::Off,
            time_format: ClockTimeFormat::TwelveHour,
            ..Default::default()
        },
        seed,
    );
    ClockScenario::step(
        &mut state,
        &[ClockAction::set_reading(
            ClockReading::new(11, 59, 55).unwrap(),
        )],
        Duration::ZERO,
    );
    state
}

fn play(state: &mut ClockState) {
    ClockScenario::step(state, &[ClockAction::preview_event(KIND)], Duration::ZERO);
    assert_eq!(state.event_kind(), Some(KIND), "{:?}", state.event_notice);
}

fn advance(state: &mut ClockState, n: u64) {
    for _ in 0..n {
        ClockScenario::step(state, &[], Duration::from_nanos(16_666_667));
    }
}

#[test]
fn six_real_jumps_one_shared_step_time_changes_and_a_clean_finish() {
    for aspect in [800.0 / 480.0, 1024.0 / 768.0, 480.0 / 800.0, 16.0 / 9.0] {
        for seed in 0..2 {
            let mut state = clock(aspect, seed);
            for (i, font) in ClockFont::ALL.into_iter().enumerate() {
                let mut settings = state.settings();
                settings.fonts.selected = font;
                state.configure(settings);
                play(&mut state);
                let steps = state.arena_accounting().steps;
                let mut times = Vec::new();
                let mut phase = None;
                for tick in 0..VISIT_TICKS {
                    let Some(ActiveEvent::CountingSheep(visit)) = &state.active_event else {
                        panic!("early finish {tick} {:?}", state.sheep_state())
                    };
                    assert_eq!(visit.tick, tick);
                    assert_eq!(
                        visit.course.direction > 0.0,
                        (i as u64 + seed).is_multiple_of(2)
                    );
                    assert_eq!(state.arena_accounting().steps, steps + tick);
                    assert!(visit.present().count() <= 4);
                    assert!(visit.present().filter(|s| s.airborne).count() <= 1);
                    if tick != 0 {
                        let world = state.arena.held(OWNER).unwrap();
                        let top = world.motion(FENCE).unwrap().position.y + FENCE_HEIGHT * 0.5;
                        assert!((top - visit.course.ground - visit.fence_height).abs() < 1e-4);
                        assert_eq!(world.body_count(), 2 + visit.present().count());
                    }
                    if visit.crossed() > times.len() {
                        assert_eq!(visit.crossed(), times.len() + 1);
                        let s = visit.flock[times.len()];
                        assert!(s.airborne && s.cleared && s.attempts == 1);
                        assert!(s.at.y - HALF.y > visit.course.ground + FENCE_HEIGHT);
                        assert!(visit.course.along(s.at.x) > HALF.x + FENCE_HALF);
                        times.push(tick);
                    }
                    if tick == 350 || phase != state.event_phase() {
                        phase = state.event_phase();
                        let before = state.sheep_state();
                        let h = if tick == 350 { 12 } else { 11 };
                        let reading = ClockReading::new(h, 0, 0).unwrap();
                        ClockScenario::step(
                            &mut state,
                            &[ClockAction::set_reading(reading)],
                            Duration::ZERO,
                        );
                        assert_eq!(state.reading(), Some(reading));
                        let expected =
                            crate::digits::snapshot(reading, ClockTimeFormat::TwelveHour);
                        assert_eq!(state.display().digits, expected.digits);
                        assert_eq!(state.display().meridiem, expected.meridiem);
                        assert_eq!(state.sheep_state(), before);
                        assert_eq!(state.arena_accounting().steps, steps + tick);
                        assert_eq!(state.active_font(), font);
                    }
                    advance(&mut state, 1);
                }
                assert_eq!(times.len(), FLOCK);
                assert!(times[5] < DEPART);
                let result = state.sheep_state().unwrap();
                assert_eq!(result.ending, Some(Ending::Completed), "{result:?}");
                assert_eq!((result.admitted, result.crossed, result.exited), (6, 6, 6));
                assert!(result.flock.iter().all(|s| s.landed && s.attempts == 1));
                assert_eq!(state.settings(), settings);
                let a = state.arena_accounting();
                assert_eq!(a.steps, steps + VISIT_TICKS);
                assert_eq!(
                    (a.claims, a.bodies, a.colliders, a.granted - a.released),
                    (0, 0, 0, 0)
                );
                assert_eq!(
                    state.event_ready_at_tick(KIND),
                    state.simulation_tick() + 120 * HZ
                );
                assert_eq!(state.event_kind(), None);
            }
        }
    }
}

#[test]
fn busy_or_obstructed_admission_changes_nothing_and_skip_or_resize_releases_once() {
    let mut state = clock(5.0 / 3.0, 42);
    let blocked = state.rolling_arena_ball(10., 0.);
    let index = state.admit_arena_fixture(&[blocked]).unwrap();
    let resident = state.arena_fixture(index);
    assert_eq!(
        state.activity_outlook(ClockActivity::Event(KIND)),
        ActivityOutlook::Refused(ActivityRefusal::SheepCourse)
    );
    state.preview_event(KIND);
    assert_eq!(resident, state.arena_fixture(index));
    assert!(state.sheep_state().is_none());
    assert!(state.remove_arena_fixture(index));
    state.preview_event(ClockEventKind::ColorCycle);
    state.preview_event(KIND);
    assert_eq!(state.event_kind(), Some(ClockEventKind::ColorCycle));
    state.finish_event();
    for resize in [false, true] {
        play(&mut state);
        advance(&mut state, 460);
        let id = state.event_id();
        let saved = state.sheep_state();
        for kind in ClockEventKind::ALL {
            state.preview_event(kind);
        }
        state.toggle_player_duck(1);
        assert!(state.player_duck_session().is_none());
        assert_eq!(state.event_id(), id);
        assert_eq!(state.sheep_state(), saved);
        assert_eq!(
            state.admit_arena_fixture(&[blocked]),
            Err(crate::arena::Unavailable::Placement)
        );
        if resize {
            state.set_aspect_ratio(0.6);
        } else {
            ClockScenario::step(&mut state, &[ClockAction::next_event()], Duration::ZERO);
        }
        assert_eq!(state.sheep_state().unwrap().ending, Some(Ending::Cancelled));
        assert_eq!(
            state.event_ready_at_tick(KIND),
            state.simulation_tick() + 120 * HZ
        );
        assert_eq!(state.event_kind(), None);
        let a = state.arena_accounting();
        assert_eq!(
            (a.bodies, a.colliders, a.claims, a.granted - a.released),
            (0, 0, 0, 0)
        );
    }
}

#[test]
fn the_flock_waits_for_holiday_visits_and_leaves_wrapped_presents_alone() {
    for holiday in [ClockEventKind::Santa, ClockEventKind::NewYear] {
        let mut state = clock(5.0 / 3.0, 8);
        state.preview_event(holiday);
        assert_eq!(state.event_kind(), Some(holiday));
        let id = state.event_id();
        state.preview_event(KIND);
        assert_eq!(state.event_kind(), Some(holiday));
        assert_eq!(state.event_id(), id);
        assert!(state.sheep_state().is_none());
    }

    let mut state = clock(5.0 / 3.0, 8);
    ClockScenario::step(
        &mut state,
        &[ClockAction::presents(
            engine_common::ClockPresentsAction::Seed,
        )],
        Duration::ZERO,
    );
    advance(&mut state, HZ);
    let gifts = state.presents_state().unwrap();
    assert!(gifts.wrapped > 0);
    let owners = state.arena_owners();
    assert_eq!(
        state.activity_outlook(ClockActivity::Event(KIND)),
        ActivityOutlook::Refused(ActivityRefusal::SheepCourse)
    );
    state.preview_event(KIND);
    assert_eq!(state.event_kind(), None);
    assert_eq!(state.presents_state(), Some(gifts));
    assert_eq!(state.arena_owners(), owners);
    assert!(state.sheep_state().is_none());
}

#[test]
fn a_falling_resident_interrupts_the_flock_and_keeps_its_motion_and_identity() {
    let mut state = clock(0.6, 8);
    let ground = Layout::new(0.6).floor_y;
    let visitor = FixtureBall {
        position: Vec2::new(30.0, ground + 46.0),
        velocity: Vec2::new(-1.0, 0.0),
    };
    let index = state.admit_arena_fixture(&[visitor]).unwrap();
    let mut control = clock(0.6, 8);
    let other = control.admit_arena_fixture(&[visitor]).unwrap();
    play(&mut state);
    advance(&mut state, 5 * HZ);
    advance(&mut control, 5 * HZ);
    let result = state.sheep_state().unwrap();
    assert_eq!(result.ending, Some(Ending::Blocked), "{result:?}");
    assert_eq!(result.crossed, 0);
    assert_eq!(result.admitted, 1);
    assert_eq!(state.arena_fixture(index), control.arena_fixture(other));
    assert_eq!(state.arena_accounting().claims, 1);
    assert_eq!(state.arena_accounting().steps, 5 * HZ);
    assert!(state.remove_arena_fixture(index));
    assert_eq!(state.body_count(), 0);
}

#[test]
fn a_drain_or_a_puddle_rules_out_the_course_without_changing_the_floor() {
    use crate::floor::FloorManager;
    use engine_water::{Boundary, PoolSpec, WaterWorld};

    let layout = Layout::new(800.0 / 480.0);
    let mut floor = FloorManager::default();
    let closed: Vec<_> = floor.geometry(layout).support().collect();
    let scene = Scene {
        layout,
        support: &closed,
        plants: &[],
        worlds: &[],
        water: None,
    };
    assert!(Course::find(&scene, 0).is_some());
    floor.acquire(ClockEventKind::Falling);
    let open: Vec<_> = floor.geometry(layout).support().collect();
    assert!(
        Course::find(
            &Scene {
                support: &open,
                ..scene
            },
            0
        )
        .is_none()
    );
    assert_eq!(floor.geometry(layout).support().collect::<Vec<_>>(), open);

    let mut water = WaterWorld::new(
        crate::floor::responsive::water_config(layout),
        vec![PoolSpec {
            left: -8.0,
            column_width: 2.0,
            bed: vec![f64::from(layout.floor_y); 8],
            boundaries: [Boundary::Closed; 2],
        }],
    )
    .unwrap();
    water.add_to_pool(0, 0.0, 1.0).unwrap();
    assert!(
        Course::find(
            &Scene {
                water: Some(&water),
                ..scene
            },
            0
        )
        .is_none()
    );
}

#[test]
fn the_fence_shifts_around_a_retained_overhang_in_both_directions() {
    use crate::arena::ids::canonical::FIXTURE_OWNER_BALLS;

    let layout = Layout::new(0.6);
    for seed in 0..2 {
        let mut state = clock(0.6, seed);
        let owner = Owner::Fixture(0);
        let number = FIXTURE_OWNER_BALLS[0][0].start;
        let id = BodyId::new(PhysicsId::new(number), BodyRole::PRIMARY);
        state.arena.admit(&[owner]).unwrap();
        let world = state.arena.claim_resident(owner, layout);
        wall(
            world,
            number,
            Vec2::new(0.0, layout.floor_y + 8.0),
            Vec2::new(0.5, 0.5),
        );
        let before = world.motion(id).unwrap();
        play(&mut state);
        let visit = state.sheep_state().unwrap();
        assert_eq!(
            visit.fence_x_mm,
            if visit.moving_right { -15000 } else { 15000 }
        );
        advance(&mut state, VISIT_TICKS);
        let result = state.sheep_state().unwrap();
        assert_eq!(result.ending, Some(Ending::Completed), "{result:?}");
        assert_eq!(result.crossed, 6);
        assert_eq!(state.arena_accounting().claims, 1);
        assert_eq!(state.arena.held(owner).unwrap().motion(id), Some(before));
        state.arena.release(owner);
        assert_eq!(state.body_count(), 0);
    }
}

#[test]
fn a_late_obstacle_stops_admission_but_an_airborne_sheep_can_still_earn_its_point() {
    // Seed 8 has the quicker lineup. Bring down the same ball just
    // before or just after the second sheep takes off.
    for (speed, earned) in [(74.0, (1, 3)), (76.0, (2, 4))] {
        let mut state = clock(0.6, 8);
        let visitor = FixtureBall {
            position: Vec2::new(60.0, Layout::new(0.6).floor_y + 13.0),
            velocity: Vec2::new(0.0, speed),
        };
        let index = state.admit_arena_fixture(&[visitor]).unwrap();
        let mut control = clock(0.6, 8);
        let other = control.admit_arena_fixture(&[visitor]).unwrap();
        play(&mut state);
        advance(&mut state, 8 * HZ);
        let before = state.sheep_state().unwrap();
        assert_eq!((before.crossed, before.admitted), (1, 3));
        advance(&mut state, 4 * HZ);
        advance(&mut control, 12 * HZ);
        let after = state.sheep_state().unwrap();
        assert_eq!(after.ending, Some(Ending::Blocked), "{after:?}");
        assert_eq!((after.crossed, after.admitted), earned);
        assert_eq!(after.fence_height_mm, 0);
        assert_eq!(state.arena_fixture(index), control.arena_fixture(other));
        assert_eq!(state.arena_accounting().claims, 1);
        assert!(state.remove_arena_fixture(index));
        assert_eq!(state.body_count(), 0);
    }
}

#[test]
fn protected_menu_requests_are_acknowledged_once_even_with_unknown_time() {
    let mut state = clock(5.0 / 3.0, 3);
    let mut settings = state.settings();
    settings.events.counting_sheep = false;
    state.configure(settings);
    ClockScenario::step(
        &mut state,
        &[ClockAction::set_time_unknown()],
        Duration::ZERO,
    );
    let request = |serial, expected| {
        ClockAction::activity(ActivityRequest {
            serial,
            activity: ClockActivity::Event(KIND),
            expected,
        })
    };
    ClockScenario::step(&mut state, &[request(1, None)], Duration::ZERO);
    assert_eq!(state.activity_result(1), Some(ActivityResult::Stale));
    assert_eq!(state.event_kind(), None);
    let yes = Some(ActivityOutcome::Start);
    ClockScenario::step(&mut state, &[request(2, yes)], Duration::ZERO);
    let accepted = Some(ActivityResult::Accepted(ActivityOutcome::Start));
    assert_eq!(state.activity_result(2), accepted);
    advance(&mut state, 8 * HZ);
    let saved = state.sheep_state();
    assert_eq!(saved.as_ref().unwrap().crossed, 1);
    assert!(state.display().is_unknown());
    ClockScenario::step(&mut state, &[request(2, yes)], Duration::ZERO);
    assert_eq!(state.activity_result(2), accepted);
    ClockScenario::step(&mut state, &[request(3, yes)], Duration::ZERO);
    assert_eq!(
        state.activity_result(3),
        Some(ActivityResult::Busy(ActivityRefusal::Sheep))
    );
    assert_eq!(state.activity_result(2), Some(ActivityResult::Stale));
    assert_eq!(saved, state.sheep_state());
    assert_eq!(state.settings(), settings);
    advance(&mut state, VISIT_TICKS - 8 * HZ);
    assert_eq!(state.sheep_state().unwrap().ending, Some(Ending::Completed));
    assert_eq!(state.next_event_tick(), None);
}

#[test]
fn calm_and_demo_use_the_periodic_schedule_then_return_to_it() {
    for profile in [ClockEventProfile::Calm, ClockEventProfile::Demo] {
        let mut state = ClockScenario::init(
            ClockConfig {
                event_profile: profile,
                events: engine_common::ClockEvents {
                    night_sky: false,
                    ..engine_common::ClockEvents::default()
                },
                ..Default::default()
            },
            3,
        );
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(23, 58, 0).unwrap(),
            )],
            Duration::ZERO,
        );
        let due = state.next_event_tick().unwrap();
        advance(&mut state, due - 1);
        assert_eq!(state.event_kind(), None);
        advance(&mut state, 1);
        assert_eq!(state.event_kind(), Some(KIND), "{profile:?}");
        let id = state.event_id();
        // The scheduler admits before the step on its due tick.
        assert_eq!(state.sheep_state().unwrap().ticks, 1);
        advance(&mut state, VISIT_TICKS - 1);
        let completed = state.sheep_state().unwrap();
        assert_eq!(completed.ending, Some(Ending::Completed));
        assert_eq!(state.event_kind(), None);
        assert_eq!(
            state.event_ready_at_tick(KIND),
            state.simulation_tick() + 120 * HZ
        );
        assert_eq!(state.arena_accounting().claims, 0);
        for _ in 0..80 * HZ {
            advance(&mut state, 1);
            if state.event_id() != id {
                break;
            }
        }
        assert_ne!(state.event_id(), id);
        assert_ne!(state.event_kind(), Some(KIND));
    }
}
