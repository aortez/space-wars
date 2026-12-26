//! A casing rests on the two lips of a vent. The pegged guides stay on
//! the bank. Only the clamped nose board goes with the motor.
use super::{
    Board, GAP, MAX_BEARING_SPIN, REACH, SpacelingAssembly, TestStand, TimberPeg, right, solid,
};
use crate::{
    thruster::{self, PropellantTank, Thruster},
    tree::LooseWood,
    world::{BodyId, BodyKind, ConnectionSpec, JointId, PhysicsWorld},
};
use engine_core::Vec2;
use engine_material::{Beam, Connection, WOOD};

#[derive(Debug, Clone, Copy)]
pub struct LaunchCradle {
    /// Loading table and end stop, in that order.
    pub guides: [TimberPeg; 2],
    pub board: LooseWood,
    pub clamp: JointId,
    /// Optional proof pin through the overhang into the loading table.
    pub restraint: JointId,
}

/// Issued by the first live pulse. Nothing here constrains the trajectory.
#[derive(Debug, Clone)]
pub struct VerticalFlight {
    motor: BodyId,
    board: BodyId,
    clamp: JointId,
}

/// Follow intact structural anchors from a pegged sill or gantry deck up to
/// its rigid ground body. Lets operators, guides, gantry decks, and casing
/// lips bear either directly on terrain or on multi-course timber structures
/// anchored to that same terrain. Any broken link stops at a dynamic body.
pub(in crate::spaceling) fn ground_root(world: &PhysicsWorld, mut body: BodyId) -> BodyId {
    for _ in 0..8 {
        let Some(parent) = world
            .joints_on(body)
            .filter_map(|id| world.connection(id))
            .find(|c| c.failure.is_none() && c.body == body)
            .map(|c| c.root_body)
        else {
            break;
        };
        if parent == body {
            break;
        }
        body = parent;
    }
    body
}

impl LaunchCradle {
    pub fn mounted(self, world: &PhysicsWorld, jet: &Thruster) -> bool {
        world.connection(self.clamp).is_some_and(|c| {
            c.failure.is_none() && c.root_body == self.board.body && c.body == jet.body()
        })
    }

    fn station(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        jet: &Thruster,
    ) -> Option<(Vec2, BodyId)> {
        let suit = pilot.snapshot(world)?;
        let ground = ground_root(world, world.collider_body(suit.support?.collider)?);
        let pose = world.motion(jet.body())?;
        let axis = Vec2::from_radians(pose.angle);
        let [table, stop] = self.guides;
        if world.body_kind(ground) == Some(BodyKind::Dynamic)
            || suit.needs_get_up()
            || suit.relative_speed.abs() > 0.12
            || pilot.grip(world).is_some()
            || table.timber.body == stop.timber.body
        {
            return None;
        }
        // Upright belongs to the local pins. The operator may be some
        // distance around a curved bank with a different radial up.
        for peg in self.guides {
            let (_, angle) = world.connection_pose(peg.foot)?;
            if ground_root(world, world.collider_body(peg.support)?) != ground
                || !peg.anchored(world)
                || axis.dot(Vec2::from_radians(angle)) < 0.99
            {
                return None;
            }
        }
        Some((axis, ground))
    }

