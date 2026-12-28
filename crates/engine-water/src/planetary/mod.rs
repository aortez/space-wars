//! Planetary polar surface pools and multi-gravity ballistic droplets (#1044).
//!
//! Flat-world [`crate::WaterWorld`] stays Cartesian and pays zero orbital/polar
//! complexity. This module models round, rotating, destructible planets using
//! periodic angular columns (`r(θ)` wrapping modulo `2π`) with exact
//! annular-sector volume conservation `V = 0.5 * (r_surf² - r_bed²) * Δθ`,
//! paired with compact multi-gravity ballistic droplets that can arc between
//! bodies and reuse [`crate::DropletShape`] geometry.

use std::f64::consts::TAU;

use engine_core::Vec2;

mod droplets;
mod immersion;
mod polar;
mod render;
#[cfg(test)]
mod tests;

pub use droplets::PlanetaryDroplet;
pub use immersion::{PlanetaryBodyQuery, PlanetaryImmersion};
pub use polar::{
    PlanetPose, PlanetWaterSpec, PolarPlanet, SplashImpulse, annular_volume, surface_radius,
};
pub use render::{PolarWaterArc, lod_stride};

pub const MAX_PLANETS: usize = 32;
pub const MIN_POLAR_COLUMNS: usize = 16;
pub const MAX_POLAR_COLUMNS: usize = 1024;
pub const MAX_PLANETARY_DROPLETS: usize = 2048;
pub const MAX_STEP: f64 = crate::MAX_STEP;
pub const SUBSTEP: f64 = crate::SUBSTEP;
const MAX_AMOUNT: f64 = 1.0e12;
const DEFAULT_GRAVITY_ANCHOR: f64 = 18.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanetaryWaterError {
    InvalidConfig,
    InvalidPlanet,
    TooManyPlanets,
    InvalidIndex,
    InvalidAmount,
}

/// Physical and budget parameters for [`PlanetaryWaterWorld`].
///
/// Defaults match Spacewars' world scale (meters, tonnes, seconds, 18 m/s²
/// surface gravity) and adopt the #443/#444 settling and compact-droplet tuning.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlanetaryWaterConfig {
    /// Linear tangential damping rate on polar face velocities (1/s).
    pub damping: f64,
    /// Scale-selective lateral kinematic viscosity along the polar ring (m²/s).
    pub lateral_viscosity: f64,
    /// Capillary surface-curvature restoring stiffness (m³/s²).
    pub surface_tension: f64,
    /// Maximum compact droplet elongation (`half_length / half_width`) in `[1.0, 2.5]`.
    pub max_drop_aspect: f64,
    /// Inward impact speed (m/s) above which a landing droplet triggers a
    /// bounded volume-conserving secondary splash.
    pub splash_speed_threshold: f64,
    /// Fraction of an impacting droplet's volume redistributed into secondary
    /// splash droplets when slots are available (`0.0..=0.5`).
    pub splash_fraction: f64,
    /// Unit-depth liquid density (t/m²) used by radial buoyancy queries.
    pub density: f64,
    /// Linear hydrodynamic drag coefficient (1/s per unit submerged mass).
    pub linear_drag: f64,
    /// Quadratic hydrodynamic drag coefficient (1/m per unit submerged area).
    pub quadratic_drag: f64,
    /// Angular hydrodynamic drag coefficient (1/s).
    pub angular_drag: f64,
    /// Hard upper bound on simultaneous ballistic droplets (`<= MAX_PLANETARY_DROPLETS`).
    pub max_droplets: usize,
}

impl Default for PlanetaryWaterConfig {
    fn default() -> Self {
        Self {
            damping: 0.45,
            lateral_viscosity: 2.2,
            surface_tension: 4.0,
            max_drop_aspect: 1.65,
            splash_speed_threshold: 12.0,
            splash_fraction: 0.15,
            density: 1.0,
            linear_drag: 2.5,
            quadratic_drag: 0.08,
            angular_drag: 3.0,
            max_droplets: 1024,
        }
    }
}

impl PlanetaryWaterConfig {
    pub fn valid(&self) -> bool {
        self.damping.is_finite()
            && self.damping >= 0.0
            && self.lateral_viscosity.is_finite()
            && self.lateral_viscosity >= 0.0
            && self.surface_tension.is_finite()
            && self.surface_tension >= 0.0
            && self.max_drop_aspect.is_finite()
            && (1.0..=2.5).contains(&self.max_drop_aspect)
            && self.splash_speed_threshold.is_finite()
            && self.splash_speed_threshold > 0.0
            && self.splash_fraction.is_finite()
            && (0.0..=0.5).contains(&self.splash_fraction)
            && self.density.is_finite()
            && self.density > 0.0
            && self.linear_drag.is_finite()
            && self.linear_drag >= 0.0
            && self.quadratic_drag.is_finite()
            && self.quadratic_drag >= 0.0
            && self.angular_drag.is_finite()
            && self.angular_drag >= 0.0
            && self.max_droplets >= 1
            && self.max_droplets <= MAX_PLANETARY_DROPLETS
    }
}

