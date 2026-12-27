//! Periodic angular-column (`r(θ)` mod `2π`) surface pool solver for round,
//! rotating, destructible planets.

use std::f64::consts::TAU;

use engine_core::Vec2;

use super::{
    MAX_POLAR_COLUMNS, MIN_POLAR_COLUMNS, PlanetaryDroplet, PlanetaryWaterConfig,
    PlanetaryWaterError, wrap_angle_delta,
};

/// Explicit 1D diffusion stability cap (`nu * dt / ds² <= 0.18`), leaving
/// headroom for simultaneous hydrostatic and capillary restoring terms.
const MAX_DIFFUSION_NUMBER: f64 = 0.18;
/// Explicit capillary wave CFL cap (`sigma_eff <= 0.015 * ds^4 / (h * dt²)`).
const MAX_CAPILLARY_CFL: f64 = 0.015;
/// Target linear gravity-wave Courant number for adaptive polar substepping.
const TARGET_WAVE_COURANT: f64 = 0.45;
/// Hard cap on adaptive polar substeps per outer substep.
const MAX_POLAR_SUBSTEPS: usize = 32;
/// Fraction of tangential arc width traversable in one substep (`<= 0.45`).
const MAX_COURANT_NUMBER: f64 = 0.45;
/// Minimum positive volume retained for dry-barrier checks.
const WET_EPSILON: f64 = 1e-12;
/// Maximum angular clusters emitted per planet per substep during supercritical
/// spin shedding so high-resolution spinning worlds stay fair and fast.
const MAX_SHED_CLUSTERS_PER_SUBSTEP: usize = 16;

/// Rigid-body pose and motion of a planet in world coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlanetPose {
    pub center: Vec2,
    pub velocity: Vec2,
    /// Planet rotation angle in radians (CCW positive).
    pub angle: f64,
    /// Planet angular velocity in rad/s (CCW positive).
    pub omega: f64,
}

impl Default for PlanetPose {
    fn default() -> Self {
        Self {
            center: Vec2::ZERO,
            velocity: Vec2::ZERO,
            angle: 0.0,
            omega: 0.0,
        }
    }
}

impl PlanetPose {
    pub fn valid(self) -> bool {
        self.center.x.is_finite()
            && self.center.y.is_finite()
            && self.velocity.x.is_finite()
            && self.velocity.y.is_finite()
            && self.angle.is_finite()
            && self.omega.is_finite()
    }

    /// Maps planet-local polar `(radius, local_angle)` to world position.
    #[inline]
    pub fn world_point(self, radius: f64, local_angle: f64) -> Vec2 {
        let (sin, cos) = libm::sincos(self.angle + local_angle);
        Vec2::new(
            (f64::from(self.center.x) + radius * cos) as f32,
            (f64::from(self.center.y) + radius * sin) as f32,
        )
    }

    /// Outward radial unit vector in world space for `local_angle`.
    #[inline]
    pub fn radial_dir(self, local_angle: f64) -> Vec2 {
        let (sin, cos) = libm::sincos(self.angle + local_angle);
        Vec2::new(cos as f32, sin as f32)
    }

    /// Counter-clockwise tangential unit vector in world space for `local_angle`.
    #[inline]
    pub fn tangent_dir(self, local_angle: f64) -> Vec2 {
        let (sin, cos) = libm::sincos(self.angle + local_angle);
        Vec2::new((-sin) as f32, cos as f32)
    }

    /// World-space velocity of a material point fixed to the rotating planet at
    /// `(radius, local_angle)`.
    #[inline]
    pub fn surface_velocity(self, radius: f64, local_angle: f64) -> Vec2 {
        self.velocity + self.tangent_dir(local_angle) * (self.omega * radius) as f32
    }

    /// Converts a world-space point into planet-local `(radius, local_angle)`
    /// with `local_angle in [0, 2π)`.
    #[inline]
    pub fn world_to_local_polar(self, world: Vec2) -> (f64, f64) {
        let dx = f64::from(world.x) - f64::from(self.center.x);
        let dy = f64::from(world.y) - f64::from(self.center.y);
        let r = libm::hypot(dx, dy);
        let world_angle = libm::atan2(dy, dx);
        let local_angle = (world_angle - self.angle).rem_euclid(TAU);
        (r, local_angle)
    }

    /// Rigidly interpolates between two planet poses at fraction `t` in `[0, 1]`.
    #[inline]
    pub(super) fn lerp(self, other: Self, t: f64) -> Self {
        let tf = t as f32;
        Self {
            center: self.center + (other.center - self.center) * tf,
            velocity: self.velocity + (other.velocity - self.velocity) * tf,
            angle: self.angle + wrap_angle_delta(other.angle, self.angle) * t,
            omega: self.omega + (other.omega - self.omega) * t,
        }
    }
}

