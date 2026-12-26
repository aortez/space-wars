//! Fit real timber where the pilot has brought it to rest. The host
//! chooses the job, its duration and the identities of the connections.
use super::{
    SpacelingAssembly,
    grip::{HAND_OFFSET, REACH},
    right,
};
use crate::{
    tree::LooseWood,
    world::{
        AnchorSpec, BodyId, ColliderId, ColliderRole, ConnectionSpec, JointId, PhysicsWorld,
        SurfaceContact,
    },
};
use engine_core::Vec2;
use engine_material::{Beam, Connection, WOOD};

mod freight;
mod fuel;
pub mod heavy_launch;
mod launch;
mod sled;
mod splice;
mod stack;
mod stand;
pub use freight::{PLANK_THICKNESS, PlankCut};
pub use fuel::{FEED_RANGE, FuelPress};
pub use heavy_launch::{CrawlerSled, CrewedFlight, HeavyLaunchPad, PayloadStage};
pub(in crate::spaceling) use launch::ground_root;
pub use launch::{LaunchCradle, VerticalFlight};
pub use sled::{RUNOUT, SledRun};
pub use splice::{TimberBeam, TimberEnd};
pub(super) use stack::BraceHole;
pub use stack::{TimberPeg, TimberStack};
pub use stand::TestStand;

