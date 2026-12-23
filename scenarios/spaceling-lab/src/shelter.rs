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
pub(crate) mod construction;
pub(crate) mod loft;
pub(super) use construction::Builder;

const BREEZE: f32 = 0.65;
const SLOWEST_DROP: f32 = 4.;
pub(super) const GRAVITY: Vec2 = Vec2::new(0., -engine_rapier::SURFACE_GRAVITY);
pub(super) const HEIGHT: f32 = 1.2;
pub(super) const WALL: f32 = 6.8;
const HALF_WIDTH: f32 = 7.; // The floor extends under both walls.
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
// The last search crosses a notch in the shelf. A loose section of trunk
// can roll into it and leave a surface the pilot can drag the log over.
pub(super) const NOTCH_LEFT: f32 = -2.80;
pub(super) const NOTCH_RIGHT: f32 = -1.85;
pub(super) const NOTCH_FLOOR: f32 = 0.75;
// Left edge, right edge and height of each extra block of rock.
pub(super) const NOTCH_ROCKS: [(f32, f32, f32); 2] = [
    (-HALF_WIDTH, NOTCH_LEFT, HEIGHT + RISE),
    (NOTCH_LEFT, NOTCH_RIGHT, NOTCH_FLOOR),
];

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
    Scavenge,
    OutOfSight,
    BlockedPath,
    Construction,
    Raised,
    Spliced,
    Loft,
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

// The same roof, with two loose pieces on the shelf. The section of
// trunk is cut from thicker stock. Both use the ordinary wood density.
const SCATTERED: [wood::Sample; 3] = [
    TIMBER[0],
    wood::Sample {
        along_surface: -5.90,
        half: Vec2::new(0.68, 0.55),
        name: "Trunk",
        ..TIMBER[1]
    },
    wood::Sample {
        along_surface: -2.46,
        body: BodyId::new(PhysicsId::new(7), BodyRole::PRIMARY),
        ..TIMBER[1]
    },
];

// Start beside the empty shelf with both pieces beyond the suit's view.
const DISTANT: [wood::Sample; 3] = [
    SCATTERED[0],
    SCATTERED[1],
    wood::Sample {
        along_surface: -4.25,
        ..SCATTERED[2]
    },
];

// The same half log, with a thicker offcut between the pilot and the lip.
// Both pieces start on solid rock. Nothing holds the offcut in the notch.
const BLOCKED: [wood::Sample; 3] = [
    TIMBER[0],
    wood::Sample {
        name: "Trunk",
        half: Vec2::new(0.40, 0.40),
        along_surface: -3.75,
        ..TIMBER[1]
    },
    wood::Sample {
        along_surface: -6.0,
        ..SCATTERED[2]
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
    pub(super) fn weighted(self) -> bool {
        !self.is_build() && self != Self::Bough
    }

    pub(super) fn wood(self) -> &'static [wood::Sample] {
        match self {
            Self::Bough => &BOUGH,
            Self::Counterweight => &TIMBER,
            Self::Scavenge => &SCATTERED,
            Self::OutOfSight => &DISTANT,
            Self::BlockedPath => &BLOCKED,
            Self::Construction => &construction::STOCK,
            Self::Raised => &construction::RAISED,
            Self::Spliced => &construction::mill::STARTING_STOCK,
            Self::Loft => &loft::STOCK,
        }
    }

    pub(super) fn start(self) -> Vec2 {
        match self {
            Self::Bough => Vec2::new(-2.55, HEIGHT + 0.48),
            Self::Counterweight => Vec2::new(-2.06, HEIGHT + 0.48 + RISE),
            Self::Scavenge => Vec2::new(-4.18, HEIGHT + 0.48 + RISE),
            Self::OutOfSight => Vec2::new(-1.73, HEIGHT + 0.48 + RISE),
            Self::BlockedPath => Vec2::new(-5.25, HEIGHT + 0.48 + RISE),
            Self::Construction | Self::Raised => construction::START,
            Self::Spliced => construction::mill::OPERATOR,
            Self::Loft => Vec2::new(5.72, 0.45),
        }
    }

    pub(super) fn foot(self) -> f32 {
        if self.weighted() { TOE } else { 0. }
    }

    pub(super) fn gauges(self) -> [f32; 2] {
        if self == Self::Loft {
            [loft::X - WIDTH * 0.5, 2.4]
        } else {
            [self.foot(), 2.4]
        }
    }
}

