use super::*;

#[test]
fn progress_outranks_survival_and_a_fall_keeps_what_it_earned() {
    use ClockDuckOutcome::*;
    let visit = |crossings, crossing_cleared, gap_reached, crossing_milli, tick, outcome| {
        Score::of(DuckProgress {
            tick,
            crossings,
            crossing_milli,
            cleared: crossing_cleared,
            crossing_cleared,
            gap_reached,
            outcome: Some(outcome),
            ..Default::default()
        })
    };
    // Walking toward the goal and into the first gap outranks standing still.
    let fell_in_the_first_gap = visit(0, 0, true, 200, 300, Fell);
    assert!(fell_in_the_first_gap > visit(0, 0, false, 28, VISIT_TICKS, TimedOut));
    // A cleared gap outranks getting further without landing beyond one.
    let fell_after_a_gap = visit(0, 1, true, 300, 400, Fell);
    assert_eq!(
        fell_after_a_gap,
        Score {
            gaps: 1,
            gap_reached: 1,
            progress: 300,
            ticks: 400,
            ..Default::default()
        }
    );
    assert!(fell_after_a_gap > visit(0, 0, true, 900, VISIT_TICKS, TimedOut));
    assert!(visit(1, 1, false, 0, 900, Fell) > visit(0, 3, true, 990, VISIT_TICKS, TimedOut));
    // An exit counts the whole visit and the ticks it had left, so a sooner
    // exit ranks higher, regardless of how many gaps the course had. Any
    // current-crossing fields are normalized to zero on exit.
    let exited = Score::of(DuckProgress {
        tick: 1500,
        crossings: 3,
        cleared: 12,
        crossing_cleared: 2,
        gap_reached: true,
        crossing_milli: 750,
        outcome: Some(Exited),
        ..Default::default()
    });
    assert_eq!(
        (
            exited.exits,
            exited.gaps,
            exited.gap_reached,
            exited.progress,
            exited.ticks,
        ),
        (1, 0, 0, 0, 2 * VISIT_TICKS - 1500)
    );
    let sooner_fewer_gaps = Score::of(DuckProgress {
        tick: 1400,
        crossings: 3,
        cleared: 9,
        crossing_cleared: 0,
        outcome: Some(Exited),
        ..Default::default()
    });
    assert!(sooner_fewer_gaps > exited);
    assert!(exited > visit(4, 9, true, 500, VISIT_TICKS, TimedOut));

    // With equal completed crossings, gaps cleared on the crossing under way
    // decide, not the surface count of the completed crossing.
    let four_gap_layout_stopped = Score::of(DuckProgress {
        tick: 900,
        crossings: 1,
        cleared: 4,
        crossing_cleared: 0,
        outcome: Some(Fell),
        ..Default::default()
    });
    let three_gap_layout_advanced = Score::of(DuckProgress {
        tick: 900,
        crossings: 1,
        cleared: 4,
        crossing_cleared: 1,
        outcome: Some(Fell),
        ..Default::default()
    });
    assert!(three_gap_layout_advanced > four_gap_layout_stopped);
    // Across four exited courses, a faster 9-gap set outranks a slower 12-gap set.
    assert!(merged([[sooner_fewer_gaps; 2]; 4]) > merged([[exited; 2]; 4]));
}

#[test]
fn milestones_from_both_doors_come_before_either_doors_measures() {
    let gaps = |gaps| Score {
        gaps,
        ..Default::default()
    };
    // Learning one door outranks learning neither, from either door.
    let one_door = merged([[gaps(3), gaps(0)]]);
    assert!(one_door > merged([[gaps(0), gaps(0)]]));
    assert_eq!(one_door, merged([[gaps(0), gaps(3)]]));
    // Doing better from both doors outranks doing well from one.
    assert!(merged([[gaps(1), gaps(1)]]) > merged([[gaps(9), gaps(0)]]));
    // A gap cleared from one door outranks walking further from the other.
    let walked = |progress| Score {
        gap_reached: 1,
        progress,
        ticks: 300,
        ..Default::default()
    };
    let cleared = Score {
        gaps: 1,
        ..walked(400)
    };
    assert!(merged([[walked(250), cleared]]) > merged([[walked(260), walked(260)]]));
    // Walking to a gap from both doors outranks exiting by one door while
    // standing at the other's wall.
    let stood = Score {
        progress: 28,
        ticks: VISIT_TICKS,
        ..Default::default()
    };
    let exited = Score {
        exits: 1,
        crossings: 1,
        gaps: 3,
        ticks: VISIT_TICKS,
        ..Default::default()
    };
    assert!(merged([[walked(250), walked(250)]]) > merged([[stood, exited]]));
    // Each door totals its visits.
    assert_eq!(
        merged([[gaps(1), gaps(0)], [gaps(1), gaps(4)]]),
        Fitness {
            worse: gaps(1) + gaps(1),
            better: gaps(0) + gaps(4),
        }
    );
}

