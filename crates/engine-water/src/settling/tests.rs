use crate::{Boundary, PoolSpec, WaterConfig, WaterError, WaterProfile, WaterWorld};

fn closed_pool(n: usize, dx: f64, bed_y: f64) -> PoolSpec {
    PoolSpec {
        left: 0.0,
        column_width: dx,
        bed: vec![bed_y; n],
        boundaries: [Boundary::Closed; 2],
    }
}

fn fill_uniform(world: &mut WaterWorld, pool: usize, depth: f64) {
    let spec = world.pools()[pool].spec().clone();
    for i in 0..spec.bed.len() {
        let x = spec.left + (i as f64 + 0.5) * spec.column_width;
        world
            .add_to_pool(pool, x, depth * spec.column_width)
            .unwrap();
    }
}

fn roughness(world: &WaterWorld, pool: usize) -> f64 {
    let cols: Vec<_> = world.pools()[pool].columns().collect();
    if cols.len() == 2 {
        return (cols[1].surface - cols[0].surface).abs();
    }
    let mut sum = 0.0;
    let mut count = 0usize;
    for tri in cols.windows(3) {
        let curv = 0.5 * (tri[0].surface - 2.0 * tri[1].surface + tri[2].surface).abs();
        sum += curv * curv;
        count += 1;
    }
    (sum / count.max(1) as f64).sqrt()
}

fn amplitude(world: &WaterWorld, pool: usize) -> f64 {
    let cols: Vec<_> = world.pools()[pool].columns().collect();
    let mean = cols.iter().map(|c| c.surface).sum::<f64>() / cols.len() as f64;
    cols.iter()
        .map(|c| (c.surface - mean).abs())
        .fold(0.0, f64::max)
}

#[test]
fn invalid_settling_coefficients_are_rejected() {
    let spec = vec![closed_pool(8, 1.0, 0.0)];
    for bad in [-0.01, f64::NAN, f64::INFINITY, 1.0e5] {
        for cfg in [
            WaterConfig {
                lateral_viscosity: bad,
                ..WaterConfig::default()
            },
            WaterConfig {
                surface_tension: bad,
                ..WaterConfig::default()
            },
        ] {
            assert_eq!(
                WaterWorld::new(cfg, spec.clone()).err(),
                Some(WaterError::InvalidGeometry)
            );
        }
    }
}

#[test]
fn still_water_equilibrium_holds_on_flat_stepped_and_sloped_beds() {
    // 1. Flat pool
    let mut flat = WaterWorld::new(
        WaterProfile::CandidateV1.apply(WaterConfig::default()),
        vec![closed_pool(16, 1.0, 0.0)],
    )
    .unwrap();
    fill_uniform(&mut flat, 0, 1.5);
    for _ in 0..120 {
        flat.step(1.0 / 60.0).unwrap();
    }
    assert!(amplitude(&flat, 0) < 1e-12);
    assert!(roughness(&flat, 0) < 1e-12);

    // 2. Stepped bed with flat water surface above the step
    let mut stepped = WaterWorld::new(
        WaterProfile::CandidateV1.apply(WaterConfig::default()),
        vec![PoolSpec {
            left: 0.0,
            column_width: 1.0,
            bed: vec![0.0, 0.0, 0.0, 0.5, 0.5, 0.5, 0.0, 0.0],
            boundaries: [Boundary::Closed; 2],
        }],
    )
    .unwrap();
    for (i, bed) in [0.0, 0.0, 0.0, 0.5, 0.5, 0.5, 0.0, 0.0]
        .into_iter()
        .enumerate()
    {
        stepped.add_to_pool(0, i as f64 + 0.5, 1.5 - bed).unwrap();
    }
    for _ in 0..120 {
        stepped.step(1.0 / 60.0).unwrap();
    }
    assert!(amplitude(&stepped, 0) < 1e-12);

    // 3. Sloped ramp holding a level puddle at the low end
    let mut sloped = WaterWorld::new(
        WaterProfile::CandidateV1.apply(WaterConfig::default()),
        vec![closed_pool(10, 1.0, 0.0)],
    )
    .unwrap();
    let edges: Vec<[f64; 2]> = (0..10)
        .map(|i| [i as f64 * 0.2, (i + 1) as f64 * 0.2])
        .collect();
    sloped.configure_sloped_bed(0, &edges).unwrap();
    let level = 1.0;
    for (i, edge) in edges.iter().enumerate() {
        let vol = crate::slopes::area(*edge, 1.0, level);
        if vol > 0.0 {
            sloped.add_to_pool(0, i as f64 + 0.5, vol).unwrap();
        }
    }
    let before: Vec<f64> = sloped.pools()[0].columns().map(|c| c.volume).collect();
    for _ in 0..120 {
        sloped.step(1.0 / 60.0).unwrap();
    }
    let after: Vec<f64> = sloped.pools()[0].columns().map(|c| c.volume).collect();
    for (a, b) in before.iter().zip(&after) {
        assert!(
            (a - b).abs() < 1e-11,
            "sloped equilibrium drifted: {a} -> {b}"
        );
    }
}