/// Parameters for kicking a bounded, volume-conserving splash and outward wave
/// from an arc on a planet's polar ocean.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplashImpulse {
    /// Impact center angle in planet-local radians.
    pub local_angle: f64,
    /// Half-width of the affected angular arc in radians.
    pub half_arc: f64,
    /// Peak fraction (`0.0..=1.0`) of wet column volume ejected into droplets.
    pub eject_fraction: f64,
    /// Outward radial launch speed relative to the planet surface (m/s).
    pub radial_speed: f64,
    /// Maximum tangential fan-out speed across the ejected spray (m/s).
    pub tangential_spread: f64,
    /// Maximum number of compact ballistic droplets spawned (clamped to `1..=32`).
    pub max_drops: usize,
}

impl SplashImpulse {
    pub fn valid(self) -> bool {
        self.local_angle.is_finite()
            && self.half_arc.is_finite()
            && self.half_arc > 0.0
            && self.eject_fraction.is_finite()
            && (0.0..=1.0).contains(&self.eject_fraction)
            && self.radial_speed.is_finite()
            && self.radial_speed >= 0.0
            && self.tangential_spread.is_finite()
            && self.tangential_spread >= 0.0
    }
}

/// Specification for one planet's polar water surface.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanetWaterSpec {
    pub pose: PlanetPose,
    /// Initial solid terrain bed radius for each angular sector (`0.0` marks a
    /// breached sector with no solid crust).
    pub bed_radius: Vec<f64>,
    /// Nominal planet radius where `surface_gravity` is anchored (meters).
    pub reference_radius: f64,
    /// Radial surface gravitational acceleration at `reference_radius` (m/s²).
    pub surface_gravity: f64,
    /// Minimum positive radius used as the inner radial clamp for intact columns.
    pub min_bed_radius: f64,
}

impl PlanetWaterSpec {
    /// Creates a circular planet with uniform bed radius `radius` and `columns`
    /// angular sectors.
    pub fn uniform_circle(
        pose: PlanetPose,
        radius: f64,
        columns: usize,
        surface_gravity: f64,
    ) -> Self {
        Self {
            pose,
            bed_radius: vec![radius; columns],
            reference_radius: radius,
            surface_gravity,
            min_bed_radius: (radius * 0.1).max(0.5),
        }
    }

    /// Samples an arbitrary radial bathymetry callback `bed_at(local_angle)` at
    /// every angular column center.
    pub fn from_bed_sampler<F>(
        pose: PlanetPose,
        columns: usize,
        reference_radius: f64,
        surface_gravity: f64,
        min_bed_radius: f64,
        mut bed_at: F,
    ) -> Self
    where
        F: FnMut(f64) -> f64,
    {
        let dtheta = TAU / columns.max(1) as f64;
        let bed_radius = (0..columns)
            .map(|col| bed_at((col as f64 + 0.5) * dtheta))
            .collect();
        Self {
            pose,
            bed_radius,
            reference_radius,
            surface_gravity,
            min_bed_radius,
        }
    }

    pub fn valid(&self) -> bool {
        let n = self.bed_radius.len();
        self.pose.valid()
            && (MIN_POLAR_COLUMNS..=MAX_POLAR_COLUMNS).contains(&n)
            && self.reference_radius.is_finite()
            && self.reference_radius > 0.0
            && self.surface_gravity.is_finite()
            && self.surface_gravity > 0.0
            && self.min_bed_radius.is_finite()
            && self.min_bed_radius > 0.0
            && self.min_bed_radius <= self.reference_radius
            && self.bed_radius.iter().all(|r| r.is_finite() && *r >= 0.0)
    }
}

/// Exact unit-depth area (m²) of an annular sector spanning `dtheta` radians
/// between `r_bed` and `r_surf`.
#[inline]
pub fn annular_volume(r_bed: f64, r_surf: f64, dtheta: f64) -> f64 {
    if r_surf <= r_bed || dtheta <= 0.0 {
        0.0
    } else {
        0.5 * (r_surf * r_surf - r_bed * r_bed) * dtheta
    }
}

/// Exact free-surface radius (m) from bed radius `r_bed` and annular sector
/// volume `volume` (m²) spanning `dtheta` radians.
#[inline]
pub fn surface_radius(r_bed: f64, volume: f64, dtheta: f64) -> f64 {
    if volume <= 0.0 || dtheta <= 0.0 {
        r_bed.max(0.0)
    } else {
        let r0 = r_bed.max(0.0);
        (r0 * r0 + 2.0 * volume / dtheta).sqrt()
    }
}

/// Uniform-sphere radial gravitational acceleration (m/s²) at radius `r`:
/// linear inside `reference_radius`, inverse-square outside, matching
/// `engine_gravity::GravitySourceShape::UniformSphere`.
#[inline]
pub(super) fn radial_gravity(reference_radius: f64, surface_gravity: f64, r: f64) -> f64 {
    if r <= 0.0 || reference_radius <= 0.0 {
        0.0
    } else if r <= reference_radius {
        surface_gravity * (r / reference_radius)
    } else {
        let ratio = reference_radius / r;
        surface_gravity * ratio * ratio
    }
}