/// Global volume conservation and transfer counters across all planets and
/// flying ballistic droplets, including vapor and condensed water.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct PlanetaryWaterLedger {
    pub planet_volume: f64,
    pub droplet_volume: f64,
    pub vapor_volume: f64,
    pub cloud_volume: f64,
    pub soil_volume: f64,
    /// Cumulative transfer through roots into vapor, already in the total.
    pub transpiration: f64,
    /// Cumulative transfer from clouds into droplets, already in the total.
    pub rainfall: f64,
    pub total_volume: f64,
    pub added: f64,
    pub removed: f64,
    pub breach_released: f64,
    pub spin_released: f64,
    pub droplets_landed: u64,
    pub inter_body_transfers: u64,
    pub capacity_merged: u64,
}

/// Self-contained planetary and multi-gravity water simulation.
#[derive(Debug, Clone)]
pub struct PlanetaryWaterWorld {
    config: PlanetaryWaterConfig,
    planets: Vec<PolarPlanet>,
    droplets: Vec<PlanetaryDroplet>,
    droplet_grid: droplets::DropletSpatialGrid,
    spawn_scratch: Vec<PlanetaryDroplet>,
    shed_scratch: Vec<polar::ShedCandidate>,
    splash_scratch: Vec<polar::SplashCandidate>,
    poses_start_scratch: Vec<PlanetPose>,
    poses_end_scratch: Vec<PlanetPose>,
    max_capture_scratch: Vec<f64>,
    ledger: PlanetaryWaterLedger,
}

impl PlanetaryWaterWorld {
    pub fn new(
        config: PlanetaryWaterConfig,
        specs: Vec<PlanetWaterSpec>,
    ) -> Result<Self, PlanetaryWaterError> {
        if !config.valid() {
            return Err(PlanetaryWaterError::InvalidConfig);
        }
        if specs.len() > MAX_PLANETS {
            return Err(PlanetaryWaterError::TooManyPlanets);
        }
        let planet_count = specs.len();
        let mut planets = Vec::with_capacity(planet_count);
        for spec in specs {
            planets.push(PolarPlanet::new(spec)?);
        }
        let mut world = Self {
            droplets: Vec::with_capacity(config.max_droplets),
            droplet_grid: droplets::DropletSpatialGrid::new(planet_count),
            spawn_scratch: Vec::with_capacity(64),
            shed_scratch: Vec::with_capacity(32),
            splash_scratch: Vec::with_capacity(32),
            poses_start_scratch: vec![PlanetPose::default(); planet_count],
            poses_end_scratch: vec![PlanetPose::default(); planet_count],
            max_capture_scratch: vec![0.0; planet_count],
            config,
            planets,
            ledger: PlanetaryWaterLedger::default(),
        };
        world.refresh_ledger();
        Ok(world)
    }

    pub fn config(&self) -> PlanetaryWaterConfig {
        self.config
    }

    pub fn planets(&self) -> &[PolarPlanet] {
        &self.planets
    }

    pub fn droplets(&self) -> &[PlanetaryDroplet] {
        &self.droplets
    }

    pub fn ledger(&self) -> PlanetaryWaterLedger {
        self.ledger
    }

    pub fn total_volume(&self) -> f64 {
        self.ledger.total_volume
    }

    /// Appends another planet's polar water surface to this world without
    /// disturbing existing planets, droplets, or volume accounting, returning
    /// the new planet's index.
    pub fn add_planet(&mut self, spec: PlanetWaterSpec) -> Result<usize, PlanetaryWaterError> {
        if self.planets.len() >= MAX_PLANETS {
            return Err(PlanetaryWaterError::TooManyPlanets);
        }
        let planet = PolarPlanet::new(spec)?;
        let index = self.planets.len();
        self.planets.push(planet);
        self.poses_start_scratch.push(PlanetPose::default());
        self.poses_end_scratch.push(PlanetPose::default());
        self.max_capture_scratch.push(0.0);
        self.droplet_grid.mark_dirty();
        self.refresh_ledger();
        Ok(index)
    }

    /// Updates a planet's target rigid pose (position, linear velocity,
    /// rotation, spin) for the upcoming `step`, interpolating continuously
    /// from its previous stepped pose across substeps.
    pub fn set_planet_pose(
        &mut self,
        planet: usize,
        pose: PlanetPose,
    ) -> Result<(), PlanetaryWaterError> {
        if !pose.valid() {
            return Err(PlanetaryWaterError::InvalidPlanet);
        }
        let Some(target) = self.planets.get_mut(planet) else {
            return Err(PlanetaryWaterError::InvalidIndex);
        };
        if !target.pose_updated {
            target.prev_pose = target.pose;
            target.pose_updated = true;
        }
        target.pose = pose;
        Ok(())
    }

    /// Snaps both a planet's current pose and its substep start pose to `pose`
    /// without scheduling motion across the next step. Useful for synchronizing
    /// pre-step immersion frames before calling [`Self::set_planet_pose`] with
    /// the post-step pose.
    pub fn snap_planet_pose(
        &mut self,
        planet: usize,
        pose: PlanetPose,
    ) -> Result<(), PlanetaryWaterError> {
        if !pose.valid() {
            return Err(PlanetaryWaterError::InvalidPlanet);
        }
        let Some(target) = self.planets.get_mut(planet) else {
            return Err(PlanetaryWaterError::InvalidIndex);
        };
        target.prev_pose = pose;
        target.pose = pose;
        target.pose_updated = false;
        Ok(())
    }

