//! A closed height field whose solid surface can be excavated or built up.
use super::*;

mod pressure;
pub(super) use pressure::PressureLayer;
pub use pressure::TerrainLayer;

/// Read-only transport in a closed terrain pool over one water substep.
#[derive(Clone, Copy)]
pub struct TerrainFlow<'a> {
    pub pool: usize,
    pub dt: f64,
    /// Liquid volume in each column after the transfer, in cubic metres.
    pub volumes: &'a [f64],
    /// Cubic metres transferred across each face, positive to the right.
    /// Column i gains transfers[i] and loses transfers[i + 1].
    pub transfers: &'a [f64],
}

impl WaterWorld {
    /// Use this stepped pool as solid ground, including vertical faces. Change
    /// the bed in place, preserving water volume in each column and face
    /// velocities. Re-submit any terrain layers after a bed replacement.
    /// The next flux step responds to the new pressure heads.
    /// This is hydrostatic, so water above a cut follows its bed immediately.
    pub fn set_terrain_bed(&mut self, pool: usize, bed: &[f64]) -> Result<(), WaterError> {
        let p = self.pools.get_mut(pool).ok_or(WaterError::InvalidInput)?;
        if !p.enabled
            || p.slopes.is_some()
            || !p.displacement.is_empty()
            || p.spec.boundaries != [Boundary::Closed; 2]
            || p.spec.bed.len() != bed.len()
            || bed
                .iter()
                .any(|&y| !finite_coordinate(y) || y <= self.config.exit_y)
        {
            return Err(WaterError::InvalidGeometry);
        }
        p.terrain_layers.clear();
        p.displaced.fill(0.);
        p.spec.bed.copy_from_slice(bed);
        p.terrain = true;
        Ok(())
    }
}

