use super::*;
use crate::duck_recipe::DuckCase;
use std::{
    fs,
    sync::atomic::{AtomicU32, Ordering},
};

fn duck_pat(p: ClockDuckCoursePattern) -> CoursePattern {
    CoursePattern::ClockDuck(p)
}

fn small(population: usize, generations: u32) -> TrainerConfig {
    TrainerConfig {
        population,
        tournament: 2,
        cases_per_generation: 1,
        generations,
        workers: 1,
        ..Default::default()
    }
}

/// A genome's fitness on courses that it visits from both doors.
fn fitness_on(courses: &[[CreatureCase; 2]], genome: &C3Genome) -> Fitness {
    duck_recipe::merged(
        courses.iter().map(|pair| {
            pair.map(|case| duck_recipe::run_model(case, genome, false).unwrap().score)
        }),
    )
}

#[test]
fn a_run_from_another_build_is_deleted_and_this_builds_run_stays() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("run");
    let mut job = Trainer::new(small(2, 3), path.clone()).unwrap();
    job.run_generation().unwrap();
    // A process that holds a run keeps it.
    assert!(Trainer::delete_if_stale(&path).is_err());
    drop(job);
    assert!(!Trainer::delete_if_stale(&path).unwrap());
    assert_eq!(Trainer::resume(path.clone()).unwrap().completed(), 1);

    let manifest = path.join("checkpoint.json");
    let mut state: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    assert_eq!(
        state["runtime"].as_str(),
        Some(Trainer::compatibility_stamp(CreatureTask::ClockDuck).as_str()),
        "checkpoint runtime should use deterministic contract compatibility stamp"
    );
    // Changing the contract scoring ID alone invalidates and deletes the run.
    let mut bad_contract = state.clone();
    bad_contract["contract"]["scoring"] = "stale_scoring_v0".into();
    fs::write(&manifest, serde_json::to_vec(&bad_contract).unwrap()).unwrap();
    let why = Trainer::delete_if_stale_with_reason(&path)
        .unwrap()
        .expect("contract mismatch should delete stale run");
    assert!(
        why.contains("contract mismatch") && why.contains("scoring 'stale_scoring_v0'"),
        "expected diagnostic contract mismatch reason, got: {why}"
    );
    assert!(!path.exists());

    // Changing a non-recipe/scoring contract field reports that exact field.
    let mut job = Trainer::new(small(2, 3), path.clone()).unwrap();
    job.run_generation().unwrap();
    drop(job);
    let mut bad_ticks: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    bad_ticks["contract"]["decision_ticks"] = 999.into();
    fs::write(&manifest, serde_json::to_vec(&bad_ticks).unwrap()).unwrap();
    let why = Trainer::delete_if_stale_with_reason(&path)
        .unwrap()
        .expect("decision_ticks mismatch should delete stale run");
    assert!(
        why.contains("decision_ticks 999 !="),
        "expected decision_ticks mismatch in reason, got: {why}"
    );
    assert!(!path.exists());

    // Restore compatible checkpoint, then invalidate via oversized/multiline runtime stamp.
    let mut job = Trainer::new(small(2, 3), path.clone()).unwrap();
    job.run_generation().unwrap();
    drop(job);
    state = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    state["runtime"] = format!("another\nbuild-{}", "x".repeat(500)).into();
    fs::write(&manifest, serde_json::to_vec(&state).unwrap()).unwrap();
    let why = Trainer::delete_if_stale_with_reason(&path)
        .unwrap()
        .expect("runtime stamp mismatch should delete stale run");
    assert!(
        why.contains("runtime stamp")
            && why.contains(r"another\nbuild-")
            && !why.contains('\n')
            && why.len() < 260,
        "expected bounded single-line runtime stamp reason, got: {why}"
    );
    assert!(!path.exists());

    // So is a run whose checkpoint has an older format version even when other fields differ.
    fs::create_dir_all(&path).unwrap();
    fs::write(&manifest, b"{\"version\": 0}").unwrap();
    let why = Trainer::delete_if_stale_with_reason(&path)
        .unwrap()
        .expect("old checkpoint version should delete stale run");
    assert!(
        why.contains("checkpoint version 0 != expected"),
        "expected version mismatch reason, got: {why}"
    );
    assert!(!path.exists());
}

#[test]
fn kept_genomes_play_the_childrens_courses_and_the_fittest_stay() {
    let root = tempfile::tempdir().unwrap();
    let config = TrainerConfig {
        seed: 5,
        ..small(3, 3)
    };
    let mut job = Trainer::new(config.clone(), root.path().into()).unwrap();
    let workers = job.worker_control();
    for generation in 1..=3_u32 {
        let before = workers.snapshot().completed_episodes;
        let previous = job.population.clone();
        let record = job.run_generation().unwrap();
        let checked = record
            .robust
            .as_ref()
            .map_or(0, |check| check.samples.len());
        // After the first generation, three kept genomes and three children
        // play one course from both doors.
        let scored = if generation == 1 { 3 } else { 6 };
        assert_eq!(
            workers.snapshot().completed_episodes - before,
            2 * (scored + checked) as u64
        );
        let courses = creature_task::training_cases(
            config.task,
            config.seed,
            u64::from(generation),
            &config.case_mix,
            1,
        )
        .unwrap();
        let fitness: Vec<Fitness> = job
            .population
            .iter()
            .map(|genome| fitness_on(&courses, genome))
            .collect();
        assert_eq!(fitness, job.state.fitness, "generation {generation}");
        assert_eq!(fitness[0].worse.terms(), record.best_terms);
        assert!(fitness.iter().all(|&f| f <= fitness[0]));
        // The validated champion is always preserved in the breeding pool.
        assert!(
            job.state
                .population
                .iter()
                .any(|id| id == &record.champion.genome)
        );
        // Children replace non-pinned kept genomes only by beating them.
        let lowest_non_pinned = job
            .state
            .population
            .iter()
            .zip(&fitness)
            .filter(|(id, _)| {
                !record
                    .mutation_stats
                    .as_ref()
                    .is_some_and(|ms| ms.champion_pinned)
                    || id.as_str() != record.champion.genome
            })
            .map(|(_, &f)| f)
            .min()
            .unwrap();
        for genome in previous
            .iter()
            .filter(|genome| !job.state.population.iter().any(|id| id == genome.id()))
        {
            assert!(generation > 1);
            assert!(fitness_on(&courses, genome) <= lowest_non_pinned);
        }
    }
}

#[test]
fn a_leader_becomes_champion_only_when_its_robust_median_beats_the_champions() {
    let root = tempfile::tempdir().unwrap();
    // On every pattern, seed 3 leaves a champion unchecked, loses a check
    // and promotes more than once.
    let config = TrainerConfig {
        seed: 3,
        case_mix: duck_recipe::PATTERNS
            .into_iter()
            .map(CoursePattern::ClockDuck)
            .collect(),
        workers: std::thread::available_parallelism().map_or(1, |n| n.get().min(4)),
        ..small(4, 8)
    };
    let mut job = Trainer::new(config.clone(), root.path().into()).unwrap();
    let mut champion: Option<Champion> = None;
    let (mut unchecked, mut lost, mut promoted) = (0, 0, 0);
    for generation in 1..=config.generations {
        let record = job.run_generation().unwrap();
        // The global leader is the fittest kept genome across all islands.
        let leader = *job.state.fitness.iter().max().unwrap();
        let incumbent_leads = champion.as_ref().is_some_and(|held| {
            job.state
                .fitness
                .iter()
                .zip(&job.state.population)
                .any(|(&fit, genome)| fit == leader && *genome == held.genome)
        });
        match (&record.robust, &champion) {
            (None, Some(held)) => {
                unchecked += 1;
                assert!(
                    leader <= held.fitness || incumbent_leads,
                    "challenger beating champion must run robust check"
                );
                assert_eq!(&record.champion, held);
            }
            (Some(check), held) => {
                assert!(held.as_ref().is_none_or(|held| leader > held.fitness));
                let genome = Trainer::read_genome(root.path(), &check.genome).unwrap();
                let samples: Vec<Fitness> = (0..ROBUST_SAMPLES)
                    .map(|sample| {
                        let courses = creature_task::robust_cases(
                            config.task,
                            config.seed,
                            u64::from(generation),
                            sample,
                            &config.case_mix,
                            1,
                        )
                        .unwrap();
                        fitness_on(&courses, &genome)
                    })
                    .collect();
                assert_eq!(check.samples, samples);
                assert_eq!(
                    check.fitness,
                    selection::median(&samples, FitnessOrder::plain())
                );
                let beat = held
                    .as_ref()
                    .is_none_or(|held| check.fitness > held.fitness);
                assert_eq!(check.promoted, beat);
                if beat {
                    promoted += 1;
                    assert_eq!(record.champion.genome, check.genome);
                    assert_eq!(record.champion.fitness, check.fitness);
                    assert_eq!(record.best.genome_id, check.genome);
                    assert_eq!(record.best.generation, generation);
                } else {
                    lost += 1;
                    assert_eq!(Some(&record.champion), held.as_ref());
                }
            }
            (None, None) => panic!("the first generation checks its leader"),
        }
        champion = Some(record.champion.clone());
    }
    assert!(
        unchecked > 0 && lost > 0 && promoted > 1,
        "seed {} no longer covers each case; choose another: unchecked {unchecked}, lost \
         {lost}, promoted {promoted}",
        config.seed
    );
}

#[test]
fn adaptive_portfolio_scales_mutation_only_when_enabled() {
    let mut phase = selection::PhaseTracker::default();
    for _ in 0..10 {
        phase.update(None, FitnessOrder::plain());
    }
    assert_eq!(phase.phase(), Phase::Stuck);
    let adaptive = TrainerConfig::default();
    assert!(adaptive.adaptive_mutation);
    assert_eq!(adaptive.islands, 2);
    let fixed = TrainerConfig {
        adaptive_mutation: false,
        ..adaptive.clone()
    };
    let portfolio = selection::MutationPortfolio::default();
    let effective = portfolio.effective_mutation(adaptive.mutation(), phase.phase());
    assert!(effective.perturbations > adaptive.perturbations && effective.sigma > adaptive.sigma);
    assert_eq!(fixed.mutation(), adaptive.mutation());
}

#[test]
fn retention_preserves_recovery_recent_replays_and_a_viewers_pinned_genome() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("run");
    let config = TrainerConfig {
        workers: std::thread::available_parallelism().map_or(1, |n| n.get().min(4)),
        ..small(2, 35)
    };
    let mut job = Trainer::new(config.clone(), path.clone()).unwrap();
    let first_gen = job.run_generation().unwrap();
    let pinned = Trainer::read_replay(&path, Some(1)).unwrap().0.current;

    // Exercise the 32-generation replay window and archive/genome pruning with
    // lightweight valid replays, then run a real generation before recovery.
    let synthetic_replay = |generation: u32, genome: &Arc<C3Genome>| {
        let progress = scenario_clock::duck_training::DuckProgress {
            tick: 1,
            outcome: Some(ClockDuckOutcome::Fell),
            ..Default::default()
        };
        let visit = Visit {
            case: DuckCase::seeded(u64::from(generation)).into(),
            reference: None,
            progress,
            score: Score::of(progress),
            invalid_decisions: 0,
            decision_ticks: spacewars_ai::c3::DECISION_TICKS,
            controls: vec![DuckControls::default()],
            crow_controls: Vec::new(),
            tank_controls: Vec::new(),
            enemy_tank_controls: Vec::new(),
            spaceling_controls: Vec::new(),
            ship_controls: Vec::new(),
            enemy_ship_controls: Vec::new(),
            contra_controls: Vec::new(),
            smb2_controls: Vec::new(),
            bb_controls: Vec::new(),
            bb_p2_controls: Vec::new(),
            smb3_controls: Vec::new(),
            lf_controls: Vec::new(),
            lf_p2_controls: Vec::new(),
            behavior: None,
        };
        Replay {
            generation,
            genome_id: genome.id().to_owned(),
            live_genome: Some(Arc::clone(genome)),
            visit,
        }
    };
    let mut champion = first_gen.champion.clone();
    let mut best_replay = first_gen.best.clone();
    let mut pinned_evicted = None;
    let mut archived_only_genome = None;
    for generation in 2..=34_u32 {
        let child = Arc::new(C3Genome::random(900 + u64::from(generation), 1));
        store::save_genome(&path, &child).unwrap();
        let kept = job.population.clone();
        let fitness = job.state.fitness.clone();
        // Promote at G3 and replace at G4 so G3's genome becomes archive-only
        // once G3's replay expires after G35.
        let promoted = matches!(generation, 3 | 4 | 10 | 20 | 30);
        if generation == 3 {
            archived_only_genome = Some(child.id().to_owned());
        }
        let robust = promoted.then(|| {
            let score = Score {
                gaps: generation,
                ticks: 100,
                ..Default::default()
            };
            let f = Fitness {
                worse: score,
                better: score,
                review: None,
            };
            champion = Champion {
                genome: child.id().to_owned(),
                generation,
                fitness: f,
            };
            best_replay = synthetic_replay(generation, &child);
            RobustCheck {
                tank: None,
                genome: child.id().to_owned(),
                samples: vec![f; ROBUST_SAMPLES],
                fitness: f,
                promoted: true,
            }
        });
        let current = synthetic_replay(generation, &child);
        let record = Generation {
            report: GenerationSummary {
                run_id: job.state.run_id.clone(),
                generation,
                config: config.clone(),
                best_terms: fitness[0].worse.terms(),
                door_exits: [[0, 1], [0, 1]],
                robust,
                champion: champion.clone(),
                mutation: job.state.mutation,
                phase: job.state.phase.phase(),
                mean_terms: [0.; 6],
                spread_terms: [0.; 6],
                elapsed_seconds: 0.1,
                episodes_per_second: 10.0,
                curriculum_tier: None,
                curriculum_graduation: None,
                behavior: None,
                mutation_stats: None,
            },
            current: current.clone(),
            best: best_replay.clone(),
            last_finished: current,
        };
        job.state = job
            .state
            .commit(
                &path,
                &record,
                &kept,
                fitness,
                job.state.phase.clone(),
                None,
                None,
                None,
                job.state.portfolio.clone(),
                job.state.champion_island,
                &job.nes,
            )
            .unwrap();
        job.state.prune(&path).unwrap();
        job.latest = Some(record);
        if generation == 2 {
            pinned_evicted = Some(Trainer::read_replay(&path, Some(2)).unwrap().0.current);
        }
    }

    let pinned_evicted = pinned_evicted.unwrap();
    assert!(
        !path
            .join("genomes")
            .join(format!("{}.json", pinned_evicted.genome_id))
            .exists(),
        "expired non-archived genome should be evicted from disk"
    );
    assert_eq!(
        pinned_evicted.live_genome().unwrap().id(),
        pinned_evicted.genome_id
    );

    assert_eq!(job.history().unwrap().len(), 34);
    assert_eq!(fs::read_dir(path.join("replays")).unwrap().count(), 32);
    assert!(
        Trainer::read_replay(&path, Some(1))
            .unwrap_err()
            .contains("expired")
    );
    for n in 3..=34 {
        let (record, _) = Trainer::read_replay(&path, Some(n)).unwrap();
        assert!(record.current.live_genome().is_some());
        assert!(record.best.live_genome().is_some());
    }
    let mut required: std::collections::HashSet<_> = job.state.population.iter().cloned().collect();
    let checkpoint: serde_json::Value =
        serde_json::from_slice(&fs::read(path.join("checkpoint.json")).unwrap()).unwrap();
    required.extend(
        checkpoint["archive"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["genome"].as_str().unwrap().to_owned()),
    );
    for n in 3..=34 {
        let record = job.state.record(&path, n).unwrap();
        required.extend([
            record.current.genome_id,
            record.best.genome_id,
            record.last_finished.genome_id,
        ]);
    }
    assert_eq!(
        fs::read_dir(path.join("genomes")).unwrap().count(),
        required.len()
    );
    let expected = job.run_generation().unwrap();
    let expected_population = job.state.population.clone();
    // After G35, G3's replay has expired, so G3's genome is retained solely
    // because it lives in the promoted-champion archive.
    assert!(!path.join("replays/3.json").exists());
    let archived_only_genome = archived_only_genome.unwrap();
    assert!(
        path.join("genomes")
            .join(format!("{archived_only_genome}.json"))
            .exists(),
        "archive-only promoted champion genome must survive replay expiration"
    );
    drop(job);
    let reopened = Trainer::resume(path.clone()).unwrap();
    assert!(
        path.join("genomes")
            .join(format!("{archived_only_genome}.json"))
            .exists(),
        "archive-only promoted champion genome must survive resume pruning"
    );
    assert_eq!(reopened.state.population, expected_population);
    assert_eq!(reopened.latest().unwrap().champion, expected.champion);
    assert_eq!(reopened.history().unwrap().len(), 35);
    assert_eq!(pinned.live_genome().unwrap().id(), pinned.genome_id);

    // Uncommitted children left by a killed writer are collected on reopen.
    drop(reopened);
    let orphan = C3Genome::random(938, 123);
    store::save_genome(&path, &orphan).unwrap();
    fs::write(path.join("replays/36.json"), b"incomplete").unwrap();
    let _recovered = Trainer::resume(path.clone()).unwrap();
    assert!(
        !path
            .join("genomes")
            .join(format!("{}.json", orphan.id()))
            .exists()
    );
    assert!(!path.join("replays/36.json").exists());
}