    /// Synchronizes a planet's polar bed radii from destructible terrain.
    ///
    /// Lowering `bed_radius[i]` (crater blast) keeps `volume[i]` intact so the
    /// local surface drops and surrounding ocean rushes into the crater.
    /// Passing `bed_radius[i] <= 0.0` signals a completely breached crust
    /// sector, releasing its water cleanly into ballistic droplets rather than
    /// discarding volume.
    pub fn update_bed_radii(
        &mut self,
        planet: usize,
        new_bed: &[f64],
    ) -> Result<(), PlanetaryWaterError> {
        let planet_count = self.planets.len();
        let Some(target) = self.planets.get_mut(planet) else {
            return Err(PlanetaryWaterError::InvalidIndex);
        };
        if new_bed.len() != target.bed_radius.len()
            || new_bed.iter().any(|r| !r.is_finite() || *r < 0.0)
        {
            return Err(PlanetaryWaterError::InvalidPlanet);
        }
        self.spawn_scratch.clear();
        let released = target.apply_bed_radii(planet, new_bed, &mut self.spawn_scratch);
        self.ledger.breach_released += released;
        for droplet in self.spawn_scratch.drain(..) {
            let inserted = droplets::push_mandatory(
                &mut self.droplets,
                &mut self.droplet_grid,
                self.config.max_droplets,
                planet_count,
                droplet,
                &mut self.ledger,
            );
            debug_assert!(
                inserted,
                "valid config guarantees positive droplet capacity"
            );
        }
        self.refresh_ledger();
        Ok(())
    }

    /// Register the exposed porous columns after a terrain update. A material
    /// replacement at unchanged elevation releases any previously held water.
    pub fn set_soil_columns(
        &mut self,
        planet: usize,
        columns: &[usize],
    ) -> Result<(), PlanetaryWaterError> {
        let pool = self
            .planets
            .get_mut(planet)
            .ok_or(PlanetaryWaterError::InvalidIndex)?;
        if columns.iter().any(|&col| col >= pool.columns()) {
            return Err(PlanetaryWaterError::InvalidIndex);
        }
        pool.soil.retain(|&col, stored| {
            if columns.contains(&col) {
                return true;
            }
            pool.volume[col] += *stored;
            false
        });
        for &col in columns {
            pool.soil.entry(col).or_default();
        }
        self.refresh_ledger();
        Ok(())
    }

    /// Bind water in contact with exposed soil. Both limits are equivalent
    /// depths (m) across the column's arc. Excess remains free to flow.
    pub fn infiltrate(
        &mut self,
        planet: usize,
        capacity: f64,
        depth: f64,
    ) -> Result<(), PlanetaryWaterError> {
        if ![capacity, depth]
            .iter()
            .all(|v| (0.0..=MAX_AMOUNT).contains(v))
        {
            return Err(PlanetaryWaterError::InvalidAmount);
        }
        let pool = self
            .planets
            .get_mut(planet)
            .ok_or(PlanetaryWaterError::InvalidIndex)?;
        let width = pool.dtheta();
        let mut moved = 0.;
        for (&col, stored) in &mut pool.soil {
            let arc = width * pool.bed_radius[col];
            let take = (capacity * arc - *stored)
                .max(0.)
                .min(depth * arc)
                .min(pool.volume[col]);
            pool.volume[col] -= take;
            *stored += take;
            moved += take;
        }
        self.ledger.planet_volume -= moved;
        self.ledger.soil_volume += moved;
        Ok(())
    }

    /// The plant model accounts for food and water as resource units. Water
    /// used in a growth tick returns to the air as vapor on the same tick.
    pub fn transpire(
        &mut self,
        planet: usize,
        column: usize,
        amount: f64,
    ) -> Result<f64, PlanetaryWaterError> {
        if !(0.0..=MAX_AMOUNT).contains(&amount) {
            return Err(PlanetaryWaterError::InvalidAmount);
        }
        let pool = self
            .planets
            .get_mut(planet)
            .ok_or(PlanetaryWaterError::InvalidIndex)?;
        let stored = pool
            .soil
            .get_mut(&column)
            .ok_or(PlanetaryWaterError::InvalidIndex)?;
        let moved = amount.min(*stored);
        *stored -= moved;
        pool.vapor += moved;
        self.ledger.soil_volume -= moved;
        self.ledger.vapor_volume += moved;
        self.ledger.transpiration += moved;
        Ok(moved)
    }

