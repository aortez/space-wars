use crate::{
    Boundary, DropletShape, Parcel, ParcelForm, PoolSpec, SolidBox, StreamBreakupConfig,
    WaterConfig, WaterError, WaterProfile, WaterWorld,
};
use engine_core::Vec2;

fn poly_area(pts: &[Vec2]) -> f64 {
    let anchor = pts[0];
    pts.iter()
        .zip(pts.iter().cycle().skip(1))
        .map(|(a, b)| {
            let a = *a - anchor;
            let b = *b - anchor;
            f64::from(a.x) * f64::from(b.y) - f64::from(a.y) * f64::from(b.x)
        })
        .sum::<f64>()
        * 0.5
}

fn is_convex_ccw(pts: &[Vec2]) -> bool {
    let n = pts.len();
    (0..n).all(|i| {
        let a = pts[(i + 1) % n] - pts[i];
        let b = pts[(i + 2) % n] - pts[(i + 1) % n];
        a.x * b.y - a.y * b.x >= -1e-5
    })
}

fn assert_conserved(world: &WaterWorld) {
    let s = world.stats();
    let accounted = s.pooled + s.in_flight + s.drained + s.reclaimed;
    let err = (s.injected - accounted).abs();
    assert!(
        err <= 1e-8 * s.injected.max(1.0),
        "volume drift: injected={} accounted={} err={err}",
        s.injected,
        accounted
    );
}

#[test]
fn invalid_stream_breakup_config_is_rejected() {
    let spec = vec![PoolSpec {
        left: 0.0,
        column_width: 1.0,
        bed: vec![0.0; 4],
        boundaries: [Boundary::Closed; 2],
    }];
    let bad_configs = [
        StreamBreakupConfig {
            max_drop_aspect: 0.9,
            ..StreamBreakupConfig::default()
        },
        StreamBreakupConfig {
            max_drop_aspect: 3.0,
            ..StreamBreakupConfig::default()
        },
        StreamBreakupConfig {
            max_drop_aspect: f64::NAN,
            ..StreamBreakupConfig::default()
        },
        StreamBreakupConfig {
            thinning_capillary_ratio: 0.01,
            ..StreamBreakupConfig::default()
        },
        StreamBreakupConfig {
            thinning_capillary_ratio: 2.5,
            ..StreamBreakupConfig::default()
        },
        StreamBreakupConfig {
            breakup_time_scale: 0.1,
            ..StreamBreakupConfig::default()
        },
        StreamBreakupConfig {
            breakup_time_scale: 25.0,
            ..StreamBreakupConfig::default()
        },
        StreamBreakupConfig {
            max_split_drops: 0,
            ..StreamBreakupConfig::default()
        },
        StreamBreakupConfig {
            max_split_drops: 5,
            ..StreamBreakupConfig::default()
        },
    ];
    for bad in bad_configs {
        let cfg = WaterConfig {
            stream_breakup: Some(bad),
            ..WaterConfig::default()
        };
        assert_eq!(
            WaterWorld::new(cfg, spec.clone()).err(),
            Some(WaterError::InvalidGeometry)
        );
    }
}

