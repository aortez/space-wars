//! Explicit falling-water roles, compact droplet geometry, and conservative
//! connected-stream breakup (#444).
//!
//! Falling parcels carry one of three explicit forms queried via
//! [`WaterWorld::parcel_form`]:
//! - [`ParcelForm::Droplet`]: detached compact droplet (raindrop, upward/drain
//!   splash, batched drip, or drop pinched off from a narrowing stream). Its
//!   convex 8-vertex outline has bounded velocity-aligned aspect ratio and
//!   exact area equal to `parcel.volume`, with smooth isotropic rounding at
//!   rest and at splash apexes (`velocity -> 0`).
//! - [`ParcelForm::Stream`]: connected continuous outfall slice (`Outlet` or
//!   non-sheet `Junction`) rendered from shared material cross-sections.
//! - [`ParcelForm::Sheet`]: released or retained broad water sheet (`Release`
//!   strip from moving/disabled supports or deep mixed sheet), never collapsed
//!   into a dot or attached to an unrelated stream.
//!
//! Connected-stream breakup uses the physical capillary length
//! `l_cap = sqrt(sigma_ref / gravity)` and Rayleigh-Plateau pinch-off timescale
//! `tau_cap = breakup_time_scale * sqrt(w^3 / sigma_ref)` based on the slice's
//! represented cross-stream thickness `w = volume / length`. Both `w` and
//! `tau_cap` are independent of caller timestep `dt`, so thinning/shutoff
//! streams separate at consistent physical heights across 30/60/120 Hz while
//! thick fed waterfalls remain connected.

use crate::{Parcel, SpillRibbon, SpillSource, WaterConfig, WaterWorld};
use engine_core::Vec2;

#[cfg(test)]
mod tests;

/// Configuration for compact droplet shaping and conservative connected-stream
/// breakup (#444).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StreamBreakupConfig {
    /// Maximum droplet elongation (`half_length / half_width`) along velocity,
    /// bounded in `[1.0, 2.5]`. At rest / splash apex (`v = 0`) the droplet
    /// smoothly rounds to `1.0` while preserving exact area.
    pub max_drop_aspect: f64,
    /// Dimensionless ratio `w / l_cap` below which a falling connected outfall
    /// slice is capillary-unstable (`l_cap = sqrt(sigma_ref / gravity)`).
    /// Validated in `[0.05, 2.0]`.
    pub thinning_capillary_ratio: f64,
    /// Dimensionless multiplier on the capillary pinch-off timescale
    /// `tau_cap = breakup_time_scale * sqrt(w^3 / sigma_ref)`.
    /// Validated in `[0.25, 20.0]`.
    pub breakup_time_scale: f64,
    /// Maximum finite compact drops created when a single stretched slice
    /// splits (`1..=4`). Splits always reserve free non-reserved parcel slots
    /// first and fall back smoothly down to 1 in-place drop under capacity
    /// pressure.
    pub max_split_drops: usize,
    /// Retain wet-column sheet footprints (`SpillSource::Release`) when
    /// `set_pool_supports` disables a wet ledge, rather than collapsing a
    /// released broad strip into detached drops.
    pub retain_released_sheets: bool,
}

impl Default for StreamBreakupConfig {
    fn default() -> Self {
        Self {
            max_drop_aspect: 1.65,
            thinning_capillary_ratio: 0.55,
            breakup_time_scale: 3.5,
            max_split_drops: 3,
            retain_released_sheets: true,
        }
    }
}

impl StreamBreakupConfig {
    pub(crate) fn valid(self) -> bool {
        self.max_drop_aspect.is_finite()
            && (1.0..=2.5).contains(&self.max_drop_aspect)
            && self.thinning_capillary_ratio.is_finite()
            && (0.05..=2.0).contains(&self.thinning_capillary_ratio)
            && self.breakup_time_scale.is_finite()
            && (0.25..=20.0).contains(&self.breakup_time_scale)
            && (1..=4).contains(&self.max_split_drops)
    }
}

/// Compact area-preserving droplet footprint shared by simulation and drawing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DropletShape {
    pub center: Vec2,
    /// Unit vector along the major axis (velocity direction, or `(0, -1)` near rest).
    pub axis: Vec2,
    /// Semi-axis along `axis`, in meters.
    pub half_length: f32,
    /// Semi-axis perpendicular to `axis`, in meters.
    pub half_width: f32,
    /// Exact unit-depth liquid volume represented (`area(outline()) == volume`).
    pub volume: f64,
    /// True for open-air droplets (rain, splash, drips, separated stream drops)
    /// that receive an exposed-rim highlight; false for interior compressed
    /// drain-junction fallbacks inside a continuous falling jet.
    pub exposed: bool,
}