#[test]
fn interrupted_generation_resumes_with_the_same_rankings_and_records_boundary_edits() {
    let root = tempfile::tempdir().unwrap();
    let config = TrainerConfig {
        workers: 2,
        ..small(2, 2)
    };
    let path = root.path().join("interrupted");
    let mut job = Trainer::new(config.clone(), path.clone()).unwrap();
    assert!(Trainer::resume(path.clone()).is_err());
    let changed = TrainerConfig {
        population: 3,
        sigma: 0.31,
        ..config.clone()
    };
    let applied = AtomicU32::new(0);
    let first = job
        .run_generation_with(|_| {
            applied.store(
                Trainer::submit_edit(&path, changed.clone()).unwrap(),
                Ordering::Relaxed,
            );
        })
        .unwrap();
    assert_eq!(applied.load(Ordering::Relaxed), 2);
    assert_eq!(first.config, config);
    drop(job);
    // A torn append following the committed manifest is ignored on reopen.
    use std::io::Write;
    fs::OpenOptions::new()
        .append(true)
        .open(path.join("generations.jsonl"))
        .unwrap()
        .write_all(b"partial")
        .unwrap();
    let mut resumed = Trainer::resume(path.clone()).unwrap();
    assert_eq!(resumed.pending(), Some(&changed));
    assert_eq!(resumed.latest().unwrap().best.visit, first.best.visit);
    let previous_population = resumed.state.population.clone();
    let workers = resumed.worker_control();
    let second = resumed
        .run_generation_observed(
            |generation, settings| {
                assert_eq!(generation, 2);
                let stats = workers.snapshot();
                assert_eq!(stats.batch_completed, 0);
                // The two kept genomes and three children, from both doors.
                assert_eq!(stats.queued, (2 + settings.population) * 2);
            },
            |sample| {
                assert!(!previous_population.contains(&sample.genome_id));
                let genome = Trainer::read_genome(&path, &sample.genome_id).unwrap();
                assert_eq!(genome.id(), sample.genome_id);
            },
        )
        .unwrap();
    // A robust check plays three fresh courses from both doors after training.
    let stats = workers.snapshot();
    let last_batch = if second.robust.is_some() { 6 } else { 10 };
    assert_eq!(
        (stats.batch_completed, stats.batch_size),
        (last_batch, last_batch)
    );
    assert_eq!(second.config, changed);
    let history = resumed.history().unwrap();
    assert_eq!(history[0].config, config);
    assert_eq!(history[1].config, changed);
    let mut reference = Trainer::new(config, root.path().join("continuous")).unwrap();
    reference.run_generation().unwrap();
    reference.queue_edit(changed).unwrap();
    let expected = reference.run_generation().unwrap();
    assert_eq!(
        second.summary().clone(),
        GenerationSummary {
            run_id: second.run_id.clone(),
            elapsed_seconds: second.elapsed_seconds,
            episodes_per_second: second.episodes_per_second,
            ..expected.summary().clone()
        }
    );
    assert_eq!(second.best.visit, expected.best.visit);
    assert_eq!(resumed.state.population, reference.state.population);
    assert_eq!(resumed.state.fitness, reference.state.fitness);
    assert!(Trainer::submit_edit(&path, resumed.config().clone()).is_err());
    drop(resumed);
    let champion = path
        .join("genomes")
        .join(format!("{}.json", second.champion.genome));
    fs::rename(&champion, root.path().join("missing")).unwrap();
    assert!(
        Trainer::resume(path)
            .err()
            .unwrap()
            .contains(&second.champion.genome)
    );
}

#[test]
fn concurrent_sparse_edits_preserve_both_changes_and_validate_the_pending_population() {
    let root = tempfile::tempdir().unwrap();
    let config = TrainerConfig {
        population: 2,
        tournament: 2,
        workers: 1,
        ..Default::default()
    };
    let _job = Trainer::new(config.clone(), root.path().to_owned()).unwrap();
    let ready = std::sync::Barrier::new(2);
    std::thread::scope(|threads| {
        let population = threads.spawn(|| {
            ready.wait();
            Trainer::modify_edit(root.path(), |settings| {
                settings.population = 4;
                Ok(())
            })
        });
        let mutation = threads.spawn(|| {
            ready.wait();
            Trainer::modify_edit(root.path(), |settings| {
                settings.sigma = 0.3;
                Ok(())
            })
        });
        assert_eq!(population.join().unwrap().unwrap(), 1);
        assert_eq!(mutation.join().unwrap().unwrap(), 1);
    });
    assert_eq!(
        Trainer::read_config(root.path()).unwrap(),
        TrainerConfig {
            population: 4,
            sigma: 0.3,
            ..config.clone()
        }
    );
    Trainer::modify_edit(root.path(), |settings| {
        settings.tournament = 4;
        Ok(())
    })
    .unwrap();
    assert!(
        Trainer::modify_edit(root.path(), |settings| {
            settings.population = 3;
            Ok(())
        })
        .is_err()
    );
    assert_eq!(
        Trainer::read_config(root.path()).unwrap(),
        TrainerConfig {
            population: 4,
            sigma: 0.3,
            tournament: 4,
            ..config
        }
    );
}

#[test]
fn latest_visit_replaces_unread_completions_and_archives_the_exact_genome() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let config = TrainerConfig {
        cases_per_generation: 2,
        ..small(2, 1)
    };
    // The last course's right-door visit comes last.
    let last_case = creature_task::training_cases(
        config.task,
        config.seed,
        1,
        &config.case_mix,
        config.cases_per_generation,
    )
    .unwrap()
    .last()
    .unwrap()[1];
    let mut job = Trainer::new(config, dir.into()).unwrap();
    let last_genome = job.population[1].id().to_owned();
    let mut feed = None;
    let record = job
        .run_generation_live(|_, _, latest| {
            assert!(latest.take().is_none());
            feed = Some(latest);
        })
        .unwrap();
    // A single worker finishes in input order. Even when the viewer never polls,
    // it receives the last case of the last candidate, with the same weights.
    let feed = feed.unwrap();
    let latest = feed.take().unwrap();
    assert!(feed.take().is_none());
    assert_eq!(latest.case, last_case);
    assert_ne!(record.current.case, last_case);
    assert_eq!(latest.genome_id, last_genome);
    let genome = latest.live_genome().unwrap();
    assert_eq!(genome.id(), last_genome);
    assert_eq!(
        duck_recipe::run_model(last_case, &genome, true).unwrap(),
        latest.visit
    );
    let saved = Trainer::read_replay(dir, Some(1)).unwrap().0;
    let archived = saved.last_finished;
    assert_eq!(archived.visit, latest.visit);
    assert_eq!(archived.genome_id, last_genome);
    assert_eq!(archived.live_genome().unwrap().id(), last_genome);
    assert!(
        serde_json::to_value(&archived)
            .unwrap()
            .get("live_genome")
            .is_none()
    );
    assert_eq!(
        Trainer::read_genome(dir, &archived.genome_id).unwrap().id(),
        last_genome
    );
}

#[test]
fn the_leaders_terms_and_door_exits_match_its_visits() {
    let root = tempfile::tempdir().unwrap();
    let config = TrainerConfig {
        seed: 57,
        cases_per_generation: 3,
        ..small(2, 1)
    };
    let mut job = Trainer::new(config.clone(), root.path().into()).unwrap();
    let record = job.run_generation().unwrap();
    // The first generation's robust check is of its leader.
    let leader =
        Trainer::read_genome(root.path(), &record.robust.as_ref().unwrap().genome).unwrap();
    let courses =
        creature_task::training_cases(config.task, config.seed, 1, &config.case_mix, 3).unwrap();
    let visits: Vec<Visit> = courses
        .iter()
        .flatten()
        .map(|&case| duck_recipe::run_model(case, &leader, false).unwrap())
        .collect();
    assert_eq!(record.door_exits, exits_by_entrance(&visits));
    assert_eq!([record.door_exits[0][1], record.door_exits[1][1]], [3, 3]);
    assert_eq!(record.best_terms, merged(&visits).worse.terms());
    let saved = Trainer::read_replay(root.path(), Some(1)).unwrap().0;
    assert_eq!(saved.summary(), record.summary());
}

#[test]
fn auto_curriculum_2d_runs_checkpoints_and_resumes_cleanly() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let config = TrainerConfig {
        population: 2,
        tournament: 2,
        generations: 2,
        cases_per_generation: 2,
        workers: 1,
        ..TrainerConfig::curriculum_2d()
    };
    let mut job = Trainer::new(config, dir.into()).unwrap();
    let g1 = job.run_generation().unwrap();
    assert_eq!(g1.curriculum_tier, Some(0));
    assert_eq!(
        g1.config.case_mix,
        vec![duck_pat(ClockDuckCoursePattern::Steps)]
    );
    assert!(g1.config.auto_curriculum);
    assert!(g1.current.progress.portal_course);
    drop(job);

    let mut resumed = Trainer::resume(dir.into()).unwrap();
    let g2 = resumed.run_generation().unwrap();
    assert_eq!(g2.generation, 2);
    assert!(g2.curriculum_tier.is_some());
    assert!(g2.current.progress.portal_course);
    let saved = Trainer::read_replay(dir, Some(2)).unwrap().0;
    assert_eq!(saved.summary(), g2.summary());
}

#[test]
fn curriculum_graduation_rebaselines_champion_and_advances_next_generation_tier() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let config = TrainerConfig {
        population: 2,
        tournament: 2,
        generations: 3,
        cases_per_generation: 2,
        workers: 1,
        ..TrainerConfig::curriculum_2d()
    };
    let bad = TrainerConfig {
        auto_curriculum: true,
        case_mix: vec![duck_pat(ClockDuckCoursePattern::Parkour)],
        ..TrainerConfig::default()
    };
    assert!(bad.validate().is_err());

    let mut job = Trainer::new(config.clone(), dir.into()).unwrap();
    let g1 = job.run_generation().unwrap();
    assert_eq!(g1.curriculum_tier, Some(0));

    // Simulate graduating from Tier 0 -> Tier 1 with a re-baselined champion
    // benchmark on Tier 1 (e.g., worse than an old Tier 0 perfect score so Tier 1
    // leaders can promote cleanly instead of being locked behind Tier 0's record).
    let champ = Arc::new(Trainer::read_genome(dir, &g1.champion.genome).unwrap());
    let (rebaselined, refreshed_best, visited) = job
        .rebaseline_champion(&config, 1, Some(1), &champ, g1.champion.generation, false)
        .unwrap();
    assert_eq!(
        refreshed_best.case.pattern(),
        duck_pat(ClockDuckCoursePattern::Overhangs)
    );
    assert_eq!(
        visited,
        ROBUST_SAMPLES * config.cases_per_generation * 2 + 1
    );
    job.state.curriculum_tier = Some(1);
    job.state.champion_override = Some(rebaselined);
    job.state.phase = selection::PhaseTracker::default();
    job.state.save(dir).unwrap();
    drop(job);

    // Resume at the tier boundary: generation 2 must advance to Tier 1 (`Overhangs`)
    // and remain checkpoint/replay consistent.
    let mut resumed = Trainer::resume(dir.into()).unwrap();
    let g2 = resumed.run_generation().unwrap();
    assert_eq!(g2.curriculum_tier, Some(1));
    assert_eq!(
        g2.config.case_mix,
        vec![duck_pat(ClockDuckCoursePattern::Overhangs)]
    );
    assert!(g2.config.auto_curriculum);
    let saved = Trainer::read_replay(dir, Some(2)).unwrap().0;
    assert_eq!(saved.summary(), g2.summary());
}

