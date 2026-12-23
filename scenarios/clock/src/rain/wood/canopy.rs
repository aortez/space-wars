//! Compare a pre-stacked canopy with an open site where the pilot
//! must bring the wood together, lift it and fit the joints.
use super::*;
use crate::{ClockReading, digits, layout::Layout, rain::physics::DT};
use engine_common::{ClockRainAmount, ClockTimeFormat};
use engine_rapier::{
    SURFACE_GRAVITY,
    buoyancy::{BuoyancyConfig, BuoyantBody},
    spaceling::{SpacelingAssembly, SpacelingControl, joinery::PLANK_THICKNESS},
    world::{BodyId, BodyKind, BodyRole, BodySpec, ColliderSpec, PhysicsId, PhysicsWorldConfig},
};
use engine_water::Parcel;
use std::f32::consts::FRAC_PI_2;

mod construction;

const GRAVITY: Vec2 = Vec2::new(0., -SURFACE_GRAVITY);
const INSIDE: f32 = 0.17;
const HALF: f32 = 0.25;
const DECK_THICKNESS: f32 = 0.125;
const FLOOR: PhysicsId = PhysicsId::new(1);
const WALL: PhysicsId = PhysicsId::new(2);
const PLANK: PhysicsId = PhysicsId::new(3);
const WEIGHT: PhysicsId = PhysicsId::new(4);
const PILOT: PhysicsId = PhysicsId::new(5);
const STEP: PhysicsId = PhysicsId::new(6);
const DECK: PhysicsId = PhysicsId::new(7);
const BASE: PhysicsId = PhysicsId::new(8);

enum Setup {
    Open,
    Plank,
    Roof,
    RoofAndFloor,
    Freestanding,
    Yard {
        design: construction::Design,
        wall_offset: f32,
    },
}

// All horizontal distances are from the inside edge of the left wall.
// The right bank is the pilot's starting point and way out.
struct Opening {
    wall: f32,
    gap: f32,
    step: f32,
    start: f32,
    stance: f32,
    release: f32,
}

const BANKS: Opening = Opening {
    wall: 1.10,
    gap: 0.70,
    step: 0.60,
    start: 0.70 + 0.56,
    stance: 0.70 + 0.02,
    release: 0.34,
};

const BLOCKS: Opening = Opening {
    wall: 1.,
    gap: 0.68,
    step: 0.50,
    start: 0.93,
    stance: 0.68,
    release: 0.35,
};

impl Setup {
    fn banks(&self, world: &mut PhysicsWorld, origin: Vec2) -> Opening {
        let mut rock = |id, center: Vec2, half: Vec2| {
            let collider = ColliderId::new(id, ColliderRole::PRIMARY, 0);
            let mut shape = ColliderSpec::cuboid(collider, half.x, half.y);
            shape.friction = 0.65;
            assert!(world.insert_body(
                BodyId::new(id, BodyRole::PRIMARY),
                BodySpec {
                    kind: BodyKind::Fixed,
                    position: origin + center,
                    ..Default::default()
                },
                &[shape]
            ));
        };
        if matches!(self, Self::Yard { .. }) {
            rock(FLOOR, Vec2::new(0., -0.1), Vec2::new(6., 0.1));
            return Opening {
                start: construction::POST + 0.63,
                step: 0.,
                ..BLOCKS
            };
        }
        rock(FLOOR, Vec2::new(0., -0.1), Vec2::new(2., 0.1));
        if matches!(self, Self::Freestanding) {
            return BLOCKS;
        }
        let left = Vec2::new(0.6, BANKS.wall / 2.);
        let right = Vec2::new(0.6, BANKS.step / 2.);
        rock(WALL, Vec2::new(-left.x, left.y), left);
        rock(STEP, Vec2::new(BANKS.gap + right.x, right.y), right);
        BANKS
    }