impl DropletShape {
    /// Builds a compact droplet from a parcel's actual volume and velocity.
    ///
    /// Uses a smooth, bounded aspect saturation
    /// `aspect = 1 + (max_aspect - 1) * (speed / (v_ref + speed))^2` where
    /// `v_ref = sqrt(gravity * 2 * r)`. Because `aspect - 1` vanishes
    /// quadratically as `speed -> 0`, the outline is smooth right through
    /// splash apexes (`velocity = 0`) and never switches discontinuously into a
    /// long thin streak at high speed.
    pub fn from_parcel(parcel: Parcel, gravity: f64, max_aspect: f64) -> Self {
        let volume = parcel.volume.max(0.0);
        let max_aspect = max_aspect.clamp(1.0, 2.5);
        // Area of an axis-aligned octagon with semi-axes (a, b) is 2*sqrt(2)*a*b.
        let radius = (volume / (2.0 * std::f64::consts::SQRT_2)).sqrt();
        let speed = f64::from(parcel.velocity.length());
        let axis = if speed > 1e-4 {
            parcel.velocity / speed as f32
        } else {
            Vec2::new(0.0, -1.0)
        };
        let aspect = if max_aspect > 1.0 && radius > 0.0 && speed > 0.0 {
            let v_ref = (gravity.max(1e-6) * 2.0 * radius).sqrt().max(1.0);
            let s = speed / (v_ref + speed);
            1.0 + (max_aspect - 1.0) * s * s
        } else {
            1.0
        };
        let sqrt_aspect = aspect.sqrt();
        let half_length = (radius * sqrt_aspect) as f32;
        let half_width = (radius / sqrt_aspect) as f32;
        Self {
            center: parcel.position,
            axis,
            half_length,
            half_width,
            volume,
            exposed: true,
        }
    }

    pub fn aspect_ratio(self) -> f32 {
        if self.half_width > 0.0 {
            self.half_length / self.half_width
        } else {
            1.0
        }
    }

    /// Convex 8-vertex CCW octagon centered at `self.center`, oriented along
    /// `self.axis`, with exact geometric area equal to `self.volume`.
    pub fn outline(self) -> [Vec2; 8] {
        let diag = std::f32::consts::FRAC_1_SQRT_2;
        let along = self.axis * self.half_length;
        let across = Vec2::new(-self.axis.y, self.axis.x) * self.half_width;
        [
            self.center + along,
            self.center + along * diag + across * diag,
            self.center + across,
            self.center - along * diag + across * diag,
            self.center - along,
            self.center - along * diag - across * diag,
            self.center - across,
            self.center + along * diag - across * diag,
        ]
    }

    /// Tight world-space `[min, max]` AABB of `self.outline()`.
    pub fn aabb(self) -> [Vec2; 2] {
        let outline = self.outline();
        let mut min = outline[0];
        let mut max = outline[0];
        for p in &outline[1..] {
            min = Vec2::new(min.x.min(p.x), min.y.min(p.y));
            max = Vec2::new(max.x.max(p.x), max.y.max(p.y));
        }
        [min, max]
    }
}

/// Authoritative falling-water form shared between `engine-water` and renderers.
#[derive(Debug, Clone, Copy)]
pub enum ParcelForm {
    /// Compact detached droplet (raindrop, splash, batched drip, or broken-off drop).
    Droplet(DropletShape),
    /// Connected continuous outfall slice (`Outlet` or non-sheet `Junction`).
    Stream(SpillRibbon),
    /// Released or retained broad water sheet (`Release` strip or deep mixed sheet).
    Sheet(SpillRibbon),
}

