use super::*;
use crate::{
    trainer::{Trainer, TrainerConfig},
    training_workers::{EpisodePool, WorkerConfig},
};
use engine_common::ClockDuckCoursePattern;

#[test]
fn tank_pitch_and_contacts_belong_to_body_motion_and_leave_orders_alone() {
    use engine_common::brain_controls::TANK_SENSES;
    let mut source = CreatureObservation::default();
    source.tank_extras[10..12].copy_from_slice(&[1., 0.]);
    source.tank_extras[12..16].copy_from_slice(&[-0.8, 0.6, 1., 0.]);
    source.tank_extras[16..19].fill(0.3);
    source.tank_extras[19..21].copy_from_slice(&[0.75, -0.4]);
    let mut observed = CreatureObservation::default();
    observed.tank_extras[10..12].copy_from_slice(&[0., 1.]);
    SensoryPathway::BodyMotion.substitute_for_senses(&mut observed, &source, TANK_SENSES);
    assert_eq!(observed.tank_extras[10..12], [0., 1.]);
    assert_eq!(observed.tank_extras[12..19], source.tank_extras[12..19]);
    assert_eq!(observed.tank_extras[19..21], [0.; 2]);
    SensoryPathway::Goal.substitute_for_senses(&mut observed, &source, TANK_SENSES);
    SensoryPathway::BodyMotion.zero_for_senses(&mut observed, TANK_SENSES);
    assert_eq!(observed.tank_extras[12..19], [0.; 7]);
    assert_eq!(observed.tank_extras[10..12], [1., 0.]);
    assert_eq!(observed.tank_extras[19..21], [0.75, -0.4]);
    SensoryPathway::Goal.zero_for_senses(&mut observed, TANK_SENSES);
    assert_eq!(observed.tank_extras[19..21], [0.; 2]);
}

fn train_tiny_run(
    dir: &std::path::Path,
    seed: u64,
    case_mix: Vec<ClockDuckCoursePattern>,
    auto_curriculum: bool,
) {
    let config = TrainerConfig {
        population: 4,
        seed,
        generations: 2,
        perturbations: 50,
        resets: 1,
        sigma: 0.1,
        adaptive_mutation: false,
        tournament: 2,
        case_mix: case_mix.into_iter().map(CoursePattern::ClockDuck).collect(),
        cases_per_generation: 1,
        workers: 2,
        auto_curriculum,
        ..TrainerConfig::default()
    };
    let mut trainer = Trainer::new(config, dir.to_path_buf()).unwrap();
    trainer.run_generation().unwrap();
    trainer.run_generation().unwrap();
}

#[test]
fn profiled_model_matches_run_model_bit_for_bit() {
    let case = duck_recipe::qualification_cases(1, 1, &[ClockDuckCoursePattern::Steps])[0][0];
    let genome = C3Genome::random(42, 0);

    let baseline = duck_recipe::run_model(case, &genome, false).unwrap();
    let profiled = run_profiled_model(case, &genome, Some(20)).unwrap();

    assert_eq!(profiled.visit.progress, baseline.progress);
    assert_eq!(profiled.visit.score, baseline.score);
    assert_eq!(profiled.visit.invalid_decisions, baseline.invalid_decisions);
    assert_eq!(profiled.visit.behavior, baseline.behavior);
    assert!(profiled.telemetry.active_ticks > 0);
    assert!(!profiled.observations.is_empty());
    let controls = profiled.telemetry.controls.expect("external controls");
    assert_eq!(controls.decisions, profiled.telemetry.active_ticks);
    assert!(controls.grounded_jump_presses <= controls.jump_presses);
}

#[test]
fn profiled_model_matches_run_model_and_behavior_across_all_patterns() {
    let genome = C3Genome::random(99, 0);
    for (idx, &pattern) in ClockDuckCoursePattern::ALL.iter().enumerate() {
        let pair = duck_recipe::qualification_cases(idx as u64 + 1, 1, &[pattern])[0];
        for case in pair {
            let baseline = duck_recipe::run_model(case, &genome, false).unwrap();
            let profiled = run_profiled_model(case, &genome, None).unwrap();

            assert_eq!(
                profiled.visit, baseline,
                "Visit mismatch for {pattern:?} entrance_right={}",
                case.entrance_right
            );
            let beh = profiled
                .visit
                .behavior
                .expect("active visit should record VisitBehavior");
            let ctrl = profiled
                .telemetry
                .controls
                .as_ref()
                .expect("external controls");
            assert_eq!(u64::from(beh.active_ticks), profiled.telemetry.active_ticks);
            assert_eq!(u64::from(beh.run_ticks), ctrl.run_decisions);
            assert_eq!(u64::from(beh.jump_ticks), ctrl.jump_decisions);
            assert_eq!(u64::from(beh.dive_ticks), ctrl.dive_decisions);
            assert_eq!(u64::from(beh.jump_presses), ctrl.jump_presses);
            assert_eq!(
                u64::from(beh.grounded_jump_presses),
                ctrl.grounded_jump_presses
            );
            assert_eq!(u64::from(beh.ledge_ticks), profiled.telemetry.ledge_ticks);
            assert_eq!(
                u64::from(beh.airborne_ticks),
                profiled.telemetry.airborne_ticks
            );
            assert_eq!(u64::from(beh.goal_far_ticks), ctrl.goal_far_decisions);
            assert_eq!(u64::from(beh.goal_push_ticks), ctrl.goal_push_decisions);
        }
    }
}

#[test]
fn sensory_sensitivity_handles_all_pathways_and_zeroes_on_identical_probes() {
    let case = duck_recipe::qualification_cases(2, 1, &[ClockDuckCoursePattern::Steps])[0][0];
    let genome = C3Genome::random(9, 0);
    let pv = run_profiled_reference(case, Reference::Scripted, Some(10)).unwrap();
    assert!(pv.observations.len() >= 4);

    // Distinct real observations produce valid finite sensitivity across all 7 pathways.
    let (raw, profile) = analyze_sensory_sensitivity(&genome, &pv.observations).unwrap();
    assert_eq!(raw.len(), pv.observations.len());
    assert_eq!(profile.pathways.len(), SensoryPathway::ALL.len());
    for entry in &profile.pathways {
        assert!(entry.mean_l1.is_finite() && entry.mean_l1 >= 0.0);
        assert!(entry.per_action.iter().all(|v| v.is_finite() && *v >= 0.0));
    }
    // Identical probe observations have zero permutation variation on every pathway.
    let repeated = vec![pv.observations[0].clone(); 4];
    let (_, zero_profile) = analyze_sensory_sensitivity(&genome, &repeated).unwrap();
    for entry in &zero_profile.pathways {
        assert_eq!(
            entry.mean_l1, 0.0,
            "pathway {:?} should have 0 permutation delta",
            entry.pathway
        );
    }
}