#[test]
fn graduation_retry_runs_robust_check_despite_higher_tiebreaker_benchmark() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let config = TrainerConfig {
        population: 2,
        tournament: 2,
        generations: 2,
        cases_per_generation: 2,
        workers: 1,
        ..TrainerConfig::curriculum_2d()
    };
    let mut job = Trainer::new(config.clone(), dir.into()).unwrap();
    let g1 = job.run_generation().unwrap();
    let challenger = Arc::new(C3Genome::random(999, 0));
    assert_ne!(challenger.id(), g1.champion.genome);

    // Incumbent already hit the 2/2 mixed graduation threshold with faster ticks
    // but did not graduate yet; a slower distinct challenger that also hits 2/2
    // must still run a robust check so it can earn a pure-tier graduation exam.
    let benchmark = Fitness {
        worse: Score {
            exits: 2,
            ticks: 18_000,
            ..Default::default()
        },
        better: Score {
            exits: 2,
            ticks: 18_000,
            ..Default::default()
        },
        review: None,
    };
    let slower_challenger = Fitness {
        worse: Score {
            exits: 2,
            ticks: 16_000,
            ..Default::default()
        },
        better: Score {
            exits: 2,
            ticks: 16_000,
            ..Default::default()
        },
        review: None,
    };
    assert!(slower_challenger < benchmark);
    let (check, visits) = job
        .robust_check(
            &config,
            2,
            Some(0),
            &challenger,
            slower_challenger,
            Some(benchmark),
        )
        .unwrap();
    assert!(
        check.is_some() && visits > 0,
        "distinct leader meeting grad_threshold must still run robust_check"
    );

    // On T1 with review slots (2 cases -> 1 primary + 1 review, thresholds 1 + 1),
    // explicitly exercise the graduation-retry exception between two Band-2
    // candidates where the challenger loses ordinary comparison on primary ticks.
    let t1_order = fitness_order(config.task, Some(1), config.cases_per_generation);
    let band2_faster = duck_recipe::merged_with_review(
        [[
            Score {
                exits: 1,
                ticks: 18_000,
                ..Default::default()
            },
            Score {
                exits: 1,
                ticks: 18_000,
                ..Default::default()
            },
        ]],
        [[
            Score {
                exits: 1,
                ticks: 2_000,
                ..Default::default()
            },
            Score {
                exits: 1,
                ticks: 2_000,
                ..Default::default()
            },
        ]],
    );
    let band2_slower = duck_recipe::merged_with_review(
        [[
            Score {
                exits: 1,
                ticks: 16_000,
                ..Default::default()
            },
            Score {
                exits: 1,
                ticks: 16_000,
                ..Default::default()
            },
        ]],
        [[
            Score {
                exits: 1,
                ticks: 2_000,
                ..Default::default()
            },
            Score {
                exits: 1,
                ticks: 2_000,
                ..Default::default()
            },
        ]],
    );
    assert!(
        t1_order.le(&band2_slower, &band2_faster),
        "ordinary comparison must reject slower Band-2 challenger so retry path is exercised"
    );
    let (t1_check, t1_visits) = job
        .robust_check(
            &config,
            2,
            Some(1),
            &challenger,
            band2_slower,
            Some(band2_faster),
        )
        .unwrap();
    assert!(
        t1_check.is_some() && t1_visits > 0,
        "distinct Band-2 challenger must earn a robust_check retry on non-final T1 despite slower ticks"
    );

    // And a Band-2 (1/1 + 1/1) challenger beats a Band-1 overfitter with MORE
    // primary exits (2/2 + 0/1) directly under curriculum ordering (reversed on plain).
    let band1_overfitter = duck_recipe::merged_with_review(
        [[
            Score {
                exits: 2,
                ticks: 18_000,
                ..Default::default()
            },
            Score {
                exits: 2,
                ticks: 18_000,
                ..Default::default()
            },
        ]],
        [[
            Score {
                exits: 0,
                ticks: 200,
                ..Default::default()
            },
            Score {
                exits: 1,
                ticks: 2_000,
                ..Default::default()
            },
        ]],
    );
    assert!(FitnessOrder::plain().gt(&band1_overfitter, &band2_slower));
    assert!(t1_order.gt(&band2_slower, &band1_overfitter));
    let (overfit_check, overfit_visits) = job
        .robust_check(
            &config,
            2,
            Some(1),
            &challenger,
            band2_slower,
            Some(band1_overfitter),
        )
        .unwrap();
    assert!(
        overfit_check.is_some() && overfit_visits > 0,
        "Band-2 challenger must run robust_check against review-failing Band-1 overfitter"
    );

    // On the top tier (no graduation possible), the slower Band-2 challenger stays skipped.
    let max_tier = (config.task.tier_count() - 1) as u8;
    let (top_check, top_visits) = job
        .robust_check(
            &config,
            2,
            Some(max_tier),
            &challenger,
            band2_slower,
            Some(band2_faster),
        )
        .unwrap();
    assert!(top_check.is_none() && top_visits == 0);
}

#[test]
fn sparse_edit_after_graduation_preserves_tier_and_case_count_edit_rebaselines_before_graduation() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let config = TrainerConfig {
        population: 2,
        tournament: 2,
        generations: 4,
        cases_per_generation: 4,
        workers: 1,
        ..TrainerConfig::curriculum_2d()
    };
    let mut job = Trainer::new(config.clone(), dir.into()).unwrap();
    let g1 = job.run_generation().unwrap();
    assert_eq!(g1.curriculum_tier, Some(0));

    // Seed an incumbent Tier 0 champion with 2/4 exits (below 3/4 graduation on
    // 4 cases, but >= 2/2 if a case-count reduction failed to re-baseline!).
    let two_of_four = Fitness {
        worse: Score {
            exits: 2,
            ticks: 16_000,
            ..Default::default()
        },
        better: Score {
            exits: 2,
            ticks: 16_000,
            ..Default::default()
        },
        review: None,
    };
    if let Some(latest) = job.latest.as_mut() {
        latest.report.champion.fitness = two_of_four;
    }

    // Reduce cases_per_generation 4 -> 2 via sparse edit. Because evaluation
    // scale changed, score_generation must re-baseline the incumbent on 2 cases
    // before checking graduation, so a 2/4 champion does NOT falsely graduate!
    Trainer::modify_edit(dir, |settings| {
        settings.cases_per_generation = 2;
        Ok(())
    })
    .unwrap();
    let g2 = job.run_generation().unwrap();
    assert_eq!(g2.config.cases_per_generation, 2);
    assert_eq!(g2.curriculum_tier, Some(0));
    assert!(
        g2.curriculum_graduation.is_none(),
        "reducing case count must re-baseline the 2/4 incumbent rather than falsely graduating"
    );

    // Now simulate a genuine graduation into Tier 1 (`Overhangs`) recorded in
    // checkpoint.curriculum_tier while checkpoint.config still reflects G2 (`Steps`).
    let champ = Arc::new(Trainer::read_genome(dir, &g2.champion.genome).unwrap());
    let (rebaselined, _, _) = job
        .rebaseline_champion(
            &g2.config,
            2,
            Some(1),
            &champ,
            g2.champion.generation,
            false,
        )
        .unwrap();
    job.state.curriculum_tier = Some(1);
    job.state.champion_override = Some(rebaselined);
    job.state.save(dir).unwrap();

    // Queue a sparse sigma-only edit while Generation 3 (Overhangs) is scoring,
    // then stop & resume before Generation 4: Generation 4 must stay on Tier 1
    // (`Overhangs`) AND apply the sigma edit (never reverting to `Steps`!).
    let applied = AtomicU32::new(0);
    let g3 = job
        .run_generation_with(|_| {
            applied.store(
                Trainer::modify_edit(dir, |settings| {
                    settings.sigma = 0.12;
                    Ok(())
                })
                .unwrap(),
                Ordering::Relaxed,
            );
        })
        .unwrap();
    assert_eq!(applied.load(Ordering::Relaxed), 4);
    assert_eq!(g3.curriculum_tier, Some(1));
    assert_eq!(
        g3.config.case_mix,
        vec![duck_pat(ClockDuckCoursePattern::Overhangs)]
    );
    drop(job);

    let mut resumed = Trainer::resume(dir.into()).unwrap();
    let g4 = resumed.run_generation().unwrap();
    assert_eq!(g4.curriculum_tier, Some(1));
    assert_eq!(
        g4.config.case_mix,
        vec![duck_pat(ClockDuckCoursePattern::Overhangs)]
    );
    assert!((g4.config.sigma - 0.12).abs() < 1e-6);
}

#[test]
fn explicit_mix_edit_does_not_contaminate_later_sparse_edit_after_graduation() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let config = TrainerConfig {
        population: 2,
        tournament: 2,
        generations: 3,
        cases_per_generation: 2,
        workers: 1,
        case_mix: vec![duck_pat(ClockDuckCoursePattern::Parkour)],
        auto_curriculum: false,
        ..TrainerConfig::default()
    };
    let mut job = Trainer::new(config, dir.into()).unwrap();
    let g1 = job.run_generation().unwrap();
    assert_eq!(g1.curriculum_tier, None);

    // Explicitly switch from Parkour -> 2D Auto Curriculum (Steps) for Gen 2.
    let gen_for_mix = Trainer::modify_edit(dir, |settings| {
        settings.auto_curriculum = true;
        settings.case_mix = vec![duck_pat(ClockDuckCoursePattern::Steps)];
        Ok(())
    })
    .unwrap();
    assert_eq!(gen_for_mix, 2);

    // While Gen 2 is actively running (so the explicit Gen-2 edit is still in
    // the mailbox), submit a sigma-only sparse edit for Gen 3.
    let gen_for_sigma = AtomicU32::new(0);
    let g2 = job
        .run_generation_with(|_| {
            gen_for_sigma.store(
                Trainer::modify_edit(dir, |settings| {
                    settings.sigma = 0.08;
                    Ok(())
                })
                .unwrap(),
                Ordering::Relaxed,
            );
        })
        .unwrap();
    assert_eq!(gen_for_sigma.load(Ordering::Relaxed), 3);
    assert_eq!(g2.curriculum_tier, Some(0));

    // Simulate Gen 2 graduating to Tier 1 (`Overhangs`) and persist checkpoint.
    let champ = Arc::new(Trainer::read_genome(dir, &g2.champion.genome).unwrap());
    let (rebaselined, _, _) = job
        .rebaseline_champion(
            &g2.config,
            2,
            Some(1),
            &champ,
            g2.champion.generation,
            false,
        )
        .unwrap();
    job.state.curriculum_tier = Some(1);
    job.state.champion_override = Some(rebaselined);
    job.state.save(dir).unwrap();
    drop(job);

    // Both `read_config()` and `resumed.pending()` must resolve the non-explicit
    // Gen-3 sigma edit against Tier 1 (`Overhangs`), not stale `Steps`.
    assert_eq!(
        Trainer::read_config(dir).unwrap().case_mix,
        vec![duck_pat(ClockDuckCoursePattern::Overhangs)]
    );
    let mut resumed = Trainer::resume(dir.into()).unwrap();
    assert_eq!(
        resumed.pending().unwrap().case_mix,
        vec![duck_pat(ClockDuckCoursePattern::Overhangs)]
    );
    let g3 = resumed.run_generation().unwrap();
    assert_eq!(g3.curriculum_tier, Some(1));
    assert_eq!(
        g3.config.case_mix,
        vec![duck_pat(ClockDuckCoursePattern::Overhangs)]
    );
    assert!((g3.config.sigma - 0.08).abs() < 1e-6);
}

#[test]
fn explicit_tier_revert_during_active_override_is_preserved() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let config = TrainerConfig {
        population: 2,
        tournament: 2,
        generations: 3,
        cases_per_generation: 2,
        workers: 1,
        case_mix: vec![duck_pat(ClockDuckCoursePattern::Overhangs)],
        auto_curriculum: true,
        ..TrainerConfig::curriculum_2d()
    };
    let mut job = Trainer::new(config, dir.into()).unwrap();
    let g1 = job.run_generation().unwrap();
    assert_eq!(g1.curriculum_tier, Some(1));

    // Explicitly override Gen 2 to Forks (tier 2).
    assert_eq!(
        Trainer::modify_edit(dir, |settings| {
            settings.case_mix = vec![duck_pat(ClockDuckCoursePattern::Forks)];
            Ok(())
        })
        .unwrap(),
        2
    );

    // While Gen 2 (Forks) is running, explicitly revert Gen 3 back to Overhangs
    // alongside a sigma edit.
    let applied = AtomicU32::new(0);
    let g2 = job
        .run_generation_with(|_| {
            applied.store(
                Trainer::modify_edit(dir, |settings| {
                    settings.case_mix = vec![duck_pat(ClockDuckCoursePattern::Overhangs)];
                    settings.sigma = 0.08;
                    Ok(())
                })
                .unwrap(),
                Ordering::Relaxed,
            );
        })
        .unwrap();
    assert_eq!(applied.load(Ordering::Relaxed), 3);
    assert_eq!(g2.curriculum_tier, Some(2));
    assert_eq!(
        g2.config.case_mix,
        vec![duck_pat(ClockDuckCoursePattern::Forks)]
    );
    drop(job);

    let mut resumed = Trainer::resume(dir.into()).unwrap();
    let g3 = resumed.run_generation().unwrap();
    assert_eq!(g3.curriculum_tier, Some(1));
    assert_eq!(
        g3.config.case_mix,
        vec![duck_pat(ClockDuckCoursePattern::Overhangs)]
    );
    assert!((g3.config.sigma - 0.08).abs() < 1e-6);
}

#[test]
fn target_cpu_percent_validates_and_drives_auto_worker_config() {
    let mut cfg = TrainerConfig::default();
    assert_eq!(cfg.target_cpu_percent, 75);
    assert_eq!(
        cfg.worker_config(),
        crate::training_workers::WorkerConfig::Auto {
            target_cpu_percent: 75,
            max_workers: 0,
        }
    );
    cfg.target_cpu_percent = 90;
    assert!(cfg.validate().is_ok());
    assert_eq!(
        cfg.worker_config(),
        crate::training_workers::WorkerConfig::Auto {
            target_cpu_percent: 90,
            max_workers: 0,
        }
    );
    cfg.target_cpu_percent = 0;
    assert!(cfg.validate().is_err());
    cfg.target_cpu_percent = 101;
    assert!(cfg.validate().is_err());
    cfg.target_cpu_percent = 75;
    cfg.islands = 0;
    assert!(cfg.validate().is_err());
    cfg.islands = 17;
    assert!(cfg.validate().is_err());
    cfg.islands = 5;
    assert!(cfg.validate().is_ok());
}

#[test]
fn validated_champion_is_pinned_and_islands_record_portfolio_telemetry() {
    let root = tempfile::tempdir().unwrap();
    let config = TrainerConfig {
        seed: 7,
        population: 6,
        islands: 3,
        tournament: 2,
        cases_per_generation: 1,
        generations: 3,
        workers: 2,
        adaptive_mutation: true,
        ..Default::default()
    };
    assert_eq!(config.effective_islands(), 3);
    let mut job = Trainer::new(config.clone(), root.path().join("run")).unwrap();
    let g1 = job.run_generation().unwrap();
    let ms1 = g1.mutation_stats.as_ref().expect("gen 1 mutation_stats");
    assert_eq!(ms1.islands, 3);
    assert!(!ms1.migrated);
    assert!(job.state.population.contains(&g1.champion.genome));

    // Simulate a champion that has an arbitrarily high robust record so G2 does
    // not replace it, and replace the breeding pool's fitnesses to verify the
    // champion stays pinned across G2 and G3 even if it loses on a noisy draw.
    let g2 = job.run_generation().unwrap();
    let ms2 = g2.mutation_stats.as_ref().expect("gen 2 mutation_stats");
    assert_eq!(ms2.islands, 3);
    assert_eq!(ms2.arms.len(), MutationArm::ALL.len());
    assert_eq!(
        ms2.arms.iter().map(|a| a.children).sum::<u32>(),
        config.population as u32
    );
    assert!(job.state.population.contains(&g2.champion.genome));

    // Resume from disk and verify G3 matches an uninterrupted run bit-for-bit.
    drop(job);
    let mut resumed = Trainer::resume(root.path().join("run")).unwrap();
    let g3_resumed = resumed.run_generation().unwrap();

    let mut reference = Trainer::new(config, root.path().join("ref")).unwrap();
    reference.run_generation().unwrap();
    reference.run_generation().unwrap();
    let g3_ref = reference.run_generation().unwrap();

    assert_eq!(g3_resumed.mutation_stats, g3_ref.mutation_stats);
    assert_eq!(resumed.state.population, reference.state.population);
    assert_eq!(resumed.state.portfolio, reference.state.portfolio);
    assert_eq!(
        resumed.state.champion_island,
        reference.state.champion_island
    );
    assert!(
        resumed
            .state
            .population
            .contains(&g3_resumed.champion.genome)
    );
}