#[test]
fn settling_terms_never_bridge_dry_gaps_or_raised_barriers() {
    let mut world = WaterWorld::new(
        WaterProfile::CandidateV1.apply(WaterConfig::default()),
        vec![PoolSpec {
            left: 0.0,
            column_width: 1.0,
            bed: vec![0.0, 0.0, 0.0, 5.0, 0.0, 0.0, 0.0],
            boundaries: [Boundary::Closed; 2],
        }],
    )
    .unwrap();
    // Left puddle at height 1.2, right puddle at height 0.4, separated by dry
    // raised barrier at 5.0.
    for i in 0..3 {
        world.add_to_pool(0, i as f64 + 0.5, 1.2).unwrap();
    }
    for i in 4..7 {
        world.add_to_pool(0, i as f64 + 0.5, 0.4).unwrap();
    }
    for _ in 0..180 {
        world.step(1.0 / 60.0).unwrap();
    }
    let cols: Vec<_> = world.pools()[0].columns().collect();
    let left_vol: f64 = cols[0..3].iter().map(|c| c.volume).sum();
    let right_vol: f64 = cols[4..7].iter().map(|c| c.volume).sum();
    assert!((left_vol - 3.6).abs() < 1e-12);
    assert_eq!(cols[3].volume, 0.0);
    assert!((right_vol - 1.2).abs() < 1e-12);
}

#[test]
fn lateral_viscosity_selectively_damps_short_nyquist_spikes_over_broad_waves() {
    let run_mode = |nyquist: bool, nu: f64| -> (f64, f64) {
        let n = 24;
        let mut world = WaterWorld::new(
            WaterConfig {
                lateral_viscosity: nu,
                ..WaterConfig::default()
            },
            vec![closed_pool(n, 1.0, 0.0)],
        )
        .unwrap();
        for i in 0..n {
            let pert = if nyquist {
                if i % 2 == 0 { 0.15 } else { -0.15 }
            } else {
                0.15 * libm::cos(std::f64::consts::PI * (i as f64 + 0.5) / n as f64)
            };
            world.add_to_pool(0, i as f64 + 0.5, 1.2 + pert).unwrap();
        }
        let initial = amplitude(&world, 0);
        for _ in 0..60 {
            world.step(1.0 / 60.0).unwrap();
        }
        (initial, amplitude(&world, 0))
    };

    let (nyq0_i, nyq0_f) = run_mode(true, 0.0);
    let (nyqv_i, nyqv_f) = run_mode(true, 2.2);
    let (brd0_i, brd0_f) = run_mode(false, 0.0);
    let (brdv_i, brdv_f) = run_mode(false, 2.2);

    let nyq_ratio_base = nyq0_f / nyq0_i;
    let nyq_ratio_visc = nyqv_f / nyqv_i;
    let brd_ratio_base = brd0_f / brd0_i;
    let brd_ratio_visc = brdv_f / brdv_i;

    assert!(
        nyq_ratio_visc < nyq_ratio_base * 0.25,
        "expected strong Nyquist damping: base={nyq_ratio_base:.4}, visc={nyq_ratio_visc:.4}"
    );
    assert!(
        brd_ratio_visc > brd_ratio_base * 0.80,
        "broad wave should remain mostly intact: base={brd_ratio_base:.4}, visc={brd_ratio_visc:.4}"
    );
}

