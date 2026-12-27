//! Analytic atmospheres. Freeze planet motion once per physics step or
//! observation, then sample that same field at any number of world positions.

use crate::{MAX_PLANETS, PlanetId, SpacewarsState, surface_sortie::SurfaceSortieState};
use engine_core::{
    Color, Vec2,
    rng::{random_unit_f32, seeded_rng},
};
use engine_rapier::world::drag::Air;

mod live;
mod storm;
pub use storm::Storm;
pub(crate) use storm::StormTrack;
pub mod profiling;
pub use live::DragDiagnostics;
pub(crate) use live::{DragCache, apply_drag};

const ATMOSPHERE_SEED_SALT: u64 = 0x4149_525f_4241_4701;
const WIND_SEED_SALT: u64 = 0x5749_4e44_0000_0001;
pub(crate) const MAX_WIND_M_S: f32 = 6.;
pub(crate) const FREE_WIND_HEIGHT: f32 = 8.;
const _: () = assert!(MAX_PLANETS <= u128::BITS as usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum Profile {
    Airless,
    Thin,
    Thick,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Parameters {
    /// Meters above the nominal radius.
    pub height: f32,
    /// Tonnes per cubic meter at and below the nominal radius.
    pub surface_density: f32,
    pub color: Color,
}

impl Profile {
    /// First flight calibration, independent of ownership and planet art.
    pub const fn v1(self) -> Parameters {
        match self {
            Self::Airless => Parameters {
                height: 0.0,
                surface_density: 0.0,
                color: Color::CLEAR,
            },
            Self::Thin => Parameters {
                height: 23.0,
                surface_density: 0.02045,
                color: Color::scale_255(139.0, 191.0, 255.0),
            },
            Self::Thick => Parameters {
                height: 39.0,
                surface_density: 0.0625,
                color: Color::scale_255(255.0, 193.0, 126.0),
            },
        }
    }
}

fn assignments(seed: u64, count: usize) -> Box<[Profile]> {
    let mut rng = seeded_rng(seed ^ ATMOSPHERE_SEED_SALT);
    let mut profiles = Vec::with_capacity(count);
    while profiles.len() < count {
        let mut bag = [Profile::Airless, Profile::Thin, Profile::Thick];
        for i in (1..bag.len()).rev() {
            let j = (random_unit_f32(&mut rng) * (i + 1) as f32) as usize;
            bag.swap(i, j);
        }
        profiles.extend(bag.into_iter().take(count - profiles.len()));
    }
    profiles.into_boxed_slice()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldError {
    InvalidStep,
    InvalidPoint,
    InvalidPlanet(PlanetId),
    MismatchedAssignments,
}

/// One occupied shell, in the current solver pose. Excavations stay at
/// surface density. The nominal radius never tracks the edited terrain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layer {
    pub planet: PlanetId,
    pub profile: Profile,
    pub center: Vec2,
    pub radius: f32,
    /// Prevailing m/s above the boundary layer. Positive is counterclockwise.
    pub wind_m_s: f32,
    storm_track: Option<StormTrack>,
    center_of_mass: Vec2,
    velocity: Vec2,
    spin: f32,
}

impl Layer {
    pub(crate) fn density(&self, point: Vec2) -> f32 {
        let params = self.profile.v1();
        let distance_squared = (point - self.center).length_squared();
        let outer = self.radius + params.height;
        if distance_squared >= outer * outer {
            return 0.0;
        }
        let below_top = (outer - distance_squared.sqrt()) / params.height;
        let u = below_top.clamp(0.0, 1.0);
        params.surface_density * (u * u * (3.0 - 2.0 * u))
    }

    fn velocity_at(&self, point: Vec2) -> Vec2 {
        let arm = point - self.center_of_mass;
        let carried = self.velocity + Vec2::new(-arm.y, arm.x) * self.spin;
        carried + self.wind_at(point)
    }

    // The atmosphere circulates about the geometric center, even after
    // excavation moves the center of mass. Surface friction slows the air
    // close to the ground. The cloud base lies above this boundary layer.
    fn wind_at(&self, point: Vec2) -> Vec2 {
        if self.wind_m_s == 0. {
            return Vec2::ZERO;
        }
        let r = point - self.center;
        let distance = r.length();
        let t = ((distance - self.radius) / FREE_WIND_HEIGHT).clamp(0., 1.);
        let fraction = t * t * (3. - 2. * t);
        Vec2::new(-r.y, r.x) * (self.flow_at(r) * fraction / distance.max(self.radius))
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AtmosphereField {
    layers: Vec<Layer>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Sample {
    pub air: Air,
    sources: u128,
}

impl Sample {
    /// Planet identities in stable index order, even in overlapping shells.
    pub fn sources(self) -> impl Iterator<Item = PlanetId> {
        let mut mask = self.sources;
        std::iter::from_fn(move || {
            if mask == 0 {
                return None;
            }
            let index = mask.trailing_zeros();
            mask &= mask - 1;
            Some(PlanetId(index))
        })
    }
}

fn finite(v: Vec2) -> bool {
    v.x.is_finite() && v.y.is_finite()
}

impl AtmosphereField {
    pub fn layers(&self) -> &[Layer] {
        &self.layers
    }

    /// Combine all sources before applying a single drag impulse. Incremental
    /// weighting preserves the exact velocity of an isolated or co-moving layer.
    pub fn sample(&self, point: Vec2) -> Result<Sample, FieldError> {
        self.sample_after(point, 0.0)
    }

    /// Short coasting prediction between known planet poses. Evaluate in
    /// each translating frame so the spin arm and overlap weights both move.
    pub fn sample_after(&self, point: Vec2, seconds: f32) -> Result<Sample, FieldError> {
        if !seconds.is_finite() || seconds < 0.0 {
            return Err(FieldError::InvalidStep);
        }
        if !finite(point) {
            return Err(FieldError::InvalidPoint);
        }
        let mut sample = Sample::default();
        for layer in &self.layers {
            let point = if seconds == 0.0 {
                point
            } else {
                point - layer.velocity_at(layer.center) * seconds
            };
            let density = layer.density(point);
            if density > 0.0 {
                let air = &mut sample.air;
                air.density += density;
                let mut moving = *layer;
                if let Some(track) = &mut moving.storm_track {
                    track.advance(seconds, layer.spin * seconds);
                }
                air.velocity +=
                    (moving.velocity_at(point) - air.velocity) * (density / air.density);
                if !finite(air.velocity) {
                    return Err(FieldError::InvalidPlanet(layer.planet));
                }
                sample.sources |= 1 << layer.planet.index();
            }
        }
        Ok(sample)
    }

    /// Forecasts advance their own weather clock. A local jetpack survey
    /// also rotates the initial field into its inertial launch axes.
    pub(crate) fn advance_storms(&mut self, seconds: f32, rotation: f32) {
        for layer in &mut self.layers {
            if let Some(track) = &mut layer.storm_track {
                track.advance(seconds, rotation + seconds * layer.spin);
            }
        }
    }

    /// Move a forecast into the supplied planet-origin frames. The observed
    /// velocity already includes any rotation about an offset center of mass.
    pub(crate) fn reframe(&mut self, motion: impl Fn(usize) -> (Vec2, Vec2, f32)) {
        for layer in &mut self.layers {
            let (center, velocity, spin) = motion(layer.planet.index());
            layer.center = center;
            layer.center_of_mass = center;
            layer.velocity = velocity;
            layer.spin = spin;
        }
    }
}

impl SpacewarsState {
    /// Index by PlanetId. An empty slice means Off or an empty system.
    pub fn atmosphere_profiles(&self) -> &[Profile] {
        &self.atmospheres
    }

    pub(crate) fn wind_m_s(&self, planet: usize) -> f32 {
        self.winds.get(planet).copied().map_or(0., f32::from)
    }

    /// With zero seconds, read the completed solver frame for observers.
    /// With positive dt, call after scheduling kinematic targets and before
    /// stepping physics, so even the first tick uses the prescribed motion.
    pub fn atmosphere_field(&self, dt: f32) -> Result<AtmosphereField, FieldError> {
        if !dt.is_finite() || dt < 0.0 {
            return Err(FieldError::InvalidStep);
        }
        let mut field = AtmosphereField::default();
        if self.atmospheres.is_empty() {
            return Ok(field);
        }
        if self.atmospheres.len() != self.planets.len() || self.planets.len() > MAX_PLANETS {
            return Err(FieldError::MismatchedAssignments);
        }
        let solver = &self.physics.world;
        for (index, &profile) in self.atmospheres.iter().enumerate() {
            if profile == Profile::Airless {
                continue;
            }
            let planet = PlanetId(index as u32);
            let radius = self.planets[index].radius;
            let body = self.physics.planet_body(index);
            let motion = if dt == 0.0 {
                solver.motion(body)
            } else {
                solver.incoming_motion(body, dt)
            }
            .ok_or(FieldError::InvalidPlanet(planet))?;
            let center_of_mass = solver
                .center_of_mass(body)
                .ok_or(FieldError::InvalidPlanet(planet))?;
            if !radius.is_finite()
                || radius <= 0.0
                || !finite(motion.position)
                || !finite(center_of_mass)
                || !finite(motion.linear_velocity)
                || !motion.angular_velocity.is_finite()
            {
                return Err(FieldError::InvalidPlanet(planet));
            }
            field.layers.push(Layer {
                planet,
                profile,
                center: motion.position,
                radius,
                wind_m_s: self.wind_m_s(index),
                storm_track: self.storm_track(index, motion.angle),
                center_of_mass,
                velocity: motion.linear_velocity,
                spin: motion.angular_velocity,
            });
        }
        Ok(field)
    }
}

impl SurfaceSortieState {
    /// The material match opts in after layout and spawn generation.
    pub fn enable_seeded_atmospheres(&mut self, seed: u64) {
        self.world.atmospheres = assignments(seed, self.world.planets.len());
        self.world.winds = Box::default();
        self.world.storms = Box::default();
    }

    /// Opt in after seeding air. Alternate circulation between occupied
    /// shells so even a three-planet system has two distinct approaches.
    pub fn enable_seeded_wind(&mut self, seed: u64) {
        self.world.storms = Box::default();
        let mut rng = seeded_rng(seed ^ WIND_SEED_SALT);
        let mut sign = if random_unit_f32(&mut rng) < 0.5 {
            1
        } else {
            -1
        };
        self.world.winds = self
            .world
            .atmospheres
            .iter()
            .map(|profile| {
                if *profile == Profile::Airless {
                    return 0;
                }
                let speed = [2, 4, 6][(random_unit_f32(&mut rng) * 3.) as usize];
                let wind = sign * speed;
                sign = -sign;
                wind
            })
            .collect();
    }

    /// Signed m/s in planet order. Empty when wind is disabled.
    pub fn planet_winds(&self) -> &[i8] {
        &self.world.winds
    }

    /// Return to vacuum without rebuilding the match or changing motion.
    pub fn disable_atmospheres(&mut self) {
        self.world.atmospheres = Box::default();
        self.world.winds = Box::default();
        self.world.storms = Box::default();
        self.world.drag_cache = DragCache::default();
    }

    pub fn atmosphere_profiles(&self) -> &[Profile] {
        self.world.atmosphere_profiles()
    }

    pub fn atmosphere_field(&self) -> Result<AtmosphereField, FieldError> {
        self.world.atmosphere_field(0.0)
    }
}

#[cfg(test)]
mod tests;