/// Per-planet periodic angular column water state.
#[derive(Debug, Clone)]
pub struct PolarPlanet {
    pub(super) pose: PlanetPose,
    pub(super) prev_pose: PlanetPose,
    pub(super) pose_updated: bool,
    pub(super) bed_radius: Vec<f64>,
    pub(super) volume: Vec<f64>,
    pub(super) vapor: f64,
    pub(super) cloud: f64,
    /// Sparse exposed porous columns. The value is bound water in m².
    pub(super) soil: std::collections::BTreeMap<usize, f64>,
    pub(super) displaced: Vec<f64>,
    /// Tangential velocity (m/s, CCW positive) on periodic face `f` separating
    /// column `(f + n - 1) % n` and column `f`.
    pub(super) velocity: Vec<f64>,
    reference_radius: f64,
    surface_gravity: f64,
    min_bed_radius: f64,
    dtheta: f64,
    // Preallocated substep scratch — zero allocations per step.
    surface_scratch: Vec<f64>,
    velocity_scratch: Vec<f64>,
    wet_face_scratch: Vec<bool>,
    face_depth_scratch: Vec<f64>,
    curvature_scratch: Vec<f64>,
    flux_scratch: Vec<f64>,
    outflow_scratch: Vec<f64>,
    scale_scratch: Vec<f64>,
}

/// Candidate coalesced droplet for supercritical spin shedding, paired with the
/// column range it came from so unplaced volume stays in the ocean atomically.
#[derive(Debug, Clone)]
pub(super) struct ShedCandidate {
    pub(super) droplet: PlanetaryDroplet,
    pub(super) col_start: usize,
    pub(super) col_end: usize,
}

/// Candidate splash droplet plus the column index it should return to if
/// droplet capacity cannot accept it without an unphysical distant merge.
#[derive(Debug, Clone, Copy)]
pub(super) struct SplashCandidate {
    pub(super) droplet: PlanetaryDroplet,
    pub(super) fallback_col: usize,
}

impl PolarPlanet {
    pub(super) fn new(spec: PlanetWaterSpec) -> Result<Self, PlanetaryWaterError> {
        if !spec.valid() {
            return Err(PlanetaryWaterError::InvalidPlanet);
        }
        let n = spec.bed_radius.len();
        let dtheta = TAU / n as f64;
        let bed_radius = spec
            .bed_radius
            .into_iter()
            .map(|r| {
                if r <= 0.0 {
                    0.0
                } else {
                    r.max(spec.min_bed_radius)
                }
            })
            .collect();
        Ok(Self {
            pose: spec.pose,
            prev_pose: spec.pose,
            pose_updated: false,
            bed_radius,
            volume: vec![0.0; n],
            vapor: 0.0,
            cloud: 0.0,
            soil: Default::default(),
            displaced: vec![0.0; n],
            velocity: vec![0.0; n],
            reference_radius: spec.reference_radius,
            surface_gravity: spec.surface_gravity,
            min_bed_radius: spec.min_bed_radius,
            dtheta,
            surface_scratch: vec![0.0; n],
            velocity_scratch: vec![0.0; n],
            wet_face_scratch: vec![false; n],
            face_depth_scratch: vec![0.0; n],
            curvature_scratch: vec![0.0; n],
            flux_scratch: vec![0.0; n],
            outflow_scratch: vec![0.0; n],
            scale_scratch: vec![1.0; n],
        })
    }

    pub fn pose(&self) -> PlanetPose {
        self.pose
    }

    pub fn columns(&self) -> usize {
        self.volume.len()
    }

    pub fn dtheta(&self) -> f64 {
        self.dtheta
    }

    pub fn reference_radius(&self) -> f64 {
        self.reference_radius
    }

    pub fn surface_gravity(&self) -> f64 {
        self.surface_gravity
    }

    pub fn min_bed_radius(&self) -> f64 {
        self.min_bed_radius
    }

    pub fn bed_radii(&self) -> &[f64] {
        &self.bed_radius
    }

    pub fn volumes(&self) -> &[f64] {
        &self.volume
    }

    /// Bound water cannot displace a hull or drive waves.
    pub fn soil_water(&self, column: usize) -> f64 {
        self.soil.get(&column).copied().unwrap_or_default()
    }

    pub fn face_velocities(&self) -> &[f64] {
        &self.velocity
    }

    #[inline]
    pub fn column_angle(&self, column: usize) -> f64 {
        (column as f64 + 0.5) * self.dtheta
    }

    #[inline]
    pub fn angle_to_column(&self, local_angle: f64) -> usize {
        let wrapped = local_angle.rem_euclid(TAU);
        ((wrapped / self.dtheta).floor() as usize).min(self.volume.len() - 1)
    }

