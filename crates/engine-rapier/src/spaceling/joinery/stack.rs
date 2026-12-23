//! Peg the first block down, then fasten another timber across it.
//! Connections take the load at the poses achieved by the pilot.
use super::{Board, GAP, REACH, SpacelingAssembly, right, solid};
use crate::{
    tree::LooseWood,
    world::{AnchorSpec, ColliderId, ConnectionSpec, JointId, PhysicsWorld},
};
use engine_core::Vec2;
use engine_material::{Beam, Connection, WOOD};

const PIN_WIDTH: f32 = 0.125;

#[derive(Debug, Clone, Copy)]
pub struct TimberPeg {
    pub timber: LooseWood,
    pub support: ColliderId,
    pub foot: JointId,
}

impl TimberPeg {
    /// The standing dimensions after the timber has been turned on site.
    pub(in crate::spaceling) fn size(self, world: &PhysicsWorld, up: Vec2) -> Option<Vec2> {
        let (board, _) = Board::face(world, self.timber, up)?;
        Some(Vec2::new(board.half_width, board.half_height) * 2.)
    }

    pub(super) fn fit(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
        min_height: f32,
    ) -> Option<(Vec2, AnchorSpec)> {
        let suit = pilot.snapshot(world)?;
        if suit.support?.collider != self.support
            || suit.relative_speed.abs() > 0.12
            || world.joints_on(self.timber.body).next().is_some()
        {
            return None;
        }
        let hand = pilot.grip_point(world, solid(self.timber), facing)?;
        let up = suit.up;
        let board = Board::resting(world, self.timber, self.support, up)?;
        // A hand-width of stock around the pin, with the near end in reach.
        let radius = 0.075;
        if board.half_width < 2. * radius || board.half_height * 2. < min_height.max(2. * radius) {
            return None;
        }
        let bottom = board.center - up * board.half_height;
        let at = bottom - right(up) * (facing.signum() * (board.half_width - radius));
        let (foot, _) = world.nearest_boundary_point(self.support, at)?;
        if foot.distance_to(at) > GAP || suit.motion.position.distance_to(foot) > REACH {
            return None;
        }
        let pin = Beam::new(radius * 2., radius * 2., board.half_height * 2.);
        Some((
            hand,
            AnchorSpec {
                support: world.collider_body(self.support)?,
                body: self.timber.body,
                at: foot,
                axis: up,
                connection: Connection::new(WOOD, pin).ok()?,
            },
        ))
    }

    pub fn fastening_point(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
    ) -> Option<Vec2> {
        Some(self.fit(pilot, world, facing, 0.)?.0)
    }

    pub fn fasten(self, pilot: &SpacelingAssembly, world: &mut PhysicsWorld, facing: f32) -> bool {
        self.fit(pilot, world, facing, 0.)
            .is_some_and(|(_, spec)| world.insert_anchor(self.foot, spec).is_ok())
    }

    pub fn anchored(self, world: &PhysicsWorld) -> bool {
        world.connection(self.foot).is_some_and(|joint| {
            joint.failure.is_none()
                && world.collider_body(self.support) == Some(joint.root_body)
                && joint.body == self.timber.body
        })
    }

    /// Join a floorboard through its broad face. The whole face bears
    /// on the support, as in a timber stack. A block standing on end
    /// still needs the deep peg at its foot.
    fn floor_fit(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
    ) -> Option<(Vec2, ConnectionSpec)> {
        let suit = pilot.snapshot(world)?;
        if suit.support?.collider != self.support
            || suit.relative_speed.abs() > 0.12
            || world.joints_on(self.timber.body).next().is_some()
        {
            return None;
        }
        let up = suit.up;
        let board = Board::resting(world, self.timber, self.support, up)?;
        if board.half_width < PIN_WIDTH || board.half_height * 2. > PIN_WIDTH {
            return None;
        }
        let top = board.center + up * board.half_height;
        let bottom = board.center - up * board.half_height;
        let hand = pilot.reachable_surface(world, solid(self.timber), facing, Some(top))?;
        // Test both ends. A board balanced over an edge can have
        // a resting contact and still lack a bearing face.
        for sign in [-1., 1.] {
            let end = bottom + right(up) * (sign * board.half_width);
            let (foot, _) = world.nearest_boundary_point(self.support, end)?;
            if foot.distance_to(end) > GAP {
                return None;
            }
        }
        let (root, _) = world.nearest_boundary_point(self.support, bottom)?;
        if hand.distance_to(top) > GAP
            || root.distance_to(bottom) > GAP
            || suit.motion.position.distance_to(root) > REACH
        {
            return None;
        }
        let pin = Beam::new(self.timber.half.y, PIN_WIDTH, board.half_height * 2.);
        Some((
            hand,
            ConnectionSpec {
                root_body: world.collider_body(self.support)?,
                body: self.timber.body,
                root,
                axis: up,
                connection: Connection::new(WOOD, pin).ok()?,
                bends: false,
            },
        ))
    }