impl WaterWorld {
    /// Authoritative falling-water form for parcel `index`.
    ///
    /// Preserves source role and connectivity without inferring topology from
    /// `speed * duration` versus volume:
    /// - Released/retained broad sheets always report [`ParcelForm::Sheet`].
    /// - Connected outfalls/junctions with valid ribbon geometry report [`ParcelForm::Stream`].
    /// - Detached rain, splashes, batched drips, and separated stream drops
    ///   report [`ParcelForm::Droplet`] with bounded aspect and exact volume area.
    pub fn parcel_form(&self, index: usize) -> Option<ParcelForm> {
        let parcel = *self.parcels.get(index)?;
        let max_aspect = self
            .config
            .stream_breakup
            .map_or(1.0, |cfg| cfg.max_drop_aspect);
        let mut exposed = true;
        if let Some(spill) = self.spills[index] {
            if spill.sheet.is_some() {
                if let Some(ribbon) = spill.ribbon(&parcel) {
                    return Some(ParcelForm::Sheet(ribbon));
                }
            } else if !matches!(spill.source, SpillSource::Drip { .. }) {
                if let Some(ribbon) = spill.ribbon(&parcel) {
                    return Some(ParcelForm::Stream(ribbon));
                }
                if matches!(spill.source, SpillSource::Junction { .. }) {
                    exposed = false;
                }
            }
        }
        let mut drop = DropletShape::from_parcel(parcel, self.config.gravity, max_aspect);
        drop.exposed = exposed;
        Some(ParcelForm::Droplet(drop))
    }

