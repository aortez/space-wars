//! A loser coming apart, from the final contact to the dirt it leaves.
//!
//! Once the result is latched, each loser in view comes apart where it
//! stands. Under a crushing load the panels and wheels break free in place.
//! Otherwise the blast throws its turret up spinning, its wheels off their
//! springs and its hull in two or three pieces. Each piece is a body of its
//! own that lands on the hills, the dirt and the floor, and meets the winner.
//! The pieces pass one another and the standing face. They can strike loose
//! digit cells just as the tanks can. A blasted piece burns as it flies
//! and cools where it lands. Each piece turns into its share of the authored
//! dirt where it has come to rest. A piece that leaves the view retires there,
//! and its share of the dirt with it.
use super::*;
pub use engine_core::tank::{BARREL_WIDTH, TURRET_RADIUS};
use engine_rapier::world::{BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec};
use rand::{Rng, SeedableRng, rngs::StdRng};
use scenario_scorched_earth::host::{RunningGear, SCENERY, TankState};

mod crush;

/// The most pieces a tank comes apart into: its turret, both wheels and at
/// most three pieces of hull.
pub const PIECES_PER_TANK: usize = 6;
/// The room Tanks keeps in the arena for both tanks' pieces.
pub const MAX_PIECES: usize = 2 * PIECES_PER_TANK;
/// The colliders those pieces take: one each, and a second for each turret's
/// barrel.
pub const MAX_PIECE_COLLIDERS: usize = MAX_PIECES + 2;
/// The longest the blow-up lasts. Any piece still whole by then turns to dirt
/// where it is.
pub const BLOW_UP_TICKS: u64 = 3 * FIXED_HZ as u64;
/// How long a piece burns, cooling as it goes. It turns to dirt only once it
/// has cooled.
pub const BURN_TICKS: u64 = 3 * FIXED_HZ as u64 / 2;
/// How long a piece lies still before it has come to rest.
const REST_TICKS: u32 = FIXED_HZ / 4;
/// A piece slower than this, in the duel's units a second, lies still.
const REST_SPEED: f32 = 0.5;
/// A piece turning slower than this, in radians a second, lies still.
const REST_SPIN: f32 = 1.5;
/// How often a burning piece leaves a puff of smoke behind it.
const TRAIL_TICKS: u64 = 6;
/// The collision group of the pieces, and of the spacelings and pods that
/// get out, none of which meets another.
const WRECK: u32 = 1 << 30;
pub(super) const GROUPS: CollisionGroups = CollisionGroups {
    memberships: WRECK,
    filter: !(SCENERY | WRECK),
};

/// What a piece is, in its body's frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// The turret's dome around the body's origin, with the barrel reaching
    /// along the body's x axis.
    Turret {
        radius: f32,
        barrel: f32,
        width: f32,
    },
    /// A wheel around the body's origin.
    Wheel { radius: f32 },
    /// A piece of the hull, its corners around its middle at the body's
    /// origin.
    Hull { corners: [Vec2; 4] },
}

/// What a piece was in its tank: the turret, a wheel, from the left, or a
/// piece of the hull, numbered from the left of however many there are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Turret,
    Wheel(usize),
    Hull { index: usize, of: usize },
}

/// The dirt a piece of a tank turns into: its cells' first ID, which the
/// others follow, and their columns and rows, from the piece's lower left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Share {
    pub slot: usize,
    pub part: Part,
    pub first_id: u64,
    pub dirt: [usize; 2],
}

impl Share {
    /// The cells of dirt it is.
    pub fn cells(&self) -> usize {
        self.dirt[0] * self.dirt[1]
    }

    /// Whether the cell with `id` is one of its cells.
    pub fn holds(&self, id: u64) -> bool {
        (self.first_id..self.first_id + self.cells() as u64).contains(&id)
    }
}

#[derive(Clone, Copy)]
struct Breakup {
    slot: usize,
    tick: u64,
    crushed: bool,
}