    /// Transfer surface liquid and exposed soil moisture into this planet's vapor reserve. The host
    /// supplies a radial drop (m) per wet column and a total capacity (m²).
    /// Nonpositive or nonfinite drops leave the column alone. Neither hull
    /// displacement nor water in flight can be transferred.
    pub fn evaporate(
        &mut self,
        planet: usize,
        capacity: f64,
        mut drop_m: impl FnMut(&PolarPlanet, usize) -> f64,
    ) -> Result<f64, PlanetaryWaterError> {
        if !capacity.is_finite() || !(0.0..=MAX_AMOUNT).contains(&capacity) {
            return Err(PlanetaryWaterError::InvalidAmount);
        }
        let pool = self
            .planets
            .get_mut(planet)
            .ok_or(PlanetaryWaterError::InvalidIndex)?;
        let room = capacity - pool.vapor;
        let mut moved = 0.;
        for col in 0..pool.columns() {
            if room <= moved {
                break;
            }
            let liquid = pool.volume[col];
            if liquid <= 0. && pool.soil_water(col) <= 0. {
                continue;
            }
            let drop = drop_m(pool, col);
            if !drop.is_finite() || drop <= 0. {
                continue;
            }
            if liquid <= 0. {
                // Exposed pores dry more slowly than open water. A layer
                // of liquid shields them until it recedes.
                let arc = pool.bed_radius[col] * pool.dtheta();
                let stored = pool.soil.get_mut(&col).unwrap();
                let loss = (0.15 * drop * arc).min(room - moved).min(*stored);
                *stored -= loss;
                moved += loss;
                continue;
            }
            let surface = pool.surface_radius_at(col);
            let amount = if drop >= surface - pool.bed_radius[col] {
                liquid
            } else {
                annular_volume(surface - drop, surface, pool.dtheta()).min(liquid)
            };
            pool.volume[col] -= amount.min(room - moved);
            moved += liquid - pool.volume[col];
        }
        if moved > 0. {
            pool.vapor += moved;
            self.refresh_ledger();
        }
        Ok(moved)
    }

    /// Condense up to `amount` m² on the source planet without adding water.
    pub fn condense(&mut self, planet: usize, amount: f64) -> Result<f64, PlanetaryWaterError> {
        if !amount.is_finite() || !(0.0..=MAX_AMOUNT).contains(&amount) {
            return Err(PlanetaryWaterError::InvalidAmount);
        }
        let pool = self
            .planets
            .get_mut(planet)
            .ok_or(PlanetaryWaterError::InvalidIndex)?;
        let moved = pool.vapor.min(amount);
        pool.vapor -= moved;
        pool.cloud += moved;
        self.ledger.vapor_volume -= moved;
        self.ledger.cloud_volume += moved;
        Ok(moved)
    }

    /// Release one co-rotating parcel at a planet-local angle. A full
    /// droplet pool leaves this water in the cloud for a later step.
    pub fn rain(
        &mut self,
        planet: usize,
        local_angle: f64,
        radius: f64,
        amount: f64,
    ) -> Result<f64, PlanetaryWaterError> {
        self.rain_with_wind(planet, local_angle, radius, amount, 0.)
    }

    /// Release a drop with the cloud's tangential speed relative to the
    /// rotating surface. After release the normal ballistic solver takes over.
    pub fn rain_with_wind(
        &mut self,
        planet: usize,
        local_angle: f64,
        radius: f64,
        amount: f64,
        wind_m_s: f32,
    ) -> Result<f64, PlanetaryWaterError> {
        if !wind_m_s.is_finite()
            || !amount.is_finite()
            || !(0.0..=MAX_AMOUNT).contains(&amount)
            || !local_angle.is_finite()
            || !radius.is_finite()
            || radius <= 0.
        {
            return Err(PlanetaryWaterError::InvalidAmount);
        }
        let count = self.planets.len();
        let pool = self
            .planets
            .get_mut(planet)
            .ok_or(PlanetaryWaterError::InvalidIndex)?;
        let volume = pool.cloud.min(amount);
        if volume <= 0.
            || self.droplets.len() >= self.config.max_droplets
            || radius <= pool.surface_radius_at(pool.angle_to_column(local_angle))
        {
            return Ok(0.);
        }
        let position = pool.pose.world_point(radius, local_angle);
        let velocity = pool.pose.surface_velocity(radius, local_angle)
            + pool.pose.tangent_dir(local_angle) * wind_m_s;
        if !position.x.is_finite()
            || !position.y.is_finite()
            || !velocity.x.is_finite()
            || !velocity.y.is_finite()
        {
            return Err(PlanetaryWaterError::InvalidAmount);
        }
        let drop = PlanetaryDroplet {
            position,
            velocity,
            volume,
            age: 0.,
            source_planet: Some(planet),
            from_cloud: true,
            launch_grace: 0.,
        };
        if !droplets::push_local_or_fair(
            &mut self.droplets,
            &mut self.droplet_grid,
            self.config.max_droplets,
            count,
            drop,
            &mut self.ledger,
        ) {
            return Ok(0.);
        }
        pool.cloud -= volume;
        self.ledger.cloud_volume -= volume;
        self.ledger.droplet_volume += volume;
        self.ledger.rainfall += volume;
        Ok(volume)
    }

    /// Adds unit-depth liquid volume (m²) directly to one angular column.
    pub fn add_column_volume(
        &mut self,
        planet: usize,
        column: usize,
        amount: f64,
    ) -> Result<(), PlanetaryWaterError> {
        if !amount.is_finite() || !(0.0..=MAX_AMOUNT).contains(&amount) {
            return Err(PlanetaryWaterError::InvalidAmount);
        }
        let Some(target) = self.planets.get_mut(planet) else {
            return Err(PlanetaryWaterError::InvalidIndex);
        };
        let Some(slot) = target.volume.get_mut(column) else {
            return Err(PlanetaryWaterError::InvalidIndex);
        };
        if target.bed_radius[column] <= 0.0 {
            return Err(PlanetaryWaterError::InvalidPlanet);
        }
        *slot += amount;
        self.ledger.added += amount;
        self.refresh_ledger();
        Ok(())
    }

