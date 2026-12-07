//! Spacewars pilot dimensions, shared by physics, drawing and bot measurements.
//! The pilot is the physics crate's spaceling, as every scenario takes it.

/// Scale of the suit drawing, which is drawn on a frame twice the pilot's size.
pub const SCALE: f32 = 0.5;
pub const RADIUS: f32 = engine_rapier::spaceling::RADIUS;
pub const HALF_SEGMENT: f32 = engine_rapier::spaceling::HALF_SEGMENT;
/// Distance from the upright actor's center to the soles of its feet.
pub const HALF_HEIGHT: f32 = HALF_SEGMENT + RADIUS;