    fn timber(
        &self,
        world: &mut PhysicsWorld,
        origin: Vec2,
        opening: &Opening,
        edge: f32,
    ) -> (Vec<LooseWood>, PhysicsId) {
        if let Self::Yard {
            design,
            wall_offset,
        } = *self
        {
            return (
                construction::stock(world, origin, design, wall_offset),
                if design == construction::Design::Bare {
                    FLOOR
                } else {
                    DECK
                },
            );
        }
        let mut stock = Vec::new();
        // The log's depth is its local width. Turn thinner cuts onto
        // their sides without changing the amount of wood.
        let mut add = |id, center: Vec2, thickness, angle| {
            let piece = LooseWood {
                body: BodyId::new(id, BodyRole::PRIMARY),
                half: Vec2::new(thickness / 2., HALF),
                rounded: false,
            };
            assert!(piece.insert(
                world,
                BodySpec {
                    position: origin + center,
                    angle,
                    can_sleep: false,
                    ccd_enabled: true,
                    ..Default::default()
                }
            ));
            stock.push(piece);
        };
        if !matches!(self, Self::Open) {
            add(
                PLANK,
                Vec2::new(edge, opening.wall + PLANK_THICKNESS / 2.),
                PLANK_THICKNESS,
                FRAC_PI_2,
            );
        }
        if !matches!(self, Self::Open | Self::Plank) {
            add(
                WEIGHT,
                Vec2::new(edge - 0.2, opening.wall + PLANK_THICKNESS + HALF),
                2. * HALF,
                0.,
            );
        }
        let footing = match self {
            Self::RoofAndFloor => {
                add(
                    DECK,
                    Vec2::new(HALF + 0.01, DECK_THICKNESS / 2.),
                    DECK_THICKNESS,
                    FRAC_PI_2,
                );
                DECK
            }
            Self::Freestanding => {
                add(BASE, Vec2::new(-HALF, HALF), 2. * HALF, FRAC_PI_2);
                add(WALL, Vec2::new(-HALF, 3. * HALF), 2. * HALF, FRAC_PI_2);
                add(
                    STEP,
                    Vec2::new(opening.gap + HALF, HALF),
                    2. * HALF,
                    FRAC_PI_2,
                );
                FLOOR
            }
            _ => FLOOR,
        };
        (stock, footing)
    }
}

struct Bank {
    world: PhysicsWorld,
    pilot: SpacelingAssembly,
    facing: f32,
    origin: Vec2,
    opening: Opening,
    stock: Vec<LooseWood>,
    footing: PhysicsId,
    rain: RainEvent,
    ticks: u64,
}

impl Bank {
    fn new(setup: Setup, edge: f32) -> Self {
        Self::with_rain(setup, edge, 42, ClockRainAmount::Light, 0.)
    }

    fn basin(rain: &RainEvent) -> &engine_water::PoolSpec {
        rain.water.pools()[rain.surfaces.floor_pools..]
            .iter()
            .filter(|p| p.enabled())
            .max_by(|a, b| a.spec().bed[0].total_cmp(&b.spec().bed[0]))
            .unwrap()
            .spec()
    }

    fn weather(seed: u64, amount: ClockRainAmount) -> RainEvent {
        let face = digits::snapshot(
            ClockReading::new(12, 38, 0).unwrap(),
            ClockTimeFormat::TwentyFourHour,
        );
        RainEvent::new(Layout::new(4. / 3.), seed, amount, face)
    }

