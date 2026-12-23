//! Saw a plank from a grounded sled and carry it loose. The upper
//! part keeps its identity. The motor stays on the lower part.
use super::{Board, GAP, REACH, SpacelingAssembly, TestStand, right, solid};
use crate::{
    thruster::{self, Thruster},
    tree::LooseWood,
    world::{BodyId, BodySpec, ColliderSpec, PhysicsWorld},
};
use engine_core::Vec2;

/// Leave 30 cm beneath the cut in a half-meter block, enough for
/// the entire end of the jet and some wood above the mounting.
pub const PLANK_THICKNESS: f32 = 0.20;

/// Pick the stock for the job before putting the saw to the timber.
/// Both cuts keep the depth of the original block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlankCut {
    Tread,
    Floor,
}

impl PlankCut {
    pub const fn thickness(self) -> f32 {
        match self {
            Self::Tread => PLANK_THICKNESS,
            Self::Floor => 0.075,
        }
    }
}

impl TestStand {
    /// The saw enters from the nozzle end above the mounting. The
    /// floor peg passes through the cut and must come out first.
    pub fn sawing_point(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        jet: &Thruster,
        facing: f32,
        product: PlankCut,
    ) -> Option<Vec2> {
        let suit = self.operator(pilot, world)?;
        let board = Board::resting(world, self.timber, self.support, suit.up)?;
        let forward = right(suit.up) * facing.signum();
        let at = board.center - forward * board.half_width
            + suit.up * (board.half_height - product.thickness());
        let pose = world.motion(jet.body())?;
        let (clamp, angle) = world.connection_pose(self.clamp)?;
        if !self.clamped(world, jet)
            || !world.joints_on(self.timber.body).eq([self.clamp])
            || !world.joints_on(jet.body()).eq([self.clamp])
            || board.half_width > 0.25
            || 2. * board.half_height - product.thickness() < 2. * thruster::HALF.y + GAP
            || Vec2::from_radians(pose.angle).dot(forward) < 0.995
            || Vec2::from_radians(angle).dot(forward) > -0.995
            || clamp.distance_to(board.seat(forward, suit.up)) > GAP
            || at.distance_to(suit.motion.position) > REACH
        {
            return None;
        }
        pilot.grip_point(world, solid(self.timber), facing)?;
        Some(at)
    }

    /// Separate the existing timber at its current pose. Both pieces
    /// inherit the same velocity field and depth into the screen.
    /// Rebind the clamp before changing the upper body's frame.
    pub fn saw_plank(
        &mut self,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        jet: &Thruster,
        facing: f32,
        product: PlankCut,
        deck: BodyId,
    ) -> Option<LooseWood> {
        self.sawing_point(pilot, world, jet, facing, product)?;
        if world.contains_entity(deck.entity) {
            return None;
        }
        let wood = self.timber;
        let pose = world.motion(wood.body)?;
        let up = pilot.snapshot(world)?.up;
        // Cut parallel to the actual lower face, even after a quarter turn.
        let x = Vec2::from_radians(pose.angle);
        let local = if x.dot(up).abs() > 0.5 {
            Vec2::X
        } else {
            Vec2::Y
        };
        let normal = local.rotate_radians(pose.angle);
        let normal = normal * normal.dot(up).signum();
        let height = wood.half.dot(local);
        let cut = product.thickness() * 0.5;
        let bottom = pose.position - normal * cut;
        let top = pose.position + normal * (height - cut);
        let top_speed = world.velocity_at_point(wood.body, top)?;
        let mut plank = wood;
        plank.half -= local * (height - cut);
        let base = LooseWood {
            body: deck,
            half: wood.half - local * cut,
            rounded: false,
        };
        let (linear_damping, angular_damping) = world.damping(wood.body)?;
        let spec = BodySpec {
            position: bottom,
            angle: pose.angle,
            linear_velocity: world.velocity_at_point(wood.body, bottom)?,
            angular_velocity: pose.angular_velocity,
            linear_damping,
            angular_damping,
            ccd_enabled: true,
            additional_solver_iterations: world.raw.bodies[world.body_handle(wood.body)?]
                .additional_solver_iterations(),
            ..Default::default()
        };
        let mut shape = ColliderSpec::cuboid(solid(base), base.half.x, base.half.y);
        shape.density = world.body_mass(wood.body)? / (4. * wood.half.x * wood.half.y);
        shape.friction = world.collider_friction(solid(wood))?;
        if !world.insert_body(deck, spec, &[shape]) {
            return None;
        }
        if world.rebind_connection(self.clamp, deck).is_err() {
            world.remove_entity(deck.entity);
            return None;
        }
        assert!(world.set_cuboid(solid(wood), plank.half, Vec2::ZERO));
        assert!(world.refresh_mass_properties(wood.body));
        assert!(world.set_pose(wood.body, top, pose.angle, true));
        assert!(world.set_velocity(wood.body, top_speed, pose.angular_velocity, true));
        self.timber = base;
        Some(plank)
    }
}