    #[inline]
    pub fn surface_radius_at(&self, column: usize) -> f64 {
        surface_radius(
            self.bed_radius[column],
            self.volume[column] + self.displaced[column],
            self.dtheta,
        )
    }

    #[inline]
    pub fn depth_at(&self, column: usize) -> f64 {
        (self.surface_radius_at(column) - self.bed_radius[column]).max(0.0)
    }

    #[inline]
    pub fn column_tangential_velocity(&self, column: usize) -> f64 {
        let n = self.velocity.len();
        0.5 * (self.velocity[column] + self.velocity[(column + 1) % n])
    }

    /// Water held in the atmosphere, in liquid-equivalent m².
    pub fn vapor_volume(&self) -> f64 {
        self.vapor
    }

    /// Condensed water waiting to fall, in liquid-equivalent m².
    pub fn cloud_volume(&self) -> f64 {
        self.cloud
    }

    /// Liquid in surface columns only.
    pub fn total_volume(&self) -> f64 {
        self.volume.iter().sum()
    }

    pub(super) fn max_capture_radius(&self) -> f64 {
        let mut max_r = 0.0_f64;
        for col in 0..self.volume.len() {
            let bed = self.bed_radius[col];
            if bed <= 0.0 {
                continue;
            }
            let r = self.surface_radius_at(col).max(bed);
            if r > max_r {
                max_r = r;
            }
        }
        max_r
    }

    pub(super) fn fill_to_surface_radius(&mut self, target_radius: f64) -> f64 {
        let mut added = 0.0;
        for col in 0..self.volume.len() {
            let bed = self.bed_radius[col];
            if bed <= 0.0 || target_radius <= bed {
                continue;
            }
            let target_vol = annular_volume(bed, target_radius, self.dtheta);
            if target_vol > self.volume[col] {
                added += target_vol - self.volume[col];
                self.volume[col] = target_vol;
            }
        }
        added
    }

    pub(super) fn fill_arc_to_surface_radius(
        &mut self,
        center_angle: f64,
        half_arc: f64,
        target_radius: f64,
    ) -> f64 {
        let mut added = 0.0;
        for col in 0..self.volume.len() {
            let angle = self.column_angle(col);
            if wrap_angle_delta(angle, center_angle).abs() > half_arc {
                continue;
            }
            let bed = self.bed_radius[col];
            if bed <= 0.0 || target_radius <= bed {
                continue;
            }
            let target_vol = annular_volume(bed, target_radius, self.dtheta);
            if target_vol > self.volume[col] {
                added += target_vol - self.volume[col];
                self.volume[col] = target_vol;
            }
        }
        added
    }

    pub(super) fn apply_bed_radii(
        &mut self,
        planet_idx: usize,
        new_bed: &[f64],
        released_out: &mut Vec<PlanetaryDroplet>,
    ) -> f64 {
        let mut released_total = 0.0;
        let n = self.bed_radius.len();
        // Snapshot pre-edit face velocities so adjacent breached columns read
        // identical pre-breach currents regardless of iteration order.
        self.velocity_scratch.copy_from_slice(&self.velocity);
        for (col, &raw_bed) in new_bed.iter().enumerate().take(n) {
            let next_bed = if raw_bed <= 0.0 {
                0.0
            } else {
                raw_bed.max(self.min_bed_radius)
            };
            // Return the former surface's water before handling a breach.
            // Newly exposed material starts dry, even in the same column.
            if next_bed != self.bed_radius[col]
                && let Some(bound) = self.soil.remove(&col)
            {
                self.volume[col] += bound;
            }
            if next_bed <= 0.0 && self.volume[col] > 0.0 {
                let vol = self.volume[col];
                let old_bed = self.bed_radius[col].max(self.min_bed_radius);
                let old_surf = surface_radius(old_bed, vol, self.dtheta);
                let mid_r = 0.5 * (old_bed + old_surf);
                let angle = self.column_angle(col);
                let pos = self.pose.world_point(mid_r, angle);
                let tang_v =
                    0.5 * (self.velocity_scratch[col] + self.velocity_scratch[(col + 1) % n]);
                let vel = self.pose.surface_velocity(mid_r, angle)
                    + self.pose.tangent_dir(angle) * tang_v as f32;
                released_out.push(PlanetaryDroplet {
                    position: pos,
                    velocity: vel,
                    volume: vol,
                    age: 0.0,
                    source_planet: Some(planet_idx),
                    from_cloud: false,
                    launch_grace: 0.04,
                });
                self.volume[col] = 0.0;
                self.velocity[col] = 0.0;
                self.velocity[(col + 1) % n] = 0.0;
                released_total += vol;
            }
            self.bed_radius[col] = next_bed;
        }
        released_total
    }

