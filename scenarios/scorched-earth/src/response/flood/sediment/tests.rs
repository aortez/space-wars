use super::*;

fn sample(column: usize, fraction: f64) -> Sample {
    Sample {
        compression: 0.,
        source: column,
        column,
        fraction,
        height: 0.,
        mixing_height: 0.5,
        quiet: PACK_AFTER,
        landed: true,
    }
}

#[test]
fn only_outgoing_slices_cross_faces_and_mixing_stays_inside() {
    let split = TerrainFlow {
        pool: 0,
        dt: STEP,
        volumes: &[0.25, 0.5, 0.25],
        transfers: &[0., -0.25, 0.25, 0.],
    };
    for (rank, destination) in [(0.125, 0), (0.5, 1), (0.875, 2)] {
        let mut g = sample(1, rank);
        g.carry(split);
        assert_eq!(g.column, destination);
        assert_eq!(g.fraction, 0.5);
        for draw in [-1., 1., 0.25] {
            g.mix(1., draw);
            assert!((0.0..=1.0).contains(&g.fraction));
            assert_eq!(g.column, destination);
        }
    }
}

#[test]
fn a_loaded_current_cuts_more_slowly_and_neither_full_nor_still_water_can_dig() {
    let mut after = [0.; N];
    after[0] = 0.5;
    after[1] = 0.12;
    let mut transfers = [0.; N + 1];
    transfers[1] = 0.12;
    let run = TerrainFlow {
        pool: 0,
        dt: engine_water::SUBSTEP,
        volumes: &after,
        transfers: &transfers,
    };
    let mut clear = Sediment::new();
    let mut muddy = Sediment::new();
    muddy.grains = vec![sample(0, 0.5); COUNT];
    let mut full = Sediment::new();
    full.grains = vec![sample(0, 0.5); LIMIT];
    for bed in [&mut clear, &mut muddy, &mut full] {
        bed.transport(run);
    }
    assert!(clear.wear[0] > muddy.wear[0] && muddy.wear[0] > 0.);
    assert_eq!(full.wear[0], 0.);
    assert!(!full.cutting[0]);
    assert_eq!(muddy.totals.lifted_again, COUNT as u64);
    let before = clear.wear.clone();
    clear.transport(TerrainFlow {
        transfers: &[0.; N + 1],
        ..run
    });
    assert_eq!(clear.wear, before);
    assert!(!clear.cutting.iter().any(|v| *v));
}

#[test]
fn a_blocked_site_retains_all_samples_and_only_packs_once_clear() {
    let mut s = ScorchedState::terrain_trial(Landscape::Dam, 7);
    let pool = s.water().unwrap().pools()[0].clone();
    let at = N / 2 - 4;
    let mut sediment = Sediment::new();
    sediment.grains = vec![sample(at, 0.5); COUNT];
    sediment.totals.eroded_cells = 1;
    let y = pool.spec().bed[at] as f32 + CELL_SIZE * 0.5;
    let obstacle = PhysicsId::new(920_000);
    assert!(s.physics.insert_body(
        BodyId::new(obstacle, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: Vec2::new(-2., y),
            ..Default::default()
        },
        &[ColliderSpec::ball(
            ColliderId::new(obstacle, ColliderRole::PRIMARY, 0),
            0.15
        )]
    ));
    let ground = &mut s.duel.terrain[0];
    let hash = ground.hash;
    sediment.pack(&mut s.physics, ground, &pool, 0);
    assert_eq!(ground.hash, hash);
    assert_eq!(sediment.grains.len(), COUNT);
    s.physics.remove_entity(obstacle);
    sediment.pack(&mut s.physics, ground, &pool, 1);
    assert_ne!(ground.hash, hash);
    assert!(ground.geometry.is_current(&ground.terrain));
    assert_eq!(sediment.totals.packed_cells, 1);
    assert!(sediment.grains.is_empty());
    sediment.audit(&ground.terrain).unwrap();
}

