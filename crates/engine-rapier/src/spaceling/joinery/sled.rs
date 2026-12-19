//! Reusing a test stand. Take the jet off with the hand, let it turn,
//! seat the pressure vessel against the timber and withdraw the peg.
//! Releasing a joint never supplies the force that moves either part.
use super::{Board, GAP, REACH, SpacelingAssembly, TestStand, right, solid};
use crate::{
    thruster::{self, Thruster},
    world::{BodyId, CollisionGroups, ConnectionSpec, PhysicsWorld},
};
use engine_core::Vec2;
use engine_material::{Beam, Connection, WOOD};

impl Board {
    fn seat(&self, forward: Vec2, up: Vec2) -> Vec2 {
        self.center - forward * self.half_width - up * (self.half_height - thruster::HALF.y)
    }
}

impl TestStand {
    /// The latch lies on the outside of the upright casing.
    pub fn unclamping_point(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        jet: &Thruster,
        facing: f32,
    ) -> Option<Vec2> {
        let suit = self.operator(pilot, world)?;
        let pose = world.motion(jet.body())?;
        let (root, angle) = world.connection_pose(self.clamp)?;
        let outward = Vec2::from_radians(angle);
        let latch = root + outward * (2. * thruster::HALF.y);
        if !self.secured(world, jet)
            || !world.joints_on(jet.body()).eq([self.clamp])
            || Vec2::from_radians(pose.angle).dot(suit.up) > -0.98
            || outward.dot(right(suit.up)) * facing.signum() > -0.98
            || suit.motion.position.distance_to(latch) > REACH
        {
            return None;
        }
        pilot.grip_point(world, jet.collider(), facing)?;
        Some(latch)
    }

    /// Transfer the load from the clamp directly to a real grip.
    pub fn unmount(
        self,
        pilot: &mut SpacelingAssembly,
        world: &mut PhysicsWorld,
        jet: &Thruster,
        facing: f32,
    ) -> bool {
        if self.unclamping_point(pilot, world, jet, facing).is_none()
            || !pilot.try_grip(world, jet.collider(), facing)
        {
            return false;
        }
        if world.remove_connection(self.clamp) {
            return true;
        }
        pilot.release_grip(world);
        false
    }

    // The pin disables contacts between its two bodies. Check the
    // board against the actual surface until the pin comes out.
    fn pinned_board(self, world: &PhysicsWorld, up: Vec2) -> Option<Board> {
        let board = Board::level(world, self.timber, up)?;
        let surface = world.collider_body(self.support)?;
        let base = board.center - up * board.half_height;
        let (at, _) = world.nearest_boundary_point(self.support, base)?;
        let speed = world.velocity_at_point(self.timber.body, at)?
            - world.velocity_at_point(surface, at)?;
        let spin = world.motion(self.timber.body)?.angular_velocity
            - world.motion(surface)?.angular_velocity;
        (self.anchored(world)
            && at.distance_to(base) <= GAP
            && speed.length() <= 0.12
            && spin.abs() <= 0.25)
            .then_some(board)
    }

