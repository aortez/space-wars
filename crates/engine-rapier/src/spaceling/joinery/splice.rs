//! Assemble one load out of three planks. Each end keeps its body,
//! contacts and mass. The two joints can fail independently.
use super::*;

#[derive(Clone, Copy, Debug)]
pub struct TimberEnd {
    pub plank: LooseWood,
    pub seam: JointId,
}

impl TimberEnd {
    fn joined(self, middle: LooseWood, world: &PhysicsWorld) -> bool {
        world.connection(self.seam).is_some_and(|c| {
            c.failure.is_none() && c.root_body == middle.body && c.body == self.plank.body
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TimberBeam {
    pub middle: LooseWood,
    /// Fit the far end first, then the end the pilot will pick up.
    pub ends: Option<[TimberEnd; 2]>,
}

impl From<LooseWood> for TimberBeam {
    fn from(middle: LooseWood) -> Self {
        Self { middle, ends: None }
    }
}

impl TimberBeam {
    /// A second reference to the same board or joint cannot supply
    /// the other half of a beam. Reject a recut piece as stale stock.
    fn present(self, world: &PhysicsWorld) -> bool {
        if let Some([a, b]) = self.ends
            && (a.seam == b.seam
                || a.plank.body == b.plank.body
                || a.plank.body == self.middle.body
                || b.plank.body == self.middle.body)
        {
            return false;
        }
        self.pieces()
            .all(|p| !p.rounded && world.centered_box(p.body) == Some(p.half))
    }

    pub fn handle(self) -> LooseWood {
        self.ends.map_or(self.middle, |[_, near]| near.plank)
    }

    pub fn pieces(self) -> impl Iterator<Item = LooseWood> {
        std::iter::once(self.middle).chain(self.ends.into_iter().flatten().map(|e| e.plank))
    }

    pub fn next_end(self, world: &PhysicsWorld) -> Option<TimberEnd> {
        self.ends?
            .into_iter()
            .find(|e| !e.joined(self.middle, world))
    }

    pub fn intact(self, world: &PhysicsWorld) -> bool {
        self.present(world) && self.next_end(world).is_none()
    }

    /// A complete beam may still be tied to a support or another load.
    /// Count only the intended, live seams when checking for a free handhold.
    fn independent(self, world: &PhysicsWorld) -> bool {
        let ends = || self.ends.into_iter().flatten();
        world
            .joints_on(self.middle.body)
            .all(|id| ends().any(|e| e.seam == id && e.joined(self.middle, world)))
            && ends().all(|e| {
                world
                    .joints_on(e.plank.body)
                    .all(|id| id == e.seam && e.joined(self.middle, world))
            })
    }

    pub(super) fn free(self, world: &PhysicsWorld) -> bool {
        self.intact(world) && self.independent(world)
    }

    pub(in crate::spaceling) fn lift_mass(self, world: &PhysicsWorld) -> Option<f32> {
        if !self.free(world) {
            return None;
        }
        self.pieces()
            .try_fold(0., |sum, wood| Some(sum + world.body_mass(wood.body)?))
    }

    fn fit(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        support: ColliderId,
        facing: f32,
    ) -> Option<(Vec2, JointId, ConnectionSpec)> {
        let end = self.next_end(world)?;
        let suit = pilot.snapshot(world)?;
        if !self.present(world)
            || suit.support?.collider != solid(self.middle)
            || suit.relative_speed.abs() > 0.12
            || world.connection(end.seam).is_some()
            || world.contains_joint(end.seam)
            || !self.independent(world)
        {
            return None;
        }
        let up = suit.up;
        let forward = right(up) * facing.signum();
        // A suit standing on an 11 kg board presses it into the ground
        // about 13 mm. Allow compression only under the boots. The gap at
        // either end still has to close, and only overlapping wood counts.
        let sink = (self.middle.half.x.min(self.middle.half.y) * 0.5).max(GAP);
        let middle = Board::bearing(world, self.middle, support, up, sink)?;
        let extension = Board::resting(world, end.plank, support, up)?;
        let edge = middle.center + forward * middle.half_width;
        let other = extension.center - forward * extension.half_width;
        let height = 2. * middle.half_height;
        let offset = (other - edge).dot(up);
        let top = middle.half_height.min(offset + extension.half_height);
        let bottom = (-middle.half_height).max(offset - extension.half_height);
        let overlap = top - bottom;
        if (other - edge).dot(forward).abs() > GAP
            || overlap < 0.75 * height.max(2. * extension.half_height)
            || middle.half_width < height
            || extension.half_width < height
        {
            return None;
        }
        let root =
            edge + forward * (0.5 * (other - edge).dot(forward)) + up * ((top + bottom) * 0.5);
        // Reach just past the shared corner so the other board cannot
        // hide the target when both surfaces meet at the same height.
        let target = other + forward * 0.025 + up * extension.half_height;
        let hand = pilot.reachable_surface(world, solid(end.plank), facing, Some(target))?;
        if suit.motion.position.distance_to(root) > REACH || hand.distance_to(target) > GAP {
            return None;
        }
        let depth = middle
            .depth(world, self.middle)?
            .min(extension.depth(world, end.plank)?);
        let section = Beam::new(depth * 0.5, overlap, 2. * height);
        Some((
            hand,
            end.seam,
            ConnectionSpec {
                root_body: self.middle.body,
                body: end.plank.body,
                root,
                axis: forward,
                connection: Connection::new(WOOD, section).ok()?,
                bends: false,
            },
        ))
    }

    pub fn splicing_point(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        support: ColliderId,
        facing: f32,
    ) -> Option<Vec2> {
        Some(self.fit(pilot, world, support, facing)?.0)
    }

    pub fn splice(
        self,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        support: ColliderId,
        facing: f32,
    ) -> bool {
        self.fit(pilot, world, support, facing)
            .is_some_and(|(_, id, spec)| world.insert_connection(id, spec).is_ok())
    }
}
