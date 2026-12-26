//! Translational drag in a prescribed ambient flow.

use super::*;
use std::time::{Duration, Instant};

/// Optional accumulated wall time for the measured parts of one drag pass.
/// Excludes registration, lookup, skipped bodies and air-frame construction.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DragTimings {
    pub sampling: Duration,
    pub projection: Duration,
    pub impulse: Duration,
}

mod geometry;
pub use geometry::{DragGeometry, DragSection};

/// One sample at the body's center of mass. The default is vacuum.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Air {
    /// Tonnes per cubic meter.
    pub density: f32,
    /// World velocity in meters per second.
    pub velocity: Vec2,
}

/// The default treats a silhouette as a blunt section one meter thick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DragModel {
    pub coefficient: f32,
    pub thickness: f32,
}

impl Default for DragModel {
    fn default() -> Self {
        Self {
            coefficient: 1.0,
            thickness: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragError {
    MissingBody,
    InvalidStep,
    InvalidAir,
    InvalidMotion,
    InvalidMass,
    InvalidGeometry,
    GeometryLimit,
    InvalidCoefficient,
    Overflow,
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct DragReport {
    pub air: Air,
    pub relative_speed: f32,
    /// Projected square meters. Zero when no projection was needed.
    pub area: f32,
    /// Integrated center-of-mass impulse in tonne meters per second.
    pub impulse: Vec2,
}

struct RelativeFlow {
    velocity: Vec2,
    speed: f64,
    density: f64,
}

impl RelativeFlow {
    fn new(velocity: Vec2, air: Air) -> Result<Self, DragError> {
        if !air.density.is_finite() || air.density < 0.0 || !finite_vec2(air.velocity) {
            return Err(DragError::InvalidAir);
        }
        let relative = velocity - air.velocity;
        if !finite_vec2(relative) {
            return Err(DragError::InvalidMotion);
        }
        let x = f64::from(relative.x);
        let y = f64::from(relative.y);
        let speed = (x * x + y * y).sqrt();
        if speed > f64::from(f32::MAX) {
            return Err(DragError::Overflow);
        }
        Ok(Self {
            velocity: relative,
            speed,
            density: f64::from(air.density),
        })
    }

    fn impulse(&self, mass: f32, area: f32, coefficient: f32, dt: f32) -> Result<Vec2, DragError> {
        if !mass.is_finite() || mass <= 0.0 {
            return Err(DragError::InvalidMass);
        }
        if !area.is_finite() || area < 0.0 {
            return Err(DragError::InvalidGeometry);
        }
        // |v'| = |v| / (1 + x). Compute the change directly to avoid losing
        // small impulses through cancellation, and avoid overflow for light bodies.
        let mass = f64::from(mass);
        let x = 0.5
            * self.density
            * f64::from(coefficient)
            * f64::from(area)
            * self.speed
            * f64::from(dt)
            / mass;
        let scale = -mass * (x / (1.0 + x));
        let impulse = Vec2::new(
            (f64::from(self.velocity.x) * scale) as f32,
            (f64::from(self.velocity.y) * scale) as f32,
        );
        finite_vec2(impulse)
            .then_some(impulse)
            .ok_or(DragError::Overflow)
    }
}

fn validate_step(dt: f32, coefficient: f32) -> Result<(), DragError> {
    if !dt.is_finite() || dt < 0.0 {
        return Err(DragError::InvalidStep);
    }
    if !coefficient.is_finite() || coefficient < 0.0 {
        return Err(DragError::InvalidCoefficient);
    }
    Ok(())
}

/// Exact quadratic drag impulse for a constant sample and fixed projected
/// area over dt. Suitable for predictions without constructing a rigid body.
pub fn drag_impulse(
    velocity: Vec2,
    mass: f32,
    air: Air,
    area: f32,
    coefficient: f32,
    dt: f32,
) -> Result<Vec2, DragError> {
    validate_step(dt, coefficient)?;
    RelativeFlow::new(velocity, air)?.impulse(mass, area, coefficient, dt)
}

// Rapier rounds both the impulse and its product with the cached inverse
// mass to f32. At near-total deceleration, round toward rest from the
// original side of the flow. A locked axis has zero effective inverse mass.
fn bounded_component(v: f32, air: f32, inv_mass: f32, impulse: f32) -> Result<f32, DragError> {
    if inv_mass == 0.0 {
        return Ok(0.0);
    }
    let mut j = impulse;
    for _ in 0..4 {
        let next = v + j * inv_mass;
        if next >= v.min(air) && next <= v.max(air) {
            return Ok(j);
        }
        j = j.abs().next_down().copysign(j);
    }
    Err(DragError::Overflow)
}

impl PhysicsWorld {
    /// Apply once before a solver step. The sampler sees the live center of
    /// mass. Return None from the sampler to reject an invalid field read.
    /// Leaves other forces, torques, sleeping bodies and constraints alone.
    pub fn apply_air_drag(
        &mut self,
        id: BodyId,
        geometry: &mut DragGeometry,
        model: DragModel,
        dt: f32,
        sample: impl FnOnce(Vec2) -> Option<Air>,
    ) -> Result<DragReport, DragError> {
        self.apply_air_drag_profiled(id, geometry, model, dt, sample, None)
    }

    /// Same step with optional timings. The ordinary path takes no clock readings.
    pub fn apply_air_drag_profiled(
        &mut self,
        id: BodyId,
        geometry: &mut DragGeometry,
        model: DragModel,
        dt: f32,
        sample: impl FnOnce(Vec2) -> Option<Air>,
        mut timings: Option<&mut DragTimings>,
    ) -> Result<DragReport, DragError> {
        validate_step(dt, model.coefficient)?;
        if !model.thickness.is_finite() || model.thickness <= 0.0 {
            return Err(DragError::InvalidGeometry);
        }
        let handle = self.body_handle(id).ok_or(DragError::MissingBody)?;
        let body = &self.raw.bodies[handle];
        if dt == 0.0 || !body.is_dynamic() || !body.is_enabled() || body.is_sleeping() {
            return Ok(DragReport::default());
        }
        let start = timings.as_ref().map(|_| Instant::now());
        let air = sample(from_rapier(body.center_of_mass())).ok_or(DragError::InvalidAir)?;
        if let (Some(t), Some(start)) = (timings.as_deref_mut(), start) {
            t.sampling += start.elapsed();
        }
        let velocity = from_rapier(body.linvel());
        let flow = RelativeFlow::new(velocity, air)?;
        let mut report = DragReport {
            air,
            relative_speed: flow.speed as f32,
            ..Default::default()
        };
        if air.density == 0.0 || flow.speed == 0.0 || model.coefficient == 0.0 {
            return Ok(report);
        }
        let start = timings.as_ref().map(|_| Instant::now());
        let normal = Vector::new(
            (-f64::from(flow.velocity.y) / flow.speed) as f32,
            (f64::from(flow.velocity.x) / flow.speed) as f32,
        );
        let axis = body.rotation().inverse() * normal;
        report.area = geometry.width(body, &self.raw.colliders, axis)? * model.thickness;
        if let (Some(t), Some(start)) = (timings.as_deref_mut(), start) {
            t.projection += start.elapsed();
        }
        if report.area == 0.0 {
            return Ok(report);
        }
        let start = timings.as_ref().map(|_| Instant::now());
        let j = flow.impulse(body.mass(), report.area, model.coefficient, dt)?;
        let inv = body.mass_properties().effective_inv_mass;
        report.impulse = Vec2::new(
            bounded_component(velocity.x, air.velocity.x, inv.x, j.x)?,
            bounded_component(velocity.y, air.velocity.y, inv.y, j.y)?,
        );
        if report.impulse != Vec2::ZERO {
            self.apply_impulse(id, report.impulse, false);
        }
        if let (Some(t), Some(start)) = (timings, start) {
            t.impulse += start.elapsed();
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests;
