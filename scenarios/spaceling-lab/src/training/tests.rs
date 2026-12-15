use super::*;

#[test]
fn scripted_spaceling_exits_every_tier_from_both_mirrored_entrances() {
    let mut total = 0usize;
    let mut exited = 0usize;
    let mut failures = Vec::new();
    for pattern in SpacelingCoursePattern::ALL {
        for seed in 1..=16_u64 {
            for entrance_right in [false, true] {
                total += 1;
                let case = SpacelingCase::seeded(seed, pattern, entrance_right);
                let mut ep = SpacelingEpisode::new(case, SpacelingDriver::Scripted).unwrap();
                let mut progress = ep.progress();
                while progress.outcome.is_none() {
                    progress = ep.step(CreatureControls::default());
                }
                if progress.outcome == Some(ClockDuckOutcome::Exited) {
                    exited += 1;
                } else {
                    let s = ep.tick_sample();
                    let snap = ep.spaceling.snapshot(&ep.physics);
                    failures.push(format!(
                        "{:?} seed={} right={} -> {:?} tick={} cross={} milli={} pos={:?} vel={:?} bal={:?} charge={:?}",
                        pattern,
                        seed,
                        entrance_right,
                        progress.outcome,
                        progress.tick,
                        progress.crossings,
                        progress.crossing_milli,
                        s.map(|x| (x.position.x, x.position.y)),
                        s.map(|x| (x.velocity.x, x.velocity.y)),
                        snap.map(|x| x.balance),
                        s.map(|x| x.jetpack_charge),
                    ));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "Scripted spaceling exited {exited}/{total}; failures:\n{}",
        failures.join("\n")
    );
}

#[test]
fn polar_observation_and_deterministic_replay_match_across_mirrored_courses() {
    let case_l = SpacelingCase::seeded(7, SpacelingCoursePattern::PlatformsJetpack, false);
    let case_r = SpacelingCase::seeded(7, SpacelingCoursePattern::PlatformsJetpack, true);
    let mut ep1 = SpacelingEpisode::new(case_l, SpacelingDriver::Scripted).unwrap();
    let mut ep2 = SpacelingEpisode::new(case_l, SpacelingDriver::External).unwrap();
    let sensor = ep1.polar_sensor_shared().unwrap();

    let mut obs = CreatureObservation::default();
    let mut recorded = Vec::new();
    for _ in 0..120 {
        ep1.polar_observation_into(&sensor, &mut obs).unwrap();
        assert!(obs.self_goal.iter().all(|v| v.is_finite()));
        assert!(obs.geometry.rays.iter().flatten().all(|v| v.is_finite()));
        let p1 = ep1.step(CreatureControls::default());
        recorded.push(ep1.controls);
        if p1.outcome.is_some() {
            break;
        }
    }
    for ctrl in recorded {
        ep2.step(ctrl);
    }
    assert_eq!(ep1.progress(), ep2.progress());
    assert_eq!(ep1.tick_sample(), ep2.tick_sample());

    // Mirrored course reflects spawn, waypoint, and exit across x = 0.
    let ep_r = SpacelingEpisode::new(case_r, SpacelingDriver::Scripted).unwrap();
    assert!((ep1.course.spawn.x + ep_r.course.spawn.x).abs() < 1e-5);
    assert!((ep1.course.waypoint.x + ep_r.course.waypoint.x).abs() < 1e-5);
    assert!((ep1.course.exit.x + ep_r.course.exit.x).abs() < 1e-5);

    // Rendering produces non-empty layers cleanly.
    let frame = ep1.render_frame();
    assert!(!frame.layers.is_empty());
}

#[test]
fn rough_shove_triggers_knockdown_and_scripted_recovery() {
    let case = SpacelingCase::seeded(3, SpacelingCoursePattern::RoughShove, false);
    let mut ep = SpacelingEpisode::new(case, SpacelingDriver::Scripted).unwrap();
    let mut saw_knockdown = false;
    while ep.progress().outcome.is_none() {
        ep.step(CreatureControls::default());
        if ep.tick_sample().is_some_and(|s| s.knocked_down) {
            saw_knockdown = true;
        }
    }
    let snap = ep.spaceling.snapshot(&ep.physics);
    assert!(
        saw_knockdown,
        "RoughShove must trigger at least one physical knockdown (shoves_fired={:?} last_shove={:?} knockdowns={:?} outcome={:?} tick={})",
        ep.shoves_fired,
        ep.last_shove,
        snap.map(|s| s.knockdowns),
        ep.progress().outcome,
        ep.progress().tick
    );
    assert_eq!(ep.progress().outcome, Some(ClockDuckOutcome::Exited));
}