    // The pilot, guides and both casing edges can all touch different
    // faces of one moving support, or timber sills anchored to it.
    // Measure slip at the nozzle itself.
    fn seated(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        jet: &Thruster,
    ) -> Option<Vec2> {
        let (axis, ground) = self.station(pilot, world, jet)?;
        let pose = world.motion(jet.body())?;
        let bell = pose.position - axis * thruster::HALF.x;
        let slip =
            world.velocity_at_point(jet.body(), bell)? - world.velocity_at_point(ground, bell)?;
        if slip.length() > 0.05
            || (pose.angular_velocity - world.motion(ground)?.angular_velocity).abs()
                > MAX_BEARING_SPIN
        {
            return None;
        }
        let mut lips = [false; 2];
        for c in world.surface_contacts(jet.collider()) {
            let Some(body) = world.collider_body(c.collider) else {
                continue;
            };
            if ground_root(world, body) != ground || !Board::bears(&c, axis, Board::max_sink(world))
            {
                continue;
            }
            let point = world.body_point_to_world(body, c.local_surface.position)?;
            let offset = (point - bell).dot(right(axis));
            if offset.abs() >= thruster::NOZZLE_RADIUS {
                lips[usize::from(offset > 0.)] = true;
            }
        }
        // The table must guide one side of the casing and the stop
        // the far end of the plate. Two remote pegs do not form a pad.
        let [table, stop] = self.guides;
        let across = right(axis);
        let side = (world.motion(stop.timber.body)?.position - pose.position)
            .dot(across)
            .signum();
        let nose = pose.position + axis * thruster::HALF.x;
        let half = self.board.half.x.max(self.board.half.y);
        let near = pose.position - across * (side * thruster::HALF.y);
        let far = nose + across * (side * half);
        for (guide, point) in [(table, near), (stop, far)] {
            let (edge, _) = world.nearest_boundary_point(solid(guide.timber), point)?;
            if edge.distance_to(point) > GAP {
                return None;
            }
        }
        (lips == [true; 2]).then_some(axis)
    }

    pub(in crate::spaceling) fn fit(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        jet: &Thruster,
        facing: f32,
    ) -> Option<(Vec2, ConnectionSpec)> {
        let axis = self.seated(pilot, world, jet)?;
        let board = Board::level(world, self.board, axis)?;
        let root = world.motion(jet.body())?.position + axis * thruster::HALF.x;
        let hand = root - right(axis) * (facing.signum() * thruster::HALF.y);
        if world.connection(self.clamp).is_some()
            || world.joints_on(jet.body()).next().is_some()
            || world.joints_on(self.board.body).next().is_some()
            || (board.center - root).dot(right(axis)).abs() > GAP
            || world.motion(pilot.body())?.position.distance_to(hand) > REACH
        {
            return None;
        }
        let corner = board.center + axis * board.half_height
            - right(axis) * (facing.signum() * (board.half_width - GAP));
        pilot.reachable_surface(world, solid(self.board), facing, Some(corner))?;
        let spec = TestStand::face_clamp(
            self.board,
            world,
            jet,
            root,
            axis,
            right(axis) * thruster::HALF.y,
            Beam::new(0.10, thruster::HALF.y, thruster::HALF.x),
        )?;
        Some((hand, spec))
    }

    pub fn restrained(self, world: &PhysicsWorld) -> bool {
        world.connection(self.restraint).is_some_and(|c| {
            c.failure.is_none()
                && c.root_body == self.guides[0].timber.body
                && c.body == self.board.body
        })
    }

    /// With the nose assembled the same tool can bolt the overhang to
    /// the loading table for a static proof, or withdraw that pin again.
    pub(in crate::spaceling) fn tie(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        jet: &Thruster,
        facing: f32,
    ) -> Option<(Vec2, ConnectionSpec)> {
        if !self.mounted(world, jet)
            || (world.connection(self.restraint).is_some() && !self.restrained(world))
        {
            return None;
        }
        let axis = self.seated(pilot, world, jet)?;
        let board = Board::level(world, self.board, axis)?;
        let table = self.guides[0].timber;
        let toward = right(axis) * facing.signum();
        let at = board.center - toward * ((board.half_width + thruster::HALF.y) * 0.5);
        let head = at + axis * board.half_height;
        let foot = at - axis * board.half_height;
        let (root, _) = world.nearest_boundary_point(solid(table), foot)?;
        if root.distance_to(foot) > GAP
            || world.motion(pilot.body())?.position.distance_to(root) > REACH
        {
            return None;
        }
        pilot.reachable_surface(world, solid(self.board), facing, Some(head))?;
        Some((
            head,
            ConnectionSpec {
                root_body: table.body,
                body: self.board.body,
                root,
                axis,
                connection: Connection::new(WOOD, Beam::new(0.10, 0.10, 2. * board.half_height))
                    .ok()?,
                bends: false,
            },
        ))
    }

