use super::*;
use crate::tests::assert_accounting;

fn deep_outfalls(depth: f64, gap: f64, sides: usize, config: WaterConfig) -> WaterWorld {
    let dx = (80.0 - gap) / 64.0;
    let mut water = WaterWorld::new(
        config,
        (0..sides)
            .map(|side| PoolSpec {
                left: if side == 0 { -80.0 } else { gap },
                column_width: dx,
                bed: vec![0.0; 64],
                boundaries: if side == 0 {
                    [Boundary::Closed, Boundary::Spill { lip: 0.0 }]
                } else {
                    [Boundary::Spill { lip: 0.0 }, Boundary::Closed]
                },
            })
            .collect(),
    )
    .unwrap();
    for side in 0..sides {
        for i in 0..64 {
            let x = water.pools[side].spec.left + (i as f64 + 0.5) * dx;
            water.add_to_pool(side, x, depth * dx).unwrap();
        }
    }
    water
}

#[test]
fn narrow_gap_mixes_at_birth_without_redepositing_a_deep_outfall() {
    // The narrowest gap is crossed during the half-frame birth advance. A
    // missed collision used to dump both outfalls into the opposite edge,
    // raising a 71 m surface above 120 m and preventing any drainage.
    // With a 2 m opening at 120 Hz the leading slices meet in flight.
    // With retained sheets at 40 m depth and an 8 m opening, the parcel
    // centers cross before the material faces touch.
    for (depth, retain_spill_shapes) in [(2.0, false), (71.0, false), (40.0, true), (71.0, true)] {
        for gap in [0.02, 0.5, 1.0, 4.0] {
            for hz in [30, 60, 120] {
                let config = WaterConfig {
                    retain_spill_shapes,
                    exit_y: -30.0,
                    max_parcels: 512,
                    ..Default::default()
                };
                let mut single = deep_outfalls(depth, gap, 1, config);
                let mut opposed = deep_outfalls(depth, gap, 2, config);
                let storage = (opposed.parcels.as_ptr(), opposed.spills.as_ptr());
                for step in 1..=hz * 4 {
                    for water in [&mut single, &mut opposed] {
                        water.step(1.0 / f64::from(hz)).unwrap();
                        assert_accounting(water);
                        assert!(
                            water
                                .pools
                                .iter()
                                .flat_map(|p| p.columns())
                                .all(|c| c.surface <= depth + 2e-7)
                        );
                    }
                    assert_eq!(storage, (opposed.parcels.as_ptr(), opposed.spills.as_ptr()));
                    let reference = &single.pools[0].volume;
                    for (i, &isolated) in reference.iter().enumerate() {
                        let left = opposed.pools[0].volume[i];
                        let right = opposed.pools[1].volume[reference.len() - 1 - i];
                        assert!(
                            (isolated - left).abs() < 4e-10 && (isolated - right).abs() < 4e-10,
                            "depth={depth}, gap={gap}, {hz} Hz, retained={retain_spill_shapes}, \
                             step {step}, column {i}: isolated={isolated}, left={left}, right={right}",
                        );
                    }
                }
                assert!(opposed.stats().spill_merges > 0);
                assert!(opposed.stats().drained > 0.0);
                assert!((opposed.stats().drained - 2.0 * single.stats().drained).abs() < 1e-8);
                assert_eq!(opposed.stats().capacity_limited_ticks, 0);
            }
        }
    }
}

#[test]
fn newborn_mixing_with_splash_and_capacity_pressure_preserves_the_ledger() {
    for max_parcels in [2, 6, 128] {
        let mut water = deep_outfalls(
            71.0,
            0.02,
            2,
            WaterConfig {
                exit_y: -30.0,
                max_parcels,
                splash: Some(SplashConfig::default()),
                ..Default::default()
            },
        );
        let storage = (water.parcels.as_ptr(), water.spills.as_ptr());
        for _ in 0..260 {
            water.step(1.0 / 60.0).unwrap();
            assert_accounting(&water);
            assert_eq!(storage, (water.parcels.as_ptr(), water.spills.as_ptr()));
            assert!(water.parcels.len() <= max_parcels);
        }
        assert!(water.stats().spill_merges > 0);
        if max_parcels == 128 {
            assert!(water.stats().splash_bursts > 0);
        } else {
            assert!(water.stats().capacity_limited_ticks > 0);
        }
    }
}