    /// Require the flat end of the casing against the back of the timber.
    /// A jet standing on its bell, or gripped above the floor, cannot fit.
    fn low_fit(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        jet: &Thruster,
        facing: f32,
    ) -> Option<ConnectionSpec> {
        let suit = self.operator(pilot, world)?;
        let wood = solid(self.timber);
        pilot.grip_point(world, wood, facing)?;
        let board = self.pinned_board(world, suit.up)?;
        let pose = world.motion(jet.body())?;
        let axis = Vec2::from_radians(pose.angle);
        let forward = right(suit.up) * facing.signum();
        let root = pose.position + axis * thruster::HALF.x;
        let seat = board.seat(forward, suit.up);
        if !world.joints_on(self.timber.body).eq([self.foot])
            || world.joints_on(jet.body()).next().is_some()
            || board.half_height < thruster::HALF.y
            || axis.dot(forward) < 0.999
            || root.distance_to(seat) > GAP
            || root.distance_to(suit.motion.position) > REACH
            || !world.surface_contacts(jet.collider()).any(|c| {
                c.collider == self.support
                    && c.normal.dot(suit.up) > 0.99
                    && c.separation.abs() <= GAP
            })
        {
            return None;
        }
        let contact = world.surface_contacts(jet.collider()).find(|c| {
            c.collider == wood && c.normal.dot(forward) < -0.99 && c.separation.abs() <= GAP
        })?;
        let relative = world.velocity_at_point(jet.body(), contact.position)? - contact.velocity;
        if relative.length() > 0.15
            || (pose.angular_velocity - contact.angular_velocity).abs() > 0.5
        {
            return None;
        }
        let half = right(axis) * thruster::HALF.y;
        for point in [root - half, root + half] {
            let (face, _) = world.nearest_boundary_point(wood, point)?;
            if point.distance_to(face) > GAP {
                return None;
            }
        }
        let beam = Beam::new(0.10, thruster::HALF.y, thruster::HALF.x);
        Some(ConnectionSpec {
            root_body: self.timber.body,
            body: jet.body(),
            root,
            axis: -forward,
            connection: Connection::new(WOOD, beam).ok()?,
            bends: false,
        })
    }

    pub fn sled_mounting_point(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        jet: &Thruster,
        facing: f32,
    ) -> Option<Vec2> {
        Some(self.low_fit(pilot, world, jet, facing)?.root)
    }

    pub fn mount_low(
        self,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        jet: &Thruster,
        facing: f32,
    ) -> bool {
        self.low_fit(pilot, world, jet, facing)
            .is_some_and(|fit| world.insert_connection(self.clamp, fit).is_ok())
    }

    pub fn peg_head(self, world: &PhysicsWorld) -> Option<Vec2> {
        let (foot, angle) = world.connection_pose(self.foot)?;
        let length = world.connection(self.foot)?.connection.beam().length;
        Some(foot + Vec2::from_radians(angle) * (length - 0.03))
    }

    /// The pin can only be pulled from its own end of the block.
    pub fn unpinning_point(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
    ) -> Option<Vec2> {
        let suit = self.operator(pilot, world)?;
        let board = self.pinned_board(world, suit.up)?;
        pilot.grip_point(world, solid(self.timber), facing)?;
        let head = self.peg_head(world)?;
        ((board.center - head).dot(right(suit.up)) * facing.signum() > 0.
            && suit.motion.position.distance_to(head) <= REACH)
            .then_some(head)
    }

    pub fn unpin(self, pilot: &SpacelingAssembly, world: &mut PhysicsWorld, facing: f32) -> bool {
        self.unpinning_point(pilot, world, facing).is_some() && world.remove_connection(self.foot)
    }
}

/// Measure a run relative to its starting surface, even on a moving bank.
#[derive(Debug, Clone, Copy)]
pub struct SledRun {
    rig: TestStand,
    engine: BodyId,
    surface: BodyId,
    origin: Vec2,
    forward: Vec2,
    up: Vec2,
    half: Vec2,
}

/// Leave room for the powered stroke and for braking by ground friction.
pub const RUNOUT: f32 = 2.;

impl TestStand {
    /// Arm a horizontal run from rest. This never fires the motor.
    pub fn launch(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        jet: &Thruster,
    ) -> Option<SledRun> {
        let suit = self.operator(pilot, world)?;
        let board = Board::resting(world, self.timber, self.support, suit.up)?;
        let surface = world.collider_body(self.support)?;
        let axis = Vec2::from_radians(world.motion(jet.body())?.angle);
        let across = right(suit.up);
        let forward = across * axis.dot(across).signum();
        // A standing test rig that toppled over still has a side clamp.
        // Only accept the end mount, low on the trailing face.
        let (anchor, angle) = world.connection_pose(self.clamp)?;
        let seat = board.seat(forward, suit.up);
        if Vec2::from_radians(angle).dot(forward) > -0.995 || anchor.distance_to(seat) > GAP {
            return None;
        }
        let run = SledRun {
            rig: self,
            engine: jet.body(),
            surface,
            origin: world.world_point_to_body(surface, board.center)?,
            forward: world.world_vector_to_body(surface, forward)?,
            up: world.world_vector_to_body(surface, suit.up)?,
            half: Vec2::new(board.half_width, board.half_height),
        };
        run.clearance(pilot, world, jet)?;
        Some(run)
    }
}

