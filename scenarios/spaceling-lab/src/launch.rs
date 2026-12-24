//! A loading table and a stop on the two sides of a deep exhaust trench.
use super::*;
use engine_rapier::{
    spaceling::{
        joinery::{LaunchCradle, TimberPeg, VerticalFlight},
        shelter::build::FLOORBOARD_HALF,
    },
    thruster::{self, Thruster},
    world::{
        BodyId, BodyKind, BodyMotion, BodyRole, BodySpec, ColliderRole, ColliderSpec, JointId,
        JointRole,
    },
};

pub(super) const START: Vec2 = Vec2::new(0.92, 0.45);
const SEAT: f32 = 0.14;
const VENT: f32 = 0.11;
const TABLE: f32 = SEAT + 2. * thruster::HALF.x;
const SLOT: f32 = thruster::HALF.y + 0.002;
const STOP: f32 = 0.25;

// (left, right, bottom, top). Only the two outer centimetres of the
// bell can bear on rock without restricting the exhaust.
pub(super) const ROCK: [(f32, f32, f32, f32); 6] = [
    (-12., -0.30, -2., 0.),
    (0.30, 12., -2., 0.),
    (-0.495, -VENT, 0., SEAT),
    (VENT, 0.58, 0., SEAT),
    (SLOT, STOP, SEAT, TABLE - 0.003),
    (-12., 12., -2.5, -2.),
];

const STOCK: [wood::Sample; 3] = [
    wood::Sample {
        half: Vec2::new(0.151, thruster::HALF.x),
        ..wood::Sample::log(3, "Table", -SLOT - 0.151)
    },
    wood::Sample {
        half: Vec2::new(0.16, 0.25),
        ..wood::Sample::log(4, "Stop", STOP + 0.16)
    },
    wood::Sample {
        half: FLOORBOARD_HALF,
        ..wood::Sample::log(5, "Nose board", -0.38)
    },
];

pub(super) struct Course {
    pub cradle: LaunchCradle,
    pub jet: Thruster,
    pub flight: Option<VerticalFlight>,
    pub burning: bool,
    pub demo: bool,
    origin: f32,
    pub apogee: f32,
}

impl Course {
    pub fn new(world: &mut PhysicsWorld, demo: bool) -> Self {
        assert!(world.set_gravity(shelter::GRAVITY));
        let face = |i| ColliderId::new(PLANET_ID, ColliderRole::PRIMARY, i);
        let rock = ROCK
            .into_iter()
            .enumerate()
            .map(|(i, (l, r, b, t))| {
                let mut c = ColliderSpec::cuboid(face(i as u16), (r - l) * 0.5, (t - b) * 0.5);
                c.local_position = Vec2::new((l + r) * 0.5, (b + t) * 0.5);
                c
            })
            .collect::<Vec<_>>();
        assert!(world.insert_body(
            BodyId::new(PLANET_ID, BodyRole::PRIMARY),
            BodySpec {
                kind: BodyKind::Fixed,
                ..Default::default()
            },
            &rock
        ));
        for (i, piece) in STOCK.into_iter().enumerate() {
            let (angle, y) = if i == 2 {
                (std::f32::consts::FRAC_PI_2, TABLE + piece.half.x)
            } else {
                (0., SEAT + piece.half.y)
            };
            piece.place(
                world,
                BodySpec {
                    position: Vec2::new(piece.along_surface, y),
                    angle,
                    ccd_enabled: true,
                    ..Default::default()
                },
            );
        }
        let jet = Thruster::insert(
            world,
            PhysicsId::new(6),
            BodyMotion {
                position: Vec2::Y * (SEAT + thruster::HALF.x),
                angle: std::f32::consts::FRAC_PI_2,
                linear_velocity: Vec2::ZERO,
                angular_velocity: 0.,
            },
        )
        .unwrap();
        let cradle = LaunchCradle {
            guides: [0, 1].map(|i| TimberPeg {
                timber: STOCK[i].timber(),
                support: face(2 + i as u16),
                foot: JointId::new(STOCK[i].body.entity, JointRole::PRIMARY),
            }),
            board: STOCK[2].timber(),
            restraint: JointId::new(STOCK[2].body.entity, JointRole::PRIMARY),
            clamp: JointId::new(jet.body().entity, JointRole::PRIMARY),
        };
        Self {
            cradle,
            jet,
            flight: None,
            burning: false,
            demo,
            origin: SEAT + thruster::HALF.x,
            apogee: 0.,
        }
    }

    pub fn stock(&self) -> &'static [wood::Sample] {
        &STOCK
    }

    pub fn valve(
        &mut self,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        held: bool,
        dt: f32,
    ) {
        self.burning = if !held {
            false
        } else if let Some(flight) = &self.flight {
            // The valve can cut a flight short. No second ignition in the air.
            self.burning && flight.fire(world, &mut self.jet, dt) > 0.
        } else if self.cradle.restrained(world) {
            self.cradle.proof_fire(pilot, world, &mut self.jet, dt) > 0.
        } else {
            self.flight = self.cradle.ignite(pilot, world, &mut self.jet, dt);
            if self.flight.is_some() {
                self.origin = world.motion(self.jet.body()).unwrap().position.y;
            }
            self.flight.is_some()
        };
    }

    pub fn height(&self, world: &PhysicsWorld) -> f32 {
        world.motion(self.jet.body()).unwrap().position.y - self.origin
    }
}

// A repeatable 60 Hz demonstration from the starting layout. Only the
// pilot's walk input uses positional feedback. A missed fit stays missed.
pub(super) fn demonstration(tick: u64, pilot_x: f32) -> SpacelingLabAction {
    let walk = |to: f32, limit: f32| ((to - pilot_x) * 1.8).clamp(-limit, limit);
    let mut action = SpacelingLabAction::default();
    match tick {
        // Peg the stop, jump the vent and approach the loading table.
        32..92 => action.fasten_held = true,
        92..101 => {
            action.walk = -0.4;
            action.jump_held = true;
        }
        101..193 => action.walk = walk(-1.32, 0.65),
        193..260 => action.walk = walk(-0.825, 0.22),
        // Peg the table, grip the near end and feed the plate across.
        265..325 => action.fasten_held = true,
        325 | 406 => action.grip_held = true,
        326..406 => action.walk = walk(-0.645, 0.16),
        // Let the stock settle before clamping and backing away.
        547..607 => action.fasten_held = true,
        607..707 => action.walk = walk(-2.65, 0.65),
        717..777 => action.shove_held = true,
        _ => {}
    }
    action
}

#[cfg(test)]
mod tests;