#[test]
fn incumbent_champion_skips_self_robust_check_and_graduation_exam_scores_pure_tier() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let config = TrainerConfig {
        population: 2,
        tournament: 2,
        generations: 3,
        cases_per_generation: 2,
        workers: 2,
        ..TrainerConfig::curriculum_2d()
    };
    let mut job = Trainer::new(config.clone(), dir.into()).unwrap();
    let g1 = job.run_generation().unwrap();
    let champ = Arc::new(Trainer::read_genome(dir, &g1.champion.genome).unwrap());
    let challenger = Arc::new(C3Genome::random(999, 0));
    assert_ne!(champ.id(), challenger.id());

    let high_fitness = Fitness {
        worse: Score {
            exits: 2,
            ticks: 10_000,
            ..Default::default()
        },
        better: Score {
            exits: 2,
            ticks: 10_000,
            ..Default::default()
        },
        review: None,
    };
    // Incumbent champion winning a noisy draw must NOT re-run robust_check on itself.
    let (self_check, self_visits) = job
        .robust_check(
            &config,
            2,
            Some(0),
            &champ,
            high_fitness,
            Some(g1.champion.fitness),
        )
        .unwrap();
    assert!(self_check.is_none());
    assert_eq!(self_visits, 0);

    // A distinct challenger exceeding the benchmark DOES run the 3-sample robust check.
    let (challenger_check, challenger_visits) = job
        .robust_check(
            &config,
            2,
            Some(0),
            &challenger,
            high_fitness,
            Some(g1.champion.fitness),
        )
        .unwrap();
    assert!(challenger_check.is_some());
    assert_eq!(
        challenger_visits,
        ROBUST_SAMPLES * config.cases_per_generation * 2
    );

    // Primary-tier graduation exam runs GRADUATION_EXAM_CASES mirrored pairs (16 visits).
    let (_exam_fit, exam_categories_ok, exam_visits) =
        job.graduation_exam(&config, 2, 1, &champ).unwrap();
    assert!(exam_categories_ok);
    assert_eq!(exam_visits, GRADUATION_EXAM_CASES * 2);
}

#[test]
fn pick_best_replay_prefers_active_primary_tier_over_higher_scoring_review_visit() {
    let genome = Arc::new(C3Genome::random(77, 0));
    let make_replay = |pattern: ClockDuckCoursePattern, score: Score| {
        let mut case = DuckCase::seeded(10);
        case.pattern = pattern;
        let visit = Visit {
            case: case.into(),
            reference: None,
            progress: scenario_clock::duck_training::DuckProgress::default(),
            score,
            invalid_decisions: 0,
            decision_ticks: spacewars_ai::c3::DECISION_TICKS,
            controls: vec![DuckControls::default()],
            crow_controls: Vec::new(),
            tank_controls: Vec::new(),
            enemy_tank_controls: Vec::new(),
            spaceling_controls: Vec::new(),
            ship_controls: Vec::new(),
            enemy_ship_controls: Vec::new(),
            contra_controls: Vec::new(),
            smb2_controls: Vec::new(),
            bb_controls: Vec::new(),
            bb_p2_controls: Vec::new(),
            smb3_controls: Vec::new(),
            lf_controls: Vec::new(),
            lf_p2_controls: Vec::new(),
            behavior: None,
        };
        Replay {
            generation: 10,
            genome_id: genome.id().to_owned(),
            live_genome: Some(Arc::clone(&genome)),
            visit,
        }
    };
    let review_replay = make_replay(
        ClockDuckCoursePattern::Steps,
        Score {
            exits: 1,
            ticks: 20_000,
            ..Default::default()
        },
    );
    let primary_low = make_replay(
        ClockDuckCoursePattern::Forks,
        Score {
            exits: 0,
            ticks: 4_000,
            ..Default::default()
        },
    );
    let primary_high = make_replay(
        ClockDuckCoursePattern::Forks,
        Score {
            exits: 1,
            ticks: 12_000,
            ..Default::default()
        },
    );

    let visits = vec![
        Arc::new(review_replay.clone()),
        Arc::new(primary_low),
        Arc::new(primary_high.clone()),
    ];

    // Under Tier 2 (Forks), prefer the highest-scoring Forks visit over a higher-scoring Steps review.
    let picked_t2 = pick_best_replay(&visits, CreatureTask::ClockDuck, Some(2));
    assert_eq!(
        picked_t2.visit.case.pattern(),
        duck_pat(ClockDuckCoursePattern::Forks)
    );
    assert_eq!(picked_t2.visit.score, primary_high.visit.score);

    // Without an active curriculum tier, fall back to strictly highest score.
    let picked_flat = pick_best_replay(&visits, CreatureTask::ClockDuck, None);
    assert_eq!(
        picked_flat.visit.case.pattern(),
        duck_pat(ClockDuckCoursePattern::Steps)
    );
    assert_eq!(picked_flat.visit.score, review_replay.visit.score);
}

#[test]
fn rebaseline_refreshes_best_replay_onto_new_tier_and_keeps_valid_record() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().to_path_buf();
    let config = TrainerConfig {
        population: 2,
        tournament: 2,
        generations: 4,
        cases_per_generation: 1,
        case_mix: vec![duck_pat(ClockDuckCoursePattern::Steps)],
        auto_curriculum: false,
        workers: 1,
        ..Default::default()
    };
    let mut job = Trainer::new(config.clone(), dir.clone()).unwrap();
    let g1 = job.run_generation().unwrap();
    assert_eq!(
        g1.best.case.pattern(),
        duck_pat(ClockDuckCoursePattern::Steps)
    );

    // Switch course mix to Overhangs; generation 2 rebaselines and refreshes Best onto Overhangs.
    let switched = TrainerConfig {
        case_mix: vec![duck_pat(ClockDuckCoursePattern::Overhangs)],
        ..config
    };
    job.queue_edit(switched).unwrap();
    let g2 = job.run_generation().unwrap();
    assert_eq!(
        g2.best.case.pattern(),
        duck_pat(ClockDuckCoursePattern::Overhangs)
    );
    assert_eq!(g2.best.genome_id, g2.champion.genome);
    assert_eq!(g2.best.generation, g2.champion.generation);
    assert!(
        !g2.best.controls.is_empty(),
        "refreshed Best replay must include recorded controls"
    );
    drop(job);

    // Reopen from disk to confirm store validation accepts the refreshed Best replay.
    let resumed = Trainer::resume(dir).unwrap();
    let loaded = resumed.latest().unwrap();
    assert_eq!(
        loaded.best.case.pattern(),
        duck_pat(ClockDuckCoursePattern::Overhangs)
    );
    assert_eq!(loaded.best.generation, loaded.champion.generation);
}

#[test]
fn spaceling_unified_curriculum_runs_resumes_validates_replays_and_analyzes() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().to_path_buf();
    let config = TrainerConfig {
        population: 4,
        tournament: 2,
        islands: 2,
        generations: 2,
        cases_per_generation: 1,
        workers: 2,
        ..TrainerConfig::spaceling()
    };
    assert_eq!(config.task, CreatureTask::Spaceling);
    let mut job = Trainer::new(config, dir.clone()).unwrap();
    let g1 = job.run_generation().unwrap();
    assert_eq!(g1.config.task, CreatureTask::Spaceling);
    assert_eq!(g1.curriculum_tier, Some(0));
    assert_eq!(
        g1.best.case.pattern(),
        CoursePattern::Spaceling(SpacelingCoursePattern::SpacelingFooting)
    );
    assert!(
        !g1.best.spaceling_controls.is_empty() && g1.best.controls.is_empty(),
        "spaceling replay must store spaceling_controls_v1 trace"
    );
    g1.best.validate_replay().unwrap();
    drop(job);

    // Exact resume + generation 2 on unified Spaceling.
    let mut resumed = Trainer::resume(dir.clone()).unwrap();
    let g2 = resumed.run_generation().unwrap();
    assert_eq!(g2.generation, 2);
    assert_eq!(g2.config.task, CreatureTask::Spaceling);
    g2.best.validate_replay().unwrap();
    drop(resumed);

    // Offline analysis (including closed-loop lesions + Leaky-64 dynamics + 5-tier ladder)
    // works directly on a unified Spaceling run.
    let report = crate::duck_analysis::analyze_runs(
        std::slice::from_ref(&dir),
        &crate::duck_analysis::AnalysisConfig {
            suite: crate::duck_analysis::AnalysisSuite::Auto,
            seed: 5,
            cases_per_pattern: 1,
            population_sample: 2,
            archive_points: 2,
            untrained_count: 1,
            probe_observations: 12,
            include_lesions: true,
        },
        None,
    )
    .unwrap();
    assert_eq!(report.recipe, creature_task::SPACELING_RECIPE);
    assert_eq!(report.scripted.exit_rate, 1.0);
    let run = &report.runs[0];
    assert_eq!(run.tier_ladder.len(), 5);
    assert_eq!(
        run.lesions.len(),
        spacewars_ai::c3::C3Lesion::KNOCKOUTS.len()
    );
    assert_eq!(run.memory_units.len(), spacewars_ai::c3::RECURRENT_UNITS);
}

#[test]
fn clock_crow_curriculum_runs_resumes_validates_replays_and_analyzes() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().to_path_buf();
    let config = TrainerConfig {
        population: 4,
        tournament: 2,
        islands: 2,
        generations: 2,
        cases_per_generation: 1,
        workers: 2,
        ..TrainerConfig::clock_crow()
    };
    assert_eq!(config.task, CreatureTask::ClockCrow);
    let mut job = Trainer::new(config, dir.clone()).unwrap();
    let g1 = job.run_generation().unwrap();
    assert_eq!(g1.config.task, CreatureTask::ClockCrow);
    assert_eq!(g1.curriculum_tier, Some(0));
    assert_eq!(
        g1.best.case.pattern(),
        CoursePattern::ClockCrow(engine_common::ClockCrowCoursePattern::CrowFlight)
    );
    assert!(
        !g1.best.crow_controls.is_empty() && g1.best.controls.is_empty(),
        "crow replay must store crow_controls_v1 trace"
    );
    g1.best.validate_replay().unwrap();
    drop(job);

    let mut resumed = Trainer::resume(dir.clone()).unwrap();
    let g2 = resumed.run_generation().unwrap();
    assert_eq!(g2.generation, 2);
    assert_eq!(g2.config.task, CreatureTask::ClockCrow);
    g2.best.validate_replay().unwrap();
    drop(resumed);

    let report = crate::duck_analysis::analyze_runs(
        std::slice::from_ref(&dir),
        &crate::duck_analysis::AnalysisConfig {
            suite: crate::duck_analysis::AnalysisSuite::Auto,
            seed: 9,
            cases_per_pattern: 1,
            population_sample: 2,
            archive_points: 2,
            untrained_count: 1,
            probe_observations: 12,
            include_lesions: true,
        },
        None,
    )
    .unwrap();
    assert_eq!(report.recipe, creature_task::CLOCK_CROW_RECIPE);
    assert_eq!(report.scripted.exit_rate, 1.0);
    assert_eq!(report.runs[0].tier_ladder.len(), 4);
}

#[test]
fn clock_tank_patrol_and_kill_have_distinct_counts_even_when_scores_reset() {
    use scenario_clock::tank_training::TankVisitStats;
    let mut t = TankTotals::default();
    let patrol = TankVisitStats {
        patrol: true,
        shots: 0,
        unauthorized_shots: 0,
        hits: 0,
        damage_dealt: 0.,
        self_damage: 0.,
        self_killed: false,
        rolled_over: false,
    };
    t.record(patrol, true);
    assert_eq!((t.completed_patrols, t.kills), (1, 0));
    t.record(
        TankVisitStats {
            patrol: false,
            hits: 3,
            shots: 4,
            damage_dealt: 100.,
            ..patrol
        },
        true,
    );
    t.record(
        TankVisitStats {
            patrol: false,
            shots: 2,
            rolled_over: true,
            self_killed: true,
            self_damage: 50.,
            ..patrol
        },
        false,
    );
    assert_eq!((t.patrols, t.armed_visits, t.kills), (1, 2, 1));
    assert_eq!((t.shots, t.hits, t.damage_dealt), (6, 3, 100.));
    assert_eq!((t.rollovers, t.self_damage, t.self_kills), (1, 50., 1));
}

#[test]
fn clock_tank_progress_counts_both_patrol_stops_in_training_and_review() {
    use crate::remote::catalog::{
        continuous_progress_percent_from_terms, continuous_review_progress_percent,
        expected_legs_per_visit,
    };
    use scenario_clock::tank_training::{TankCase, TankDriver, TankEpisode};

    let task = CreatureTask::ClockTank;
    let case = TankCase::seeded(42, ClockTankCoursePattern::TankPatrol, false);
    let mut patrol = TankEpisode::new(case, TankDriver::Scripted).unwrap();
    while patrol.patrol_turn_tick().is_none() {
        assert!(patrol.controls_active());
        patrol.step(Default::default());
    }
    let turn = Score::of_for_case(patrol.progress(), case.into()).terms();
    let primary = continuous_progress_percent_from_terms(task, 1, Some(0), &[], true, turn, 0.95);
    let review = continuous_review_progress_percent(task, 1, 1, turn, 0.92).unwrap();
    while patrol.controls_active() {
        patrol.step(Default::default());
    }
    let complete = patrol.progress();
    assert_eq!(complete.outcome, Some(ClockDuckOutcome::Exited));
    let expected = (3.0 + 0.55) / f64::from(complete.crossings) * 100.0;
    assert_eq!(primary, expected);
    assert_eq!(review, expected);

    let mix = [
        CoursePattern::ClockTank(case.pattern),
        CoursePattern::ClockTank(ClockTankCoursePattern::TankRange),
    ];
    assert_eq!(expected_legs_per_visit(task, None, &mix, false), 5.0);
}

