use super::*;

fn sample(column: usize, fraction: f64) -> Sample {
    Sample {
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