/// One piece of a tank.
#[derive(Clone, Debug)]
pub struct Piece {
    /// The tank it came from.
    pub slot: usize,
    pub body: BodyId,
    pub shape: Shape,
    pub crushed: bool,
    born: u64,
    /// The dirt it turns into, in columns and rows of half-unit cells.
    dirt: [usize; 2],
    /// The first of those cells' IDs, which follow on from it.
    first_id: u64,
    /// The ticks it has lain still for.
    still: u32,
}

impl Piece {
    /// A crush leaves cold metal. A blast leaves it glowing for a while.
    pub fn heat(&self, tick: u64) -> f32 {
        if self.crushed {
            0.0
        } else {
            (1.0 - (tick - self.born) as f32 / BURN_TICKS as f32).max(0.0)
        }
    }

    /// The cells of dirt it turns into.
    pub fn cells(&self) -> usize {
        self.dirt[0] * self.dirt[1]
    }
}

/// Where and when a tank blew up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blast {
    pub slot: usize,
    pub point: Vec2,
    /// The event's tick when it blew up.
    pub tick: u64,
    /// Varies the fireball and the smoke from one blast to the next.
    pub pattern: u64,
}

/// A puff of smoke a burning piece left behind it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Puff {
    pub point: Vec2,
    /// The event's tick when it was left.
    pub tick: u64,
}

/// A loser on the point of blowing up: its pose, barrel and running gear as
/// it last stood.
pub struct Loser {
    pub slot: usize,
    pub tank: TankState,
    pub gear: RunningGear,
}

/// The tanks that blew up: their blasts, the pieces still whole and the smoke
/// those pieces left.
pub struct Wreck {
    pub blasts: Vec<Blast>,
    pub pieces: Vec<Piece>,
    /// The dirt of each tank's last blow-up, piece by piece, but for the
    /// pieces that left the view.
    pub shares: Vec<Share>,
    pub puffs: Vec<Puff>,
    /// Host units per duel unit.
    scale: f32,
    grain: GrainShape,
    rng: StdRng,
}

impl Wreck {
    pub fn new(seed: u64, scale: f32, grain: GrainShape) -> Self {
        Self {
            blasts: Vec::new(),
            pieces: Vec::new(),
            shares: Vec::new(),
            puffs: Vec::new(),
            scale,
            grain,
            // Its own stream, so the pieces never move the duel's.
            rng: StdRng::seed_from_u64(seed ^ 0x5752_4543_4b45_4400),
        }
    }

    pub(super) fn fresh_crush(&self, tick: u64) -> bool {
        self.pieces
            .iter()
            .any(|p| p.crushed && tick - p.born < LIE_TICKS)
    }

    /// Whether the tank in `slot` has blown up and every piece of it has
    /// turned to dirt, with none of them lost out of view.
    pub fn all_dirt(&self, slot: usize) -> bool {
        !self.pieces.iter().any(|piece| piece.slot == slot)
            && self
                .shares
                .iter()
                .filter(|share| share.slot == slot)
                .map(Share::cells)
                .sum::<usize>()
                == DIRT_PER_TANK
    }

    /// Breaks `loser` apart, retired from the duel just now, at the event's
    /// `tick`. Its pieces turn into the dirt the first 24 of `ids` name, which
    /// it takes from them.
    pub fn break_apart(
        &mut self,
        world: &mut PhysicsWorld,
        loser: Loser,
        tick: u64,
        ids: &mut std::ops::Range<u64>,
    ) {
        let Loser { slot, tank, gear } = loser;
        self.shares.retain(|share| share.slot != slot);
        let breakup = Breakup {
            slot,
            tick,
            crushed: tank.frame_integrity == 0.0,
        };
        let start = ids.start;
        if breakup.crushed {
            self.crumple(world, breakup, tank.motion, gear, ids);
        } else {
            self.explode(world, breakup, tank, gear, ids);
        }
        debug_assert_eq!(ids.start - start, DIRT_PER_TANK as u64);
    }