#[test]
fn clock_tank_exams_balance_real_combat_and_patrols_stay_in_their_own_tier() {
    use crate::remote::catalog::expected_legs_per_visit;
    let cfg = TrainerConfig::clock_tank();
    assert_eq!(cfg.task.tier_count(), 6);
    for (tier, p) in ClockTankCoursePattern::ALL.into_iter().enumerate() {
        let tier = tier as u8;
        assert_eq!(p.tier(), tier);
        let legs = if tier == 0 { 6.0 } else { 4.0 };
        assert_eq!(
            expected_legs_per_visit(cfg.task, Some(tier), &cfg.case_mix, true),
            legs
        );
        let mix = [CoursePattern::ClockTank(p)];
        assert_eq!(expected_legs_per_visit(cfg.task, None, &mix, true), legs);
        assert_eq!(expected_legs_per_visit(cfg.task, None, &mix, false), legs);
        assert_eq!(ClockTankCoursePattern::parse_slug(p.slug()), Some(p));
        let cases = creature_task::curriculum_graduation_cases(cfg.task, 1, 22, tier, 8).unwrap();
        let mut second = 0;
        let mut range_cells = [0usize; 4];
        for [left, right] in cases {
            assert_eq!(left.seed(), right.seed());
            assert_eq!(left.seed() >> 62, 1);
            assert_eq!(left.pattern(), CoursePattern::ClockTank(p));
            let CreatureCase::ClockTank(case) = left else {
                panic!()
            };
            second += usize::from(case.second_variant());
            if p == ClockTankCoursePattern::TankRange {
                let idx = usize::from(case.second_variant())
                    | (usize::from(case.range_delayed_fire()) << 1);
                range_cells[idx] += 1;
            }
        }
        assert_eq!(second, 4, "{p:?}");
        if p == ClockTankCoursePattern::TankRange {
            assert_eq!(range_cells, [2, 2, 2, 2]);
        }
        let thresholds = CurriculumThresholds::new(cfg.task, tier, cfg.cases_per_generation);
        let training = creature_task::curriculum_training_cases(
            cfg.task,
            1,
            22,
            tier,
            cfg.cases_per_generation,
        )
        .unwrap();
        for (i, pair) in training.iter().enumerate() {
            assert_eq!(pair[0].seed() >> 62, 0);
            assert_eq!(
                pair[0].pattern() == CoursePattern::ClockTank(p),
                i < thresholds.primary_slots
            );
        }
    }

    // T1 training covers all 4 (short/long x immediate/delayed) range cells
    // every generation, rotates the 5th slot evenly across all 4 cells over 4
    // consecutive generations, preserves all 4 cells in each robust sample,
    // and cycles singleton T2 range reviews across all 4 cells.
    let cell_of = |case: scenario_clock::tank_training::TankCase| {
        usize::from(case.second_variant()) | (usize::from(case.range_delayed_fire()) << 1)
    };
    let mut fifth_slot_cells = [0usize; 4];
    for generation in 1..=4u64 {
        let training = creature_task::curriculum_training_cases(
            cfg.task,
            1,
            generation,
            1,
            cfg.cases_per_generation,
        )
        .unwrap();
        let mut gen_cells = [0usize; 4];
        for pair in &training[..5] {
            let CreatureCase::ClockTank(case) = pair[0] else {
                panic!()
            };
            assert_eq!(case.pattern, ClockTankCoursePattern::TankRange);
            gen_cells[cell_of(case)] += 1;
        }
        assert!(
            gen_cells.iter().all(|&c| c >= 1),
            "every T1 gen must hit all 4 range cells: gen={generation} cells={gen_cells:?}"
        );
        let CreatureCase::ClockTank(fifth) = training[4][0] else {
            panic!()
        };
        fifth_slot_cells[cell_of(fifth)] += 1;
    }
    assert_eq!(fifth_slot_cells, [1, 1, 1, 1]);

    for sample in 0..3usize {
        let robust = creature_task::curriculum_robust_cases(
            cfg.task,
            1,
            22,
            sample,
            1,
            cfg.cases_per_generation,
        )
        .unwrap();
        let mut sample_cells = [0usize; 4];
        for pair in &robust[..5] {
            let CreatureCase::ClockTank(case) = pair[0] else {
                panic!()
            };
            assert_eq!(case.pattern, ClockTankCoursePattern::TankRange);
            sample_cells[cell_of(case)] += 1;
        }
        assert!(
            sample_cells.iter().all(|&c| c >= 1),
            "every T1 robust sample must hit all 4 range cells: sample={sample} cells={sample_cells:?}"
        );
    }

    let mut review_cells = [0usize; 4];
    for generation in 1..=4u64 {
        let t2 = creature_task::curriculum_training_cases(
            cfg.task,
            1,
            generation,
            2,
            cfg.cases_per_generation,
        )
        .unwrap();
        let CreatureCase::ClockTank(review) = t2[4][0] else {
            panic!()
        };
        assert_eq!(review.pattern, ClockTankCoursePattern::TankRange);
        review_cells[cell_of(review)] += 1;
    }
    assert_eq!(review_cells, [1, 1, 1, 1]);
}

#[test]
fn clock_tank_curriculum_runs_resumes_validates_replays_and_analyzes() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().to_path_buf();
    let config = TrainerConfig {
        population: 4,
        tournament: 2,
        islands: 2,
        generations: 2,
        cases_per_generation: 1,
        workers: 2,
        ..TrainerConfig::clock_tank()
    };
    assert_eq!(config.task, CreatureTask::ClockTank);
    let mut job = Trainer::new(config, dir.clone()).unwrap();
    let g1 = job.run_generation().unwrap();
    assert_eq!(g1.config.task, CreatureTask::ClockTank);
    for side in g1.behavior.unwrap().tank.unwrap() {
        assert_eq!(side.patrols + side.armed_visits, 4);
    }
    for side in g1.robust.as_ref().unwrap().tank.unwrap() {
        assert_eq!(side.patrols + side.armed_visits, 1);
    }
    assert!(g1.best.behavior.unwrap().tank.is_some());
    assert_eq!(g1.curriculum_tier, Some(0));
    assert_eq!(
        g1.best.case.pattern(),
        CoursePattern::ClockTank(engine_common::ClockTankCoursePattern::TankPatrol)
    );
    assert!(
        !g1.best.tank_controls.is_empty()
            && g1.best.controls.is_empty()
            && g1.best.crow_controls.is_empty(),
        "tank replay must store tank_controls_v1 trace"
    );
    g1.best.validate_replay().unwrap();
    drop(job);

    let mut resumed = Trainer::resume(dir.clone()).unwrap();
    let g2 = resumed.run_generation().unwrap();
    assert_eq!(g2.generation, 2);
    assert_eq!(g2.config.task, CreatureTask::ClockTank);
    g2.best.validate_replay().unwrap();
    drop(resumed);

    let report = crate::duck_analysis::analyze_runs(
        std::slice::from_ref(&dir),
        &crate::duck_analysis::AnalysisConfig {
            suite: crate::duck_analysis::AnalysisSuite::Auto,
            seed: 9,
            cases_per_pattern: 1,
            population_sample: 2,
            archive_points: 2,
            untrained_count: 1,
            probe_observations: 12,
            include_lesions: true,
        },
        None,
    )
    .unwrap();
    assert_eq!(report.recipe, creature_task::CLOCK_TANK_RECIPE);
    assert_eq!(report.scripted.exit_rate, 1.0);
    assert_eq!(report.runs[0].tier_ladder.len(), 6);
}

#[test]
fn clock_tank_t5_duel_runs_self_play_league_and_validates_dual_seat_replays() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().to_path_buf();
    let config = TrainerConfig {
        population: 4,
        tournament: 2,
        islands: 2,
        generations: 2,
        cases_per_generation: 2,
        workers: 2,
        auto_curriculum: false,
        case_mix: vec![CoursePattern::ClockTank(
            engine_common::ClockTankCoursePattern::TankDuel,
        )],
        ..TrainerConfig::clock_tank()
    };
    let mut job = Trainer::new(config, dir.clone()).unwrap();
    let g1 = job.run_generation().unwrap();
    // Slot 0 of a 2-slot T5 TankDuel batch runs cross-island neural self-play
    // while slot 1 stays a stationary CPU anchor; `current` samples case 0.
    assert!(
        g1.current.is_tank_dual_seat(),
        "T5 TankDuel case 0 must record dual-seat enemy_tank_controls"
    );
    assert_eq!(
        g1.current.enemy_tank_controls.len(),
        g1.current.tank_controls.len()
    );
    g1.current.validate_replay().unwrap();
    g1.best.validate_replay().unwrap();

    let g2 = job.run_generation().unwrap();
    assert!(g2.current.is_tank_dual_seat());
    g2.current.validate_replay().unwrap();
    g2.best.validate_replay().unwrap();

    // Direct run_model_against_tank determinism check.
    let g_a =
        C3Genome::random_for_binding(101, 0, engine_common::brain_controls::BrainBinding::tank());
    let g_b =
        C3Genome::random_for_binding(202, 0, engine_common::brain_controls::BrainBinding::tank());
    let case = g1.current.case;
    let v1 = duck_recipe::run_model_against_tank(case, &g_a, &g_b, true).unwrap();
    let v2 = duck_recipe::run_model_against_tank(case, &g_a, &g_b, true).unwrap();
    assert!(v1.is_tank_dual_seat());
    assert!(!v1.behavior.unwrap().tank.unwrap().patrol);
    assert_eq!(v1.behavior, v2.behavior);
    for side in g1.behavior.unwrap().tank.unwrap() {
        assert_eq!((side.patrols, side.armed_visits), (0, 8));
    }
    assert_eq!(v1.progress, v2.progress);
    assert_eq!(v1.tank_controls, v2.tank_controls);
    assert_eq!(v1.enemy_tank_controls, v2.enemy_tank_controls);
    v1.validate_replay().unwrap();
}

#[test]
fn generations_can_be_extended_after_completion_and_seeded_into_a_new_run() {
    let dir = tempfile::tempdir().unwrap();
    let run_dir = dir.path().join("run-src");
    let mut cfg = small(4, 1);
    cfg.auto_curriculum = true;
    cfg.case_mix = vec![CoursePattern::ClockDuck(ClockDuckCoursePattern::Overhangs)];
    let mut job = Trainer::new(cfg, run_dir.clone()).unwrap();
    let g1 = job.run_generation().unwrap();
    assert_eq!(g1.generation, 1);
    assert_eq!(job.completed(), 1);
    assert_eq!(job.effective_generations(), 1);
    drop(job);

    // Editing sigma without raising `generations` on a completed run still returns NoFutureGeneration.
    assert_eq!(
        Trainer::try_modify_edit(&run_dir, |c| {
            c.sigma = 0.2;
            Ok(())
        })
        .unwrap(),
        EditOutcome::NoFutureGeneration
    );
    // Lowering `generations` below completed fails validation.
    assert!(
        Trainer::try_modify_edit(&run_dir, |c| {
            c.generations = 0;
            Ok(())
        })
        .is_err()
    );
    // Raising `generations` past completed schedules generation 2 and allows resume to continue.
    assert_eq!(
        Trainer::try_modify_edit(&run_dir, |c| {
            c.generations = 2;
            Ok(())
        })
        .unwrap(),
        EditOutcome::Scheduled(2)
    );
    let mut resumed = Trainer::resume(run_dir.clone()).unwrap();
    assert_eq!(resumed.effective_generations(), 2);
    let g2 = resumed.run_generation().unwrap();
    assert_eq!(g2.generation, 2);
    assert_eq!(g2.config.generations, 2);
    drop(resumed);

    // Seed a new run from the source run's population (carrying over its Tier 1 curriculum).
    let pop_seed = Trainer::load_seed_from_run(&run_dir, RunSeedMode::Population, 4).unwrap();
    assert_eq!(pop_seed.genomes.len(), 4);
    assert_eq!(pop_seed.source_tier, Some(1));
    let mut next_cfg = small(4, 25_000);
    next_cfg.auto_curriculum = true;
    next_cfg.case_mix = vec![CoursePattern::ClockDuck(ClockDuckCoursePattern::Steps)];
    Trainer::apply_run_seed_tier(&mut next_cfg, &pop_seed, RunSeedMode::Population);
    assert_eq!(
        next_cfg.case_mix,
        vec![CoursePattern::ClockDuck(ClockDuckCoursePattern::Overhangs)]
    );
    let seeded_dir = dir.path().join("run-seeded-pop");
    let seeded = Trainer::seeded(next_cfg, seeded_dir, pop_seed.genomes.clone()).unwrap();
    assert_eq!(seeded.config().generations, 25_000);
    drop(seeded);

    // Seed a new run from just the source champion.
    let champ_seed = Trainer::load_seed_from_run(&run_dir, RunSeedMode::Champion, 4).unwrap();
    assert_eq!(champ_seed.genomes.len(), 1);
    assert_eq!(
        champ_seed.genomes[0].id(),
        Trainer::read_champion(&run_dir).unwrap().id()
    );
}

#[test]
fn nes_and_unit_arms_breed_persist_prune_and_resume_deterministically() {
    let strip_timing = |s: &GenerationSummary| {
        let mut s = s.clone();
        s.elapsed_seconds = 0.0;
        s.episodes_per_second = 0.0;
        s
    };
    let dir_continuous = tempfile::tempdir().unwrap();
    let dir_resumed = tempfile::tempdir().unwrap();
    // 64 genomes across 2 islands allocates 4 NES slots per island at uniform 8-arm shares:
    // gen 2 breeds 2 mirrored pairs per island -> populated gradients & paths,
    // gen 3..4 exercise BOTH consensus + evolution-path proposals AND fresh pairs.
    let mut cfg = small(64, 4);
    cfg.adaptive_mutation = true;
    cfg.islands = 2;
    cfg.workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));

    let mut continuous = Trainer::new(cfg.clone(), dir_continuous.path().into()).unwrap();
    let mut split = Trainer::new(cfg.clone(), dir_resumed.path().into()).unwrap();
    for g in 1..=2 {
        let a = continuous.run_generation().unwrap();
        let b = split.run_generation().unwrap();
        assert_eq!(
            strip_timing(a.summary()),
            strip_timing(b.summary()),
            "gen {g} mismatch before split"
        );
    }
    let ms2 = split.latest().unwrap().mutation_stats.as_ref().unwrap();
    assert_eq!(ms2.arms.len(), MutationArm::COUNT);
    assert!(
        ms2.arms[MutationArm::Nes.index()].children >= 6,
        "{:?}",
        ms2.arms
    );
    assert!(
        ms2.arms[MutationArm::Unit.index()].children >= 4,
        "{:?}",
        ms2.arms
    );
    // Both islands must have populated NES gradients & evolution paths saved to disk.
    let dim = split.population[0].parameter_count();
    assert_eq!(split.nes.islands.len(), 2);
    assert!(
        split
            .nes
            .islands
            .iter()
            .all(|isl| isl.last_grad.len() == dim && isl.path.len() == dim),
        "expected populated NES vectors on both islands at gen 2"
    );
    let nes_path_2 = dir_resumed.path().join("nes/2.bin");
    assert!(nes_path_2.exists());
    assert!(!dir_resumed.path().join("nes/1.bin").exists());
    assert_eq!(
        fs::read(&nes_path_2).unwrap(),
        fs::read(dir_continuous.path().join("nes/2.bin")).unwrap()
    );
    drop(split);

    // Malformed NES vector dimensions must be rejected during resume, not on the next generation.
    let dir_bad = tempfile::tempdir().unwrap();
    let mut bad_trainer = Trainer::new(small(14, 2), dir_bad.path().into()).unwrap();
    bad_trainer.run_generation().unwrap();
    drop(bad_trainer);
    let mut bad_nes = selection::NesState::default();
    bad_nes.update_island(0, Some(vec![1.0, 0.0, 0.0, 0.0]));
    fs::write(dir_bad.path().join("nes/1.bin"), bad_nes.to_bytes()).unwrap();
    assert!(Trainer::resume(dir_bad.path().into()).is_err());

    // Resume must restore the exact per-island NES gradient + evolution path bit-for-bit
    // and breed identical offspring IDs on subsequent generations.
    let mut resumed = Trainer::resume(dir_resumed.path().into()).unwrap();
    assert_eq!(continuous.nes, resumed.nes);
    for g in 3..=4 {
        let a = continuous.run_generation().unwrap();
        let b = resumed.run_generation().unwrap();
        assert_eq!(
            strip_timing(a.summary()),
            strip_timing(b.summary()),
            "gen {g} diverged after NES resume"
        );
        assert_eq!(continuous.nes, resumed.nes, "gen {g} NES state diverged");
        let ids_a: Vec<&str> = continuous.population.iter().map(|g| g.id()).collect();
        let ids_b: Vec<&str> = resumed.population.iter().map(|g| g.id()).collect();
        assert_eq!(ids_a, ids_b, "gen {g} survivor IDs diverged after resume");
    }
    assert!(dir_resumed.path().join("nes/4.bin").exists());
    assert!(!dir_resumed.path().join("nes/3.bin").exists());
}