#[test]
fn droplet_shape_preserves_exact_area_stays_compact_and_smooth_across_apex() {
    let mut world = WaterWorld::new(
        WaterProfile::CandidateV1.apply(WaterConfig {
            exit_y: -50.0,
            max_parcels: 32,
            ..WaterConfig::default()
        }),
        vec![PoolSpec {
            left: -20.0,
            column_width: 1.0,
            bed: vec![-20.0; 40],
            boundaries: [Boundary::Closed; 2],
        }],
    )
    .unwrap();

    // Small fast raindrop and upward splash passing through its apex (vy = 0).
    let rain_vol = 0.08;
    let splash_vol = 0.25;
    world
        .add_falling(Parcel {
            position: Vec2::new(-5.0, 20.0),
            velocity: Vec2::new(0.0, -30.0),
            volume: rain_vol,
            duration: 0.087,
            horizontal_bounds: None,
        })
        .unwrap();
    world
        .add_falling(Parcel {
            position: Vec2::new(5.0, -10.0),
            velocity: Vec2::new(1.5, 12.0),
            volume: splash_vol,
            duration: 0.087,
            horizontal_bounds: None,
        })
        .unwrap();

    let mut saw_apex = false;
    let mut prev_aspect: Option<f32> = None;
    for _ in 0..120 {
        for i in 0..world.parcels().len() {
            let p = world.parcels()[i];
            let Some(ParcelForm::Droplet(drop)) = world.parcel_form(i) else {
                panic!("isolated rain/splash parcel must remain a compact Droplet");
            };
            let outline = drop.outline();
            assert!(is_convex_ccw(&outline));
            let area = poly_area(&outline);
            assert!(
                (area - p.volume).abs() <= p.volume * 1e-4,
                "droplet area mismatch: {area} vs {}",
                p.volume
            );
            assert!(
                drop.aspect_ratio() >= 1.0 - 1e-5 && drop.aspect_ratio() <= 1.65 + 1e-4,
                "droplet aspect out of bounds: {}",
                drop.aspect_ratio()
            );
            if p.position.x > 0.0 {
                if p.velocity.y.abs() < 0.6 {
                    saw_apex = true;
                    assert!(
                        drop.aspect_ratio() < 1.25,
                        "splash near apex should be nearly round, got {}",
                        drop.aspect_ratio()
                    );
                }
                if let Some(prev) = prev_aspect {
                    assert!(
                        (drop.aspect_ratio() - prev).abs() < 0.08,
                        "aspect jumped discontinuously: {prev} -> {}",
                        drop.aspect_ratio()
                    );
                }
                prev_aspect = Some(drop.aspect_ratio());
            }
        }
        world.step(1.0 / 60.0).unwrap();
        assert_conserved(&world);
    }
    assert!(saw_apex, "expected splash to pass through apex");

    // Exact rest (v = 0) produces an exact isotropic octagon with area == volume.
    let rest = DropletShape::from_parcel(
        Parcel {
            position: Vec2::ZERO,
            velocity: Vec2::ZERO,
            volume: 0.5,
            duration: 1.0 / 60.0,
            horizontal_bounds: None,
        },
        18.0,
        1.65,
    );
    assert!((rest.aspect_ratio() - 1.0).abs() < 1e-6);
    assert!((poly_area(&rest.outline()) - 0.5).abs() < 1e-5);
}

#[test]
fn fed_continuous_outfall_stays_connected_then_breaks_up_conservatively_after_shutoff() {
    let mut world = WaterWorld::new(
        WaterProfile::CandidateV1.apply(WaterConfig {
            exit_y: -30.0,
            max_parcels: 256,
            ..WaterConfig::default()
        }),
        vec![
            PoolSpec {
                left: -8.0,
                column_width: 8.0,
                bed: vec![0.0],
                boundaries: [Boundary::Closed, Boundary::Spill { lip: 0.0 }],
            },
            PoolSpec {
                left: 0.0,
                column_width: 1.0,
                bed: vec![-16.0; 24],
                boundaries: [Boundary::Closed; 2],
            },
        ],
    )
    .unwrap();

    // Feed at thick 2.2 m depth for 90 ticks: waterfall stays connected.
    let target = 2.2 * 8.0;
    let mut fed_streams = 0usize;
    for _ in 0..90 {
        let cur = world.pools()[0].columns().next().unwrap().volume;
        if cur < target {
            world.add_to_pool(0, -4.0, target - cur).unwrap();
        }
        world.step(1.0 / 60.0).unwrap();
        assert_conserved(&world);
        for i in 0..world.parcels().len() {
            if matches!(world.parcel_form(i), Some(ParcelForm::Stream(_))) {
                fed_streams += 1;
            }
        }
    }
    assert!(fed_streams > 100, "fed waterfall must stay connected");
    assert_eq!(
        world.stats().stream_breakups,
        0,
        "thick fed waterfall must not break up spuriously"
    );

    // Shut off source and let the thinning waterfall drain into the collector.
    let mut separated_droplets = 0usize;
    for _ in 0..360 {
        world.step(1.0 / 60.0).unwrap();
        assert_conserved(&world);
        for i in 0..world.parcels().len() {
            if matches!(world.parcel_form(i), Some(ParcelForm::Droplet(_))) {
                separated_droplets += 1;
            }
        }
    }
    let stats = world.stats();
    assert!(
        stats.stream_breakups > 0,
        "thinning shutoff stream should separate into drops"
    );
    assert!(stats.stream_breakup_drops > 0);
    assert!(separated_droplets > 0);
}

