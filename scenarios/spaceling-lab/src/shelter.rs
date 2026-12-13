//! Loose timber on a rock bank. Two recessed gauges catch the water that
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
pub(super) const WALL: f32 = 6.8;
pub(super) const CEILING: f32 = 12.;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layout {
    Bough,
    Counterweight,
}

// The planet's 1.6 m branch and half of its 1 m log. Neither piece has
// a joint. The branch starts with its center 4 cm behind the lip.
const TIMBER: [wood::Sample; 2] = [
    wood::Sample {
        along_surface: -0.04,
        ..WOOD[1]
    },
    wood::Sample {
        name: "Half log",
        half: Vec2::new(0.25, 0.25),
        along_surface: -1.41,
        ..WOOD[2]
    },
];

// The top step is a loading shelf. The bottom step keeps the pilot far
// enough from the lip that an unweighted branch tips before it covers them.
pub(super) const SHELF: f32 = -1.08;
const SHELF_PART: u16 = 5;
pub(super) const RISE: f32 = 0.35;
pub(super) const TOE: f32 = 0.64;
pub(super) const TOE_HEIGHT: f32 = 0.60;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum LogSupport {
    Branch { combined_center: f32 },
    Braced,
}

impl Layout {
    pub(super) fn wood(self) -> &'static [wood::Sample; 2] {
        match self {
            Self::Bough => &BOUGH,
            Self::Counterweight => &TIMBER,
        }
    }

    pub(super) fn start(self) -> Vec2 {
        match self {
            Self::Bough => Vec2::new(-2.55, HEIGHT + 0.48),
            Self::Counterweight => Vec2::new(-2.06, HEIGHT + 0.48 + RISE),
        }
    }

    pub(super) fn foot(self) -> f32 {
        match self {
            Self::Bough => 0.,
            Self::Counterweight => TOE,
        }
    }

    pub(super) fn gauges(self) -> [f32; 2] {
        [self.foot(), 2.4]
    }
}

pub(super) struct Trial {
    pub layout: Layout,
    solids: Vec<SolidBox>,
    rain: SpacewarsRng,
    pub water: WaterWorld,
    pub contact_ticks: u64,
    pub hit: bool,
}

impl Trial {
    pub fn new(physics: &mut PhysicsWorld, layout: Layout) -> Self {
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
        let mut terrain = vec![
            part(0, Vec2::new(0., -0.5), Vec2::new(7., 0.5)),
            part(1, BANK_CENTER, BANK),
            part(2, Vec2::new(-WALL - wall.x, wall.y), wall),
            part(3, Vec2::new(WALL + wall.x, wall.y), wall),
            part(4, Vec2::new(0., CEILING + 0.2), Vec2::new(WALL, 0.2)),
        ];
        let mut solids = vec![SolidBox::new(BANK_CENTER, BANK, 0.).unwrap()];
        if layout == Layout::Counterweight {
            for (id, center, half) in [
                (
                    SHELF_PART,
                    Vec2::new((SHELF - 7.) / 2., HEIGHT + RISE / 2.),
                    Vec2::new((7. + SHELF) / 2., RISE / 2.),
                ),
                (
                    6,
                    Vec2::new(TOE / 2., TOE_HEIGHT / 2.),
                    Vec2::new(TOE / 2., TOE_HEIGHT / 2.),
                ),
            ] {
                terrain.push(part(id, center, half));
                solids.push(SolidBox::new(center, half, 0.).unwrap());
            }
        }
        assert!(physics.insert_body(
            BodyId::new(PLANET_ID, BodyRole::PRIMARY),
            BodySpec {
                kind: BodyKind::Fixed,
                ..Default::default()
            },
            &terrain
        ));
        for (i, sample) in layout.wood().iter().enumerate() {
            let raised = layout == Layout::Counterweight && i == 1;
            sample.place(
                physics,
                BodySpec {
                    position: Vec2::new(
                        sample.along_surface,
                        HEIGHT + sample.half.y + if raised { RISE } else { 0. },
                    ),
                    // A slow tip can otherwise go to sleep as the weight
                    // comes off, leaving an unsupported branch in midair.
                    can_sleep: layout == Layout::Bough,
                    angular_damping: engine_rapier::tree::DRAG,
                    linear_damping: engine_rapier::tree::DRAG,
                    ccd_enabled: true,
                    ..Default::default()
                },
            );
        }
        if layout == Layout::Bough {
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
        }

        let gauges = layout.gauges().map(|left| PoolSpec {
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
            layout,
            solids,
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

    // A short push can leave the log wedged between two corners. In
    // that case the branch carries only part of the log's weight.
    pub fn log_support(&self, physics: &PhysicsWorld) -> Option<LogSupport> {
        if self.layout != Layout::Counterweight {
            return None;
        }
        let [branch, block] = TIMBER.map(|part| part.body);
        let mut on_top = false;
        let mut against_branch = false;
        let mut against_shelf = false;
        let collider = ColliderId::new(block.entity, ColliderRole::PRIMARY, 0);
        for contact in physics.surface_contacts(collider) {
            if contact.separation >= 0.002 {
                continue;
            }
            let normal = contact.normal;
            if contact.collider.entity == SPACELING_ID {
                // The pilot's hip can hold the log up after release.
                return None;
            }
            if contact.collider.entity == PLANET_ID {
                if contact.collider.part != SHELF_PART || normal.x <= 0. || normal.y <= 0. {
                    return None;
                }
                against_shelf = true;
            } else if contact.collider.entity == branch.entity {
                on_top |= normal.y > 0.9;
                against_branch |= normal.x < 0. && normal.y > 0.;
            }
        }
        if against_shelf {
            return against_branch.then_some(LogSupport::Braced);
        }
        if !on_top {
            return None;
        }
        Some(LogSupport::Branch {
            combined_center: pair_center(
                physics,
                physics.motion(branch)?.position.x,
                physics.motion(block)?.position.x,
            ),
        })
    }

    // A fallen roof can keep water out of the tray while also making the
    // space unusable. Test headroom separately with the standing suit.
    pub fn clear(&self, physics: &PhysicsWorld) -> bool {
        let suit = SpacelingSpec::default();
        physics.capsule_is_clear_except(
            Vec2::new(self.layout.foot() + WIDTH * 0.5, suit.half_height() + 0.005),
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
        let rocks = self.solids.len();
        self.solids.extend(self.layout.wood().iter().map(|piece| {
            let m = physics.motion(piece.body).unwrap();
            SolidBox::new(m.position, piece.half, m.angle).unwrap()
        }));
        self.water.set_solid_boxes(&self.solids).unwrap();
        self.solids.truncate(rocks);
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

fn pair_center(physics: &PhysicsWorld, branch_x: f32, block_x: f32) -> f32 {
    let [a, b] = TIMBER.map(|piece| physics.body_mass(piece.body).unwrap());
    (a * branch_x + b * block_x) / (a + b)
}

#[cfg(test)]
mod tests;
