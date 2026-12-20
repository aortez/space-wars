//! The slow-load model uses the ground's velocity and local vertical.
//! Free flight and impacts stay in world coordinates.
use super::*;
use engine_rapier::world::SurfaceContact;

#[derive(Clone, Copy)]
pub(in crate::response) enum Reference {
    Level,
    Planet {
        center: Vec2,
        drift: Vec2,
        radius: f32,
        spin: f32,
    },
}

#[derive(Clone, Copy)]
pub(in crate::response) struct Tangent {
    center: Vec2,
    pub up: Vec2,
    pub weight: f32,
}

impl Tangent {
    pub const LEVEL: Self = Self {
        center: Vec2::ZERO,
        up: Vec2::Y,
        weight: 1.,
    };
    pub fn vector(self, v: Vec2) -> Vec2 {
        Vec2::new(self.up.y * v.x - self.up.x * v.y, self.up.dot(v))
    }
    pub fn point(self, v: Vec2) -> Vec2 {
        self.vector(v - self.center)
    }
}

impl Reference {
    pub fn tangent(self, at: Vec2) -> Tangent {
        match self {
            Self::Level => Tangent::LEVEL,
            Self::Planet {
                center,
                spin,
                radius,
                ..
            } => {
                let offset = at - center;
                let up = offset.normalized();
                // Only the inward force in excess of the required
                // centripetal acceleration bears on the supports.
                let inward =
                    -planet::gravity_at(center, at, radius).dot(up) - spin * spin * offset.length();
                Tangent {
                    center,
                    up,
                    weight: inward.max(0.) / GRAVITY,
                }
            }
        }
    }

    pub fn resting(self, world: &PhysicsWorld, body: BodyId) -> bool {
        let Some(mut motion) = world.motion(body) else {
            return false;
        };
        if let Self::Planet {
            center,
            drift,
            spin,
            ..
        } = self
        {
            let offset = world.center_of_mass(body).unwrap() - center;
            motion.linear_velocity -= drift + Vec2::new(-offset.y, offset.x) * spin;
            motion.angular_velocity -= spin;
        }
        slow(motion)
    }

    pub fn support(self, c: &SurfaceContact) -> bool {
        let up = match self {
            Self::Level => Vec2::Y,
            Self::Planet { center, .. } => (c.position - center).normalized(),
        };
        c.normal.dot(up) > 0.5 && c.separation <= 0.025
    }
}
