use super::*;
use crate::{
    evolution::{EvaluationTask, EvolutionConfig, EvolutionRun},
    ship_arrival, ship_curriculum, ship_training,
};
use spacewars_ai::{guidance::Policy, model::DenseModel};
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn auto_uses_headroom_deadband_and_bounds_and_fixed_ignores_load() {
    let pool = EpisodePool::with_capacity(WorkerConfig::default(), 4).unwrap();
    let mut s = pool.control.0.state.lock().unwrap();
    s.total = 10;
    s.observe(None);
    assert_eq!(s.allowed, 1);
    s.observe(Some(40.0));
    assert_eq!(s.allowed, 2);
    s.observe(Some(76.0));
    assert_eq!(s.allowed, 2);
    s.observe(Some(99.0));
    assert_eq!(s.allowed, 1);
    for _ in 0..10 {
        s.observe(Some(10.0));
    }
    assert_eq!(s.allowed, 4);
    s.observe(Some(f64::NAN));
    assert_eq!(s.allowed, 1);
    assert!(s.cpu_percent.is_none());
    s.next = s.total;
    s.observe(Some(0.0));
    assert_eq!(s.allowed, 1, "no growth without queued work");
    drop(s);
    pool.control
        .configure(WorkerConfig::Fixed { workers: 8 })
        .unwrap();
    let mut s = pool.control.0.state.lock().unwrap();
    s.observe(Some(100.0));
    s.observe(None);
    assert_eq!(s.allowed, 4, "fixed is capped by capacity, not load");
    drop(s);
    assert!(
        pool.control
            .configure(WorkerConfig::Fixed { workers: 0 })
            .is_err()
    );
    assert!(
        pool.control
            .configure(WorkerConfig::Auto {
                target_cpu_percent: 0,
                max_workers: 0
            })
            .is_err()
    );
    // Changing between two Auto CPU targets preserves the current allowed count
    // and recent CPU reading instead of resetting to 1 worker.
    pool.control
        .configure(WorkerConfig::Auto {
            target_cpu_percent: 75,
            max_workers: 0,
        })
        .unwrap();
    {
        let mut s = pool.control.0.state.lock().unwrap();
        s.total = 10;
        s.next = 0;
        s.observe(Some(30.0));
        s.observe(Some(30.0));
        assert_eq!(s.allowed, 3);
    }
    pool.control
        .configure(WorkerConfig::Auto {
            target_cpu_percent: 90,
            max_workers: 0,
        })
        .unwrap();
    let snap = pool.control.snapshot();
    assert_eq!(snap.allowed, 3);
    assert_eq!(snap.machine_cpu_percent, Some(30.0));

    // After an idle period, stale host health clears on snapshot without UI I/O
    // and refreshes on the worker thread when the next batch begins.
    {
        let mut s = pool.control.0.state.lock().unwrap();
        s.system = SystemMetrics {
            load_1m: Some(9.5),
            mem_used_mib: Some(4096),
            mem_total_mib: Some(16384),
            temp_celsius: Some(40.0),
        };
        s.started = None;
        s.last_end = Instant::now() - SAMPLE_INTERVAL - Duration::from_secs(1);
    }
    let idle_snap = pool.control.snapshot();
    assert_eq!(idle_snap.system, SystemMetrics::default());
    assert!(idle_snap.machine_cpu_percent.is_none());

    // Starting a new batch after an idle gap refreshes host metrics before
    // publishing the batch rather than re-exposing stale values.
    {
        let mut s = pool.control.0.state.lock().unwrap();
        s.system = SystemMetrics {
            load_1m: Some(999.0),
            mem_used_mib: Some(1),
            mem_total_mib: Some(1),
            temp_celsius: Some(40.0),
        };
        s.last_end = Instant::now() - SAMPLE_INTERVAL - Duration::from_secs(1);
    }
    let mut refreshed_on_start = None;
    pool.map_with_start(
        &[1],
        || {
            refreshed_on_start = Some(pool.control.snapshot().system);
        },
        |&x| x,
    );
    assert_ne!(refreshed_on_start.unwrap().load_1m, Some(999.0));
}

