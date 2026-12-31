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
            review: None,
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
    let pairs: Vec<[CreatureCase; 2]> = qualification_cases(1, 1, &PATTERNS)
        .into_iter()
        .map(|pair| pair.map(CreatureCase::ClockDuck))
        .collect();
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
        let mut replay = CreatureEpisode::new(case, visit.episode_driver()).unwrap();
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
        let run = |cadence: u64, period: u64, pulse: u64| {
            let mut visit =
                scenario_clock::duck_training::DuckEpisode::new(case, DuckDriver::External)
                    .unwrap();
            let mut held = DuckControls::default();
            loop {
                let tick = visit.progress().tick;
                // The jump rhythm follows the absolute tick, so its start
                // fixes where in the rhythm the duck meets the narrow landing.
                if tick.is_multiple_of(cadence) {
                    held = DuckControls {
                        move_milli: if entrance_right { -1000 } else { 1000 },
                        jump: tick >= 85 && (tick - 85) % period < pulse,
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
        // A full-ascent jump hold (48 ticks of a 54-tick rhythm) clears this
        // course at 1-tick (`DECISION_TICKS`) and 3-tick (20 Hz) cadence, while
        // coarse 12-tick sampling misses the narrow landing and a 1-tick tap
        // short-hops into the gap.
        let full_decision = run(u64::from(DECISION_TICKS), 54, 48);
        let historical_20hz = run(3, 54, 48);
        for result in [full_decision, historical_20hz] {
            assert!(
                crossed(result),
                "{entrance_right}: {full_decision:?}, {historical_20hz:?}"
            );
            assert!(result.landings > 0 && result.cleared > 0);
        }
        assert_eq!(run(12, 54, 48).outcome, Some(ClockDuckOutcome::Fell));
        assert_eq!(
            run(u64::from(DECISION_TICKS), 15, 1).outcome,
            Some(ClockDuckOutcome::Fell),
            "a 1-tick tap must cut the jump short instead of clearing a full gap"
        );
    }
}

#[test]
fn malformed_outputs_release_controls_and_count_the_invalid_decisions() {
    let case = CreatureCase::ClockDuck(DuckCase::seeded(3));
    let episode = CreatureEpisode::new(case, EpisodeDriver::External).unwrap();
    let mut decisions = 0;
    let visit = run(episode, case, None, true, |_, _| {
        decisions += 1;
        Ok(CreatureAction::decode(
            &[1., 1., f32::NAN, 1.],
            &engine_common::brain_controls::BodyProfile::duck(),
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

#[test]
fn portal_2d_exits_zero_crossings_so_mixed_tier_waypoint_counts_rank_on_speed_alone() {
    let one_wp_fast = Score::of(DuckProgress {
        tick: 1100,
        crossings: 1,
        cleared: 2,
        crossing_cleared: 0,
        crossing_milli: 0,
        gap_reached: true,
        landings: 2,
        outcome: Some(ClockDuckOutcome::Exited),
        portal_course: true,
    });
    let three_wp_slower = Score::of(DuckProgress {
        tick: 1500,
        crossings: 3,
        cleared: 6,
        crossing_cleared: 0,
        crossing_milli: 0,
        gap_reached: true,
        landings: 6,
        outcome: Some(ClockDuckOutcome::Exited),
        portal_course: true,
    });
    assert_eq!(one_wp_fast.crossings, 0);
    assert_eq!(three_wp_slower.crossings, 0);
    assert!(
        one_wp_fast > three_wp_slower,
        "faster 2D exit must outrank slower exit regardless of waypoint count"
    );

    // Non-exited 2D visits still rank waypoints claimed ahead of graph hops and progress.
    let two_wps = Score::of(DuckProgress {
        tick: 2000,
        crossings: 2,
        crossing_cleared: 0,
        crossing_milli: 100,
        portal_course: true,
        ..Default::default()
    });
    let one_wp = Score::of(DuckProgress {
        tick: 4050,
        crossings: 1,
        crossing_cleared: 3,
        crossing_milli: 900,
        portal_course: true,
        ..Default::default()
    });
    assert!(two_wps > one_wp);

    // Mixed 1D/2D batches must never ratchet on how many 1D courses were drawn.
    let legacy_exit_slower = Score::of(DuckProgress {
        tick: 1500,
        crossings: 3,
        cleared: 9,
        outcome: Some(ClockDuckOutcome::Exited),
        portal_course: false,
        ..Default::default()
    });
    assert_eq!(legacy_exit_slower.crossings, 0);
    let more_2d_faster = merged([
        [one_wp_fast, one_wp_fast],
        [one_wp_fast, one_wp_fast],
        [one_wp_fast, one_wp_fast],
        [legacy_exit_slower, legacy_exit_slower],
    ]);
    let more_1d_slower = merged([
        [legacy_exit_slower, legacy_exit_slower],
        [legacy_exit_slower, legacy_exit_slower],
        [legacy_exit_slower, legacy_exit_slower],
        [three_wp_slower, three_wp_slower],
    ]);
    assert!(
        more_2d_faster > more_1d_slower,
        "faster mixed 1D/2D exits must outrank slower batches regardless of 1D/2D draw ratio"
    );
}

#[test]
fn curriculum_courses_mix_current_tier_with_earlier_review_tiers() {
    let t0 = curriculum_training_cases(7, 1, 0, 4).unwrap();
    assert_eq!(t0.len(), 4);
    assert!(
        t0.iter()
            .all(|[l, r]| l.pattern == ClockDuckCoursePattern::Steps
                && r.pattern == ClockDuckCoursePattern::Steps)
    );

    for tier in 1..=5u8 {
        let primary = ClockDuckCoursePattern::from_tier(tier).unwrap();
        let cases = curriculum_training_cases(7, 1, tier, 4).unwrap();
        assert_eq!(cases.len(), 4);
        let primary_count = cases.iter().filter(|[c, _]| c.pattern == primary).count();
        let review_count = cases
            .iter()
            .filter(|[c, _]| c.pattern.tier().is_some_and(|t| t < tier))
            .count();
        assert_eq!(primary_count, 3, "tier {tier} should draw 75% primary");
        assert_eq!(review_count, 1, "tier {tier} should draw 25% review");

        // Six-case curriculum batches stratify two review slots at Tier 2+ and
        // always retain the immediately preceding tier so earlier skills never decay.
        let six = curriculum_training_cases(7, 1, tier, 6).unwrap();
        assert_eq!(six.len(), 6);
        let six_primary = six.iter().filter(|[c, _]| c.pattern == primary).count();
        let prev = ClockDuckCoursePattern::from_tier(tier - 1).unwrap();
        assert!(
            six.iter().any(|[c, _]| c.pattern == prev),
            "tier {tier} 6-case batch must always include preceding tier {prev:?}"
        );
        if tier >= 2 {
            assert_eq!(
                six_primary, 4,
                "tier {tier} 6-case batch draws 4 primary + 2 review"
            );
            assert!(
                six.iter()
                    .any(|[c, _]| c.pattern.tier().is_some_and(|t| t < tier - 1)),
                "tier {tier} 6-case batch must also include an earlier tier < {}",
                tier - 1
            );
        } else {
            assert_eq!(
                six_primary, 5,
                "tier 1 6-case batch draws 5 primary + 1 review"
            );
        }
    }

    // Qualification suites work on 2D and Tanks patterns as well.
    for pat in [
        ClockDuckCoursePattern::Overhangs,
        ClockDuckCoursePattern::Tanks,
    ] {
        let qual = qualification_cases(9, 4, &[pat]);
        assert_eq!(qual.len(), 4);
        assert!(
            qual.iter()
                .all(|[l, r]| l.pattern == pat && r.pattern == pat),
            "qualification_cases must match requested pattern {pat:?}"
        );
    }

    // Primary-tier graduation exams draw exclusively from the target tier with
    // seeds disjoint from training, normal robust, and qualification courses.
    for tier in 0..=5u8 {
        let primary = ClockDuckCoursePattern::from_tier(tier).unwrap();
        let exam = curriculum_graduation_cases(7, 1, tier, 8).unwrap();
        assert_eq!(exam.len(), 8);
        assert!(
            exam.iter()
                .all(|[l, r]| l.pattern == primary && r.pattern == primary)
        );
        let train_seeds: std::collections::HashSet<u64> = curriculum_training_cases(7, 1, tier, 4)
            .unwrap()
            .into_iter()
            .map(|[c, _]| c.seed)
            .collect();
        let robust_seeds: std::collections::HashSet<u64> = (0..6)
            .flat_map(|s| curriculum_robust_cases(7, 1, s, tier, 4).unwrap())
            .map(|[c, _]| c.seed)
            .collect();
        for [c, _] in &exam {
            assert!(!train_seeds.contains(&c.seed));
            assert!(!robust_seeds.contains(&c.seed));
        }
    }
}

#[test]
fn curriculum_primary_fitness_outranks_review_exits_and_review_breaks_primary_exit_ties() {
    let score = |exits, crossings, progress, ticks| Score {
        exits,
        crossings,
        gaps: 0,
        gap_reached: 0,
        progress,
        ticks,
    };
    // Pacifist gets 1 review exit but stalls at progress=58 on primary combat.
    let pacifist = merged_with_review(
        [[score(0, 0, 58, 1200), score(0, 0, 58, 1200)]],
        [[score(1, 0, 0, 1800), score(1, 0, 0, 1800)]],
    );
    // Mutant tracks the target (progress=190) while leaking fire on review (0 exits).
    let aiming_mutant = merged_with_review(
        [[score(0, 0, 190, 1200), score(0, 0, 190, 1200)]],
        [[score(0, 0, 0, 1200), score(0, 0, 0, 1200)]],
    );
    // Mutant lands primary milestones despite losing review.
    let hitter = merged_with_review(
        [[score(0, 1, 250, 1200), score(0, 1, 250, 1200)]],
        [[score(0, 0, 0, 1200), score(0, 0, 0, 1200)]],
    );
    assert!(
        aiming_mutant > pacifist,
        "primary progress must beat earlier-tier review exits"
    );
    assert!(
        hitter > aiming_mutant,
        "primary milestones must beat primary progress alone"
    );

    // Once primary exits are tied (all primary cases cleared -> progress=0),
    // retaining earlier-tier review beats a faster trigger-happy policy.
    let fast_forgetter = merged_with_review(
        [[score(3, 0, 0, 6500), score(3, 0, 0, 6500)]],
        [[score(0, 0, 0, 1200), score(0, 0, 0, 1200)]],
    );
    let retained_clear = merged_with_review(
        [[score(3, 0, 0, 6000), score(3, 0, 0, 6000)]],
        [[score(1, 0, 0, 1800), score(1, 0, 0, 1800)]],
    );
    assert!(
        retained_clear > fast_forgetter,
        "review retention must break tied primary clears ahead of primary ticks"
    );

    // Review sub-exit progress must also outrank faster primary ticks so a
    // policy that mastered the primary tier keeps a clean gradient to finish
    // earlier-tier review instead of trading review progress for primary speed.
    let faster_primary_worse_review = merged_with_review(
        [[score(3, 0, 0, 5000), score(3, 0, 0, 5000)]],
        [[score(0, 2, 606, 1200), score(0, 2, 606, 1200)]],
    );
    let closer_review = merged_with_review(
        [[score(3, 0, 0, 4880), score(3, 0, 0, 4880)]],
        [[score(0, 2, 669, 1200), score(0, 2, 669, 1200)]],
    );
    assert!(
        closer_review > faster_primary_worse_review,
        "review progress must beat primary speed ticks when primary clears tie"
    );

    // Non-curriculum Fitness omits `review` in JSON and deserializes legacy JSON cleanly.
    let plain = merged([[score(1, 0, 0, 1500), score(1, 0, 0, 1500)]]);
    let json = serde_json::to_string(&plain).unwrap();
    assert!(!json.contains("review"));
    let roundtrip: Fitness = serde_json::from_str(&json).unwrap();
    assert_eq!(roundtrip, plain);
}

#[test]
fn review_fitness_ranks_exits_ahead_of_worse_side_sub_milestones_without_changing_primary() {
    let score = |exits, crossings, gaps, gap_reached, progress, ticks| Score {
        exits,
        crossings,
        gaps,
        gap_reached,
        progress,
        ticks,
    };

    // Tied 4/4 primary clears: a 1/2 review clearer that dies early on the other
    // review parity must outrank a 0/2 walker that dies later on both parities.
    let review_walker = merged_with_review(
        [[score(2, 0, 0, 0, 0, 10178), score(2, 0, 0, 0, 0, 10434)]],
        [[score(0, 4, 2, 1, 742, 1412), score(0, 4, 2, 1, 746, 1435)]],
    );
    let one_side_review_clear = merged_with_review(
        [[score(2, 0, 0, 0, 0, 10092), score(2, 0, 0, 0, 0, 10092)]],
        [[score(0, 2, 0, 1, 125, 576), score(1, 0, 0, 0, 0, 5301)]],
    );
    let better_failing_side_review_clear = merged_with_review(
        [[score(2, 0, 0, 0, 0, 10092), score(2, 0, 0, 0, 0, 10092)]],
        [[score(0, 3, 0, 0, 200, 700), score(1, 0, 0, 0, 0, 5301)]],
    );
    let balanced_two_side_review_clear = merged_with_review(
        [[score(2, 0, 0, 0, 0, 10000), score(2, 0, 0, 0, 0, 10000)]],
        [[score(1, 0, 0, 0, 0, 5000), score(1, 0, 0, 0, 0, 5000)]],
    );
    let lopsided_two_review_clears = merged_with_review(
        [[score(2, 0, 0, 0, 0, 10000), score(2, 0, 0, 0, 0, 10000)]],
        [[score(0, 4, 2, 1, 900, 1500), score(2, 0, 0, 0, 0, 9000)]],
    );

    assert!(
        one_side_review_clear > review_walker,
        "1/2 review clear must beat 0/2 review walker with more worse-side zones"
    );
    assert!(
        better_failing_side_review_clear > one_side_review_clear,
        "among 1/2 review clearers, advancing the failing review side still wins"
    );
    assert!(
        balanced_two_side_review_clear > lopsided_two_review_clears,
        "balanced 1/1 review clears must still beat lopsided 0/2 review clears"
    );
    assert!(
        lopsided_two_review_clears > better_failing_side_review_clear,
        "0/2 better-side review clears still outrank 0/1"
    );

    // Primary fitness ordering remains unchanged: worse-side primary milestones
    // still outrank a one-sided primary clear with fewer worse-side milestones.
    let primary_balanced_climber =
        merged([[score(0, 4, 0, 0, 500, 1200), score(0, 4, 0, 0, 500, 1200)]]);
    let primary_one_sided_clear =
        merged([[score(0, 2, 0, 0, 125, 600), score(1, 0, 0, 0, 0, 5000)]]);
    assert!(
        primary_balanced_climber > primary_one_sided_clear,
        "primary fitness must preserve worse-side milestone priority"
    );
}

#[test]
fn fitness_order_aligns_review_recovery_with_graduation_once_primary_threshold_is_met() {
    let score = |exits, crossings, progress, ticks| Score {
        exits,
        crossings,
        gaps: 0,
        gap_reached: 0,
        progress,
        ticks,
    };
    // T1 (5 primary + 1 review): primary_needed = 4, review_needed = 1.
    let order = FitnessOrder::curriculum(4, 1);

    // Band 0 (< 4 primary worse exits): matches plain Fitness::cmp so review
    // never blocks primary learning.
    let below_with_review = merged_with_review(
        [[score(2, 0, 100, 4000), score(3, 0, 100, 4000)]],
        [[score(1, 0, 0, 2500), score(1, 0, 0, 2500)]],
    );
    let closer_primary_no_review = merged_with_review(
        [[score(3, 0, 200, 4000), score(3, 0, 200, 4000)]],
        [[score(0, 0, 0, 1500), score(0, 0, 0, 1500)]],
    );
    assert!(order.gt(&closer_primary_no_review, &below_with_review));

    // Band 1 (>= 4 primary, < 1 review): recovering review outranks squeezing
    // 5/5 primary while shooting on patrol.
    let primary_overfit = merged_with_review(
        [[score(5, 0, 0, 12000), score(5, 0, 0, 12000)]],
        [[score(0, 0, 4, 1500), score(0, 0, 4, 1500)]],
    );
    let recovering_patrol = merged_with_review(
        [[score(4, 0, 200, 9000), score(4, 0, 200, 9000)]],
        [[score(0, 3, 550, 1500), score(0, 3, 550, 1500)]],
    );
    assert!(order.gt(&primary_overfit, &closer_primary_no_review));
    assert!(order.gt(&recovering_patrol, &primary_overfit));

    // Band 2 (>= 4 primary, >= 1 review): graduating 4/5 + 1/1 strictly beats
    // stuck 5/5 + 0/1, and within Band 2 plain Fitness::cmp still prefers 5/5 + 1/1.
    let graduating_four = merged_with_review(
        [[score(4, 0, 150, 9000), score(4, 0, 150, 9000)]],
        [[score(1, 0, 0, 2000), score(1, 0, 0, 2000)]],
    );
    let graduating_five = merged_with_review(
        [[score(5, 0, 0, 11000), score(5, 0, 0, 11000)]],
        [[score(1, 0, 0, 1900), score(1, 0, 0, 1900)]],
    );
    assert!(order.gt(&graduating_four, &recovering_patrol));
    assert!(order.gt(&graduating_four, &primary_overfit));
    assert!(order.gt(&graduating_five, &graduating_four));

    // Verify strict total order (antisymmetry + transitivity) across all bands.
    let ladder = [
        below_with_review,
        closer_primary_no_review,
        primary_overfit,
        recovering_patrol,
        graduating_four,
        graduating_five,
    ];
    for i in 0..ladder.len() {
        assert_eq!(order.cmp(&ladder[i], &ladder[i]), Ordering::Equal);
        for j in (i + 1)..ladder.len() {
            assert_eq!(order.cmp(&ladder[i], &ladder[j]), Ordering::Less);
            assert_eq!(order.cmp(&ladder[j], &ladder[i]), Ordering::Greater);
        }
    }

    // Plain ordering always matches Fitness::cmp directly.
    for a in &ladder {
        for b in &ladder {
            assert_eq!(FitnessOrder::plain().cmp(a, b), a.cmp(b));
        }
    }
}

#[test]
fn tanks_course_runs_c3_model_and_scripted_reference_cleanly() {
    let genome = C3Genome::random(77, 0);
    for seed in [2u64, 3u64] {
        let case = DuckCase {
            pattern: ClockDuckCoursePattern::Tanks,
            entrance_right: false,
            ..DuckCase::seeded(seed)
        };
        let visit = run_model(case, &genome, true).expect("C3 model runs on Tanks course");
        assert!(visit.progress.outcome.is_some());
        assert!(
            visit.behavior.is_some_and(|b| b.active_ticks > 0),
            "C3 model visit on Tanks course must record active VisitBehavior"
        );
        assert!(!visit.controls.is_empty(), "capture must record controls");
        let scripted = run_reference(case, Reference::Scripted, false)
            .expect("scripted baseline runs on Tanks course");
        assert!(scripted.progress.outcome.is_some());
    }
}

#[test]
fn even_sized_custom_mixes_sample_both_tanks_layouts_and_catalog_averages_mixed_legs() {
    use scenario_clock::duck_training::DuckEpisode;

    // Regression for Codex B1: even-sized custom mixes must sample BOTH
    // Tanks-first hills and Duck-first platforms regardless of pattern order.
    let mixes: &[&[ClockDuckCoursePattern]] = &[
        &[ClockDuckCoursePattern::Tanks, ClockDuckCoursePattern::Steps],
        &[ClockDuckCoursePattern::Steps, ClockDuckCoursePattern::Tanks],
        &ClockDuckCoursePattern::CURRICULUM,
        &[ClockDuckCoursePattern::Tanks],
    ];
    for &mix in mixes {
        let train = training_cases(7, 1, mix, 64).unwrap();
        let (mut hills, mut plats) = (0usize, 0usize);
        for [c, _] in train
            .iter()
            .filter(|[c, _]| c.pattern == ClockDuckCoursePattern::Tanks)
        {
            if DuckEpisode::tanks_uses_platforms(c.seed) {
                plats += 1;
            } else {
                hills += 1;
            }
        }
        assert!(
            hills > 0 && plats > 0,
            "training_cases mix {mix:?} excluded a Tanks layout (hills={hills}, plats={plats})"
        );

        let qual = qualification_cases(7, 64, mix);
        let (mut q_hills, mut q_plats) = (0usize, 0usize);
        for [c, _] in qual
            .iter()
            .filter(|[c, _]| c.pattern == ClockDuckCoursePattern::Tanks)
        {
            if DuckEpisode::tanks_uses_platforms(c.seed) {
                q_plats += 1;
            } else {
                q_hills += 1;
            }
        }
        assert!(
            q_hills > 0 && q_plats > 0,
            "qualification_cases mix {mix:?} excluded a Tanks layout (hills={q_hills}, plats={q_plats})"
        );
    }

    // Regression for Codex N3: catalog progress averages per-pattern leg counts
    // on manual mixed `[Dense2d, Tanks]` (4 legs + 3 legs -> 3.5 legs/visit -> 2/7 = 28.57%).
    let mixed = [
        CoursePattern::ClockDuck(ClockDuckCoursePattern::Dense2d),
        CoursePattern::ClockDuck(ClockDuckCoursePattern::Tanks),
    ];
    let pct = crate::remote::catalog::continuous_progress_percent_from_terms(
        CreatureTask::ClockDuck,
        2,
        None,
        &mixed,
        false,
        [0.0, 2.0, 0.0, 0.0, 0.0, 0.0],
        0.95,
    );
    assert!(
        (pct - (200.0 / 7.0)).abs() < 0.05,
        "mixed [Dense2d, Tanks] with 2/7 legs should report ~28.57%, got {pct:.2}%"
    );
}