fn assert_valid_markdown_tables(md: &str) {
    let mut table_count = 0_usize;
    let mut active_cols: Option<usize> = None;
    let mut rows_in_table = 0_usize;
    for (line_idx, raw_line) in md.lines().enumerate() {
        let line = raw_line.trim();
        if line.starts_with('|') {
            assert!(
                line.ends_with('|'),
                "markdown table line {} missing trailing pipe: {line}",
                line_idx + 1
            );
            let cols = line.matches('|').count() - 1;
            assert!(
                cols >= 2,
                "markdown table line {} has < 2 columns: {line}",
                line_idx + 1
            );
            match active_cols {
                None => {
                    active_cols = Some(cols);
                    rows_in_table = 1;
                    table_count += 1;
                }
                Some(expected) => {
                    assert_eq!(
                        cols,
                        expected,
                        "markdown table line {} has {cols} columns, expected {expected}: {line}",
                        line_idx + 1
                    );
                    rows_in_table += 1;
                }
            }
        } else {
            if active_cols.is_some() {
                assert!(
                    rows_in_table >= 3,
                    "markdown table ending before line {} had only {rows_in_table} rows",
                    line_idx + 1
                );
            }
            active_cols = None;
            rows_in_table = 0;
        }
    }
    if active_cols.is_some() {
        assert!(rows_in_table >= 3, "trailing markdown table incomplete");
    }
    assert!(table_count > 0, "expected at least one markdown table");
}

#[test]
fn analyze_runs_single_and_multi_run_is_deterministic_across_workers() {
    let dir_a = tempfile::tempdir().unwrap();
    let dir_b = tempfile::tempdir().unwrap();
    train_tiny_run(dir_a.path(), 11, vec![ClockDuckCoursePattern::Steps], true);
    train_tiny_run(dir_b.path(), 22, vec![ClockDuckCoursePattern::Steps], true);

    let config = AnalysisConfig {
        suite: AnalysisSuite::Pattern(CoursePattern::ClockDuck(ClockDuckCoursePattern::Steps)),
        seed: 7,
        cases_per_pattern: 1,
        population_sample: 0,
        archive_points: 3,
        untrained_count: 2,
        probe_observations: 16,
        include_lesions: true,
    };

    let pool1 = EpisodePool::new(WorkerConfig::Fixed { workers: 1 }).unwrap();
    let pool4 = EpisodePool::new(WorkerConfig::Fixed { workers: 4 }).unwrap();
    let dirs = vec![dir_a.path().to_path_buf(), dir_b.path().to_path_buf()];

    let report_w1 = analyze_runs(&dirs, &config, Some(&pool1)).unwrap();
    let report_w4 = analyze_runs(&dirs, &config, Some(&pool4)).unwrap();

    let json_w1 = serde_json::to_string(&report_w1).unwrap();
    let json_w4 = serde_json::to_string(&report_w4).unwrap();
    assert_eq!(
        json_w1, json_w4,
        "analysis report must be worker-count deterministic"
    );

    assert_eq!(report_w1.runs.len(), 2);
    assert_eq!(report_w1.comparisons.len(), 1);
    assert_eq!(report_w1.total_pairs, 1);
    assert_eq!(report_w1.untrained_count, 2);
    assert_eq!(report_w1.untrained.episodes, 4);
    assert!(report_w1.probe_observations > 0 && report_w1.probe_observations <= 16);
    assert_eq!(
        report_w1.probe_neural_observations + report_w1.probe_scripted_observations,
        report_w1.probe_observations
    );
    assert!(report_w1.probe_neural_observations > 0);
    assert!(report_w1.scripted.controls.is_none());
    assert!(report_w1.random.controls.is_some());
    assert!(report_w1.untrained.controls.is_some());

    for run in &report_w1.runs {
        assert_eq!(run.completed, 2);
        assert!(run.champion.is_some());
        assert!(run.champion_sensory.is_some());
        assert!(run.population_mean_sensory.is_some());
        assert_eq!(run.layers.len(), C3Genome::random(0, 0).layer_rms().len());
        assert_eq!(
            run.lesions.len(),
            spacewars_ai::c3::C3Lesion::KNOCKOUTS.len()
        );
        assert_eq!(run.memory_units.len(), spacewars_ai::c3::RECURRENT_UNITS);
        assert!(
            run.memory_units
                .iter()
                .all(|u| u.mean_gate.is_finite() && u.effective_half_life_s > 0.0)
        );
        assert!(
            run.champion_sensory
                .as_ref()
                .unwrap()
                .get(SensoryPathway::Memory)
                .is_some()
        );
        assert!(
            run.layers
                .iter()
                .all(|l| l.champion_rms.is_some() && l.rms_ratio.is_some())
        );
        assert_eq!(run.population_spread.total_population, 4);
        assert_eq!(run.population_spread.evaluated_count, 4);
        assert!(!run.archive_arc.is_empty());
        assert!(run.diversity.is_some());
        let div = run.diversity.as_ref().unwrap();
        assert_eq!(div.pairs_compared, 6);
        assert!(run.archetypes.is_some());
    }
    let cmp = &report_w1.comparisons[0];
    assert!(cmp.champion_weight_distance.unwrap() > 0.0);
    assert!(cmp.champion_action_disagreement.unwrap() >= 0.0);
    assert!(cmp.between_population_weight_distance.unwrap() > 0.0);

    let md = format::render_markdown(&report_w1);
    assert!(md.contains("# Clock Duck Behavior & Brain Analysis"));
    assert!(md.contains("## Cross-Run Population Comparison"));
    assert!(md.contains("Sensory Pathway Sensitivity"));
    assert!(md.contains("Closed-Loop Lesion Matrix"));
    assert!(md.contains(&format!(
        "Hybrid-{} Memory Unit Dynamics",
        spacewars_ai::c3::RECURRENT_UNITS
    )));
    assert!(md.contains("Per-Layer Weight RMS"));
    assert!(md.contains("Behavioral Archetypes"));
    assert!(md.contains("Abs Move"));
    assert!(!md.contains("|Move|"));
    assert!(md.contains("scripted probes carry neutral `prev_ctrl`"));
    assert_valid_markdown_tables(&md);

    // Light archive metadata matches full snapshot archive ordering.
    let entries_a = Trainer::read_archive_entries(dir_a.path()).unwrap();
    let snap_a = Trainer::read_snapshot(dir_a.path()).unwrap();
    let snap_entries: Vec<_> = snap_a.archive.iter().map(|(c, _)| c.clone()).collect();
    assert_eq!(entries_a, snap_entries);
}

#[test]
fn gen_zero_checkpoint_omits_champion_layer_metrics_and_keeps_population_spread() {
    let dir = tempfile::tempdir().unwrap();
    let config = TrainerConfig {
        population: 4,
        seed: 33,
        generations: 2,
        case_mix: vec![CoursePattern::ClockDuck(ClockDuckCoursePattern::Steps)],
        cases_per_generation: 1,
        workers: 1,
        auto_curriculum: true,
        ..TrainerConfig::default()
    };
    let _trainer = Trainer::new(config, dir.path().to_path_buf()).unwrap();

    let analysis_cfg = AnalysisConfig {
        suite: AnalysisSuite::Pattern(CoursePattern::ClockDuck(ClockDuckCoursePattern::Steps)),
        seed: 1,
        cases_per_pattern: 1,
        population_sample: 0,
        archive_points: 2,
        untrained_count: 1,
        probe_observations: 8,
        include_lesions: false,
    };
    let report = analyze_runs(&[dir.path().to_path_buf()], &analysis_cfg, None).unwrap();
    let run = &report.runs[0];
    assert_eq!(run.completed, 0);
    assert!(run.champion.is_none());
    assert!(run.champion_genome_id.is_none());
    assert_eq!(run.layers.len(), C3Genome::random(0, 0).layer_rms().len());
    for layer in &run.layers {
        assert!(layer.untrained_rms > 0.0);
        assert!(layer.champion_rms.is_none());
        assert!(layer.rms_ratio.is_none());
        assert!(layer.drift_from_earliest_archive.is_none());
        assert!(layer.population_spread.is_some());
    }
    let md = format::render_markdown(&report);
    assert_valid_markdown_tables(&md);
}