#[test]
fn live_edits_reset_nes_before_breeding_and_zero_mutation_preserves_parents() {
    // 1. All-zero mutation budget must preserve every parent unchanged across all 8 arms (incl. Micro/Head/Unit/NES).
    let dir_zero = tempfile::tempdir().unwrap();
    let mut zcfg = small(14, 2);
    zcfg.adaptive_mutation = true;
    zcfg.perturbations = 0;
    zcfg.resets = 0;
    zcfg.sigma = 0.0;
    zcfg.workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
    let mut ztrainer = Trainer::new(zcfg.clone(), dir_zero.path().into()).unwrap();
    ztrainer.run_generation().unwrap();
    let gen1_ids: std::collections::BTreeSet<String> = ztrainer
        .population
        .iter()
        .map(|g| g.id().to_owned())
        .collect();
    let empty_nes = selection::NesState::default();
    for (pert, resets, sigma) in [(0, 0, 0.0), (0, 0, 0.05), (200, 0, 0.0)] {
        let mut check_cfg = zcfg.clone();
        check_cfg.perturbations = pert;
        check_cfg.resets = resets;
        check_cfg.sigma = sigma;
        let plan = ztrainer.breed(&check_cfg, 2, &empty_nes).unwrap();
        for (c_idx, meta) in plan.children.iter().enumerate() {
            let parent_id = plan.population[meta.parent_slot].id();
            let child_id = plan.population[plan.first_child + c_idx].id();
            assert_eq!(
                child_id, parent_id,
                "zero-effect budget ({pert},{resets},{sigma}) arm {:?} altered child {c_idx}",
                meta.arm
            );
        }
    }
    // Reset-only mutation (`perturbations = 0, resets = 1, sigma = 0.05`) must
    // mutate every arm's offspring (including decay-exempt `Micro`) rather than
    // cloning parents unchanged.
    {
        let mut reset_cfg = zcfg.clone();
        reset_cfg.perturbations = 0;
        reset_cfg.resets = 1;
        reset_cfg.sigma = 0.05;
        let plan = ztrainer.breed(&reset_cfg, 2, &empty_nes).unwrap();
        let mut saw_micro = false;
        for (c_idx, meta) in plan.children.iter().enumerate() {
            if meta.arm == MutationArm::Micro {
                saw_micro = true;
            }
            let parent_id = plan.population[meta.parent_slot].id();
            let child_id = plan.population[plan.first_child + c_idx].id();
            assert_ne!(
                child_id, parent_id,
                "reset-only budget (0,1,0.05) arm {:?} cloned parent unchanged on child {c_idx}",
                meta.arm
            );
        }
        assert!(saw_micro, "expected at least one Micro child in breed plan");
    }
    ztrainer.run_generation().unwrap();
    for g in &ztrainer.population {
        assert!(gen1_ids.contains(g.id()));
    }

    // 2. Live edits to island count (2 -> 4) or evaluation mix (Parkour -> Platforms)
    // must NOT apply stale NES state from the old partition/course during breeding,
    // while still accumulating fresh gradients from the new generation's mirrored pairs.
    let dir_edit = tempfile::tempdir().unwrap();
    let mut cfg = small(64, 5);
    cfg.adaptive_mutation = true;
    cfg.islands = 2;
    cfg.workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let mut trainer = Trainer::new(cfg.clone(), dir_edit.path().into()).unwrap();
    trainer.run_generation().unwrap();
    trainer.run_generation().unwrap();
    assert_eq!(trainer.nes.islands.len(), 2);
    let dim = trainer.population[0].parameter_count();
    let prev_grad_0 = trainer.nes.islands[0].last_grad.clone();
    assert_eq!(prev_grad_0.len(), dim);

    // Edit islands 2 -> 1 before gen 3 (8 NES slots on island 0, so stale NES state WOULD
    // breed momentum proposals if not cleared): verify the stale plan differs, then verify
    // `run_generation` matches a control run whose NES state was explicitly cleared.
    let dir_ctrl = tempfile::tempdir().unwrap();
    let mut ctrl = Trainer::new(cfg.clone(), dir_ctrl.path().into()).unwrap();
    ctrl.run_generation().unwrap();
    ctrl.run_generation().unwrap();
    ctrl.nes.reset();

    let mut edit_isl = cfg.clone();
    edit_isl.islands = 1;
    let stale_plan = trainer.breed(&edit_isl, 3, &trainer.nes).unwrap();
    let clean_plan = trainer.breed(&edit_isl, 3, &empty_nes).unwrap();
    let stale_ids: Vec<&str> = stale_plan.population[stale_plan.first_child..]
        .iter()
        .map(|g| g.id())
        .collect();
    let clean_ids: Vec<&str> = clean_plan.population[clean_plan.first_child..]
        .iter()
        .map(|g| g.id())
        .collect();
    assert_ne!(
        stale_ids, clean_ids,
        "fixture must allocate enough NES slots for stale momentum to alter offspring"
    );

    trainer.queue_edit(edit_isl.clone()).unwrap();
    ctrl.queue_edit(edit_isl.clone()).unwrap();
    trainer.run_generation().unwrap();
    ctrl.run_generation().unwrap();
    assert_eq!(trainer.nes.islands.len(), 1);
    assert_eq!(trainer.nes, ctrl.nes);
    assert_eq!(
        trainer
            .population
            .iter()
            .map(|g| g.id())
            .collect::<Vec<_>>(),
        ctrl.population.iter().map(|g| g.id()).collect::<Vec<_>>(),
        "stale 2-island NES momentum leaked into 1-island breeding"
    );

    // Edit course mix Parkour -> Platforms with islands unchanged (1 island, >= 8 NES slots)
    // before gen 4: verify stale state would alter offspring, then confirm cleared-NES match
    // while retaining the fresh Platforms gradients computed during gen 4.
    ctrl.nes.reset();
    let mut edit_mix = edit_isl.clone();
    edit_mix.case_mix = vec![duck_pat(ClockDuckCoursePattern::Platforms)];
    let stale_mix = trainer.breed(&edit_mix, 4, &trainer.nes).unwrap();
    let clean_mix = trainer.breed(&edit_mix, 4, &empty_nes).unwrap();
    assert_ne!(
        stale_mix.population[stale_mix.first_child..]
            .iter()
            .map(|g| g.id())
            .collect::<Vec<_>>(),
        clean_mix.population[clean_mix.first_child..]
            .iter()
            .map(|g| g.id())
            .collect::<Vec<_>>(),
        "course-edit fixture must consume NES momentum when not reset"
    );
    trainer.queue_edit(edit_mix.clone()).unwrap();
    ctrl.queue_edit(edit_mix).unwrap();
    trainer.run_generation().unwrap();
    ctrl.run_generation().unwrap();
    assert_eq!(trainer.nes.islands.len(), 1);
    assert_eq!(trainer.nes, ctrl.nes);
    assert_eq!(
        trainer
            .population
            .iter()
            .map(|g| g.id())
            .collect::<Vec<_>>(),
        ctrl.population.iter().map(|g| g.id()).collect::<Vec<_>>(),
        "stale Parkour NES momentum leaked into Platforms breeding"
    );
    // Fresh Platforms mirrored pairs evaluated in gen 4 must populate NES (not be discarded).
    assert!(
        trainer
            .nes
            .islands
            .iter()
            .all(|isl| isl.last_grad.len() == dim && isl.path.len() == dim),
        "expected fresh Platforms NES gradients to be retained after eval-change edit"
    );
}

#[test]
fn spacewars_ship_curriculum_runs_resumes_and_analyzes_six_action_genomes() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().to_path_buf();
    let config = TrainerConfig {
        population: 4,
        tournament: 2,
        islands: 2,
        generations: 2,
        cases_per_generation: 1,
        workers: 2,
        ..TrainerConfig::spacewars_ship()
    };
    assert_eq!(config.task, CreatureTask::SpacewarsShip);
    let mut job = Trainer::new(config, dir.clone()).unwrap();
    let g1 = job.run_generation().unwrap();
    assert_eq!(g1.config.task, CreatureTask::SpacewarsShip);
    assert_eq!(g1.curriculum_tier, Some(0));
    assert_eq!(
        g1.best.case.pattern(),
        CoursePattern::SpacewarsShip(engine_common::SpacewarsShipCoursePattern::ShipFlight)
    );
    assert!(
        !g1.best.ship_controls.is_empty()
            && g1.best.controls.is_empty()
            && g1.best.tank_controls.is_empty(),
        "ship replay must store ship_controls_v1 trace"
    );
    g1.best.validate_replay().unwrap();
    drop(job);

    let mut resumed = Trainer::resume(dir.clone()).unwrap();
    let g2 = resumed.run_generation().unwrap();
    assert_eq!(g2.generation, 2);
    assert_eq!(g2.config.task, CreatureTask::SpacewarsShip);
    g2.best.validate_replay().unwrap();
    drop(resumed);

    let report = crate::duck_analysis::analyze_runs(
        std::slice::from_ref(&dir),
        &crate::duck_analysis::AnalysisConfig {
            suite: crate::duck_analysis::AnalysisSuite::Auto,
            seed: 13,
            cases_per_pattern: 1,
            population_sample: 2,
            archive_points: 2,
            untrained_count: 1,
            probe_observations: 12,
            include_lesions: true,
        },
        None,
    )
    .unwrap();
    assert_eq!(report.recipe, creature_task::SPACEWARS_SHIP_RECIPE);
    assert_eq!(report.runs[0].tier_ladder.len(), 5);
}

#[test]
fn spacewars_ship_preset_uses_six_pairs_and_v5_v2_contract() {
    let preset = TrainerConfig::spacewars_ship();
    assert_eq!(preset.cases_per_generation, 6);
    assert_eq!(preset.task, CreatureTask::SpacewarsShip);
    let contract = store::Contract::for_task(preset.task);
    let json = serde_json::to_string(&contract).unwrap();
    assert!(
        json.contains("\"spacewars_ship_v5\"") && json.contains("\"ship_polar_v2\""),
        "ship preset contract must carry literal v5 recipe and v2 senses: {json}"
    );
}

#[test]
fn spacewars_ship_t4_dogfight_runs_self_play_league_and_validates_dual_seat_replays() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().to_path_buf();
    let config = TrainerConfig {
        population: 4,
        tournament: 2,
        islands: 2,
        generations: 2,
        cases_per_generation: 2,
        workers: 2,
        auto_curriculum: false,
        case_mix: vec![CoursePattern::SpacewarsShip(
            engine_common::SpacewarsShipCoursePattern::ShipDogfight,
        )],
        ..TrainerConfig::spacewars_ship()
    };
    let mut job = Trainer::new(config, dir.clone()).unwrap();
    let g1 = job.run_generation().unwrap();
    assert!(
        g1.current.is_ship_dual_seat(),
        "T4 ShipDogfight case 0 must record dual-seat enemy_ship_controls"
    );
    assert_eq!(
        g1.current.enemy_ship_controls.len(),
        g1.current.ship_controls.len()
    );
    g1.current.validate_replay().unwrap();
    g1.best.validate_replay().unwrap();

    let g2 = job.run_generation().unwrap();
    assert!(g2.current.is_ship_dual_seat());
    g2.current.validate_replay().unwrap();
    g2.best.validate_replay().unwrap();
}