/// Allow for solver contact slop, never pull the pieces into position.
pub(super) const GAP: f32 = 0.01;
/// Maximum rotation of the timber relative to its bearing, in radians per second.
pub(super) const MAX_BEARING_SPIN: f32 = 0.25;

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
    // A loaded face can compress past the solver's allowed penetration
    // before correction catches up. Bound that allowance to a second
    // contact gap. It never increases the open gap or the permitted tilt.
    fn max_sink(world: &PhysicsWorld) -> f32 {
        let slop = world.raw.integration_parameters.allowed_linear_error();
        (2. * slop).clamp(GAP, 2. * GAP)
    }

    fn tolerance(world: &PhysicsWorld, inside: bool) -> f32 {
        if inside { Self::max_sink(world) } else { GAP }
    }

    fn resting(
        world: &PhysicsWorld,
        piece: LooseWood,
        support: ColliderId,
        up: Vec2,
    ) -> Option<Self> {
        Self::bearing(world, piece, support, up, GAP)
    }

    fn contact(
        world: &PhysicsWorld,
        piece: LooseWood,
        support: ColliderId,
        up: Vec2,
        sink: f32,
    ) -> Option<SurfaceContact> {
        world
            .surface_contacts(solid(piece))
            .find(|c| c.collider == support && Self::bears(c, up, sink))
    }

    fn bears(c: &SurfaceContact, up: Vec2, sink: f32) -> bool {
        c.impulses_enabled && c.normal.dot(up) > 0.99 && (-sink..=GAP).contains(&c.separation)
    }

    fn bearing(
        world: &PhysicsWorld,
        piece: LooseWood,
        support: ColliderId,
        up: Vec2,
        sink: f32,
    ) -> Option<Self> {
        let contact = Self::contact(world, piece, support, up, sink)?;
        Self::steady(world, piece, contact)?;
        Self::level(world, piece, up)
    }

    fn steady(world: &PhysicsWorld, piece: LooseWood, contact: SurfaceContact) -> Option<()> {
        let pose = world.motion(piece.body)?;
        let speed = world.velocity_at_point(piece.body, contact.position)? - contact.velocity;
        (speed.length() <= 0.12
            && (pose.angular_velocity - contact.angular_velocity).abs() <= MAX_BEARING_SPIN)
            .then_some(())
    }

    // The saw can trim either local axis. The depth of the original
    // stock survives both cuts.
    fn depth(&self, world: &PhysicsWorld, piece: LooseWood) -> Option<f32> {
        let area = 4. * self.half_width * self.half_height;
        Some(world.body_mass(piece.body)? / (WOOD.density * area))
    }

    fn level(world: &PhysicsWorld, piece: LooseWood, up: Vec2) -> Option<Self> {
        // Reject a corner resting on the support if the opposite end
        // is more than a contact gap higher.
        let (board, normal) = Self::face(world, piece, up)?;
        let tilt = right(normal).dot(up).abs();
        (2. * board.half_width * tilt <= GAP).then_some(board)
    }

    fn face(world: &PhysicsWorld, piece: LooseWood, up: Vec2) -> Option<(Self, Vec2)> {
        let half = world.centered_box(piece.body)?;
        if piece.rounded || piece.half != half {
            return None;
        }
        let pose = world.motion(piece.body)?;
        // Either wide face may be down.
        let along = Vec2::from_radians(pose.angle);
        let across = Vec2::Y.rotate_radians(pose.angle);
        let (width, height, normal) = if along.dot(up).abs() < 0.5 {
            (half.x, half.y, across)
        } else {
            (half.y, half.x, along)
        };
        Some((
            Self {
                center: pose.position,
                half_width: width,
                half_height: height,
            },
            normal * normal.dot(up).signum(),
        ))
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

    /// Where to stand on the loose block for one brief pull on the step.
    /// The offset follows the block's center in the local gravity frame.
    /// Both boards must still be flat, with room to plant the boots.
    /// The caller has to walk there, take a real grip and check the fit
    /// after letting go. This survey neither moves nor joins the boards.
    pub fn pull_offset(self, world: &PhysicsWorld, up: Vec2) -> Option<Vec2> {
        let up = up.normalized();
        if world.joints_on(self.step.body).next().is_some()
            || world.joints_on(self.block.body).next().is_some()
        {
            return None;
        }
        let block = Board::resting(world, self.block, self.support, up)?;
        let step = Board::resting(world, self.step, self.support, up)?;
        if block.half_width < block.half_height || step.half_width < step.half_height {
            return None;
        }
        let across = (block.center - step.center).dot(right(up));
        let gap = across.abs() - block.half_width - step.half_width;
        if gap <= GAP || gap > 0.10 {
            return None;
        }
        // Leave 5 cm underfoot at the far edge. Extending the hand
        // 7 cm past rest draws the step inward as the grip takes up.
        let offset = (HAND_OFFSET + 0.07 - block.half_width - gap).min(block.half_width - 0.05);
        (offset > 0.).then_some(right(up) * (across.signum() * offset))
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

    /// Can the pilot board the block to open just this seam? A surviving
    /// peg or an upper tread must come off first.
    pub fn free_pair(world: &PhysicsWorld, block: BodyId, step: BodyId, seam: JointId) -> bool {
        world.connection(seam).is_some_and(|joint| {
            joint.failure.is_none() && joint.root_body == block && joint.body == step
        }) && world.joints_on(block).eq([seam])
            && world.joints_on(step).eq([seam])
    }

    /// Work from the block as for fitting. Recheck the pair on arrival.
    pub fn dismantling_point(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
        seam: JointId,
    ) -> Option<Vec2> {
        if !Self::free_pair(world, self.block.body, self.step.body, seam) {
            return None;
        }
        let fit = self.fit(pilot, world, facing)?;
        let (at, angle) = world.connection_pose(seam)?;
        (at.distance_to(fit.seam.root) <= GAP
            && Vec2::from_radians(angle).dot(fit.seam.axis) > 0.99
            && world.motion(pilot.body())?.position.distance_to(at) <= REACH)
            .then_some(fit.hand)
    }

    /// Recheck the hand at the live seam. Both boards keep their
    /// identities, poses and velocities when the joint comes out.
    pub fn dismantle(
        self,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        facing: f32,
        seam: JointId,
    ) -> bool {
        self.dismantling_point(pilot, world, facing, seam).is_some()
            && world.remove_connection(seam)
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
