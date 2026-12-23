//! Peg the first block down, then fasten another timber across it.
//! Connections take the load at the poses achieved by the pilot.
use super::{Board, GAP, REACH, SpacelingAssembly, TimberBeam, right, solid};
use crate::{
    tree::LooseWood,
    world::{AnchorSpec, ColliderId, ConnectionSpec, JointId, PhysicsWorld},
};
use engine_core::Vec2;
use engine_material::{Beam, Connection, WOOD};

const PIN_WIDTH: f32 = 0.125;
const FOOT_RADIUS: f32 = 0.075;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::spaceling) enum BraceHole {
    Wide,
    Inset,
}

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
        if world.joints_on(self.timber.body).next().is_some() {
            return None;
        }
        self.footing(pilot, world, facing, min_height)
    }

    /// A standing wall can lose the ground beneath it and settle on
    /// a new bearing face. Only its own upper seam may still be fitted.
    pub(in crate::spaceling) fn standing(
        self,
        world: &PhysicsWorld,
        up: Vec2,
        wall: JointId,
    ) -> bool {
        world.connection(self.foot).is_none()
            && world.joints_on(self.timber.body).eq([wall])
            && Board::resting(world, self.timber, self.support, up).is_some()
    }

    pub(in crate::spaceling) fn refit(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
        wall: JointId,
    ) -> Option<(Vec2, AnchorSpec)> {
        if !self.standing(world, pilot.snapshot(world)?.up, wall) {
            return None;
        }
        self.footing(pilot, world, facing, 0.)
    }

    fn footing(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
        min_height: f32,
    ) -> Option<(Vec2, AnchorSpec)> {
        let suit = pilot.snapshot(world)?;
        if suit.support?.collider != self.support || suit.relative_speed.abs() > 0.12 {
            return None;
        }
        let hand = pilot.grip_point(world, solid(self.timber), facing)?;
        let up = suit.up;
        let board = Board::resting(world, self.timber, self.support, up)?;
        // A hand-width of stock around the pin, with the near end in reach.
        let radius = FOOT_RADIUS;
        if board.half_width < 2. * radius || board.half_height * 2. < min_height.max(2. * radius) {
            return None;
        }
        let bottom = board.center - up * board.half_height;
        let at = bottom - right(up) * (facing.signum() * (board.half_width - radius));
        let (foot, _) = world.nearest_boundary_point(self.support, at)?;
        if foot.distance_to(at) > GAP || suit.motion.position.distance_to(foot) > REACH {
            return None;
        }
        Some((hand, self.anchor(world, foot, up, board.half_height * 2.)?))
    }

    fn anchor(self, world: &PhysicsWorld, at: Vec2, axis: Vec2, length: f32) -> Option<AnchorSpec> {
        let pin = Beam::new(FOOT_RADIUS * 2., FOOT_RADIUS * 2., length);
        Some(AnchorSpec {
            support: world.collider_body(self.support)?,
            body: self.timber.body,
            at,
            axis,
            connection: Connection::new(WOOD, pin).ok()?,
        })
    }

    /// Brace a standing post from the raised floor. The first anchor
    /// disables contacts between the post and its support. Measure
    /// the gap and slip at the new hole directly on the moving face.
    pub(in crate::spaceling) fn inside_fit(
        self,
        floor: TimberPeg,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
        hole: BraceHole,
    ) -> Option<(Vec2, AnchorSpec)> {
        let suit = pilot.snapshot(world)?;
        if !self.anchored(world)
            || floor.support != self.support
            || !floor.anchored(world)
            || suit.support?.collider != solid(floor.timber)
            || suit.relative_speed.abs() > 0.12
        {
            return None;
        }
        let hand = pilot.grip_point(world, solid(self.timber), facing)?;
        let (board, normal) = Board::face(world, self.timber, suit.up)?;
        let across = right(normal) * facing.signum();
        let bottom = board.center - normal * board.half_height;
        let (first, _) = world.connection_pose(self.foot)?;
        // Prefer a longer lever arm. A tilted post can have a better
        // bearing face a little closer to the centre of the timber.
        let offset = match hole {
            BraceHole::Wide => 0.5,
            BraceHole::Inset => 0.25,
        };
        let at = bottom - across * (offset * board.half_width);
        let (foot, _) = world.nearest_boundary_point(self.support, at)?;
        let ground = world.collider_body(self.support)?;
        let slip = world.velocity_at_point(self.timber.body, foot)?
            - world.velocity_at_point(ground, foot)?;
        let spin = world.motion(self.timber.body)?.angular_velocity
            - world.motion(ground)?.angular_velocity;
        if normal.dot(suit.up) <= 0.99
            || board.half_width < 2. * FOOT_RADIUS
            || (first - bottom).dot(across) < FOOT_RADIUS
            || (first - foot).dot(across) < 2. * FOOT_RADIUS
            || at.distance_to(foot) > GAP
            || suit.motion.position.distance_to(foot) > REACH
            || slip.length() > 0.12
            || spin.abs() > 0.25
        {
            return None;
        }
        Some((
            hand,
            self.anchor(world, foot, suit.up, board.half_height * 2.)?,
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

    fn floor_board(self, world: &PhysicsWorld, up: Vec2) -> Option<(Board, Vec2)> {
        let board = Board::resting(world, self.timber, self.support, up)?;
        if board.half_width < PIN_WIDTH || board.half_height * 2. > PIN_WIDTH {
            return None;
        }
        let bottom = board.center - up * board.half_height;
        // A board balanced over an edge can have a resting contact
        // and still lack a bearing face.
        for sign in [-1., 1.] {
            let end = bottom + right(up) * (sign * board.half_width);
            let (foot, _) = world.nearest_boundary_point(self.support, end)?;
            if foot.distance_to(end) > GAP {
                return None;
            }
        }
        Some((board, bottom))
    }

    /// The same two-end check also tells a pilot whether a loose
    /// board lies flat on a single piece of timber before pickup.
    pub(in crate::spaceling) fn floor_contact(
        self,
        world: &PhysicsWorld,
        up: Vec2,
    ) -> Option<Vec2> {
        self.floor_board(world, up).map(|(_, bottom)| bottom)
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
        let footing = suit.support?;
        if footing.collider != self.support
            || footing.normal.dot(suit.up) <= 0.99
            || suit.relative_speed.abs() > 0.12
            || world.joints_on(self.timber.body).next().is_some()
        {
            return None;
        }
        // A loaded branch can sag. Measure both ends and drill
        // perpendicular to the bearing face under the boots.
        let up = footing.normal;
        let (board, bottom) = self.floor_board(world, up)?;
        let top = board.center + up * board.half_height;
        let hand = pilot.reachable_surface(world, solid(self.timber), facing, Some(top))?;
        let (root, _) = world.nearest_boundary_point(self.support, bottom)?;
        if hand.distance_to(top) > GAP
            || root.distance_to(bottom) > GAP
            || suit.motion.position.distance_to(root) > REACH
        {
            return None;
        }
        let depth = board.depth(world, self.timber)?;
        let pin = Beam::new(depth * 0.5, PIN_WIDTH, board.half_height * 2.);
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
    pub upper: TimberBeam,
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
        if suit.relative_speed.abs() > 0.12 || !self.supported(world) || !self.upper.free(world) {
            return None;
        }

        let hand = self
            .upper
            .pieces()
            .find_map(|piece| pilot.grip_point(world, solid(piece), facing))?;
        // A pegged wall can lean slightly under load. Check the actual
        // mating faces against each other in that frame.
        let (lower, up) = Board::face(world, self.lower, suit.up)?;
        if up.dot(suit.up) <= 0.99 {
            return None;
        }
        let timber = self.upper.middle;
        // A light board held by two welds can chatter against the
        // post. During the press track the bearing face in the post's
        // frame. Check instantaneous speed again before driving the pin.
        let upper = if self.upper.ends.is_some() {
            Board::contact(world, timber, solid(self.lower), up, GAP)?;
            Board::level(world, timber, up)?
        } else {
            Board::resting(world, timber, solid(self.lower), up)?
        };
        let tangent = right(up);
        let center = lower.center + up * lower.half_height;
        let dx = (upper.center - center).dot(tangent);
        // The center of the upper piece must bear on the lower one.
        // Keep a full pin of material around it even on an overhang.
        let left = (-lower.half_width).max(dx - upper.half_width);
        let right = lower.half_width.min(dx + upper.half_width);
        // Limit the width of the pin to the thickness of the plank.
        let width = PIN_WIDTH.min(upper.half_height * 2.);
        if dx - left < width || right - dx < width {
            return None;
        }
        let x = (hand - center)
            .dot(tangent)
            .clamp(left + width, right - width);
        let root = center + tangent * x;
        let (face, inside) = world.nearest_boundary_point(solid(timber), root)?;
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

        let depth = self.lower.half.y.min(if self.upper.ends.is_some() {
            upper.depth(world, timber)? * 0.5
        } else {
            timber.half.y
        });
        let length = lower.half_height.min(upper.half_height) * 2.;
        let pin = Beam::new(depth, width, length);
        Some((
            hand,
            ConnectionSpec {
                root_body: self.lower.body,
                body: timber.body,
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
        let Some((_, spec)) = self.fit(pilot, world, facing) else {
            return false;
        };
        if self.upper.ends.is_some()
            && Board::resting(world, self.upper.middle, solid(self.lower), spec.axis).is_none()
        {
            return false;
        }
        world.insert_connection(seam, spec).is_ok()
    }

    pub fn secured(self, world: &PhysicsWorld, seam: JointId) -> bool {
        self.supported(world)
            && self.upper.intact(world)
            && world.connection(seam).is_some_and(|joint| {
                joint.failure.is_none()
                    && joint.root_body == self.lower.body
                    && joint.body == self.upper.middle.body
            })
    }
}