#[test]
fn changing_limits_drains_running_episodes_and_keeps_input_order() {
    let pool = EpisodePool::with_capacity(WorkerConfig::Fixed { workers: 2 }, 4).unwrap();
    let entered = Arc::new(std::sync::Barrier::new(3));
    let release = Arc::new(std::sync::Barrier::new(3));
    let active = AtomicUsize::new(0);
    let peak = AtomicUsize::new(0);
    let inputs: Vec<_> = (0..20).collect();
    std::thread::scope(|scope| {
        let job = scope.spawn(|| {
            pool.map(&inputs, |&i| {
                let n = active.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(n, Ordering::SeqCst);
                if i < 2 {
                    entered.wait();
                    release.wait();
                } else {
                    assert_eq!(n, 1, "lower limit applies to subsequent dispatches");
                }
                active.fetch_sub(1, Ordering::SeqCst);
                i * i
            })
        });
        entered.wait();
        pool.control
            .configure(WorkerConfig::Fixed { workers: 1 })
            .unwrap();
        let s = pool.control.snapshot();
        assert_eq!((s.active, s.allowed), (2, 1));
        assert_eq!((s.batch_completed, s.queued), (0, 18));
        release.wait();
        assert_eq!(
            job.join().unwrap(),
            inputs.iter().map(|i| i * i).collect::<Vec<_>>()
        );
    });
    assert_eq!(peak.load(Ordering::SeqCst), 2);
    let completed = pool.control.snapshot();
    // A finished batch keeps its counts until the next one starts.
    assert_eq!(
        (
            completed.active,
            completed.queued,
            completed.batch_completed,
            completed.batch_size
        ),
        (0, 0, 20, 20)
    );
    assert_eq!(completed.completed_episodes, 20);
    pool.map_with_start(
        &[0, 1],
        || {
            let next = pool.control.snapshot();
            assert_eq!(
                (
                    next.active,
                    next.queued,
                    next.batch_completed,
                    next.batch_size
                ),
                (0, 2, 0, 2)
            );
        },
        |&i| {
            let active = pool.control.snapshot();
            assert_eq!(
                (active.active, active.queued, active.batch_completed),
                (1, 1 - i, i)
            );
        },
    );
    assert_eq!(pool.control.snapshot().batch_completed, 2);
    let empty: [usize; 0] = [];
    pool.map(&empty, |v| *v);
    let s = pool.control.snapshot();
    assert_eq!((s.batch_completed, s.batch_size), (0, 0));
    assert_eq!(pool.control.snapshot().completed_episodes, 22);
}

#[test]
fn worker_panics_propagate_without_stranding_permits_or_poisoning_the_pool() {
    let pool = EpisodePool::with_capacity(WorkerConfig::Fixed { workers: 4 }, 4).unwrap();
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        pool.map(&[0, 1, 2, 3, 4, 5], |i| {
            assert_ne!(*i, 1, "deliberate evaluator failure");
            *i
        });
    }));
    assert!(panic.is_err());
    assert_eq!(pool.control.snapshot().active, 0);
    assert_eq!(pool.map(&[1, 2, 3], |i| i * 2), vec![2, 4, 6]);
}

#[test]
fn parallel_episodes_preserve_every_trace_and_the_first_input_error() {
    let model = DenseModel::new(ship_training::template()).unwrap();
    let cases = ship_curriculum::cases(ship_curriculum::Partition::Training);
    let evaluate = |case: &ship_arrival::ArrivalCase| {
        ship_arrival::run_episode(case.clone(), Policy::Model(model.clone()), true)
    };
    let expected = cases
        .iter()
        .map(evaluate)
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let pool = EpisodePool::with_capacity(WorkerConfig::Fixed { workers: 4 }, 4).unwrap();
    for config in [
        WorkerConfig::Fixed { workers: 1 },
        WorkerConfig::Fixed { workers: 4 },
        WorkerConfig::default(),
    ] {
        pool.control.configure(config).unwrap();
        assert_eq!(
            expected,
            pool.map(&cases, evaluate)
                .into_iter()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        );
    }
    let inputs = [0, 1, 2, 3];
    assert_eq!(
        pool.map(&inputs, |&i| if i == 0 { Ok(i) } else { Err(i) })
            .into_iter()
            .collect::<Result<Vec<_>, _>>(),
        Err(1)
    );
}

