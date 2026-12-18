//! A short timber cleat can secure a step to a supporting surface.
//! The pilot works from the cleat with an empty hand. The host chooses
//! the job, its duration and the identities of the two connections.
use super::{SpacelingAssembly, grip::REACH};
use crate::{
    tree::LooseWood,
    world::{AnchorSpec, ColliderId, ColliderRole, ConnectionSpec, JointId, PhysicsWorld},
};
use engine_core::Vec2;
use engine_material::{Beam, Connection, WOOD};

/// Allow for solver contact slop, never pull the pieces into position.
const GAP: f32 = 0.01;

#[derive(Clone, Copy)]
pub struct Cleat {
    pub step: LooseWood,
    pub block: LooseWood,
    /// Both pieces must bear directly on this collider.
    pub support: ColliderId,
}

fn solid(wood: LooseWood) -> ColliderId {
    ColliderId::new(wood.body.entity, ColliderRole::PRIMARY, 0)
}

struct Board {
    center: Vec2,
    half_width: f32,
    half_height: f32,
}

impl Board {
    fn resting(
        world: &PhysicsWorld,
        piece: LooseWood,
        support: ColliderId,
        up: Vec2,
    ) -> Option<Self> {
        let half = world.centered_box(piece.body)?;
        if piece.rounded || piece.half != half {
            return None;
        }
        let pose = world.motion(piece.body)?;
        let contact = world.surface_contacts(solid(piece)).find(|c| {
            c.collider == support && c.normal.dot(up) > 0.99 && c.separation.abs() <= GAP
        })?;
        let speed = world.velocity_at_point(piece.body, contact.position)? - contact.velocity;
        if speed.length() > 0.12 || (pose.angular_velocity - contact.angular_velocity).abs() > 0.25
        {
            return None;
        }
        // Either wide face may be down. Reject a corner resting on the
        // ground if the opposite end is more than a contact gap higher.
        let along = Vec2::from_radians(pose.angle);
        let (width, height, tilt) = if along.dot(up).abs() < 0.5 {
            (half.x, half.y, along.dot(up))
        } else {
            (half.y, half.x, Vec2::Y.rotate_radians(pose.angle).dot(up))
        };
        (2. * width * tilt.abs() <= GAP).then_some(Self {
            center: pose.position,
            half_width: width,
            half_height: height,
        })
    }
}

struct Fit {
    hand: Vec2,
    anchor: AnchorSpec,
    seam: ConnectionSpec,
}

impl Cleat {
    fn fit(self, pilot: &SpacelingAssembly, world: &PhysicsWorld, facing: f32) -> Option<Fit> {
        let suit = pilot.snapshot(world)?;
        if suit.support?.collider != solid(self.block) || suit.relative_speed.abs() > 0.12 {
            return None;
        }
        let hand = pilot.grip_point(world, solid(self.step), facing)?;
        let up = suit.up;
        let toward = Vec2::new(up.y, -up.x) * facing.signum();
        let block = Board::resting(world, self.block, self.support, up)?;
        let step = Board::resting(world, self.step, self.support, up)?;
        let base = block.center - up * block.half_height;
        let edge = base + toward * block.half_width;
        let adjacent = step.center - toward * step.half_width - up * step.half_height;
        let (foot, _) = world.nearest_boundary_point(self.support, base)?;
        let height = 2. * block.half_height.min(step.half_height);
        let root = edge + up * (height * 0.5);
        if edge.distance_to(adjacent) > GAP
            || base.distance_to(foot) > GAP
            || (hand - edge).dot(toward).abs() > GAP
            || suit.motion.position.distance_to(root) > REACH
            || suit.motion.position.distance_to(foot) > REACH
        {
            return None;
        }
        // Cut both joints from the stock. Use half the common depth
        // into the screen and half the height of the shorter face.
        let depth = self.block.half.y.min(self.step.half.y);
        let connection = Connection::new(WOOD, Beam::new(depth, height * 0.5, height)).ok()?;
        Some(Fit {
            hand,
            anchor: AnchorSpec {
                support: world.collider_body(self.support)?,
                body: self.block.body,
                at: foot,
                axis: up,
                connection,
            },
            seam: ConnectionSpec {
                root_body: self.block.body,
                body: self.step.body,
                root,
                axis: toward,
                connection,
                bends: false,
            },
        })
    }

    /// A reachable edge, only while the work still fits.
    pub fn fitting_point(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
    ) -> Option<Vec2> {
        Some(self.fit(pilot, world, facing)?.hand)
    }

    /// Recheck the live contacts and hand. Install both load-bearing
    /// joints at the current poses, or leave both pieces alone.
    pub fn fasten(
        self,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        facing: f32,
        foot: JointId,
        seam: JointId,
    ) -> bool {
        let Some(fit) = self.fit(pilot, world, facing) else {
            return false;
        };
        if world.insert_anchor(foot, fit.anchor).is_err() {
            return false;
        }
        if world.insert_connection(seam, fit.seam).is_err() {
            world.remove_connection(foot);
            return false;
        }
        true
    }
}