#[test]
fn cancellable_analysis_honors_cancel_flag_and_retains_evaluated_genomes() {
    let dir = tempfile::tempdir().unwrap();
    train_tiny_run(dir.path(), 44, vec![ClockDuckCoursePattern::Steps], true);
    let analysis_cfg = AnalysisConfig {
        suite: AnalysisSuite::Pattern(CoursePattern::ClockDuck(ClockDuckCoursePattern::Steps)),
        seed: 3,
        cases_per_pattern: 1,
        population_sample: 0,
        archive_points: 2,
        untrained_count: 1,
        probe_observations: 8,
        include_lesions: false,
    };

    let cancelled = AtomicBool::new(true);
    assert_eq!(
        Trainer::read_snapshot_cancellable(dir.path(), Some(&cancelled)).unwrap_err(),
        ANALYSIS_CANCELLED
    );
    let err = analyze_runs_cancellable(
        &[dir.path().to_path_buf()],
        &analysis_cfg,
        None,
        Some(&cancelled),
    )
    .unwrap_err();
    assert_eq!(err, ANALYSIS_CANCELLED);

    let active = AtomicBool::new(false);
    let bundle = analyze_runs_cancellable(
        &[dir.path().to_path_buf()],
        &analysis_cfg,
        None,
        Some(&active),
    )
    .unwrap();
    let run = &bundle.report.runs[0];
    let champ_id = run.champion_genome_id.as_ref().expect("champion");
    assert!(bundle.genomes.contains_key(champ_id));
    for member in &run.population_members {
        assert!(bundle.genomes.contains_key(&member.genome_id));
    }
    for point in &run.archive_arc {
        assert!(bundle.genomes.contains_key(&point.genome_id));
    }
}

#[test]
fn sample_indices_preserves_endpoints_and_handles_all_option() {
    assert_eq!(sample_indices(0, 5), Vec::<usize>::new());
    assert_eq!(sample_indices(50, 0), (0..50).collect::<Vec<_>>());
    assert_eq!(sample_indices(5, 10), vec![0, 1, 2, 3, 4]);
    let s = sample_indices(50, 5);
    assert_eq!(s.first().copied(), Some(0));
    assert_eq!(s.last().copied(), Some(49));
    assert_eq!(s.len(), 5);
}

#[test]
fn jump_precision_telemetry_distinguishes_full_jumps_short_hops_and_ceiling_bonks() {
    let case = CreatureCase::ClockDuck(
        duck_recipe::qualification_cases(1, 1, &[ClockDuckCoursePattern::Steps])[0][0],
    );

    // 1. Hold Jump across the full ascent -> full jump (~2.2 bl rise), 0% partial.
    let mut tick = 0_u32;
    let (_, full_t) = run_profiled(
        CreatureEpisode::new(case, EpisodeDriver::External).unwrap(),
        case,
        None,
        |_| {
            tick += 1;
            let jump = (10..=80).contains(&tick);
            Ok((
                CreatureAction::Creature(DuckControls {
                    jump,
                    ..DuckControls::default()
                }),
                false,
            ))
        },
    )
    .unwrap();
    assert_eq!(full_t.ground_jumps, 1, "expected exactly one full jump");
    assert_eq!(
        full_t.partial_jumps, 0,
        "full hold must not count as partial"
    );
    assert_eq!(full_t.ceiling_bonks, 0, "open-sky jump must not bonk");
    assert_eq!(full_t.pure_apex_rises_bl.len(), 1);
    let full_rise = full_t.pure_apex_rises_bl[0];
    assert!(
        (2.0..=2.5).contains(&full_rise),
        "expected ~2.25 bl full rise, got {full_rise:.2}"
    );

    // 2. Release Jump after 4 ticks -> early-release short hop (<1.2 bl rise), 100% partial.
    let mut tick = 0_u32;
    let (_, short_t) = run_profiled(
        CreatureEpisode::new(case, EpisodeDriver::External).unwrap(),
        case,
        None,
        |_| {
            tick += 1;
            let jump = (10..14).contains(&tick);
            Ok((
                CreatureAction::Creature(DuckControls {
                    jump,
                    ..DuckControls::default()
                }),
                false,
            ))
        },
    )
    .unwrap();
    assert_eq!(short_t.ground_jumps, 1, "expected exactly one short hop");
    assert_eq!(
        short_t.partial_jumps, 1,
        "4-tick release must count as partial"
    );
    assert_eq!(short_t.ceiling_bonks, 0);
    assert_eq!(short_t.pure_apex_rises_bl.len(), 1);
    let short_rise = short_t.pure_apex_rises_bl[0];
    assert!(
        short_rise > 0.5 && short_rise < full_rise * 0.65,
        "short hop rise ({short_rise:.2} bl) must be well below full rise ({full_rise:.2} bl)"
    );

    // 3. Overhead ceiling bonk (synthetic velocity slam while airborne and holding Jump)
    //    records ceiling_bonks without polluting partial_jumps or pure_apex_rises_bl.
    let mut acc = RolloutAccumulator::new(true, false);
    let base = CreatureTickSample {
        position: engine_core::Vec2::new(10.0, 2.0),
        velocity: engine_core::Vec2::ZERO,
        goal: engine_core::Vec2::new(50.0, 2.0),
        radius: 1.364,
        grounded: true,
        ledge_attached: false,
        wall_jumps: 0,
        wall_slide_ticks: 0,
        wall_sliding: false,
        blast_knocks: 0,
    };
    let hold_jump = Some(DuckControls {
        jump: true,
        ..DuckControls::default()
    });
    acc.record(base, hold_jump);
    acc.record(
        CreatureTickSample {
            position: engine_core::Vec2::new(10.0, 2.25),
            velocity: engine_core::Vec2::new(0.0, 14.5),
            grounded: false,
            ..base
        },
        hold_jump,
    );
    acc.record(
        CreatureTickSample {
            position: engine_core::Vec2::new(10.0, 4.0),
            velocity: engine_core::Vec2::new(0.0, 10.0),
            grounded: false,
            ..base
        },
        hold_jump,
    );
    // Slam into underside of a low ceiling while still holding Jump.
    acc.record(
        CreatureTickSample {
            position: engine_core::Vec2::new(10.0, 4.1),
            velocity: engine_core::Vec2::new(0.0, -0.2),
            grounded: false,
            ..base
        },
        hold_jump,
    );
    acc.record(
        CreatureTickSample {
            position: engine_core::Vec2::new(10.0, 2.0),
            velocity: engine_core::Vec2::ZERO,
            grounded: true,
            ..base
        },
        Some(DuckControls::default()),
    );
    let bonk_t = acc.finish();
    assert_eq!(bonk_t.ground_jumps, 1);
    assert_eq!(bonk_t.partial_jumps, 0);
    assert_eq!(bonk_t.ceiling_bonks, 1);
    assert!(
        bonk_t.pure_apex_rises_bl.is_empty(),
        "ceiling bonks must be excluded from pure apex rises"
    );
}

