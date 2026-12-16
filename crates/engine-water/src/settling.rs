//! Explicit, conservative, scale-selective pool settling terms (#443):
//! - Lateral kinematic viscosity (`lateral_viscosity`, m²/s): diffuses velocity
//!   across connected wet interior faces (`nu * d²v/dx²`), damping Nyquist
//!   (`2*dx`) jagged peaks and 2-column drip-held digit slosh rapidly while
//!   using a stress-free Neumann condition (`dv/dx = 0`) at actively spilling
//!   open lips so bulk drainage is not choked.
//! - Capillary surface curvature restoring (`surface_tension`, m³/s²): pressure
//!   `p_cap = -sigma * d²eta/dx²` on contiguous connected wet columns with
//!   continuous beds, CFL-bounded per substep so sharp peaks flatten faster
//!   while flat still water remains at exact equilibrium.
//!
//! Both terms only modify interior face velocities before the existing upwind
//! depth check, speed cap, and simultaneous `donor_scale` limiter, so volume
//! conservation, nonnegativity, dry-barrier isolation, and zero per-step
//! allocations hold unconditionally.

use crate::{Pool, WaterConfig};

/// Explicit 1D diffusion stability cap (`nu * dt / dx² <= 0.25`, guaranteeing
/// non-oscillatory decay of Nyquist velocity modes).
const MAX_DIFFUSION_NUMBER: f64 = 0.25;

/// Explicit capillary wave CFL coefficient (`sigma_eff * h * (2/dx)^4 * dt² <= 0.24`,
/// i.e. `sigma_eff <= 0.015 * dx^4 / (h * dt²)`).
const MAX_CAPILLARY_CFL: f64 = 0.015;