#[test]
fn surface_tension_accelerates_short_capillary_restoring_stably_across_rates() {
    // Measure first zero-crossing of a short standing ripple with and without
    // capillary surface tension (gravity-capillary dispersion check).
    let first_zero_crossing = |sigma: f64, hz: u32| -> f64 {
        let n = 12;
        let mut world = WaterWorld::new(
            WaterConfig {
                damping: 0.0,
                surface_tension: sigma,
                ..WaterConfig::default()
            },
            vec![closed_pool(n, 0.8, 0.0)],
        )
        .unwrap();
        for i in 0..n {
            let phase = libm::cos(std::f64::consts::PI * (i as f64 + 0.5) / 3.0);
            world
                .add_to_pool(0, (i as f64 + 0.5) * 0.8, (1.0 + 0.08 * phase) * 0.8)
                .unwrap();
        }
        let dt = 1.0 / f64::from(hz);
        let sign0 = world.pools()[0].columns().next().unwrap().surface - 1.0;
        for step in 1..=(hz * 2) {
            world.step(dt).unwrap();
            let s = world.pools()[0].columns().next().unwrap().surface - 1.0;
            assert!(
                s.is_finite() && s.abs() < 0.2,
                "unstable at {hz} Hz, sigma={sigma}"
            );
            if s * sign0 <= 0.0 {
                return step as f64 * dt;
            }
        }
        panic!("wave never crossed equilibrium");
    };

    let t_grav = first_zero_crossing(0.0, 60);
    let t_cap_60 = first_zero_crossing(2.5, 60);
    let t_cap_120 = first_zero_crossing(2.5, 120);
    assert!(
        t_cap_60 < t_grav,
        "capillary restoring should shorten quarter-period: cap={t_cap_60:.4}s vs grav={t_grav:.4}s"
    );
    assert!(
        (t_cap_60 - t_cap_120).abs() <= 1.0 / 60.0 + 1e-9,
        "timestep sensitivity too large: 60Hz={t_cap_60:.4}s vs 120Hz={t_cap_120:.4}s"
    );
}

#[test]
fn lateral_viscosity_calms_two_column_digit_puddle_without_choking_deep_drainage() {
    // 1. Two-column thin digit puddle (0.2 m mean depth) disturbed on one side,
    // with drip-held open lips (matching Clock digit cells).
    let settle_digit = |profile: WaterProfile| -> f64 {
        let mut world = WaterWorld::new(
            profile.apply(WaterConfig::default()),
            vec![PoolSpec {
                left: 0.0,
                column_width: 1.0,
                bed: vec![0.0; 2],
                boundaries: [Boundary::Spill { lip: 0.0 }; 2],
            }],
        )
        .unwrap();
        world
            .set_drip_config(
                0,
                Some(crate::DripConfig {
                    target_volume: 10.0,
                    max_delay: 2.0,
                }),
            )
            .unwrap();
        world.add_to_pool(0, 0.5, 0.30).unwrap();
        world.add_to_pool(0, 1.5, 0.10).unwrap();
        let mut late_jump = 0.0;
        for tick in 1..=100 {
            world.step(1.0 / 60.0).unwrap();
            if tick >= 40 {
                late_jump += roughness(&world, 0);
            }
        }
        late_jump / 60.0
    };
    let base_digit = settle_digit(WaterProfile::BaselineV1);
    let calm_digit = settle_digit(WaterProfile::CandidateV1);
    assert!(
        calm_digit < base_digit * 0.25,
        "two-column digit puddle should settle much faster: base={base_digit:.5}, calm={calm_digit:.5}"
    );

    // 2. Deep open tank (20 m depth) draining freely over a spill lip.
    let drain_deep = |profile: WaterProfile| -> f64 {
        let mut world = WaterWorld::new(
            profile.apply(WaterConfig {
                max_parcels: 512,
                exit_y: -30.0,
                ..WaterConfig::default()
            }),
            vec![PoolSpec {
                left: 0.0,
                column_width: 1.0,
                bed: vec![0.0; 16],
                boundaries: [Boundary::Closed, Boundary::Spill { lip: 0.0 }],
            }],
        )
        .unwrap();
        fill_uniform(&mut world, 0, 20.0);
        for _ in 0..180 {
            world.step(1.0 / 60.0).unwrap();
        }
        let s = world.stats();
        assert!((s.injected - (s.pooled + s.in_flight + s.drained + s.reclaimed)).abs() < 1e-8);
        s.drained
    };
    let d_base = drain_deep(WaterProfile::BaselineV1);
    let d_cand = drain_deep(WaterProfile::CandidateV1);
    let rel = ((d_cand - d_base) / d_base).abs();
    assert!(
        rel < 0.05,
        "deep drainage changed too much: base={d_base:.3}, cand={d_cand:.3} ({:.1}%)",
        rel * 100.0
    );
}