    pub(super) fn kick_splash(
        &mut self,
        planet_idx: usize,
        impulse: SplashImpulse,
        out: &mut Vec<SplashCandidate>,
    ) -> f64 {
        let local_angle = impulse.local_angle;
        let half_arc = impulse.half_arc.min(std::f64::consts::PI);
        let eject_fraction = impulse.eject_fraction;
        let radial_speed = impulse.radial_speed;
        let tangential_spread = impulse.tangential_spread;
        let max_drops = impulse.max_drops.clamp(1, 32);
        let n = self.volume.len();
        let mut total_ejected = 0.0;
        let mut weighted_r = 0.0;
        let mut cols_hit: usize = 0;
        let mut first_wet_col = self.angle_to_column(local_angle);

        for col in 0..n {
            let angle = self.column_angle(col);
            let delta = wrap_angle_delta(angle, local_angle);
            let ad = delta.abs();
            if ad > half_arc {
                continue;
            }
            let vol = self.volume[col];
            if vol <= WET_EPSILON || self.bed_radius[col] <= 0.0 {
                continue;
            }
            // Smooth raised-cosine weight peaked at impact center.
            let weight = 0.5 * (1.0 + libm::cos(std::f64::consts::PI * ad / half_arc));
            let take = (vol * eject_fraction * weight).min(vol);
            if take <= WET_EPSILON {
                continue;
            }
            let r_surf = self.surface_radius_at(col);
            self.volume[col] -= take;
            total_ejected += take;
            weighted_r += r_surf * take;
            if cols_hit == 0 {
                first_wet_col = col;
            }
            cols_hit += 1;

            // Outward wave kick in the remaining ocean away from the impact center.
            let kick = (0.35 * radial_speed * weight).min(20.0);
            if delta >= 0.0 {
                self.velocity[(col + 1) % n] += kick;
            } else {
                self.velocity[col] -= kick;
            }
        }

        if total_ejected <= WET_EPSILON || cols_hit == 0 {
            return 0.0;
        }

        let launch_r = (weighted_r / total_ejected) + 0.35;
        let drop_count = max_drops.min(cols_hit.max(1)).max(1);
        let drop_vol = total_ejected / drop_count as f64;
        for idx in 0..drop_count {
            let frac = if drop_count == 1 {
                0.0
            } else {
                2.0 * (idx as f64) / (drop_count - 1) as f64 - 1.0
            };
            let angle = (local_angle + frac * half_arc * 0.6).rem_euclid(TAU);
            let fallback_col = {
                let c = self.angle_to_column(angle);
                if self.bed_radius[c] > 0.0 {
                    c
                } else {
                    first_wet_col
                }
            };
            let r_dir = self.pose.radial_dir(angle);
            let t_dir = self.pose.tangent_dir(angle);
            let base_vel = self.pose.surface_velocity(launch_r, angle);
            let speed_scale = 1.0 - 0.2 * frac * frac;
            let vel = base_vel
                + r_dir * (radial_speed * speed_scale) as f32
                + t_dir * (frac * tangential_spread) as f32;
            out.push(SplashCandidate {
                droplet: PlanetaryDroplet {
                    position: self.pose.world_point(launch_r, angle),
                    velocity: vel,
                    volume: drop_vol,
                    age: 0.0,
                    source_planet: Some(planet_idx),
                    from_cloud: false,
                    launch_grace: 0.10,
                },
                fallback_col,
            });
        }
        total_ejected
    }

