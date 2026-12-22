//! Rapier-backed mechanics for physical Spacewars scenarios.
//!
//! [`world::PhysicsWorld`] is the sole owner of raw Rapier state. Scenario code
//! supplies stable IDs, gameplay intent, kinematic targets, and external force
//! fields, then reads authoritative motion and normalized events.

pub mod buoyancy;
pub mod cannon;
pub mod navigation;
pub mod profile;
pub mod rover;
pub mod spaceling;
pub mod spider;
pub mod tank;
pub mod terrain;
pub mod thruster;
pub mod world;

pub mod root_uptake;

pub mod plant_light;

pub mod grass;

pub mod moss;

pub mod tree;

/// How hard the ground pulls, in meters per second squared, at the one world
/// scale every scenario is made at. `docs/design/world-scale.md` describes it
/// and lists the scenarios still moving to it. Spacewars' surface games weight
/// their planets to pull about this at their surfaces, and the powers of a
/// tank's [`cannon`] are tuned to it. Spacewars' arcade planets, a named
/// exception, pull about 39 times as hard.
pub const SURFACE_GRAVITY: f32 = 18.0;