#[test]
fn short_consecutive_thin_slices_coalesce_conservatively_to_rayleigh_plateau_wavelength() {
    let mut world = WaterWorld::new(
        WaterConfig {
            surface_tension: 4.0,
            stream_breakup: Some(StreamBreakupConfig::default()),
            exit_y: -50.0,
            max_parcels: 32,
            ..WaterConfig::default()
        },
        vec![PoolSpec {
            left: -10.0,
            column_width: 2.0,
            bed: vec![-40.0; 10],
            boundaries: [Boundary::Closed; 2],
        }],
    )
    .unwrap();

    // Four consecutive 0.22 m slices (thickness = 0.16 m -> lambda_RP = 0.72 m;
    // combined arc = 0.88 m >= 0.72 m) from the same outlet should coalesce into
    // 1 finite drop with exact volume, centroid, momentum and dissipative KE.
    let mut vol_before = 0.0;
    let mut pos_before = Vec2::ZERO;
    let mut mom_before = Vec2::ZERO;
    let mut ke_before = 0.0;
    for k in 0..4u64 {
        let y_top = 10.0 - k as f32 * 0.22;
        let y_bot = y_top - 0.22;
        let vy = -12.0 - k as f32 * 0.3;
        let vol = 0.22 * 0.16;
        let pos = Vec2::new(0.0, 0.5 * (y_top + y_bot));
        let vel = Vec2::new(1.5, vy);
        let tail = crate::spill::Section {
            position: Vec2::new(0.0, y_top),
            velocity: vel,
            flow: vol / (1.0 / 60.0),
            material_offset: None,
        };
        let head = crate::spill::Section {
            position: Vec2::new(0.0, y_bot),
            velocity: vel,
            flow: vol / (1.0 / 60.0),
            material_offset: None,
        };
        world.injected += vol;
        world.parcels.push(Parcel {
            position: pos,
            velocity: vel,
            volume: vol,
            duration: 1.0 / 60.0,
            horizontal_bounds: None,
        });
        world.spills.push(Some(crate::spill::Spill {
            sheet: None,
            source: crate::SpillSource::Outlet { pool: 0, edge: 1 },
            tick: 10 + k,
            upstream_end: None,
            tail,
            head,
            breakup_age: 1.0,
        }));
        vol_before += vol;
        pos_before += pos * vol as f32;
        mom_before += vel * vol as f32;
        ke_before += 0.5 * vol * f64::from(vel.length_squared());
    }
    world.tick = 20;
    world.emitted_this_tick[0][1] = true;

    world.step_stream_breakup(1.0 / 60.0);

    assert_eq!(
        world.parcels.len(),
        1,
        "expected 4 short slices to coalesce into 1 finite drop"
    );
    assert_eq!(world.stats().stream_breakups, 4);
    assert_eq!(world.stats().stream_breakup_drops, 1);
    assert!(matches!(world.parcel_form(0), Some(ParcelForm::Droplet(_))));
    let drop = world.parcels[0];
    assert!((drop.volume - vol_before).abs() < 1e-12);
    assert!((drop.position - pos_before / vol_before as f32).length() < 1e-5);
    assert!((drop.velocity * drop.volume as f32 - mom_before).length() < 1e-5);
    let ke_after = 0.5 * drop.volume * f64::from(drop.velocity.length_squared());
    assert!(
        ke_after <= ke_before + 1e-12,
        "inelastic coalescence must not invent kinetic energy: {ke_before} -> {ke_after}"
    );
    assert_conserved(&world);
}