    /// Fills every intact column on `planet` up to at least `target_surface_radius`,
    /// returning the total liquid volume added (m²).
    pub fn fill_to_surface_radius(
        &mut self,
        planet: usize,
        target_surface_radius: f64,
    ) -> Result<f64, PlanetaryWaterError> {
        let max_area = annular_volume(0.0, target_surface_radius, TAU);
        if !target_surface_radius.is_finite()
            || target_surface_radius <= 0.0
            || !max_area.is_finite()
            || max_area > MAX_AMOUNT
        {
            return Err(PlanetaryWaterError::InvalidAmount);
        }
        let Some(target) = self.planets.get_mut(planet) else {
            return Err(PlanetaryWaterError::InvalidIndex);
        };
        let added = target.fill_to_surface_radius(target_surface_radius);
        self.ledger.added += added;
        self.refresh_ledger();
        Ok(added)
    }

    /// Fills intact columns within `center_angle ± half_arc` (planet-local
    /// radians) up to at least `target_surface_radius`, returning added volume.
    pub fn fill_arc_to_surface_radius(
        &mut self,
        planet: usize,
        center_angle: f64,
        half_arc: f64,
        target_surface_radius: f64,
    ) -> Result<f64, PlanetaryWaterError> {
        let max_area = annular_volume(0.0, target_surface_radius, TAU);
        if !center_angle.is_finite()
            || !half_arc.is_finite()
            || half_arc <= 0.0
            || !target_surface_radius.is_finite()
            || target_surface_radius <= 0.0
            || !max_area.is_finite()
            || max_area > MAX_AMOUNT
        {
            return Err(PlanetaryWaterError::InvalidAmount);
        }
        let Some(target) = self.planets.get_mut(planet) else {
            return Err(PlanetaryWaterError::InvalidIndex);
        };
        let added = target.fill_arc_to_surface_radius(
            center_angle,
            half_arc.min(std::f64::consts::PI),
            target_surface_radius,
        );
        self.ledger.added += added;
        self.refresh_ledger();
        Ok(added)
    }

    /// Flood-fills the single contiguous recessed basin around `center_angle`
    /// where `bed_radius < waterline`, clamping `waterline` strictly below the
    /// enclosing dry rim columns so the lake starts in exact hydrostatic
    /// equilibrium with zero initial currents.
    pub fn fill_connected_basin_to_radius(
        &mut self,
        planet: usize,
        center_angle: f64,
        target_surface_radius: f64,
    ) -> Result<f64, PlanetaryWaterError> {
        let max_area = annular_volume(0.0, target_surface_radius, TAU);
        if !center_angle.is_finite()
            || !target_surface_radius.is_finite()
            || target_surface_radius <= 0.0
            || !max_area.is_finite()
            || max_area > MAX_AMOUNT
        {
            return Err(PlanetaryWaterError::InvalidAmount);
        }
        let Some(target) = self.planets.get_mut(planet) else {
            return Err(PlanetaryWaterError::InvalidIndex);
        };
        let n = target.columns();
        if n < 3 {
            return Ok(0.0);
        }
        let center_col = target.angle_to_column(center_angle);
        let beds = target.bed_radii();
        let center_bed = beds[center_col];
        if center_bed <= 0.0 || center_bed >= target_surface_radius {
            return Ok(0.0);
        }

        // Expand left and right across connected low columns below the target
        // waterline until encountering enclosing dry rims (or a crust breach).
        let mut left_steps = 0usize;
        while left_steps + 1 < n {
            let candidate = (center_col + n - (left_steps + 1)) % n;
            let bed = beds[candidate];
            if bed <= 0.0 || bed >= target_surface_radius {
                break;
            }
            left_steps += 1;
        }
        let mut right_steps = 0usize;
        while left_steps + right_steps + 1 < n {
            let candidate = (center_col + right_steps + 1) % n;
            let bed = beds[candidate];
            if bed <= 0.0 || bed >= target_surface_radius {
                break;
            }
            right_steps += 1;
        }
        let total_cols = left_steps + right_steps + 1;
        if total_cols >= n {
            let added = target.fill_to_surface_radius(target_surface_radius);
            self.ledger.added += added;
            self.refresh_ledger();
            return Ok(added);
        }

        let rim_left = beds[(center_col + n - (left_steps + 1)) % n];
        let rim_right = beds[(center_col + right_steps + 1) % n];
        if rim_left <= 0.0 || rim_right <= 0.0 {
            return Ok(0.0);
        }
        let safe_surface = target_surface_radius.min(rim_left.min(rim_right) - 0.05);
        if safe_surface <= center_bed {
            return Ok(0.0);
        }

        let dtheta = target.dtheta();
        let mut added = 0.0;
        let start_col = (center_col + n - left_steps) % n;
        for step in 0..total_cols {
            let col = (start_col + step) % n;
            let bed = target.bed_radii()[col];
            if bed <= 0.0 || safe_surface <= bed {
                continue;
            }
            let target_vol = annular_volume(bed, safe_surface, dtheta);
            let cur_vol = target.volumes()[col];
            if target_vol > cur_vol {
                let delta = target_vol - cur_vol;
                target.volume[col] += delta;
                added += delta;
            }
        }
        self.ledger.added += added;
        self.refresh_ledger();
        Ok(added)
    }