    /// Plans continuous, timestep-invariant supercritical spin shedding into
    /// bounded angular clusters without mutating `self.volume` yet; callers
    /// commit only the clusters accepted into droplet storage so overflow water
    /// remains locally on the planet rather than forcing cross-planet merges.
    pub(super) fn plan_supercritical_shed(
        &mut self,
        planet_idx: usize,
        pose: PlanetPose,
        dt: f64,
        out: &mut Vec<ShedCandidate>,
    ) {
        out.clear();
        if pose.omega.abs() <= 1e-9 || dt <= 0.0 {
            return;
        }
        let omega2 = pose.omega * pose.omega;
        let n = self.volume.len();
        self.outflow_scratch.fill(0.0);

        let mut any_shed = false;
        for col in 0..n {
            let vol = self.volume[col];
            let bed = self.bed_radius[col];
            if vol <= WET_EPSILON || bed <= 0.0 {
                continue;
            }
            let r_surf = self.surface_radius_at(col);
            let g_r = radial_gravity(self.reference_radius, self.surface_gravity, r_surf);
            let excess_accel = omega2 * r_surf - g_r;
            if excess_accel <= 0.0 {
                continue;
            }
            // Continuous exponential shedding fraction: invariant to substep
            // splitting (`(1 - f)^k == exp(-rate * total_dt)`).
            let rate = excess_accel * 0.25;
            let shed_frac = (1.0 - libm::exp(-rate * dt)).min(0.25);
            let take = vol * shed_frac;
            if take <= WET_EPSILON {
                continue;
            }
            self.outflow_scratch[col] = take;
            any_shed = true;
        }

        if !any_shed {
            return;
        }

        let cluster_count = n.min(MAX_SHED_CLUSTERS_PER_SUBSTEP);
        for cluster in 0..cluster_count {
            let col_start = cluster * n / cluster_count;
            let col_end = (cluster + 1) * n / cluster_count;
            let mut sum_vol = 0.0_f64;
            let mut sum_px = 0.0_f64;
            let mut sum_py = 0.0_f64;
            let mut sum_vx = 0.0_f64;
            let mut sum_vy = 0.0_f64;
            for col in col_start..col_end {
                let take = self.outflow_scratch[col];
                if take <= 0.0 {
                    continue;
                }
                let bed = self.bed_radius[col];
                let r_surf = self.surface_radius_at(col);
                let depth = (r_surf - bed).max(0.1);
                let g_r = radial_gravity(self.reference_radius, self.surface_gravity, r_surf);
                let excess_accel = (omega2 * r_surf - g_r).max(0.0);
                let angle = self.column_angle(col);
                let r_launch = r_surf + 0.15;
                let tang_v = self.column_tangential_velocity(col);
                // Dimensionally consistent launch speed (`sqrt(2 a h)` in m/s),
                // independent of substep duration.
                let radial_v = (2.0 * excess_accel * depth).sqrt().clamp(0.5, 25.0);
                let pos = pose.world_point(r_launch, angle);
                let vel = pose.surface_velocity(r_launch, angle)
                    + pose.tangent_dir(angle) * tang_v as f32
                    + pose.radial_dir(angle) * radial_v as f32;
                sum_vol += take;
                sum_px += f64::from(pos.x) * take;
                sum_py += f64::from(pos.y) * take;
                sum_vx += f64::from(vel.x) * take;
                sum_vy += f64::from(vel.y) * take;
            }
            if sum_vol <= WET_EPSILON {
                continue;
            }
            out.push(ShedCandidate {
                droplet: PlanetaryDroplet {
                    position: Vec2::new((sum_px / sum_vol) as f32, (sum_py / sum_vol) as f32),
                    velocity: Vec2::new((sum_vx / sum_vol) as f32, (sum_vy / sum_vol) as f32),
                    volume: sum_vol,
                    age: 0.0,
                    source_planet: Some(planet_idx),
                    from_cloud: false,
                    launch_grace: 0.10,
                },
                col_start,
                col_end,
            });
        }
    }

    pub(super) fn commit_shed_cluster(&mut self, col_start: usize, col_end: usize) -> f64 {
        let mut deducted = 0.0;
        for col in col_start..col_end {
            let take = self.outflow_scratch[col].min(self.volume[col]);
            if take > 0.0 {
                self.volume[col] -= take;
                deducted += take;
            }
        }
        deducted
    }

    /// Advances the polar shallow-water solver over `dt`, automatically choosing
    /// enough inner substeps so gravity waves, capillary dispersion, and lateral
    /// viscosity all stay inside the combined explicit stability boundary even
    /// at `MAX_POLAR_COLUMNS` with deep craters.
    pub(super) fn step_polar_adaptive(&mut self, config: PlanetaryWaterConfig, dt: f64) {
        let n = self.volume.len();
        if n < 2 || dt <= 0.0 {
            return;
        }
        let dtheta = self.dtheta;
        let omega2 = self.pose.omega * self.pose.omega;

        for i in 0..n {
            self.surface_scratch[i] = surface_radius(
                self.bed_radius[i],
                self.volume[i] + self.displaced[i],
                dtheta,
            );
        }

        let mut max_rate = 0.0_f64;
        for f in 0..n {
            let left = (f + n - 1) % n;
            let right = f;
            let bed_l = self.bed_radius[left];
            let bed_r = self.bed_radius[right];
            if bed_l <= 0.0 || bed_r <= 0.0 {
                continue;
            }
            let barrier = bed_l.max(bed_r);
            let surf_l = self.surface_scratch[left];
            let surf_r = self.surface_scratch[right];
            let wet_l = self.volume[left] > WET_EPSILON && surf_l > barrier;
            let wet_r = self.volume[right] > WET_EPSILON && surf_r > barrier;
            if !wet_l && !wet_r {
                continue;
            }
            let r_face = (0.5 * (surf_l + surf_r))
                .max(barrier)
                .max(self.min_bed_radius);
            let ds = r_face * dtheta;
            let h_face = (0.5 * ((surf_l - bed_l).max(0.0) + (surf_r - bed_r).max(0.0))).max(0.0);
            let g_r = radial_gravity(self.reference_radius, self.surface_gravity, r_face);
            let g_eff = (g_r - omega2 * r_face).max(0.0);
            let wave_speed = (g_eff * h_face).sqrt();
            let rate = (wave_speed + self.velocity[f].abs()) / ds;
            if rate > max_rate {
                max_rate = rate;
            }
        }

        let substeps = ((max_rate * dt / TARGET_WAVE_COURANT).ceil().max(1.0) as usize)
            .clamp(1, MAX_POLAR_SUBSTEPS);
        let inner_dt = dt / substeps as f64;
        for _ in 0..substeps {
            self.step_polar_substep(config, inner_dt);
        }
    }