    fn explode(
        &mut self,
        world: &mut PhysicsWorld,
        breakup: Breakup,
        tank: TankState,
        gear: RunningGear,
        ids: &mut std::ops::Range<u64>,
    ) {
        let scale = self.scale;
        let hull = tank.motion;
        let along = Vec2::from_radians(hull.angle);
        // How the hull carried each point as it blew up.
        let carried = |point: Vec2| {
            let arm = point - hull.position;
            hull.linear_velocity + Vec2::new(-arm.y, arm.x) * hull.angular_velocity
        };
        self.blasts.push(Blast {
            slot: breakup.slot,
            point: hull.position,
            tick: breakup.tick,
            pattern: self.rng.random(),
        });
        let mut index = 0;

        // The turret, thrown highest, spinning. The blast throws every piece
        // up, whichever way the hull lies.
        let [pivot, muzzle] = tank.barrel;
        let reach = muzzle - pivot;
        let shape = Shape::Turret {
            radius: TURRET_RADIUS * scale,
            barrel: reach.length(),
            width: BARREL_WIDTH * scale,
        };
        let launch = carried(pivot)
            + Vec2::new(
                self.rng.random_range(-4.0..4.0),
                self.rng.random_range(12.0..16.0),
            ) * scale;
        let spin = self.rng.random_range(5.0..10.0) * if self.rng.random() { 1.0 } else { -1.0 };
        let motion = BodyMotion {
            position: pivot,
            angle: reach.angle_radians(),
            linear_velocity: launch,
            angular_velocity: spin,
        };
        let piece = (Part::Turret, shape, motion, [2, 2]);
        self.insert(world, breakup, &mut index, piece, ids);

        // Each wheel, off its spring, away to its own side.
        for (side, wheel) in gear.wheels.into_iter().enumerate() {
            let outward = if side == 0 { -along } else { along };
            let launch = wheel.linear_velocity
                + (outward * self.rng.random_range(4.0..7.0)
                    + Vec2::Y * self.rng.random_range(4.0..7.0))
                    * scale;
            let motion = BodyMotion {
                linear_velocity: launch,
                angular_velocity: wheel.angular_velocity + self.rng.random_range(-4.0..4.0),
                ..wheel
            };
            let shape = Shape::Wheel {
                radius: gear.wheel_radius,
            };
            let piece = (Part::Wheel(side), shape, motion, [2, 2]);
            self.insert(world, breakup, &mut index, piece, ids);
        }

        // The hull, torn across in two or three, each cut slanted and none
        // crossing another.
        let half = gear.hull_half_extents;
        let count = if self.rng.random() { 2 } else { 3 };
        let slant = if count == 2 { 0.3 } else { 0.15 };
        let mut edges = vec![[-half.x; 2]];
        for cut in 1..count {
            let x = half.x
                * (2.0 * cut as f32 / count as f32 - 1.0 + self.rng.random_range(-0.08..0.08));
            let lean = half.x * self.rng.random_range(-slant..slant);
            edges.push([x + lean, x - lean]);
        }
        edges.push([half.x; 2]);
        let dirt = if count == 2 { [3, 2] } else { [2, 2] };
        for (cut, pair) in edges.windows(2).enumerate() {
            let [left, right] = [pair[0], pair[1]];
            let corners = [
                Vec2::new(left[0], -half.y),
                Vec2::new(right[0], -half.y),
                Vec2::new(right[1], half.y),
                Vec2::new(left[1], half.y),
            ];
            let middle = centroid(corners);
            let position = hull.position + middle.rotate_radians(hull.angle);
            let away = middle.x / half.x;
            let launch = carried(position)
                + (along * (away * self.rng.random_range(2.0..5.0))
                    + Vec2::Y * self.rng.random_range(5.0..8.0))
                    * scale;
            let motion = BodyMotion {
                position,
                angle: hull.angle,
                linear_velocity: launch,
                angular_velocity: self.rng.random_range(-8.0..8.0),
            };
            let shape = Shape::Hull {
                corners: corners.map(|corner| corner - middle),
            };
            let part = Part::Hull {
                index: cut,
                of: count,
            };
            self.insert(world, breakup, &mut index, (part, shape, motion, dirt), ids);
        }
    }

