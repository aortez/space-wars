use super::*;

#[test]
fn scripted_spaceling_exits_every_planet_tier_from_both_mirrored_directions() {
    let mut total = 0usize;
    let mut exited = 0usize;
    let mut failures = Vec::new();
    for pattern in SpacelingPlanetCoursePattern::ALL {
        for seed in 1..=16_u64 {
            for entrance_right in [false, true] {
                total += 1;
                let case = SpacelingPlanetCase::seeded(seed, pattern, entrance_right);
                let mut ep = SpacelingPlanetEpisode::new(case, SpacelingDriver::Scripted).unwrap();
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
                        "{:?} seed={} right={} -> {:?} tick={} cross={} milli={} alt={:?} bal={:?} charge={:?}",
                        pattern,
                        seed,
                        entrance_right,
                        progress.outcome,
                        progress.tick,
                        progress.crossings,
                        progress.crossing_milli,
                        s.map(|x| x.position.distance_to(ep.course.planet.center) - ep.course.planet.radius),
                        snap.map(|x| x.balance),
                        s.map(|x| x.jetpack_charge),
                    ));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "Scripted planet spaceling exited {exited}/{total}; failures:\n{}",
        failures.join("\n")
    );
}

#[test]
fn planet_polar_observation_and_deterministic_replay_match_and_mirror() {
    let case_l = SpacelingPlanetCase::seeded(7, SpacelingPlanetCoursePattern::PlanetJetpack, false);
    let case_r = SpacelingPlanetCase::seeded(7, SpacelingPlanetCoursePattern::PlanetJetpack, true);
    let mut ep1 = SpacelingPlanetEpisode::new(case_l, SpacelingDriver::Scripted).unwrap();
    let mut ep2 = SpacelingPlanetEpisode::new(case_l, SpacelingDriver::External).unwrap();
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

    // Mirrored course strictly reflects spin and waypoint across START_ANGLE.
    let ep_r = SpacelingPlanetEpisode::new(case_r, SpacelingDriver::Scripted).unwrap();
    assert!((ep1.course.omega + ep_r.course.omega).abs() < 1e-6);
    assert!((ep1.course.arc_span - ep_r.course.arc_span).abs() < 1e-6);
    assert_eq!(ep1.course.outbound_walk, -ep_r.course.outbound_walk);
    assert_eq!(ep1.course.bumps.len(), ep_r.course.bumps.len());

    // Renderer produces non-empty frames cleanly.
    let frame = ep1.render_frame();
    assert!(!frame.layers.is_empty());
}

#[test]
fn planet_shove_triggers_knockdown_and_scripted_recovery() {
    let case = SpacelingPlanetCase::seeded(3, SpacelingPlanetCoursePattern::PlanetShove, false);
    let mut ep = SpacelingPlanetEpisode::new(case, SpacelingDriver::Scripted).unwrap();
    let mut saw_knockdown = false;
    while ep.progress().outcome.is_none() {
        ep.step(CreatureControls::default());
        if ep.tick_sample().is_some_and(|s| s.knocked_down) {
            saw_knockdown = true;
        }
    }
    assert!(saw_knockdown, "PlanetShove must trigger physical knockdown");
    assert_eq!(ep.progress().outcome, Some(ClockDuckOutcome::Exited));
}