#[test]
fn only_wet_soil_at_a_moving_wheel_resists_and_a_spinning_wheel_can_lift_it() {
    let mut s = ScorchedState::terrain_trial(Landscape::Dam, 7);
    for _ in 0..90 {
        ScorchedScenario::step(&mut s, &[], Duration::from_secs_f64(STEP));
    }
    let wheel = s.running_gear[1].bodies()[1];
    let m = s.physics.motion(wheel).unwrap();
    let mut water = s.water().unwrap().clone();
    let x = f64::from(m.position.x);
    let i = ((x - water.pools()[0].spec().left) / WIDTH).floor() as usize;
    let mut silt = Sediment::new();
    silt.grains = vec![sample(i, 0.5); COUNT];
    let mut wheels = Wheels::default();
    let mut stir = |w: &WaterWorld, v: f32, spin: f32, silt: &mut Sediment, wheels: &mut Wheels| {
        assert!(s.physics.set_velocity(wheel, Vec2::X * v, spin, true));
        s.physics.clear_forces();
        silt.stir(
            &mut s.physics,
            &w.pools()[0],
            wheels,
            &s.duel.running_gear,
            s.duel.config.wheel_tuning.radius,
        );
    };
    stir(&water, 2., -3., &mut silt, &mut wheels);
    assert_eq!(wheels.report, MudReport::default());
    water.add_to_pool(0, x, 1.).unwrap();
    stir(&water, 2., -3., &mut Sediment::new(), &mut wheels);
    assert_eq!(wheels.report, MudReport::default());
    for _ in 0..120 {
        stir(&water, 0., 0., &mut silt, &mut wheels);
    }
    assert_eq!(wheels.report, MudReport::default());
    for _ in 0..30 {
        stir(&water, 0., -5., &mut silt, &mut wheels);
    }
    assert_eq!(wheels.report.drag, [0.; 2]);
    assert!(wheels.report.work[1] > 0.);
    assert!(wheels.report.churned[1] > 0);
    assert_eq!(wheels.report.churned[1], silt.report().suspended as u64);
    assert_eq!(silt.grains.len(), COUNT);
    assert!(silt.grains.iter().all(|g| g.column == i && g.height <= 2.));
}

#[test]
fn saturated_depth_counts_only_the_resting_mass_and_available_liquid() {
    let s = ScorchedState::terrain_trial(Landscape::Dam, 7);
    let mut w = s.water().unwrap().clone();
    let mut silt = Sediment::new();
    let i = N / 2;
    silt.grains = vec![sample(i, 0.5); COUNT];
    assert_eq!(silt.mud_depths(&w.pools()[0])[i], 0.);
    w.add_to_pool(0, 0., 0.0625).unwrap();
    assert_eq!(silt.mud_depths(&w.pools()[0])[i], 0.125);
    w.add_to_pool(0, 0., 1.).unwrap();
    assert_eq!(silt.mud_depths(&w.pools()[0])[i], WIDTH);
    for g in &mut silt.grains[..COUNT / 2] {
        g.height = 0.1;
    }
    assert_eq!(silt.mud_depths(&w.pools()[0])[i], WIDTH / 2.);
}

#[test]
fn compression_thins_only_the_resting_layer_and_lift_reopens_it() {
    let mut silt = Sediment::new();
    silt.grains = vec![sample(0, 0.5); COUNT];
    silt.grains[0].height = 0.01;
    let first = silt.compact(0, 120.);
    let second = silt.compact(0, 120.);
    assert!(first > second && second > 0.);
    assert_eq!(silt.grains[0].compression, 0.);
    assert_eq!(silt.grains[1].compression, 0.75);
    assert!((first + second - 0.35 * 0.75 * SAMPLE_TONNES * (COUNT - 1) as f64).abs() < 1e-10);
    let mut after = [0.; N];
    after[0] = 0.5;
    after[1] = 0.12;
    let mut transfers = [0.; N + 1];
    transfers[1] = 0.12;
    silt.transport(TerrainFlow {
        pool: 0,
        dt: engine_water::SUBSTEP,
        volumes: &after,
        transfers: &transfers,
    });
    assert_eq!(silt.grains.len(), COUNT);
    assert!(silt.grains.iter().all(|g| g.compression == 0.));
}