impl Pool {
    pub(crate) fn settling_interior_flux(
        &mut self,
        config: WaterConfig,
        dt: f64,
        speed_limit: f64,
    ) {
        let n = self.volume.len();
        if n < 2 {
            return;
        }
        let dx = self.spec.column_width;
        let inv_dx = 1.0 / dx;
        let inv_dx2 = inv_dx * inv_dx;
        let inv_damp = 1.0 / (1.0 + config.damping * dt);
        let gravity_inv_dx = config.gravity * inv_dx;

        // Compute surfaces once per substep (multiply by inv_dx on flat beds).
        if let Some(slopes) = self.slopes.as_deref() {
            for ((((out, &edges), &vol), &disp), &bed) in self.surface_scratch[..n]
                .iter_mut()
                .zip(slopes)
                .zip(&self.volume)
                .zip(&self.displaced)
                .zip(&self.spec.bed)
            {
                let total = vol + disp;
                *out = if total <= 0.0 {
                    bed
                } else {
                    crate::slopes::level(edges, dx, total)
                };
            }
        } else {
            for (((out, &bed), &vol), &disp) in self.surface_scratch[..n]
                .iter_mut()
                .zip(&self.spec.bed)
                .zip(&self.volume)
                .zip(&self.displaced)
            {
                *out = bed + (vol + disp) * inv_dx;
            }
        }

        // Snapshot face velocities so lateral viscosity is symmetric (no sweep-order bias).
        self.velocity_scratch[..=n].copy_from_slice(&self.velocity[..=n]);

        let surf = &self.surface_scratch[..n];
        let vel_in = &self.velocity_scratch[..=n];
        let vol = &self.volume[..n];
        let bed = &self.spec.bed[..n];
        let slopes = self.slopes.as_deref();

        self.wet_face_scratch[0] = false;
        self.wet_face_scratch[n] = false;
        if let Some(sl) = slopes {
            for face in 1..n {
                let barrier = sl[face - 1][1].max(sl[face][0]);
                self.wet_face_scratch[face] = vol[face - 1] > 0.0
                    && vol[face] > 0.0
                    && surf[face - 1] > barrier
                    && surf[face] > barrier;
            }
        } else {
            for face in 1..n {
                let barrier = bed[face - 1].max(bed[face]);
                self.wet_face_scratch[face] = vol[face - 1] > 0.0
                    && vol[face] > 0.0
                    && surf[face - 1] > barrier
                    && surf[face] > barrier;
            }
        }

        let wet = &self.wet_face_scratch[..=n];
        let use_capillary = config.surface_tension > 0.0 && n >= 3;
        if use_capillary {
            let curv = &mut self.curvature_scratch[..n];
            curv.fill(0.0);
            if let Some(sl) = slopes {
                for i in 1..(n - 1) {
                    if wet[i]
                        && wet[i + 1]
                        && (sl[i - 1][1] - sl[i][0]).abs() <= 1e-9
                        && (sl[i][1] - sl[i + 1][0]).abs() <= 1e-9
                    {
                        curv[i] = (surf[i - 1] - 2.0 * surf[i] + surf[i + 1]) * inv_dx2;
                    }
                }
            } else {
                for i in 1..(n - 1) {
                    if wet[i]
                        && wet[i + 1]
                        && (bed[i - 1] - bed[i]).abs() <= 1e-9
                        && (bed[i] - bed[i + 1]).abs() <= 1e-9
                    {
                        curv[i] = (surf[i - 1] - 2.0 * surf[i] + surf[i + 1]) * inv_dx2;
                    }
                }
            }
        }

        let curv = &self.curvature_scratch[..n];
        let diff_alpha = if config.lateral_viscosity > 0.0 {
            (config.lateral_viscosity * dt * inv_dx2).min(MAX_DIFFUSION_NUMBER)
        } else {
            0.0
        };
        let cap_cfl_num = MAX_CAPILLARY_CFL * dx.powi(4) / (dt * dt);
        let max_cap_depth = 2.5 * dx;
        let vel_out = &mut self.velocity[..=n];
        let flux_out = &mut self.flux[..=n];

        for face in 1..n {
            let left = surf[face - 1];
            let right = surf[face];
            let (barrier, cont) = if let Some(sl) = slopes {
                let a = sl[face - 1][1];
                let b = sl[face][0];
                (a.max(b), (a - b).abs() <= 1e-9)
            } else {
                let a = bed[face - 1];
                let b = bed[face];
                (a.max(b), (a - b).abs() <= 1e-9)
            };

            let mut accel = gravity_inv_dx * (left - right);
            if use_capillary && wet[face] && cont {
                let mean_depth = 0.5 * ((left - barrier) + (right - barrier));
                if mean_depth > 0.0 {
                    // Airy deep-water depth cutoff: surface tension acts within
                    // a ~2.5*dx surface layer rather than accelerating an entire
                    // deep tank column into a dispersive undular bore, while
                    // keeping shallow pools (h <= 2.5*dx) at full shallow-water
                    // strength with zero extra division on the common fast path.
                    let sigma_eff = if mean_depth <= max_cap_depth {
                        config.surface_tension
                    } else {
                        config.surface_tension * (max_cap_depth / mean_depth)
                    };
                    let sigma = if sigma_eff * mean_depth <= cap_cfl_num {
                        sigma_eff
                    } else {
                        cap_cfl_num / mean_depth.max(1e-6)
                    };
                    accel += sigma * (curv[face] - curv[face - 1]) * inv_dx;
                }
            }

            let v_old = vel_in[face];
            let dv_visc = if diff_alpha > 0.0 && wet[face] {
                let diff_l = if face > 1 {
                    if wet[face - 1] {
                        vel_in[face - 1] - v_old
                    } else {
                        0.0
                    }
                } else if vel_in[0] == 0.0 {
                    // Closed wall or drip-held lip (zero outflow): no-penetration v=0.
                    -v_old
                } else {
                    // Actively spilling open lip: stress-free Neumann BC (dv/dx=0)
                    // so viscosity never pulls water out faster or chokes bulk drain.
                    0.0
                };
                let diff_r = if face + 1 < n {
                    if wet[face + 1] {
                        vel_in[face + 1] - v_old
                    } else {
                        0.0
                    }
                } else if vel_in[n] == 0.0 {
                    -v_old
                } else {
                    0.0
                };
                diff_alpha * (diff_l + diff_r)
            } else {
                0.0
            };

            let v_pred = v_old + accel * dt + dv_visc;
            let depth = ((if v_pred > 0.0 { left } else { right }) - barrier).max(0.0);
            if depth > 0.0 {
                let next = (v_pred * inv_damp).clamp(-speed_limit, speed_limit);
                vel_out[face] = next;
                flux_out[face] = next * depth * dt;
            } else {
                vel_out[face] = 0.0;
                flux_out[face] = 0.0;
            }
        }
    }
}

#[cfg(test)]
mod tests;