#[test]
fn candidate_profile_replays_deterministically_across_rates_and_keeps_storage_stable() {
    let run = |hz: u32| -> (f64, f64, f64) {
        let mut world = WaterWorld::new(
            WaterProfile::CandidateV1.apply(WaterConfig {
                impact_response: 0.25,
                max_parcels: 256,
                ..WaterConfig::default()
            }),
            vec![closed_pool(20, 1.0, 0.0)],
        )
        .unwrap();
        fill_uniform(&mut world, 0, 1.2);
        world.add_to_pool(0, 10.5, 0.6).unwrap();
        let parcel_ptr = world.parcels().as_ptr();
        let dt = 1.0 / f64::from(hz);
        for _ in 0..(hz * 3) {
            world.step(dt).unwrap();
            assert_eq!(
                world.parcels().as_ptr(),
                parcel_ptr,
                "unexpected parcel reallocation"
            );
        }
        let s = world.stats();
        let err = (s.injected - (s.pooled + s.in_flight + s.drained + s.reclaimed)).abs();
        assert!(err < 1e-10);
        (s.pooled, amplitude(&world, 0), roughness(&world, 0))
    };

    let r60_a = run(60);
    let r60_b = run(60);
    assert_eq!(r60_a, r60_b);
    let r30 = run(30);
    let r120 = run(120);
    assert!((r60_a.0 - r30.0).abs() < 1e-10);
    assert!((r60_a.0 - r120.0).abs() < 1e-10);
    assert!((r60_a.1 - r120.1).abs() < 0.02);
    assert!((r60_a.2 - r120.2).abs() < 0.01);
}

#[test]
fn deep_draining_tank_avoids_capillary_dispersive_overshoot() {
    // Portrait Aquarium scale: 180 m deep over 64 x 1.06 m columns draining
    // through an open lip. Airy deep-water attenuation must keep capillary
    // restoring strictly sub-gravity so no dispersive undular bore climbs
    // above the initial tank surface.
    let mut world = WaterWorld::new(
        WaterProfile::CandidateV1.apply(WaterConfig {
            exit_y: -20.0,
            max_parcels: 512,
            ..WaterConfig::default()
        }),
        vec![PoolSpec {
            left: 0.0,
            column_width: 1.06,
            bed: vec![0.0; 64],
            boundaries: [Boundary::Closed, Boundary::Spill { lip: 0.0 }],
        }],
    )
    .unwrap();
    let initial_depth = 180.0;
    fill_uniform(&mut world, 0, initial_depth);
    let mut max_surface = initial_depth;
    for _ in 0..90 {
        world.step(1.0 / 60.0).unwrap();
        for c in world.pools()[0].columns() {
            max_surface = max_surface.max(c.surface);
        }
    }
    assert!(
        max_surface <= initial_depth + 0.25,
        "deep draining tank developed capillary undular-bore overshoot: max={max_surface:.3} > {initial_depth:.3}"
    );
}