#[test]
fn multi_drop_split_conserves_volume_centroid_momentum_and_bounds_energy() {
    let mut world = WaterWorld::new(
        WaterConfig {
            surface_tension: 4.0,
            stream_breakup: Some(StreamBreakupConfig {
                max_drop_aspect: 1.65,
                thinning_capillary_ratio: 1.5,
                breakup_time_scale: 0.25,
                max_split_drops: 3,
                retain_released_sheets: true,
            }),
            exit_y: -50.0,
            max_parcels: 32,
            ..WaterConfig::default()
        },
        vec![PoolSpec {
            left: -10.0,
            column_width: 2.0,
            bed: vec![-40.0; 10],
            boundaries: [Boundary::Closed; 2],
        }],
    )
    .unwrap();

    // Synthesize one long slender connected stream slice in flight.
    let tail = crate::spill::Section {
        position: Vec2::new(0.0, 2.0),
        velocity: Vec2::new(1.0, -8.0),
        flow: 0.4,
        material_offset: None,
    };
    let head = crate::spill::Section {
        position: Vec2::new(0.0, 0.0),
        velocity: Vec2::new(1.0, -10.0),
        flow: 0.4,
        material_offset: None,
    };
    let volume = 0.08; // length = 2.0 m, thickness = 0.04 m -> desired = round(2 / (3.5 * 0.04)) clamped to 3
    let parcel = Parcel {
        position: Vec2::new(0.0, 1.0),
        velocity: Vec2::new(1.0, -9.0),
        volume,
        duration: 0.2,
        horizontal_bounds: None,
    };
    world.injected += volume;
    world.parcels.push(parcel);
    world.spills.push(Some(crate::spill::Spill {
        sheet: None,
        source: crate::SpillSource::Outlet { pool: 0, edge: 1 },
        tick: 0,
        upstream_end: None,
        tail,
        head,
        breakup_age: 1.0,
    }));
    world.tick = 1;

    let ke_before = 0.5 * volume * f64::from(parcel.velocity.length_squared());
    world.step_stream_breakup(1.0 / 60.0);

    assert_eq!(
        world.parcels.len(),
        3,
        "expected 3-way Rayleigh-Plateau split"
    );
    assert_eq!(world.stats().stream_breakups, 1);
    assert_eq!(world.stats().stream_breakup_drops, 3);
    assert!(
        (0..3).all(|i| matches!(world.parcel_form(i), Some(ParcelForm::Droplet(_)))),
        "all split pieces must be compact droplets"
    );

    let sum_vol: f64 = world.parcels.iter().map(|p| p.volume).sum();
    let centroid = world
        .parcels
        .iter()
        .fold(Vec2::ZERO, |acc, p| acc + p.position * p.volume as f32)
        / sum_vol as f32;
    let momentum = world
        .parcels
        .iter()
        .fold(Vec2::ZERO, |acc, p| acc + p.velocity * p.volume as f32);
    let ke_after: f64 = world
        .parcels
        .iter()
        .map(|p| 0.5 * p.volume * f64::from(p.velocity.length_squared()))
        .sum();
    let dv_sq = f64::from((head.velocity - tail.velocity).length_squared());

    assert!((sum_vol - volume).abs() < 1e-12);
    assert!((centroid - parcel.position).length() < 1e-5);
    assert!((momentum - parcel.velocity * volume as f32).length() < 1e-5);
    let dke = ke_after - ke_before;
    assert!(
        dke >= -1e-9 && dke <= (1.0 / 24.0) * volume * dv_sq + 1e-9,
        "unexpected kinetic energy change {dke} (bound {})",
        (1.0 / 24.0) * volume * dv_sq
    );
}