    /// Evaluates Rayleigh-Plateau capillary thinning and shutoff detachment for
    /// connected outfall slices, converting unstable thin/pinched slices into
    /// finite compact droplets while conserving volume, centroid, and linear
    /// momentum strictly within non-reserved parcel capacity.
    pub(crate) fn step_stream_breakup(&mut self, dt: f64) {
        let Some(cfg) = self.config.stream_breakup else {
            return;
        };
        let sigma_ref = capillary_sigma(self.config);
        let l_cap = (sigma_ref / self.config.gravity).sqrt();
        let thin_threshold = cfg.thinning_capillary_ratio * l_cap;
        let disconnected_threshold = thin_threshold * 1.35;

        let cap = self.config.max_parcels - self.config.reserved_release_parcels;
        // Optional 1->k splits must leave ordinary pool outfalls and moving-floor
        // releases headroom, just as optional drain splashes do.
        let split_reserve = (self.pools.len() * 2).max(8);
        let mut free_slots = cap.saturating_sub(self.parcels.len() + split_reserve);
        self.breakup_scratch.clear();

        let initial_len = self.parcels.len();
        for i in 0..initial_len {
            let Some(mut spill) = self.spills[i] else {
                continue;
            };
            // Never collapse retained/released broad sheets or already-batched drips,
            // and keep newborn slices emitted on this tick attached right at the lip.
            if spill.sheet.is_some()
                || matches!(spill.source, SpillSource::Drip { .. })
                || spill.tick == self.tick
            {
                continue;
            }
            let parcel = self.parcels[i];
            let along = spill.head.position - spill.tail.position;
            let length = f64::from(along.length());
            let thickness = if length > 1e-6 {
                parcel.volume / length
            } else {
                parcel.volume.sqrt()
            };
            let upstream_stopped = self.upstream_stopped(spill.source);
            let limit = if upstream_stopped {
                disconnected_threshold
            } else {
                thin_threshold
            };
            if spill.ribbon(&parcel).is_none() {
                // Keep thick compressed opposing-outfall junctions as interior
                // unhighlighted fill rather than detaching them into highlighted
                // open-air droplets inside a solid drain jet.
                if matches!(spill.source, SpillSource::Junction { .. }) && thickness >= limit {
                    continue;
                }
                // Collapsed/folded thin ribbon geometry: permanently detach into a
                // compact drop in place so it cannot flicker back on later ticks.
                self.spills[i] = None;
                self.stream_breakups += 1;
                self.stream_breakup_drops += 1;
                continue;
            }
            if thickness < limit {
                spill.breakup_age += dt;
            } else {
                spill.breakup_age = (spill.breakup_age - dt).max(0.0);
                self.spills[i] = Some(spill);
                continue;
            }

            let tau_cap = cfg.breakup_time_scale * (thickness.powi(3) / sigma_ref).sqrt();
            if spill.breakup_age < tau_cap {
                self.spills[i] = Some(spill);
                continue;
            }
            self.spills[i] = Some(spill);

            // Rayleigh-Plateau drop spacing ~ 4.5 * w in 2D.
            // - A genuinely long stretched ligament (`L >= 3.5 * w` and
            //   `L >= 2.0 * l_cap`) splits into 1..=max_split_drops finite
            //   drops within non-reserved headroom.
            // - Shorter slices (`L < 2.0 * l_cap`, including ordinary 60/120 Hz
            //   thin trickle slices) coalesce along the same outlet up to
            //   `max(4.5 * w, 0.75 * l_cap)` so separated drops keep clean air
            //   gaps and thin trickles never multiply into subpixel mist.
            if length >= 3.5 * thickness && length >= 2.0 * l_cap {
                let desired = ((length / (3.5 * thickness.max(1e-6))).round() as usize)
                    .clamp(1, cfg.max_split_drops);
                let mut count = 1 + (desired - 1).min(free_slots);

                let dv = spill.head.velocity - spill.tail.velocity;
                if count > 1 && !self.split_positions_clear(parcel, along, count) {
                    count = 1;
                }

                if count == 1 {
                    self.spills[i] = None;
                    self.stream_breakups += 1;
                    self.stream_breakup_drops += 1;
                } else {
                    free_slots -= count - 1;
                    let sub_volume = parcel.volume / count as f64;
                    let sub_duration = parcel.duration / count as f64;
                    for j in 0..count {
                        // Symmetric zero-mean offset u_j in (-0.5, +0.5):
                        // sum(u_j) == 0 -> exact volume, centroid, and momentum.
                        let u = ((j as f64 + 0.5) / count as f64 - 0.5) as f32;
                        let drop = Parcel {
                            position: parcel.position + along * u,
                            velocity: parcel.velocity + dv * u,
                            volume: sub_volume,
                            duration: sub_duration,
                            horizontal_bounds: parcel.horizontal_bounds,
                        };
                        if j == 0 {
                            self.parcels[i] = drop;
                            self.spills[i] = None;
                        } else {
                            self.parcels.push(drop);
                            self.spills.push(None);
                        }
                    }
                    self.stream_breakups += 1;
                    self.stream_breakup_drops += count as u64;
                }
            } else {
                self.breakup_scratch.push(i);
            }
        }

        if self.breakup_scratch.is_empty() {
            return;
        }

        // Group short ready slices deterministically by `(source_key, emission_tick)`
        // and coalesce contiguous slices of the SAME outlet up to one
        // Rayleigh-Plateau wavelength (~4.5 * thickness).
        let spills = &self.spills;
        self.breakup_scratch.sort_unstable_by_key(|&idx| {
            let s = spills[idx].unwrap();
            (source_sort_key(s.source), s.tick)
        });

        let mut removed_any = false;
        let ready_len = self.breakup_scratch.len();
        let mut cursor = 0usize;
        while cursor < ready_len {
            let first_idx = self.breakup_scratch[cursor];
            let first_spill = self.spills[first_idx].unwrap();
            let first_parcel = self.parcels[first_idx];

            // Non-outlet ready slices (e.g. thin Junctions) detach in place.
            if !matches!(first_spill.source, SpillSource::Outlet { .. }) {
                self.spills[first_idx] = None;
                self.stream_breakups += 1;
                self.stream_breakup_drops += 1;
                cursor += 1;
                continue;
            }

            // Find maximal contiguous same-source, consecutive-tick, solid-clear run.
            let mut run_end = cursor + 1;
            let mut prev_tick = first_spill.tick;
            let mut prev_pos = first_parcel.position;
            while run_end < ready_len {
                let next_idx = self.breakup_scratch[run_end];
                let next_spill = self.spills[next_idx].unwrap();
                let next_parcel = self.parcels[next_idx];
                if next_spill.source != first_spill.source
                    || next_spill.tick != prev_tick.wrapping_add(1)
                    || next_parcel.horizontal_bounds != first_parcel.horizontal_bounds
                    || self
                        .solids
                        .iter()
                        .any(|solid| solid.blocks_segment(prev_pos, next_parcel.position))
                {
                    break;
                }
                prev_tick = next_spill.tick;
                prev_pos = next_parcel.position;
                run_end += 1;
            }

            let upstream_stopped = self.upstream_stopped(first_spill.source);
            let mut pos = cursor;
            while pos < run_end {
                let mut acc_len = 0.0_f64;
                let mut acc_vol = 0.0_f64;
                let mut acc_dur = 0.0_f64;
                let mut acc_px = 0.0_f64;
                let mut acc_py = 0.0_f64;
                let mut acc_vx = 0.0_f64;
                let mut acc_vy = 0.0_f64;
                let mut end = pos;

                while end < run_end && end - pos < 12 {
                    let idx = self.breakup_scratch[end];
                    let p = self.parcels[idx];
                    let s = self.spills[idx].unwrap();
                    let seg_len = f64::from((s.head.position - s.tail.position).length());
                    acc_len += seg_len;
                    acc_vol += p.volume;
                    acc_dur += p.duration;
                    acc_px += f64::from(p.position.x) * p.volume;
                    acc_py += f64::from(p.position.y) * p.volume;
                    acc_vx += f64::from(p.velocity.x) * p.volume;
                    acc_vy += f64::from(p.velocity.y) * p.volume;
                    end += 1;

                    let mean_w = if acc_len > 1e-6 {
                        acc_vol / acc_len
                    } else {
                        acc_vol.sqrt()
                    };
                    let target_len = (4.5 * mean_w).max(0.75 * l_cap);
                    if acc_len >= target_len {
                        break;
                    }
                }

                let mean_w = if acc_len > 1e-6 {
                    acc_vol / acc_len
                } else {
                    acc_vol.sqrt()
                };
                let target_len = (4.5 * mean_w).max(0.75 * l_cap);
                let reached_wavelength = acc_len >= target_len;
                let trailing_stub = upstream_stopped && end == run_end;
                // Wait for a full Rayleigh-Plateau wavelength while the stream
                // still feeds upstream; round the final trailing stub once shut off.
                if !reached_wavelength && !trailing_stub {
                    break;
                }

                let keep_idx = self.breakup_scratch[pos];
                let center = Vec2::new((acc_px / acc_vol) as f32, (acc_py / acc_vol) as f32);
                let vel = Vec2::new((acc_vx / acc_vol) as f32, (acc_vy / acc_vol) as f32);
                self.parcels[keep_idx] = Parcel {
                    position: center,
                    velocity: vel,
                    volume: acc_vol,
                    duration: acc_dur.min(1.0),
                    horizontal_bounds: first_parcel.horizontal_bounds,
                };
                self.spills[keep_idx] = None;

                for slot in (pos + 1)..end {
                    let drop_idx = self.breakup_scratch[slot];
                    self.parcels[drop_idx].volume = 0.0;
                    self.spills[drop_idx] = None;
                    removed_any = true;
                }
                self.stream_breakups += (end - pos) as u64;
                self.stream_breakup_drops += 1;
                pos = end;
            }
            cursor = run_end;
        }

        if removed_any {
            let mut i = 0;
            while i < self.parcels.len() {
                if self.parcels[i].volume == 0.0 {
                    self.parcels.swap_remove(i);
                    self.spills.swap_remove(i);
                } else {
                    i += 1;
                }
            }
        }
    }

