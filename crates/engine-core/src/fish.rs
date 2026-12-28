//! Shared schooling, fish posture and native artwork. Hosts provide their own water,
//! navigation, world transform and clipping.
mod schooling;
pub use schooling::{Behavior, Instinct, Neighbors, Visitors, watch_school};

use crate::Vec2;
use engine_common::RenderColor;

pub const MAX_PITCH: f32 = 25.0 * std::f32::consts::PI / 180.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Species {
    Tetra,
    Danio,
    Cory,
}

impl Species {
    pub fn index(self) -> usize {
        match self {
            Self::Tetra => 0,
            Self::Danio => 1,
            Self::Cory => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwimPose {
    /// Nose-up/down pitch; horizontal facing turns independently through depth.
    pub pitch: f32,
    pub facing: f32,
    facing_target: f32,
    pub tail_phase: f32,
}

impl SwimPose {
    pub fn new(tail_phase: f32) -> Self {
        Self {
            facing: 1.,
            facing_target: 1.,
            pitch: 0.,
            tail_phase,
        }
    }

    /// One 60 Hz swim tick in the local right/up frame. Scale sets the
    /// reference swimming speed for hover, pitch and stroke cadence.
    pub fn advance(&mut self, velocity: Vec2, scale: f32) {
        // Keep the last facing during a hover or vertical passage. Tiny current
        // changes must not trigger repeated left/right turns.
        if velocity.x.abs() > scale * 0.35 {
            self.facing_target = velocity.x.signum();
        }
        let turn_step = 6.0 * (1.0 / 60.0);
        self.facing += (self.facing_target - self.facing).clamp(-turn_step, turn_step);
        let desired_pitch = libm::atan2f(velocity.y, velocity.x.abs().max(scale * 0.8))
            .clamp(-MAX_PITCH, MAX_PITCH);
        // Level out while turning edge-on, and relax toward level at rest.
        let desired_pitch = desired_pitch * self.facing.abs();
        self.pitch += (desired_pitch - self.pitch) * 0.1;
        self.tail_phase = (self.tail_phase + 0.13 + velocity.length() / scale * 0.045)
            .rem_euclid(std::f32::consts::TAU);
    }

    /// Offset from the fish center in the local right/up frame. Leave a
    /// sliver of the body and tail visible when the fish turns edge-on.
    pub fn offset(self, x: f32, y: f32, scale: f32) -> Vec2 {
        let direction = if self.facing < 0. { -1. } else { 1. };
        let facing = direction * self.facing.abs().max(0.18);
        (Vec2::new(x * facing, y) * scale).rotate_radians(self.pitch * direction)
    }

    pub fn fin(self) -> f32 {
        libm::sinf(self.tail_phase) * 0.7
    }
}

/// Emit model-space polygons in paint order. Both hosts use the same
/// markings and tail joint, including the sliver seen halfway through a turn.
pub fn native_polygons(
    species: Species,
    fin: f32,
    mut polygon: impl FnMut(&[(f32, f32)], RenderColor),
) {
    let (body, dark, light) = match species {
        Species::Tetra => (
            RenderColor::rgb(0.13, 0.39, 0.51),
            RenderColor::rgb(0.88, 0.10, 0.19),
            RenderColor::rgb(0.22, 0.92, 1.0),
        ),
        Species::Danio => (
            RenderColor::rgb(0.76, 0.75, 0.48),
            RenderColor::rgb(0.08, 0.23, 0.39),
            RenderColor::rgb(0.92, 0.93, 0.72),
        ),
        Species::Cory => (
            RenderColor::rgb(0.64, 0.55, 0.36),
            RenderColor::rgb(0.23, 0.27, 0.24),
            RenderColor::rgb(0.91, 0.81, 0.57),
        ),
    };
    polygon(
        &[
            (-5.2, -2.0 + fin),
            (-2.5, -0.4),
            (-2.5, 0.4),
            (-5.2, 2.0 + fin),
        ],
        body,
    );
    polygon(&[(-2.0, 1.2), (0.0, 2.8), (1.2, 1.2)], body);
    polygon(
        &[
            (-3.2, -0.6),
            (-2.2, -1.5),
            (2.5, -1.5),
            (4.5, -0.5),
            (4.5, 0.5),
            (2.3, 1.5),
            (-2.2, 1.5),
            (-3.2, 0.6),
        ],
        body,
    );
    match species {
        Species::Tetra => {
            polygon(&[(-3.0, 0.0), (3.6, 0.0), (3.6, 0.8), (-3.0, 0.8)], light);
            polygon(
                &[(-2.9, -0.9), (0.8, -1.1), (0.8, -0.05), (-2.9, -0.05)],
                dark,
            );
            polygon(
                &[(0.8, -1.1), (3.0, -0.9), (3.0, -0.1), (0.8, -0.1)],
                RenderColor::rgb(0.64, 0.81, 0.81),
            );
        }
        Species::Danio => {
            for y in [-0.9, 0.0, 0.9] {
                polygon(
                    &[
                        (-2.8, y - 0.2),
                        (3.2, y - 0.2),
                        (3.2, y + 0.2),
                        (-2.8, y + 0.2),
                    ],
                    dark,
                );
            }
            polygon(
                &[
                    (-4.9, -1.2 + fin),
                    (-2.8, -0.2),
                    (-2.8, 0.2),
                    (-4.9, 0.5 + fin),
                ],
                light,
            );
        }
        Species::Cory => {
            polygon(
                &[(-2.0, -1.35), (3.2, -1.35), (3.2, -0.7), (-2.0, -0.7)],
                light,
            );
            for x in [-1.8, 0.2, 2.0] {
                polygon(
                    &[(x, -0.4), (x + 0.8, -0.4), (x + 0.8, 0.6), (x, 0.6)],
                    dark,
                );
            }
            polygon(&[(3.6, -0.6), (5.2, -1.7), (5.4, -1.4), (3.9, -0.3)], light);
            polygon(&[(-0.5, -0.7), (0.8, -2.5), (1.5, -2.2), (1.0, -0.6)], body);
        }
    }
    polygon(&[(2.7, 0.1), (3.7, 0.1), (3.7, 1.05), (2.7, 1.05)], light);
    polygon(
        &[(3.1, 0.25), (3.7, 0.25), (3.7, 0.85), (3.1, 0.85)],
        RenderColor::rgb(0.01, 0.035, 0.045),
    );
}