    /// Spawns a world-space ballistic droplet directly (e.g., rain or test probe).
    pub fn spawn_droplet(
        &mut self,
        position: Vec2,
        velocity: Vec2,
        volume: f64,
        source_planet: Option<usize>,
    ) -> Result<(), PlanetaryWaterError> {
        if !position.x.is_finite()
            || !position.y.is_finite()
            || !velocity.x.is_finite()
            || !velocity.y.is_finite()
            || !volume.is_finite()
            || volume <= 0.0
            || volume > MAX_AMOUNT
        {
            return Err(PlanetaryWaterError::InvalidAmount);
        }
        if let Some(index) = source_planet
            && index >= self.planets.len()
        {
            return Err(PlanetaryWaterError::InvalidIndex);
        }
        let droplet = PlanetaryDroplet {
            position,
            velocity,
            volume,
            age: 0.0,
            source_planet,
            from_cloud: false,
            launch_grace: if source_planet.is_some() { 0.08 } else { 0.0 },
        };
        let inserted = droplets::push_mandatory(
            &mut self.droplets,
            &mut self.droplet_grid,
            self.config.max_droplets,
            self.planets.len(),
            droplet,
            &mut self.ledger,
        );
        if inserted {
            self.ledger.added += volume;
        }
        self.refresh_ledger();
        Ok(())
    }

    /// Couple a passing gust to open water. Sample the extra tangential air
    /// velocity (m/s, CCW positive) at local face angles in radians. Only
    /// velocities change here. The ordinary polar flux step moves the water.
    pub fn drive_surface_wind(
        &mut self,
        planet: usize,
        dt: f64,
        gust: impl Fn(f64) -> f32,
    ) -> Result<(), PlanetaryWaterError> {
        if !dt.is_finite() || dt < 0. {
            return Err(PlanetaryWaterError::InvalidAmount);
        }
        let pool = self
            .planets
            .get_mut(planet)
            .ok_or(PlanetaryWaterError::InvalidIndex)?;
        let n = pool.columns();
        for face in 0..n {
            let left = (face + n - 1) % n;
            if pool.volume[left] <= 0. || pool.volume[face] <= 0. {
                continue;
            }
            let wind = f64::from(gust(face as f64 * pool.dtheta()));
            if wind == 0. || !wind.is_finite() {
                continue;
            }
            let sill = pool.bed_radius[left].max(pool.bed_radius[face]);
            let depth = pool
                .surface_radius_at(left)
                .min(pool.surface_radius_at(face))
                - sill;
            if depth <= 0. {
                continue;
            }
            // Surface stress falls off in deep water. Bound the acceleration
            // at 3 m/s² and never overshoot the driving speed in one step.
            let speed = &mut pool.velocity[face];
            let slip = wind - *speed;
            let fraction = (0.12 * wind.abs() * dt.min(MAX_STEP) / depth.max(1.)).min(1.);
            *speed += (slip * fraction).clamp(-3. * dt.min(MAX_STEP), 3. * dt.min(MAX_STEP));
        }
        Ok(())
    }

    /// Extracts water from columns in `impulse.local_angle ± impulse.half_arc`
    /// on `planet`, launching compact ballistic splash droplets and imparting an
    /// outward tangential wave impulse to neighboring ocean columns. Strictly
    /// conserves total volume.
    pub fn kick_splash(
        &mut self,
        planet: usize,
        impulse: SplashImpulse,
    ) -> Result<f64, PlanetaryWaterError> {
        if !impulse.valid() {
            return Err(PlanetaryWaterError::InvalidAmount);
        }
        let planet_count = self.planets.len();
        let Some(target) = self.planets.get_mut(planet) else {
            return Err(PlanetaryWaterError::InvalidIndex);
        };
        self.splash_scratch.clear();
        let mut ejected = target.kick_splash(planet, impulse, &mut self.splash_scratch);
        let mut returned = 0.0;
        for candidate in self.splash_scratch.drain(..) {
            let inserted = droplets::push_local_or_fair(
                &mut self.droplets,
                &mut self.droplet_grid,
                self.config.max_droplets,
                planet_count,
                candidate.droplet,
                &mut self.ledger,
            );
            if !inserted {
                self.planets[planet].volume[candidate.fallback_col] += candidate.droplet.volume;
                returned += candidate.droplet.volume;
            }
        }
        ejected = (ejected - returned).max(0.0);
        self.refresh_ledger();
        Ok(ejected)
    }

