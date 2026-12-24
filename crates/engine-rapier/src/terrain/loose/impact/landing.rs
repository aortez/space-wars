//! Work available at a moving fragment's contact with prescribed ground.
use super::*;

#[derive(Clone, Copy, Debug)]
pub struct Landing {
    pub body: BodyId,
    /// On the falling block, paired with the same impulse as the ground face.
    pub rock: ContactPoint,
    pub revision: u64,
    pub ground: ContactPoint,
    pub mass: f32,
    pub approach: f32,
    pub rebound: f32,
    pub impulse: f32,
    /// Conservative estimate in kJ, before sharing between the two sides.
    pub loss: f32,
}

impl Incoming {
    pub(super) fn solved(world: &PhysicsWorld, id: BodyId) -> Option<Self> {
        Some(Self {
            motion: world.motion(id)?,
            center: world.center_of_mass(id)?,
        })
    }

    fn energy(self, base: Self, mass: f32, inertia: f32) -> f32 {
        let offset = self.center - base.center;
        let relative = self.motion.linear_velocity
            - base.motion.linear_velocity
            - Vec2::new(-offset.y, offset.x) * base.motion.angular_velocity;
        let spin = self.motion.angular_velocity - base.motion.angular_velocity;
        0.5 * (mass * relative.dot(relative) + inertia * spin * spin)
    }
}

impl LooseTerrain {
    /// Inspect the captured motions just before sample_impact_contacts
    /// consumes them. Select one actual contact, without combining a peak
    /// speed from one convex pair with impulses from any others.
    pub fn strongest_landing(
        &self,
        world: &PhysicsWorld,
        ground: BodyId,
        min_speed: f32,
    ) -> Option<Landing> {
        self.strongest_landing_with_rotation(world, ground, min_speed, GrainRotation::Standard)
    }

    /// Match the release projection when computing the two point velocities.
    /// A last-bit difference in a rotated lever arm can change rebound work.
    pub fn strongest_landing_with_rotation(
        &self,
        world: &PhysicsWorld,
        ground: BodyId,
        min_speed: f32,
        rotation: GrainRotation,
    ) -> Option<Landing> {
        let state = &self.impact;
        let config = self.config.impact_fracture?;
        let base = *state.incoming.get(&ground)?;
        if world.body_kind(ground)? == BodyKind::Dynamic {
            return None;
        }
        let solved = Incoming::solved(world, ground)?;
        world
            .contact_events()
            .iter()
            .take(config.max_contacts)
            .filter_map(|e| {
                let a = world.collider_body(e.collider_a)?;
                let b = world.collider_body(e.collider_b)?;
                let (body, on_body, on_ground, n) = if b == ground {
                    (a, e.local_contact_a?, e.local_contact_b?, e.normal)
                } else if a == ground {
                    (b, e.local_contact_b?, e.local_contact_a?, -e.normal)
                } else {
                    return None;
                };
                let &(revision, mass) = state.sources.get(&body)?;
                let before = *state.incoming.get(&body)?;
                let normal_speed = |rock: Incoming, floor: Incoming| {
                    (rock.velocity_at(on_body.position, rotation)
                        - floor.velocity_at(on_ground.position, rotation))
                    .dot(n)
                };
                let approach = normal_speed(before, base);
                let impulse = e.impulse.dot(e.normal);
                if approach <= min_speed || impulse <= 0. {
                    return None;
                }
                let after = Incoming::solved(world, body)?;
                let inertia = world.dynamic_body_inertia(body)?;
                let rebound = (-normal_speed(after, solved)).max(0.);
                // Normal impulse times the mean closing speed across the
                // collision. Ignore residual approach and never spend more
                // than the fragment actually lost in the ground frame.
                let work = 0.5 * impulse * (approach - rebound);
                let spent =
                    before.energy(base, mass, inertia) - after.energy(solved, mass, inertia);
                let loss = work.min(spent);
                (loss.is_finite() && loss > 0.).then_some(Landing {
                    body,
                    rock: on_body,
                    revision,
                    ground: on_ground,
                    mass,
                    approach,
                    rebound,
                    impulse,
                    loss,
                })
            })
            .max_by(|a, b| a.loss.total_cmp(&b.loss))
    }
}