    /// A static pulse loads both the nose clamp and the table peg. The
    /// restraint has to come out by hand before the vehicle can depart.
    pub fn proof_fire(
        self,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        jet: &mut Thruster,
        dt: f32,
    ) -> f32 {
        self.proof_fire_with_tank(pilot, world, jet, None, dt)
    }

    pub fn proof_fire_with_tank(
        self,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        jet: &mut Thruster,
        tank: Option<&mut PropellantTank>,
        dt: f32,
    ) -> f32 {
        if self.proof_ready_with_tank(pilot, world, jet, tank.as_deref()) {
            jet.fire_with_tank(world, tank.filter(|t| t.body() == self.board.body), dt)
        } else {
            0.
        }
    }

    pub fn proof_ready(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        jet: &Thruster,
    ) -> bool {
        self.proof_ready_with_tank(pilot, world, jet, None)
    }

    pub fn proof_ready_with_tank(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        jet: &Thruster,
        tank: Option<&PropellantTank>,
    ) -> bool {
        self.restrained(world)
            && self.mounted(world, jet)
            && self.station(pilot, world, jet).is_some()
            && self.clear(pilot, world, jet, tank)
    }

    fn clear(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        jet: &Thruster,
        tank: Option<&PropellantTank>,
    ) -> bool {
        let has_propellant = jet.remaining() > 0.
            || tank.is_some_and(|t| t.body() == self.board.body && t.fuel() > 0.);
        has_propellant
            && world
                .motion(pilot.body())
                .zip(world.motion(jet.body()))
                .is_some_and(|(suit, pose)| suit.position.distance_to(pose.position) >= 2.)
            && jet.exhaust_clear(world)
    }

    pub fn ready(self, pilot: &SpacelingAssembly, world: &PhysicsWorld, jet: &Thruster) -> bool {
        self.ready_with_tank(pilot, world, jet, None)
    }

    pub fn ready_with_tank(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        jet: &Thruster,
        tank: Option<&PropellantTank>,
    ) -> bool {
        self.mounted(world, jet)
            && self.seated(pilot, world, jet).is_some()
            && world.joints_on(jet.body()).eq([self.clamp])
            && world.joints_on(self.board.body).eq([self.clamp])
            && world.connection(self.restraint).is_none()
            && self.clear(pilot, world, jet, tank)
    }

    /// Check the pad and deliver the first pulse in the same step.
    pub fn ignite(
        self,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        jet: &mut Thruster,
        dt: f32,
    ) -> Option<VerticalFlight> {
        self.ignite_with_tank(pilot, world, jet, None, dt)
    }

    pub fn ignite_with_tank(
        self,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        jet: &mut Thruster,
        tank: Option<&mut PropellantTank>,
        dt: f32,
    ) -> Option<VerticalFlight> {
        if !self.ready_with_tank(pilot, world, jet, tank.as_deref())
            || jet.fire_with_tank(world, tank.filter(|t| t.body() == self.board.body), dt) <= 0.
        {
            return None;
        }
        Some(VerticalFlight {
            motor: jet.body(),
            board: self.board.body,
            clamp: self.clamp,
        })
    }
}

impl VerticalFlight {
    /// Once clear of the pad, neither the guides nor the operator set
    /// the axis. A lost mount or an obstruction still closes the valve.
    pub fn fire(&self, world: &mut PhysicsWorld, jet: &mut Thruster, dt: f32) -> f32 {
        self.fire_with_tank(world, jet, None, dt)
    }

    pub fn fire_with_tank(
        &self,
        world: &mut PhysicsWorld,
        jet: &mut Thruster,
        tank: Option<&mut PropellantTank>,
        dt: f32,
    ) -> f32 {
        if jet.body() != self.motor
            || !world.connection(self.clamp).is_some_and(|c| {
                c.failure.is_none() && c.root_body == self.board && c.body == self.motor
            })
            || !jet.exhaust_clear(world)
        {
            return 0.;
        }
        jet.fire_with_tank(world, tank.filter(|t| t.body() == self.board), dt)
    }
}

#[cfg(test)]
mod tests;
