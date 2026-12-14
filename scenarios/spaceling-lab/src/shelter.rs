//! A fallen bough on a rock bank. Two recessed gauges catch the water that
//! actually reaches the ground. The spaceling leaves both gauges exposed:
//! its own body cannot earn a dry reading by standing on one.
use super::*;
use engine_core::rng::{SpacewarsRng, random_range_f32, seeded_rng};
use engine_material::{Beam, Connection};
use engine_rapier::world::{
    BodyId, BodyKind, BodyRole, BodySpec, ColliderRole, ColliderSpec, CollisionGroups,
    ConnectionSpec, JointId, JointRole,
};
use engine_water::{Boundary, Parcel, PoolSpec, SolidBox, WaterConfig, WaterWorld};

mod builder;
pub(super) use builder::Builder;

pub(super) const GRAVITY: Vec2 = Vec2::new(0., -engine_rapier::SURFACE_GRAVITY);
pub(super) const HEIGHT: f32 = 1.2;
pub(super) const START: Vec2 = Vec2::new(-2.55, HEIGHT + 0.48);
pub(super) const WALL: f32 = 6.8;
pub(super) const CEILING: f32 = 12.;
pub(super) const GAUGES: [f32; 2] = [0.0, 2.4];
pub(super) const WIDTH: f32 = 0.4;
pub(super) const CYCLE: u64 = 10 * FIXED_HZ as u64;
pub(super) const SHOWER: u64 = 7 * FIXED_HZ as u64;
const STEP: f64 = 1.0 / FIXED_HZ as f64;
const DROPS: u64 = 3;
const TOTAL: u64 = DROPS * SHOWER;
pub(super) const HINGE: JointId = JointId::new(BOUGH[1].body.entity, JointRole::new(1));
const VOLUME: f64 = 1e-6; // One milliliter in cubic meters.
const JOINT_X: f32 = -1.1;
const BANK: Vec2 = Vec2::new(3.5, HEIGHT / 2.);
const BANK_CENTER: Vec2 = Vec2::new(-BANK.x, BANK.y);

// Two bare, size-one segments from the same stock as the planet's log.
// Their only joint is the wood hinge between them.
pub(super) const BOUGH: [wood::Sample; 2] = [
    wood::Sample::log(5, "Bough", JOINT_X - 0.5),
    wood::Sample::log(6, "Bough", JOINT_X + 0.5),
];

pub(super) struct Trial {
    rain: SpacewarsRng,
    pub water: WaterWorld,
    pub contact_ticks: u64,
    pub hit: bool,
}

impl Trial {
    pub fn new(physics: &mut PhysicsWorld) -> Self {
        assert!(physics.set_gravity(GRAVITY));
        let part = |id, center, half: Vec2| {
            let mut spec = ColliderSpec::cuboid(
                ColliderId::new(PLANET_ID, ColliderRole::PRIMARY, id),
                half.x,
                half.y,
            );
            spec.local_position = center;
            spec
        };
        // A shove on the way up from a jump clears six meters. Enclose
        // the rig above the rain source so repeated shoves can't eject
        // the pilot or the wood over either wall.
        let wall = Vec2::new(0.2, CEILING * 0.5);
        let terrain = [
            part(0, Vec2::new(0., -0.5), Vec2::new(7., 0.5)),
            part(1, BANK_CENTER, BANK),
            part(2, Vec2::new(-WALL - wall.x, wall.y), wall),
            part(3, Vec2::new(WALL + wall.x, wall.y), wall),
            part(4, Vec2::new(0., CEILING + 0.2), Vec2::new(WALL, 0.2)),
        ];
        assert!(physics.insert_body(
            BodyId::new(PLANET_ID, BodyRole::PRIMARY),
            BodySpec {
                kind: BodyKind::Fixed,
                ..Default::default()
            },
            &terrain
        ));
        for sample in BOUGH {
            sample.place(
                physics,
                BodySpec {
                    position: Vec2::new(sample.along_surface, HEIGHT + sample.half.y),
                    angular_damping: engine_rapier::tree::DRAG,
                    linear_damping: engine_rapier::tree::DRAG,
                    ccd_enabled: true,
                    ..Default::default()
                },
            );
        }
        let half = BOUGH[0].half;
        physics
            .insert_connection(
                HINGE,
                ConnectionSpec {
                    root_body: BOUGH[0].body,
                    body: BOUGH[1].body,
                    root: Vec2::new(JOINT_X, HEIGHT + half.y),
                    axis: Vec2::new(1., 0.),
                    connection: Connection::new(
                        engine_material::WOOD,
                        Beam::new(half.y * 2., half.y * 2., half.x * 2.),
                    )
                    .unwrap(),
                    bends: true,
                },
            )
            .unwrap();

        let gauges = GAUGES.map(|left| PoolSpec {
            left: left.into(),
            column_width: WIDTH.into(),
            bed: vec![-0.015],
            boundaries: [Boundary::Closed; 2],
        });
        let water = WaterWorld::new(
            WaterConfig {
                gravity: engine_rapier::SURFACE_GRAVITY.into(),
                exit_y: -0.03,
                // Even if every drop gets trapped, one shower always fits.
                max_parcels: TOTAL as usize,
                ..Default::default()
            },
            gauges.into(),
        )
        .unwrap();
        Self {
            rain: seeded_rng(0),
            water,
            contact_ticks: 0,
            hit: false,
        }
    }

