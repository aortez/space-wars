use super::*;

#[test]
fn scripted_spaceling_exits_all_five_unified_tiers_both_sides() {
    let mut total = 0usize;
    let mut exited = 0usize;
    let mut failures = Vec::new();
    let mut flat_seen = [0usize; 5];
    let mut planet_seen = [0usize; 5];
    let mut dwell_seen = 0usize;
    let mut water_seen = 0usize;
    let mut cargo_seen = 0usize;

    for pattern in SpacelingCoursePattern::ALL {
        let t = pattern.tier() as usize;
        for seed in 1..=16_u64 {
            for entrance_right in [false, true] {
                total += 1;
                let case = SpacelingCase::seeded(seed, pattern, entrance_right);
                let mut ep = SpacelingEpisode::new(case, SpacelingDriver::Scripted).unwrap();
                if ep.is_planet() {
                    planet_seen[t] += 1;
                } else {
                    flat_seen[t] += 1;
                }
                if ep.dwell_required_ticks() > 0 {
                    dwell_seen += 1;
                }
                if ep.has_water() {
                    water_seen += 1;
                }
                if ep.has_cargo() {
                    cargo_seen += 1;
                }
                let mut progress = ep.progress();
                while progress.outcome.is_none() {
                    progress = ep.step(SpacelingControls::default());
                }
                if progress.outcome == Some(ClockDuckOutcome::Exited) {
                    exited += 1;
                } else {
                    let s = ep.tick_sample();
                    failures.push(format!(
                        "{:?} planet={} water={} dwell={} seed={} right={} -> {:?} tick={} cross={} milli={} pos={:?} vel={:?} sub={:?} hold={:?} charge={:?}",
                        pattern,
                        ep.is_planet(),
                        ep.has_water(),
                        ep.dwell_required_ticks(),
                        seed,
                        entrance_right,
                        progress.outcome,
                        progress.tick,
                        progress.crossings,
                        progress.crossing_milli,
                        s.map(|x| (x.position.x, x.position.y)),
                        s.map(|x| (x.velocity.x, x.velocity.y)),
                        s.map(|x| x.submerged_fraction),
                        s.map(|x| x.holding_cargo),
                        s.map(|x| x.jetpack_charge),
                    ));
                }
            }
        }
    }
    for t in 0..5 {
        assert!(
            flat_seen[t] > 0 && planet_seen[t] > 0,
            "tier {t} must mix both flat ({}) and planet ({}) layouts",
            flat_seen[t],
            planet_seen[t]
        );
    }
    assert!(dwell_seen > 0, "unified tiers must exercise Dwell stops");
    assert!(
        water_seen > 0,
        "T3 Recovery must exercise real water basins"
    );
    assert!(
        cargo_seen > 0,
        "T4 Carry must exercise dynamic cargo hauling"
    );
    assert!(
        failures.is_empty(),
        "Scripted spaceling exited {exited}/{total}; failures:\n{}",
        failures.join("\n")
    );
}

#[test]
fn polar_observation_and_deterministic_replay_work_on_flat_planet_water_and_carry() {
    for pattern in SpacelingCoursePattern::ALL {
        let mut checked_flat = false;
        let mut checked_planet = false;
        for seed in 1..=20_u64 {
            let case = SpacelingCase::seeded(seed, pattern, false);
            let mut ep1 = SpacelingEpisode::new(case, SpacelingDriver::Scripted).unwrap();
            let is_planet = ep1.is_planet();
            if is_planet && checked_planet {
                continue;
            }
            if !is_planet && checked_flat {
                continue;
            }
            let mut ep2 = SpacelingEpisode::new(case, SpacelingDriver::External).unwrap();
            let sensor = ep1.polar_sensor_shared().unwrap();
            let mut obs = CreatureObservation::default();
            let mut recorded = Vec::new();
            for _ in 0..90 {
                ep1.polar_observation_into(&sensor, &mut obs).unwrap();
                assert!(obs.self_goal.iter().all(|v| v.is_finite()));
                assert!(obs.spaceling_extras.iter().all(|v| v.is_finite()));
                assert!(obs.geometry.rays.iter().flatten().all(|v| v.is_finite()));
                let p1 = ep1.step(SpacelingControls::default());
                let applied = match &ep1.surface {
                    EpisodeSurface::Flat(f) => f.controls,
                    EpisodeSurface::Planet(p) => p.controls,
                };
                recorded.push(applied);
                if p1.outcome.is_some() {
                    break;
                }
            }
            for ctrl in recorded {
                ep2.step(ctrl);
            }
            assert_eq!(ep1.progress(), ep2.progress());
            assert_eq!(ep1.tick_sample(), ep2.tick_sample());
            assert!(!ep1.render_frame().layers.is_empty());

            // Mirrored entrance shares the exact same flat/planet surface.
            let case_r = SpacelingCase::seeded(seed, pattern, true);
            let ep_r = SpacelingEpisode::new(case_r, SpacelingDriver::Scripted).unwrap();
            assert_eq!(ep_r.is_planet(), is_planet);
            if is_planet {
                checked_planet = true;
            } else {
                checked_flat = true;
            }
            if checked_flat && checked_planet {
                break;
            }
        }
        assert!(checked_flat && checked_planet, "pattern={pattern:?}");
    }
}

#[test]
fn t3_recovery_exercises_water_swimming_and_knockdown_recovery() {
    let mut saw_water_swim = false;
    let mut saw_knockdown = false;
    for seed in 1..=20_u64 {
        let case = SpacelingCase::seeded(seed, SpacelingCoursePattern::SpacelingRecovery, false);
        let mut ep = SpacelingEpisode::new(case, SpacelingDriver::Scripted).unwrap();
        while ep.controls_active() {
            ep.step(SpacelingControls::default());
            if let Some(s) = ep.tick_sample() {
                if s.submerged_fraction > 0.35 {
                    saw_water_swim = true;
                }
                if s.knocked_down {
                    saw_knockdown = true;
                }
            }
        }
        assert_eq!(ep.progress().outcome, Some(ClockDuckOutcome::Exited));
        if saw_water_swim && saw_knockdown {
            break;
        }
    }
    assert!(
        saw_water_swim,
        "T3 Recovery must submerge and swim in water"
    );
    assert!(saw_knockdown, "T3 Recovery must trigger physical knockdown");
}

#[test]
fn t4_carry_grips_and_delivers_cargo_on_both_flat_and_planet() {
    let mut flat_ok = false;
    let mut planet_ok = false;
    for seed in 1..=24_u64 {
        let case = SpacelingCase::seeded(seed, SpacelingCoursePattern::SpacelingCarry, false);
        let mut ep = SpacelingEpisode::new(case, SpacelingDriver::Scripted).unwrap();
        let is_planet = ep.is_planet();
        if (is_planet && planet_ok) || (!is_planet && flat_ok) {
            continue;
        }
        let mut held = false;
        while ep.controls_active() {
            ep.step(SpacelingControls::default());
            if ep.tick_sample().is_some_and(|s| s.holding_cargo) {
                held = true;
            }
        }
        assert!(held, "T4 Carry must grip the dynamic crate (seed={seed})");
        assert_eq!(ep.progress().outcome, Some(ClockDuckOutcome::Exited));
        if is_planet {
            planet_ok = true;
        } else {
            flat_ok = true;
        }
        if flat_ok && planet_ok {
            break;
        }
    }
    assert!(flat_ok && planet_ok);
}