#[test]
fn curriculum_primary_review_split_and_graduation_threshold_require_both_primary_and_review() {
    use crate::duck_recipe::ScorePair;

    let make = |primary_exits, review_exits| Fitness {
        worse: Score {
            exits: primary_exits,
            ..Default::default()
        },
        better: Score {
            exits: primary_exits,
            ..Default::default()
        },
        review: Some(ScorePair {
            worse: Score {
                exits: review_exits,
                ..Default::default()
            },
            better: Score {
                exits: review_exits,
                ..Default::default()
            },
        }),
    };

    // Tier 3 Ship with 4 cases: 3 primary + 1 review -> requires 3/3 primary AND 1/1 review.
    assert!(!meets_curriculum_grad_threshold(
        make(3, 0),
        CreatureTask::SpacewarsShip,
        3,
        4
    ));
    assert!(!meets_curriculum_grad_threshold(
        make(2, 1),
        CreatureTask::SpacewarsShip,
        3,
        4
    ));
    assert!(meets_curriculum_grad_threshold(
        make(3, 1),
        CreatureTask::SpacewarsShip,
        3,
        4
    ));

    // Tier 2 Bubble Bobble (multi-room) with 8 cases: 6 primary + 2 review -> 5/6 primary AND >=1/2 review.
    assert!(!meets_curriculum_grad_threshold(
        make(5, 0),
        CreatureTask::NesBubbleBobble,
        2,
        8
    ));
    assert!(!meets_curriculum_grad_threshold(
        make(4, 2),
        CreatureTask::NesBubbleBobble,
        2,
        8
    ));
    assert!(meets_curriculum_grad_threshold(
        make(5, 1),
        CreatureTask::NesBubbleBobble,
        2,
        8
    ));

    // Single-stage NES tiers cap redundant repeats while multi-stage tiers keep full configured count.
    assert_eq!(
        creature_task::effective_curriculum_cases(CreatureTask::NesContra, 0, 6),
        2
    );
    assert_eq!(
        creature_task::effective_curriculum_cases(CreatureTask::NesContra, 1, 6),
        3
    );
    assert_eq!(
        creature_task::effective_curriculum_cases(CreatureTask::NesContra, 8, 6),
        6
    );
    assert_eq!(
        creature_task::effective_curriculum_cases(CreatureTask::NesSmb, 0, 6),
        2
    );
    assert_eq!(
        creature_task::effective_curriculum_cases(CreatureTask::NesSmb, 1, 6),
        3
    );
    assert_eq!(
        creature_task::effective_curriculum_cases(CreatureTask::NesSmb, 5, 6),
        6
    );
    assert_eq!(
        creature_task::effective_curriculum_cases(CreatureTask::NesSmb2, 0, 6),
        3
    );
    assert_eq!(
        creature_task::effective_curriculum_cases(CreatureTask::NesSmb2, 1, 6),
        4
    );
    assert_eq!(
        creature_task::effective_curriculum_cases(CreatureTask::NesSmb2, 4, 6),
        6
    );
    assert_eq!(
        creature_task::effective_curriculum_cases(CreatureTask::NesBubbleBobble, 0, 6),
        2
    );
    assert_eq!(
        creature_task::effective_curriculum_cases(CreatureTask::NesBubbleBobble, 2, 6),
        6
    );
    // Contra T1 (single-stage, configured 6 -> 3 effective = 2 primary + 1 review): needs 2/2 primary + 1/1 review.
    assert!(!meets_curriculum_grad_threshold(
        make(2, 0),
        CreatureTask::NesContra,
        1,
        6
    ));
    assert!(meets_curriculum_grad_threshold(
        make(2, 1),
        CreatureTask::NesContra,
        1,
        6
    ));

    // Tier 0 Ship has no review slots -> primary exits alone decide.
    let t0 = Fitness {
        worse: Score {
            exits: 3,
            ..Default::default()
        },
        better: Score {
            exits: 3,
            ..Default::default()
        },
        review: None,
    };
    assert!(meets_curriculum_grad_threshold(
        t0,
        CreatureTask::SpacewarsShip,
        0,
        4
    ));

    // Wild island index protects the final island whenever >= 2 islands exist.
    assert_eq!(wild_island(1), None);
    assert_eq!(wild_island(2), Some(1));
    assert_eq!(wild_island(4), Some(3));
}

#[test]
fn spacewars_ship_curriculum_balances_touchdown_liftoff_and_review_parity() {
    use engine_common::SpacewarsShipCoursePattern as P;

    for generation in 0..6u64 {
        let mut liftoff_subtypes = Vec::new();
        let mut review_parities = Vec::new();
        for sample in 0..3usize {
            let batch = creature_task::curriculum_robust_cases(
                CreatureTask::SpacewarsShip,
                42,
                generation,
                sample,
                2,
                4,
            )
            .unwrap();
            assert_eq!(batch.len(), 4);
            let primary = &batch[..3];
            assert!(
                primary
                    .iter()
                    .all(|pair| pair[0].pattern() == CoursePattern::SpacewarsShip(P::ShipLanding))
            );
            let touchdowns = primary
                .iter()
                .filter(|pair| pair[0].seed() % 2 == 0)
                .count();
            let liftoffs = primary
                .iter()
                .filter(|pair| pair[0].seed() % 2 == 1)
                .count();
            assert_eq!(
                touchdowns, 2,
                "T2 3-primary batch must include 2 touchdowns"
            );
            assert_eq!(liftoffs, 1, "T2 3-primary batch must include 1 lift-off");
            let odd_seed = primary.iter().find(|pair| pair[0].seed() % 2 == 1).unwrap()[0].seed();
            liftoff_subtypes.push((odd_seed >> 1) & 1);
            review_parities.push(batch[3][0].seed() & 1);
        }
        assert!(
            liftoff_subtypes.contains(&0) && liftoff_subtypes.contains(&1),
            "3 robust samples must cover both grounded-pad and tilted lift-off subtypes (gen {generation}: {liftoff_subtypes:?})"
        );
        assert!(
            review_parities.contains(&0) && review_parities.contains(&1),
            "3 robust samples must cover both review parities (gen {generation}: {review_parities:?})"
        );
    }

    let grad =
        creature_task::curriculum_graduation_cases(CreatureTask::SpacewarsShip, 42, 10, 2, 8)
            .unwrap();
    let touchdowns = grad.iter().filter(|pair| pair[0].seed() % 2 == 0).count();
    let grounded = grad
        .iter()
        .filter(|pair| pair[0].seed() % 2 == 1 && (pair[0].seed() >> 1) % 2 == 0)
        .count();
    let tilted = grad
        .iter()
        .filter(|pair| pair[0].seed() % 2 == 1 && (pair[0].seed() >> 1) % 2 == 1)
        .count();
    assert_eq!((touchdowns, grounded, tilted), (4, 2, 2));

    // B1 regression: singleton primary batches (count=1 and count=2 at T2) must
    // cycle through touchdowns, grounded takeoffs, and tilted recoveries across
    // 4 consecutive generations and robust samples.
    for count in [1usize, 2] {
        let mut td = 0usize;
        let mut gr = 0usize;
        let mut ti = 0usize;
        for generation in 0..4u64 {
            let batch = creature_task::curriculum_training_cases(
                CreatureTask::SpacewarsShip,
                42,
                generation,
                2,
                count,
            )
            .unwrap();
            let s = batch[0][0].seed();
            if s % 2 == 0 {
                td += 1;
            } else if (s >> 1) % 2 == 0 {
                gr += 1;
            } else {
                ti += 1;
            }
        }
        assert_eq!(
            (td, gr, ti),
            (2, 1, 1),
            "singleton T2 batch (count={count}) must visit 2 touchdowns, 1 grounded, 1 tilted in 4 gens"
        );
    }

    // B2 regression: multi-review batches (count=6, 8, 12) must not pin fixed
    // previous-tier review slots to one parity or exclude grounded takeoff.
    for count in [6usize, 8, 12] {
        // T3 reviewing T2 (tier-1 slot): must exercise touchdown, grounded, and tilted.
        let mut t2_td = 0usize;
        let mut t2_gr = 0usize;
        let mut t2_ti = 0usize;
        let primary_t3 = creature_task::curriculum_primary_slots(3, count);
        for generation in 0..8u64 {
            for sample in 0..3usize {
                let batch = creature_task::curriculum_robust_cases(
                    CreatureTask::SpacewarsShip,
                    42,
                    generation,
                    sample,
                    3,
                    count,
                )
                .unwrap();
                for pair in &batch[primary_t3..] {
                    if pair[0].pattern() == CoursePattern::SpacewarsShip(P::ShipLanding) {
                        let s = pair[0].seed();
                        if s % 2 == 0 {
                            t2_td += 1;
                        } else if (s >> 1) % 2 == 0 {
                            t2_gr += 1;
                        } else {
                            t2_ti += 1;
                        }
                    }
                }
            }
        }
        assert!(
            t2_td > 0 && t2_gr > 0 && t2_ti > 0,
            "T3 review (count={count}) must exercise T2 touchdowns, grounded takeoffs, and tilted recoveries (got td={t2_td} gr={t2_gr} ti={t2_ti})"
        );

        // T4 reviewing T3 (tier-1 slot): must exercise both hover (even) and weave (odd).
        let mut t3_even = 0usize;
        let mut t3_odd = 0usize;
        let primary_t4 = creature_task::curriculum_primary_slots(4, count);
        for generation in 0..4u64 {
            let batch = creature_task::curriculum_training_cases(
                CreatureTask::SpacewarsShip,
                42,
                generation,
                4,
                count,
            )
            .unwrap();
            for pair in &batch[primary_t4..] {
                if pair[0].pattern() == CoursePattern::SpacewarsShip(P::ShipGunnery) {
                    if pair[0].seed() % 2 == 0 {
                        t3_even += 1;
                    } else {
                        t3_odd += 1;
                    }
                }
            }
        }
        assert!(
            t3_even > 0 && t3_odd > 0,
            "T4 review (count={count}) must exercise both T3 hover and weave targets (got {t3_even}/{t3_odd})"
        );

        // T2 reviewing T0: must exercise both stationary (even) and moving (odd).
        let mut t0_even = 0usize;
        let mut t0_odd = 0usize;
        let primary_t2 = creature_task::curriculum_primary_slots(2, count);
        for generation in 0..8u64 {
            let batch = creature_task::curriculum_training_cases(
                CreatureTask::SpacewarsShip,
                42,
                generation,
                2,
                count,
            )
            .unwrap();
            for pair in &batch[primary_t2..] {
                if pair[0].pattern() == CoursePattern::SpacewarsShip(P::ShipFlight) {
                    if pair[0].seed() % 2 == 0 {
                        t0_even += 1;
                    } else {
                        t0_odd += 1;
                    }
                }
            }
        }
        assert!(
            t0_even > 0 && t0_odd > 0,
            "T2 review (count={count}) must exercise both T0 stationary and moving targets (got {t0_even}/{t0_odd})"
        );
    }

    // Mixed-pattern qualification balances parity/subtype within each chosen pattern.
    let all_patterns: Vec<CoursePattern> = P::ALL
        .into_iter()
        .map(CoursePattern::SpacewarsShip)
        .collect();
    let qual =
        creature_task::qualification_cases(CreatureTask::SpacewarsShip, 236, 8, &all_patterns);
    let qual_t2: Vec<u64> = qual
        .iter()
        .filter(|pair| pair[0].pattern() == CoursePattern::SpacewarsShip(P::ShipLanding))
        .map(|pair| pair[0].seed())
        .collect();
    assert_eq!(qual_t2.len(), 4);
    let q_td = qual_t2.iter().filter(|&&s| s % 2 == 0).count();
    let q_gr = qual_t2
        .iter()
        .filter(|&&s| s % 2 == 1 && (s >> 1) % 2 == 0)
        .count();
    let q_ti = qual_t2
        .iter()
        .filter(|&&s| s % 2 == 1 && (s >> 1) % 2 == 1)
        .count();
    assert_eq!(
        (q_td, q_gr, q_ti),
        (2, 1, 1),
        "mixed qualification T2 cases must produce a 2/1/1 split (got {qual_t2:?})"
    );
}

#[test]
fn curriculum_thresholds_fitness_order_promotes_graduating_review_retention_in_selection_and_nes() {
    let score = |exits, crossings, progress, ticks| Score {
        exits,
        crossings,
        gaps: 0,
        gap_reached: 0,
        progress,
        ticks,
    };
    let t0 = CurriculumThresholds::new(CreatureTask::ClockTank, 0, 6);
    assert_eq!(t0.fitness_order(), FitnessOrder::plain());

    let t1 = CurriculumThresholds::new(CreatureTask::ClockTank, 1, 6);
    assert_eq!((t1.primary_slots, t1.review_slots), (5, 1));
    assert_eq!((t1.primary_needed, t1.review_needed), (4, 1));
    let order = t1.fitness_order();

    // Stuck 5/5 primary + 0/1 patrol vs graduating 4/5 primary + 1/1 patrol.
    let stuck_five = duck_recipe::merged_with_review(
        [[score(5, 0, 0, 12000), score(5, 0, 0, 12000)]],
        [[score(0, 0, 3, 1500), score(0, 0, 3, 1500)]],
    );
    let grad_four = duck_recipe::merged_with_review(
        [[score(4, 0, 100, 9000), score(4, 0, 100, 9000)]],
        [[score(1, 0, 0, 2100), score(1, 0, 0, 2100)]],
    );
    let unready_three = duck_recipe::merged_with_review(
        [[score(3, 0, 100, 7000), score(3, 0, 100, 7000)]],
        [[score(1, 0, 0, 2500), score(1, 0, 0, 2500)]],
    );

    // Selection ranks graduating 4/5+1/1 ahead of stuck 5/5+0/1, and both ahead of 3/5+1/1.
    let ranked = selection::rank(&[stuck_five, unready_three, grad_four], 3, order);
    assert_eq!(ranked, [2, 0, 1]);

    // Rank-NES points toward the graduating review-retaining probe instead of
    // pushing back toward 5/5 + 0/1.
    let eps = [1.0_f32, 0.0, 0.0, 0.0];
    let grad = selection::rank_nes_gradient(&[(grad_four, stuck_five, &eps)], order)
        .expect("non-tied NES gradient");
    assert!(grad[0] > 0.0, "NES must point toward grad_four: {grad:?}");

    // Phase tracker counts graduating 4/5+1/1 as an improvement over stuck 5/5+0/1.
    let mut phase = selection::PhaseTracker::default();
    phase.update(Some(stuck_five), order);
    for _ in 0..5 {
        phase.update(None, order);
    }
    assert_eq!(phase.phase(), Phase::Plateau);
    phase.update(Some(grad_four), order);
    assert_eq!(phase.phase(), Phase::Recovery);

    // All auto-curriculum tasks with review slots use graduation-aligned review
    // ranking on T1+, while T0, non-curriculum runs (`None`), and single-case
    // runs (zero review slots) retain plain Fitness::cmp ordering.
    for task in [
        CreatureTask::ClockTank,
        CreatureTask::NesSmbGym,
        CreatureTask::ClockDuck,
        CreatureTask::SpacewarsShip,
        CreatureTask::NesSmb2,
        CreatureTask::Spaceling,
    ] {
        assert_eq!(
            fitness_order(task, None, 6),
            FitnessOrder::plain(),
            "{task:?} non-curriculum must retain plain FitnessOrder"
        );
        assert_eq!(
            fitness_order(task, Some(0), 6),
            FitnessOrder::plain(),
            "{task:?} T0 (no review slots) must retain plain FitnessOrder"
        );
        assert_eq!(
            fitness_order(task, Some(1), 1),
            FitnessOrder::plain(),
            "{task:?} 1-case run (no review slots) must retain plain FitnessOrder"
        );
        assert_eq!(
            fitness_order(task, Some(1), 6),
            CurriculumThresholds::new(task, 1, 6).fitness_order(),
            "{task:?} T1 with review slots must use graduation-aligned FitnessOrder"
        );
    }
    assert_eq!(fitness_order(CreatureTask::ClockTank, Some(1), 6), order);

    // Mixed-band 3-sample robust median: under plain ordering, A(3/5+1/1) < B(4/5+1/1) < C(5/5+0/1)
    // picks B, whereas under T1 ClockTank ordering, A(Band 0) < C(Band 1) < B(Band 2) picks C.
    let samples = [unready_three, grad_four, stuck_five];
    assert_eq!(
        selection::median(&samples, FitnessOrder::plain()),
        grad_four
    );
    assert_eq!(selection::median(&samples, order), stuck_five);

    // Tier boundary check (T1 -> T2): saved T1 scores (5 primary + 1 review,
    // primary_needed=4) rank 4/5+0/1 above 3/5+1/1, whereas T2 thresholds
    // (4 primary + 2 review, primary_needed=3) would invert that pair.
    let four_no_review = duck_recipe::merged_with_review(
        [[score(4, 0, 100, 9000), score(4, 0, 100, 9000)]],
        [[score(0, 0, 10, 1500), score(0, 0, 10, 1500)]],
    );
    let t1_order = fitness_order(CreatureTask::ClockTank, Some(1), 6);
    let t2_order = fitness_order(CreatureTask::ClockTank, Some(2), 6);
    assert!(t1_order.gt(&four_no_review, &unready_three));
    assert!(t2_order.gt(&unready_three, &four_no_review));

    // Direct Trainer::breed() regression across a T1 -> T2 graduation boundary:
    // saved parent fitnesses from T1 must be ordered by T1's thresholds (so
    // slot 1 = 4/5+0/1 beats slot 0 = 3/5+1/1), even after state.curriculum_tier
    // and next_config have already advanced to T2 (where slot 0 would beat slot 1).
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().to_path_buf();
    let config = TrainerConfig {
        population: 2,
        tournament: 2,
        islands: 1,
        generations: 2,
        cases_per_generation: 1,
        workers: 1,
        case_mix: vec![CoursePattern::ClockTank(
            engine_common::ClockTankCoursePattern::TankRange,
        )],
        ..TrainerConfig::clock_tank()
    };
    let mut job = Trainer::new(config, dir).unwrap();
    let _g1 = job.run_generation().unwrap();
    let latest = job.latest.as_mut().unwrap();
    latest.report.curriculum_tier = Some(1);
    latest.report.config.cases_per_generation = 6;
    job.state.curriculum_tier = Some(2);
    job.state.fitness = vec![unready_three, four_no_review];

    let next_config = TrainerConfig {
        population: 24,
        tournament: 24,
        islands: 1,
        generations: 2,
        cases_per_generation: 6,
        workers: 1,
        case_mix: vec![CoursePattern::ClockTank(
            engine_common::ClockTankCoursePattern::TankHills,
        )],
        ..TrainerConfig::clock_tank()
    };
    let plan = job
        .breed(&next_config, 2, &selection::NesState::default())
        .unwrap();
    let nes_children: Vec<_> = plan
        .children
        .iter()
        .filter(|c| c.arm == MutationArm::Nes)
        .collect();
    assert!(!nes_children.is_empty(), "expected NES children in plan");
    assert!(
        nes_children.iter().all(|c| c.parent_slot == 1),
        "NES leader across T1->T2 must use T1 prev_order (slot 1), got {:?}",
        nes_children
            .iter()
            .map(|c| c.parent_slot)
            .collect::<Vec<_>>()
    );
    let non_nes: Vec<_> = plan
        .children
        .iter()
        .filter(|c| c.arm != MutationArm::Nes)
        .collect();
    assert!(
        non_nes.iter().all(|c| c.parent_slot == 1),
        "24-way tournament across T1->T2 must pick T1 winner (slot 1), got {:?}",
        non_nes.iter().map(|c| c.parent_slot).collect::<Vec<_>>()
    );
}

