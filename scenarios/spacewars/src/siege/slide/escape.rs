//! Shoot the central pillar, then try to outrun the overhang.
//! Departure is a motor input. The slab may hit, miss or pin a live tank.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Escape {
    HoldFire,
    Park,
    Drive(u64),
}

impl Escape {
    pub const TICKS: u64 = 600;
    pub const SHOT: u64 = 61;
    pub const DRIVE_TICKS: u64 = 255;
    pub const RUNS: [[Self; 3]; 3] = [
        [Self::HoldFire, Self::Park, Self::Drive(120)],
        [Self::Drive(168), Self::Drive(169), Self::Drive(186)],
        [Self::Drive(301), Self::Drive(302), Self::Drive(308)],
    ];

    // Half-metre cells. A two-metre pillar under a 25 m wide cap with
    // chamfered corners. Every connection is ordinary intact rock.
    pub(super) fn rock(x: i32, y: i32) -> bool {
        let edge = (2 * x + 1).abs() / 2;
        let rise = y - 80;
        if rise < 0 {
            return edge < 2;
        }
        rise < 39 && edge < 25 && edge - rise <= 20 && edge + rise <= 60
    }

    pub fn start(self, seed: u64) -> Siege {
        SlideTrial::Cannon(28).start(seed, Slope::Overhang)
    }

    pub fn driver(self, tick: u64) -> SurfaceTankAction {
        let mut input = SlideTrial::Cannon(28).driver(tick);
        input.fire = self != Self::HoldFire && tick == Self::SHOT;
        if let Self::Drive(start) = self
            && tick >= start
            && tick - start < Self::DRIVE_TICKS
        {
            input.brake = false;
            input.drive = 1.;
        }
        input
    }

    pub fn step(self, g: &mut Siege) {
        g.aim_tunnel(90, false);
        g.step(Default::default(), self.driver(g.tick() + 1));
    }
}

/// Extents along the rotating road in metres. A positive gap proves
/// separation. Horizontal overlap alone cannot establish contact.
#[derive(Clone, Copy, Debug)]
pub struct Clearance {
    pub tonnes: f32,
    pub edge: f32,
    pub rear: f32,
}

impl Clearance {
    pub fn gap(self) -> f32 {
        self.rear - self.edge
    }
}

// Rightmost point within the tank's height. A tilting slab can project
// well beyond the opening below it. Include intersections
// of edges with both limits, even if no vertex lies between them.
fn section(points: impl Iterator<Item = Vec2>, floor: f32, roof: f32) -> Option<f32> {
    let mut points = points;
    let first = points.next()?;
    let mut last = first;
    let mut right = f32::NEG_INFINITY;
    for p in points.chain(std::iter::once(first)) {
        if (floor..=roof).contains(&p.y) {
            right = right.max(p.x);
        }
        for height in [floor, roof] {
            if (last.y < height) != (p.y < height) {
                let t = (height - last.y) / (p.y - last.y);
                right = right.max(last.x + (p.x - last.x) * t);
            }
        }
        last = p;
    }
    right.is_finite().then_some(right)
}

impl Siege {
    /// Compare the largest detached block to the chassis and wheels.
    /// Return no reading until the slab reaches the tank's height.
    pub fn clearance(&self) -> Option<Clearance> {
        let tank = self.world.tank_snapshot(self.tank)?.assembly;
        let (block, tonnes) = self
            .world
            .terrain_fragments()
            .filter_map(|f| {
                let mass = self.world.physics.world.body_mass(f.assembly.body())?;
                Some((f, mass))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))?;
        let motion = self.world.terrain_fragment_motion(block.id)?;
        let planet = self.world.planets[0];
        let local = |p| GrainRotation::Wide.rotate(p - planet.position, -planet.wrapper_angle);
        let spec = physics::tank_spec();
        let center = local(tank.chassis.position);
        let axis = GrainRotation::Wide.rotate(Vec2::X, tank.chassis.angle - planet.wrapper_angle);
        let width =
            spec.chassis_half_width * axis.x.abs() + spec.chassis_half_height * axis.y.abs();
        let height =
            spec.chassis_half_height * axis.x.abs() + spec.chassis_half_width * axis.y.abs();
        let mut rear = center.x - width;
        let mut floor = center.y - height;
        let mut roof = center.y + height;
        for wheel in tank.wheels {
            let p = local(wheel.position);
            rear = rear.min(p.x - spec.wheel_radius);
            floor = floor.min(p.y - spec.wheel_radius);
            roof = roof.max(p.y + spec.wheel_radius);
        }

        let origin = local(motion.position);
        let axis = GrainRotation::Wide.rotate(Vec2::X, motion.angle - planet.wrapper_angle);
        let transform =
            |v: Vec2| origin + Vec2::new(v.x * axis.x - v.y * axis.y, v.x * axis.y + v.y * axis.x);
        let mut edge = f32::NEG_INFINITY;
        for chunk in block.geometry.chunks() {
            for rect in &chunk.rectangles {
                let c = rect.local_center(&block.terrain);
                let h = rect.half_extents(&block.terrain);
                let k = Vec2::new(h.x, -h.y);
                let corners = [c - h, c + k, c + h, c - k];
                if let Some(x) = section(corners.into_iter().map(transform), floor, roof) {
                    edge = edge.max(x);
                }
            }
            for polygon in &chunk.polygons {
                if let Some(x) =
                    section(polygon.vertices.iter().copied().map(transform), floor, roof)
                {
                    edge = edge.max(x);
                }
            }
        }
        edge.is_finite().then_some(Clearance { tonnes, edge, rear })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tilted_face_crosses_the_height_band_between_vertices() {
        let face = [
            Vec2::new(0., 0.),
            Vec2::new(2., 0.),
            Vec2::new(6., 4.),
            Vec2::new(4., 4.),
        ];
        assert_eq!(section(face.into_iter(), 1., 2.), Some(4.));
        assert_eq!(section(face.into_iter(), 5., 6.), None);
    }
}