    /// Adds the piece of the tank in `slot` numbered `index`, then numbers the
    /// next: what it was, its shape, how it flies off and the dirt it turns
    /// into.
    fn insert(
        &mut self,
        world: &mut PhysicsWorld,
        breakup: Breakup,
        index: &mut usize,
        (part, shape, motion, dirt): (Part, Shape, BodyMotion, [usize; 2]),
        ids: &mut std::ops::Range<u64>,
    ) {
        let Breakup {
            slot,
            tick,
            crushed,
        } = breakup;
        let entity = PhysicsId::new(
            canonical::TANKS_PIECES.start + (slot * PIECES_PER_TANK + *index) as u64,
        );
        *index += 1;
        let collider = |index| ColliderId::new(entity, ColliderRole::PRIMARY, index);
        let mut colliders = match &shape {
            Shape::Turret {
                radius,
                barrel,
                width,
            } => {
                let mut tube = ColliderSpec::cuboid(collider(1), barrel * 0.5, width * 0.5);
                tube.local_position = Vec2::new(barrel * 0.5, 0.0);
                vec![ColliderSpec::ball(collider(0), *radius), tube]
            }
            Shape::Wheel { radius } => {
                let mut tire = ColliderSpec::ball(collider(0), *radius);
                tire.restitution = if crushed { 0.0 } else { 0.3 };
                vec![tire]
            }
            Shape::Hull { corners } => {
                vec![ColliderSpec::convex_polygon(collider(0), corners.to_vec())]
            }
        };
        for collider in &mut colliders {
            collider.collision_groups = GROUPS;
            collider.friction = 0.8;
            collider.density = if crushed {
                // The same physical box and wheels, with their joints gone.
                let spec = engine_rapier::tank::spec(GROUPS);
                match shape {
                    Shape::Wheel { .. } => spec.wheel_density,
                    _ => spec.chassis_density,
                }
            } else {
                2.0
            };
        }
        let body = BodyId::new(entity, BodyRole::PRIMARY);
        assert!(world.insert_body(
            body,
            BodySpec {
                position: motion.position,
                angle: motion.angle,
                linear_velocity: motion.linear_velocity,
                angular_velocity: motion.angular_velocity,
                linear_damping: 0.1,
                // A loose wheel rolls, but not far.
                angular_damping: if matches!(shape, Shape::Wheel { .. }) {
                    3.0
                } else {
                    0.5
                },
                ccd_enabled: true,
                ..BodySpec::default()
            },
            &colliders,
        ));
        let piece = Piece {
            slot,
            body,
            shape,
            crushed,
            born: tick,
            dirt,
            first_id: ids.start,
            still: 0,
        };
        self.shares.push(Share {
            slot,
            part,
            first_id: ids.start,
            dirt,
        });
        ids.start += piece.cells() as u64;
        assert!(ids.start <= ids.end, "reserved dirt conversion");
        self.pieces.push(piece);
    }