#[test]
fn smb_gym_t1_ranking_promotes_opposite_door_clear_and_review_recovery() {
    let order = fitness_order(CreatureTask::NesSmbGym, Some(1), 6);
    assert_eq!(order, FitnessOrder::curriculum(4, 1));

    let make = |exits, crossings, gaps, gap_reached, progress, ticks| Score {
        exits,
        crossings,
        gaps,
        gap_reached,
        progress,
        ticks,
    };

    // Without synthetic 25% `gaps` on bidirectional geodesic rooms, a challenger
    // that clears 5/5 on the better door (with 707 milli on the worse door)
    // strictly beats a stuck 4/5+4/5 incumbent (even with 753 milli on the worse
    // door and 2 crossings on the better door).
    let stuck_incumbent = duck_recipe::merged_with_review(
        [[make(4, 0, 0, 1, 753, 8294), make(4, 2, 0, 1, 560, 9312)]],
        [[make(1, 0, 0, 0, 0, 2230), make(1, 0, 0, 0, 0, 2230)]],
    );
    let better_door_clear = duck_recipe::merged_with_review(
        [[make(4, 0, 0, 1, 707, 8274), make(5, 0, 0, 0, 0, 10500)]],
        [[make(1, 0, 0, 0, 0, 2230), make(1, 0, 0, 0, 0, 2230)]],
    );
    assert!(
        order.gt(&better_door_clear, &stuck_incumbent),
        "clearing 5/5 on the opposite door must outrank higher fractional geodesic milli on the weaker door"
    );

    // Under graduation-aligned T1 ordering, a review-retaining 4/5 + 1/1 brain
    // strictly beats a review-failing 4/5 + 0/1 (or 5/5 + 0/1) overfitter.
    let review_failing = duck_recipe::merged_with_review(
        [[make(4, 0, 0, 1, 753, 8294), make(5, 0, 0, 0, 0, 10500)]],
        [[make(0, 0, 0, 1, 275, 85), make(1, 0, 0, 0, 0, 2233)]],
    );
    assert!(
        order.gt(&stuck_incumbent, &review_failing),
        "T1 Band-2 (4/5 + 1/1) must strictly beat T1 Band-1 (5/5 + 0/1)"
    );

    // Preserves gen-1 anti-wall-hugger ordering: moving off spawn on both doors
    // (`gap_reached = 1`) still beats exiting one door while stalling on the other.
    let both_moving =
        duck_recipe::merged([[make(0, 0, 0, 1, 150, 300), make(0, 0, 0, 1, 150, 300)]]);
    let one_sided = duck_recipe::merged([[make(0, 0, 0, 0, 20, 300), make(1, 0, 0, 0, 0, 2200)]]);
    assert!(order.gt(&both_moving, &one_sided));
}

#[test]
fn stale_v5_selection_contract_checkpoint_is_rejected_on_resume() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().to_path_buf();
    let config = TrainerConfig {
        population: 2,
        tournament: 2,
        generations: 2,
        cases_per_generation: 2,
        workers: 1,
        ..TrainerConfig::curriculum_2d()
    };
    let mut job = Trainer::new(config, dir.clone()).unwrap();
    let _g1 = job.run_generation().unwrap();
    drop(job);

    // Simulate a pre-v6 checkpoint written under `islands_pinned_nes_v5` (old plain
    // ranking on non-tank tasks) and confirm both the runtime stamp rolled and
    // resume rejects it cleanly.
    let manifest_path = dir.join("checkpoint.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    assert_eq!(manifest["contract"]["selection"], "islands_pinned_nes_v6");
    assert_ne!(
        manifest["runtime"], "c3_train_v2/v1/clock-duck/996384fd91d5764f",
        "v6 selection contract must produce a distinct compatibility stamp"
    );
    manifest["contract"]["selection"] = serde_json::Value::String("islands_pinned_nes_v5".into());
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();

    let err = match Trainer::resume(dir) {
        Ok(_) => panic!("stale islands_pinned_nes_v5 checkpoint must be rejected"),
        Err(err) => err,
    };
    assert_eq!(err, "Invalid trainer checkpoint");
}

#[test]
fn smb_sim_backend_validation_and_serialization() {
    let nes_cfg = TrainerConfig::nes_smb_gym(None);
    let nes_json = serde_json::to_string(&nes_cfg).unwrap();
    assert!(
        !nes_json.contains("smb_sim"),
        "default Nes backend must omit smb_sim from JSON for wire/checkpoint stability"
    );
    assert!(nes_cfg.validate().is_ok());

    let sketch_cfg = TrainerConfig {
        smb_sim: SmbSimBackend::Sketch,
        ..TrainerConfig::nes_smb_gym(None)
    };
    let sketch_json = serde_json::to_string(&sketch_cfg).unwrap();
    assert!(sketch_json.contains("\"smb_sim\":\"sketch\""));
    assert!(sketch_cfg.validate().is_ok());

    let invalid_duck = TrainerConfig {
        smb_sim: SmbSimBackend::Sketch,
        ..TrainerConfig::default()
    };
    assert!(
        invalid_duck.validate().is_err(),
        "smb_sim=sketch must be rejected on non-nes-smb-gym tasks"
    );
}

#[test]
fn smb_gym_sketch_backend_runs_with_authentic_nes_replays_and_shortlist() {
    let rom_path = std::env::var(crate::nes_training::smb::ENV_SMB_ROM)
        .ok()
        .or_else(|| std::env::var("SPACEWARS_SMB_ROM").ok())
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .or_else(|| {
            let local = PathBuf::from("/home/oldman/.config/spacewars/roms/smb.nes");
            local.exists().then_some(local)
        });
    let Some(rom_path) = rom_path else {
        return;
    };
    let rom = crate::nes_training::smb::load_rom_path(&rom_path).unwrap();

    let root = tempfile::tempdir().unwrap();
    let dir = root.path().to_path_buf();
    let config = TrainerConfig {
        population: 8,
        islands: 2,
        tournament: 2,
        generations: 2,
        cases_per_generation: 2,
        workers: 2,
        smb_sim: SmbSimBackend::Sketch,
        ..TrainerConfig::nes_smb_gym(Some(rom_path))
    };

    let mut job = Trainer::new(config, dir.clone()).unwrap();
    let sampled_replays: Mutex<Vec<Replay>> = Mutex::new(Vec::new());
    let g1 = job
        .run_generation_with(|replay| sampled_replays.lock().unwrap().push(replay.clone()))
        .unwrap();
    let g2 = job
        .run_generation_with(|replay| sampled_replays.lock().unwrap().push(replay.clone()))
        .unwrap();
    drop(job);

    let sampled_replays = sampled_replays.into_inner().unwrap();
    assert_eq!(sampled_replays.len(), 2);
    // Resume verifies checkpoint, history, and `validate_replay()` on stored replays.
    let resumed = Trainer::resume(dir.clone()).unwrap();
    assert_eq!(resumed.completed(), 2);
    assert_eq!(resumed.config().smb_sim, SmbSimBackend::Sketch);

    // Confirm EVERY published/archived replay (`current`, `best`, `last_finished`,
    // and `on_sample`) reproduces identical decisions on real `NesEpisode` at
    // every single tick (matching `engine-client` `playback.rs` verification).
    let verify_authentic_nes_replay = |label: &str, replay: &Replay| {
        replay.validate_replay().unwrap();
        let genome = store::load_genome(&dir, &replay.genome_id).unwrap();
        let body = replay.case.body_profile();
        let mut ep = creature_task::CreatureEpisode::new_with_rom(
            replay.case,
            creature_task::EpisodeDriver::External,
            Some(Arc::clone(&rom)),
        )
        .unwrap();
        let sensor = ep.shared_sensor().unwrap();
        let mut obs = Default::default();
        let mut state = spacewars_ai::c3::C3State::default();
        let mut held = creature_task::CreatureAction::neutral_for(replay.case.task());
        for tick in 0..replay.ticks() {
            if tick.is_multiple_of(u64::from(replay.decision_ticks)) {
                if ep.controls_active() {
                    ep.observation_into(&sensor, &mut obs).unwrap();
                    let (out, n) = genome.infer_actions(&obs, &mut state).unwrap();
                    held = creature_task::CreatureAction::decode(&out[..n], &body).0;
                }
                assert_eq!(
                    replay.action_at(tick),
                    held,
                    "{label}: recomputed real-NES decision differed at tick {tick}"
                );
            }
            ep.step_headless_action(held);
        }
        assert_eq!(
            ep.progress(),
            replay.progress,
            "{label}: real-NES final progress mismatch"
        );
    };

    for (tag, gen_rec) in [("g1", &g1), ("g2", &g2)] {
        verify_authentic_nes_replay(&format!("{tag}.current"), &gen_rec.current);
        verify_authentic_nes_replay(&format!("{tag}.best"), &gen_rec.best);
        verify_authentic_nes_replay(&format!("{tag}.last_finished"), &gen_rec.last_finished);
    }
    for (idx, sample) in sampled_replays.iter().enumerate() {
        verify_authentic_nes_replay(&format!("sample[{idx}]"), sample);
    }
}

#[test]
fn smb_gym_sketch_preserves_last_finished_and_live_feed_identity() {
    let rom_path = std::env::var(crate::nes_training::smb::ENV_SMB_ROM)
        .ok()
        .or_else(|| std::env::var("SPACEWARS_SMB_ROM").ok())
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .or_else(|| {
            let local = PathBuf::from("/home/oldman/.config/spacewars/roms/smb.nes");
            local.exists().then_some(local)
        });
    let Some(rom_path) = rom_path else {
        return;
    };
    let rom = crate::nes_training::smb::load_rom_path(&rom_path).unwrap();

    // T1 (`GymRooms`) with 3 pairs puts 2 primary T1 rooms first and 1 T0 review
    // room last. With a single worker, the actual last completed visit MUST be
    // the final T0 review room of the final candidate — NOT the leader's T1 best.
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().to_path_buf();
    let config = TrainerConfig {
        population: 2,
        islands: 1,
        tournament: 2,
        generations: 1,
        cases_per_generation: 3,
        case_mix: vec![CoursePattern::NesSmbGym(NesSmbGymCoursePattern::GymRooms)],
        auto_curriculum: true,
        workers: 1,
        smb_sim: SmbSimBackend::Sketch,
        ..TrainerConfig::nes_smb_gym(Some(rom_path))
    };
    let expected_last_case = creature_task::curriculum_training_cases(
        config.task,
        config.seed,
        1,
        1,
        config.cases_per_generation,
    )
    .unwrap()
    .last()
    .unwrap()[1];
    assert_eq!(
        expected_last_case.pattern(),
        CoursePattern::NesSmbGym(NesSmbGymCoursePattern::GymBasics),
        "T1 final case must be a T0 review room"
    );

    let mut job = Trainer::new(config, dir.clone()).unwrap();
    let expected_last_genome = job.population[1].id().to_owned();
    let mut feed = None;
    let record = job
        .run_generation_live(|_, _, latest| {
            assert!(latest.take().is_none());
            feed = Some(latest);
        })
        .unwrap();
    drop(job);

    let feed = feed.unwrap();
    let live_latest = feed.take().expect("live feed must publish last_finished");
    assert!(feed.take().is_none());
    assert_eq!(live_latest.case, expected_last_case);
    assert_eq!(live_latest.genome_id, expected_last_genome);
    let live_genome = live_latest.live_genome().expect("live genome attached");
    assert_eq!(live_genome.id(), expected_last_genome);
    assert_eq!(
        duck_recipe::run_model_with_rom(expected_last_case, &live_genome, true, Some(rom)).unwrap(),
        live_latest.visit,
        "live feed replay must match authentic real-NES execution"
    );

    let (saved, _) = Trainer::read_replay(&dir, Some(1)).unwrap();
    assert_eq!(saved.last_finished.case, expected_last_case);
    assert_eq!(saved.last_finished.genome_id, expected_last_genome);
    assert_eq!(saved.last_finished.visit, live_latest.visit);
    assert_eq!(record.last_finished.visit, live_latest.visit);
    assert_eq!(
        Trainer::read_genome(&dir, &saved.last_finished.genome_id)
            .unwrap()
            .id(),
        expected_last_genome
    );
}
