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
    state["runtime"] = "another build".into();
    fs::write(&manifest, serde_json::to_vec(&state).unwrap()).unwrap();
    assert!(Trainer::delete_if_stale(&path).unwrap());
    assert!(!path.exists());

    // So is a run whose checkpoint this build cannot read.
    fs::create_dir_all(&path).unwrap();
    fs::write(&manifest, b"{\"version\": 0}").unwrap();
    assert!(Trainer::delete_if_stale(&path).unwrap());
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
                assert_eq!(check.fitness, selection::median(&samples));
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
        phase.update(None);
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
            };
            champion = Champion {
                genome: child.id().to_owned(),
                generation,
                fitness: f,
            };
            best_replay = synthetic_replay(generation, &child);
            RobustCheck {
                genome: child.id().to_owned(),
                samples: vec![f; ROBUST_SAMPLES],
                fitness: f,
                promoted: true,
                review: None,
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
                diversity: None,
                swim: None,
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
                Vec::new(),
                Vec::new(),
                None,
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
    assert_eq!(
        record.best_terms,
        merged(&visits, config.mirror_aggregation).worse.terms()
    );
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

    // On the top tier (no graduation possible), the same slower challenger stays skipped.
    let max_tier = (config.task.tier_count() - 1) as u8;
    let (top_check, top_visits) = job
        .robust_check(
            &config,
            2,
            Some(max_tier),
            &challenger,
            slower_challenger,
            Some(benchmark),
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
    let (_exam_fit, exam_visits) = job.graduation_exam(&config, 2, 1, &champ).unwrap();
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
fn spaceling_flat_task_trains_resumes_analyzes_and_supports_cross_body_evaluation() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().to_path_buf();
    let config = TrainerConfig {
        population: 4,
        tournament: 2,
        generations: 2,
        cases_per_generation: 1,
        workers: 2,
        ..TrainerConfig::spaceling_flat()
    };
    assert_eq!(config.task, CreatureTask::SpacelingFlat);
    let mut job = Trainer::new(config, dir.clone()).unwrap();
    let g1 = job.run_generation().unwrap();
    assert_eq!(g1.config.task, CreatureTask::SpacelingFlat);
    assert_eq!(g1.curriculum_tier, Some(0));
    assert_eq!(
        g1.best.case.pattern(),
        CoursePattern::SpacelingFlat(SpacelingCoursePattern::FlatGaps)
    );
    g1.best.validate_replay().unwrap();
    drop(job);

    // Exact resume + generation 2 on SpacelingFlat.
    let mut resumed = Trainer::resume(dir.clone()).unwrap();
    let g2 = resumed.run_generation().unwrap();
    assert_eq!(g2.generation, 2);
    assert_eq!(g2.config.task, CreatureTask::SpacelingFlat);
    drop(resumed);

    // Offline analysis (including closed-loop lesions + Leaky-64 dynamics + 4-tier ladder)
    // works directly on a SpacelingFlat run.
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
    assert_eq!(report.recipe, creature_task::SPACELING_FLAT_RECIPE);
    assert_eq!(report.scripted.exit_rate, 1.0);
    let run = &report.runs[0];
    assert_eq!(run.tier_ladder.len(), 4);
    assert_eq!(
        run.lesions.len(),
        spacewars_ai::c3::C3Lesion::KNOCKOUTS.len()
    );
    assert_eq!(run.memory_units.len(), spacewars_ai::c3::RECURRENT_UNITS);

    // Cross-body transfer: the exact same C3Genome evaluates cleanly on ClockDuck too!
    let champ = Trainer::read_champion(&dir).unwrap();
    let transfer = duck_recipe::evaluate_held_out_for_task(
        CreatureTask::ClockDuck,
        &champ,
        1,
        1,
        Some(CoursePattern::ClockDuck(ClockDuckCoursePattern::Steps)),
        None,
    )
    .unwrap();
    assert_eq!(transfer.candidate.episodes, 2);
}

#[test]
fn spaceling_planet_task_trains_resumes_analyzes_and_transfers_from_flat() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().to_path_buf();
    let config = TrainerConfig {
        population: 4,
        tournament: 2,
        generations: 2,
        cases_per_generation: 1,
        workers: 2,
        ..TrainerConfig::spaceling_planet()
    };
    assert_eq!(config.task, CreatureTask::SpacelingPlanet);
    let mut job = Trainer::new(config, dir.clone()).unwrap();
    let g1 = job.run_generation().unwrap();
    assert_eq!(g1.config.task, CreatureTask::SpacelingPlanet);
    assert_eq!(g1.curriculum_tier, Some(0));
    assert_eq!(
        g1.best.case.pattern(),
        CoursePattern::SpacelingPlanet(SpacelingPlanetCoursePattern::PlanetLoop)
    );
    g1.best.validate_replay().unwrap();
    drop(job);

    let mut resumed = Trainer::resume(dir.clone()).unwrap();
    let g2 = resumed.run_generation().unwrap();
    assert_eq!(g2.generation, 2);
    assert_eq!(g2.config.task, CreatureTask::SpacelingPlanet);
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
    assert_eq!(report.recipe, creature_task::SPACELING_PLANET_RECIPE);
    assert_eq!(report.scripted.exit_rate, 1.0);
    assert_eq!(report.runs[0].tier_ladder.len(), 4);

    // Cross-task transfer: a planet champion evaluates cleanly on SpacelingFlat and ClockDuck.
    let champ = Trainer::read_champion(&dir).unwrap();
    let transfer = duck_recipe::evaluate_held_out_for_task(
        CreatureTask::SpacelingFlat,
        &champ,
        1,
        1,
        Some(CoursePattern::SpacelingFlat(
            SpacelingCoursePattern::FlatGaps,
        )),
        None,
    )
    .unwrap();
    assert_eq!(transfer.candidate.episodes, 2);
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
    // 56 genomes across 2 islands allocates 4 NES slots per island at uniform shares:
    // gen 2 breeds 2 mirrored pairs per island -> populated gradients & paths,
    // gen 3..4 exercise BOTH consensus + evolution-path proposals AND fresh pairs.
    let mut cfg = small(56, 4);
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
    // 1. All-zero mutation budget must preserve every parent unchanged across all 7 arms (incl. Head/Unit/NES).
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
        let plan = ztrainer.breed(&check_cfg, 2, &empty_nes, &[]).unwrap();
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
    ztrainer.run_generation().unwrap();
    for g in &ztrainer.population {
        assert!(gen1_ids.contains(g.id()));
    }

    // 2. Live edits to island count (2 -> 4) or evaluation mix (Parkour -> Platforms)
    // must NOT apply stale NES state from the old partition/course during breeding,
    // while still accumulating fresh gradients from the new generation's mirrored pairs.
    let dir_edit = tempfile::tempdir().unwrap();
    let mut cfg = small(56, 5);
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
    let stale_plan = trainer.breed(&edit_isl, 3, &trainer.nes, &[]).unwrap();
    let clean_plan = trainer.breed(&edit_isl, 3, &empty_nes, &[]).unwrap();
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
    let stale_mix = trainer.breed(&edit_mix, 4, &trainer.nes, &[]).unwrap();
    let clean_mix = trainer.breed(&edit_mix, 4, &empty_nes, &[]).unwrap();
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
fn per_pair_aggregation_penalizes_canceling_orientation_asymmetries() {
    let win = Score {
        exits: 1,
        ticks: 2400,
        ..Default::default()
    };
    let loss = Score {
        progress: 600,
        ticks: 1800,
        ..Default::default()
    };
    // Four courses: solves two only from the left and two only from the right.
    let asymmetric = [[win, loss], [win, loss], [loss, win], [loss, win]];
    let by_door = duck_recipe::merged_with(asymmetric, MirrorAggregation::ByDoor);
    let per_pair = duck_recipe::merged_with(asymmetric, MirrorAggregation::PerPair);
    assert_eq!((by_door.worse.exits, by_door.better.exits), (2, 2));
    assert_eq!((per_pair.worse.exits, per_pair.better.exits), (0, 4));

    // Solving even one course from both entrances beats zero both-ways solves under PerPair.
    let one_both = [[win, win], [loss, loss], [loss, loss], [loss, loss]];
    let one_both_pair = duck_recipe::merged_with(one_both, MirrorAggregation::PerPair);
    assert_eq!(
        (one_both_pair.worse.exits, one_both_pair.better.exits),
        (1, 1)
    );
    assert!(one_both_pair > per_pair);
}

#[test]
fn primary_robust_retention_uses_pure_primary_batches_with_disjoint_review_check_and_diversity() {
    // 1. Seed disjointness & pure primary-tier generation.
    for tier in 0..=2u8 {
        let primary_train = creature_task::curriculum_primary_training_cases(
            CreatureTask::ClockDuck,
            11,
            5,
            tier,
            6,
        )
        .unwrap();
        let primary_robust = creature_task::curriculum_primary_robust_cases(
            CreatureTask::ClockDuck,
            11,
            5,
            0,
            tier,
            6,
        )
        .unwrap();
        let review =
            creature_task::curriculum_review_cases(CreatureTask::ClockDuck, 11, 5, tier).unwrap();
        let grad =
            creature_task::curriculum_graduation_cases(CreatureTask::ClockDuck, 11, 5, tier, 8)
                .unwrap();
        let expected_pattern =
            CoursePattern::from_task_tier(CreatureTask::ClockDuck, tier).unwrap();
        assert_eq!(primary_train.len(), 6);
        assert!(
            primary_train
                .iter()
                .flatten()
                .all(|c| c.pattern() == expected_pattern)
        );
        assert!(
            primary_robust
                .iter()
                .flatten()
                .all(|c| c.pattern() == expected_pattern)
        );
        if tier == 0 {
            assert!(review.is_empty());
        } else {
            assert_eq!(review.len(), if tier == 1 { 2 } else { 4 });
            assert!(
                review
                    .iter()
                    .flatten()
                    .all(|c| c.pattern() != expected_pattern)
            );
        }
        let train_seeds: std::collections::HashSet<u64> =
            primary_train.iter().flatten().map(|c| c.seed()).collect();
        let robust_seeds: std::collections::HashSet<u64> =
            primary_robust.iter().flatten().map(|c| c.seed()).collect();
        let review_seeds: std::collections::HashSet<u64> =
            review.iter().flatten().map(|c| c.seed()).collect();
        let grad_seeds: std::collections::HashSet<u64> =
            grad.iter().flatten().map(|c| c.seed()).collect();
        assert!(train_seeds.is_disjoint(&robust_seeds));
        assert!(train_seeds.is_disjoint(&review_seeds));
        assert!(robust_seeds.is_disjoint(&review_seeds));
        assert!(grad_seeds.is_disjoint(&review_seeds));
    }

    // 2. End-to-end Tier 2 run under PrimaryRobustRetention + PerPair:
    //    records ReviewRetention on gen 1 robust check, zero review visits in
    //    per-generation behavior, and non-zero inter/intra-island diversity.
    let root = tempfile::tempdir().unwrap();
    let config = TrainerConfig {
        population: 6,
        generations: 2,
        tournament: 2,
        islands: 2,
        cases_per_generation: 2,
        case_mix: vec![duck_pat(ClockDuckCoursePattern::Forks)],
        auto_curriculum: true,
        curriculum_review: CurriculumReviewMode::PrimaryRobustRetention,
        mirror_aggregation: MirrorAggregation::PerPair,
        workers: 1,
        ..TrainerConfig::default()
    };
    let mut trainer = Trainer::new(config, root.path().to_path_buf()).unwrap();
    let gen1 = trainer.run_generation().unwrap();
    assert_eq!(gen1.curriculum_tier, Some(2));
    let robust = gen1.robust.as_ref().expect("gen 1 runs robust check");
    assert!(robust.promoted, "gen 1 always promotes initial champion");
    let review = robust
        .review
        .as_ref()
        .expect("PrimaryRobustRetention must record review retention on tier > 0");
    assert_eq!(review.visits, 8);
    assert_eq!(review.min_exits, 4);
    assert_eq!(review.tiers.len(), 2);
    assert_eq!(review.tiers[0].tier, 0);
    assert_eq!(review.tiers[1].tier, 1);
    let div = gen1.diversity.expect("population diversity summary");
    assert_eq!(div.unique_genomes, 6);
    assert!(div.within_island_distance > 0.0);
    assert!(div.between_island_distance > 0.0);
    assert!(div.island_leader_distance > 0.0);
    let beh = gen1.behavior.expect("behavior summary");
    assert_eq!(
        beh.review_exit_fraction, 0.0,
        "PrimaryRobustRetention trains strictly on primary courses"
    );
    assert!(beh.both_ways_exit_fraction >= 0.0 && beh.both_ways_exit_fraction <= 1.0);
}

#[test]
fn per_tier_review_retention_prevents_easier_tier_subsidizing_forgetting() {
    let make_visit = |pattern: ClockDuckCoursePattern, exited: bool| -> Visit {
        let mut case = duck_recipe::DuckCase::seeded(1);
        case.pattern = pattern;
        let mut progress = scenario_clock::duck_training::DuckProgress::default();
        progress.outcome = Some(if exited {
            ClockDuckOutcome::Exited
        } else {
            ClockDuckOutcome::TimedOut
        });
        progress.tick = 100;
        let cc: CreatureCase = case.into();
        Visit {
            case: cc,
            reference: None,
            progress,
            score: Score::of_for_case(progress, cc),
            invalid_decisions: 0,
            decision_ticks: spacewars_ai::c3::DECISION_TICKS,
            controls: Vec::new(),
            behavior: None,
        }
    };
    // 4/4 on Steps (tier 0) + 1/4 on Overhangs (tier 1) = 5/8 total,
    // which would pass a pooled >= 4/8 floor, but must FAIL per-tier retention!
    let subsidized = vec![
        make_visit(ClockDuckCoursePattern::Steps, true),
        make_visit(ClockDuckCoursePattern::Steps, true),
        make_visit(ClockDuckCoursePattern::Steps, true),
        make_visit(ClockDuckCoursePattern::Steps, true),
        make_visit(ClockDuckCoursePattern::Overhangs, true),
        make_visit(ClockDuckCoursePattern::Overhangs, false),
        make_visit(ClockDuckCoursePattern::Overhangs, false),
        make_visit(ClockDuckCoursePattern::Overhangs, false),
    ];
    let r = summarize_review_retention(&subsidized);
    assert_eq!((r.exits, r.visits, r.min_exits), (5, 8, 4));
    assert!(!r.passed, "4/4 Steps must not subsidize 1/4 Overhangs");
    assert!(r.tiers[0].passed);
    assert!(!r.tiers[1].passed);

    // 2/4 Steps + 2/4 Overhangs passes both tiers independently.
    let balanced = vec![
        make_visit(ClockDuckCoursePattern::Steps, true),
        make_visit(ClockDuckCoursePattern::Steps, true),
        make_visit(ClockDuckCoursePattern::Steps, false),
        make_visit(ClockDuckCoursePattern::Steps, false),
        make_visit(ClockDuckCoursePattern::Overhangs, true),
        make_visit(ClockDuckCoursePattern::Overhangs, true),
        make_visit(ClockDuckCoursePattern::Overhangs, false),
        make_visit(ClockDuckCoursePattern::Overhangs, false),
    ];
    let r2 = summarize_review_retention(&balanced);
    assert_eq!((r2.exits, r2.visits, r2.min_exits), (4, 8, 4));
    assert!(r2.passed);
    assert!(r2.tiers.iter().all(|t| t.passed));
}

#[test]
fn nes_invalidates_only_islands_whose_base_leader_jumped_distantly() {
    let root = tempfile::tempdir().unwrap();
    let mut cfg = small(56, 3);
    cfg.islands = 2;
    cfg.adaptive_mutation = true;
    cfg.cases_per_generation = 1;
    let mut trainer = Trainer::new(cfg.clone(), root.path().to_path_buf()).unwrap();
    trainer.run_generation().unwrap();
    trainer.run_generation().unwrap();
    assert_eq!(trainer.nes.islands.len(), 2);
    let dim = trainer.population[0].parameter_count();
    // Ensure both islands hold populated NES vectors.
    trainer.nes.update_island(0, Some(vec![1.0; dim]));
    trainer.nes.update_island(1, Some(vec![-1.0; dim]));

    // Replace island 0's previous NES base with a faraway random genome, while
    // keeping island 1's base identical to island 1's current leader.
    let distant = Arc::new(C3Genome::random(9999, 77));
    assert!(distant.distance(&trainer.population[0]) >= selection::NES_BASE_JUMP_DISTANCE);
    let isl1_base = Arc::clone(&trainer.population[28]);
    let prev_bases = vec![Some(distant), Some(isl1_base)];
    let plan = trainer.breed(&cfg, 3, &trainer.nes, &prev_bases).unwrap();
    assert_eq!(plan.nes_invalidated, vec![true, false]);

    // Island 0 must breed identically to having empty NES state, while Island 1
    // must consume its preserved NES momentum (differing from empty NES state).
    let mut isl0_cleared = trainer.nes.clone();
    isl0_cleared.clear_island(0);
    let expected = trainer
        .breed(&cfg, 3, &isl0_cleared, &[None, None])
        .unwrap();
    assert_eq!(
        plan.population[plan.first_child..]
            .iter()
            .map(|g| g.id())
            .collect::<Vec<_>>(),
        expected.population[expected.first_child..]
            .iter()
            .map(|g| g.id())
            .collect::<Vec<_>>(),
    );
}

#[test]
fn swim_lesson_trains_resumes_deterministically_logs_nes_diagnostics_and_respects_water_mask() {
    let base_dir = tempfile::tempdir().unwrap();
    let split_dir = tempfile::tempdir().unwrap();
    let masked_dir = tempfile::tempdir().unwrap();

    let make_cfg = |mask_water_map: bool| TrainerConfig {
        task: CreatureTask::ClockDuck,
        population: 6,
        islands: 2,
        migration_interval: 0,
        seed: 17,
        generations: 3,
        tournament: 2,
        case_mix: vec![CoursePattern::ClockDuck(ClockDuckCoursePattern::Steps)],
        cases_per_generation: 1,
        workers: 2,
        auto_curriculum: true,
        curriculum_review: CurriculumReviewMode::PrimaryRobustRetention,
        swim_lesson: true,
        swim_weight: 0.20,
        mask_water_map,
        ..TrainerConfig::default()
    };

    // Full uninterrupted 3-gen run with water vision enabled.
    let mut reference = Trainer::new(make_cfg(false), base_dir.path().to_path_buf()).unwrap();
    let ref_g1 = reference.run_generation().unwrap();
    let ref_g2 = reference.run_generation().unwrap();
    let ref_g3 = reference.run_generation().unwrap();
    let swim3 = ref_g3.swim.as_ref().expect("swim summary recorded");
    assert_eq!(reference.state.selection_keys.len(), 6);
    assert!(ref_g1.swim.is_some() && ref_g2.swim.is_some());
    assert!(swim3.nes_dry_ties <= swim3.nes_pairs);
    assert!(swim3.nes_conflicts <= swim3.nes_pairs);
    assert!(swim3.nes_wet_decided <= swim3.nes_pairs);

    // Split run: stop after gen 2, resume from disk, and verify gen 3 matches bit-for-bit
    // (proving Checkpoint.selection_keys reproduces exact tournament + NES bases).
    {
        let mut first = Trainer::new(make_cfg(false), split_dir.path().to_path_buf()).unwrap();
        first.run_generation().unwrap();
        first.run_generation().unwrap();
    }
    let mut resumed = Trainer::resume(split_dir.path().to_path_buf()).unwrap();
    let res_g3 = resumed.run_generation().unwrap();
    assert_eq!(res_g3.swim, ref_g3.swim);
    assert_eq!(resumed.state.population, reference.state.population);
    assert_eq!(resumed.state.selection_keys, reference.state.selection_keys);

    // Masked water-map control arm shares the exact same 19,836-weight v8 genome shape & seed.
    let mut masked = Trainer::new(make_cfg(true), masked_dir.path().to_path_buf()).unwrap();
    assert_eq!(masked.population[0].parameter_count(), 19_836);
    let m_g1 = masked.run_generation().unwrap();
    assert!(m_g1.config.mask_water_map);
    let m_swim = m_g1.swim.as_ref().expect("masked swim summary recorded");
    assert_eq!(m_swim.underwater_fraction.is_some(), m_swim.submerged_case);
    assert!(m_swim.lesson_kind.is_some());
    assert!(m_swim.far_bank_contact_fraction.is_some());
    assert!(m_swim.mean_max_far_bank_streak.is_some());
    assert!(m_swim.mean_max_submerged.is_finite() && m_swim.mean_max_submerged >= 0.0);
    assert!(m_swim.mean_dive_ticks.is_finite() && m_swim.mean_dive_ticks >= 0.0);
    assert!(m_swim.mean_swim_strokes.is_finite() && m_swim.mean_swim_strokes >= 0.0);
    assert!(
        m_swim.mean_suppressed_dive_ticks.is_finite() && m_swim.mean_suppressed_dive_ticks >= 0.0
    );

    // Enabling swim_bank_exit_fraction and swim_bank_return_fraction schedules mirrored
    // BankExit / BankReturn draws alongside full Submerged/Surface lessons and validates bounds.
    let mut bad_cfg = make_cfg(false);
    bad_cfg.swim_bank_exit_fraction = 0.75;
    assert!(bad_cfg.validate().is_err());
    let mut bad_sum = make_cfg(false);
    bad_sum.swim_bank_exit_fraction = 0.30;
    bad_sum.swim_bank_return_fraction = 0.25;
    assert!(bad_sum.validate().is_err());
    let mut bad_pool_dive = make_cfg(false);
    bad_pool_dive.swim_bank_exit_fraction = 0.50;
    bad_pool_dive.swim_pool_dive_fraction = 0.40;
    assert!(bad_pool_dive.validate().is_err());
    let mut bad_isl_len = make_cfg(false);
    bad_isl_len.islands = 2;
    bad_isl_len.swim_island_weights = vec![0.15, 0.35, 0.75];
    assert!(bad_isl_len.validate().is_err());
    let mut bad_isl_val = make_cfg(false);
    bad_isl_val.islands = 2;
    bad_isl_val.swim_island_weights = vec![0.15, 1.25];
    assert!(bad_isl_val.validate().is_err());
    let mut bad_paired = make_cfg(false);
    bad_paired.swim_paired_bank_exit = true;
    bad_paired.swim_bank_exit_fraction = 0.30;
    assert!(bad_paired.validate().is_err());

    // Per-island swim weights + paired BankExit run deterministically across migration and resume.
    let het_dir = tempfile::tempdir().unwrap();
    let mut het_cfg = make_cfg(false);
    het_cfg.population = 4;
    het_cfg.islands = 2;
    het_cfg.migration_interval = 1;
    het_cfg.tournament = 2;
    het_cfg.generations = 2;
    het_cfg.swim_island_weights = vec![0.75, 0.15];
    het_cfg.swim_paired_bank_exit = true;
    het_cfg.swim_pool_dive_fraction = 0.25;
    assert!(het_cfg.validate().is_ok());
    assert!(het_cfg.uses_swim_selection());
    assert_eq!(het_cfg.island_swim_weight(0), 0.75);
    assert_eq!(het_cfg.island_swim_weight(1), 0.15);
    let mut het_trainer = Trainer::new(het_cfg, het_dir.path().to_path_buf()).unwrap();
    let hg1 = het_trainer.run_generation().unwrap();
    let hs1 = hg1.swim.as_ref().expect("gen 1 swim summary present");
    assert_ne!(
        hs1.lesson_kind,
        Some(crate::duck_recipe::DuckSwimKind::BankExit)
    );
    assert!(hs1.paired_bank_exit_completion_fraction.is_some());
    assert!(hs1.paired_bank_exit_both_ways_fraction.is_some());
    assert!(hs1.paired_bank_exit_contact_fraction.is_some());
    assert!(hs1.paired_bank_exit_mean_max_streak.is_some());
    drop(het_trainer);
    let mut het_resumed = Trainer::resume(het_dir.path().to_path_buf()).unwrap();
    let hg2 = het_resumed.run_generation().unwrap();
    let hs2 = hg2.swim.as_ref().expect("gen 2 swim summary present");
    assert_ne!(
        hs2.lesson_kind,
        Some(crate::duck_recipe::DuckSwimKind::BankExit)
    );
    assert!(hs2.paired_bank_exit_completion_fraction.is_some());
    assert_eq!(het_resumed.config().swim_island_weights, vec![0.75, 0.15]);
    assert!(het_resumed.config().swim_paired_bank_exit);

    let bank_seed = (1_u64..10000)
        .find(|&s| {
            let g1 =
                DuckSwimCase::pair_for_seed_with_lessons(swim_gen_seed(s, 1), 0.25, 0.25, 0.20)[0]
                    .kind;
            let g2 =
                DuckSwimCase::pair_for_seed_with_lessons(swim_gen_seed(s, 2), 0.25, 0.25, 0.20)[0]
                    .kind;
            let g3 =
                DuckSwimCase::pair_for_seed_with_lessons(swim_gen_seed(s, 3), 0.25, 0.25, 0.20)[0]
                    .kind;
            let g4 =
                DuckSwimCase::pair_for_seed_with_lessons(swim_gen_seed(s, 4), 0.25, 0.25, 0.20)[0]
                    .kind;
            g1 == crate::duck_recipe::DuckSwimKind::BankExit
                && g2 == crate::duck_recipe::DuckSwimKind::BankReturn
                && g3 == crate::duck_recipe::DuckSwimKind::PoolDive
                && g4 == crate::duck_recipe::DuckSwimKind::Submerged
        })
        .expect(
            "seed producing BankExit on gen 1, BankReturn on gen 2, PoolDive on gen 3, and Submerged on gen 4",
        );
    let bank_dir = tempfile::tempdir().unwrap();
    let mut bank_cfg = make_cfg(false);
    bank_cfg.seed = bank_seed;
    bank_cfg.population = 2;
    bank_cfg.islands = 1;
    bank_cfg.tournament = 1;
    bank_cfg.generations = 4;
    bank_cfg.swim_bank_exit_fraction = 0.25;
    bank_cfg.swim_bank_return_fraction = 0.25;
    bank_cfg.swim_pool_dive_fraction = 0.20;
    let mut bank_trainer = Trainer::new(bank_cfg, bank_dir.path().to_path_buf()).unwrap();
    let g1 = bank_trainer.run_generation().unwrap();
    let s1 = g1.swim.as_ref().expect("gen 1 swim summary present");
    assert_eq!(
        s1.lesson_kind,
        Some(crate::duck_recipe::DuckSwimKind::BankExit)
    );
    assert!(!s1.submerged_case);
    assert!(s1.underwater_fraction.is_none());
    assert!(s1.far_bank_contact_fraction.is_some());
    assert!(s1.mean_max_far_bank_streak.is_some());

    let g2 = bank_trainer.run_generation().unwrap();
    let s2 = g2.swim.as_ref().expect("gen 2 swim summary present");
    assert_eq!(
        s2.lesson_kind,
        Some(crate::duck_recipe::DuckSwimKind::BankReturn)
    );
    assert!(!s2.submerged_case);
    assert!(s2.underwater_fraction.is_none());
    assert!(s2.far_bank_contact_fraction.is_some());
    assert!(s2.mean_max_far_bank_streak.is_some());

    let g3 = bank_trainer.run_generation().unwrap();
    let s3 = g3.swim.as_ref().expect("gen 3 swim summary present");
    assert_eq!(
        s3.lesson_kind,
        Some(crate::duck_recipe::DuckSwimKind::PoolDive)
    );
    assert!(s3.submerged_case);
    assert!(s3.underwater_fraction.is_some());

    let g4 = bank_trainer.run_generation().unwrap();
    let s4 = g4.swim.as_ref().expect("gen 4 swim summary present");
    assert_eq!(
        s4.lesson_kind,
        Some(crate::duck_recipe::DuckSwimKind::Submerged)
    );
    assert!(s4.submerged_case);
    assert!(s4.underwater_fraction.is_some());
}

#[test]
fn swim_zero_weight_matches_dry_selection_and_edits_do_not_rebaseline_dry_champion() {
    let dry_dir = tempfile::tempdir().unwrap();
    let zero_dir = tempfile::tempdir().unwrap();
    let base_cfg = TrainerConfig {
        task: CreatureTask::ClockDuck,
        population: 6,
        islands: 2,
        migration_interval: 0,
        seed: 23,
        generations: 4,
        tournament: 2,
        case_mix: vec![CoursePattern::ClockDuck(ClockDuckCoursePattern::Steps)],
        cases_per_generation: 1,
        workers: 2,
        auto_curriculum: true,
        curriculum_review: CurriculumReviewMode::PrimaryRobustRetention,
        swim_lesson: false,
        swim_weight: 0.0,
        mask_water_map: false,
        ..TrainerConfig::default()
    };
    let zero_cfg = TrainerConfig {
        swim_lesson: true,
        swim_weight: 0.0,
        ..base_cfg.clone()
    };

    let mut dry_trainer = Trainer::new(base_cfg, dry_dir.path().to_path_buf()).unwrap();
    let mut zero_trainer = Trainer::new(zero_cfg, zero_dir.path().to_path_buf()).unwrap();
    for _ in 0..3 {
        let d = dry_trainer.run_generation().unwrap();
        let z = zero_trainer.run_generation().unwrap();
        assert_eq!(z.champion, d.champion);
        assert_eq!(z.phase, d.phase);
        assert_eq!(zero_trainer.state.population, dry_trainer.state.population);
        assert_eq!(zero_trainer.state.fitness, dry_trainer.state.fitness);
        assert!(zero_trainer.state.selection_keys.is_empty());
        let swim = z
            .swim
            .as_ref()
            .expect("zero-weight still logs swim telemetry");
        assert_eq!(swim.nes_wet_decided, 0);
    }

    // Editing only swim_weight and mask_water_map must NOT reset dry PhaseTracker or
    // rebaseline the dry champion (champion_override stays untouched).
    let phase_before = zero_trainer.state.phase.clone();
    let override_before = zero_trainer.state.champion_override;
    let champ_before = zero_trainer.latest.as_ref().unwrap().champion.clone();
    let mut edited_cfg = zero_trainer.config().clone();
    edited_cfg.swim_weight = 0.20;
    edited_cfg.mask_water_map = true;
    Trainer::submit_edit(zero_dir.path(), edited_cfg).unwrap();
    let g4 = zero_trainer.run_generation().unwrap();
    assert!(g4.config.mask_water_map);
    assert!((g4.config.swim_weight - 0.20).abs() < 1e-6);
    assert_eq!(zero_trainer.state.champion_override, override_before);
    // Dry champion is only changed by an actual dry promotion, never rebaselined by a swim edit.
    if g4.robust.as_ref().is_none_or(|r| !r.promoted) {
        assert_eq!(g4.champion, champ_before);
        assert_eq!(
            zero_trainer.state.phase.since_improvement(),
            phase_before.since_improvement() + 1
        );
    }
}

#[test]
fn live_champion_enforces_dry_retention_revalidates_on_context_change_and_survives_resume() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = TrainerConfig {
        task: CreatureTask::ClockDuck,
        population: 4,
        islands: 1,
        migration_interval: 0,
        seed: 31,
        generations: 3,
        tournament: 2,
        case_mix: vec![CoursePattern::ClockDuck(ClockDuckCoursePattern::Steps)],
        cases_per_generation: 1,
        workers: 2,
        auto_curriculum: true,
        curriculum_review: CurriculumReviewMode::PrimaryRobustRetention,
        swim_lesson: true,
        swim_weight: 0.20,
        mask_water_map: false,
        ..TrainerConfig::default()
    };
    let mut trainer = Trainer::new(cfg.clone(), dir.path().to_path_buf()).unwrap();
    let g1 = trainer.run_generation().unwrap();
    // Untrained gen-1 genomes have 0 exits and no completed swims -> no LiveChampion.
    assert!(trainer.state.live_champion.is_none());
    assert!(Trainer::read_live_champion(dir.path()).is_err());

    // Verify zero-exit swimmer is rejected even if benchmark_dry_exits == 0:
    // min_live_dry_exits = ((0 * 3) / 4).max(1) == 1.
    let cand = Arc::clone(&trainer.population[0]);
    let ctx = LiveChampionContext::from_config(&cfg, Some(0));
    let (res, visits) = trainer
        .evaluate_live_champion(&cfg, 1, Some(0), &ctx, 0, &cand, None)
        .unwrap();
    assert!(visits >= 8);
    assert!(res.is_none(), "untrained zero-exit duck must not qualify");

    // Seed a valid 1-exit LiveChampion into the checkpoint with matching context and verify resume preserves it.
    drop(trainer);
    let mut valid_dry = g1.champion.fitness;
    valid_dry.worse.exits = 1;
    valid_dry.better.exits = 1;
    let seeded_live = LiveChampion {
        genome: g1.champion.genome.clone(),
        generation: 1,
        context: ctx.clone(),
        dry_fitness: valid_dry,
        swim_both_ways: 3,
        swim_completed: 7,
        swim_visits: 8,
        swim_median: DuckSwimPairFitness::default(),
    };
    let mut ckpt = store::Checkpoint::load(dir.path()).unwrap();
    ckpt.live_champion = Some(seeded_live.clone());
    let ckpt_bytes = serde_json::to_vec(&ckpt).unwrap();
    std::fs::write(dir.path().join("checkpoint.json"), ckpt_bytes).unwrap();
    let (read_live, read_genome) = Trainer::read_live_champion(dir.path()).unwrap();
    assert_eq!(read_live, seeded_live);
    assert_eq!(read_genome.id(), g1.champion.genome);
    let mut resumed = Trainer::resume(dir.path().to_path_buf()).unwrap();
    assert_eq!(resumed.state.live_champion.as_ref(), Some(&seeded_live));

    // Flipping mask_water_map mismatches LiveChampionContext -> read_live_champion rejects once committed,
    // and next generation revalidates and expires the stale incumbent cleanly.
    let mut masked_cfg = cfg.clone();
    masked_cfg.mask_water_map = true;
    Trainer::submit_edit(dir.path(), masked_cfg).unwrap();
    let g2 = resumed.run_generation().unwrap();
    assert!(g2.config.mask_water_map);
    assert!(
        resumed.state.live_champion.is_none(),
        "stale LiveChampion from unmasked context must expire when revalidation fails under mask change"
    );

    // Turning swim_lesson off also clears any retained LiveChampion.
    resumed.state.live_champion = Some(LiveChampion {
        context: LiveChampionContext::from_config(&g2.config, Some(0)),
        ..seeded_live
    });
    let mut dry_only_cfg = g2.config.clone();
    dry_only_cfg.swim_lesson = false;
    Trainer::submit_edit(dir.path(), dry_only_cfg).unwrap();
    let g3 = resumed.run_generation().unwrap();
    assert!(g3.swim.is_none());
    assert!(resumed.state.live_champion.is_none());
}