    pub(super) fn step_polar_substep(&mut self, config: PlanetaryWaterConfig, dt: f64) {
        let n = self.volume.len();
        if n < 2 {
            return;
        }
        let dtheta = self.dtheta;
        let omega2 = self.pose.omega * self.pose.omega;
        let inv_damp = 1.0 / (1.0 + config.damping * dt);

        // 1. Exact free-surface radii once per substep.
        for i in 0..n {
            self.surface_scratch[i] = surface_radius(
                self.bed_radius[i],
                self.volume[i] + self.displaced[i],
                dtheta,
            );
        }

        // 2. Snapshot face velocities so lateral viscosity is symmetric across
        //    the periodic ring (zero sweep-order bias).
        self.velocity_scratch.copy_from_slice(&self.velocity);

        // 3. Identify connected wet interior faces and their connecting flow
        //    depths around the periodic ring.
        //    Face `f` separates column `left = (f + n - 1) % n` and `right = f`.
        for f in 0..n {
            let left = (f + n - 1) % n;
            let right = f;
            let bed_l = self.bed_radius[left];
            let bed_r = self.bed_radius[right];
            if bed_l <= 0.0 || bed_r <= 0.0 {
                self.wet_face_scratch[f] = false;
                self.face_depth_scratch[f] = 0.0;
                continue;
            }
            let barrier = bed_l.max(bed_r);
            let wet = self.volume[left] > WET_EPSILON
                && self.volume[right] > WET_EPSILON
                && self.surface_scratch[left] > barrier
                && self.surface_scratch[right] > barrier;
            self.wet_face_scratch[f] = wet;
            self.face_depth_scratch[f] = if wet {
                (0.5 * ((self.surface_scratch[left] - barrier)
                    + (self.surface_scratch[right] - barrier)))
                    .max(0.0)
            } else {
                0.0
            };
        }

        // 4. Capillary radial-surface curvature on contiguous wet columns.
        //    Any concentric circular ocean (`r_surf[i] == const`) has exact
        //    zero second difference regardless of irregular cratered bathymetry.
        let use_capillary = config.surface_tension > 0.0 && n >= 3;
        if use_capillary {
            self.curvature_scratch.fill(0.0);
            for i in 0..n {
                let next_face = (i + 1) % n;
                if self.wet_face_scratch[i] && self.wet_face_scratch[next_face] {
                    let prev = (i + n - 1) % n;
                    let next = next_face;
                    let ds = (self.surface_scratch[i].max(self.min_bed_radius)) * dtheta;
                    self.curvature_scratch[i] = (self.surface_scratch[prev]
                        - 2.0 * self.surface_scratch[i]
                        + self.surface_scratch[next])
                        / (ds * ds);
                }
            }
        }

        // 5. Update tangential velocities and compute upwind raw volume fluxes.
        self.outflow_scratch.fill(0.0);
        for f in 0..n {
            let left = (f + n - 1) % n;
            let right = f;
            let bed_l = self.bed_radius[left];
            let bed_r = self.bed_radius[right];
            if bed_l <= 0.0 || bed_r <= 0.0 {
                self.velocity[f] = 0.0;
                self.flux_scratch[f] = 0.0;
                continue;
            }

            let barrier = bed_l.max(bed_r);
            let surf_l = self.surface_scratch[left];
            let surf_r = self.surface_scratch[right];
            let can_left = self.volume[left] > WET_EPSILON && surf_l > barrier;
            let can_right = self.volume[right] > WET_EPSILON && surf_r > barrier;

            if !can_left && !can_right {
                self.velocity[f] = 0.0;
                self.flux_scratch[f] = 0.0;
                continue;
            }

            let r_face = (0.5 * (surf_l + surf_r))
                .max(barrier)
                .max(self.min_bed_radius);
            let ds = r_face * dtheta;
            let inv_ds = 1.0 / ds;
            let speed_limit = MAX_COURANT_NUMBER * ds / dt;

            let g_r = radial_gravity(self.reference_radius, self.surface_gravity, r_face);
            let g_eff = (g_r - omega2 * r_face).max(0.0);

            // Hydrostatic radial-head gradient.
            let mut v = self.velocity_scratch[f] - g_eff * (surf_r - surf_l) * inv_ds * dt;

            // Combined Jury stability bound for simultaneous explicit lateral
            // viscosity, hydrostatic gravity waves, and capillary dispersion:
            //   inv_damp * (k_grav + k_cap) <= 2 * (1 + inv_damp * (1 - 4 * D)).
            let h_face = self.face_depth_scratch[f]
                .max(0.5 * ((surf_l - barrier).max(0.0) + (surf_r - barrier).max(0.0)))
                .max(1e-6);
            let prev_col = (left + n - 1) % n;
            let next_col = (right + 1) % n;
            let h_stencil = h_face
                .max((surf_l - bed_l).max(0.0))
                .max((surf_r - bed_r).max(0.0))
                .max((self.surface_scratch[prev_col] - self.bed_radius[prev_col]).max(0.0))
                .max((self.surface_scratch[next_col] - self.bed_radius[next_col]).max(0.0));
            let k_grav = 4.0 * g_eff * h_face * dt * dt * inv_ds * inv_ds;
            let max_d_for_grav =
                ((1.0 + 1.0 / inv_damp - 0.6 * k_grav) * 0.25).clamp(0.0, MAX_DIFFUSION_NUMBER);
            let nu_dt_ds2 = if config.lateral_viscosity > 0.0 && self.wet_face_scratch[f] {
                (config.lateral_viscosity * dt * inv_ds * inv_ds).min(max_d_for_grav)
            } else {
                0.0
            };

            // CFL-bounded capillary curvature pressure gradient with Airy
            // deep-water depth cutoff (matches flat-world settling.rs) and
            // joint Jury headroom alongside gravity waves + viscosity.
            if use_capillary && self.wet_face_scratch[f] {
                let max_cap_depth = 2.5 * ds;
                let sigma_airy = if h_stencil <= max_cap_depth {
                    config.surface_tension
                } else {
                    config.surface_tension * (max_cap_depth / h_stencil)
                };
                let beta = inv_damp * (1.0 - 4.0 * nu_dt_ds2);
                let k_budget = (1.7 * (1.0 + beta) / inv_damp - k_grav).max(0.0);
                let sigma_joint = k_budget * ds.powi(4) / (16.0 * h_stencil * dt * dt);
                let sigma_cap =
                    (MAX_CAPILLARY_CFL * ds.powi(4) / (h_stencil * dt * dt)).min(sigma_joint);
                let sigma_eff = sigma_airy.min(sigma_cap);
                let curv_grad =
                    (self.curvature_scratch[right] - self.curvature_scratch[left]) * inv_ds;
                v += sigma_eff * curv_grad * dt;
            }

            // Conservative depth-weighted lateral kinematic viscosity across
            // connected wet faces: conductance is bounded by `min(h_f, h_nbr) / h_f`
            // so energy `0.5 * sum(h_f * v_f^2)` is strictly non-increasing even
            // across steep crater walls, while dry shorelines stay zero-gradient.
            if nu_dt_ds2 > 0.0 {
                let prev_f = (f + n - 1) % n;
                let next_f = (f + 1) % n;
                let v_here = self.velocity_scratch[f];
                let h_here = self.face_depth_scratch[f].max(1e-6);
                let diff_l = if self.wet_face_scratch[prev_f] {
                    let w_l = self.face_depth_scratch[prev_f].min(h_here) / h_here;
                    w_l * (self.velocity_scratch[prev_f] - v_here)
                } else {
                    0.0
                };
                let diff_r = if self.wet_face_scratch[next_f] {
                    let w_r = self.face_depth_scratch[next_f].min(h_here) / h_here;
                    w_r * (self.velocity_scratch[next_f] - v_here)
                } else {
                    0.0
                };
                v += nu_dt_ds2 * (diff_l + diff_r);
            }

            v = (v * inv_damp).clamp(-speed_limit, speed_limit);

            // Prevent flow out of a dry or blocked donor.
            if (v > 0.0 && !can_left) || (v < 0.0 && !can_right) {
                v = 0.0;
            }
            self.velocity[f] = v;

            let q = if v > 0.0 {
                let h_up = (surf_l - barrier).max(0.0);
                v * h_up * dt
            } else if v < 0.0 {
                let h_up = (surf_r - barrier).max(0.0);
                v * h_up * dt
            } else {
                0.0
            };

            self.flux_scratch[f] = q;
            if q > 0.0 {
                self.outflow_scratch[left] += q;
            } else if q < 0.0 {
                self.outflow_scratch[right] -= q;
            }
        }

        // 6. Simultaneous donor-scaled flux update: compute every donor scale
        //    from pre-transfer column volumes first so periodic symmetry holds
        //    at every column including the 0 / n-1 seam.
        for col in 0..n {
            let out = self.outflow_scratch[col];
            let avail = self.volume[col];
            self.scale_scratch[col] = if out > avail && out > 0.0 {
                (avail / out) * (1.0 - 1e-12)
            } else {
                1.0
            };
        }
        for f in 0..n {
            let q = self.flux_scratch[f];
            if q == 0.0 {
                continue;
            }
            let left = (f + n - 1) % n;
            let right = f;
            let donor = if q > 0.0 { left } else { right };
            let scale = self.scale_scratch[donor];
            let q_scaled = q * scale;
            self.volume[left] -= q_scaled;
            self.volume[right] += q_scaled;
            if scale < 0.999 {
                self.velocity[f] *= scale;
            }
        }
    }
}
