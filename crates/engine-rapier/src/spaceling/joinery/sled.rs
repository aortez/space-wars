//! Reusing a test stand. Take the jet off with the hand, let it turn,
//! seat the pressure vessel against the timber and withdraw the peg.
//! Releasing a joint never supplies the force that moves either part.
use super::{
    Board, GAP, MAX_BEARING_SPIN, PLANK_THICKNESS, REACH, SpacelingAssembly, TestStand, right,
    solid,
};
use crate::{
    navigation::NavigationSample,
    thruster::{self, Thruster},
    tree::LooseWood,
    world::{BodyId, ColliderId, CollisionGroups, ConnectionSpec, PhysicsId, PhysicsWorld},
};
use engine_core::Vec2;
use engine_material::Beam;

impl Board {
    pub(super) fn seat(&self, forward: Vec2, up: Vec2) -> Vec2 {
        self.center - forward * self.half_width - up * (self.half_height - thruster::HALF.y)
    }

    /// Sweep the full height of the timber, including anything cut
    /// from it and still riding on top. Leave 2 cm for floor contact.
    fn runway_clear(
        &self,
        world: &PhysicsWorld,
        support: ColliderId,
        forward: Vec2,
        up: Vec2,
        room: f32,
        except: &[PhysicsId],
    ) -> bool {
        let front = self.center + forward * self.half_width;
        let end = front + forward * room - up * self.half_height;
        world
            .nearest_boundary_point(support, end)
            .is_some_and(|(p, _)| p.distance_to(end) < 0.03)
            && world.current_cuboid_is_clear(
                front + forward * (room * 0.5) + up * 0.02,
                libm::atan2f(forward.y, forward.x),
                Vec2::new(room * 0.5, self.half_height),
                CollisionGroups::ALL,
                except,
            )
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

    /// The clamp seam on a horizontally mounted mill motor, reachable from the
    /// motor side facing the resting timber block once sawing is finished.
    pub fn low_unclamping_point(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        jet: &Thruster,
        facing: f32,
    ) -> Option<Vec2> {
        let suit = self.operator(pilot, world)?;
        let (board, up) = self.resting_mill(world, suit.up)?;
        let forward = self.low_mount(world, jet, &board, up)?;
        let (root, _) = world.connection_pose(self.clamp)?;
        if !self.clamped(world, jet)
            || !world.joints_on(jet.body()).eq([self.clamp])
            || forward.dot(right(up)) * facing <= 0.
            || suit.motion.position.distance_to(root) > REACH
        {
            return None;
        }
        pilot.grip_point(world, solid(self.timber), facing)?;
        Some(root)
    }

    /// Release a horizontally mounted mill motor from its real clamp joint so
    /// the salvaged thruster can be reused on a rocket launch cradle.
    pub fn unmount_low(
        self,
        pilot: &mut SpacelingAssembly,
        world: &mut PhysicsWorld,
        jet: &Thruster,
        facing: f32,
    ) -> bool {
        self.low_unclamping_point(pilot, world, jet, facing)
            .is_some()
            && world.remove_connection(self.clamp)
    }

    // The pin disables contacts between its two bodies. Check the
    // board against the actual surface until the pin comes out.
    fn pinned_board(self, world: &PhysicsWorld, up: Vec2) -> Option<(Board, Vec2)> {
        let (_, angle) = world.connection_pose(self.foot)?;
        let raw = Vec2::from_radians(angle);
        let axis = if (raw - up).length_squared() < 1e-10 {
            up
        } else {
            raw
        };
        if !self.anchored(world) || axis.dot(up) <= 0.99 {
            return None;
        }
        let board = Board::level(world, self.timber, axis)?;
        let surface = world.collider_body(self.support)?;
        let base = board.center - axis * board.half_height;
        // An anchored pair no longer reports solver contacts. Check the
        // current floor at the block, even when the reference face ends.
        let at = self.peg().surface_point(world, base, axis)?;
        let speed = world.velocity_at_point(self.timber.body, at)?
            - world.velocity_at_point(surface, at)?;
        let spin = world.motion(self.timber.body)?.angular_velocity
            - world.motion(surface)?.angular_velocity;
        if speed.length() > 0.12 || spin.abs() > MAX_BEARING_SPIN {
            return None;
        }
        Some((board, axis))
    }

    pub(super) fn resting_mill(self, world: &PhysicsWorld, up: Vec2) -> Option<(Board, Vec2)> {
        // Any steady bearing can carry the mill over a seam. Measure
        // the end clamp in the timber's own frame on every pass.
        self.peg().bearings(world, up).next()?;
        Board::face(world, self.timber, up)
    }

    /// Approach the nozzle in the deck's frame, even when the pilot
    /// is still in the air several metres around a curved surface.
    pub(in crate::spaceling) fn mill_ground(
        self,
        world: &PhysicsWorld,
        up: Vec2,
    ) -> Option<(Vec2, Vec2)> {
        if let Some((board, normal, face)) = self
            .peg()
            .bearings(world, up)
            .min_by(|(_, _, a), (_, _, b)| a.cmp(b))
            && let Some((ground, _)) = world.nearest_boundary_point(face, board.center)
        {
            return Some((ground, normal));
        }
        let (board, normal) = Board::face(world, self.timber, up)?;
        Some((board.center - normal * board.half_height, normal))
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
        let (board, up) = self.pinned_board(world, suit.up)?;
        let pose = world.motion(jet.body())?;
        let axis = Vec2::from_radians(pose.angle);
        let forward = right(up) * facing.signum();
        let root = pose.position + axis * thruster::HALF.x;
        let seat = board.seat(forward, up);
        if !world.joints_on(self.timber.body).eq([self.foot])
            || world.joints_on(jet.body()).next().is_some()
            || board.half_height < thruster::HALF.y
            || axis.dot(forward) < 0.999
            || root.distance_to(seat) > GAP
            || root.distance_to(suit.motion.position) > REACH
            || !world.surface_contacts(jet.collider()).any(|c| {
                world.collider_body(c.collider) == world.collider_body(self.support)
                    && Board::bears(&c, up, Board::max_sink(world))
            })
        {
            return None;
        }
        Self::face_clamp(
            self.timber,
            world,
            jet,
            root,
            forward,
            right(axis) * thruster::HALF.y,
            Beam::new(0.10, thruster::HALF.y, thruster::HALF.x),
        )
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
        let (board, up) = self.pinned_board(world, suit.up)?;
        pilot.grip_point(world, solid(self.timber), facing)?;
        let head = self.peg_head(world)?;
        ((board.center - head).dot(right(up)) * facing.signum() > 0.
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
    plank: Option<LooseWood>,
    surface: BodyId,
    origin: Vec2,
    forward: Vec2,
    up: Vec2,
    half: Vec2,
}

/// Leave room for the powered stroke and for braking by ground friction.
pub const RUNOUT: f32 = 2.;

impl TestStand {
    /// Survey before refitting and again before pulling the peg. Sawing
    /// leaves the overall height unchanged. The operator may be at the
    /// front peg now and must retreat before firing.
    pub fn sled_path_clear(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        jet: &Thruster,
    ) -> bool {
        let Some(suit) = self.operator(pilot, world) else {
            return false;
        };
        let (Some(pose), Some(half), Some(motor)) = (
            world.motion(self.timber.body),
            world.centered_box(self.timber.body),
            world.motion(jet.body()),
        ) else {
            return false;
        };
        // The peg can still be flexing after the proof burn. Survey
        // the whole tilted box now. Mounting and launching separately
        // require the timber to have settled level.
        let across = right(suit.up);
        let axis = Vec2::from_radians(pose.angle);
        let c = axis.dot(across).abs();
        let s = axis.dot(suit.up).abs();
        let board = Board {
            center: pose.position,
            half_width: half.x * c + half.y * s,
            half_height: half.x * s + half.y * c,
        };
        let side = (pose.position - motor.position).dot(across).signum();
        self.secured(world, jet)
            && board.runway_clear(
                world,
                self.support,
                across * side,
                suit.up,
                RUNOUT,
                &[
                    self.timber.body.entity,
                    jet.body().entity,
                    pilot.body().entity,
                ],
            )
    }

    /// Arm a horizontal run from rest. This never fires the motor.
    pub fn launch(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        jet: &Thruster,
        plank: Option<LooseWood>,
    ) -> Option<SledRun> {
        // A loose plank can still slide or spin on a stationary deck.
        // Only the start needs a settled load. Later pulses allow motion.
        let run = match plank {
            Some(load) => self.staged(pilot, world, jet, load)?,
            None => self.sled(pilot, world, jet, None)?,
        };
        run.clearance(pilot, world, jet)?;
        Some(run)
    }

    /// Survey a stationary load for pickup. Neither a runway nor a
    /// clear exhaust is needed to lift by hand. Firing still checks both.
    pub fn staged(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        jet: &Thruster,
        plank: LooseWood,
    ) -> Option<SledRun> {
        let run = self.sled(pilot, world, jet, Some(plank))?;
        run.at_start(world, jet).then_some(run)
    }

    /// The saw, sled and floor peg all need the same end mount. A
    /// standing test rig that toppled over still has a side clamp.
    pub(super) fn low_mount(
        self,
        world: &PhysicsWorld,
        jet: &Thruster,
        board: &Board,
        up: Vec2,
    ) -> Option<Vec2> {
        let axis = Vec2::from_radians(world.motion(jet.body())?.angle);
        let across = right(up);
        let forward = across * axis.dot(across).signum();
        let (root, angle) = world.connection_pose(self.clamp)?;
        (self.clamped(world, jet)
            && world.joints_on(jet.body()).eq([self.clamp])
            && axis.dot(forward) >= 0.995
            && Vec2::from_radians(angle).dot(forward) <= -0.995
            && root.distance_to(board.seat(forward, up)) <= GAP)
            .then_some(forward)
    }

    /// Feet at the bare end of the resting block, with the peg in
    /// reach. Survey before landing, then check the actual hand again.
    pub fn mill_stance(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        jet: &Thruster,
    ) -> Option<Vec2> {
        let up = pilot.snapshot(world)?.up;
        let (board, up) = if self.anchored(world) {
            self.pinned_board(world, up)?
        } else {
            self.resting_mill(world, up)?
        };
        let forward = self.low_mount(world, jet, &board, up)?;
        Some(board.center - up * board.half_height + forward * (board.half_width + 0.31))
    }

    fn sled(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        jet: &Thruster,
        plank: Option<LooseWood>,
    ) -> Option<SledRun> {
        let suit = self.operator(pilot, world)?;
        let board = Board::resting(world, self.timber, self.support, suit.up)?;
        let surface = world.collider_body(self.support)?;
        let forward = self.low_mount(world, jet, &board, suit.up)?;
        Some(SledRun {
            rig: self,
            engine: jet.body(),
            plank,
            surface,
            origin: world.world_point_to_body(surface, board.center)?,
            forward: world.world_vector_to_body(surface, forward)?,
            up: world.world_vector_to_body(surface, suit.up)?,
            half: Vec2::new(board.half_width, board.half_height),
        })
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

    /// A loose plank has to ride on this deck, in the same pose it
    /// can be collected in. Keep checking after the last pulse too.
    pub fn load_sample(self, world: &PhysicsWorld) -> Option<NavigationSample> {
        let plank = self.plank?;
        let up = world.body_vector_to_world(self.surface, self.up)?;
        let forward = world.body_vector_to_world(self.surface, self.forward)?;
        let board = Board::level(world, plank, up)?;
        let deck = world.motion(self.rig.timber.body)?;
        let offset = board.center - deck.position;
        if world.joints_on(plank.body).next().is_some()
            || board.half_width > self.half.x + GAP
            || (2. * board.half_height - PLANK_THICKNESS).abs() > GAP
            || offset.dot(forward).abs() > 0.05
            || (offset.dot(up) - (self.half.y + board.half_height)).abs() > GAP
            || !world.surface_contacts(solid(plank)).any(|c| {
                c.collider == solid(self.rig.timber)
                    && c.normal.dot(up) > 0.99
                    && c.separation.abs() <= GAP
            })
        {
            return None;
        }
        let pose = world.motion(plank.body)?;
        Some(NavigationSample {
            position: pose.position,
            velocity: pose.linear_velocity,
            spin: pose.angular_velocity,
            grounded: true,
            balanced: true,
            facing: None,
        })
    }

    /// Choose the nearer stop, closing the valve now or after one more
    /// pulse. Recalculate from the plank's actual motion each step.
    /// The mark moves with the bank. Supply local gravity at the sled,
    /// including when a planet applies its own attraction to each body.
    pub fn should_coast(
        self,
        world: &PhysicsWorld,
        target: Vec2,
        gravity: Vec2,
        dt: f32,
    ) -> Option<bool> {
        if !target.x.is_finite() || !target.y.is_finite() || !dt.is_finite() || dt <= 0. {
            return None;
        }
        let plank = self.load_sample(world)?;
        let forward = world.body_vector_to_world(self.surface, self.forward)?;
        let up = world.body_vector_to_world(self.surface, self.up)?;
        let surface_speed = world.velocity_at_point(self.surface, plank.position)?;
        let speed = (plank.velocity - surface_speed).dot(forward).max(0.);
        let friction = 0.5
            * (world.collider_friction(solid(self.rig.timber))?
                + world.collider_friction(self.rig.support)?);
        let braking = -gravity.dot(up) * friction - gravity.dot(forward);
        if !braking.is_finite() || braking <= 0. {
            return None;
        }
        let mut mass = 0.;
        let mut drag = 0.;
        for id in [self.rig.timber.body, self.plank?.body, self.engine] {
            let m = world.body_mass(id)?;
            mass += m;
            drag += m * world.damping(id)?.0;
        }
        // Linear damping acts in world space. For constant deceleration
        // the distance-weighted mean speed is two thirds of entry speed.
        let bank = surface_speed.dot(forward);
        let slow = |v| braking + (bank + v) * drag / mass;
        let coast = |v| v * v / (2. * slow(v * (2. / 3.)));
        if mass <= 0. || slow(0.) <= 0. {
            return None;
        }
        let next = (speed + (thruster::THRUST / mass - slow(speed)) * dt).max(0.);
        let further = 0.5 * (speed + next) * dt + coast(next);
        let remaining = (target - plank.position).dot(forward);
        if remaining <= 0. {
            return Some(true);
        }
        if remaining > 0.5 * (coast(speed) + further) {
            return Some(false);
        }
        // The loose load can slide ahead as the sled stops. The deck
        // also has to clear its starting footprint. Allow half a tick
        // of uncertainty in the predicted stopping point.
        let (travel, deck_speed) = self.motion(world)?;
        let v = deck_speed.max(0.);
        Some(travel + coast(v) >= 2. * self.half.x + 0.5 * dt * v)
    }

    /// Neither an extra joint nor a replacement for a lost motor
    /// belongs to this run.
    fn intact(self, world: &PhysicsWorld, jet: &Thruster) -> bool {
        jet.body() == self.engine
            && world.collider_body(self.rig.support) == Some(self.surface)
            && world.joints_on(self.rig.timber.body).eq([self.rig.clamp])
            && world.joints_on(self.engine).eq([self.rig.clamp])
    }

    /// A stationary pickup or a postponed launch still needs the same
    /// load resting at its original location relative to the bank.
    pub fn at_start(self, world: &PhysicsWorld, jet: &Thruster) -> bool {
        self.plank.is_some()
            && self.motion(world).is_some_and(|(x, _)| x.abs() < GAP)
            && self.settled(world, jet)
    }

    /// A powered delivery has to clear the starting footprint.
    pub fn parked(self, world: &PhysicsWorld, jet: &Thruster) -> bool {
        self.motion(world)
            .is_some_and(|(x, _)| x >= 2. * self.half.x)
            && self.settled(world, jet)
    }

    fn settled(self, world: &PhysicsWorld, jet: &Thruster) -> bool {
        let Some(up) = world.body_vector_to_world(self.surface, self.up) else {
            return false;
        };
        let Some(forward) = world.body_vector_to_world(self.surface, self.forward) else {
            return false;
        };
        if self.plank.is_some() {
            let Some(load) = self.load_sample(world) else {
                return false;
            };
            let Some(ground) = world.velocity_at_point(self.surface, load.position) else {
                return false;
            };
            if load.velocity.distance_to(ground) > 0.05
                || world
                    .motion(self.surface)
                    .is_none_or(|s| (load.spin - s.angular_velocity).abs() > MAX_BEARING_SPIN)
            {
                return false;
            }
        }
        self.intact(world, jet)
            && self.rig.clamped(world, jet)
            && world
                .motion(self.engine)
                .is_some_and(|p| Vec2::from_radians(p.angle).dot(forward) > 0.995)
            && self.motion(world).is_some_and(|(_, v)| v.abs() < 0.05)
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
        self.check_runway(pilot, world, forward, suit.up)
    }

    /// Survey the loaded sled's braking lane before returning to the
    /// controls. Launch and each pulse still require a safe operator.
    pub fn runway_clear(self, pilot: &SpacelingAssembly, world: &PhysicsWorld) -> bool {
        let Some(forward) = world.body_vector_to_world(self.surface, self.forward) else {
            return false;
        };
        let Some(up) = world.body_vector_to_world(self.surface, self.up) else {
            return false;
        };
        self.check_runway(pilot, world, forward, up).is_some()
    }

    fn check_runway(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        forward: Vec2,
        up: Vec2,
    ) -> Option<()> {
        let center = world.motion(self.rig.timber.body)?.position;
        let start = world.body_point_to_world(self.surface, self.origin)?;
        let travel = (center - start).dot(forward);
        let deck = self.rig.timber.body.entity;
        let motor = self.engine.entity;
        let operator = pilot.body().entity;
        let (load, except): (f32, &[_]) = if let Some(plank) = self.plank {
            self.load_sample(world)?;
            (PLANK_THICKNESS, &[deck, motor, operator, plank.body.entity])
        } else {
            (0., &[deck, motor, operator])
        };
        let room = (RUNOUT - travel).max(0.5);
        let loaded = Board {
            center: center + up * (load * 0.5),
            half_width: self.half.x,
            half_height: self.half.y + load * 0.5,
        };
        loaded
            .runway_clear(world, self.rig.support, forward, up, room, except)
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