#[test]
fn wall_kicks_do_not_corrupt_ground_jumps_or_pure_apex_and_terminal_wall_totals_survive() {
    let base = CreatureTickSample {
        position: engine_core::Vec2::new(10.0, 2.0),
        velocity: engine_core::Vec2::ZERO,
        goal: engine_core::Vec2::new(50.0, 2.0),
        radius: 1.364,
        grounded: true,
        ledge_attached: false,
        wall_jumps: 0,
        wall_slide_ticks: 0,
        wall_sliding: false,
        blast_knocks: 0,
    };
    let hold_jump = Some(DuckControls {
        jump: true,
        ..DuckControls::default()
    });

    // 1. Pure airborne wall kick (no prior ground jump) must NOT register a ground jump
    //    or add an entry to pure_apex_rises_bl.
    let mut airborne = RolloutAccumulator::new(true, false);
    airborne.record(
        CreatureTickSample {
            position: engine_core::Vec2::new(10.0, 6.0),
            velocity: engine_core::Vec2::new(0.0, -3.0),
            grounded: false,
            ..base
        },
        None,
    );
    airborne.record(
        CreatureTickSample {
            position: engine_core::Vec2::new(9.8, 6.3),
            velocity: engine_core::Vec2::new(-8.0, 14.5),
            grounded: false,
            wall_jumps: 1,
            ..base
        },
        hold_jump,
    );
    airborne.record(
        CreatureTickSample {
            position: engine_core::Vec2::new(8.0, 10.0),
            velocity: engine_core::Vec2::new(-8.0, -0.5),
            grounded: false,
            wall_jumps: 1,
            ..base
        },
        hold_jump,
    );
    airborne.record(
        CreatureTickSample {
            position: engine_core::Vec2::new(7.0, 2.0),
            velocity: engine_core::Vec2::ZERO,
            grounded: true,
            wall_jumps: 1,
            ..base
        },
        None,
    );
    let airborne_t = airborne.finish();
    assert_eq!(airborne_t.wall_jumps, 1);
    assert_eq!(
        airborne_t.ground_jumps, 0,
        "airborne wall kick must not count as a ground jump"
    );
    assert!(
        airborne_t.pure_apex_rises_bl.is_empty(),
        "airborne wall kick must not pollute ground-jump pure apex rises"
    );

    // 2. Ground jump interrupted mid-ascent by a wall kick counts 1 ground jump + 1 wall jump
    //    and excludes the chained ascent from pure_apex_rises_bl.
    let mut chained = RolloutAccumulator::new(true, false);
    chained.record(base, hold_jump);
    chained.record(
        CreatureTickSample {
            position: engine_core::Vec2::new(10.0, 2.25),
            velocity: engine_core::Vec2::new(0.0, 14.5),
            grounded: false,
            ..base
        },
        hold_jump,
    );
    chained.record(
        CreatureTickSample {
            position: engine_core::Vec2::new(10.0, 5.5),
            velocity: engine_core::Vec2::new(0.0, 6.0),
            grounded: false,
            ..base
        },
        hold_jump,
    );
    // Wall kick fires mid-ascent (before ground-jump apex) and carries duck far higher.
    chained.record(
        CreatureTickSample {
            position: engine_core::Vec2::new(9.8, 5.8),
            velocity: engine_core::Vec2::new(-8.0, 14.5),
            grounded: false,
            wall_jumps: 1,
            ..base
        },
        hold_jump,
    );
    chained.record(
        CreatureTickSample {
            position: engine_core::Vec2::new(8.0, 14.0),
            velocity: engine_core::Vec2::new(-8.0, -0.5),
            grounded: false,
            wall_jumps: 1,
            ..base
        },
        hold_jump,
    );
    chained.record(
        CreatureTickSample {
            position: engine_core::Vec2::new(7.0, 2.0),
            velocity: engine_core::Vec2::ZERO,
            grounded: true,
            wall_jumps: 1,
            ..base
        },
        None,
    );
    let chained_t = chained.finish();
    assert_eq!(chained_t.ground_jumps, 1);
    assert_eq!(chained_t.wall_jumps, 1);
    assert!(
        chained_t.pure_apex_rises_bl.is_empty(),
        "wall-interrupted ground jump must be excluded from pure apex rises: {:?}",
        chained_t.pure_apex_rises_bl
    );

    // 3. Finalizing terminal-tick counters captures a kick, slide, or blast on the last tick.
    let mut terminal = RolloutAccumulator::new(true, false);
    terminal.record(base, None);
    terminal.finalize_totals(2, 5, 3);
    let terminal_t = terminal.finish();
    assert_eq!(terminal_t.wall_jumps, 2);
    assert_eq!(terminal_t.wall_slide_ticks, 5);
    assert_eq!(terminal_t.blast_knocks, 3);

    // 4. Regression for Codex B2: shell blast launches must NEVER register as
    //    voluntary ground jumps, and blast-interrupted ascents must be excluded
    //    from pure apex rises while preserving blast_knocks in VisitTelemetry.
    let mut blast_only = RolloutAccumulator::new(true, false);
    let no_jump = Some(DuckControls::default());
    blast_only.record(base, no_jump);
    blast_only.record(
        CreatureTickSample {
            position: engine_core::Vec2::new(10.0, 2.3),
            velocity: engine_core::Vec2::new(8.0, 14.0),
            grounded: false,
            blast_knocks: 1,
            ..base
        },
        no_jump,
    );
    blast_only.record(
        CreatureTickSample {
            position: engine_core::Vec2::new(12.0, 6.0),
            velocity: engine_core::Vec2::new(8.0, -0.5),
            grounded: false,
            blast_knocks: 1,
            ..base
        },
        no_jump,
    );
    blast_only.record(
        CreatureTickSample {
            position: engine_core::Vec2::new(15.0, 2.0),
            velocity: engine_core::Vec2::ZERO,
            grounded: true,
            blast_knocks: 1,
            ..base
        },
        no_jump,
    );
    let blast_t = blast_only.finish();
    assert_eq!(
        blast_t.ground_jumps, 0,
        "blast-driven launch without jump input must not register as a ground jump"
    );
    assert!(blast_t.pure_apex_rises_bl.is_empty());
    assert_eq!(blast_t.blast_knocks, 1);

    let mut interrupted = RolloutAccumulator::new(true, false);
    interrupted.record(base, hold_jump);
    interrupted.record(
        CreatureTickSample {
            position: engine_core::Vec2::new(10.0, 2.25),
            velocity: engine_core::Vec2::new(0.0, 14.0),
            grounded: false,
            ..base
        },
        hold_jump,
    );
    interrupted.record(
        CreatureTickSample {
            position: engine_core::Vec2::new(10.5, 4.5),
            velocity: engine_core::Vec2::new(12.0, 18.0),
            grounded: false,
            blast_knocks: 1,
            ..base
        },
        hold_jump,
    );
    interrupted.record(
        CreatureTickSample {
            position: engine_core::Vec2::new(14.0, 2.0),
            velocity: engine_core::Vec2::ZERO,
            grounded: true,
            blast_knocks: 1,
            ..base
        },
        no_jump,
    );
    let interrupted_t = interrupted.finish();
    assert_eq!(interrupted_t.ground_jumps, 1);
    assert_eq!(interrupted_t.blast_knocks, 1);
    assert!(
        interrupted_t.pure_apex_rises_bl.is_empty(),
        "blast-interrupted jump must be excluded from pure apex rises: {:?}",
        interrupted_t.pure_apex_rises_bl
    );
}

