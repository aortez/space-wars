use super::*;
use std::{
    fs,
    sync::atomic::{AtomicU32, Ordering},
};

#[test]
fn another_build_carries_an_unfinished_runs_population_and_waiting_edit_into_a_new_run() {
    let root = tempfile::tempdir().unwrap();
    let config = TrainerConfig {
        population: 4,
        cases_per_generation: 1,
        validation_pairs: 0,
        generations: 3,
        workers: 1,
        ..Default::default()
    };
    let path = root.path().join("run");
    let mut job = Trainer::new(config.clone(), path.clone()).unwrap();
    job.run_generation().unwrap();
    let population = job.state.population.clone();
    let edited = TrainerConfig {
        mutation_scale: config.mutation_scale * 2.0,
        ..config
    };
    job.queue_edit(edited.clone()).unwrap();
    drop(job);
    assert!(
        Trainer::carry_over(&path).unwrap().is_none(),
        "this build resumes its own run"
    );

    let mut state = store::Checkpoint::load(&path).unwrap();
    state.runtime = "another build".into();
    state.save(&path).unwrap();
    let (carried, seeds) = Trainer::carry_over(&path).unwrap().unwrap();
    assert_eq!(carried, edited);
    let next = Trainer::seeded(carried, root.path().join("next"), seeds).unwrap();
    assert_eq!(next.state.population, population);
    assert_eq!(next.completed(), 0);

    state.completed = state.config.generations;
    state.save(&path).unwrap();
    assert!(
        Trainer::carry_over(&path).unwrap().is_none(),
        "a finished run stays finished"
    );
}

#[test]
fn an_earlier_recipes_run_carries_over_and_evaluates_but_does_not_reopen() {
    let root = tempfile::tempdir().unwrap();
    let config = TrainerConfig {
        population: 4,
        cases_per_generation: 1,
        validation_pairs: 0,
        generations: 3,
        workers: 1,
        ..Default::default()
    };
    let path = root.path().join("run");
    let mut job = Trainer::new(config.clone(), path.clone()).unwrap();
    job.run_generation().unwrap();
    let population = job.state.population.clone();
    drop(job);

    let manifest = path.join("checkpoint.json");
    let mut state: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    state["runtime"] = "an earlier build".into();
    state["contract"]["recipe"] = "clock_duck_arrival_v1".into();
    fs::write(&manifest, serde_json::to_vec(&state).unwrap()).unwrap();
    let error = Trainer::resume(path.clone()).err().unwrap();
    assert!(error.contains("another Clock recipe"), "{error}");
    let (carried, seeds) = Trainer::carry_over(&path).unwrap().unwrap();
    assert_eq!(carried, config);
    assert_eq!(
        seeds.iter().map(|g| g.id().to_owned()).collect::<Vec<_>>(),
        population
    );
    // Evaluation scores its champion under the current recipe.
    assert_eq!(Trainer::read_champion(&path).unwrap().id(), population[0]);

    // Genomes for another network cannot seed this one.
    state["contract"]["architecture"] = "another network".into();
    fs::write(&manifest, serde_json::to_vec(&state).unwrap()).unwrap();
    assert!(Trainer::carry_over(&path).is_err());
}