    fn with_rain(setup: Setup, edge: f32, seed: u64, amount: ClockRainAmount, shift: f32) -> Self {
        let rain = Self::weather(seed, amount);
        let bed = Self::basin(&rain);
        let origin = Vec2::new(
            (bed.left + bed.column_width) as f32 - 0.2 + shift,
            bed.bed[0] as f32,
        );
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: GRAVITY,
            ..Default::default()
        });
        let opening = setup.banks(&mut world, origin);
        let (stock, footing) = setup.timber(&mut world, origin, &opening, edge);
        let spec = SpacelingSpec::default();
        let position = origin + Vec2::new(opening.start, opening.step + spec.half_height());
        let pilot = SpacelingAssembly::insert(&mut world, PILOT, position, 0., spec).unwrap();
        Self {
            world,
            pilot,
            facing: -1.,
            origin,
            opening,
            stock,
            footing,
            rain,
            ticks: 0,
        }
    }

    fn feet(&self) -> Vec2 {
        self.world.motion(self.pilot.body()).unwrap().position
            - self.origin
            - Vec2::Y * self.pilot.spec().half_height()
    }

    fn tip(&self) -> Vec2 {
        self.world.body_solid_bounds(self.stock[0].body).unwrap().1 - self.origin
    }

    fn rests_on(&self, wood: PhysicsId, base: PhysicsId) {
        let id = ColliderId::new(wood, ColliderRole::PRIMARY, 0);
        assert!(
            self.world
                .surface_contacts(id)
                .any(|c| c.collider.entity == base && c.normal.y > 0.8),
            "piece {wood:?} has lost support from {base:?}"
        );
    }

    fn check_roof(&self) {
        self.rests_on(PLANK, WALL);
        self.rests_on(WEIGHT, PLANK);
        assert!(self.pilot.grip(&self.world).is_none());
        assert!(self.tip().x > INSIDE + self.pilot.spec().radius);
    }

    fn tick(&mut self, walk: f32, jump_held: bool) {
        self.pilot.apply_control(
            &mut self.world,
            SpacelingControl { walk, jump_held },
            GRAVITY,
            DT as f32,
        );
        self.world.step(DT as f32);
        self.ticks += 1;
    }

    fn walk_to(&mut self, at: f32) {
        for _ in 0..120 {
            let dx = at - self.feet().x;
            let suit = self.pilot.snapshot(&self.world).unwrap();
            if dx.abs() < 0.005 && suit.relative_speed.abs() < 0.06 && suit.grounded() {
                return;
            }
            self.tick((1.6 * dx).clamp(-0.18, 0.18), false);
        }
        panic!("stopped at {:?} on the way to {at}", self.feet());
    }

    fn pull(&mut self) {
        self.walk_to(self.opening.stance);
        let board = self.stock[0].body;
        self.pilot
            .control_grip(&mut self.world, &mut self.facing, 0., true, |id| {
                id.entity == board.entity
            });
        let grip = self.pilot.grip(&self.world).unwrap();
        assert_eq!(grip.collider.entity, board.entity);
        for t in 0..90 {
            let pose = self.world.motion(board).unwrap();
            if t > 10 && self.tip().x + 0.05 * pose.linear_velocity.x > self.opening.release {
                break;
            }
            self.tick(if t > 10 { 0.075 } else { 0. }, false);
        }
        assert!(self.pilot.release_grip(&mut self.world));
        for _ in 0..30 {
            self.tick(0., false);
        }
    }

    fn sync(&mut self) {
        let rain = &mut self.rain;
        if rain.ledge_wood.sync(
            &mut rain.water,
            rain.surfaces.floor_pools,
            Some(&self.world),
            self.stock.iter().copied(),
        ) {
            rain.refresh_solids();
        }
    }

    fn enter(&mut self) {
        let tip = if self.stock.is_empty() {
            self.opening.release
        } else {
            self.tip().x
        };
        self.walk_to((tip + self.opening.gap) * 0.5);
        self.walk_to(INSIDE);
        let foot = self.pilot.snapshot(&self.world).unwrap().support.unwrap();
        assert_eq!(foot.collider.entity, self.footing);
        if self.footing == FLOOR {
            assert!(self.feet().y.abs() < 0.01);
        }
    }

    fn leave(&mut self) {
        self.walk_to((self.tip().x + self.opening.gap) * 0.5);
        for _ in 0..30 {
            self.tick(0., true);
            if self.feet().y > self.opening.step + 0.025 {
                break;
            }
        }
        self.walk_to(self.opening.start);
        let suit = self.pilot.snapshot(&self.world).unwrap();
        assert_eq!(suit.jumps, 1);
        assert_eq!(suit.knockdowns, 0);
        assert!((self.feet().y - self.opening.step).abs() < 0.01);
    }

    fn drop_touches_suit(&self) -> bool {
        self.rain.water.parcels().iter().any(|p| {
            self.world
                .nearest_boundary_point(self.pilot.collider(), p.position)
                .unwrap()
                .1
        })
    }

    /// Sample runoff five centimetres above the sole, as on a digit.
    fn wet_boot(&self) -> bool {
        let suit = self.world.motion(self.pilot.body()).unwrap();
        let boot = suit.position
            - Vec2::Y.rotate_radians(suit.angle) * (self.pilot.spec().half_height() - 0.05);
        self.rain.water.sample(boot).is_some()
    }

    fn rain_forces(&mut self) {
        self.sync();
        self.rain.step();
        for wood in &self.stock {
            self.world.clear_body_forces(wood.body);
            BuoyantBody::apply_box_forces(
                &mut self.world,
                wood.body,
                &self.rain.water,
                BuoyancyConfig::default(),
                DT,
            );
        }
    }

    fn shower(&mut self) -> u64 {
        let mut hits = 0;
        let start = if self.footing == DECK {
            let here = self.feet();
            assert!((here.x - INSIDE).abs() < 0.04 && here.y > 0.04);
            here
        } else {
            Vec2::new(INSIDE, 0.)
        };
        for t in 0..180 {
            self.sync();
            // Sweep the same 120 one-millilitre drops across both shoulders.
            if t < 120 {
                let x = INSIDE + ((t % 7) as f32 - 3.) * 0.04;
                self.rain
                    .water
                    .add_falling(Parcel {
                        position: self.origin + Vec2::new(x, 2.15),
                        velocity: Vec2::new(0., -5.),
                        volume: 1e-6,
                        duration: DT,
                        horizontal_bounds: None,
                    })
                    .unwrap();
            }
            self.rain.water.step(DT).unwrap();
            self.tick(0., false);
            assert!(self.feet().distance_to(start) < 0.02);
            assert_eq!(
                self.pilot
                    .snapshot(&self.world)
                    .unwrap()
                    .support
                    .unwrap()
                    .collider
                    .entity,
                self.footing
            );
            hits += u64::from(self.drop_touches_suit());
        }
        let stats = self.rain.water.stats();
        assert!((stats.injected - stats.pooled - stats.in_flight - stats.drained).abs() < 1e-9);
        hits
    }
}

