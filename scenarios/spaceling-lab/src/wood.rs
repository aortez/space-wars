//! Loose, square-section wood samples. The log is one bare segment
//! of the smallest evergreen, one meter long and half a meter wide.
use super::{ColliderId, PLANET_RADIUS, PhysicsId, PhysicsWorld, Vec2};
use engine_rapier::world::{BodyId, BodyRole, BodySpec, ColliderRole, ColliderSpec};

#[derive(Clone, Copy)]
pub(super) struct Sample {
    pub name: &'static str,
    pub body: BodyId,
    pub half: Vec2,
    pub rounded: bool,
    pub(super) along_surface: f32,
}

impl Sample {
    pub(super) const fn log(id: u64, name: &'static str, x: f32) -> Self {
        Self::new(id, name, 1., 0.50, x)
    }

    const fn new(id: u64, name: &'static str, length: f32, width: f32, along_surface: f32) -> Self {
        Self {
            name,
            body: BodyId::new(PhysicsId::new(id), BodyRole::PRIMARY),
            half: Vec2::new(length * 0.5, width * 0.5),
            rounded: false,
            along_surface,
        }
    }

    pub fn insert(self, physics: &mut PhysicsWorld, omega: f32) {
        let angle = -self.along_surface / PLANET_RADIUS;
        let position = Vec2::Y.rotate_radians(angle) * (PLANET_RADIUS + self.half.y + 0.005);
        self.place(
            physics,
            BodySpec {
                position,
                angle,
                linear_velocity: Vec2::new(-position.y, position.x) * omega,
                angular_velocity: omega,
                ccd_enabled: true,
                ..Default::default()
            },
        );
    }

    pub fn place(self, physics: &mut PhysicsWorld, body: BodySpec) {
        let id = ColliderId::new(self.body.entity, ColliderRole::PRIMARY, 0);
        let mut shape = if self.rounded {
            let mut shape = ColliderSpec::capsule(id, self.half.x - self.half.y, self.half.y);
            shape.local_angle = std::f32::consts::FRAC_PI_2;
            shape
        } else {
            ColliderSpec::cuboid(id, self.half.x, self.half.y)
        };
        shape.density = engine_material::WOOD.density * self.half.y * 2.0;
        assert!(physics.insert_body(self.body, body, &[shape]));
    }
}

pub(super) const WOOD: [Sample; 3] = [
    Sample {
        rounded: true,
        ..Sample::new(3, "Stick", 0.42, 0.14, 0.55)
    },
    Sample::new(4, "Branch", 1.6, 0.25, 4.0),
    Sample::log(5, "Log", -2.4),
];
