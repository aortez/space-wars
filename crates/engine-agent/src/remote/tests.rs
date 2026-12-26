use super::*;
use crate::{
    duck_analysis::{AnalysisConfig, AnalysisSuite},
    trainer::{EditOutcome, Trainer, TrainerConfig},
    training_workers::WorkerConfig,
};
use engine_common::{ClockDuckCoursePattern, CoursePattern};
use std::time::{Duration, Instant};

fn fast_config(generations: u32) -> TrainerConfig {
    TrainerConfig {
        population: 4,
        seed: 1,
        generations,
        cases_per_generation: 1,
        case_mix: vec![CoursePattern::ClockDuck(ClockDuckCoursePattern::Platforms)],
        workers: 2,
        islands: 1,
        ..TrainerConfig::default()
    }
}

fn wait_event<F>(client: &RemoteClient, timeout: Duration, mut pred: F) -> RemoteEvent
where
    F: FnMut(&RemoteEvent) -> bool,
{
    let deadline = Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(
            !remaining.is_zero(),
            "Timed out waiting for expected RemoteEvent"
        );
        match client.events().recv_timeout(remaining) {
            Ok(ev) if pred(&ev) => return ev,
            Ok(_) => continue,
            Err(e) => panic!("RemoteClient channel error while waiting: {e}"),
        }
    }
}

#[test]
fn managed_server_multi_client_stream_edit_read_only_and_insights() {
    let dir = tempfile::tempdir().unwrap();
    let server = ManagedServer::start(ManagedServeOptions {
        root: dir.path().to_path_buf(),
        watch_dirs: Vec::new(),
        serve: ServeOptions {
            bind: "127.0.0.1:0".into(),
            host_name: Some("framework-test".into()),
            advertise_mdns: false,
            read_only: false,
        },
        auto_start: false,
        default_config: fast_config(2),
    })
    .unwrap();
    let addr = server.local_addr().to_string();

    // Primary controller head attaches to an idle server.
    let controller = RemoteClient::connect(addr.clone(), false);
    let welcome = wait_event(&controller, Duration::from_secs(5), |e| {
        matches!(e, RemoteEvent::Welcome(_))
    });
    match welcome {
        RemoteEvent::Welcome(w) => {
            assert_eq!(w.host_name, "framework-test");
            assert!(w.contract_match);
            assert!(w.capabilities.can_start_run);
            assert!(w.capabilities.can_edit);
            assert!(!w.effective_read_only);
        }
        _ => unreachable!(),
    }
    let snap = wait_event(&controller, Duration::from_secs(5), |e| {
        matches!(e, RemoteEvent::Snapshot(_))
    });
    match snap {
        RemoteEvent::Snapshot(s) => {
            assert_eq!(s.state, RemoteRunState::Idle);
            assert!(s.history.is_empty());
        }
        _ => unreachable!(),
    }

    // Second viewer attaches in read-only mode.
    let viewer = RemoteClient::connect(addr.clone(), true);
    let viewer_welcome = wait_event(&viewer, Duration::from_secs(5), |e| {
        matches!(e, RemoteEvent::Welcome(_))
    });
    match viewer_welcome {
        RemoteEvent::Welcome(w) => {
            assert!(w.effective_read_only);
            assert!(!w.capabilities.can_start_run);
            assert!(!w.capabilities.can_edit);
            assert!(!w.capabilities.can_control_lifecycle);
        }
        _ => unreachable!(),
    }
    // Read-only head is rejected on Start / Pause / ModifyEdit.
    assert!(viewer.handle().start(fast_config(2)).is_err());
    assert!(viewer.handle().pause().is_err());
    assert!(
        viewer
            .handle()
            .modify_edit(EditPatch {
                sigma: Some(0.03),
                ..Default::default()
            })
            .is_err()
    );

    // Controller starts a 2-generation run.
    controller.handle().start(fast_config(2)).unwrap();

    // Wait for generation 1 on controller and viewer alike.
    wait_event(
        &controller,
        Duration::from_secs(60),
        |e| matches!(e, RemoteEvent::GenerationFinished(g) if g.generation == 1),
    );
    wait_event(
        &viewer,
        Duration::from_secs(10),
        |e| matches!(e, RemoteEvent::GenerationFinished(g) if g.generation == 1),
    );

    // Wait for run completion (gen 2).
    wait_event(&controller, Duration::from_secs(60), |e| {
        matches!(
            e,
            RemoteEvent::StateChanged {
                state: RemoteRunState::Completed,
                ..
            }
        )
    });

    // Read-only viewer can still fetch champion, genomes, archive, replay, and run server-side Insights.
    let champ = viewer.handle().get_champion().unwrap();
    let same = viewer.handle().get_genome(champ.id()).unwrap();
    assert_eq!(champ.id(), same.id());

    let archive = viewer.handle().get_archive().unwrap();
    assert!(!archive.is_empty());

    let replay = viewer.handle().get_replay(Some(1)).unwrap();
    assert_eq!(replay.generation, 1);

    let bundle = viewer
        .handle()
        .run_insights_cancellable(
            AnalysisConfig {
                suite: AnalysisSuite::Auto,
                seed: 1,
                cases_per_pattern: 1,
                population_sample: 2,
                archive_points: 2,
                untrained_count: 1,
                probe_observations: 16,
                include_lesions: false,
            },
            None,
        )
        .unwrap();
    assert_eq!(bundle.report.runs.len(), 1);
    assert_eq!(bundle.report.runs[0].completed, 2);
    assert!(bundle.genomes.contains_key(champ.id()));

    // Late-joining third head receives the full 2-gen history snapshot immediately.
    let late = RemoteClient::connect(addr, true);
    let late_snap = wait_event(&late, Duration::from_secs(5), |e| {
        matches!(e, RemoteEvent::Snapshot(_))
    });
    match late_snap {
        RemoteEvent::Snapshot(s) => {
            assert_eq!(s.state, RemoteRunState::Completed);
            assert_eq!(s.completed, 2);
            assert_eq!(s.history.len(), 2);
            assert_eq!(s.history_from, 0);
        }
        _ => unreachable!(),
    }

    controller.disconnect();
    viewer.disconnect();
    late.disconnect();
    server.shutdown();
}