#[test]
fn a_loose_floor_reduces_wet_boot_time_under_the_roof_in_light_rain() {
    let [bare, raised] = [Setup::Roof, Setup::RoofAndFloor].map(|setup| {
        let mut bank = Bank::new(setup, -0.05);
        bank.pull();
        bank.check_roof();
        bank.enter();
        let mut wet = 0;
        for _ in 0..crate::rain::RAINING_TICKS {
            bank.rain_forces();
            bank.tick(0., false);
            let suit = bank.pilot.snapshot(&bank.world).unwrap();
            assert_eq!(suit.support.unwrap().collider.entity, bank.footing);
            assert!((bank.feet().x - INSIDE).abs() < 0.03);
            assert!(!bank.drop_touches_suit());
            wet += u64::from(bank.wet_boot());
        }
        bank.check_roof();
        wet
    });
    assert!(
        raised > 0 && raised + 4 * 60 < bare,
        "{bare} bare, {raised} raised"
    );
}

#[test]
fn a_pulled_plank_makes_a_walk_in_roof_only_with_a_counterweight() {
    let mut open = Bank::new(Setup::Open, 0.);
    open.enter();
    assert!(open.shower() > 100);
    let mut loose = Bank::new(Setup::Plank, -0.05);
    loose.pull();
    for _ in 0..120 {
        loose.tick(0., false);
    }
    assert!(loose.tip().y < BANKS.wall);
    for edge in [-0.05, 0.] {
        let mut bank = Bank::new(Setup::Roof, edge);
        assert!(bank.tip().x < 2. * bank.pilot.spec().radius);
        bank.pull();
        bank.check_roof();
        bank.enter();
        assert_eq!(bank.shower(), 0);
        bank.check_roof();
        bank.leave();
        bank.check_roof();
    }
}

