//! A single impulse can send a pulse into both pieces of moving terrain.
//! Use one convex pair throughout, including the two local contact points.
use super::*;

#[derive(Clone, Copy, Debug)]
pub struct RockFace {
    pub body: BodyId,
    pub revision: u64,
    pub mass: f32,
    pub local: ContactPoint,
}

#[derive(Clone, Copy, Debug)]
pub struct RockCollision {
    pub faces: [RockFace; 2],
    pub approach: f32,
    pub rebound: f32,
    pub impulse: f32,
    /// Loss of relative translation and spin over this solve, in kJ.
    pub lost: f32,
    /// The part available for both waves together, in kJ.
    pub work: f32,
}

impl LooseTerrain {
    /// Alternative to sample_impact_contacts. Reserve the strongest
    /// eligible pair for waves and keep ordinary chipping on other bodies.
    /// Exclude the source of any ground pulse already taken from this step.
    pub fn sample_rock_collision(
        &mut self,
        world: &PhysicsWorld,
        excluded: Option<BodyId>,
        min_speed: f32,
    ) -> Option<RockCollision> {
        let hit = self.strongest_collision(world, excluded, min_speed);
        self.sample_impact_contacts(world);
        if let Some(pair) = hit {
            for face in pair.faces {
                self.impact.pending.remove(&face.body);
            }
        }
        hit
    }

    fn strongest_collision(
        &self,
        world: &PhysicsWorld,
        excluded: Option<BodyId>,
        min_speed: f32,
    ) -> Option<RockCollision> {
        let state = &self.impact;
        let config = self.config.impact_fracture?;
        if state.sources.len() < 2 || !min_speed.is_finite() || min_speed < 0. {
            return None;
        }
        let face = |id, local| {
            let body = world.collider_body(id)?;
            if Some(body) == excluded {
                return None;
            }
            let &(revision, mass) = state.sources.get(&body)?;
            Some(RockFace {
                body,
                revision,
                mass,
                local,
            })
        };
        world
            .contact_events()
            .iter()
            .take(config.max_contacts)
            .filter_map(|e| {
                let a = face(e.collider_a, e.local_contact_a?)?;
                let b = face(e.collider_b, e.local_contact_b?)?;
                if a.body == b.body {
                    return None;
                }
                let before = [*state.incoming.get(&a.body)?, *state.incoming.get(&b.body)?];
                let closing = |[p, q]: [Incoming; 2]| {
                    (p.velocity(a.local.position) - q.velocity(b.local.position)).dot(e.normal)
                };
                let approach = closing(before);
                let impulse = e.impulse.dot(e.normal);
                if approach <= min_speed || impulse <= 0. {
                    return None;
                }
                let after = [
                    Incoming::solved(world, a.body)?,
                    Incoming::solved(world, b.body)?,
                ];
                let rebound = (-closing(after)).max(0.);
                let normal_work = 0.5 * impulse * (approach - rebound);
                // Common motion in orbit cannot break a bond. Only the
                // translation relative to the pair's centre of mass and
                // the two bodies' spins can pay for this contact.
                let reduced = a.mass * b.mass / (a.mass + b.mass);
                let ia = world.dynamic_body_inertia(a.body)?;
                let ib = world.dynamic_body_inertia(b.body)?;
                let energy = |[p, q]: [Incoming; 2]| {
                    let v = p.motion.linear_velocity - q.motion.linear_velocity;
                    0.5 * (reduced * v.dot(v)
                        + ia * p.motion.angular_velocity.powi(2)
                        + ib * q.motion.angular_velocity.powi(2))
                };
                let lost = energy(before) - energy(after);
                let work = normal_work.min(lost);
                (lost.is_finite() && normal_work.is_finite() && work > 0.).then_some(
                    RockCollision {
                        faces: [a, b],
                        approach,
                        rebound,
                        impulse,
                        lost,
                        work,
                    },
                )
            })
            .max_by(|a, b| a.work.total_cmp(&b.work))
    }
}