#[test]
fn settling_mechanical_energy_stays_bounded_and_pause_replay_is_bit_exact() {
    let pool_energy = |world: &WaterWorld| -> f64 {
        let pool = &world.pools()[0];
        let g = world.gravity();
        let dx = pool.spec().column_width;
        let mean_h =
            pool.columns().map(|c| c.surface - c.bed).sum::<f64>() / pool.spec().bed.len() as f64;
        // Gravitational potential energy above flat equilibrium + face kinetic energy.
        let pe: f64 = pool
            .columns()
            .map(|c| {
                let dh = (c.surface - c.bed) - mean_h;
                0.5 * g * dx * dh * dh
            })
            .sum();
        let ke: f64 = pool
            .columns()
            .map(|c| {
                let h = (c.surface - c.bed).max(0.0);
                0.5 * h * dx * c.velocity * c.velocity
            })
            .sum();
        pe + ke
    };

    let run = |profile: WaterProfile, with_pauses: bool| -> (f64, f64, f64, f64, WaterWorld) {
        let mut world = WaterWorld::new(
            profile.apply(WaterConfig {
                damping: 0.369,
                max_parcels: 128,
                ..WaterConfig::default()
            }),
            vec![closed_pool(24, 1.0, 0.0)],
        )
        .unwrap();
        for i in 0..24 {
            let bump = if i == 11 || i == 12 {
                0.55
            } else if i % 2 == 0 {
                0.10
            } else {
                -0.10
            };
            world.add_to_pool(0, i as f64 + 0.5, 1.2 + bump).unwrap();
        }
        let e0 = pool_energy(&world);
        let mut e_max = e0;
        for tick in 1..=240 {
            if with_pauses && tick % 40 == 0 {
                assert!(world.step(0.0).is_err());
            }
            world.step(1.0 / 60.0).unwrap();
            e_max = e_max.max(pool_energy(&world));
        }
        let e_end = pool_energy(&world);
        let s = world.stats();
        let err = (s.injected - (s.pooled + s.in_flight + s.drained + s.reclaimed)).abs();
        assert!(err < 1e-10);
        (e0, e_max, e_end, roughness(&world, 0), world)
    };

    let (b_e0, _b_max, b_end, b_rgh, _) = run(WaterProfile::BaselineV1, false);
    let (c_e0, c_max, c_end, c_rgh, c_a) = run(WaterProfile::CandidateV1, false);
    let (_, _, c_end_p, _, c_b) = run(WaterProfile::CandidateV1, true);

    assert!((b_e0 - c_e0).abs() < 1e-12);
    // Candidate settling must remain dissipative (never invent mechanical energy).
    assert!(
        c_max <= c_e0 * 1.02 + 1e-6,
        "candidate energy grew above initial energy: e0={c_e0:.4} max={c_max:.4}"
    );
    assert!(
        c_end < b_end,
        "candidate should dissipate residual slosh energy faster than baseline: cand={c_end:.6} base={b_end:.6}"
    );
    assert!(c_rgh < b_rgh * 0.25);
    // Zero-dt pause steps must replay bit-identically.
    assert_eq!(c_end, c_end_p);
    assert_eq!(c_a.stats(), c_b.stats());
    for (ca, cb) in c_a.pools()[0].columns().zip(c_b.pools()[0].columns()) {
        assert_eq!(ca.volume.to_bits(), cb.volume.to_bits());
        assert_eq!(ca.velocity.to_bits(), cb.velocity.to_bits());
    }
}

#[test]
fn settling_is_consistent_across_column_resolutions() {
    // Same physical 24 m closed basin with a smooth 2-wavelength wave + bump
    // discretized across 16, 32, and 64 columns (4x resolution span).
    // Grid-normalized viscosity (m^2/s) and capillary tension (m^3/s^2) must
    // preserve volume, keep energy bounded, and converge to comparable late
    // amplitude without instability at finer dx.
    let run_res = |cols: usize| -> (f64, f64, f64) {
        let width = 24.0;
        let dx = width / cols as f64;
        let mut world = WaterWorld::new(
            WaterProfile::CandidateV1.apply(WaterConfig {
                damping: 0.369,
                max_parcels: 128,
                ..WaterConfig::default()
            }),
            vec![closed_pool(cols, dx, 0.0)],
        )
        .unwrap();
        for i in 0..cols {
            let x = (i as f64 + 0.5) * dx;
            let wave = 0.25 * libm::cos(std::f64::consts::TAU * x / width);
            world.add_to_pool(0, x, (1.5 + wave) * dx).unwrap();
        }
        let mut peak_amp = 0.0_f64;
        for _ in 0..180 {
            world.step(1.0 / 60.0).unwrap();
            peak_amp = peak_amp.max(amplitude(&world, 0));
        }
        let s = world.stats();
        let err = (s.injected - (s.pooled + s.in_flight + s.drained + s.reclaimed)).abs();
        assert!(err < 1e-10, "cols={cols}: conservation err={err}");
        (peak_amp, amplitude(&world, 0), roughness(&world, 0))
    };

    let (p16, end16, r16) = run_res(16);
    let (p32, end32, r32) = run_res(32);
    let (p64, end64, r64) = run_res(64);
    assert!(
        (p16 - p32).abs() < 0.05 && (p32 - p64).abs() < 0.03,
        "peak wave amplitude diverged across resolutions: 16={p16:.4} 32={p32:.4} 64={p64:.4}"
    );
    assert!(
        (end16 - end32).abs() < 0.04 && (end32 - end64).abs() < 0.03,
        "late wave amplitude diverged across resolutions: 16={end16:.4} 32={end32:.4} 64={end64:.4}"
    );
    assert!(
        r16 < 0.05 && r32 < 0.05 && r64 < 0.05,
        "unexpected roughness growth at finer dx: 16={r16:.4} 32={r32:.4} 64={r64:.4}"
    );
}