#[test]
fn retention_preserves_recovery_recent_replays_and_a_viewers_pinned_genome() {
    let root = tempfile::tempdir().unwrap();
    let config = TrainerConfig {
        population: 2,
        tournament: 2,
        cases_per_generation: 1,
        validation_pairs: 0,
        generations: 35,
        workers: 1,
        ..Default::default()
    };
    let path = root.path().join("run");
    let mut job = Trainer::new(config.clone(), path.clone()).unwrap();
    job.run_generation().unwrap();
    let pinned = Trainer::read_replay(&path, Some(1)).unwrap().0.current;
    for _ in 1..34 {
        job.run_generation().unwrap();
    }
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
            .map(|c| c["id"].as_str().unwrap().to_owned()),
    );
    for n in 3..=34 {
        let record = job.state.record(&path, n).unwrap();
        required.extend([record.current.genome_id, record.best.genome_id]);
        required.extend(record.last_finished.map(|r| r.genome_id));
    }
    assert_eq!(
        fs::read_dir(path.join("genomes")).unwrap().count(),
        required.len()
    );
    let expected = job.run_generation().unwrap();
    let expected_population = job.state.population.clone();
    drop(job);
    let reopened = Trainer::resume(path.clone()).unwrap();
    assert_eq!(reopened.state.population, expected_population);
    assert_eq!(reopened.latest().unwrap().best_genome, expected.best_genome);
    assert_eq!(reopened.history().unwrap().len(), 35);
    assert_eq!(pinned.live_genome().unwrap().id(), pinned.genome_id);

    // Uncommitted offspring left by a killed writer are collected on reopen.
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
        population: 2,
        tournament: 2,
        cases_per_generation: 1,
        validation_pairs: 1,
        generations: 2,
        workers: 2,
        ..Default::default()
    };
    let path = root.path().join("interrupted");
    let mut job = Trainer::new(config.clone(), path.clone()).unwrap();
    assert!(Trainer::resume(path.clone()).is_err());
    let changed = TrainerConfig {
        population: 3,
        mutation_scale: 0.31,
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
                assert_eq!(
                    stats.queued,
                    settings.population * settings.cases_per_generation * 2
                );
            },
            |sample| {
                assert!(!previous_population.contains(&sample.genome_id));
                let genome = Trainer::read_genome(&path, &sample.genome_id).unwrap();
                assert_eq!(genome.id(), sample.genome_id);
            },
        )
        .unwrap();
    // The second generation's training winner beat the champion, so the last
    // batch re-checked it alone on one course from both doors. The champion's
    // validation carried over from the first generation.
    let stats = workers.snapshot();
    assert_eq!((stats.batch_completed, stats.batch_size), (2, 2));
    assert_eq!(second.config, changed);
    let history = resumed.history().unwrap();
    assert_eq!(history[0].config, config);
    assert_eq!(history[1].config, changed);
    let mut reference = Trainer::new(config, root.path().join("continuous")).unwrap();
    reference.run_generation().unwrap();
    reference.queue_edit(changed).unwrap();
    let expected = reference.run_generation().unwrap();
    assert_eq!(second.best_genome, expected.best_genome);
    assert_eq!(second.best.visit, expected.best.visit);
    assert_eq!(second.validation, expected.validation);
    assert_eq!(second.mean_terms, expected.mean_terms);
    assert_eq!(resumed.state.population, reference.state.population);
    assert!(Trainer::submit_edit(&path, resumed.config().clone()).is_err());
    drop(resumed);
    let champion = path
        .join("genomes")
        .join(format!("{}.json", second.best_genome));
    fs::rename(&champion, root.path().join("missing")).unwrap();
    assert!(
        Trainer::resume(path)
            .err()
            .unwrap()
            .contains(&second.best_genome)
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
                settings.mutation_scale = 0.3;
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
            mutation_scale: 0.3,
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
            mutation_scale: 0.3,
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
        population: 2,
        tournament: 2,
        cases_per_generation: 2,
        validation_pairs: 0,
        generations: 1,
        workers: 1,
        ..Default::default()
    };
    // The last course's right-door visit comes last.
    let last_case = duck_recipe::training_cases(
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
    let archived = saved.last_finished.unwrap();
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
fn champion_entrances_match_its_visits_and_older_replays_can_omit_counts() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let config = TrainerConfig {
        seed: 57,
        population: 2,
        tournament: 2,
        cases_per_generation: 3,
        validation_pairs: 2,
        generations: 1,
        workers: 1,
        ..Default::default()
    };
    let mut job = Trainer::new(config, dir.into()).unwrap();
    let record = job.run_generation().unwrap();
    // Each course is visited from both doors. Walls keep these random genomes
    // on the course, and none laps it, so no visit exits.
    let expected = [[0, 3], [0, 3]];
    assert_eq!(record.door_exits, Some(expected));
    let saved = Trainer::read_replay(dir, Some(1)).unwrap().0;
    assert_eq!(saved.door_exits, Some(expected));
    assert!(saved.last_finished.is_some());

    let without_counts = |mut json: serde_json::Value| {
        json.as_object_mut().unwrap().remove("door_exits").unwrap();
        json.as_object_mut().unwrap().remove("last_finished");
        serde_json::to_vec(&json).unwrap()
    };
    let replay = without_counts(serde_json::to_value(&record).unwrap());
    fs::write(dir.join("replays/1.json"), replay).unwrap();
    let mut history = without_counts(serde_json::to_value(record.summary()).unwrap());
    history.push(b'\n');
    fs::write(dir.join("generations.jsonl"), &history).unwrap();
    job.state.history_bytes = history.len() as u64;
    job.state.save(dir).unwrap();
    drop(job);
    let (old, history) = Trainer::read_replay(dir, Some(1)).unwrap();
    assert!(old.last_finished.is_none());
    assert_eq!(old.current.visit, record.current.visit);
    assert!(old.door_exits.is_none() && history[0].door_exits.is_none());
    assert_eq!(
        Trainer::reconstruct_door_exits(dir, old.summary()).unwrap(),
        expected
    );
    let mut mismatched = history[0].clone();
    mismatched.best_terms[4] += 1.;
    assert!(
        Trainer::reconstruct_door_exits(dir, &mismatched)
            .unwrap_err()
            .contains("fitness terms")
    );
    assert!(
        serde_json::to_value(old.summary())
            .unwrap()
            .get("door_exits")
            .is_none()
    );
}