    /// Steps polar oceans and ballistic droplets using the built-in multi-planet
    /// spherical gravity field derived from every planet's pose, reference radius,
    /// and surface gravity.
    pub fn step(&mut self, dt: f64) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let clamped = dt.min(MAX_STEP);
        let substeps = (clamped / SUBSTEP).ceil().max(1.0) as usize;
        let sub_dt = clamped / substeps as f64;
        for sub_idx in 0..substeps {
            let s0 = sub_idx as f64 / substeps as f64;
            let s1 = (sub_idx + 1) as f64 / substeps as f64;
            self.step_substep_builtin(sub_dt, s0, s1);
        }
        self.commit_step_poses();
        self.refresh_ledger();
    }

    /// Steps polar oceans and ballistic droplets with a caller-supplied N-body
    /// gravity field (e.g., `engine_gravity::sample_acceleration`), returning
    /// gravitational acceleration (m/s²) at any world position.
    pub fn step_with_gravity<F>(&mut self, dt: f64, mut gravity_at: F)
    where
        F: FnMut(Vec2) -> Vec2,
    {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let clamped = dt.min(MAX_STEP);
        let substeps = (clamped / SUBSTEP).ceil().max(1.0) as usize;
        let sub_dt = clamped / substeps as f64;
        for sub_idx in 0..substeps {
            let s0 = sub_idx as f64 / substeps as f64;
            let s1 = (sub_idx + 1) as f64 / substeps as f64;
            self.step_substep(sub_dt, s0, s1, &mut gravity_at);
        }
        self.commit_step_poses();
        self.refresh_ledger();
    }

    /// Evaluates radial buoyancy, water velocity, and drag for a circular body
    /// against the nearest planet that wets it.
    pub fn immersion(&self, body: PlanetaryBodyQuery) -> PlanetaryImmersion {
        immersion::query_world(self, body)
    }

    /// Evaluates radial buoyancy, water velocity, and drag for a circular body
    /// against one specific planet.
    pub fn planet_immersion(
        &self,
        planet: usize,
        body: PlanetaryBodyQuery,
    ) -> Result<PlanetaryImmersion, PlanetaryWaterError> {
        let Some(target) = self.planets.get(planet) else {
            return Err(PlanetaryWaterError::InvalidIndex);
        };
        Ok(immersion::query_planet(planet, target, self.config, body))
    }

    /// If `world_point` lies inside the water layer of any planet (`bed_radius
    /// <= r <= surface_radius` with visible depth `> 0.02 m`), returns that
    /// planet's outward radial unit vector and local surface water velocity.
    pub fn submerged_point_info(&self, world_point: Vec2) -> Option<(Vec2, Vec2)> {
        if !world_point.x.is_finite() || !world_point.y.is_finite() {
            return None;
        }
        for planet in &self.planets {
            let pose = planet.pose();
            let (r, theta) = pose.world_to_local_polar(world_point);
            let col = planet.angle_to_column(theta);
            let depth = planet.depth_at(col);
            if depth > 0.02
                && r <= planet.surface_radius_at(col)
                && r >= planet.bed_radii()[col] - 0.1
            {
                let up = pose.radial_dir(theta);
                let tang_v = planet.column_tangential_velocity(col) as f32;
                let vel = pose.surface_velocity(r, theta) + pose.tangent_dir(theta) * tang_v;
                return Some((up, vel));
            }
        }
        None
    }

    /// Returns true if `world_point` lies inside the water layer of any planet
    /// (`bed_radius <= r <= surface_radius` with visible depth `> 0.02 m`).
    pub fn is_point_submerged(&self, world_point: Vec2) -> bool {
        self.submerged_point_info(world_point).is_some()
    }

    /// Returns `(bed_radius, surface_radius, depth)` at `world_point`'s local
    /// bearing on `planet`, or `None` if `planet` is out of range or `world_point`
    /// is non-finite.
    pub fn planet_column_at_world(
        &self,
        planet: usize,
        world_point: Vec2,
    ) -> Option<(f64, f64, f64)> {
        if !world_point.x.is_finite() || !world_point.y.is_finite() {
            return None;
        }
        let target = self.planets.get(planet)?;
        let (_, theta) = target.pose().world_to_local_polar(world_point);
        let col = target.angle_to_column(theta);
        let bed = target.bed_radii()[col];
        let surface = target.surface_radius_at(col);
        Some((bed, surface, (surface - bed).max(0.0)))
    }

    /// Produces exact area-preserving compact droplet shapes (reusing
    /// [`crate::DropletShape`]) oriented along each droplet's velocity relative
    /// to its nearest planet.
    pub fn droplet_shapes(&self) -> Vec<crate::DropletShape> {
        let mut out = Vec::with_capacity(self.droplets.len());
        self.write_droplet_shapes(&mut out);
        out
    }

    /// Allocation-free variant of [`Self::droplet_shapes`] that reuses `out`.
    pub fn write_droplet_shapes(&self, out: &mut Vec<crate::DropletShape>) {
        droplets::write_shapes(self, out);
    }

    /// Extracts closed, non-self-intersecting world-space water arc polygons
    /// and exposed rim polylines for every wet ocean/lake on every planet,
    /// using camera-aware LOD stride to stay within Pi 4/5 primitive budgets.
    pub fn render_arcs(&self, camera_height: f64, viewport_height: f64) -> Vec<PolarWaterArc> {
        render::build_arcs(&self.planets, camera_height, viewport_height)
    }

    fn fill_substep_poses(&mut self, s0: f64, s1: f64) {
        self.poses_start_scratch.clear();
        self.poses_end_scratch.clear();
        for planet in &self.planets {
            if planet.pose_updated {
                self.poses_start_scratch
                    .push(planet.prev_pose.lerp(planet.pose, s0));
                self.poses_end_scratch
                    .push(planet.prev_pose.lerp(planet.pose, s1));
            } else {
                self.poses_start_scratch.push(planet.pose);
                self.poses_end_scratch.push(planet.pose);
            }
        }
    }

    fn commit_step_poses(&mut self) {
        for planet in &mut self.planets {
            planet.prev_pose = planet.pose;
            planet.pose_updated = false;
        }
    }

    fn step_substep_builtin(&mut self, sub_dt: f64, s0: f64, s1: f64) {
        self.fill_substep_poses(s0, s1);
        self.step_planets(sub_dt);
        self.max_capture_scratch.clear();
        for planet in &self.planets {
            self.max_capture_scratch.push(planet.max_capture_radius());
        }
        // Evaluate spherical multi-body gravity directly from the planet list
        // without cloning it.
        droplets::step_droplets_builtin(
            &mut self.planets,
            &self.poses_start_scratch,
            &self.poses_end_scratch,
            &self.max_capture_scratch,
            &mut self.droplets,
            &mut self.droplet_grid,
            &mut self.spawn_scratch,
            self.config,
            sub_dt,
            &mut self.ledger,
        );
    }

    fn step_substep<F>(&mut self, sub_dt: f64, s0: f64, s1: f64, gravity_at: &mut F)
    where
        F: FnMut(Vec2) -> Vec2,
    {
        self.fill_substep_poses(s0, s1);
        self.step_planets(sub_dt);
        self.max_capture_scratch.clear();
        for planet in &self.planets {
            self.max_capture_scratch.push(planet.max_capture_radius());
        }
        droplets::step_droplets_with_gravity(
            &mut self.planets,
            &self.poses_start_scratch,
            &self.poses_end_scratch,
            &self.max_capture_scratch,
            &mut self.droplets,
            &mut self.droplet_grid,
            &mut self.spawn_scratch,
            self.config,
            sub_dt,
            gravity_at,
            &mut self.ledger,
        );
    }

    fn step_planets(&mut self, sub_dt: f64) {
        let planet_count = self.planets.len();
        for planet_idx in 0..planet_count {
            let sub_pose = self.poses_end_scratch[planet_idx];
            self.planets[planet_idx].plan_supercritical_shed(
                planet_idx,
                sub_pose,
                sub_dt,
                &mut self.shed_scratch,
            );
            for candidate in self.shed_scratch.drain(..) {
                let inserted = droplets::push_local_or_fair(
                    &mut self.droplets,
                    &mut self.droplet_grid,
                    self.config.max_droplets,
                    planet_count,
                    candidate.droplet,
                    &mut self.ledger,
                );
                if inserted {
                    let deducted = self.planets[planet_idx]
                        .commit_shed_cluster(candidate.col_start, candidate.col_end);
                    self.ledger.spin_released += deducted;
                }
            }
            self.planets[planet_idx].step_polar_adaptive(self.config, sub_dt);
        }
    }

    fn refresh_ledger(&mut self) {
        let planet_volume: f64 = self.planets.iter().map(PolarPlanet::total_volume).sum();
        let droplet_volume: f64 = self.droplets.iter().map(|d| d.volume).sum();
        self.ledger.planet_volume = planet_volume;
        self.ledger.droplet_volume = droplet_volume;
        self.ledger.vapor_volume = self.planets.iter().map(PolarPlanet::vapor_volume).sum();
        self.ledger.cloud_volume = self.planets.iter().map(PolarPlanet::cloud_volume).sum();
        self.ledger.soil_volume = self
            .planets
            .iter()
            .flat_map(|p| p.soil.values())
            .fold(0., |sum, v| sum + v);
        self.ledger.total_volume = planet_volume
            + droplet_volume
            + self.ledger.vapor_volume
            + self.ledger.cloud_volume
            + self.ledger.soil_volume;
    }
}