#[test]
fn stream_breakup_is_rate_consistent_across_30_60_120_hz() {
    let run = |hz: u32| -> (u64, f64) {
        let mut world = WaterWorld::new(
            WaterProfile::CandidateV1.apply(WaterConfig {
                exit_y: -30.0,
                max_parcels: 512,
                ..WaterConfig::default()
            }),
            vec![
                PoolSpec {
                    left: -4.0,
                    column_width: 4.0,
                    bed: vec![0.0],
                    boundaries: [Boundary::Closed, Boundary::Spill { lip: 0.0 }],
                },
                PoolSpec {
                    left: 0.0,
                    column_width: 1.0,
                    bed: vec![-18.0; 24],
                    boundaries: [Boundary::Closed; 2],
                },
            ],
        )
        .unwrap();
        // Thin trickling pool (0.28 m deep) draining freely.
        world.add_to_pool(0, -2.0, 0.28 * 4.0).unwrap();
        let dt = 1.0 / f64::from(hz);
        let mut first_breakup_time = None;
        for step in 1..=(hz * 3) {
            world.step(dt).unwrap();
            assert_conserved(&world);
            if first_breakup_time.is_none() && world.stats().stream_breakups > 0 {
                first_breakup_time = Some(step as f64 * dt);
            }
        }
        (
            world.stats().stream_breakups,
            first_breakup_time.expect("thin stream must break up"),
        )
    };
    let (b30, t30) = run(30);
    let (b60, t60) = run(60);
    let (b120, t120) = run(120);
    assert!(b30 > 0 && b60 > 0 && b120 > 0);
    assert!(
        (t60 - t120).abs() < 0.08 && (t30 - t60).abs() < 0.12,
        "breakup onset drifted across rates: 30Hz={t30:.3}s 60Hz={t60:.3}s 120Hz={t120:.3}s"
    );
}

#[test]
fn capacity_exhaustion_preserves_reserved_release_slots_and_never_drops_volume() {
    let mut world = WaterWorld::new(
        WaterProfile::CandidateV1.apply(WaterConfig {
            exit_y: -30.0,
            max_parcels: 10,
            reserved_release_parcels: 4,
            ..WaterConfig::default()
        }),
        vec![
            PoolSpec {
                left: -4.0,
                column_width: 2.0,
                bed: vec![0.0; 2],
                boundaries: [Boundary::Closed, Boundary::Spill { lip: 0.0 }],
            },
            PoolSpec {
                left: 4.0,
                column_width: 2.0,
                bed: vec![0.0; 2],
                boundaries: [Boundary::Closed; 2],
            },
        ],
    )
    .unwrap();
    world.add_to_pool(0, -3.0, 0.5).unwrap();
    world.add_to_pool(0, -1.0, 0.5).unwrap();
    world.add_to_pool(1, 5.0, 0.6).unwrap();
    world.add_to_pool(1, 7.0, 0.6).unwrap();

    for _ in 0..90 {
        world.step(1.0 / 60.0).unwrap();
        assert_conserved(&world);
        assert!(
            world.parcels().len() <= 6,
            "stream breakup must never consume reserved_release_parcels: len={}",
            world.parcels().len()
        );
    }
    // Disabling both wet supports must still fit in the reserved release slots.
    world.set_pool_supports(&[false, false]).unwrap();
    assert_conserved(&world);
    assert!(world.parcels().len() <= 10);
}

#[test]
fn released_wet_strips_and_deep_sheets_retain_sheet_role_without_reconnecting() {
    let mut world = WaterWorld::new(
        WaterProfile::CandidateV1.apply(WaterConfig {
            exit_y: -40.0,
            max_parcels: 64,
            reserved_release_parcels: 8,
            ..WaterConfig::default()
        }),
        vec![
            PoolSpec {
                left: -2.0,
                column_width: 2.0,
                bed: vec![10.0; 2],
                boundaries: [Boundary::Spill { lip: 10.0 }; 2],
            },
            PoolSpec {
                left: -10.0,
                column_width: 2.0,
                bed: vec![-20.0; 10],
                boundaries: [Boundary::Closed; 2],
            },
        ],
    )
    .unwrap();
    world.add_to_pool(0, -1.0, 1.4).unwrap();
    world.add_to_pool(0, 1.0, 1.0).unwrap();
    world.set_pool_supports(&[false, true]).unwrap();
    assert_eq!(world.parcels().len(), 2);
    for i in 0..2 {
        assert_eq!(
            world.spill_source(i),
            Some(crate::SpillSource::Release { pool: 0 })
        );
        let Some(ParcelForm::Sheet(ribbon)) = world.parcel_form(i) else {
            panic!("released wet strip must keep Sheet form, not collapse to Droplet");
        };
        let area: f64 = ribbon.quads().iter().map(|q| poly_area(q)).sum();
        assert!((area - world.parcels()[i].volume).abs() < 1e-4);
    }
    // Let the sheets fall clear of y = 10, then re-enable pool 0: the reborn
    // support must stay dry and cannot reconnect to the falling sheets.
    for tick in 0..40 {
        if tick == 20 {
            world.set_pool_supports(&[true, true]).unwrap();
        }
        world.step(1.0 / 60.0).unwrap();
        assert_conserved(&world);
        for i in 0..world.parcels().len() {
            assert!(
                matches!(world.parcel_form(i), Some(ParcelForm::Sheet(_))),
                "released sheet should stay Sheet while falling at tick {tick}"
            );
        }
    }
    assert_eq!(
        world.pools()[0].columns().map(|c| c.volume).sum::<f64>(),
        0.0
    );
    for _ in 0..180 {
        world.step(1.0 / 60.0).unwrap();
        assert_conserved(&world);
    }
    let collected: f64 = world.pools()[1].columns().map(|c| c.volume).sum();
    assert!((collected - 2.4).abs() < 1e-8);
}

