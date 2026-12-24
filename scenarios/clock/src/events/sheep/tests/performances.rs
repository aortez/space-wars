use super::*;

fn visit(state: &ClockState) -> &Visit {
    let Some(ActiveEvent::CountingSheep(visit)) = &state.active_event else {
        panic!("expected a live flock")
    };
    visit
}

#[test]
fn each_running_order_leaves_room_for_the_landing_and_the_last_exit() {
    let mut seen = Vec::new();
    for seed in 0..512 {
        let mut state = clock(5.0 / 3.0, seed);
        let course = state.sheep_course().unwrap();
        let cast = personality::cast(state.schedule.next_seed(KIND), course);
        if seen.contains(&cast) {
            continue;
        }
        seen.push(cast);
        play(&mut state);
        assert_eq!(visit(&state).cast, cast);
        let mut peak = [0.0_f32; FLOCK];
        let mut stopped = false;
        let mut backed_up = false;
        let mut fast = false;
        let mut slow = false;
        for tick in 0..VISIT_TICKS {
            let flock = visit(&state);
            assert!(flock.present().count() <= 4);
            let mut front: Option<&Sheep> = None;
            for (i, s) in flock.flock.iter().enumerate().filter(|(_, s)| !s.exited) {
                if let Some(previous) = front {
                    assert!((previous.at.x - s.at.x) * course.direction > 2.0 * HALF.x);
                    assert!(!s.airborne || previous.landed);
                }
                front = Some(s);
                let velocity = s.velocity.x * course.direction;
                peak[i] = peak[i].max(s.at.y - course.ground - HALF.y);
                fast |= s.style == Style::Eager && s.grounded && velocity > 14.0;
                slow |= s.style == Style::Sleepy && (8.0..10.0).contains(&velocity);
                if s.style == Style::Cautious && s.attempts == 0 {
                    stopped |= matches!(s.approach, Approach::Look(_)) && velocity.abs() < 0.1;
                    backed_up |= stopped && velocity < -5.0;
                }
            }
            if tick == DEPART {
                assert_eq!(flock.crossed(), FLOCK, "{cast:?}");
            }
            if tick == VISIT_TICKS - PACK {
                assert_eq!(flock.present().count(), 0, "{cast:?}");
            }
            advance(&mut state, 1);
        }
        let result = state.sheep_state().unwrap();
        assert_eq!(result.ending, Some(Ending::Completed), "{cast:?}");
        assert!(result.flock.iter().all(|s| s.landed && s.attempts == 1));
        assert!(fast);
        if cast.contains(&Style::Cautious) {
            assert!(backed_up && slow);
        }
        for (style, height) in cast.into_iter().zip(peak) {
            assert!(
                (height - style.jump(course).rise).abs() < 0.2,
                "{style:?} {height}"
            );
        }
    }
    // Six orders of the three middle sheep, two leaders and two
    // ordinary endings, plus the two special routines.
    assert_eq!(seen.len(), 6 * 2 * 2 + 2);
}

#[test]
fn peeking_and_napping_keep_the_same_body_and_hold_at_five() {
    for (seed, last) in [
        (13, Style::Peek),
        (40, Style::Peek),
        (26, Style::Doze),
        (121, Style::Doze),
    ] {
        let mut state = clock(0.6, seed);
        play(&mut state);
        assert_eq!(visit(&state).cast[5], last);
        let mut look = 0;
        let mut hidden = 0;
        let mut knocks = 0;
        let mut was_touching = false;
        let mut bell = 0.0_f32;
        let mut landing = None;
        for _ in 0..VISIT_TICKS {
            let flock = visit(&state);
            if let Some(s) = flock.flock.get(FLOCK - 1) {
                let inside = flock.course.edge + HALF.x + s.at.x * flock.course.direction;
                let looking = matches!(s.approach, Approach::Look(_));
                if looking || matches!(s.approach, Approach::Hidden(_)) {
                    assert!(s.grounded && !s.cleared && s.attempts == 0);
                    assert_eq!(flock.crossed(), 5);
                    assert!(state.arena.held(OWNER).unwrap().motion(s.id).is_some());
                    if looking {
                        look += 1;
                        if last == Style::Peek {
                            assert!((3.5..5.0).contains(&inside));
                        }
                    } else {
                        assert!((0.0..0.7).contains(&inside));
                        hidden += 1;
                    }
                }
                if s.on_rail && !was_touching {
                    assert_eq!(flock.last_knock, Some(flock.tick));
                    knocks += 1;
                }
                was_touching = s.on_rail;
                bell = bell.max(s.bell().abs());
                if let Some(hit) = s.landing {
                    assert!(hit.impact > 0.8);
                    assert_eq!(hit.x, *landing.get_or_insert(hit.x));
                }
                if looking && look == 15 {
                    let frozen = ClockScenario::render_frame(&state);
                    ClockScenario::step(&mut state, &[], Duration::ZERO);
                    assert_eq!(frozen, ClockScenario::render_frame(&state));
                }
            }
            advance(&mut state, 1);
        }
        assert!(bell > 0.25 && landing.is_some());
        match last {
            Style::Peek => assert!(look > 25 && hidden >= 15 && knocks == 0),
            Style::Doze => assert!(look > 70 && hidden == 0 && knocks == 1),
            _ => unreachable!(),
        }
        assert_eq!(state.sheep_state().unwrap().ending, Some(Ending::Completed));
    }
}

#[test]
fn a_low_ceiling_keeps_the_ordinary_course_and_long_runs_still_finish() {
    // A landscape frame just short enough to rule out the big jumps.
    for aspect in [1.93, crate::MIN_ASPECT_RATIO] {
        let mut state = clock(aspect, 40);
        play(&mut state);
        let flock = visit(&state);
        assert!(!flock.cast.contains(&Style::Peek));
        if aspect > 1.0 {
            assert!(!flock.course.high);
            assert!(
                flock
                    .cast
                    .iter()
                    .all(|s| s.jump(flock.course).rise == ORDINARY.rise)
            );
        }
        advance(&mut state, VISIT_TICKS);
        assert_eq!(state.sheep_state().unwrap().ending, Some(Ending::Completed));
        assert_eq!(state.body_count(), 0);
    }
}