#[test]
fn live_champion_dry_gate_uses_ceiling_75_percent_pure_active_tier_and_expires_on_same_tier_rise() {
    // Ceiling rounding for "at least 75%": 2->2, 3->3, 4->3, 5->4, 6->5, and 0->1.
    assert_eq!(min_live_dry_exits(0), 1);
    assert_eq!(min_live_dry_exits(1), 1);
    assert_eq!(min_live_dry_exits(2), 2);
    assert_eq!(min_live_dry_exits(3), 3);
    assert_eq!(min_live_dry_exits(4), 3);
    assert_eq!(min_live_dry_exits(5), 4);
    assert_eq!(min_live_dry_exits(6), 5);

    // Same-tier benchmark rise (1 exit -> 5 exits => required rises from 1 -> 4) must both
    // block read_live_champion and force revalidation/expiry on the next resumed generation
    // even when context fields (tier, mix, mask) are unchanged.
    let dir = tempfile::tempdir().unwrap();
    let cfg = TrainerConfig {
        task: CreatureTask::ClockDuck,
        population: 4,
        islands: 1,
        migration_interval: 0,
        seed: 101,
        generations: 3,
        tournament: 2,
        case_mix: vec![CoursePattern::ClockDuck(ClockDuckCoursePattern::Overhangs)],
        cases_per_generation: 6,
        workers: 2,
        auto_curriculum: true,
        curriculum_review: CurriculumReviewMode::PrimaryRobustRetention,
        swim_lesson: true,
        swim_weight: 0.20,
        mask_water_map: false,
        ..TrainerConfig::default()
    };
    let mut trainer = Trainer::new(cfg.clone(), dir.path().to_path_buf()).unwrap();
    let g1 = trainer.run_generation().unwrap();
    let cand = Arc::clone(&trainer.population[0]);

    // Positive-swim dry-gate check under Mixed mode on Tier 2 (Forks):
    // must NOT reuse a Mixed robust result with 2 review exits and 0 Forks exits!
    let mixed_cfg = TrainerConfig {
        curriculum_review: CurriculumReviewMode::Mixed,
        ..cfg.clone()
    };
    let mut mixed_rob_fit = Fitness::default();
    mixed_rob_fit.worse.exits = 3;
    mixed_rob_fit.better.exits = 3;
    let fake_mixed_robust = RobustCheck {
        genome: cand.id().to_owned(),
        fitness: mixed_rob_fit,
        samples: vec![mixed_rob_fit],
        promoted: false,
        review: None,
    };
    let (gate_res, extra_visits) = trainer
        .check_live_champion_dry_gate(&mixed_cfg, 1, Some(2), 3, &cand, Some(&fake_mixed_robust))
        .unwrap();
    assert!(
        extra_visits > 0,
        "Mixed-mode live dry gate must re-evaluate on pure active-tier courses instead of reusing Mixed robust check"
    );
    assert!(
        gate_res.is_none(),
        "untrained duck with 0 Forks exits must not pass live dry gate under Mixed mode"
    );

    // Seed a 1-exit incumbent on Tier 0 while benchmark rises to 5 exits on the SAME tier.
    drop(trainer);
    let mut ckpt = store::Checkpoint::load(dir.path()).unwrap();
    let ctx = LiveChampionContext::from_config(&ckpt.config, ckpt.curriculum_tier);
    let mut one_exit = Fitness::default();
    one_exit.worse.exits = 1;
    one_exit.better.exits = 1;
    let mut five_exits = Fitness::default();
    five_exits.worse.exits = 5;
    five_exits.better.exits = 5;
    ckpt.champion_override = Some(five_exits);
    ckpt.live_champion = Some(LiveChampion {
        genome: g1.champion.genome.clone(),
        generation: 1,
        context: ctx,
        dry_fitness: one_exit,
        swim_both_ways: 3,
        swim_completed: 7,
        swim_visits: 8,
        swim_median: DuckSwimPairFitness::default(),
    });
    std::fs::write(
        dir.path().join("checkpoint.json"),
        serde_json::to_vec(&ckpt).unwrap(),
    )
    .unwrap();

    assert!(
        Trainer::read_live_champion(dir.path()).is_err(),
        "read_live_champion must reject a 1-exit incumbent when same-tier benchmark requires 4 exits"
    );
    let mut resumed = Trainer::resume(dir.path().to_path_buf()).unwrap();
    resumed.run_generation().unwrap();
    assert!(
        resumed.state.live_champion.is_none(),
        "resumed generation must revalidate and expire a 1-exit incumbent when same-tier required exits rose to 4"
    );
}