/// A genome's total over the courses, each counting its worse door.
fn score(courses: &[[DuckCase; 2]], genome: &C3Genome) -> Score {
    courses
        .iter()
        .map(|pair| {
            duck_recipe::worse(
                pair.iter()
                    .map(|&case| duck_recipe::run_model(case, genome, false).unwrap().score),
            )
        })
        .sum()
}

#[test]
fn only_a_training_winner_that_beat_the_champion_is_re_checked() {
    let root = tempfile::tempdir().unwrap();
    let config = TrainerConfig {
        seed: 18,
        population: 4,
        tournament: 2,
        cases_per_generation: 1,
        validation_pairs: 2,
        generations: 6,
        workers: 2,
        ..Default::default()
    };
    let courses = duck_recipe::validation_cases(config.seed, &config.case_mix, 2);
    let validate = |genome: &C3Genome| score(&courses, genome).terms().map(|t| t as f64);
    // Four genomes on one course from both doors, and a re-check of two
    // courses from both doors.
    let (training_visits, recheck_visits) = (8, 4);
    let mut job = Trainer::new(config.clone(), root.path().into()).unwrap();
    let workers = job.worker_control();
    // Slot 0 holds the incumbent. A carried-over run's champion starts there,
    // so the first generation validates it too.
    let mut incumbent = (job.population[0].clone(), None);
    let (mut kept, mut lost, mut promoted) = (0, 0, 0);
    for generation in 1..=config.generations {
        let before = workers.snapshot().completed_episodes;
        let record = job.run_generation().unwrap();
        let visits = workers.snapshot().completed_episodes - before;
        let validation = record.validation.clone().unwrap();
        let champion = job.population[0].clone();
        assert_eq!(champion.id(), record.best_genome);
        assert_eq!(validate(&champion), validation.terms);
        let [left, right] = validation.door_exits;
        assert_eq!((left[1], right[1]), (2, 2));
        let training =
            duck_recipe::training_cases(config.seed, u64::from(generation), &config.case_mix, 1)
                .unwrap();
        let scores: Vec<_> = job.population.iter().map(|g| score(&training, g)).collect();
        // The ranking keeps the training order after the champion.
        assert!(scores[1..].windows(2).all(|w| w[0] >= w[1]), "{scores:?}");
        let top = *scores.iter().max().unwrap();
        let (holder, known) = &incumbent;
        let first = known.is_none();
        let held = known.unwrap_or_else(|| validate(holder));
        let at = job
            .population
            .iter()
            .position(|g| g.id() == holder.id())
            .unwrap();
        let checks = u64::from(first);
        if scores[at] == top {
            // The incumbent wins ties in training, so no winner is re-checked.
            kept += 1;
            assert_eq!(visits, training_visits + checks * recheck_visits);
            assert_eq!(at, 0);
            assert_eq!(validation.promoted, first);
            assert_eq!(validation.terms, held);
        } else {
            // The training winner is re-checked, and it must beat the
            // incumbent's validation score.
            assert_eq!(visits, training_visits + (checks + 1) * recheck_visits);
            let winner = scores.iter().position(|&s| s == top).unwrap();
            let beat = validate(&job.population[winner]) > held;
            assert_eq!(validation.promoted, beat || first);
            assert_eq!(champion.id() != holder.id(), beat);
            if beat {
                promoted += 1;
            } else {
                lost += 1;
                assert_eq!(validation.terms, held);
            }
        }
        incumbent = (champion, Some(validation.terms));
    }
    assert!(
        kept > 0 && lost > 0 && promoted > 0,
        "seed {} no longer covers each case; choose another: kept {kept}, lost {lost}, \
         promoted {promoted}",
        config.seed
    );
}