#[test]
fn random_baselines_six_action_ship_analysis_and_seed_binding_validation() {
    use crate::creature_task::CreatureCase;
    use engine_common::{
        CreatureTask, NesFallingCoursePattern, SpacewarsShipCoursePattern,
        brain_controls::BrainBinding,
    };

    // 1. Random baselines must emit zero invalid decisions for Falling (4-slot profile with 2 active controls)
    // and SpacewarsShip (6-slot profile).
    let falling_case = CreatureCase::default_for_task(CreatureTask::NesFalling, 3);
    assert_eq!(
        falling_case.pattern(),
        CoursePattern::NesFalling(NesFallingCoursePattern::FallingSurvive)
    );
    let falling_visit = duck_recipe::run_reference(falling_case, Reference::Random, false).unwrap();
    assert_eq!(falling_visit.invalid_decisions, 0);
    let falling_prof = run_profiled_reference(falling_case, Reference::Random, None).unwrap();
    assert_eq!(falling_prof.visit.invalid_decisions, 0);

    let ship_case = CreatureCase::default_for_task(CreatureTask::SpacewarsShip, 5);
    assert_eq!(
        ship_case.pattern(),
        CoursePattern::SpacewarsShip(SpacewarsShipCoursePattern::ShipFlight)
    );
    let ship_visit = duck_recipe::run_reference(ship_case, Reference::Random, false).unwrap();
    assert_eq!(ship_visit.invalid_decisions, 0);
    let ship_prof = run_profiled_reference(ship_case, Reference::Random, Some(10)).unwrap();
    assert_eq!(ship_prof.visit.invalid_decisions, 0);
    assert!(!ship_prof.observations.is_empty());

    // 2. Ship sensitivity & disagreement must carry all 6 action heads (including Cannon & Laser)
    // and reflect perturbations to ship_extras (Goal weapon-target & PrevControls cannon/laser).
    let ship_a = C3Genome::random_for_binding(7, 0, BrainBinding::ship());
    let ship_b = C3Genome::random_for_binding(7, 1, BrainBinding::ship());
    let mut obs_a = ship_prof.observations[0].clone();
    let mut obs_b = ship_prof.observations[0].clone();
    obs_a.ship_extras[14] = 1.0; // weapons_free
    obs_a.ship_extras[15] = 0.7; // fire_pos.x
    obs_a.ship_extras[20] = 0.6; // goal_vel_near_x
    obs_a.ship_extras[9] = 1.0; // prev cannon
    obs_b.ship_extras[14] = 0.0;
    obs_b.ship_extras[15] = -0.6;
    obs_b.ship_extras[20] = -0.5; // goal_vel_near_x
    obs_b.ship_extras[10] = 1.0; // prev laser
    let probes = vec![obs_a, obs_b];

    // Goal pathway swap (2-probe) and zero (1-probe) must independently cover
    // settle_progress (`4`) and fine goal_vel_near_x/y (`20`, `21`) without leaking into BodyMotion.
    for (slot, a_val, b_val) in [(4usize, 0.8_f32, 0.1_f32), (20, 0.8, -0.7), (21, -0.6, 0.5)] {
        let mut base = engine_rapier::world::polar::policy::CreatureObservation::default();
        base.geometry.cells = vec![[0.0; 2]; 1472];
        base.geometry.rays = vec![[0.0; 4]; 128];
        let mut p_a = base.clone();
        let mut p_b = base;
        p_a.ship_extras[slot] = a_val;
        p_b.ship_extras[slot] = b_val;
        let (_, two_prof) = analyze_sensory_sensitivity(&ship_a, &[p_a.clone(), p_b]).unwrap();
        assert!(
            two_prof.get(SensoryPathway::Goal).unwrap().mean_l1 > 0.0,
            "2-probe Goal sensitivity must detect ship_extras[{slot}]"
        );
        assert_eq!(
            two_prof.get(SensoryPathway::BodyMotion).unwrap().mean_l1,
            0.0,
            "2-probe BodyMotion sensitivity must ignore ship_extras[{slot}]"
        );
        let (_, one_prof) = analyze_sensory_sensitivity(&ship_a, &[p_a]).unwrap();
        assert!(
            one_prof.get(SensoryPathway::Goal).unwrap().mean_l1 > 0.0,
            "1-probe zeroing Goal sensitivity must detect ship_extras[{slot}]"
        );
        assert_eq!(
            one_prof.get(SensoryPathway::BodyMotion).unwrap().mean_l1,
            0.0,
            "1-probe zeroing BodyMotion sensitivity must ignore ship_extras[{slot}]"
        );
    }

    let (raw_a, prof_a) = analyze_sensory_sensitivity(&ship_a, &probes).unwrap();
    let (raw_b, _) = analyze_sensory_sensitivity(&ship_b, &probes).unwrap();
    assert_eq!(raw_a[0].len(), 6);
    assert_eq!(raw_b[0].len(), 6);
    for entry in &prof_a.pathways {
        assert_eq!(entry.per_action.len(), 6);
    }
    let goal_sens = prof_a.get(SensoryPathway::Goal).unwrap();
    assert!(
        goal_sens.per_action[4] > 0.0 && goal_sens.per_action[5] > 0.0,
        "Goal sensitivity must include Ship cannon/laser heads: {:?}",
        goal_sens.per_action
    );
    let prev_sens = prof_a.get(SensoryPathway::PrevControls).unwrap();
    assert!(
        prev_sens.mean_l1 > 0.0,
        "PrevControls sensitivity must perturb Ship previous cannon/laser slots"
    );
    let (mean_d, heads_d) = action_disagreement(&raw_a, &raw_b);
    assert_eq!(heads_d.len(), 6);
    assert!(mean_d > 0.0);

    // 3. Trainer::seeded must reject incompatible cross-species seed genomes before touching disk.
    let dir = tempfile::tempdir().unwrap();
    let run_dir = dir.path().join("bad-seed-ship");
    let crow_seed = C3Genome::random_for_binding(1, 0, BrainBinding::crow());
    let err = Trainer::seeded(
        TrainerConfig::spacewars_ship(),
        run_dir.clone(),
        vec![crow_seed],
    )
    .err()
    .expect("incompatible Crow seed must be rejected for SpacewarsShip");
    assert!(err.contains("incompatible"), "unexpected error: {err}");
    assert!(
        !run_dir.join("checkpoint.json").exists(),
        "rejected seed must not create a checkpoint on disk"
    );
}

