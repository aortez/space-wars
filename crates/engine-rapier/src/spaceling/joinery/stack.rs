//! Peg the first block down, then fasten another timber across it.
//! Connections take the load at the poses achieved by the pilot.
use super::{Board, GAP, MAX_BEARING_SPIN, REACH, SpacelingAssembly, TimberBeam, right, solid};
use crate::{
    tree::LooseWood,
    world::{AnchorSpec, ColliderId, ConnectionSpec, JointId, PhysicsWorld, RayCastOptions},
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
    /// Reference face. A deep peg can land on another bearing face
    /// of this same rigid body when the timber spans a seam.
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
        if world.connection(self.foot).is_some()
            || world.contains_joint(self.foot)
            || world.joints_on(self.timber.body).next().is_some()
        {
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
            && !world.contains_joint(self.foot)
            && world.joints_on(self.timber.body).eq([wall])
            && self.bearings(world, up).next().is_some()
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

    // A contact's world normal precedes integration. Turn its local
    // normal with the support to check the board at its completed pose.
    pub(super) fn bearings(
        self,
        world: &PhysicsWorld,
        up: Vec2,
    ) -> impl Iterator<Item = (Board, Vec2, ColliderId)> + '_ {
        let support = world.collider_body(self.support);
        world
            .surface_contacts(solid(self.timber))
            .filter_map(move |c| {
                let body = support?;
                if world.collider_body(c.collider)? != body
                    || !Board::bears(&c, up, Board::max_sink(world))
                {
                    return None;
                }
                Board::steady(world, self.timber, c)?;
                let normal = c
                    .local_surface
                    .normal
                    .rotate_radians(world.motion(body)?.angle);
                Some((
                    Board::level(world, self.timber, normal)?,
                    normal,
                    c.collider,
                ))
            })
    }

    fn footing(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
        min_height: f32,
    ) -> Option<(Vec2, AnchorSpec)> {
        if world.connection(self.foot).is_some() || world.contains_joint(self.foot) {
            return None;
        }
        let suit = pilot.snapshot(world)?;
        let support = world.collider_body(self.support)?;
        if world.collider_body(suit.support?.collider)? != support
            || suit.relative_speed.abs() > 0.12
        {
            return None;
        }
        let grip = pilot.grip_point(world, solid(self.timber), facing);
        // The boots, centre and near end can be on separate faces of
        // one rigid support. Drill where the timber actually bears.
        self.bearings(world, suit.up)
            .filter_map(|(board, up, face)| {
                // A hand-width of stock around the pin, with the near end in reach.
                if board.half_width < 2. * FOOT_RADIUS
                    || board.half_height * 2. < min_height.max(2. * FOOT_RADIUS)
                {
                    return None;
                }
                let hand = grip.or_else(|| {
                    let side = board.center - right(up) * (facing.signum() * board.half_width);
                    pilot.reachable_surface(world, solid(self.timber), facing, Some(side))
                })?;
                let bottom = board.center - up * board.half_height;
                let at = bottom - right(up) * (facing.signum() * (board.half_width - FOOT_RADIUS));
                let (foot, inside) = world.nearest_boundary_point(face, at)?;
                let distance = foot.distance_to(at);
                let tolerance = Board::tolerance(world, inside);
                if distance > tolerance || suit.motion.position.distance_to(foot) > REACH {
                    return None;
                }
                let anchor = self.anchor(world, foot, up, board.half_height * 2.)?;
                Some((distance, face, (hand, anchor)))
            })
            .min_by(|(da, fa, _), (db, fb, _)| da.total_cmp(db).then_with(|| fa.cmp(fb)))
            .map(|(_, _, fit)| fit)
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
            || spin.abs() > MAX_BEARING_SPIN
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

    /// Withdraw a lone deep peg from its own end of the timber. Leave
    /// it in place under a loose load as well as under a joined wall.
    pub fn unpinning_point(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
    ) -> Option<Vec2> {
        let suit = pilot.snapshot(world)?;
        if !self.anchored(world)
            || !world.joints_on(self.timber.body).eq([self.foot])
            || world.collider_body(suit.support?.collider)? != world.collider_body(self.support)?
            || suit.relative_speed.abs() > 0.12
            || world
                .surface_contacts(solid(self.timber))
                .any(|c| c.impulses_enabled && c.separation <= GAP && c.normal.dot(suit.up) < -0.5)
        {
            return None;
        }
        pilot.grip_point(world, solid(self.timber), facing)?;
        let (root, angle) = world.connection_pose(self.foot)?;
        let axis = Vec2::from_radians(angle);
        let (board, normal) = Board::face(world, self.timber, suit.up)?;
        let head = root + axis * world.connection(self.foot)?.connection.beam().length;
        (normal.dot(axis) > 0.99
            && (board.center - head).dot(right(normal)) * facing.signum() > 0.
            && suit.motion.position.distance_to(head) <= REACH)
            .then_some(head)
    }

    pub(super) fn surface_point(self, world: &PhysicsWorld, at: Vec2, up: Vec2) -> Option<Vec2> {
        if let Some((foot, inside)) = world.nearest_boundary_point(self.support, at)
            && foot.distance_to(at) <= Board::tolerance(world, inside)
        {
            return Some(foot);
        }
        let surface = world.collider_body(self.support)?;
        let hit = world.cast_ray_keeping(
            at + up * (3. * GAP),
            -up,
            RayCastOptions {
                max_distance: 5. * GAP,
                ..Default::default()
            },
            |id| world.collider_body(id) == Some(surface),
        )?;
        let inside = (hit.point - at).dot(up) > 0.;
        (hit.point.distance_to(at) <= Board::tolerance(world, inside)).then_some(hit.point)
    }

    fn resting_plank(self, world: &PhysicsWorld, up: Vec2) -> Option<(Board, Vec2)> {
        let surface = world.collider_body(self.support)?;
        let contact = world.surface_contacts(solid(self.timber)).find(|c| {
            world.collider_body(c.collider) == Some(surface)
                && Board::bears(c, up, Board::max_sink(world))
        })?;
        Board::steady(world, self.timber, contact)?;
        let board = Board::level(world, self.timber, up)?;
        if board.half_width < PIN_WIDTH || board.half_height * 2. > PIN_WIDTH {
            return None;
        }
        let bottom = board.center - up * board.half_height;
        Some((board, bottom))
    }

    fn bears_span(self, world: &PhysicsWorld, bottom: Vec2, up: Vec2, half: f32) -> bool {
        [-1., 1.].into_iter().all(|sign| {
            let end = bottom + right(up) * (sign * half);
            self.surface_point(world, end, up).is_some()
        })
    }

    fn floor_board(self, world: &PhysicsWorld, up: Vec2) -> Option<(Board, Vec2)> {
        let (board, bottom) = self.resting_plank(world, up)?;
        self.bears_span(world, bottom, up, board.half_width)
            .then_some((board, bottom))
    }

    /// A loose plank can be lifted even with one end in the air.
    /// Keep its centre over one support with a contact gap to spare
    /// after allowing for the solver's tolerance. Two logs can roll
    /// independently under the board.
    pub(in crate::spaceling) fn balanced_contact(
        self,
        world: &PhysicsWorld,
        up: Vec2,
    ) -> Option<Vec2> {
        let (_, bottom) = self.resting_plank(world, up)?;
        let surface = world.collider_body(self.support)?;
        if world.surface_contacts(solid(self.timber)).any(|c| {
            c.impulses_enabled
                && world.collider_body(c.collider) != Some(surface)
                && c.normal.dot(up) > 0.
        }) {
            return None;
        }
        self.bears_span(world, bottom, up, 2. * GAP)
            .then_some(bottom)
    }

    /// Fastening a plank still needs a bearing under both ends.
    pub(in crate::spaceling) fn floor_contact(
        self,
        world: &PhysicsWorld,
        up: Vec2,
    ) -> Option<Vec2> {
        self.floor_board(world, up).map(|(_, bottom)| bottom)
    }

    fn stance(self, pilot: &SpacelingAssembly, world: &PhysicsWorld) -> Option<Vec2> {
        let suit = pilot.snapshot(world)?;
        let footing = suit.support?;
        let surface = world.collider_body(self.support)?;
        (world.collider_body(footing.collider) == Some(surface)
            && footing.normal.dot(suit.up) > 0.99
            && suit.relative_speed.abs() <= 0.12)
            .then_some(footing.normal)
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
        if world.connection(self.foot).is_some()
            || world.contains_joint(self.foot)
            || world.joints_on(self.timber.body).next().is_some()
        {
            return None;
        }
        // A loaded branch can sag. Measure both ends and drill
        // perpendicular to the bearing face under the boots.
        let up = self.stance(pilot, world)?;
        let (board, bottom) = self.floor_board(world, up)?;
        let top = board.center + up * board.half_height;
        let hand = pilot.reachable_surface(world, solid(self.timber), facing, Some(top))?;
        let root = self.surface_point(world, bottom, up)?;
        if hand.distance_to(top) > GAP
            || world.motion(pilot.body())?.position.distance_to(root) > REACH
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

    /// Pull a single peg from the broad face. While pinned, the
    /// board and its support may have no solver contacts. Check the
    /// actual joint and the visible head instead.
    pub fn floor_unpin_point(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
    ) -> Option<Vec2> {
        if !self.anchored(world) || !world.joints_on(self.timber.body).eq([self.foot]) {
            return None;
        }
        let up = self.stance(pilot, world)?;
        let board = Board::level(world, self.timber, up)?;
        let (root, angle) = world.connection_pose(self.foot)?;
        let axis = Vec2::from_radians(angle);
        let head = root + axis * world.connection(self.foot)?.connection.beam().length;
        if board.half_height * 2. > PIN_WIDTH
            || board.half_width < PIN_WIDTH
            || axis.dot(up) < 0.99
            || head.distance_to(board.center + up * board.half_height) > GAP
            || self.surface_point(world, root, axis).is_none()
        {
            return None;
        }
        let hand = pilot.reachable_surface(world, solid(self.timber), facing, Some(head))?;
        (hand.distance_to(head) <= GAP).then_some(hand)
    }

    pub fn unpin_floor(
        self,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        facing: f32,
    ) -> bool {
        self.floor_unpin_point(pilot, world, facing).is_some() && world.remove_connection(self.foot)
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
        let contact = Board::contact(world, timber, solid(self.lower), up, Board::max_sink(world))?;
        if self.upper.ends.is_none() {
            Board::steady(world, timber, contact)?;
        }
        let upper = Board::level(world, timber, up)?;
        let tangent = right(up);
        let center = lower.center + up * lower.half_height;
        let dx = (upper.center - center).dot(tangent);
        // The center of the upper piece must bear on the lower one.
        // Keep a full pin of material around it even on an overhang.
        let left = (-lower.half_width).max(dx - upper.half_width);
        let right = lower.half_width.min(dx + upper.half_width);
        // Limit the width of the pin to the thickness of the plank.
        let width = PIN_WIDTH.min(upper.half_height * 2.);
        let min_x = left + width;
        let max_x = right - width;
        if !(min_x..=max_x).contains(&dx) {
            return None;
        }
        let x = (hand - center).dot(tangent).clamp(min_x, max_x);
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

        let depth = lower
            .depth(world, self.lower)?
            .min(upper.depth(world, timber)?)
            * 0.5;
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
            && Board::bearing(
                world,
                self.upper.middle,
                solid(self.lower),
                spec.axis,
                Board::max_sink(world),
            )
            .is_none()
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
