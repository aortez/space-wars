//! Fixed geometry with switchable supports (e.g. disappearing platforms).
//! No moving-solid collision or dynamic grid remeshing.
use crate::{
    Parcel, SpillSource, WaterError, WaterWorld,
    spill::{Sheet, Spill},
};

impl WaterWorld {
    /// Atomically enable/disable the preallocated pools. Indices and geometry
    /// remain stable. Removed supports release each wet column into one free
    /// falling parcel; this is a transfer, NOT injection, drainage or cleanup.
    /// Returning `Capacity` or `InvalidInput` leaves ALL state unchanged. Callers
    /// must retain the old support geometry and retry after stepping on capacity
    /// pressure, not render a change whose physical update failed.
    ///
    /// Re-enabled supports start dry, with no old occupancy or surface velocity.
    /// Released water has its column's horizontal velocity and no imposed kick;
    /// it is not confined by an outlet channel. No allocations after construction.
    pub fn set_pool_supports(&mut self, enabled: &[bool]) -> Result<(), WaterError> {
        if enabled.len() != self.pools.len() {
            return Err(WaterError::InvalidInput);
        }
        let needed: usize = self
            .pools
            .iter()
            .zip(enabled)
            .filter(|(p, on)| p.enabled && !**on)
            .map(|(p, _)| p.volume.iter().filter(|v| **v > 0.0).count())
            .sum();
        if needed > self.config.max_parcels - self.parcels.len() {
            return Err(WaterError::Capacity);
        }
        // Detach old streams even if a support is re-enabled before next step.
        // They keep moving, but cannot attach to the reborn source's new flow.
        for spill in &mut self.spills {
            if let Some(s) = spill
                && let SpillSource::Outlet { pool, .. } = s.source
                && self.pools[pool].enabled != enabled[pool]
            {
                *spill = None;
            }
        }
        let retain_sheets = self
            .config
            .stream_breakup
            .is_some_and(|cfg| cfg.retain_released_sheets);
        for (pool_index, (pool, &on)) in self.pools.iter_mut().zip(enabled).enumerate() {
            if pool.enabled == on {
                continue;
            }
            for c in pool.columns() {
                if c.volume > 0.0 {
                    let parcel = Parcel {
                        position: c.water_centroid(),
                        velocity: c.flow_velocity(),
                        volume: c.volume,
                        duration: 1.0 / 60.0,
                        horizontal_bounds: None,
                    };
                    let spill = retain_sheets
                        .then(|| Spill::released(parcel, Sheet::column(c), pool_index, self.tick));
                    self.parcels.push(parcel);
                    self.spills.push(spill);
                }
            }
            pool.volume.fill(0.0);
            pool.velocity.fill(0.0);
            pool.flux.fill(0.0);
            pool.donor_scale.fill(0.0);
            pool.outlet_credit = [crate::drips::Credit::default(); 2];
            pool.displaced.fill(0.0);
            // Keep any lazily allocated occupancy scratch available for reuse.
            pool.displacement.clear();
            pool.terrain_layers.clear();
            pool.enabled = on;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