#[test]
fn opposing_outfalls_mix_without_double_counting_and_deep_sheets_stay_sheets() {
    for retain in [false, true] {
        let mut world = WaterWorld::new(
            WaterProfile::CandidateV1.apply(WaterConfig {
                mix_spills: true,
                retain_spill_shapes: retain,
                exit_y: -40.0,
                max_parcels: 256,
                ..WaterConfig::default()
            }),
            vec![
                PoolSpec {
                    left: -14.0,
                    column_width: 4.0,
                    bed: vec![0.0; 3],
                    boundaries: [Boundary::Closed, Boundary::Spill { lip: 0.0 }],
                },
                PoolSpec {
                    left: 2.0,
                    column_width: 4.0,
                    bed: vec![0.0; 3],
                    boundaries: [Boundary::Spill { lip: 0.0 }, Boundary::Closed],
                },
                PoolSpec {
                    left: -20.0,
                    column_width: 2.0,
                    bed: vec![-25.0; 20],
                    boundaries: [Boundary::Closed; 2],
                },
            ],
        )
        .unwrap();
        let depth = if retain { 12.0 } else { 3.0 };
        for side in 0..2 {
            let spec = world.pools()[side].spec().clone();
            for i in 0..spec.bed.len() {
                world
                    .add_to_pool(
                        side,
                        spec.left + (i as f64 + 0.5) * spec.column_width,
                        depth * spec.column_width,
                    )
                    .unwrap();
            }
        }
        let mut saw_sheet = false;
        let mut saw_stream = false;
        for _ in 0..120 {
            world.step(1.0 / 60.0).unwrap();
            assert_conserved(&world);
            // Every parcel has exactly one authoritative ParcelForm whose area
            // matches its volume (no duplicate topology counting).
            let mut form_vol = 0.0;
            for i in 0..world.parcels().len() {
                match world.parcel_form(i).unwrap() {
                    ParcelForm::Droplet(d) => {
                        form_vol += poly_area(&d.outline());
                    }
                    ParcelForm::Stream(r) => {
                        saw_stream = true;
                        form_vol += r.quads().iter().map(|q| poly_area(q)).sum::<f64>();
                    }
                    ParcelForm::Sheet(r) => {
                        saw_sheet = true;
                        form_vol += r.quads().iter().map(|q| poly_area(q)).sum::<f64>();
                    }
                }
            }
            let in_flight = world.stats().in_flight;
            assert!(
                (form_vol - in_flight).abs() <= in_flight.max(1.0) * 1e-3,
                "rendered form area {form_vol} diverged from in_flight {in_flight}"
            );
        }
        assert!(
            world.stats().spill_merges > 0,
            "opposing outfalls should mix"
        );
        assert!(saw_stream);
        if retain {
            assert!(saw_sheet, "deep retained mixing should produce Sheet forms");
        }
    }
}