#[test]
fn seeded_course_sets_and_mirrored_worlds_are_reproducible_and_disjoint() {
    let cases = training_cases(1, 1, &PATTERNS, 64).unwrap();
    assert_eq!(cases, training_cases(1, 1, &PATTERNS, 64).unwrap());
    assert_ne!(cases, training_cases(1, 2, &PATTERNS, 64).unwrap());
    assert!(
        PATTERNS
            .iter()
            .all(|p| cases.iter().any(|[c, _]| c.pattern == *p))
    );
    assert!(
        cases
            .iter()
            .any(|[c, _]| c.clock_second != cases[0][0].clock_second)
    );
    let robust: Vec<_> = (0..3)
        .flat_map(|sample| robust_cases(1, 1, sample, &PATTERNS, 4).unwrap())
        .collect();
    assert_eq!(robust[4..8], robust_cases(1, 1, 1, &PATTERNS, 4).unwrap());
    let qualification = qualification_cases(1, 12, &PATTERNS);
    assert_eq!(qualification, qualification_cases(1, 12, &PATTERNS));
    for [left, right] in cases.iter().chain(&robust).chain(&qualification) {
        assert!(!left.entrance_right && right.entrance_right);
        assert_eq!(
            *left,
            DuckCase {
                entrance_right: false,
                ..*right
            }
        );
    }
    let seeds = |set: &[[DuckCase; 2]]| set.iter().map(|[c, _]| c.seed).collect::<Vec<_>>();
    let mut all = [seeds(&cases), seeds(&robust), seeds(&qualification)].concat();
    let count = all.len();
    all.sort();
    all.dedup();
    assert_eq!(all.len(), count);
    let platforms = qualification_cases(1, 12, &[ClockDuckCoursePattern::Platforms]);
    assert_eq!(platforms.len(), 12);
    assert!(
        platforms
            .iter()
            .all(|[c, _]| c.pattern == ClockDuckCoursePattern::Platforms)
    );
}

#[test]
fn random_controls_replay_and_the_scripted_baseline_repeats_from_both_doors() {
    let pairs = qualification_cases(1, 1, &PATTERNS);
    let scripted = || {
        suite(&pairs, None, |case| {
            run_reference(case, Reference::Scripted, false)
        })
        .unwrap()
    };
    let result = scripted();
    assert_eq!(result, scripted());
    assert_eq!(
        (
            result.episodes,
            result.exits,
            result.falls,
            result.both_doors_exited
        ),
        (2, 2, 0, 1)
    );
    let [left, right] = &result.pairs[0];
    assert_eq!(result.fitness, merged([[left.score, right.score]]));
    for case in pairs[0] {
        let visit = run_reference(case, Reference::Random, true).unwrap();
        visit.validate_replay().unwrap();
        let mut replay = DuckEpisode::new(case, visit.driver()).unwrap();
        while replay.progress().outcome.is_none() {
            replay.step(visit.control_at(replay.progress().tick));
        }
        assert_eq!(replay.progress(), visit.progress);
    }
}

#[test]
fn sampled_jump_inputs_reach_narrow_landings_from_both_doors() {
    for entrance_right in [false, true] {
        let case = DuckCase {
            pattern: ClockDuckCoursePattern::Platforms,
            entrance_right,
            ..DuckCase::seeded(0)
        };
        // The first crossing, with the controls sampled every `cadence` ticks.
        // The duck runs from the start, to have its speed before it jumps, and
        // presses Jump from tick 85 on.
        let run = |cadence: u64, pulse: u64| {
            let mut visit = DuckEpisode::new(case, DuckDriver::External).unwrap();
            let mut held = DuckControls::default();
            loop {
                let tick = visit.progress().tick;
                // The jump rhythm follows the absolute tick, so its start
                // fixes where in the rhythm the duck meets the narrow landing.
                if tick.is_multiple_of(cadence) {
                    held = DuckControls {
                        move_milli: if entrance_right { -1000 } else { 1000 },
                        jump: tick >= 85 && tick % 15 < pulse,
                        run: true,
                        dive: false,
                    };
                }
                let progress = visit.step(held);
                if progress.outcome.is_some() || progress.crossings == 1 {
                    return progress;
                }
            }
        };
        // At the far wall every gap of the crossing lies behind the duck.
        let crossed = |p: DuckProgress| p.outcome.is_none() && p.crossings == 1;
        // A six-tick button hold on this narrow obstacle can reach the farther
        // platform when sampled every third tick. Rounding its edges to the
        // next twelfth tick, six at the duck's full pace, misses the landing.
        let sampled = run(3, 6);
        assert_eq!(run(1, 6), sampled);
        assert!(crossed(sampled), "{sampled:?}");
        assert_eq!(run(12, 6).outcome, Some(ClockDuckOutcome::Fell));
        let every_decision = run(u64::from(DECISION_TICKS), 1);
        let historical_20hz = run(3, 1);
        for result in [every_decision, historical_20hz] {
            assert!(
                crossed(result),
                "{entrance_right}: {every_decision:?}, {historical_20hz:?}"
            );
            assert!(result.landings > 0 && result.cleared > 0);
        }
    }
}

#[test]
fn malformed_outputs_release_controls_and_count_the_invalid_decisions() {
    let case = DuckCase::seeded(3);
    let episode = DuckEpisode::new(case, DuckDriver::External).unwrap();
    let mut decisions = 0;
    let visit = run(episode, case, None, true, |_| {
        decisions += 1;
        Ok(CreatureControls::decode(
            &[1., 1., f32::NAN, 1.],
            &BodyProfile::duck(),
        ))
    })
    .unwrap();
    assert!(decisions > 0);
    assert_eq!(visit.invalid_decisions, decisions);
    assert!(
        visit
            .controls
            .iter()
            .all(|held| *held == DuckControls::default())
    );
    visit.validate_replay().unwrap();
    let mut damaged = visit;
    damaged.controls.pop();
    assert!(damaged.validate_replay().is_err());
}