#[test]
fn contra_sensory_sensitivity_tracks_contra_extras_and_uses_contra_head_labels() {
    use crate::nes_training::ContraAdapter;
    use engine_common::{
        NesContraCoursePattern,
        brain_controls::{BrainBinding, ContraControls},
    };
    use engine_rapier::world::polar::policy::CreatureObservation;

    let genome = C3Genome::random_for_binding(77, 0, BrainBinding::contra());
    let mut ram = [0_u8; 2048];
    ram[0x0018] = 5;
    ram[0x002c] = 4;
    ram[0x0030] = 1; // Base 1
    ram[0x0040] = 1; // indoor
    ram[0x0090] = 1;
    ram[0x0334] = 128;
    ram[0x031a] = 168;
    let adapter = ContraAdapter::new(NesContraCoursePattern::ContraStage2);
    let mut base = CreatureObservation::default();
    adapter
        .encode_ram_into(&ram, 10, ContraControls::default(), &mut base)
        .unwrap();

    // Isolated body-feature change (`contra_extras[0]` aim_x and `contra_extras[11]` boss_active).
    let mut body_alt = base.clone();
    body_alt.contra_extras[0] = 1.0;
    body_alt.contra_extras[11] = 1.0;
    let (_, body_profile) =
        analyze_sensory_sensitivity(&genome, &[base.clone(), body_alt]).unwrap();
    let body_l1 = body_profile
        .get(SensoryPathway::BodyMotion)
        .expect("BodyMotion pathway")
        .mean_l1;
    let goal_l1_on_body = body_profile
        .get(SensoryPathway::Goal)
        .expect("Goal pathway")
        .mean_l1;
    assert!(
        body_l1 > 1e-4,
        "BodyMotion sensitivity must detect contra_extras[0/11], got {body_l1}"
    );
    assert!(
        goal_l1_on_body < 1e-6,
        "Goal sensitivity must stay zero for body-only contra_extras changes, got {goal_l1_on_body}"
    );

    // Isolated goal-feature change (`contra_extras[10]` indoor_cleared).
    let mut goal_alt = base.clone();
    goal_alt.contra_extras[10] = 1.0;
    let (_, goal_profile) = analyze_sensory_sensitivity(&genome, &[base, goal_alt]).unwrap();
    let goal_l1 = goal_profile
        .get(SensoryPathway::Goal)
        .expect("Goal pathway")
        .mean_l1;
    let body_l1_on_goal = goal_profile
        .get(SensoryPathway::BodyMotion)
        .expect("BodyMotion pathway")
        .mean_l1;
    assert!(
        goal_l1 > 1e-4,
        "Goal sensitivity must detect contra_extras[10] (indoor_cleared), got {goal_l1}"
    );
    assert!(
        body_l1_on_goal < 1e-6,
        "BodyMotion sensitivity must stay zero for goal-only indoor_cleared change, got {body_l1_on_goal}"
    );

    // Markdown sensory table header uses Contra's four control heads.
    let mut md = String::new();
    format::write_sensory_table(
        &mut md,
        CreatureTask::NesContra,
        &goal_profile,
        &goal_profile,
        None,
    );
    assert!(md.contains("Champ Move X | Champ Aim Y | Champ Jump | Champ Fire"));
}

#[test]
fn resolve_external_rom_for_snapshots_uses_saved_path_and_verifies_identity() {
    let dir = tempfile::tempdir().unwrap();
    let mut bytes = vec![0_u8; 16 + 131_072];
    bytes[0..4].copy_from_slice(b"NES\x1a");
    bytes[4] = 8;
    bytes[5] = 0;
    bytes[6] = 0x21;
    bytes[16 + 0xb321..16 + 0xb329]
        .copy_from_slice(&[0x0b, 0x06, 0xf9, 0xff, 0x05, 0x08, 0x05, 0x08]);
    let rom_path = dir.path().join("explicit_contra.nes");
    std::fs::write(&rom_path, &bytes).unwrap();
    let img = engine_nes::CartridgeImage::parse(&bytes).unwrap();
    let rom_id = crate::nes_training::contra::format_rom_identity(img.identity());

    let mut cfg = TrainerConfig::nes_contra(Some(rom_path.clone()));
    cfg.rom_identity = Some(rom_id.clone());
    let snap = RunSnapshot {
        directory: dir.path().to_path_buf(),
        run_id: "contra-snap".into(),
        completed: 1,
        curriculum_tier: Some(0),
        mutation: cfg.mutation(),
        phase: crate::trainer::Phase::Normal,
        config: cfg.clone(),
        effective_config: cfg,
        history: Vec::new(),
        champion: None,
        archive: Vec::new(),
        population: Vec::new(),
    };

    let resolved = resolve_external_rom_for_snapshots(CreatureTask::NesContra, &[snap.clone()])
        .expect("resolves saved ROM path with matching identity")
        .expect("Some(rom)");
    assert_eq!(
        crate::nes_training::contra::format_rom_identity(resolved.identity()),
        rom_id
    );

    // Tampered recorded identity must be rejected rather than silently using another cartridge.
    let mut bad_snap = snap;
    bad_snap.config.rom_identity = Some("131088:0000000000000000".into());
    assert!(
        resolve_external_rom_for_snapshots(CreatureTask::NesContra, &[bad_snap]).is_err(),
        "mismatched saved rom_identity must error"
    );
}

