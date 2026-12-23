//! The same cold motor sled that the Clock visitor uses for freight.
//! Successive passes leave the original body on top and a new deck below.
use super::*;
use engine_rapier::{
    spaceling::{
        SpacelingAssembly,
        joinery::{PlankCut, TestStand},
        shelter::mill::RoofMill,
    },
    thruster::{self, Thruster},
    world::BodyMotion,
};

const BENCH: f32 = POST - 5.35;
pub(in crate::shelter) const OPERATOR: Vec2 = Vec2::new(BENCH + 0.82, 0.45);
pub(in crate::shelter) const STARTING_STOCK: [wood::Sample; 4] =
    [RAISED[0], RAISED[1], block(8, "Sled", BENCH), RAISED[3]];

// First board goes farthest toward the wall. Grip the last one for the lift.
pub(super) const PLANKS: [wood::Sample; 3] = [
    plank(8, "Back plank"),
    plank(4, "Middle plank"),
    plank(9, "Eave plank"),
];
const DECK: wood::Sample = block(10, "Sled", BENCH);

const fn plank(id: u64, name: &'static str) -> wood::Sample {
    wood::Sample {
        half: FLOORBOARD_HALF,
        ..wood::Sample::log(id, name, BENCH)
    }
}

pub(in crate::shelter) fn insert(physics: &mut PhysicsWorld) -> RoofMill {
    let timber = STARTING_STOCK[2].timber();
    let root = Vec2::new(BENCH + timber.half.x, thruster::HALF.y);
    let jet = Thruster::insert(
        physics,
        PhysicsId::new(11),
        BodyMotion {
            position: root + Vec2::X * thruster::HALF.x,
            angle: std::f32::consts::PI,
            linear_velocity: Vec2::ZERO,
            angular_velocity: 0.,
        },
    )
    .unwrap();
    let stand = TestStand {
        timber,
        support: ColliderId::new(PLANET_ID, ColliderRole::PRIMARY, 0),
        foot: JointId::new(timber.body.entity, JointRole::PRIMARY),
        clamp: JointId::new(jet.body().entity, JointRole::PRIMARY),
    };
    physics
        .insert_connection(
            stand.clamp,
            ConnectionSpec {
                root_body: timber.body,
                body: jet.body(),
                root,
                axis: Vec2::X,
                connection: Connection::new(
                    engine_material::WOOD,
                    Beam::new(0.10, thruster::HALF.y, thruster::HALF.x),
                )
                .unwrap(),
                bends: false,
            },
        )
        .unwrap();
    RoofMill::new(stand, jet)
}

impl Trial {
    pub(crate) fn cut(&mut self, pilot: &SpacelingAssembly, world: &mut PhysicsWorld, facing: f32) {
        let mill = self.mill.as_mut().unwrap();
        let pass = mill.planks.len();
        let next = PLANKS.get(pass + 1).unwrap_or(&DECK);
        let Some(board) =
            mill.stand
                .saw_plank(pilot, world, &mill.jet, facing, PlankCut::Floor, next.body)
        else {
            return;
        };
        mill.planks.push(board);
        let top = self
            .samples
            .iter_mut()
            .find(|s| s.body == board.body)
            .unwrap();
        top.name = PLANKS[pass].name;
        top.half = board.half;
        self.samples.push(wood::Sample {
            body: mill.stand.timber.body,
            half: mill.stand.timber.half,
            ..DECK
        });
    }
}