    fn upstream_stopped(&self, source: SpillSource) -> bool {
        match source {
            SpillSource::Outlet { pool, edge } => !self.emitted_this_tick[pool][edge],
            SpillSource::Junction { outlets } => outlets.iter().all(|&id| {
                let pool = id / 2;
                let edge = id % 2;
                !self.emitted_this_tick[pool][edge]
            }),
            SpillSource::Drip { .. } | SpillSource::Release { .. } => false,
        }
    }

    fn split_positions_clear(&self, parcel: Parcel, along: Vec2, count: usize) -> bool {
        for j in 0..count {
            let u = ((j as f64 + 0.5) / count as f64 - 0.5) as f32;
            let pos = parcel.position + along * u;
            if !pos.x.is_finite() || !pos.y.is_finite() || f64::from(pos.y) <= self.config.exit_y {
                return false;
            }
            if let Some([left, right]) = parcel.horizontal_bounds
                && (f64::from(pos.x) < left || f64::from(pos.x) > right)
            {
                return false;
            }
            if self
                .solids
                .iter()
                .any(|solid| solid.blocks_segment(parcel.position, pos))
            {
                return false;
            }
            if self.catch(parcel.position, pos, None).is_some() {
                return false;
            }
        }
        true
    }
}

fn source_sort_key(source: SpillSource) -> (u8, usize, usize) {
    match source {
        SpillSource::Outlet { pool, edge } => (0, pool, edge),
        SpillSource::Junction { outlets } => (1, outlets[0], outlets[1]),
        SpillSource::Drip { pool, edge } => (2, pool, edge),
        SpillSource::Release { pool } => (3, pool, 0),
    }
}

fn capillary_sigma(config: WaterConfig) -> f64 {
    if config.surface_tension > 0.0 {
        config.surface_tension
    } else {
        4.0 * (config.gravity / 18.0)
    }
}
