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

/// A second blow on the opposite side of one selected block. Face zero
/// of both contacts belongs to that block. Work is already capped against
/// the three-body loss, including the common block's spin only once.
#[derive(Clone, Copy, Debug)]
pub struct RockPinch {
    pub index: usize,
    pub other: RockCollision,
    pub lost: f32,
}

/// Independent pairs, with at most one additional opposing blow.
#[derive(Clone, Debug, Default)]
pub struct RockBatch {
    pub pairs: Vec<RockCollision>,
    pub pinch: Option<RockPinch>,
    /// At least one independent contact remained after filling the budget.
    pub limited: bool,
}

impl RockBatch {
    fn select(candidates: &mut [RockCollision], limit: usize) -> Self {
        // Strongest first. Keep the old max_by tie break (last event wins).
        candidates.reverse();
        candidates.sort_by(|a, b| b.work.total_cmp(&a.work));
        let mut batch = Self::default();
        for &hit in candidates.iter() {
            let overlaps = batch.pairs.iter().any(|other| {
                hit.faces
                    .iter()
                    .any(|f| other.faces.iter().any(|g| f.body == g.body))
            });
            if overlaps {
                continue;
            }
            if batch.pairs.len() == limit {
                batch.limited = true;
                break;
            }
            batch.pairs.push(hit);
        }
        batch
    }
}

impl LooseTerrain {
    pub fn sample_rock_collision(
        &mut self,
        world: &PhysicsWorld,
        excluded: Option<BodyId>,
        min_speed: f32,
    ) -> Option<RockCollision> {
        self.sample_rock_collisions(world, excluded, min_speed, 1)
            .pairs
            .pop()
    }

    /// Alternative to sample_impact_contacts. Reserve up to `limit` disjoint
    /// pairs for waves, excluding the source of any ground pulse. Unselected
    /// bodies retain their ordinary chip requests. No contact carries over.
    pub fn sample_rock_collisions(
        &mut self,
        world: &PhysicsWorld,
        excluded: Option<BodyId>,
        min_speed: f32,
        limit: usize,
    ) -> RockBatch {
        let batch = RockBatch::select(&mut self.candidates(world, excluded, min_speed), limit);
        self.reserve(world, batch)
    }

    /// Preserve the independent pairs first. Spend a spare pair of wave
    /// slots on the strongest eligible contact with a third, unused block.
    pub fn sample_rock_pinches(
        &mut self,
        world: &PhysicsWorld,
        excluded: Option<BodyId>,
        min_speed: f32,
        limit: usize,
    ) -> RockBatch {
        let mut candidates = self.candidates(world, excluded, min_speed);
        let mut batch = RockBatch::select(&mut candidates, limit);
        if !batch.pairs.is_empty() && batch.pairs.len() < limit {
            batch.pinch = candidates
                .into_iter()
                .find_map(|hit| self.impact.opposing(world, &mut batch.pairs, hit));
        }
        self.reserve(world, batch)
    }

    fn reserve(&mut self, world: &PhysicsWorld, batch: RockBatch) -> RockBatch {
        self.sample_impact_contacts(world);
        for pair in batch
            .pairs
            .iter()
            .chain(batch.pinch.iter().map(|p| &p.other))
        {
            for face in pair.faces {
                self.impact.pending.remove(&face.body);
            }
        }
        batch
    }

    fn candidates(
        &self,
        world: &PhysicsWorld,
        excluded: Option<BodyId>,
        min_speed: f32,
    ) -> Vec<RockCollision> {
        let state = &self.impact;
        let Some(config) = self.config.impact_fracture else {
            return vec![];
        };
        if state.sources.len() < 2 || !min_speed.is_finite() || min_speed < 0. {
            return vec![];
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
            .collect()
    }
}

impl ImpactState {
    fn opposing(
        &self,
        world: &PhysicsWorld,
        pairs: &mut [RockCollision],
        mut hit: RockCollision,
    ) -> Option<RockPinch> {
        let [a, b] = hit.faces.map(|f| {
            pairs.iter().enumerate().find_map(|(i, p)| {
                p.faces
                    .iter()
                    .position(|g| g.body == f.body)
                    .map(|side| (i, side))
            })
        });
        let (index, side) = match (a, b) {
            (Some(at), None) => at,
            (None, Some(at)) => {
                hit.faces.swap(0, 1);
                at
            }
            _ => return None, // duplicate manifold, bridge between pairs or unused pair
        };
        let primary = &mut pairs[index];
        let center = primary.faces[side];
        let p = center.local;
        let q = hit.faces[0].local;
        let gap = p.position - q.position;
        // Outward normals must differ by at least 120 degrees and straddle
        // the intervening rock. Reject two hits on the same side of a notch.
        if p.normal.dot(q.normal) > -0.5 || gap.dot(p.normal) <= 0. || gap.dot(q.normal) >= 0. {
            return None;
        }
        let lost = self.group_loss(world, [center, primary.faces[1 - side], hit.faces[1]])?;
        if !lost.is_finite() || lost <= 0. {
            return None;
        }
        let scale = (lost / (primary.work + hit.work)).min(1.);
        primary.faces.swap(0, side);
        primary.work *= scale;
        hit.work *= scale;
        Some(RockPinch {
            index,
            other: hit,
            lost,
        })
    }

    fn group_loss(&self, world: &PhysicsWorld, faces: [RockFace; 3]) -> Option<f32> {
        // Relative kinetic energy = sum(m_i m_j |v_i-v_j|²) / (2 M).
        // Common orbital velocity cancels before squaring.
        let total = faces.iter().map(|f| f.mass).sum::<f32>();
        let mut loss = 0.;
        for (i, f) in faces.iter().enumerate() {
            let before = self.incoming.get(&f.body)?.motion;
            let after = world.motion(f.body)?;
            let inertia = world.dynamic_body_inertia(f.body)?;
            loss += inertia * (before.angular_velocity.powi(2) - after.angular_velocity.powi(2));
            for g in &faces[..i] {
                let v = before.linear_velocity - self.incoming.get(&g.body)?.motion.linear_velocity;
                let w = after.linear_velocity - world.motion(g.body)?.linear_velocity;
                loss += (f.mass * g.mass / total) * (v.length_squared() - w.length_squared());
            }
        }
        Some(0.5 * loss)
    }
}
