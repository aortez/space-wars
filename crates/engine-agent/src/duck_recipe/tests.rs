use super::*;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9 * b.abs().max(1.)
}

#[test]
fn a_visit_scores_dirtsims_points_and_a_fall_keeps_survival_squared_of_them() {
    // 2.5 crossings and 6 of 8 gaps, at best 4 duck widths from the open exit.
    let progress = |tick, outcome| DuckProgress {
        tick,
        crossings: 2,
        crossing_milli: 500,
        cleared: 6,
        opportunities: 8,
        exit_distance_milli: Some(4000),
        landings: 7,
        outcome,
    };
    let seconds = VISIT_TICKS as f64 / 60.;
    let full = Score::of(progress(VISIT_TICKS, Some(ClockDuckOutcome::TimedOut)));
    assert_eq!(full.survival, 500.);
    assert!(close(full.crossing, 500. * 100. * 2.5 / seconds));
    assert!(close(full.clear_rate, 100. * 100. * 6. / seconds));
    assert!(close(
        full.competence,
        100. * 0.75 * (1. - (-8_f64 / 3.).exp())
    ));
    assert!(close(full.exit_proximity, 60.));
    assert_eq!(full.exit_completion, 0.);
    assert!(close(full.terms()[0], full.fitness()));

    // Rates count the time alive. A fall halfway keeps a quarter of each point.
    let half = VISIT_TICKS / 2;
    let alive = Score::of(progress(half, None));
    assert!(close(alive.survival, 250.));
    assert!(close(alive.crossing, 2. * full.crossing));
    let fell = Score::of(progress(half, Some(ClockDuckOutcome::Fell)));
    assert_eq!(fell.terms().map(|t| t * 4.), alive.terms());

    // An exit survives the whole visit, and completes and reaches the exit.
    let exited = Score::of(progress(half, Some(ClockDuckOutcome::Exited)));
    assert_eq!(exited.survival, 500.);
    assert_eq!(exited.crossing, alive.crossing);
    assert_eq!(
        [exited.exit_proximity, exited.exit_completion],
        [100., 150.]
    );
    assert_eq!(Score::of(DuckProgress::default()), Score::default());
}

#[test]
fn a_genome_scores_the_average_of_its_worse_door() {
    let points = |survival| Score {
        survival,
        ..Default::default()
    };
    // The left door averages 300 and the right door 250.
    let pairs = [[points(100.), points(300.)], [points(500.), points(200.)]];
    assert_eq!(merged(pairs), points(250.));
    assert_eq!(
        merged(pairs.map(|[left, right]| [right, left])),
        points(250.)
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
    assert_eq!(result.score, merged([[left.score, right.score]]));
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
        let run = |cadence: u64, pulse: u64| {
            let mut visit = DuckEpisode::new(case, DuckDriver::External).unwrap();
            let mut held = DuckControls::default();
            loop {
                let tick = visit.progress().tick;
                // The jump rhythm follows the absolute tick, so this start
                // fixes where in the rhythm the duck meets the narrow landing.
                if tick.is_multiple_of(cadence) && tick > 1250 {
                    held = DuckControls {
                        move_milli: if entrance_right { -1000 } else { 1000 },
                        jump: tick % 15 < pulse,
                        run: true,
                        dive: false,
                    };
                }
                let progress = visit.step(held);
                if progress.outcome.is_some() {
                    return progress;
                }
            }
        };
        // The exit is open by then, so one crossing leaves by it.
        let crossed =
            |p: DuckProgress| p.outcome == Some(ClockDuckOutcome::Exited) && p.crossings == 1;
        // A six-tick button hold on this narrow obstacle can reach the farther
        // platform when sampled every third tick. Rounding its edges to the
        // next sixth tick misses the landing.
        let sampled = run(3, 6);
        assert_eq!(run(1, 6), sampled);
        assert!(crossed(sampled), "{sampled:?}");
        assert_eq!(run(6, 6).outcome, Some(ClockDuckOutcome::Fell));
        let every_tick = run(1, 1);
        let every_decision = run(u64::from(DECISION_TICKS), 1);
        for result in [every_tick, every_decision] {
            assert!(
                crossed(result),
                "{entrance_right}: {every_tick:?}, {every_decision:?}"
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
