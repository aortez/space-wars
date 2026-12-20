use super::*;
use crate::terrain::{GrainRotation, TerrainFragment};

/// An opt-in longer solve for a layered field. The weak layer has the
/// same mass and stiffness as the rock, but opens more readily in tension.
#[derive(Clone, Debug)]
pub struct Wave {
    pub(super) bed: MaterialId,
    pub interval_ms: f32,
    pub entry: CellCoord,
    pub frames: Vec<Vec<Sample>>,
    pub failures: Vec<CellCoord>,
}

#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub cell: CellCoord,
    /// Largest local spring energy proxy in the interval, positive
    /// for opening and negative for compression. Never add these up.
    pub signed_work: f32,
    pub(super) velocity: Vec2,
}

impl Wave {
    pub fn new(bed: MaterialId) -> Self {
        Self {
            bed,
            interval_ms: 0.,
            entry: CellCoord::new(0, 0),
            frames: vec![],
            failures: vec![],
        }
    }

    pub fn solve(
        &mut self,
        field: &Terrain,
        entry: CellCoord,
        normal: Vec2,
        work: f32,
        fine_room: Option<usize>,
        lifts: &mut [dust::Lift],
    ) -> Response {
        self.frames.clear();
        self.failures.clear();
        self.entry = entry;
        self.interval_ms = 1000. * field.cell_size() * (INTERVAL as f32 * COURANT)
            / (ROCK.stiffness / ROCK.density).sqrt();
        run::<LONG_SIDE>(
            field,
            entry,
            normal,
            work,
            fine_room,
            lifts,
            |_, _| {},
            Some(self),
        )
    }

    /// Project simultaneous cell velocities onto the translation and
    /// spin of each newly free island. Keep the strongest coherent sample
    /// per island. Scale the set together, since those times can differ.
    pub fn carry<'a>(
        &self,
        world: &mut PhysicsWorld,
        pose: BodyMotion,
        field: &Terrain,
        pieces: impl Iterator<Item = &'a TerrainFragment>,
        remaining: f32,
    ) -> f32 {
        let rotation = GrainRotation::Wide;
        let cell_mass = field.cell_size().powi(2);
        let mut total = 0.;
        let mut changes = vec![];
        for f in pieces {
            let body = f.assembly.body();
            let mass = world.body_mass(body).unwrap();
            let inertia = world.dynamic_body_inertia(body).unwrap();
            if mass <= 0. || inertia <= 0. {
                continue;
            }
            let motion = world.motion(body).unwrap();
            let local = |p: Vec2| rotation.rotate(p - pose.position, -pose.angle);
            let origin = local(motion.position);
            let center = local(world.center_of_mass(body).unwrap());
            let mut best = (0., Vec2::ZERO, 0.);
            for frame in &self.frames {
                let mut momentum = Vec2::ZERO;
                let mut angular = 0.;
                for s in frame {
                    let pos = field.cell_center(s.cell);
                    if let Some(at) = f.terrain.local_to_cell(pos - origin)
                        && f.terrain
                            .cell(at)
                            .is_some_and(|c| c.material != MaterialId::VOID)
                    {
                        let impulse = s.velocity * cell_mass;
                        let arm = pos - center;
                        momentum += impulse;
                        angular += arm.x * impulse.y - arm.y * impulse.x;
                    }
                }
                let v = momentum / mass;
                let spin = angular / inertia;
                let energy = 0.5 * (v.dot(momentum) + spin * angular);
                if energy > best.0 {
                    best = (energy, v, spin);
                }
            }
            total += best.0;
            changes.push((body, motion, rotation.rotate(best.1, pose.angle), best.2));
        }
        if total <= 0. {
            return 0.;
        }
        // Only the energy left after a reference cycle can go into bulk motion.
        let scale = (remaining.max(0.) * (1. - ROCK.damping) / total)
            .min(1.)
            .sqrt();
        for (body, motion, v, spin) in changes {
            assert!(world.set_velocity(
                body,
                motion.linear_velocity + v * scale,
                motion.angular_velocity + spin * scale,
                true
            ));
        }
        total * scale * scale
    }
}