#[test]
fn smb2_sensory_sensitivity_tracks_smb2_extras_and_uses_smb2_head_labels() {
    use crate::nes_training::Smb2Adapter;
    use engine_common::{
        NesSmb2CoursePattern,
        brain_controls::{BrainBinding, Smb2Controls},
    };
    use engine_rapier::world::polar::policy::CreatureObservation;

    let genome = C3Genome::random_for_binding(88, 0, BrainBinding::smb2());
    let mut ram = [0_u8; 2048];
    let prg_ram = [0_u8; 8192];
    ram[0x06f3] = 1; // GameMilestoneCounter
    ram[0x0100] = 0xc0; // Stack100_Gameplay
    ram[0x04ae] = 1; // AreaInitialized
    ram[0x00ec] = 1; // horizontal
    ram[0x0428] = 96;
    ram[0x042b] = 160;
    ram[0x04c2] = 0x1f; // 2 HP
    ram[0x054c] = 0xb4_u8; // jump
    ram[0x0557] = 0x18; // speed
    let adapter = Smb2Adapter::new(NesSmb2CoursePattern::Smb2_1_1);
    let mut base = CreatureObservation::default();
    adapter
        .encode_ram_into(&ram, &prg_ram, 10, Smb2Controls::default(), &mut base)
        .unwrap();

    // Isolated body-feature change (`smb2_extras[0]` holding_item and `smb2_extras[13]` facing_x).
    let mut body_alt = base.clone();
    body_alt.smb2_extras[0] = 1.0;
    body_alt.smb2_extras[13] = 1.0;
    let (_, body_profile) =
        analyze_sensory_sensitivity(&genome, &[base.clone(), body_alt]).unwrap();
    let body_l1 = body_profile
        .get(SensoryPathway::BodyMotion)
        .expect("BodyMotion pathway")
        .mean_l1;
    let goal_l1_on_body = body_profile
        .get(SensoryPathway::Goal)
        .expect("Goal pathway")
        .mean_l1;
    assert!(
        body_l1 > 1e-4,
        "BodyMotion sensitivity must detect smb2_extras[0/13], got {body_l1}"
    );
    assert!(
        goal_l1_on_body < 1e-6,
        "Goal sensitivity must stay zero for body-only smb2_extras changes, got {goal_l1_on_body}"
    );

    // Isolated goal-feature change (`smb2_extras[10..12]` boss_beaten & hawkmouth_open).
    let mut goal_alt = base.clone();
    goal_alt.smb2_extras[10] = 1.0;
    goal_alt.smb2_extras[11] = 1.0;
    let (_, goal_profile) = analyze_sensory_sensitivity(&genome, &[base, goal_alt]).unwrap();
    let goal_l1 = goal_profile
        .get(SensoryPathway::Goal)
        .expect("Goal pathway")
        .mean_l1;
    let body_l1_on_goal = goal_profile
        .get(SensoryPathway::BodyMotion)
        .expect("BodyMotion pathway")
        .mean_l1;
    assert!(
        goal_l1 > 1e-4,
        "Goal sensitivity must detect smb2_extras[10..12], got {goal_l1}"
    );
    assert!(
        body_l1_on_goal < 1e-6,
        "BodyMotion sensitivity must stay zero for goal-only smb2_extras change, got {body_l1_on_goal}"
    );

    // Markdown sensory table header uses SMB2's four control heads.
    let mut md = String::new();
    format::write_sensory_table(
        &mut md,
        CreatureTask::NesSmb2,
        &goal_profile,
        &goal_profile,
        None,
    );
    assert!(md.contains("Champ Move X | Champ Move Y | Champ Jump | Champ Grab/B"));
}

#[test]
fn resolve_external_rom_for_smb2_snapshots_verifies_identity() {
    let dir = tempfile::tempdir().unwrap();
    let mut bytes = vec![0_u8; 16 + 131_072 + 131_072];
    bytes[0..4].copy_from_slice(b"NES\x1a");
    bytes[4] = 8; // 128 KiB PRG
    bytes[5] = 16; // 128 KiB CHR
    bytes[6] = 0x40; // Mapper 4 (MMC3)
    bytes[16 + 0x1e012..16 + 0x1e01a]
        .copy_from_slice(&[0x00, 0x03, 0x06, 0x09, 0x0c, 0x0f, 0x12, 0x14]);
    bytes[16 + 0x1f64e..16 + 0x1f65a].copy_from_slice(&[
        0x01, 0x43, 0x80, 0xc0, 0x12, 0x60, 0x91, 0xca, 0x18, 0x69, 0x98, 0xd5,
    ]);
    let rom_path = dir.path().join("explicit_smb2.nes");
    std::fs::write(&rom_path, &bytes).unwrap();
    let img = engine_nes::CartridgeImage::parse(&bytes).unwrap();
    let rom_id = crate::nes_training::smb2::format_rom_identity(img.identity());

    let mut cfg = TrainerConfig::nes_smb2(Some(rom_path));
    cfg.rom_identity = Some(rom_id.clone());
    let snap = RunSnapshot {
        directory: dir.path().to_path_buf(),
        run_id: "smb2-snap".into(),
        completed: 1,
        curriculum_tier: Some(0),
        mutation: cfg.mutation(),
        phase: crate::trainer::Phase::Normal,
        config: cfg.clone(),
        effective_config: cfg,
        history: Vec::new(),
        champion: None,
        archive: Vec::new(),
        population: Vec::new(),
    };

    let resolved = resolve_external_rom_for_snapshots(CreatureTask::NesSmb2, &[snap.clone()])
        .expect("resolves saved SMB2 ROM path with matching identity")
        .expect("Some(rom)");
    assert_eq!(
        crate::nes_training::smb2::format_rom_identity(resolved.identity()),
        rom_id
    );

    let mut bad_snap = snap;
    bad_snap.config.rom_identity = Some("262160:0000000000000000".into());
    assert!(
        resolve_external_rom_for_snapshots(CreatureTask::NesSmb2, &[bad_snap]).is_err(),
        "mismatched saved SMB2 rom_identity must error"
    );
}

#[test]
fn bubble_bobble_sensory_sensitivity_tracks_bb_extras_and_uses_three_head_labels() {
    use crate::nes_training::BubbleBobbleAdapter;
    use engine_common::{
        NesBubbleBobbleCoursePattern,
        brain_controls::{BrainBinding, BubbleBobbleControls},
    };
    use engine_rapier::world::polar::policy::CreatureObservation;

    let genome = C3Genome::random_for_binding(91, 0, BrainBinding::bubble_bobble());
    let mut ram = [0_u8; 2048];
    ram[0x0012] = 1; // players active
    ram[0x002e] = 3; // P1 lives
    ram[0x0200] = 192; // P1 OAM Y
    ram[0x0203] = 48; // P1 OAM X
    let adapter = BubbleBobbleAdapter::new(NesBubbleBobbleCoursePattern::BbRound1, 1);
    let mut base = CreatureObservation::default();
    adapter
        .encode_ram_into(&ram, 0, 10, BubbleBobbleControls::default(), &mut base)
        .unwrap();

    // Isolated body/partner-feature change (`bb_extras[0]` cooldown & `bb_extras[14]` partner_alive).
    let mut body_alt = base.clone();
    body_alt.bb_extras[0] = 1.0;
    body_alt.bb_extras[14] = 1.0;
    let (_, body_profile) =
        analyze_sensory_sensitivity(&genome, &[base.clone(), body_alt]).unwrap();
    let body_l1 = body_profile
        .get(SensoryPathway::BodyMotion)
        .expect("BodyMotion pathway")
        .mean_l1;
    let goal_l1_on_body = body_profile
        .get(SensoryPathway::Goal)
        .expect("Goal pathway")
        .mean_l1;
    assert!(
        body_l1 > 1e-4,
        "BodyMotion sensitivity must detect bb_extras[0/14], got {body_l1}"
    );
    assert!(
        goal_l1_on_body < 1e-6,
        "Goal sensitivity must stay zero for body-only bb_extras changes, got {goal_l1_on_body}"
    );

    // Isolated goal-feature change (`bb_extras[12]` boss_active).
    let mut goal_alt = base.clone();
    goal_alt.bb_extras[12] = 1.0;
    let (_, goal_profile) = analyze_sensory_sensitivity(&genome, &[base, goal_alt]).unwrap();
    let goal_l1 = goal_profile
        .get(SensoryPathway::Goal)
        .expect("Goal pathway")
        .mean_l1;
    let body_l1_on_goal = goal_profile
        .get(SensoryPathway::BodyMotion)
        .expect("BodyMotion pathway")
        .mean_l1;
    assert!(
        goal_l1 > 1e-4,
        "Goal sensitivity must detect bb_extras[12], got {goal_l1}"
    );
    assert!(
        body_l1_on_goal < 1e-6,
        "BodyMotion sensitivity must stay zero for goal-only bb_extras change, got {body_l1_on_goal}"
    );
    assert_eq!(
        goal_profile
            .get(SensoryPathway::Goal)
            .unwrap()
            .per_action
            .len(),
        3
    );

    // Markdown sensory table header uses Bubble Bobble's three control heads.
    let mut md = String::new();
    format::write_sensory_table(
        &mut md,
        CreatureTask::NesBubbleBobble,
        &goal_profile,
        &goal_profile,
        None,
    );
    assert!(md.contains("Champ Move | Champ Jump | Champ Bubble |"));
}