    /// Follows the pieces after the arena's step, at the event's `tick`. A
    /// piece that has left the view retires. One that has cooled and come to
    /// rest turns to dirt in `converted`, as does every piece still whole
    /// once the blow-up is `ending`. Answers whether any piece is still whole.
    pub fn observe(
        &mut self,
        world: &mut PhysicsWorld,
        layout: Layout,
        tick: u64,
        ending: bool,
        converted: &mut Vec<TerrainGrain>,
    ) -> bool {
        let pieces = std::mem::take(&mut self.pieces);
        for mut piece in pieces {
            let motion = world.motion(piece.body).expect("a piece of a tank");
            if motion.position.y < layout.bounds_min.y
                || motion.position.x.abs() > layout.bounds_max.x
            {
                world.remove_entity(piece.body.entity);
                self.shares.retain(|share| share.first_id != piece.first_id);
                continue;
            }
            let age = tick - piece.born;
            if motion.linear_velocity.length() < REST_SPEED * self.scale
                && motion.angular_velocity.abs() < REST_SPIN
            {
                piece.still += 1;
            } else {
                piece.still = 0;
            }
            if ending || (piece.still >= REST_TICKS && age >= BURN_TICKS) {
                self.turn_to_dirt(world, &piece, motion, converted);
                continue;
            }
            if age.is_multiple_of(TRAIL_TICKS) && piece.heat(tick) > 0.0 {
                self.puffs.push(Puff {
                    point: motion.position,
                    tick,
                });
            }
            self.pieces.push(piece);
        }
        !self.pieces.is_empty()
    }

    /// Replaces `piece`, at `motion`, with its dirt: a block of cells around
    /// its middle, square to the piece, or upright for a wheel or a turret,
    /// raised clear of whatever it lies on.
    fn turn_to_dirt(
        &self,
        world: &mut PhysicsWorld,
        piece: &Piece,
        motion: BodyMotion,
        converted: &mut Vec<TerrainGrain>,
    ) {
        world.remove_entity(piece.body.entity);
        let [columns, rows] = piece.dirt;
        let cell = 0.5 * self.scale;
        let half = Vec2::new(columns as f32, rows as f32) * (0.5 * cell);
        let angle = match piece.shape {
            Shape::Hull { .. } => motion.angle,
            _ => 0.0,
        };
        let lift = (0..=10)
            .map(|step| Vec2::Y * (step as f32 * 0.1 * cell))
            .find(|lift| {
                world.current_cuboid_is_clear(
                    motion.position + *lift,
                    angle,
                    half,
                    CollisionGroups::new(u32::MAX, !crate::arena::SPIDER_SURFACE),
                    &[piece.body.entity],
                )
            })
            .unwrap_or(Vec2::Y * cell);
        let parent = BodyMotion {
            position: motion.position + lift,
            angle,
            linear_velocity: motion.linear_velocity,
            angular_velocity: 0.0,
        };
        for index in 0..piece.cells() {
            let offset = Vec2::new(
                (index % columns) as f32 - (columns - 1) as f32 * 0.5,
                (index / columns) as f32 - (rows - 1) as f32 * 0.5,
            ) * cell;
            let grain = TerrainGrain::insert_with_shape(
                world,
                PhysicsId::new(piece.first_id + index as u64),
                GrainSeed {
                    cell: Cell {
                        material: MaterialId(1),
                        durability: 100,
                    },
                    cell_size: cell,
                    parent_offset: offset,
                },
                parent,
                parent.position,
                TerrainSpec {
                    collision_groups: CollisionGroups::new(u32::MAX, !crate::arena::SPIDER_SURFACE),
                    ..TerrainSpec::default()
                },
                self.grain,
            )
            .expect("reserved dirt conversion");
            converted.push(grain);
        }
    }

    /// Removes the pieces still whole, for a fight cut short.
    pub fn release(&mut self, world: &mut PhysicsWorld) {
        for piece in self.pieces.drain(..) {
            world.remove_entity(piece.body.entity);
        }
    }
}

/// The middle of a convex quadrilateral's area.
fn centroid(corners: [Vec2; 4]) -> Vec2 {
    let mut area = 0.0;
    let mut sum = Vec2::ZERO;
    for (index, &a) in corners.iter().enumerate() {
        let b = corners[(index + 1) % corners.len()];
        let cross = a.x * b.y - b.x * a.y;
        area += cross;
        sum += (a + b) * cross;
    }
    sum * (1.0 / (3.0 * area))
}