impl SledRun {
    /// Forward travel and speed in meters and meters per second.
    pub fn motion(self, world: &PhysicsWorld) -> Option<(f32, f32)> {
        let body = world.motion(self.rig.timber.body)?;
        let forward = world.body_vector_to_world(self.surface, self.forward)?;
        let start = world.body_point_to_world(self.surface, self.origin)?;
        let speed = body.linear_velocity - world.velocity_at_point(self.surface, body.position)?;
        Some(((body.position - start).dot(forward), speed.dot(forward)))
    }

    /// Neither an extra joint nor a replacement for a lost motor
    /// belongs to this run.
    fn intact(self, world: &PhysicsWorld, jet: &Thruster) -> bool {
        jet.body() == self.engine
            && world.collider_body(self.rig.support) == Some(self.surface)
            && world.joints_on(self.rig.timber.body).eq([self.rig.clamp])
            && world.joints_on(self.engine).eq([self.rig.clamp])
    }

    /// Count a delivery only after the load has come to rest, upright
    /// on the same surface, with its motor still attached.
    pub fn parked(self, world: &PhysicsWorld, jet: &Thruster) -> bool {
        let Some(up) = world.body_vector_to_world(self.surface, self.up) else {
            return false;
        };
        let Some(forward) = world.body_vector_to_world(self.surface, self.forward) else {
            return false;
        };
        self.intact(world, jet)
            && self.rig.clamped(world, jet)
            && world
                .motion(self.engine)
                .is_some_and(|p| Vec2::from_radians(p.angle).dot(forward) > 0.995)
            && self
                .motion(world)
                .is_some_and(|(x, v)| x >= 2. * self.half.x && v.abs() < 0.05)
            && Board::resting(world, self.rig.timber, self.rig.support, up).is_some()
    }

    fn clearance(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        jet: &Thruster,
    ) -> Option<()> {
        let rig = self.rig;
        let (suit, axis) = rig.firing_axis(pilot, world, jet)?;
        let forward = world.body_vector_to_world(self.surface, self.forward)?;
        let pose = world.motion(jet.body())?;
        let center = world.motion(rig.timber.body)?.position;
        let start = world.body_point_to_world(self.surface, self.origin)?;
        let travel = (center - start).dot(forward);
        if !self.intact(world, jet)
            || jet.remaining() <= 0.
            || axis.dot(forward) < 0.995
            || axis.dot(suit.up).abs() > 0.1
            || (pose.position - suit.motion.position).dot(forward) < 2.
            || !world.surface_contacts(solid(rig.timber)).any(|c| {
                c.collider == rig.support
                    && c.normal.dot(suit.up) > 0.99
                    && c.separation.abs() <= GAP
            })
        {
            return None;
        }
        let front = center + forward * self.half.x;
        let room = (RUNOUT - travel).max(0.5);
        let end = front + forward * room - suit.up * self.half.y;
        (world
            .nearest_boundary_point(rig.support, end)
            .is_some_and(|(p, _)| p.distance_to(end) < 0.03)
            && world.current_cuboid_is_clear(
                front + forward * (room * 0.5) + suit.up * 0.02,
                forward.y.atan2(forward.x),
                Vec2::new(room * 0.5, self.half.y),
                CollisionGroups::ALL,
                &[rig.timber.body.entity, jet.body().entity],
            ))
        .then_some(())
    }

    /// Recheck the operator, mounting, exhaust and path on every step.
    pub fn fire(
        self,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        jet: &mut Thruster,
        dt: f32,
    ) -> f32 {
        if self.clearance(pilot, world, jet).is_some() {
            jet.fire(world, dt)
        } else {
            0.
        }
    }
}
