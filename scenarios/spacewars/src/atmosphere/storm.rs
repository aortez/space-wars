//! A travelling front in a rotating planet's frame. Its path depends only on
//! the match seed and simulation time, including when a pilot looks ahead.
use super::*;

const STREAM: u64 = 0x5354_4f52_4d00_0001;
const DURATION: f32 = 36.;
const RAMP: f32 = 5.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct StormTrack {
    first: f32,
    period: f32,
    bearing: f32,
}

/// Instantaneous front. Angles are local on a world and in the sampling
/// frame on a Layer. Signed speed is the *extra* flow at its center.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Storm {
    pub angle: f32,
    pub half_arc: f32,
    pub gust_m_s: f32,
}

fn smooth(x: f32) -> f32 {
    let t = x.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Storm {
    pub(crate) fn gust_at(self, angle: f32) -> f32 {
        let delta = (angle - self.angle + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
            - std::f32::consts::PI;
        self.gust_m_s * smooth(1. - delta.abs() / self.half_arc)
    }
}

impl StormTrack {
    /// Shift the time origin and rotate into the observer's axes.
    pub(super) fn advance(&mut self, seconds: f32, angle: f32) {
        self.first -= seconds;
        self.bearing += angle;
    }

    pub(super) fn at(self, radius: f32, wind: f32) -> Option<Storm> {
        if wind == 0. || self.first >= 0. {
            return None;
        }
        let age = (-self.first) % self.period;
        if age >= DURATION {
            return None;
        }
        let envelope = smooth(age.min(DURATION - age) / RAMP);
        let pulse = 5. + libm::sinf(2.8 * age);
        // The next front emerges farther along the same circulation.
        let speed = wind + 3. * wind.signum();
        Some(Storm {
            angle: (self.bearing - self.first * speed / radius).rem_euclid(std::f32::consts::TAU),
            half_arc: (32. / radius).clamp(0.4, 0.95),
            gust_m_s: wind.signum() * envelope * pulse,
        })
    }
}

impl SurfaceSortieState {
    /// Opt in after seeding prevailing wind. This stream never changes the
    /// atmosphere, terrain, lakes, plants, or starting positions.
    pub fn enable_seeded_storms(&mut self, seed: u64) {
        let mut rng = seeded_rng(seed ^ STREAM);
        self.world.storms = self
            .world
            .winds
            .iter()
            .map(|_| StormTrack {
                first: 6. + 28. * random_unit_f32(&mut rng),
                period: 92. + 48. * random_unit_f32(&mut rng),
                bearing: std::f32::consts::TAU * random_unit_f32(&mut rng),
            })
            .collect();
    }

    pub fn storms_enabled(&self) -> bool {
        !self.world.storms.is_empty()
    }
}

impl SpacewarsState {
    pub(super) fn storm_track(&self, index: usize, rotation: f32) -> Option<StormTrack> {
        let mut track = *self.storms.get(index)?;
        track.advance(self.tick as f32 * self.config.delta_time(), rotation);
        Some(track)
    }

    pub(crate) fn local_storm(&self, index: usize) -> Option<Storm> {
        self.storm_track(index, 0.)?
            .at(self.planets[index].radius, self.wind_m_s(index))
    }
}

impl Layer {
    pub fn storm(&self) -> Option<Storm> {
        self.storm_track?.at(self.radius, self.wind_m_s)
    }

    pub(crate) fn flow_at(&self, radial: Vec2) -> f32 {
        self.wind_m_s
            + self
                .storm()
                .map_or(0., |s| s.gust_at(libm::atan2f(radial.y, radial.x)))
    }
}