#[test]
fn scheduling_changes_preserve_evolution_and_resume_bytes() {
    let pool = EpisodePool::with_capacity(WorkerConfig::Fixed { workers: 4 }, 4).unwrap();
    let serial = ship_training::TrainingTask;
    let parallel = ship_training::ParallelTask(&pool);
    assert_eq!(serial.manifest(), parallel.manifest());
    let model = DenseModel::new(ship_training::template()).unwrap();
    assert_eq!(
        ship_curriculum::TrainingTask.evaluate(&model).unwrap(),
        ship_curriculum::ParallelTask(&pool)
            .evaluate(&model)
            .unwrap()
    );
    let config = EvolutionConfig {
        population: 4,
        generations: 2,
        ..EvolutionConfig::default()
    };
    let mut expected =
        EvolutionRun::new(&serial, ship_training::template(), vec![], config).unwrap();
    let mut actual = EvolutionRun::decode(&expected.encode().unwrap(), &parallel).unwrap();
    for candidate in 0..8 {
        pool.control
            .configure(if candidate % 2 == 0 {
                WorkerConfig::default()
            } else {
                WorkerConfig::Fixed { workers: 4 }
            })
            .unwrap();
        expected.advance(&serial).unwrap();
        actual.advance(&parallel).unwrap();
        assert_eq!(expected.encode().unwrap(), actual.encode().unwrap());
        actual = EvolutionRun::decode(&actual.encode().unwrap(), &serial).unwrap();
    }
    assert!(actual.complete());
}

#[test]
fn cgroup_quota_dynamically_caps_and_restores_fixed_and_auto_workers() {
    // Pool sized to full 32-thread cpuset capacity even if slice starts paused/throttled.
    let pool = EpisodePool::with_capacity(WorkerConfig::Fixed { workers: 24 }, 32).unwrap();
    {
        let mut s = pool.control.0.state.lock().unwrap();
        s.total = 100;
        assert_eq!(s.allowed, 24);

        // Slice starts or drops to paused (5% -> 1 worker), then restores full (2400% -> 24).
        s.apply_cgroup_cap(Some(1));
        assert_eq!(s.allowed, 1);
        s.apply_cgroup_cap(Some(24));
        assert_eq!(s.allowed, 24);

        // Strata activates -> Greenhouse throttles slice to 200% (2 workers).
        s.apply_cgroup_cap(Some(2));
        assert_eq!(s.allowed, 2);
        s.observe(Some(15.0));
        assert_eq!(s.allowed, 2, "fixed stays bounded by active cgroup quota");

        // Quota lifted completely (max) -> returns to requested Fixed 24.
        s.apply_cgroup_cap(None);
        assert_eq!(s.allowed, 24);
    }

    // Auto mode also stays clamped to active cgroup quota even when host CPU is low
    // (e.g., GPU-bound inference on Framework), and resumes scaling once quota rises.
    pool.control
        .configure(WorkerConfig::Auto {
            target_cpu_percent: 75,
            max_workers: 0,
        })
        .unwrap();
    {
        let mut s = pool.control.0.state.lock().unwrap();
        s.total = 100;
        s.next = 0;
        s.apply_cgroup_cap(Some(24));
        for _ in 0..30 {
            s.observe(Some(20.0));
        }
        assert_eq!(s.allowed, 24, "auto respects 2400% cgroup ceiling");

        s.apply_cgroup_cap(Some(2));
        assert_eq!(s.allowed, 2, "throttle immediately clamps auto workers");
        s.observe(Some(15.0));
        assert_eq!(
            s.allowed, 2,
            "low host CPU cannot push auto past cgroup cap"
        );

        s.apply_cgroup_cap(Some(24));
        s.observe(Some(15.0));
        assert_eq!(s.allowed, 3, "auto resumes climbing after quota restores");
    }
}