    pub fn floor_point(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
    ) -> Option<Vec2> {
        Some(self.floor_fit(pilot, world, facing)?.0)
    }

    pub fn fasten_floor(
        self,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        facing: f32,
    ) -> bool {
        self.floor_fit(pilot, world, facing)
            .is_some_and(|(_, spec)| world.insert_connection(self.foot, spec).is_ok())
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TimberStack {
    pub lower: LooseWood,
    pub upper: LooseWood,
    /// The peg or seam holding the lower timber.
    pub support: JointId,
}

impl TimberStack {
    fn supported(self, world: &PhysicsWorld) -> bool {
        world
            .connection(self.support)
            .is_some_and(|joint| joint.failure.is_none() && joint.body == self.lower.body)
    }

    fn fit(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
    ) -> Option<(Vec2, ConnectionSpec)> {
        let suit = pilot.snapshot(world)?;
        let boots = suit.support?;
        if suit.relative_speed.abs() > 0.12
            || !self.supported(world)
            || world.joints_on(self.upper.body).next().is_some()
        {
            return None;
        }

        let hand = pilot.grip_point(world, solid(self.upper), facing)?;
        // A pegged wall can lean slightly under load. Check the actual
        // mating faces against each other in that frame.
        let (lower, up) = Board::face(world, self.lower, suit.up)?;
        if up.dot(suit.up) <= 0.99 {
            return None;
        }
        let upper = Board::resting(world, self.upper, solid(self.lower), up)?;
        let tangent = right(up);
        let center = lower.center + up * lower.half_height;
        let dx = (upper.center - center).dot(tangent);
        // The center of the upper piece must bear on the lower one.
        // Keep a full pin of material around it even on an overhang.
        let left = (-lower.half_width).max(dx - upper.half_width);
        let right = lower.half_width.min(dx + upper.half_width);
        let width = PIN_WIDTH;
        if dx - left < width || right - dx < width {
            return None;
        }
        let x = (hand - center)
            .dot(tangent)
            .clamp(left + width, right - width);
        let root = center + tangent * x;
        let (face, inside) = world.nearest_boundary_point(solid(self.upper), root)?;
        if !inside && face.distance_to(root) > GAP {
            return None;
        }
        let footing = world.collider_body(boots.collider)?;
        let drift = world.velocity_at_point(self.lower.body, root)?
            - world.velocity_at_point(footing, root)?;
        if suit.motion.position.distance_to(root) > REACH
            || (root - suit.motion.position).dot(tangent) * facing.signum() < 0.
            || drift.length() > 0.12
        {
            return None;
        }

        let depth = self.lower.half.y.min(self.upper.half.y);
        let length = lower.half_height.min(upper.half_height) * 2.;
        let pin = Beam::new(depth, width, length);
        Some((
            hand,
            ConnectionSpec {
                root_body: self.lower.body,
                body: self.upper.body,
                root,
                axis: up,
                connection: Connection::new(WOOD, pin).ok()?,
                bends: false,
            },
        ))
    }

    /// Where an empty hand can work, from beside the stack or on top.
    pub fn fitting_point(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
    ) -> Option<Vec2> {
        Some(self.fit(pilot, world, facing)?.0)
    }

    pub fn fasten(
        self,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        facing: f32,
        seam: JointId,
    ) -> bool {
        self.fit(pilot, world, facing)
            .is_some_and(|(_, spec)| world.insert_connection(seam, spec).is_ok())
    }

    pub fn secured(self, world: &PhysicsWorld, seam: JointId) -> bool {
        self.supported(world)
            && world.connection(seam).is_some_and(|joint| {
                joint.failure.is_none()
                    && joint.root_body == self.lower.body
                    && joint.body == self.upper.body
            })
    }
}
