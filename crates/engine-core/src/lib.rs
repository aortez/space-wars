//! Spacewars engine: 2D entities, physics, fluids (later).
//!
//! See `docs/design/reboot-rust-slint.md` for context.

pub mod bounds;
pub mod canvas;
pub mod color;
pub mod config;
pub mod constants;
pub mod fish;
pub mod lighting;
pub mod math;
pub mod parallel;
pub mod physics;
pub mod planning;
pub mod plants;
pub mod rng;
pub mod tank;
pub mod transform;
pub mod workshop;

pub use bounds::{Bounds2, BoundsList, Circle, Line, triangle_high_bounds, triangle_low_bound};
pub use color::Color;
pub use config::{PlayerConfig, SpacewarsConfig};
pub use math::Vec2;
pub use transform::Transform2;

// pub mod bg_star_field;
// pub mod cannon;
// pub mod debris;
// pub mod escape_pod;
// pub mod laser;
// pub mod particle;
// pub mod physics;
// pub mod planet;
// pub mod ship;
