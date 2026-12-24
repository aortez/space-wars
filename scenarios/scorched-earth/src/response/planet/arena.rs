//! A standalone Scorched duel on a kinematic moon. The existing tank,
//! cannon and contact solvers all work in the inertial frame.
use super::*;
use seam::{BEDROCK, SANDSTONE};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Arena {
    Crag,
    Ledge,
    Bridge,
    Crossing,
    Spire,
}

impl Arena {
    pub const ALL: [Self; 5] = [
        Self::Crag,
        Self::Ledge,
        Self::Bridge,
        Self::Crossing,
        Self::Spire,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Crag => "Crag",
            Self::Ledge => "Ledge",
            Self::Bridge => "Span",
            Self::Crossing => "Causeway",
            Self::Spire => "Spire",
        }
    }
    pub(in crate::response) fn next(self) -> Self {
        let i = Self::ALL.iter().position(|&a| a == self).unwrap();
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
    pub fn radius(self) -> f32 {
        if self == Self::Crag { 40.25 } else { 23.25 }
    }
    pub fn spin(self) -> f32 {
        if self == Self::Crag { 0.08 } else { 0.14 }
    }
    pub fn road(self) -> f32 {
        if self == Self::Crag { 34.25 } else { 19.25 }
    }
    pub(in crate::response) fn spawn(self, player: usize) -> Vec2 {
        let x = match self {
            Self::Crag => [-18., 0.],
            Self::Ledge => [-8.5, 7.],
            Self::Bridge | Self::Crossing => [-8.5, 9.5],
            Self::Spire => [-9.5, 9.5],
        };
        Vec2::new(x[player], self.road() + 1.45)
    }
    // Coordinates are half-metre cells relative to the centre of the moon.
    // Only the separate sandstone deck is partitioned before play.
    pub(in crate::response) fn part(self, x: i32, y: i32) -> (usize, MaterialId) {
        let void = (0, MaterialId::VOID);
        let rock = (0, BEDROCK);
        let stone = (0, SANDSTONE);
        let road = match self {
            Self::Crag => {
                if x == -25 && (68..=77).contains(&y) {
                    return rock;
                }
                if x == -24 && y == 77 || (-23..=24).contains(&x) && (77..=124).contains(&y) {
                    return stone;
                }
                68
            }
            Self::Ledge => {
                if x == -5 && (39..55).contains(&y)
                    || (-5..=15).contains(&x) && (55..=62).contains(&y)
                {
                    return stone;
                }
                38
            }
            Self::Bridge | Self::Crossing => {
                // A low lip on each sloping approach catches a parked tank.
                if y == 39 && x.abs() == 14 {
                    return rock;
                }
                let underside = if self == Self::Bridge { 38 } else { 37 };
                if x.abs() <= 13 && (underside..=38).contains(&y) {
                    return (1, SANDSTONE);
                }
                if x.abs() < 11 && y > 16 {
                    return void;
                }
                38
            }
            Self::Spire => {
                if x == -10 && (39..42).contains(&y)
                    || (-10..=-6).contains(&x) && (42..=64).contains(&y)
                {
                    return stone;
                }
                if x.abs() < 6 && y > 16 {
                    return void;
                }
                38
            }
        };
        if y <= road && (x * x + y * y) as f32 * CELL_SIZE * CELL_SIZE <= self.radius().powi(2) {
            rock
        } else {
            void
        }
    }
}
impl Landscape {
    pub const MOON: Self = Self::Demolition(Site::Moon(Arena::Crag));
    pub(crate) fn arena(self) -> Option<Arena> {
        if let Self::Demolition(Site::Moon(a)) = self {
            Some(a)
        } else {
            None
        }
    }
}
impl Duel {
    pub fn arena(&self) -> Option<Arena> {
        self.response.as_ref()?.scene.arena()
    }
    pub(crate) fn up(&self, position: Vec2) -> Vec2 {
        if self.arena().is_some() {
            position.normalized()
        } else {
            Vec2::Y
        }
    }
    pub(crate) fn direction(&self, position: Vec2, seat: usize) -> Vec2 {
        let t = self.tanks[seat];
        cannon::direction(t.elevation, t.facing, self.up(position))
    }
    pub(in crate::response) fn reference(&self) -> beam::Reference {
        if let Some(a) = self.arena() {
            beam::Reference::Planet {
                center: Vec2::ZERO,
                spin: a.spin(),
                drift: Vec2::ZERO,
                radius: a.radius(),
            }
        } else {
            beam::Reference::Level
        }
    }
    pub(crate) fn orbit_step(&self, world: &mut PhysicsWorld) {
        let Some(site) = self.arena() else { return };
        let ground = self.terrain[0].assembly.body();
        world.set_next_kinematic_pose(
            ground,
            Vec2::ZERO,
            site.spin() * ((self.tick + 1) as f32 * DT),
        );
        world.clear_forces();
        for body in world.body_ids().collect::<Vec<_>>() {
            if body != ground {
                let at = world.center_of_mass(body).unwrap();
                world.apply_acceleration(body, site.gravity(at), true);
            }
        }
    }
}

impl Arena {
    pub(crate) fn gravity(self, at: Vec2) -> Vec2 {
        gravity_at(Vec2::ZERO, at, self.radius())
    }
}

/// Chassis expressed in the original quarry coordinates, even after a turn.
#[derive(Clone, Copy, Debug)]
pub struct MoonTank {
    pub position: Vec2,
    pub angle: f32,
    pub facing: f32,
    pub integrity: f32,
}

impl ScorchedState {
    pub(in crate::response) fn start_moon(&mut self, site: Arena) {
        let ground = self.terrain[0].assembly.body();
        let trial = self.duel.response.as_mut().unwrap();
        trial.dust = dust::Dust::on_planet(ground);
        trial.dust.rotation = engine_rapier::terrain::GrainRotation::Wide;
        for laser in trial.lasers.as_mut().unwrap() {
            laser.enabled = site == Arena::Ledge;
        }
        for body in self.physics.body_ids().collect::<Vec<_>>() {
            if body != ground {
                let v = self.physics.center_of_mass(body).unwrap();
                self.physics.set_velocity(
                    body,
                    Vec2::new(-v.y, v.x) * site.spin(),
                    site.spin(),
                    true,
                );
            }
        }
        self.tanks[0].speed = match site {
            Arena::Crag => 18.,
            Arena::Ledge | Arena::Bridge => 20.,
            Arena::Crossing | Arena::Spire => 12.,
        };
    }
    pub fn moon_angle(&self) -> f32 {
        self.physics
            .motion(self.terrain[0].assembly.body())
            .unwrap()
            .angle
    }
    pub fn moon_tank(&self, seat: usize) -> MoonTank {
        let t = self.tanks[seat];
        let m = self.physics.motion(t.body).unwrap();
        let v = m.position.rotate_radians(-self.moon_angle());
        let delta = m.angle - self.moon_angle();
        MoonTank {
            position: v,
            angle: libm::atan2f(libm::sinf(delta), libm::cosf(delta)),
            facing: t.facing,
            integrity: t.frame.integrity(),
        }
    }
}
