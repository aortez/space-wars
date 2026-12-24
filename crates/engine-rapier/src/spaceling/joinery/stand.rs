//! A peg through a timber and a clamp holding the side of a recovered jet.
//! Neither operation moves a body. The pilot brings the parts into contact.
use super::{Board, REACH, SpacelingAssembly, TimberPeg, right, solid};
use crate::spaceling::SpacelingSnapshot;
use crate::{
    thruster::{self, Thruster},
    tree::LooseWood,
    world::{AnchorSpec, ColliderId, CollisionGroups, ConnectionSpec, JointId, PhysicsWorld},
};
use engine_core::Vec2;
use engine_material::{Beam, Connection, WOOD};

#[derive(Debug, Clone, Copy)]
pub struct TestStand {
    pub timber: LooseWood,
    pub support: ColliderId,
    pub foot: JointId,
    pub clamp: JointId,
}

impl TestStand {
    pub(super) fn peg(self) -> TimberPeg {
        TimberPeg {
            timber: self.timber,
            support: self.support,
            foot: self.foot,
        }
    }

    fn footing(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
    ) -> Option<(Vec2, AnchorSpec)> {
        // Leave room for the whole jet casing against the timber.
        self.peg().fit(pilot, world, facing, 2. * thruster::HALF.x)
    }

    pub fn fastening_point(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
    ) -> Option<Vec2> {
        Some(self.footing(pilot, world, facing)?.0)
    }

    pub fn fasten(self, pilot: &SpacelingAssembly, world: &mut PhysicsWorld, facing: f32) -> bool {
        self.footing(pilot, world, facing)
            .is_some_and(|(_, spec)| world.insert_anchor(self.foot, spec).is_ok())
    }

    pub fn anchored(self, world: &PhysicsWorld) -> bool {
        self.peg().anchored(world)
    }

    fn fitting(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        jet: &Thruster,
    ) -> Option<ConnectionSpec> {
        let grip = pilot.grip(world)?;
        let suit = pilot.snapshot(world)?;
        if grip.collider != jet.collider()
            || world.collider_body(suit.support?.collider)? != world.collider_body(self.support)?
            || suit.needs_get_up()
            || suit.relative_speed.abs() > 0.12
            || !self.anchored(world)
            || !world.joints_on(self.timber.body).eq([self.foot])
            || world.joints_on(jet.body()).count() != 1
        {
            return None;
        }
        // The nozzle must point up. Check both ends of the mounting
        // face against the timber, not just the first corner to touch.
        let pose = world.motion(jet.body())?;
        let axis = Vec2::from_radians(pose.angle);
        let inward = -right(axis) * grip.side;
        let root = pose.position + inward * thruster::HALF.y;
        let (_, up) = Board::face(world, self.timber, suit.up)?;
        if axis.dot(up) > -0.999 || root.distance_to(suit.motion.position) > REACH {
            return None;
        }
        self.face_clamp(
            world,
            jet,
            root,
            inward,
            axis * thruster::HALF.x,
            Beam::new(0.10, thruster::HALF.x, thruster::HALF.y),
        )
    }

    /// A clamp on either face needs a steady contact and room on the
    /// timber for both corners of the casing. Never snap the bodies flush.
    pub(super) fn face_clamp(
        self,
        world: &PhysicsWorld,
        jet: &Thruster,
        root: Vec2,
        inward: Vec2,
        half_span: Vec2,
        beam: Beam,
    ) -> Option<ConnectionSpec> {
        let wall = solid(self.timber);
        let hit = world
            .surface_contacts(jet.collider())
            .find(|c| c.collider == wall && Board::bears(c, -inward, Board::max_sink(world)))?;
        let relative = world.velocity_at_point(jet.body(), hit.position)? - hit.velocity;
        if relative.length() > 0.15
            || (world.motion(jet.body())?.angular_velocity - hit.angular_velocity).abs() > 0.5
        {
            return None;
        }
        for point in [root - half_span, root + half_span] {
            let (face, inside) = world.nearest_boundary_point(wall, point)?;
            let tolerance = Board::tolerance(world, inside);
            if point.distance_to(face) > tolerance {
                return None;
            }
        }
        Some(ConnectionSpec {
            root_body: self.timber.body,
            body: jet.body(),
            root,
            axis: -inward,
            connection: Connection::new(WOOD, beam).ok()?,
            bends: false,
        })
    }