#[test]
fn the_champion_is_re_validated_only_when_its_validation_courses_change() {
    let root = tempfile::tempdir().unwrap();
    let config = TrainerConfig {
        population: 2,
        tournament: 2,
        cases_per_generation: 1,
        validation_pairs: 1,
        generations: 5,
        workers: 2,
        ..Default::default()
    };
    let mut job = Trainer::new(config.clone(), root.path().into()).unwrap();
    let workers = job.worker_control();
    job.run_generation().unwrap();
    let mix = config.case_mix.clone();
    let reordered: Vec<_> = mix.iter().rev().copied().collect();
    // Validation courses match patterns, so a reordered mix keeps them.
    for (generation, pairs, mix, courses_changed) in [
        (2, 2, mix.clone(), true),
        (3, 0, mix.clone(), true),
        (4, 2, mix, true),
        (5, 2, reordered, false),
    ] {
        let edit = TrainerConfig {
            validation_pairs: pairs,
            case_mix: mix,
            ..config.clone()
        };
        job.queue_edit(edit.clone()).unwrap();
        let incumbent = job.population[0].clone();
        let before = workers.snapshot().completed_episodes;
        let record = job.run_generation().unwrap();
        let visits = workers.snapshot().completed_episodes - before;
        let training =
            duck_recipe::training_cases(edit.seed, generation, &edit.case_mix, 1).unwrap();
        let scores: Vec<_> = job.population.iter().map(|g| score(&training, g)).collect();
        let at = job
            .population
            .iter()
            .position(|g| g.id() == incumbent.id())
            .unwrap();
        let challenged = scores[at] != *scores.iter().max().unwrap();
        let checks = u64::from(courses_changed) + u64::from(challenged);
        assert_eq!(
            visits,
            4 + 2 * pairs as u64 * checks,
            "generation {generation}"
        );
        let courses = duck_recipe::validation_cases(edit.seed, &edit.case_mix, pairs);
        let expected = (pairs > 0).then(|| {
            score(&courses, &job.population[0])
                .terms()
                .map(|t| t as f64)
        });
        assert_eq!(
            record.validation.as_ref().map(|v| v.terms),
            expected,
            "generation {generation}"
        );
    }
}