impl Pool {
    // A bed here is solid all the way down. A jet reaching the side of a
    // higher step runs down the near face, never through the retaining wall.
    pub(super) fn terrain_entry(&self, i: usize, from: Vec2, to: Vec2) -> Option<(f64, usize)> {
        let left = self.spec.left + i as f64 * self.spec.column_width;
        let right = left + self.spec.column_width;
        let x0 = f64::from(from.x);
        let y0 = f64::from(from.y);
        let dx = f64::from(to.x) - x0;
        let dy = f64::from(to.y) - y0;
        // Starting exactly on a step counts only on the side we enter.
        if (x0 == left && dx < 0.) || (x0 == right && dx > 0.) {
            return None;
        }
        let enter = if x0 < left {
            (left - x0) / dx
        } else if x0 > right {
            (right - x0) / dx
        } else {
            0.
        };
        if !(0.0..=1.0).contains(&enter) {
            return None;
        }
        let y = y0 + dy * enter;
        if y < self.spec.bed[i] && ((dx > 0. && x0 <= left) || (dx < 0. && x0 >= right)) {
            let side = if dx > 0. {
                i.saturating_sub(1)
            } else {
                (i + 1).min(self.volume.len() - 1)
            };
            return Some((enter, side));
        }
        let surface = self.surface(i);
        if y <= surface {
            return Some((enter, i));
        }
        if dy >= 0. {
            return None;
        }
        let t = (surface - y0) / dy;
        let x = x0 + dx * t;
        ((enter..=1.).contains(&t) && x >= left && x <= right).then_some((t, i))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{DT, assert_accounting, spec};

    fn reservoir() -> WaterWorld {
        let bed = [0., 0., 3., -1., -1.];
        let mut world = WaterWorld::new(
            WaterConfig::default(),
            vec![spec(0., 5., bed.to_vec(), [Boundary::Closed; 2])],
        )
        .unwrap();
        world.set_terrain_bed(0, &bed).unwrap();
        world
    }

    #[test]
    fn observers_receive_the_actual_transfers_without_changing_the_step() {
        let mut w = reservoir();
        w.add_to_pool(0, 0.5, 3.).unwrap();
        w.add_to_pool(0, 4.5, 1.).unwrap();
        let mut plain = w.clone();
        let mut before = w.pools()[0].volume.clone();
        let mut elapsed = 0.;
        let mut calls = 0;
        w.step_with_terrain_flow(DT, &mut |flow| {
            calls += 1;
            elapsed += flow.dt;
            assert_eq!(flow.pool, 0);
            let faces = flow.transfers;
            assert_eq!(faces.len(), before.len() + 1);
            // Flow toward the closed step from left and right. Nothing
            // crosses either boundary or passes through the dry crest.
            assert!(faces[1] > 0. && faces[4] < 0.);
            for i in [0, 2, 3, 5] {
                assert_eq!(faces[i], 0.);
            }
            for (i, v) in before.iter_mut().enumerate() {
                assert!((*v + faces[i] - faces[i + 1] - flow.volumes[i]).abs() < 1e-12);
                *v = flow.volumes[i];
            }
        })
        .unwrap();
        assert_eq!(calls, (DT / SUBSTEP).ceil() as usize);
        assert!((elapsed - DT).abs() < 1e-12);
        plain.step(DT).unwrap();
        assert_eq!(w.pools(), plain.pools());
        assert_eq!(before, w.pools()[0].volume);
        let mut ledge = WaterWorld::new(
            WaterConfig::default(),
            vec![spec(0., 5., vec![0.; 5], [Boundary::Closed; 2])],
        )
        .unwrap();
        ledge
            .step_with_terrain_flow(DT, &mut |_| panic!("ordinary pool"))
            .unwrap();
    }

    #[test]
    fn a_cut_changes_the_bed_without_moving_the_water_until_the_next_step() {
        let mut pool = reservoir();
        pool.add_to_pool(0, 0.5, 1.).unwrap();
        pool.add_to_pool(0, 1.5, 1.).unwrap();
        let mut intact = pool.clone();
        let old = pool.pools()[0].volume.clone();
        pool.set_terrain_bed(0, &[0., 0., -0.5, -1., -1.]).unwrap();
        assert_eq!(pool.pools()[0].volume, old);
        for _ in 0..120 {
            pool.step(DT).unwrap();
            intact.step(DT).unwrap();
            assert_accounting(&pool);
            assert_accounting(&intact);
        }
        assert!(pool.pools()[0].volume[4] > 0.1);
        assert_eq!(intact.pools()[0].volume, old);
        assert_eq!(pool.stats().injected, 2.);
    }

    #[test]
    fn invalid_edits_preserve_the_entire_pool() {
        let mut w = reservoir();
        let before = w.pools()[0].clone();
        for bed in [vec![0.], vec![f64::NAN; 5], vec![-100.; 5]] {
            assert_eq!(w.set_terrain_bed(0, &bed), Err(WaterError::InvalidGeometry));
            assert_eq!(w.pools()[0], before);
        }
        assert!(w.configure_sloped_bed(0, &[[1., 2.]; 5]).is_err());
    }

    #[test]
    fn a_jet_cannot_pass_through_either_face_of_a_solid_dam() {
        let w = reservoir();
        for (x, dx, expected) in [(1., 3., 1), (4., -3., 3), (2., 1., 1), (3., -1., 3)] {
            for dy in [-0.5, 0., 0.5] {
                let from = Vec2::new(x, 1.);
                assert_eq!(
                    w.catch(from, from + Vec2::new(dx, dy), None),
                    Some((0, expected))
                );
            }
            let high = Vec2::new(x, 4.);
            assert_eq!(w.catch(high, high + Vec2::new(dx, 0.), None), None);
        }
        assert_eq!(w.catch(Vec2::new(2., 1.), Vec2::new(1., 1.), None), None);
        assert_eq!(w.catch(Vec2::new(3., 1.), Vec2::new(4., 1.), None), None);
    }
}