#[test]
fn split_respects_solid_boxes_channel_bounds_and_keeps_storage_stable() {
    let mut world = WaterWorld::new(
        WaterConfig {
            surface_tension: 4.0,
            stream_breakup: Some(StreamBreakupConfig {
                max_drop_aspect: 1.65,
                thinning_capillary_ratio: 1.5,
                breakup_time_scale: 0.25,
                max_split_drops: 3,
                retain_released_sheets: true,
            }),
            exit_y: -50.0,
            max_parcels: 32,
            ..WaterConfig::default()
        },
        vec![PoolSpec {
            left: -10.0,
            column_width: 2.0,
            bed: vec![-40.0; 10],
            boundaries: [Boundary::Closed; 2],
        }],
    )
    .unwrap();
    // Place a solid box right below the parcel center so a 3-way split would cross it.
    world
        .set_solid_boxes(&[SolidBox::new(Vec2::new(0.0, 0.4), Vec2::new(2.0, 0.2), 0.0).unwrap()])
        .unwrap();
    let parcel_ptr = world.parcels.as_ptr();
    let spill_ptr = world.spills.as_ptr();

    let tail = crate::spill::Section {
        position: Vec2::new(0.0, 2.0),
        velocity: Vec2::new(0.0, -8.0),
        flow: 0.4,
        material_offset: None,
    };
    let head = crate::spill::Section {
        position: Vec2::new(0.0, 0.0),
        velocity: Vec2::new(0.0, -10.0),
        flow: 0.4,
        material_offset: None,
    };
    world.injected += 0.08;
    world.parcels.push(Parcel {
        position: Vec2::new(0.0, 1.0),
        velocity: Vec2::new(0.0, -9.0),
        volume: 0.08,
        duration: 0.2,
        horizontal_bounds: Some([-0.5, 0.5]),
    });
    world.spills.push(Some(crate::spill::Spill {
        sheet: None,
        source: crate::SpillSource::Outlet { pool: 0, edge: 1 },
        tick: 0,
        upstream_end: None,
        tail,
        head,
        breakup_age: 1.0,
    }));
    world.tick = 1;

    world.step_stream_breakup(1.0 / 60.0);
    // Solid clearance blocks the 3-way split and falls back cleanly to 1 in-place drop.
    assert_eq!(world.parcels.len(), 1);
    assert!(matches!(world.parcel_form(0), Some(ParcelForm::Droplet(_))));
    assert_eq!(world.parcels.as_ptr(), parcel_ptr);
    assert_eq!(world.spills.as_ptr(), spill_ptr);
    assert_conserved(&world);
}

#[test]
fn thin_trickle_coalesces_instead_of_multiplying_parcels_into_capacity_starvation() {
    // Thin sustained trickle from two opposing open lips (Meltdown opening
    // regime): short single-tick slices must coalesce rather than splitting
    // 1->3 into subpixel dust and crowding out moving-bed / outlet capacity.
    let mut world = WaterWorld::new(
        WaterProfile::CandidateV1.apply(WaterConfig {
            exit_y: -40.0,
            max_parcels: 120,
            ..WaterConfig::default()
        }),
        vec![
            PoolSpec {
                left: -20.0,
                column_width: 1.0,
                bed: vec![0.0; 18],
                boundaries: [Boundary::Closed, Boundary::Spill { lip: 0.0 }],
            },
            PoolSpec {
                left: 2.0,
                column_width: 1.0,
                bed: vec![0.0; 18],
                boundaries: [Boundary::Spill { lip: 0.0 }, Boundary::Closed],
            },
        ],
    )
    .unwrap();
    for tick in 0..180 {
        if tick % 3 == 0 {
            world.add_to_pool(0, -2.5, 0.04).unwrap();
            world.add_to_pool(1, 2.5, 0.04).unwrap();
        }
        world.step(1.0 / 60.0).unwrap();
        assert_conserved(&world);
        assert_eq!(
            world.stats().capacity_limited_ticks,
            0,
            "thin trickle breakup must not starve parcel capacity at tick {tick}: parcels={}",
            world.parcels().len()
        );
    }
}