#[test]
fn resolve_external_rom_for_bubble_bobble_snapshots_verifies_identity() {
    let dir = tempfile::tempdir().unwrap();
    let mut bytes = vec![0_u8; 16 + 131_072 + 32_768];
    bytes[0..4].copy_from_slice(b"NES\x1a");
    bytes[4] = 8; // 128 KiB PRG
    bytes[5] = 4; // 32 KiB CHR
    bytes[6] = 0x10; // Mapper 1 (MMC1)
    bytes[16 + 0x1fffa..16 + 0x20000].copy_from_slice(&[0x07, 0xce, 0x82, 0xe8, 0x61, 0xce]);
    let rom_path = dir.path().join("explicit_bb.nes");
    std::fs::write(&rom_path, &bytes).unwrap();
    let img = engine_nes::CartridgeImage::parse(&bytes).unwrap();
    let rom_id = crate::nes_training::bubble_bobble::format_rom_identity(img.identity());

    let mut cfg = TrainerConfig::nes_bubble_bobble(Some(rom_path));
    cfg.rom_identity = Some(rom_id.clone());
    let snap = RunSnapshot {
        directory: dir.path().to_path_buf(),
        run_id: "bb-snap".into(),
        completed: 1,
        curriculum_tier: Some(0),
        mutation: cfg.mutation(),
        phase: crate::trainer::Phase::Normal,
        config: cfg.clone(),
        effective_config: cfg,
        history: Vec::new(),
        champion: None,
        archive: Vec::new(),
        population: Vec::new(),
    };

    let resolved =
        resolve_external_rom_for_snapshots(CreatureTask::NesBubbleBobble, &[snap.clone()])
            .expect("resolves saved Bubble Bobble ROM path with matching identity")
            .expect("Some(rom)");
    assert_eq!(
        crate::nes_training::bubble_bobble::format_rom_identity(resolved.identity()),
        rom_id
    );

    let mut bad_snap = snap;
    bad_snap.config.rom_identity = Some("163856:0000000000000000".into());
    assert!(
        resolve_external_rom_for_snapshots(CreatureTask::NesBubbleBobble, &[bad_snap]).is_err(),
        "mismatched saved Bubble Bobble rom_identity must error"
    );
}

#[test]
fn life_force_sensory_sensitivity_tracks_lf_extras_and_boss_marker_and_formats_labels() {
    use crate::nes_training::LifeForceAdapter;
    use engine_common::{
        NesLifeForceCoursePattern,
        brain_controls::{BrainBinding, LifeForceControls},
    };
    use engine_rapier::world::polar::policy::{CreatureObservation, ObjectKind};

    let genome = C3Genome::random_for_binding(97, 0, BrainBinding::life_force());
    let mut ram = [0_u8; 2048];
    ram[0x0018] = 5;
    ram[0x002c] = 3;
    ram[0x0070] = 3;
    ram[0x0350] = 64;
    ram[0x032f] = 120;
    let adapter = LifeForceAdapter::new(NesLifeForceCoursePattern::LfStage1, 1);
    let mut base = CreatureObservation::default();
    adapter
        .encode_ram_into(&ram, 0, 10, LifeForceControls::default(), &mut base)
        .unwrap();

    // 1. N6: Isolated BodyMotion changes (`lf_extras[5]` power_available & `lf_extras[15]` partner_alive).
    let mut body_alt = base.clone();
    body_alt.lf_extras[5] = 1.0;
    body_alt.lf_extras[15] = 1.0;
    let (_, body_profile) =
        analyze_sensory_sensitivity(&genome, &[base.clone(), body_alt]).unwrap();
    let body_l1 = body_profile
        .get(SensoryPathway::BodyMotion)
        .unwrap()
        .mean_l1;
    let goal_l1_on_body = body_profile.get(SensoryPathway::Goal).unwrap().mean_l1;
    assert!(
        body_l1 > 1e-4,
        "N6: BodyMotion sensitivity must detect lf_extras[5/15], got {body_l1}"
    );
    assert!(
        goal_l1_on_body < 1e-6,
        "N6: Goal sensitivity must stay zero for body-only lf_extras changes, got {goal_l1_on_body}"
    );

    // 2. N6: Isolated Goal changes (`lf_extras[13..15]` boss_active & boss_hp_fraction).
    let mut goal_alt = base.clone();
    goal_alt.lf_extras[13] = 1.0;
    goal_alt.lf_extras[14] = 0.75;
    let (_, goal_profile) =
        analyze_sensory_sensitivity(&genome, &[base.clone(), goal_alt]).unwrap();
    let goal_l1 = goal_profile.get(SensoryPathway::Goal).unwrap().mean_l1;
    let body_l1_on_goal = goal_profile
        .get(SensoryPathway::BodyMotion)
        .unwrap()
        .mean_l1;
    assert!(
        goal_l1 > 1e-4,
        "N6: Goal sensitivity must detect lf_extras[13..15], got {goal_l1}"
    );
    assert!(
        body_l1_on_goal < 1e-6,
        "N6: BodyMotion sensitivity must stay zero for goal-only lf_extras changes, got {body_l1_on_goal}"
    );

    // 3. N5: Isolated synthetic boss weakpoint (`ClockExit`) object row is attributed to Goal.
    let mut boss_obj_alt = base.clone();
    let exit_col = ObjectKind::ClockExit as usize;
    boss_obj_alt.objects[0][0] = 1.0;
    boss_obj_alt.objects[0][exit_col] = 1.0;
    boss_obj_alt.objects[0][exit_col + 1] = 0.35;
    let (_, obj_goal_profile) =
        analyze_sensory_sensitivity(&genome, &[base, boss_obj_alt]).unwrap();
    let goal_l1_on_marker = obj_goal_profile.get(SensoryPathway::Goal).unwrap().mean_l1;
    assert!(
        goal_l1_on_marker > 1e-4,
        "N5: Goal sensitivity must detect Life Force synthetic ClockExit boss marker, got {goal_l1_on_marker}"
    );

    // 4. Q2: Markdown sensory table header uses Life Force's four control heads.
    let mut md = String::new();
    format::write_sensory_table(
        &mut md,
        CreatureTask::NesLifeForce,
        &goal_profile,
        &goal_profile,
        None,
    );
    assert!(md.contains("Champ Move X | Champ Move Y | Champ Fire/B | Champ Power/A |"));
}
