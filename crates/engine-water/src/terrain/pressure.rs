//! Local displacement by porous layers in an excavatable, closed pool.
//! A dam may separate two reservoirs at different levels. Invert each
//! column's available capacity independently as liquid crosses the faces.
use super::*;

/// A band of partially occupied space in a single stepped terrain column.
/// Heights are world coordinates in metres. The remaining width admits
/// liquid, so even a dry band has a unique, continuous fill curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainLayer {
    pub column: usize,
    pub bottom: f64,
    pub top: f64,
    /// Occupied fraction of the width, in (0, 0.9].
    pub fraction: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PressureLayer {
    column: usize,
    liquid_below: f64,
    capacity: f64,
    solid_per_liquid: f64,
}

impl WaterWorld {
    /// Replace the entire porous occupancy snapshot in an enabled stepped
    /// terrain pool. Supply disjoint bands ordered by column then height,
    /// already clipped to the bed. An empty snapshot clears them. Rejection
    /// leaves the old input intact. Layers contribute pressure only. They
    /// never add liquid, block a jet or exclude point samples from the pores.
    pub fn set_terrain_layers(
        &mut self,
        pool: usize,
        layers: &[TerrainLayer],
    ) -> Result<(), WaterError> {
        let p = self.pools.get_mut(pool).ok_or(WaterError::InvalidInput)?;
        if !p.enabled || !p.terrain {
            return Err(WaterError::InvalidGeometry);
        }
        for (i, layer) in layers.iter().enumerate() {
            if layer.column >= p.volume.len()
                || !finite_coordinate(layer.bottom)
                || !finite_coordinate(layer.top)
                || layer.top <= layer.bottom
                || layer.bottom < p.spec.bed[layer.column]
                || !(layer.fraction > 0. && layer.fraction <= 0.9)
                || (i > 0
                    && (layers[i - 1].column > layer.column
                        || (layers[i - 1].column == layer.column
                            && layers[i - 1].top > layer.bottom)))
            {
                return Err(WaterError::InvalidGeometry);
            }
        }

        let width = p.spec.column_width;
        p.terrain_layers.clear();
        let mut previous = None;
        let mut occupied = 0.;
        for &TerrainLayer {
            column,
            bottom,
            top,
            fraction,
        } in layers
        {
            if previous != Some(column) {
                occupied = 0.;
                previous = Some(column);
            }
            // Liquid needed to reach this band excludes all solids below it.
            p.terrain_layers.push(PressureLayer {
                column,
                liquid_below: ((bottom - p.spec.bed[column]) * width - occupied).max(0.),
                capacity: (top - bottom) * width * fraction,
                solid_per_liquid: fraction / (1. - fraction),
            });
            occupied += (top - bottom) * width * fraction;
        }
        p.refresh_terrain_pressure();
        Ok(())
    }
}

impl Pool {
    pub(crate) fn refresh_terrain_pressure(&mut self) {
        self.displaced.fill(0.);
        for band in &self.terrain_layers {
            let available = (self.volume[band.column] - band.liquid_below).max(0.);
            self.displaced[band.column] += (available * band.solid_per_liquid).min(band.capacity);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{DT, spec};

    fn basin() -> WaterWorld {
        let bed = [0., 0., 4., -1., -1.];
        let mut w = WaterWorld::new(
            WaterConfig::default(),
            vec![spec(0., 5., bed.to_vec(), [Boundary::Closed; 2])],
        )
        .unwrap();
        w.set_terrain_bed(0, &bed).unwrap();
        w
    }

    const LOW: TerrainLayer = TerrainLayer {
        column: 0,
        bottom: 0.5,
        top: 1.5,
        fraction: 0.5,
    };
    const HIGH: TerrainLayer = TerrainLayer {
        column: 0,
        bottom: 2.,
        top: 3.,
        fraction: 0.75,
    };

    #[test]
    fn only_submerged_parts_count_in_their_own_basin() {
        let mut w = basin();
        w.add_to_pool(0, 3.5, 3.).unwrap();
        w.set_terrain_layers(0, &[LOW, HIGH]).unwrap();
        assert_eq!(w.stats().displaced, 0.);
        for (added, displaced) in [
            (0.5, 0.),
            (0.25, 0.25),
            (0.5, 0.5),
            (0.375, 0.875),
            (0.375, 1.25),
        ] {
            w.add_to_pool(0, 0.5, added).unwrap();
            assert_eq!(w.stats().displaced, displaced);
        }
        w.set_terrain_layers(0, &[]).unwrap();
        assert_eq!(w.stats().displaced, 0.);
        assert_eq!(w.stats().pooled, 5.);
    }

    #[test]
    fn entering_rubble_drives_flow_and_releases_pressure_as_water_leaves() {
        let mut w = basin();
        for x in [0.5, 1.5] {
            w.add_to_pool(0, x, 0.75).unwrap();
        }
        let mut control = w.clone();
        w.set_terrain_layers(0, &[LOW]).unwrap();
        control.step(DT).unwrap();
        w.step(DT).unwrap();
        assert_eq!(control.pools()[0].volume[1], 0.75);
        assert!(w.pools()[0].volume[1] > 0.75);
        assert!(w.stats().displaced < 0.25);
        assert_eq!(w.stats().displaced, w.pools()[0].volume[0] - 0.5);
        for _ in 0..60 {
            w.step(DT).unwrap();
            assert!((w.stats().pooled - 1.5).abs() < 1e-12);
            assert_eq!(&w.pools()[0].volume[2..], &[0.; 3]);
        }
        w.set_terrain_bed(0, &[0., 0., 4., -1., -1.]).unwrap();
        w.step(DT).unwrap();
        assert_eq!(w.stats().displaced, 0.);
    }

    #[test]
    fn invalid_snapshot_is_atomic_and_released_support_loses_all_pressure() {
        let mut w = basin();
        w.add_to_pool(0, 0.5, 0.8).unwrap();
        w.set_terrain_layers(0, &[LOW]).unwrap();
        let old = w.pools()[0].clone();
        for bad in [
            LOW,
            TerrainLayer {
                fraction: 1.,
                ..HIGH
            },
            TerrainLayer {
                bottom: f64::NAN,
                ..HIGH
            },
            TerrainLayer { column: 5, ..HIGH },
            TerrainLayer { column: 2, ..HIGH },
        ] {
            assert!(w.set_terrain_layers(0, &[LOW, bad]).is_err());
            assert_eq!(w.pools()[0], old);
        }
        w.set_pool_supports(&[false]).unwrap();
        w.set_pool_supports(&[true]).unwrap();
        w.add_to_pool(0, 0.5, 0.8).unwrap();
        assert_eq!(w.stats().displaced, 0.);
    }
}