pub(super) struct Trial {
    pub layout: Layout,
    pub loft: Option<engine_rapier::spaceling::shelter::loft::Loft>,
    pub mill: Option<engine_rapier::spaceling::shelter::mill::RoofMill>,
    pub samples: Vec<wood::Sample>,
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
        let back = if layout == Layout::BlockedPath {
            NOTCH_RIGHT
        } else {
            -HALF_WIDTH
        };
        let bank = Vec2::new(-back / 2., HEIGHT / 2.);
        let bank_center = Vec2::new(-bank.x, bank.y);
        let mut terrain = vec![part(0, Vec2::new(0., -0.5), Vec2::new(HALF_WIDTH, 0.5))];
        let mut solids = Vec::new();
        if !layout.is_build() {
            terrain.push(part(1, bank_center, bank));
            solids.push(SolidBox::new(bank_center, bank, 0.).unwrap());
        }
        terrain.extend([
            part(2, Vec2::new(-WALL - wall.x, wall.y), wall),
            part(3, Vec2::new(WALL + wall.x, wall.y), wall),
            part(4, Vec2::new(0., CEILING + 0.2), Vec2::new(WALL, 0.2)),
        ]);
        if layout == Layout::BlockedPath {
            for (id, (left, right, top)) in (7..).zip(NOTCH_ROCKS) {
                let half = Vec2::new((right - left) / 2., top / 2.);
                let center = Vec2::new((left + right) / 2., half.y);
                terrain.push(part(id, center, half));
                solids.push(SolidBox::new(center, half, 0.).unwrap());
            }
        }
        if layout.weighted() {
            for (id, center, half) in [
                (
                    SHELF_PART,
                    Vec2::new((SHELF + back) / 2., HEIGHT + RISE / 2.),
                    Vec2::new((SHELF - back) / 2., RISE / 2.),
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
        if layout == Layout::Loft {
            loft::insert(physics);
        }
        let height = if layout.is_build() { 0. } else { HEIGHT };
        for (i, sample) in layout.wood().iter().enumerate() {
            let raised = layout.weighted() && i > 0;
            let turned = match layout {
                Layout::Raised => matches!(i, 0 | 3),
                Layout::Spliced => i != 1,
                Layout::Loft => true,
                _ => false,
            };
            let (angle, half_height) = if turned {
                (std::f32::consts::FRAC_PI_2, sample.half.x)
            } else {
                (0., sample.half.y)
            };
            sample.place(
                physics,
                BodySpec {
                    position: Vec2::new(
                        sample.along_surface,
                        height + half_height + if raised { RISE } else { 0. },
                    ),
                    angle,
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
            loft: None,
            mill: (layout == Layout::Spliced).then(|| construction::mill::insert(physics)),
            samples: layout.wood().to_vec(),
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
        self.supporting_weight(physics, None)
            .map(|(_, support)| support)
    }

    fn supporting_weight(
        &self,
        physics: &PhysicsWorld,
        selected: Option<u64>,
    ) -> Option<(BodyId, LogSupport)> {
        if !self.layout.weighted() {
            return None;
        }
        self.layout.wood()[1..]
            .iter()
            .map(|piece| piece.body)
            .filter(|id| selected.is_none_or(|object| object == id.entity.value()))
            .find_map(|body| Some((body, self.support_of(physics, body)?)))
    }

    fn balanced(&self, physics: &PhysicsWorld, selected: Option<u64>) -> bool {
        let Some((weight, support)) = self.supporting_weight(physics, selected) else {
            return false;
        };
        // A rejected piece can keep moving elsewhere on the bank. Only
        // require the two pieces that carry the roof to have settled.
        let still = [self.layout.wood()[0].body, weight].into_iter().all(|id| {
            let m = physics.motion(id).unwrap();
            m.linear_velocity.length() < 0.05 && m.angular_velocity.abs() < 0.05
        });
        still
            && match support {
                LogSupport::Branch { combined_center } => combined_center < 0.,
                LogSupport::Braced => true,
            }
    }

    fn support_of(&self, physics: &PhysicsWorld, block: BodyId) -> Option<LogSupport> {
        let branch = self.layout.wood()[0].body;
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
        let a = physics.body_mass(branch)?;
        let b = physics.body_mass(block)?;
        let combined_center = (a * physics.motion(branch)?.position.x
            + b * physics.motion(block)?.position.x)
            / (a + b);
        Some(LogSupport::Branch { combined_center })
    }

    // A fallen roof can keep water out of the tray while also making the
    // space unusable. Test headroom separately with the standing suit.
    pub fn clear(&self, physics: &PhysicsWorld) -> bool {
        let suit = SpacelingSpec::default();
        let x = self.layout.gauges()[0] + WIDTH * 0.5;
        if let Some(site) = self.loft {
            let deck = site.deck;
            let Some((_, high)) = physics.body_solid_bounds(if deck.anchored(physics) {
                deck.timber.body
            } else {
                BodyId::new(deck.support.entity, BodyRole::PRIMARY)
            }) else {
                return false;
            };
            return physics.capsule_is_clear_except(
                Vec2::new(x, high.y + suit.half_height() + 0.005),
                0.,
                suit.half_segment,
                suit.radius,
                CollisionGroups::ALL,
                Some(SPACELING_ID),
            );
        }
        let mut y = 0.;
        if let Some(board) = self.site().and_then(|site| site.floor)
            && board.anchored(physics)
        {
            let Some((left, right)) = physics.body_solid_bounds(board.timber.body) else {
                return false;
            };
            if !(left.x..=right.x).contains(&x) {
                return false;
            }
            y = right.y;
        }
        physics.capsule_is_clear_except(
            Vec2::new(x, y + suit.half_height() + 0.005),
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
        if let Some(mill) = &self.mill {
            let m = physics.motion(mill.jet.body()).unwrap();
            self.solids
                .push(SolidBox::new(m.position, engine_rapier::thruster::HALF, m.angle).unwrap());
        }
        self.solids.extend(self.samples.iter().map(|piece| {
            let m = physics.motion(piece.body).unwrap();
            SolidBox::new(m.position, piece.half, m.angle).unwrap()
        }));
        self.water.set_solid_boxes(&self.solids).unwrap();
        self.solids.truncate(rocks);
        if phase < SHOWER {
            // Repeat the same storm over both gauges. A light breeze
            // carries drops along the rock and wood and off their edges.
            let (left, top) = if self.layout == Layout::Loft {
                (-4.2, loft::CLOUD)
            } else {
                (-1.2, 4.05)
            };
            for _ in 0..DROPS {
                let x = random_range_f32(&mut self.rain, left, 4.8);
                let speed = random_range_f32(&mut self.rain, SLOWEST_DROP, 6.0);
                self.water
                    .add_falling(Parcel {
                        position: Vec2::new(x, top),
                        velocity: Vec2::new(BREEZE, -speed),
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