#[test]
fn attached_cli_server_supports_edit_worker_config_and_pause_stop() {
    let dir = tempfile::tempdir().unwrap();
    let run_dir = dir.path().join("cli-run");
    let mut trainer = Trainer::new(fast_config(5), run_dir).unwrap();
    let server = AttachedServer::start(ServeOptions {
        bind: "127.0.0.1:0".into(),
        host_name: Some("cli-box".into()),
        advertise_mdns: false,
        read_only: false,
    })
    .unwrap();
    server.attach_trainer(&trainer).unwrap();

    let client = RemoteClient::connect(server.local_addr().to_string(), false);
    let welcome = wait_event(&client, Duration::from_secs(5), |e| {
        matches!(e, RemoteEvent::Welcome(_))
    });
    match welcome {
        RemoteEvent::Welcome(w) => {
            assert!(!w.capabilities.can_start_run);
            assert!(w.capabilities.can_control_lifecycle);
            assert!(w.capabilities.can_edit);
        }
        _ => unreachable!(),
    }
    wait_event(&client, Duration::from_secs(5), |e| {
        matches!(e, RemoteEvent::Snapshot(_))
    });

    // Propose a next-generation edit and worker adjustment remotely.
    let (outcome, pending) = client
        .handle()
        .modify_edit(EditPatch {
            sigma: Some(0.03),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(outcome, EditOutcome::Scheduled(1));
    assert_eq!(pending.unwrap().0.sigma, 0.03);

    let (w_outcome, _) = client
        .handle()
        .configure_workers(WorkerConfig::Fixed { workers: 1 }, true)
        .unwrap();
    assert_eq!(w_outcome, EditOutcome::Scheduled(1));

    // Score gen 1 via live hook and verify client receives Scoring + GenerationFinished.
    let workers = trainer.worker_control();
    let gen1 = trainer
        .run_generation_live(|gen_num, cfg, latest| {
            server.on_scoring(gen_num, cfg.clone(), workers.clone(), latest);
        })
        .unwrap();
    server.on_finished(&gen1);
    assert_eq!(gen1.config.sigma, 0.03);
    assert_eq!(gen1.config.workers, 1);

    wait_event(
        &client,
        Duration::from_secs(10),
        |e| matches!(e, RemoteEvent::GenerationFinished(g) if g.generation == 1),
    );

    // Remote stop causes `wait_between_generations` to return `false` cleanly.
    client.handle().stop().unwrap();
    assert!(!server.wait_between_generations());
    wait_event(&client, Duration::from_secs(5), |e| {
        matches!(
            e,
            RemoteEvent::StateChanged {
                state: RemoteRunState::Stopped,
                ..
            }
        )
    });

    client.disconnect();
    server.shutdown();
}

#[test]
fn watch_server_tails_live_background_run_and_switches_to_old_saved_run() {
    let parent = tempfile::tempdir().unwrap();

    // 1. An old completed background run sitting on disk from earlier.
    let old_dir = parent.path().join("old-run");
    {
        let mut old_trainer = Trainer::new(fast_config(1), old_dir.clone()).unwrap();
        old_trainer.run_generation().unwrap();
    }

    // 2. A live background run owned by an independent `Trainer` that knows nothing about `WatchServer`.
    let live_dir = parent.path().join("live-run");
    let mut live_trainer = Trainer::new(fast_config(3), live_dir.clone()).unwrap();
    live_trainer.run_generation().unwrap();

    // Point `WatchServer` at the parent directory containing both runs.
    let server = WatchServer::start(WatchServeOptions {
        paths: vec![parent.path().to_path_buf()],
        serve: ServeOptions {
            bind: "127.0.0.1:0".into(),
            host_name: Some("watcher-box".into()),
            advertise_mdns: false,
            read_only: false,
        },
    })
    .unwrap();

    let client = RemoteClient::connect(server.local_addr().to_string(), false);
    let welcome = wait_event(&client, Duration::from_secs(5), |e| {
        matches!(e, RemoteEvent::Welcome(_))
    });
    match welcome {
        RemoteEvent::Welcome(w) => {
            assert_eq!(w.host_name, "watcher-box");
            assert!(!w.capabilities.can_start_run);
            assert!(!w.capabilities.can_control_lifecycle);
            assert!(w.capabilities.can_edit);
        }
        _ => unreachable!(),
    }

    // Initial snapshot automatically opens onto the `[LIVE]` background run at gen 1.
    let snap = wait_event(&client, Duration::from_secs(5), |e| {
        matches!(e, RemoteEvent::Snapshot(_))
    });
    match snap {
        RemoteEvent::Snapshot(s) => {
            assert_eq!(s.state, RemoteRunState::Running);
            assert_eq!(s.completed, 1);
            assert_eq!(s.history.len(), 1);
        }
        _ => unreachable!(),
    }

    let runs_ev = wait_event(&client, Duration::from_secs(5), |e| {
        matches!(e, RemoteEvent::Runs(_))
    });
    match runs_ev {
        RemoteEvent::Runs(runs) => {
            assert_eq!(runs.len(), 2);
            assert_eq!(runs[0].name, "live-run");
            assert!(runs[0].is_live);
            assert!(runs[0].selected);
            assert_eq!(runs[1].name, "old-run");
            assert!(!runs[1].is_live);
            assert!(!runs[1].selected);
        }
        _ => unreachable!(),
    }

    // Propose a next-gen Steer edit through `WatchServer` onto the live background run's mailbox.
    let (outcome, _) = client
        .handle()
        .modify_edit(EditPatch {
            sigma: Some(0.03),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(outcome, EditOutcome::Scheduled(2));

    // The independent background trainer finishes gen 2; `WatchServer` tails it and streams it live!
    let gen2 = live_trainer.run_generation().unwrap();
    assert_eq!(gen2.config.sigma, 0.03);
    wait_event(
        &client,
        Duration::from_secs(10),
        |e| matches!(e, RemoteEvent::GenerationFinished(g) if g.generation == 2 && g.config.sigma == 0.03),
    );

    // Switch seamlessly to the old completed background run via `SelectRun`.
    client.handle().select_run("old-run".into()).unwrap();
    let old_snap = wait_event(&client, Duration::from_secs(5), |e| {
        matches!(
            e,
            RemoteEvent::Snapshot(s) if s.state == RemoteRunState::Completed && s.completed == 1
        )
    });
    assert!(matches!(old_snap, RemoteEvent::Snapshot(_)));
    let old_champ = client.handle().get_champion().unwrap();
    assert_eq!(old_champ.id().len(), 64);

    // Dropping the live trainer releases `worker.lock`.
    drop(live_trainer);
    client.disconnect();
    server.shutdown();
}

#[test]
fn watch_server_per_client_selection_is_independent_and_stateless_rpcs_work() {
    let parent = tempfile::tempdir().unwrap();

    // Old completed run with 2 generations.
    let old_dir = parent.path().join("old-run");
    {
        let mut old_trainer = Trainer::new(fast_config(2), old_dir.clone()).unwrap();
        old_trainer.run_generation().unwrap();
        old_trainer.run_generation().unwrap();
    }

    // Live background run at generation 1 of 3.
    let live_dir = parent.path().join("live-run");
    let mut live_trainer = Trainer::new(fast_config(3), live_dir.clone()).unwrap();
    live_trainer.run_generation().unwrap();

    let server = WatchServer::start(WatchServeOptions {
        paths: vec![parent.path().to_path_buf()],
        serve: ServeOptions {
            bind: "127.0.0.1:0".into(),
            host_name: Some("multi-head-box".into()),
            advertise_mdns: false,
            read_only: false,
        },
    })
    .unwrap();
    let addr = server.local_addr().to_string();

    let head_a = RemoteClient::connect(addr.clone(), false);
    let head_b = RemoteClient::connect(addr, false);

    // Both heads start on `live-run` and receive rich `RunCardSummary` cards.
    for head in [&head_a, &head_b] {
        wait_event(
            head,
            Duration::from_secs(5),
            |e| matches!(e, RemoteEvent::Snapshot(s) if s.state == RemoteRunState::Running && s.completed == 1),
        );
        let runs_ev = wait_event(head, Duration::from_secs(5), |e| {
            matches!(e, RemoteEvent::Runs(_))
        });
        let RemoteEvent::Runs(cards) = runs_ev else {
            unreachable!();
        };
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].name, "live-run");
        assert!(cards[0].selected);
        assert_eq!(cards[0].progress_sparkline.len(), 1);
        assert_eq!(cards[1].name, "old-run");
        assert!(!cards[1].selected);
        assert_eq!(cards[1].progress_sparkline.len(), 2);
    }

    // Head B switches to `old-run`. Head A must remain on `live-run`!
    head_b.handle().select_run("old-run".into()).unwrap();
    wait_event(
        &head_b,
        Duration::from_secs(5),
        |e| matches!(e, RemoteEvent::Snapshot(s) if s.state == RemoteRunState::Completed && s.completed == 2),
    );
    let b_runs = wait_event(&head_b, Duration::from_secs(5), |e| {
        matches!(e, RemoteEvent::Runs(_))
    });
    if let RemoteEvent::Runs(cards) = b_runs {
        assert!(
            !cards
                .iter()
                .find(|c| c.name == "live-run")
                .unwrap()
                .selected
        );
        assert!(cards.iter().find(|c| c.name == "old-run").unwrap().selected);
    }

    // Advance `live-run` to gen 2: Head A receives `GenerationFinished(2)`, while Head B does NOT.
    live_trainer.run_generation().unwrap();
    wait_event(
        &head_a,
        Duration::from_secs(10),
        |e| matches!(e, RemoteEvent::GenerationFinished(g) if g.generation == 2),
    );
    // Drain Head B's pending events briefly and confirm `old-run` was not replaced by `live-run`.
    let drain_until = Instant::now() + Duration::from_millis(250);
    while Instant::now() < drain_until {
        if let Ok(ev) = head_b.events().recv_timeout(Duration::from_millis(50)) {
            assert!(
                !matches!(ev, RemoteEvent::GenerationFinished(_)),
                "Head B subscribed to old-run should not receive live-run GenerationFinished"
            );
        }
    }

    // Stateless RPCs from Head B can fetch `live-run`'s full history and champion without switching away from `old-run`.
    let live_hist = head_b.handle().get_run_history("live-run").unwrap();
    assert_eq!(live_hist.len(), 2);
    assert_eq!(live_hist[1].generation, 2);

    let (champ_gen, champ_genome, sample_case) =
        head_b.handle().get_run_champion("live-run").unwrap();
    assert!((1..=2).contains(&champ_gen));
    assert_eq!(champ_genome.id().len(), 64);
    assert!(sample_case.is_some());

    drop(live_trainer);
    head_a.disconnect();
    head_b.disconnect();
    server.shutdown();
}

#[test]
fn managed_server_watch_dirs_exposes_external_runs_alongside_managed() {
    let managed_root = tempfile::tempdir().unwrap();
    let external_root = tempfile::tempdir().unwrap();

    let ext_dir = external_root.path().join("ablation-a");
    {
        let mut ext_trainer = Trainer::new(fast_config(1), ext_dir).unwrap();
        ext_trainer.run_generation().unwrap();
    }

    let server = ManagedServer::start(ManagedServeOptions {
        root: managed_root.path().to_path_buf(),
        watch_dirs: vec![external_root.path().to_path_buf()],
        serve: ServeOptions {
            bind: "127.0.0.1:0".into(),
            host_name: Some("hybrid-box".into()),
            advertise_mdns: false,
            read_only: false,
        },
        auto_start: false,
        default_config: fast_config(1),
    })
    .unwrap();

    let client = RemoteClient::connect(server.local_addr().to_string(), false);
    let runs_ev = wait_event(
        &client,
        Duration::from_secs(5),
        |e| matches!(e, RemoteEvent::Runs(r) if r.iter().any(|c| c.name == "ablation-a")),
    );
    let RemoteEvent::Runs(cards) = runs_ev else {
        unreachable!();
    };
    let ext_card = cards.iter().find(|c| c.name == "ablation-a").unwrap();
    assert_eq!(ext_card.completed, 1);
    assert!(!ext_card.is_managed);

    let hist = client.handle().get_run_history("ablation-a").unwrap();
    assert_eq!(hist.len(), 1);

    // Switching to external completed run via SelectRun works on ManagedServer too.
    client.handle().select_run("ablation-a".into()).unwrap();
    wait_event(
        &client,
        Duration::from_secs(5),
        |e| matches!(e, RemoteEvent::Snapshot(s) if s.state == RemoteRunState::Completed && s.completed == 1),
    );

    client.disconnect();
    server.shutdown();
}

#[test]
fn managed_server_fifo_queue_runs_chains_handles_failures_and_persists() {
    use super::queue::{QueueJobSpec, QueueJobStatus, QueueSnapshot, QueueStopConditions};
    use crate::trainer::RunSeedMode;
    use engine_common::{ClockCrowCoursePattern, CoursePattern, CreatureTask};

    let root = tempfile::tempdir().unwrap();
    let server = ManagedServer::start(ManagedServeOptions {
        root: root.path().to_path_buf(),
        watch_dirs: Vec::new(),
        serve: ServeOptions {
            bind: "127.0.0.1:0".into(),
            host_name: Some("queue-box".into()),
            advertise_mdns: false,
            read_only: false,
        },
        auto_start: false,
        default_config: fast_config(1),
    })
    .unwrap();

    let (client, welcome) = RemoteClient::connect_blocking(
        server.local_addr().to_string(),
        false,
        Duration::from_secs(5),
    )
    .unwrap();
    assert!(welcome.capabilities.can_queue);
    let handle = client.handle();

    // Hold queue initially so we can enqueue, reorder, and verify FIFO before launching.
    let q = handle.queue_set_pause_after_current(true).unwrap();
    assert!(q.pause_after_current);

    let crow_cfg = TrainerConfig {
        population: 4,
        tournament: 2,
        islands: 2,
        generations: 1,
        cases_per_generation: 1,
        workers: 2,
        ..TrainerConfig::clock_crow()
    };
    // Job 1: fresh 1-gen Clock Crow run.
    let q = handle
        .queue_enqueue(
            Some("crow-base".into()),
            QueueJobSpec::Train {
                config: crow_cfg.clone(),
                seed: None,
            },
            QueueStopConditions::default(),
            false,
        )
        .unwrap();
    let id1 = q.items[0].id;

    // Job 2: intentionally bad resume path (must fail fast and NEVER stall the queue!).
    let q = handle
        .queue_enqueue(
            Some("bad-resume".into()),
            QueueJobSpec::Resume {
                run_name: "does-not-exist".into(),
                target_generations: Some(5),
                add_generations: None,
            },
            QueueStopConditions::default(),
            false,
        )
        .unwrap();
    let id2 = q.items[1].id;

    // Job 3: resume Job 1 by its queue label (`crow-base`) for +1 generation!
    let q = handle
        .queue_enqueue(
            Some("crow-extend".into()),
            QueueJobSpec::Resume {
                run_name: "crow-base".into(),
                target_generations: None,
                add_generations: Some(1),
            },
            QueueStopConditions::default(),
            false,
        )
        .unwrap();
    let id3 = q.items[2].id;

    // Job 4: seeded from `crow-base` champion (removed before running).
    let q = handle
        .queue_enqueue(
            Some("crow-removed".into()),
            QueueJobSpec::Train {
                config: TrainerConfig {
                    case_mix: vec![CoursePattern::ClockCrow(
                        ClockCrowCoursePattern::CrowPerches,
                    )],
                    ..crow_cfg
                },
                seed: Some(RunSeedSource::Run {
                    run_name: "crow-base".into(),
                    mode: RunSeedMode::Champion,
                }),
            },
            QueueStopConditions {
                max_minutes: Some(60),
                stagnation_limit: Some(10),
                target_tier: Some(1),
            },
            false,
        )
        .unwrap();
    let id4 = q.items[3].id;
    let q = handle.queue_remove(id4).unwrap();
    assert_eq!(q.queued_count(), 3);

    // Move Job 3 ahead of Job 2 and back so FIFO order stays id1 -> id2 -> id3.
    handle.queue_move(id3, -1).unwrap();
    let q = handle.queue_move(id3, 1).unwrap();
    assert_eq!(
        q.items.iter().map(|i| i.id).collect::<Vec<_>>(),
        vec![id1, id2, id3]
    );

    // Release hold: server automatically runs id1 (Done), fails id2, runs id3 (Done)!
    handle.queue_set_pause_after_current(false).unwrap();
    let final_q = wait_event(
        &client,
        Duration::from_secs(60),
        |e| matches!(e, RemoteEvent::Queue(q) if q.queued_count() == 0 && q.running_id().is_none() && q.item(id3).is_some_and(|i| i.status.is_terminal())),
    );
    let RemoteEvent::Queue(final_q) = final_q else {
        unreachable!();
    };
    let i1 = final_q.item(id1).unwrap();
    assert_eq!(i1.status, QueueJobStatus::Completed);
    assert_eq!(i1.task, Some(CreatureTask::ClockCrow));
    assert_eq!(i1.completed_generations, 1);
    assert!(i1.run_dir_name.is_some());

    let i2 = final_q.item(id2).unwrap();
    assert_eq!(i2.status, QueueJobStatus::Failed);

    let i3 = final_q.item(id3).unwrap();
    assert_eq!(i3.status, QueueJobStatus::Completed);
    assert_eq!(i3.completed_generations, 2);
    assert_eq!(i3.target_generations, 2);

    // Verify queue.json persisted cleanly on disk.
    let persisted = QueueSnapshot::load(root.path());
    assert_eq!(
        persisted.item(id1).unwrap().status,
        QueueJobStatus::Completed
    );
    assert_eq!(persisted.item(id2).unwrap().status, QueueJobStatus::Failed);
    assert_eq!(
        persisted.item(id3).unwrap().status,
        QueueJobStatus::Completed
    );

    client.disconnect();
    server.shutdown();
}

#[test]
fn managed_server_reorder_above_live_parks_and_resumes_original_run() {
    let root = tempfile::tempdir().unwrap();
    let cfg = TrainerConfig {
        workers: 4,
        ..fast_config(2)
    };
    let server = ManagedServer::start(ManagedServeOptions {
        root: root.path().to_path_buf(),
        watch_dirs: Vec::new(),
        serve: ServeOptions {
            bind: "127.0.0.1:0".into(),
            host_name: Some("yield-test".into()),
            advertise_mdns: false,
            read_only: false,
        },
        auto_start: false,
        default_config: cfg.clone(),
    })
    .unwrap();

    let client = RemoteClient::connect(server.local_addr().to_string(), false);
    let handle = client.handle();
    let _ = wait_event(&client, Duration::from_secs(5), |e| {
        matches!(e, RemoteEvent::Welcome(_))
    });

    // Enqueue Job A (2 gens) and Job B (1 gen) while paused, then release.
    handle.queue_set_pause_after_current(true).unwrap();
    let q = handle
        .queue_enqueue(
            Some("job-a".into()),
            QueueJobSpec::Train {
                config: TrainerConfig {
                    generations: 2,
                    ..cfg.clone()
                },
                seed: None,
            },
            QueueStopConditions::default(),
            false,
        )
        .unwrap();
    let id_a = q.items[0].id;
    let q = handle
        .queue_enqueue(
            Some("job-b".into()),
            QueueJobSpec::Train {
                config: TrainerConfig {
                    generations: 1,
                    seed: 2,
                    ..cfg
                },
                seed: None,
            },
            QueueStopConditions::default(),
            false,
        )
        .unwrap();
    let id_b = q.items[1].id;

    // Start Job A and wait until it is running.
    handle.queue_set_pause_after_current(false).unwrap();
    let running_evt = wait_event(
        &client,
        Duration::from_secs(20),
        |e| matches!(e, RemoteEvent::Queue(q) if q.running_id() == Some(id_a)),
    );
    let RemoteEvent::Queue(running_q) = running_evt else {
        unreachable!();
    };
    let orig_dir_a = running_q
        .item(id_a)
        .and_then(|i| i.run_dir_name.clone())
        .expect("Job A should have created a run directory");

    // Promote Job B ahead of LIVE Job A, then trigger SwitchNow to abort any
    // in-flight generation cleanly and park Job A for later resume.
    let yielding_q = handle.queue_move(id_b, -1).unwrap();
    if yielding_q.is_yielding() {
        let _ = handle.queue_switch_now();
    }

    // Both jobs must finish Completed, and Job A must have resumed its EXACT
    // original run directory rather than creating a duplicate run.
    let final_evt = wait_event(&client, Duration::from_secs(120), |e| {
        matches!(
            e,
            RemoteEvent::Queue(q)
                if q.queued_count() == 0
                    && q.running_id().is_none()
                    && q.item(id_a).is_some_and(|i| i.status.is_terminal())
                    && q.item(id_b).is_some_and(|i| i.status.is_terminal())
        )
    });
    let RemoteEvent::Queue(final_q) = final_evt else {
        unreachable!();
    };
    let item_a = final_q.item(id_a).unwrap();
    let item_b = final_q.item(id_b).unwrap();
    assert_eq!(item_b.status, QueueJobStatus::Completed);
    assert_eq!(item_b.completed_generations, 1);
    assert_eq!(item_a.status, QueueJobStatus::Completed);
    assert_eq!(item_a.completed_generations, 2);
    assert_eq!(item_a.run_dir_name.as_deref(), Some(orig_dir_a.as_str()));

    // Manual Start via `start_seeded_with_options` must also register as a tracked
    // QueueItem and inherit `default_config.workers` when `workers == 0`.
    let zero_workers_cfg = TrainerConfig {
        workers: 0,
        generations: 1,
        ..fast_config(1)
    };
    handle
        .start_seeded_with_options(
            zero_workers_cfg,
            None,
            QueueStopConditions {
                max_minutes: Some(60),
                ..Default::default()
            },
            false,
        )
        .unwrap();
    let started_evt = wait_event(&client, Duration::from_secs(60), |e| {
        matches!(
            e,
            RemoteEvent::Queue(q)
                if q.items.len() >= 3
                    && q.items.iter().any(|i| i.id > id_b && i.status == QueueJobStatus::Completed)
        )
    });
    let RemoteEvent::Queue(started_q) = started_evt else {
        unreachable!();
    };
    let manual_item = started_q.items.iter().find(|i| i.id > id_b).unwrap();
    assert_eq!(manual_item.stop.max_minutes, Some(60));
    match &manual_item.spec {
        QueueJobSpec::Train { config, .. } => assert_eq!(config.workers, 4),
        other => panic!("expected tracked Train spec, got {other:?}"),
    }

    client.disconnect();
    server.shutdown();
}

#[test]
fn managed_queue_time_slices_top_n_honors_per_job_pause_and_promotes_backlog() {
    let root = tempfile::tempdir().unwrap();
    let cfg = TrainerConfig {
        workers: 2,
        ..fast_config(2)
    };
    let server = ManagedServer::start(ManagedServeOptions {
        root: root.path().to_path_buf(),
        watch_dirs: Vec::new(),
        serve: ServeOptions {
            bind: "127.0.0.1:0".into(),
            host_name: Some("slice-test".into()),
            advertise_mdns: false,
            read_only: false,
        },
        auto_start: false,
        default_config: cfg.clone(),
    })
    .unwrap();

    let client = RemoteClient::connect(server.local_addr().to_string(), false);
    let handle = client.handle();
    let _ = wait_event(&client, Duration::from_secs(5), |e| {
        matches!(e, RemoteEvent::Welcome(_))
    });

    // Configure Top-2 active rotation with a 1s slice while held so setup is deterministic.
    handle.queue_set_pause_after_current(true).unwrap();
    let sched = handle.queue_set_schedule(Some(2), Some(1), None).unwrap();
    assert_eq!(sched.active_slots, 2);
    assert_eq!(sched.slice_seconds, 1);

    // Enqueue 3 jobs: A and B in the Top-2 active window, C in backlog.
    let q = handle
        .queue_enqueue(
            Some("slice-a".into()),
            QueueJobSpec::Train {
                config: TrainerConfig {
                    generations: 3,
                    seed: 1,
                    ..cfg.clone()
                },
                seed: None,
            },
            QueueStopConditions::default(),
            false,
        )
        .unwrap();
    let id_a = q.items[0].id;
    let q = handle
        .queue_enqueue(
            Some("slice-b".into()),
            QueueJobSpec::Train {
                config: TrainerConfig {
                    generations: 2,
                    seed: 2,
                    ..cfg.clone()
                },
                seed: None,
            },
            QueueStopConditions::default(),
            false,
        )
        .unwrap();
    let id_b = q.items[1].id;
    let q = handle
        .queue_enqueue(
            Some("slice-c".into()),
            QueueJobSpec::Train {
                config: TrainerConfig {
                    generations: 1,
                    seed: 3,
                    ..cfg
                },
                seed: None,
            },
            QueueStopConditions::default(),
            false,
        )
        .unwrap();
    let id_c = q.items[2].id;

    // Pause B before starting: A must run solo while B stays parked in slot 1
    // and backlog C does NOT start until A completes.
    handle.queue_set_job_paused(id_b, true).unwrap();
    handle.queue_set_pause_after_current(false).unwrap();

    // Wait for A to complete; at that instant B is still paused and C slides
    // into slot 1 of the Top-2 window and starts!
    let after_a = wait_event(&client, Duration::from_secs(120), |e| {
        matches!(
            e,
            RemoteEvent::Queue(q)
                if q.item(id_a).is_some_and(|i| i.status == QueueJobStatus::Completed)
                    && q.item(id_c).is_some_and(|i| i.status == QueueJobStatus::Completed)
        )
    });
    let RemoteEvent::Queue(mid_q) = after_a else {
        unreachable!();
    };
    assert_eq!(mid_q.item(id_a).unwrap().completed_generations, 3);
    assert_eq!(mid_q.item(id_c).unwrap().completed_generations, 1);
    // B stayed paused the entire time and never ran while paused.
    let mid_b = mid_q.item(id_b).unwrap();
    assert_eq!(mid_b.status, QueueJobStatus::Queued);
    assert!(mid_b.paused);
    assert_eq!(mid_b.completed_generations, 0);
    assert_eq!(mid_q.running_id(), None);

    // Unpausing B immediately wakes the idle trainer and runs B to completion.
    handle.queue_set_job_paused(id_b, false).unwrap();
    let done_evt = wait_event(&client, Duration::from_secs(120), |e| {
        matches!(
            e,
            RemoteEvent::Queue(q)
                if q.item(id_b).is_some_and(|i| i.status == QueueJobStatus::Completed)
                    && q.running_id().is_none()
        )
    });
    let RemoteEvent::Queue(done_q) = done_evt else {
        unreachable!();
    };
    assert_eq!(done_q.item(id_b).unwrap().completed_generations, 2);

    // Now test active wall-clock rotation between two unpaused jobs in Top 2:
    // pause the queue, enqueue D (2 gens) and E (2 gens) with a 1s slice, release,
    // and verify D parks mid-run at G1/2 while E takes a slice before both complete cleanly
    // in their exact original run directories.
    handle.queue_set_pause_after_current(true).unwrap();
    let cfg_slice = TrainerConfig {
        population: 4,
        tournament: 2,
        islands: 2,
        generations: 2,
        cases_per_generation: 1,
        workers: 2,
        ..TrainerConfig::clock_tank()
    };
    let q = handle
        .queue_enqueue(
            Some("rot-d".into()),
            QueueJobSpec::Train {
                config: TrainerConfig {
                    seed: 10,
                    ..cfg_slice.clone()
                },
                seed: None,
            },
            QueueStopConditions::default(),
            false,
        )
        .unwrap();
    let id_d = q.items.last().unwrap().id;
    let q = handle
        .queue_enqueue(
            Some("rot-e".into()),
            QueueJobSpec::Train {
                config: TrainerConfig {
                    seed: 11,
                    ..cfg_slice
                },
                seed: None,
            },
            QueueStopConditions::default(),
            false,
        )
        .unwrap();
    let id_e = q.items.last().unwrap().id;

    handle.queue_set_pause_after_current(false).unwrap();
    let mut saw_e_while_d_incomplete = false;
    let mut saw_d_resume_while_e_incomplete = false;
    let mut orig_dir_d: Option<String> = None;
    let mut orig_dir_e: Option<String> = None;
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut final_rot_q = None;
    while Instant::now() < deadline {
        if let Ok(RemoteEvent::Queue(q)) = client.events().recv_timeout(Duration::from_millis(200))
        {
            if orig_dir_d.is_none() {
                orig_dir_d = q.item(id_d).and_then(|d| d.run_dir_name.clone());
            }
            if orig_dir_e.is_none() {
                orig_dir_e = q.item(id_e).and_then(|e| e.run_dir_name.clone());
            }
            if q.running_id() == Some(id_e)
                && q.item(id_d).is_some_and(|d| {
                    d.status == QueueJobStatus::Queued
                        && d.completed_generations > 0
                        && d.completed_generations < 2
                })
            {
                saw_e_while_d_incomplete = true;
            }
            if q.running_id() == Some(id_d)
                && q.item(id_e).is_some_and(|e| {
                    e.status == QueueJobStatus::Queued
                        && e.completed_generations > 0
                        && e.completed_generations < 2
                })
            {
                saw_d_resume_while_e_incomplete = true;
            }
            if q.item(id_d)
                .is_some_and(|i| i.status == QueueJobStatus::Completed)
                && q.item(id_e)
                    .is_some_and(|i| i.status == QueueJobStatus::Completed)
                && q.running_id().is_none()
            {
                final_rot_q = Some(q);
                break;
            }
        }
    }
    let final_rot_q = final_rot_q.expect("rot-d and rot-e should both complete");
    let final_d = final_rot_q.item(id_d).unwrap();
    let final_e = final_rot_q.item(id_e).unwrap();
    assert_eq!(final_d.completed_generations, 2);
    assert_eq!(final_e.completed_generations, 2);
    assert_eq!(final_d.run_dir_name, orig_dir_d);
    assert_eq!(final_e.run_dir_name, orig_dir_e);
    assert!(
        saw_e_while_d_incomplete,
        "expected Top-2 1s time-slicing to rotate to rot-e while rot-d was parked at G1/2"
    );
    assert!(
        saw_d_resume_while_e_incomplete,
        "expected Top-2 1s time-slicing to rotate back to rot-d while rot-e was parked at G1/2"
    );

    client.disconnect();
    server.shutdown();
}

#[test]
fn regression_queue_stop_targeting_restart_atomicity_and_absolute_resume() {
    let cfg = TrainerConfig {
        workers: 2,
        ..fast_config(2)
    };

    // --- B1: Stop sent while A is scoring its final gen must NOT cancel B ---
    {
        let root = tempfile::tempdir().unwrap();
        let server = ManagedServer::start(ManagedServeOptions {
            root: root.path().to_path_buf(),
            watch_dirs: Vec::new(),
            serve: ServeOptions {
                bind: "127.0.0.1:0".into(),
                host_name: Some("b1-test".into()),
                advertise_mdns: false,
                read_only: false,
            },
            auto_start: false,
            default_config: cfg.clone(),
        })
        .unwrap();
        let client = RemoteClient::connect(server.local_addr().to_string(), false);
        let handle = client.handle();
        let _ = wait_event(&client, Duration::from_secs(5), |e| {
            matches!(e, RemoteEvent::Welcome(_))
        });

        handle.queue_set_pause_after_current(true).unwrap();
        let q = handle
            .queue_enqueue(
                Some("job-a".into()),
                QueueJobSpec::Train {
                    config: TrainerConfig {
                        generations: 1,
                        seed: 1,
                        ..cfg.clone()
                    },
                    seed: None,
                },
                QueueStopConditions::default(),
                false,
            )
            .unwrap();
        let id_a = q.items[0].id;
        let q = handle
            .queue_enqueue(
                Some("job-b".into()),
                QueueJobSpec::Train {
                    config: TrainerConfig {
                        generations: 2,
                        seed: 2,
                        ..cfg.clone()
                    },
                    seed: None,
                },
                QueueStopConditions::default(),
                false,
            )
            .unwrap();
        let id_b = q.items[1].id;

        handle.queue_set_pause_after_current(false).unwrap();
        let _ = wait_event(&client, Duration::from_secs(15), |e| {
            matches!(e, RemoteEvent::Scoring { generation: 1, .. })
        });
        handle.stop().unwrap();

        let settled = wait_event(&client, Duration::from_secs(30), |e| {
            matches!(
                e,
                RemoteEvent::Queue(q)
                    if q.item(id_a).is_some_and(|i| i.status.is_terminal())
                        && q.running_id().is_none()
            )
        });
        let RemoteEvent::Queue(q_after) = settled else {
            unreachable!();
        };
        assert_eq!(
            q_after.item(id_b).unwrap().status,
            QueueJobStatus::Queued,
            "Stop during job A's final generation must leave job B Queued, never Cancelled"
        );
        assert_eq!(q_after.item(id_b).unwrap().completed_generations, 0);
        client.disconnect();
        server.shutdown();
    }

    // --- B2 + removing paused FIFO head ---
    {
        let root = tempfile::tempdir().unwrap();
        let server = ManagedServer::start(ManagedServeOptions {
            root: root.path().to_path_buf(),
            watch_dirs: Vec::new(),
            serve: ServeOptions {
                bind: "127.0.0.1:0".into(),
                host_name: Some("b2-test".into()),
                advertise_mdns: false,
                read_only: false,
            },
            auto_start: false,
            default_config: cfg.clone(),
        })
        .unwrap();
        let client = RemoteClient::connect(server.local_addr().to_string(), false);
        let handle = client.handle();
        let _ = wait_event(&client, Duration::from_secs(5), |e| {
            matches!(e, RemoteEvent::Welcome(_))
        });

        let q = handle
            .queue_enqueue(
                Some("paused-a".into()),
                QueueJobSpec::Train {
                    config: TrainerConfig {
                        generations: 3,
                        seed: 3,
                        ..cfg.clone()
                    },
                    seed: None,
                },
                QueueStopConditions::default(),
                false,
            )
            .unwrap();
        let id_a = q.items[0].id;
        // Wait for G1 then pause A in place (parks A while preserving `last-run` on disk).
        let _ = wait_event(
            &client,
            Duration::from_secs(30),
            |e| matches!(e, RemoteEvent::GenerationFinished(g) if g.generation >= 1),
        );
        handle.queue_set_job_paused(id_a, true).unwrap();
        let parked_q = wait_event(&client, Duration::from_secs(30), |e| {
            matches!(
                e,
                RemoteEvent::Queue(q)
                    if q.running_id().is_none()
                        && q.item(id_a)
                            .is_some_and(|i| i.status == QueueJobStatus::Queued && i.paused)
            )
        });
        let RemoteEvent::Queue(parked_q) = parked_q else {
            unreachable!();
        };
        let gens_before_restart = parked_q.item(id_a).unwrap().completed_generations;
        client.disconnect();
        server.shutdown();

        // Restart with auto_start=true: paused job must NOT silently resume via `last-run`.
        let server2 = ManagedServer::start(ManagedServeOptions {
            root: root.path().to_path_buf(),
            watch_dirs: Vec::new(),
            serve: ServeOptions {
                bind: "127.0.0.1:0".into(),
                host_name: Some("b2-test".into()),
                advertise_mdns: false,
                read_only: false,
            },
            auto_start: true,
            default_config: cfg.clone(),
        })
        .unwrap();
        let client2 = RemoteClient::connect(server2.local_addr().to_string(), false);
        let handle2 = client2.handle();
        let _ = wait_event(&client2, Duration::from_secs(5), |e| {
            matches!(e, RemoteEvent::Welcome(_))
        });
        std::thread::sleep(Duration::from_millis(600));
        let q2 = handle2.get_queue().unwrap();
        assert_eq!(q2.running_id(), None);
        assert!(q2.item(id_a).unwrap().paused);
        assert_eq!(
            q2.item(id_a).unwrap().completed_generations,
            gens_before_restart
        );

        // Enqueue eligible B behind paused FIFO head A, then remove A -> B must wake and complete.
        let q_with_b = handle2
            .queue_enqueue(
                Some("after-paused-head".into()),
                QueueJobSpec::Train {
                    config: TrainerConfig {
                        generations: 1,
                        seed: 4,
                        ..cfg.clone()
                    },
                    seed: None,
                },
                QueueStopConditions::default(),
                false,
            )
            .unwrap();
        let id_b = q_with_b.items.last().unwrap().id;
        handle2.queue_remove(id_a).unwrap();
        let _ = wait_event(&client2, Duration::from_secs(30), |e| {
            matches!(
                e,
                RemoteEvent::Queue(q)
                    if q.item(id_b).is_some_and(|i| i.status == QueueJobStatus::Completed)
            )
        });
        client2.disconnect();
        server2.shutdown();
    }

    // --- B3: Invalid manual Start preserves paused job; unwritable queue.json rejects Start ---
    {
        let root = tempfile::tempdir().unwrap();
        let server = ManagedServer::start(ManagedServeOptions {
            root: root.path().to_path_buf(),
            watch_dirs: Vec::new(),
            serve: ServeOptions {
                bind: "127.0.0.1:0".into(),
                host_name: Some("b3-test".into()),
                advertise_mdns: false,
                read_only: false,
            },
            auto_start: false,
            default_config: cfg.clone(),
        })
        .unwrap();
        let client = RemoteClient::connect(server.local_addr().to_string(), false);
        let handle = client.handle();
        let _ = wait_event(&client, Duration::from_secs(5), |e| {
            matches!(e, RemoteEvent::Welcome(_))
        });

        handle
            .start(TrainerConfig {
                generations: 4,
                seed: 5,
                ..cfg.clone()
            })
            .unwrap();
        let _ = wait_event(&client, Duration::from_secs(15), |e| {
            matches!(e, RemoteEvent::Scoring { .. })
        });
        handle.pause().unwrap();
        let _ = wait_event(&client, Duration::from_secs(30), |e| {
            matches!(
                e,
                RemoteEvent::StateChanged {
                    state: RemoteRunState::Paused,
                    ..
                }
            )
        });
        let q_paused = handle.get_queue().unwrap();
        let paused_id = q_paused
            .running_id()
            .expect("paused job remains active in queue");

        let bad_cfg = TrainerConfig {
            generations: 0,
            ..cfg.clone()
        };
        assert!(handle.start(bad_cfg).is_err());
        let q_after_bad = handle.get_queue().unwrap();
        assert_eq!(
            q_after_bad.item(paused_id).unwrap().status,
            QueueJobStatus::Running,
            "invalid Start must not cancel previously paused job"
        );
        client.disconnect();
        server.shutdown();

        // Unwritable queue.json (directory collision) must fail Start without launching a trainer.
        let bad_root = tempfile::tempdir().unwrap();
        std::fs::create_dir(bad_root.path().join("queue.json")).unwrap();
        let server_bad = ManagedServer::start(ManagedServeOptions {
            root: bad_root.path().to_path_buf(),
            watch_dirs: Vec::new(),
            serve: ServeOptions {
                bind: "127.0.0.1:0".into(),
                host_name: Some("b3-unwritable".into()),
                advertise_mdns: false,
                read_only: false,
            },
            auto_start: false,
            default_config: cfg.clone(),
        })
        .unwrap();
        let client_bad = RemoteClient::connect(server_bad.local_addr().to_string(), false);
        let handle_bad = client_bad.handle();
        let _ = wait_event(&client_bad, Duration::from_secs(5), |e| {
            matches!(e, RemoteEvent::Welcome(_))
        });
        assert!(
            handle_bad
                .start(TrainerConfig {
                    generations: 2,
                    ..cfg.clone()
                })
                .is_err(),
            "unwritable queue.json must fail Start instead of launching an unpersisted trainer"
        );
        assert!(handle_bad.get_queue().unwrap().items.is_empty());
        client_bad.disconnect();
        server_bad.shutdown();
    }

    // --- B6 + explicit resume target_generations cap below saved cap ---
    {
        let ext_parent = tempfile::tempdir().unwrap();
        let ext_dir = ext_parent.path().join("external-custom-run");
        let ext_trainer = Trainer::new(
            TrainerConfig {
                generations: 10,
                seed: 7,
                ..cfg.clone()
            },
            ext_dir.clone(),
        )
        .unwrap();
        let expected_run_id = ext_trainer.run_id().to_string();
        drop(ext_trainer);

        let root = tempfile::tempdir().unwrap();
        let server = ManagedServer::start(ManagedServeOptions {
            root: root.path().to_path_buf(),
            watch_dirs: Vec::new(),
            serve: ServeOptions {
                bind: "127.0.0.1:0".into(),
                host_name: Some("b6-test".into()),
                advertise_mdns: false,
                read_only: false,
            },
            auto_start: false,
            default_config: cfg.clone(),
        })
        .unwrap();
        let client = RemoteClient::connect(server.local_addr().to_string(), false);
        let handle = client.handle();
        let _ = wait_event(&client, Duration::from_secs(5), |e| {
            matches!(e, RemoteEvent::Welcome(_))
        });

        let q = handle
            .queue_enqueue(
                Some("ext-resume".into()),
                QueueJobSpec::Resume {
                    run_name: ext_dir.to_string_lossy().into_owned(),
                    target_generations: Some(2),
                    add_generations: None,
                },
                QueueStopConditions::default(),
                false,
            )
            .unwrap();
        let id_ext = q.items[0].id;
        // Wait until G1 finishes so the job is active with persisted absolute path & run_id, then restart.
        let _ = wait_event(
            &client,
            Duration::from_secs(30),
            |e| matches!(e, RemoteEvent::GenerationFinished(g) if g.generation >= 1),
        );
        let q_mid = handle.get_queue().unwrap();
        let item_mid = q_mid.item(id_ext).unwrap();
        assert!(item_mid.run_dir_path.is_some());
        assert_eq!(item_mid.run_id.as_deref(), Some(expected_run_id.as_str()));
        client.disconnect();
        server.shutdown();

        let server2 = ManagedServer::start(ManagedServeOptions {
            root: root.path().to_path_buf(),
            watch_dirs: Vec::new(),
            serve: ServeOptions {
                bind: "127.0.0.1:0".into(),
                host_name: Some("b6-test".into()),
                advertise_mdns: false,
                read_only: false,
            },
            auto_start: true,
            default_config: cfg.clone(),
        })
        .unwrap();
        let client2 = RemoteClient::connect(server2.local_addr().to_string(), false);
        let _ = wait_event(&client2, Duration::from_secs(5), |e| {
            matches!(e, RemoteEvent::Welcome(_))
        });
        let done = wait_event(&client2, Duration::from_secs(60), |e| {
            matches!(
                e,
                RemoteEvent::Queue(q)
                    if q.item(id_ext).is_some_and(|i| i.status == QueueJobStatus::Completed)
            )
        });
        let RemoteEvent::Queue(q_done) = done else {
            unreachable!();
        };
        assert_eq!(
            q_done.item(id_ext).unwrap().completed_generations,
            2,
            "explicit --generations 2 must lower the saved cap of 10 and finish cleanly at G2 after restart"
        );
        client2.disconnect();
        server2.shutdown();
    }
}

#[test]
fn regression_b4_pinned_client_never_receives_foreign_run_telemetry_across_rotation() {
    let root = tempfile::tempdir().unwrap();
    let cfg = TrainerConfig {
        population: 4,
        tournament: 2,
        islands: 2,
        generations: 2,
        cases_per_generation: 1,
        workers: 2,
        ..TrainerConfig::clock_tank()
    };
    let server = ManagedServer::start(ManagedServeOptions {
        root: root.path().to_path_buf(),
        watch_dirs: Vec::new(),
        serve: ServeOptions {
            bind: "127.0.0.1:0".into(),
            host_name: Some("b4-test".into()),
            advertise_mdns: false,
            read_only: false,
        },
        auto_start: false,
        default_config: cfg.clone(),
    })
    .unwrap();

    let driver = RemoteClient::connect(server.local_addr().to_string(), false);
    let dhandle = driver.handle();
    let _ = wait_event(&driver, Duration::from_secs(5), |e| {
        matches!(e, RemoteEvent::Welcome(_))
    });

    dhandle.queue_set_pause_after_current(true).unwrap();
    dhandle
        .queue_set_schedule(Some(2), Some(1), Some(QueueScheduleMode::Priority))
        .unwrap();

    let q = dhandle
        .queue_enqueue(
            Some("pin-a".into()),
            QueueJobSpec::Train {
                config: TrainerConfig {
                    seed: 21,
                    ..cfg.clone()
                },
                seed: None,
            },
            QueueStopConditions::default(),
            false,
        )
        .unwrap();
    let id_a = q.items[0].id;
    let q = dhandle
        .queue_enqueue(
            Some("pin-b".into()),
            QueueJobSpec::Train {
                config: TrainerConfig { seed: 22, ..cfg },
                seed: None,
            },
            QueueStopConditions::default(),
            false,
        )
        .unwrap();
    let id_b = q.items[1].id;

    // Release rotation; wait until A finishes G1 and B is live (so both runs exist on disk and in catalog).
    dhandle.queue_set_pause_after_current(false).unwrap();
    let mut run_a_name = None;
    let mut run_b_id = None;
    let deadline = Instant::now() + Duration::from_secs(90);
    while Instant::now() < deadline {
        if let Ok(RemoteEvent::Queue(q)) = driver.events().recv_timeout(Duration::from_millis(100))
        {
            if let Some(a) = q.item(id_a)
                && a.run_dir_name.is_some()
            {
                run_a_name = a.run_dir_name.clone();
            }
            if let Some(b) = q.item(id_b)
                && b.run_id.is_some()
            {
                run_b_id = b.run_id.clone();
            }
            if q.running_id() == Some(id_b) && run_a_name.is_some() && run_b_id.is_some() {
                break;
            }
        }
    }
    let run_a_name = run_a_name.expect("run A should have started and parked");
    let run_b_id = run_b_id.expect("run B should be running");

    // Connect a second head and explicitly pin it to run A while B is currently managed.
    let watcher = RemoteClient::connect(server.local_addr().to_string(), false);
    let whandle = watcher.handle();
    let _ = wait_event(&watcher, Duration::from_secs(5), |e| {
        matches!(e, RemoteEvent::Welcome(_))
    });
    // Wait for catalog to expose run_a_name before pinning.
    let _ = wait_event(
        &watcher,
        Duration::from_secs(10),
        |e| matches!(e, RemoteEvent::Runs(runs) if runs.iter().any(|r| r.name == run_a_name)),
    );
    whandle.select_run(run_a_name.clone()).unwrap();

    // Drain events on `watcher` until both A and B complete, asserting watcher NEVER receives B's run_id!
    let watch_deadline = Instant::now() + Duration::from_secs(90);
    let mut both_done = false;
    while Instant::now() < watch_deadline {
        match watcher.events().recv_timeout(Duration::from_millis(150)) {
            Ok(RemoteEvent::Snapshot(snap)) => {
                assert_ne!(
                    snap.run_id.as_deref(),
                    Some(run_b_id.as_str()),
                    "client pinned to {run_a_name} received foreign run B snapshot!"
                );
            }
            Ok(RemoteEvent::Queue(q)) => {
                if q.item(id_a)
                    .is_some_and(|i| i.status == QueueJobStatus::Completed)
                    && q.item(id_b)
                        .is_some_and(|i| i.status == QueueJobStatus::Completed)
                {
                    both_done = true;
                    break;
                }
            }
            _ => {}
        }
    }
    assert!(both_done, "both Priority-rotated jobs should complete");
    watcher.disconnect();
    driver.disconnect();
    server.shutdown();
}