    pub fn fits(self, pilot: &SpacelingAssembly, world: &PhysicsWorld, jet: &Thruster) -> bool {
        self.fitting(pilot, world, jet).is_some()
    }

    /// The hand opens only after the clamp has taken the load.
    pub fn mount(
        self,
        pilot: &mut SpacelingAssembly,
        world: &mut PhysicsWorld,
        jet: &Thruster,
    ) -> bool {
        let Some(clamp) = self.fitting(pilot, world, jet) else {
            return false;
        };
        if world.insert_connection(self.clamp, clamp).is_err() {
            return false;
        }
        pilot.release_grip(world);
        true
    }

    pub fn clamped(self, world: &PhysicsWorld, jet: &Thruster) -> bool {
        world.connection(self.clamp).is_some_and(|joint| {
            joint.failure.is_none()
                && joint.root_body == self.timber.body
                && joint.body == jet.body()
        })
    }

    pub fn secured(self, world: &PhysicsWorld, jet: &Thruster) -> bool {
        self.anchored(world) && self.clamped(world, jet)
    }

    /// Use the block's near end for a deep peg. The clamp stays on
    /// the far end, below the next cut. No other joint may share it.
    pub(in crate::spaceling) fn mill_fit(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        jet: &Thruster,
        facing: f32,
    ) -> Option<(Vec2, AnchorSpec)> {
        let suit = self.operator(pilot, world)?;
        let mark = self.mill_stance(pilot, world, jet)?;
        let to_motor = world.motion(jet.body())?.position - mark;
        if to_motor.dot(right(suit.up)) * facing <= 0. {
            return None;
        }
        self.peg().refit(pilot, world, facing, self.clamp)
    }

    pub(super) fn operator(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
    ) -> Option<SpacelingSnapshot> {
        let suit = pilot.snapshot(world)?;
        (world.collider_body(suit.support?.collider)? == world.collider_body(self.support)?
            && !suit.needs_get_up()
            && suit.relative_speed.abs() <= 0.12
            && pilot.grip(world).is_none())
        .then_some(suit)
    }

    /// Both kinds of firing need a steady operator clear of the jet
    /// and open space behind the actual nozzle for the whole pulse.
    pub(super) fn firing_axis(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        jet: &Thruster,
    ) -> Option<(SpacelingSnapshot, Vec2)> {
        let suit = self.operator(pilot, world)?;
        let pose = world.motion(jet.body())?;
        let axis = Vec2::from_radians(pose.angle);
        let half = thruster::EXHAUST_LENGTH * 0.5;
        (self.clamped(world, jet)
            && pose.position.distance_to(suit.motion.position) >= 2.
            && world.current_cuboid_is_clear(
                pose.position - axis * (thruster::HALF.x + half),
                pose.angle,
                Vec2::new(half, thruster::NOZZLE_RADIUS),
                CollisionGroups::ALL,
                &[jet.body().entity],
            ))
        .then_some((suit, axis))
    }

    /// Check the operator, both joins and the path of the actual nozzle.
    pub fn test_ready(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        jet: &Thruster,
    ) -> bool {
        if !self.anchored(world) || jet.remaining() <= 0. {
            return false;
        }
        let Some((_, axis)) = self.firing_axis(pilot, world, jet) else {
            return false;
        };
        // The nozzle is upright relative to the pin. On curved ground
        // the operator's radial up changes as they back away.
        world
            .connection_pose(self.foot)
            .is_some_and(|(_, angle)| axis.dot(Vec2::from_radians(angle)) <= -0.98)
    }

    /// Recheck the bench on every pulse. The host clears body forces after the step.
    pub fn test_fire(
        self,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        jet: &mut Thruster,
        dt: f32,
    ) -> f32 {
        if self.test_ready(pilot, world, jet) {
            jet.fire(world, dt)
        } else {
            0.
        }
    }
}