    pub fn catches(&self) -> [u32; 2] {
        std::array::from_fn(|i| {
            (self.water.pools()[i].columns().next().unwrap().volume / VOLUME).round() as u32
        })
    }

    // A fallen roof can keep water out of the tray while also making the
    // space unusable. Test headroom separately with the standing suit.
    pub fn clear(&self, physics: &PhysicsWorld) -> bool {
        let suit = SpacelingSpec::default();
        physics.capsule_is_clear_except(
            Vec2::new(WIDTH * 0.5, suit.half_height() + 0.005),
            0.,
            suit.half_segment,
            suit.radius,
            CollisionGroups::ALL,
            Some(SPACELING_ID),
        )
    }

    pub fn step(
        &mut self,
        physics: &PhysicsWorld,
        tick: u64,
        suit: SpacelingSpec,
        pilot: engine_rapier::world::BodyMotion,
    ) {
        let phase = tick % CYCLE;
        // Empty the gauges and clear any trapped droplets between trials.
        if phase == 0 && tick > 0 {
            self.rain = seeded_rng(0);
            self.water.reclaim();
            self.contact_ticks = 0;
        }
        let [a, b] = BOUGH.map(|piece| {
            let m = physics.motion(piece.body).unwrap();
            SolidBox::new(m.position, piece.half, m.angle).unwrap()
        });
        self.water
            .set_solid_boxes(&[SolidBox::new(BANK_CENTER, BANK, 0.).unwrap(), a, b])
            .unwrap();
        if phase < SHOWER {
            // Repeat the same storm over both gauges. A light breeze
            // carries drops along the rock and wood and off their edges.
            for _ in 0..DROPS {
                let x = random_range_f32(&mut self.rain, -1.2, 4.8);
                let speed = random_range_f32(&mut self.rain, 4.0, 6.0);
                self.water
                    .add_falling(Parcel {
                        position: Vec2::new(x, 4.05),
                        velocity: Vec2::new(0.65, -speed),
                        volume: VOLUME,
                        duration: STEP,
                        horizontal_bounds: None,
                    })
                    .unwrap();
            }
        }
        self.water.step(STEP).unwrap();

        // Sample the physical capsule after both steps. Water keeps moving
        // through the suit so the ground gauges work even while occupied.
        let axis = Vec2::Y.rotate_radians(pilot.angle) * suit.half_segment;
        self.hit = self.water.parcels().iter().any(|drop| {
            let nearest = Vec2::closest_point_on_segment(
                drop.position,
                pilot.position - axis,
                pilot.position + axis,
            );
            (drop.position - nearest).length_squared() <= suit.radius * suit.radius
        });
        self.contact_ticks += u64::from(self.hit);
    }
}

#[cfg(test)]
mod tests;