#[test]
fn five_loose_pieces_make_a_walk_in_shelter_on_a_flat_ledge() {
    for edge in [-0.10, -0.05, 0.0] {
        let mut bank = Bank::new(Setup::Freestanding, edge);
        let mass: f32 = bank
            .stock
            .iter()
            .map(|w| bank.world.body_mass(w.body).unwrap())
            .sum();
        assert!((mass - 0.330).abs() < 1e-5);
        let standing = |bank: &Bank| {
            bank.check_roof();
            bank.rests_on(WALL, BASE);
            bank.rests_on(BASE, FLOOR);
            bank.rests_on(STEP, FLOOR);
            assert_eq!(bank.world.joint_count(), 0);
        };
        bank.pull();
        standing(&bank);
        bank.enter();
        assert_eq!(bank.shower(), 0);
        standing(&bank);
        bank.leave();
        let foot = bank.pilot.snapshot(&bank.world).unwrap().support.unwrap();
        assert_eq!(foot.collider.entity, STEP);
        standing(&bank);
    }
}

#[test]
fn a_counterweight_falling_with_its_plank_stops_intercepting_rain() {
    let mut bank = Bank::new(Setup::Roof, -0.05);
    bank.pull();
    bank.check_roof();
    bank.sync();
    assert_eq!(bank.rain.ledge_wood.roofs.len(), 2);

    // Removing the wall leaves the two pieces in contact. Neither
    // has a path to the ground until the plank lands.
    assert!(bank.world.remove_entity(WALL));
    bank.tick(0., false);
    bank.rests_on(WEIGHT, PLANK);
    for piece in &bank.stock {
        assert!(bank.world.motion(piece.body).unwrap().linear_velocity.y < 0.);
    }
    bank.sync();
    assert!(bank.rain.ledge_wood.roofs.is_empty());
    assert!(bank.rain.ledge_wood.pieces.is_empty());
    assert_eq!(bank.rain.water.solid_boxes().len(), 2);
}

#[test]
fn dry_roofs_yield_their_drop_slots_to_displacing_timber() {
    let mut bank = Bank::new(Setup::Roof, -0.05);
    bank.pull();
    bank.sync();
    assert_eq!(bank.rain.ledge_wood.roofs.len(), 2);
    assert!(bank.rain.ledge_wood.pieces.is_empty());
    assert_eq!(bank.rain.water.solid_boxes().len(), 4);
    // Enumerate both dry pieces first. The waterline must still get
    // the full budget when this many other pieces wash in.
    let pool = bank.rain.ledge_wood.roofs[0].0;
    let x = bank.rain.water.pools()[pool].spec().left as f32 + 0.2;
    bank.rain.water.add_to_pool(pool, x.into(), 0.35).unwrap();
    for i in 0..PIECES {
        let piece = LooseWood {
            body: BodyId::new(PhysicsId::new(10 + i as u64), BodyRole::PRIMARY),
            half: Vec2::new(0.05, 0.05),
            rounded: false,
        };
        assert!(piece.insert(
            &mut bank.world,
            BodySpec {
                position: Vec2::new(x + 0.15 * i as f32, bank.origin.y + 0.05),
                ..Default::default()
            }
        ));
        bank.stock.push(piece);
    }
    bank.sync();
    assert!(bank.rain.ledge_wood.roofs.is_empty());
    assert_eq!(bank.rain.ledge_wood.pieces.len(), PIECES);
    assert_eq!(bank.rain.water.solid_boxes().len(), MAX_SOLID_BOXES);
    assert!(
        bank.rain.water.pools()[pool]
            .columns()
            .any(|c| c.displaced > 0.)
    );
    for piece in bank.stock.iter().skip(2) {
        assert!(bank.world.remove_entity(piece.body.entity));
    }
    bank.sync();
    assert_eq!(bank.rain.water.solid_boxes().len(), 4);
    bank.rain.sync_wood(None, &[]);
    assert!(bank.rain.ledge_wood.is_empty());
    assert_eq!(bank.rain.water.solid_boxes().len(), 2);
}