pub(super) fn wrap_angle_delta(a: f64, b: f64) -> f64 {
    let mut d = (a - b).rem_euclid(TAU);
    if d > std::f64::consts::PI {
        d -= TAU;
    }
    d
}

pub(super) fn nearest_planet_gravity(planets: &[PolarPlanet], position: Vec2) -> (f64, Vec2) {
    let mut best_dist_sq = f64::INFINITY;
    let mut best = (DEFAULT_GRAVITY_ANCHOR, Vec2::ZERO);
    for planet in planets {
        let dx = f64::from(position.x - planet.pose.center.x);
        let dy = f64::from(position.y - planet.pose.center.y);
        let dist_sq = dx * dx + dy * dy;
        if dist_sq < best_dist_sq {
            best_dist_sq = dist_sq;
            let r = dist_sq.sqrt();
            let g = polar::radial_gravity(
                planet.reference_radius(),
                planet.surface_gravity(),
                r.max(planet.min_bed_radius()),
            );
            let local_vel = if r > 1e-6 {
                let (sin, cos) = (dy / r, dx / r);
                let tang = Vec2::new(-sin as f32, cos as f32);
                planet.pose.velocity + tang * (planet.pose.omega * r) as f32
            } else {
                planet.pose.velocity
            };
            best = (g.max(0.1), local_vel);
        }
    }
    best
}
