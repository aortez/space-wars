//! The original tissue and everything growing on it stay on the tip.
//! A bare piece belongs to the grove even after the visitor leaves.
use super::*;
use std::f32::consts::FRAC_PI_2;

impl Evergreen {
    pub(crate) fn offcuts(&self) -> &[LooseWood] {
        &self.offcuts
    }

    fn cut(
        &self,
        world: &PhysicsWorld,
        body: BodyId,
        cut: Crosscut,
    ) -> Option<(u64, WoodShape, WoodShape)> {
        if self.catches_snow || !self.loose_segments(world).any(|id| id == body) {
            return None;
        }
        let (&id, branch) = self.wood.iter().find(|(_, b)| b.body == body)?;
        // Only full segments. Both pieces must be shorter than a cell
        // so a free tip cannot be mistaken for fresh stock later.
        if branch.shape.length < 1. || branch.shape.length * (1. - cut.fraction()) >= 1. {
            return None;
        }
        let (base, tip) = branch.shape.crosscut(cut);
        Some((id, base, tip))
    }

    pub(crate) fn offcut(
        &self,
        world: &PhysicsWorld,
        body: BodyId,
        cut: Crosscut,
    ) -> Option<WoodShape> {
        self.cut(world, body, cut).map(|(_, base, _)| base)
    }

    pub(crate) fn split_log(
        &mut self,
        world: &mut PhysicsWorld,
        body: BodyId,
        cut: Crosscut,
    ) -> Option<LooseWood> {
        let (id, base, tip) = self.cut(world, body, cut)?;
        let index = body.entity.value() - root_body(self.slot) - 2;
        let start = EVERGREEN.start + (MAX_TREES * BODIES_PER_TREE + self.slot * MAX_WOOD) as u64;
        let piece = LooseWood {
            body: BodyId::new(PhysicsId::new(start + index), BodyRole::PRIMARY),
            half: Vec2::new(base.length, base.width) * 0.5,
            rounded: false,
        };
        if world.contains_entity(piece.body.entity) {
            return None;
        }
        let motion = world.motion(body)?;
        let axis = Vec2::Y.rotate_radians(motion.angle);
        let origin = motion.position + axis * (base.length * 0.5);
        // Sample both new centers of mass before editing either shape.
        // The tip can be quite lopsided with all its foliage attached.
        let velocity =
            world.velocity_at_point(body, origin + tip.mass.center.rotate_radians(motion.angle))?;
        let position = motion.position - axis * (tip.length * 0.5);
        let spec = BodySpec {
            angle: motion.angle + FRAC_PI_2,
            angular_velocity: motion.angular_velocity,
            linear_velocity: world.velocity_at_point(body, position)?,
            ccd_enabled: true,
            ..physics::dynamic(position)
        };
        if !piece.insert(world, spec) {
            return None;
        }
        let branch = self.wood.get_mut(&id).unwrap();
        branch.shape = tip;
        assert!(world.replace_colliders(body, ColliderRole::PRIMARY, &[branch.collider()]));
        assert!(world.refresh_mass_properties(body));
        assert!(world.set_pose(body, origin, motion.angle, true));
        assert!(world.set_velocity(body, velocity, motion.angular_velocity, true));
        self.offcuts.push(piece);
        Some(piece)
    }
}
