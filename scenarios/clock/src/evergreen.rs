//! One resident evergreen. The arena owns all rigid motion, including
//! the soil around its roots. Tissue cells are in the root plate's
//! resting frame, one meter apart as in Garden Lab.
use crate::{
    ClockState,
    arena::{Owner, Population, Unavailable, ids::canonical::EVERGREEN},
    layout::Layout,
};
use engine_core::{
    Vec2,
    plants::{
        self, Admitted, Observation, Plants, Role, Support, Tissue,
        tree::{self, Conifer, Tree},
    },
};
use engine_rapier::tree::Shape as WoodShape;
use engine_rapier::world::*;
use std::collections::{BTreeMap, BTreeSet};

mod biology;
mod physics;
mod render;

pub const MAX_WOOD: usize = 96;
pub const MAX_ROOTS: usize = 35;
pub const MAX_FOLIAGE: usize = 64;
pub const MAX_TISSUES: usize = MAX_WOOD + MAX_ROOTS + MAX_FOLIAGE;
pub const MAX_LIGHT_QUERIES: usize = MAX_FOLIAGE + tree::MAX_PROBES;
pub(crate) const BUDGET: Population = Population {
    bodies: MAX_WOOD + 2,
    colliders: MAX_WOOD + 2,
    joints: MAX_WOOD + MAX_ROOTS,
};

const FOLIAGE: ColliderRole = ColliderRole::new(1);

/// Needle fans already have optical polygons with tissue identities.
/// Their temporary solver shapes must not shade their own receivers.
pub(crate) fn needle_catcher(id: ColliderId) -> bool {
    EVERGREEN.contains(&id.entity.value()) && id.role == FOLIAGE
}

const BALL: BodyId = body(0);
const PLATE: BodyId = body(1);
const HALF: Vec2 = Vec2::new(2.5, 3.5);
const OFFSET: Vec2 = Vec2::new(0., -3.);
/// The root collar is at grade. Only the half-meter of soil above it
/// meets the floor, other residents and water. The remaining depth lives
/// below the bank, with the mass and anchors of the entire soil volume.
const SURFACE: Vec2 = Vec2::new(HALF.x, (HALF.y + OFFSET.y) * 0.5);
const SOIL_CENTER: Vec2 = Vec2::new(0., SURFACE.y - HALF.y);
const fn body(slot: usize) -> BodyId {
    BodyId::new(
        PhysicsId::new(EVERGREEN.start + slot as u64),
        BodyRole::PRIMARY,
    )
}
fn cell([x, y]: [i32; 2]) -> Vec2 {
    Vec2::new(x as f32, y as f32)
}

#[derive(Clone, Copy)]
struct Frame {
    at: Vec2,
    angle: f32,
}
impl Frame {
    fn of(world: &PhysicsWorld, body: BodyId) -> Self {
        let motion = world.motion(body).expect("a retained tree part");
        Self {
            at: motion.position,
            angle: motion.angle,
        }
    }
    fn soil(world: &PhysicsWorld) -> Self {
        let surface = Self::of(world, BALL);
        Self {
            at: surface.point(SOIL_CENTER),
            ..surface
        }
    }
    fn point(self, v: Vec2) -> Vec2 {
        self.at + v.rotate_radians(self.angle)
    }
    fn local(self, v: Vec2) -> Vec2 {
        (v - self.at).rotate_radians(-self.angle)
    }
}

struct Branch {
    body: BodyId,
    parent: u64,
    shape: WoodShape,
    // The original drawing stays on a shed branch, which has left Plants.
    foliage: Vec<Tissue>,
    alive: bool,
}
impl Branch {
    fn hinge(&self) -> JointId {
        JointId::new(self.body.entity, JointRole::new(1))
    }
    fn frame(&self, world: &PhysicsWorld) -> Frame {
        let center = Frame::of(world, self.body);
        let angle = center.angle - self.shape.rest.1;
        Frame {
            at: center.at - self.shape.rest.0.rotate_radians(angle),
            angle,
        }
    }
}

pub(crate) const GROW_TICKS: u64 = 10 * crate::FIXED_HZ as u64;

/// The introduction owns the fast clock. Dropping it leaves the plant
/// exactly where it was, even if another event interrupts growth.
pub(crate) struct GrowIn {
    pub elapsed: u64,
    ticks_per_second: u64,
}

impl GrowIn {
    pub fn new(ticks_per_second: u64) -> Self {
        Self {
            elapsed: 0,
            ticks_per_second,
        }
    }

    fn step(&mut self, tree: &mut Evergreen, world: &mut PhysicsWorld) {
        let ticks = |frame| frame * self.ticks_per_second / u64::from(crate::FIXED_HZ);
        for _ in ticks(self.elapsed)..ticks(self.elapsed + 1) {
            tree.grow_tick(world);
        }
        self.elapsed += 1;
    }
}

enum Planting {
    Seed,
    Established,
}

pub(crate) struct Evergreen {
    initial_age: u64,
    plants: Plants,
    tree: Tree,
    brain: Conifer,
    imported: Admitted,
    wood: BTreeMap<u64, Branch>,
    anchors: BTreeMap<u64, JointId>,
    pulled: BTreeSet<u64>,
    roots: Vec<Tissue>,
    root_links: Vec<(Vec2, Vec2)>,
    fallen: usize,
    breaks: usize,
    growth: [u64; 3],
    queries: usize,
    catches_snow: bool,
    wet: usize,
}

/// Inspection at a completed Clock boundary. Each part has the same
/// identity from admission or growth until the end of its stay.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub body: BodyId,
    pub tissue: Option<u64>,
    pub motion: BodyMotion,
    pub half: Vec2,
    pub mass: f32,
    pub attached: bool,
    pub alive: bool,
}
#[derive(Debug, Clone, PartialEq)]
pub struct EvergreenState {
    pub imported: Admitted,
    pub age: u64,
    pub paid_growth: [u64; 3],
    pub biology: Observation,
    pub ball: Part,
    pub plate: Part,
    pub wood: Vec<Part>,
    pub anchors: Vec<(u64, JointId)>,
    pub pulled: usize,
    pub breaks: usize,
    pub fallen: usize,
    pub light_queries: usize,
    pub submerged_parts: usize,
}

impl ClockState {
    /// Advance just the newly planted resident. Neighbours keep their own
    /// light, supply and elapsed time. Losing the plant ends its boost.
    pub(super) fn advance_grow_in(&mut self) -> bool {
        let Some(crate::events::ActiveEvent::Snow(storm)) = &mut self.active_event else {
            return false;
        };
        let Some(growth) = &mut storm.growth else {
            return false;
        };
        let Some(tree) = &mut self.evergreen else {
            storm.growth = None;
            return false;
        };
        growth.step(tree, self.arena.held_mut(Owner::Evergreen).unwrap());
        if growth.elapsed == GROW_TICKS {
            storm.growth = None;
        }
        true
    }

    /// Deterministic placement on the left bank. A tree never replaces
    /// another tree, even one whose last living tissue has died.
    pub fn admit_evergreen(&mut self) -> Result<(), Unavailable> {
        self.admit_evergreen_at(self.left_bank())
    }

    fn left_bank(&self) -> f32 {
        let layout = Layout::new(self.aspect_ratio());
        // The top fits below the cabinet face. On shallower displays
        // the gap between the hours stays clear even with all cells lit.
        let outside = layout.bounds_min.x + layout.frame_width + 8.;
        if layout.floor_y + 16.0 > layout.digit_band()[0] && outside + 7. > layout.face_origin.x {
            layout.digit_origin(1).x - layout.pitch * 0.5
        } else {
            outside
        }
    }

    fn admit_evergreen_at(&mut self, x: f32) -> Result<(), Unavailable> {
        self.plant_at(x, Planting::Established)
    }

    pub(crate) fn seed_site(&self, seed: u64) -> Option<f32> {
        let x = self.left_bank();
        let first = if seed & 1 == 0 { x } else { -x };
        [first, -first].into_iter().find(|&x| self.bank_clear(x))
    }

    fn bank_clear(&self, x: f32) -> bool {
        // Leave room for the full crown before disturbing the bank.
        let floor = Layout::new(self.aspect_ratio()).floor_y;
        if let Some(duck) = &self.duck_visit {
            // A course can have a pit below an otherwise clear crown.
            for offset in [-HALF.x, 0., HALF.x] {
                if duck
                    .terrain
                    .support_at(x + offset)
                    .is_none_or(|y| (y - floor).abs() > 0.01)
                {
                    return false;
                }
            }
        }
        self.arena.world().is_none_or(|world| {
            let top = floor + 16.;
            let bottom = floor + 0.01;
            world.current_cuboid_is_clear(
                Vec2::new(x, (top + bottom) * 0.5),
                0.,
                Vec2::new(7., (top - bottom) * 0.5),
                CollisionGroups::ALL,
                &[],
            )
        })
    }

    pub(crate) fn plant_evergreen(&mut self, seed: u64) -> Result<(), Unavailable> {
        let x = self.seed_site(seed).ok_or(Unavailable::Placement)?;
        self.plant_at(x, Planting::Seed)
    }

    fn plant_at(&mut self, x: f32, planting: Planting) -> Result<(), Unavailable> {
        if self.evergreen.is_some() {
            self.arena.count_refusal();
            return Err(Unavailable::Residents);
        }
        let layout = Layout::new(self.aspect_ratio());
        let mut owners = self.arena_owners();
        owners.push(Owner::Evergreen);
        self.arena.admit(&owners)?;
        let origin = Vec2::new(x, layout.floor_y);
        if !self.bank_clear(x) {
            self.arena.count_refusal();
            return Err(Unavailable::Placement);
        }
        let support = Support {
            body: EVERGREEN.start,
            generation: self.arena.accounting().granted + 1,
        };
        let mut tree = Evergreen::new(support, planting)?;
        let world = self.arena.claim_resident(Owner::Evergreen, layout);
        tree.place(world, origin);
        if matches!(self.active_event, Some(crate::events::ActiveEvent::Snow(_))) {
            tree.catch_snow(world, true);
        }
        self.evergreen = Some(tree);
        self.sync_event_schedule();
        Ok(())
    }

    pub fn evergreen(&self) -> Option<EvergreenState> {
        let tree = self.evergreen.as_ref()?;
        let world = self.arena.held(Owner::Evergreen)?;
        let biology = tree.plants.observe();
        let part = |body, tissue, half, attached, alive| Part {
            body,
            tissue,
            half,
            attached,
            alive,
            motion: world.motion(body).unwrap(),
            mass: world.body_mass(body).unwrap(),
        };
        Some(EvergreenState {
            imported: tree.imported.clone(),
            age: tree.initial_age + biology.tick,
            paid_growth: tree.growth,
            ball: part(BALL, None, SURFACE, false, false),
            plate: part(
                PLATE,
                Some(tree.imported.tissues[0]),
                Vec2::ZERO,
                !tree.anchors.is_empty(),
                tree.roots.iter().any(|t| t.health > 0),
            ),
            wood: tree
                .wood
                .iter()
                .map(|(&id, b)| {
                    part(
                        b.body,
                        Some(id),
                        Vec2::new(b.shape.width, b.shape.length) * 0.5,
                        world.contains_joint(b.hinge()),
                        b.alive,
                    )
                })
                .collect(),
            anchors: tree
                .anchors
                .iter()
                .map(|(&id, &joint)| (id, joint))
                .collect(),
            pulled: tree.pulled.len(),
            breaks: tree.breaks,
            fallen: tree.fallen,
            light_queries: tree.queries,
            submerged_parts: tree.wet,
            biology,
        })
    }
}

impl Evergreen {
    pub(crate) fn summary(&self) -> engine_common::ClockEvergreen {
        let o = self.plants.observe();
        let mut reserves = [0; 3];
        for t in &o.tissues {
            for (sum, stored) in reserves.iter_mut().zip(t.stores) {
                *sum += stored;
            }
        }
        engine_common::ClockEvergreen {
            organism: self.imported.organism,
            age: self.initial_age + o.tick,
            living: o.tissues.iter().filter(|t| t.health > 0).count(),
            tissues: o.tissues.len(),
            wood: self.wood.len(),
            live_wood: self.wood.values().filter(|b| b.alive).count(),
            anchors: self.anchors.len(),
            pulled: self.pulled.len(),
            breaks: self.breaks,
            fallen: self.fallen,
            submerged_parts: self.wet,
            imported_sizes: self.imported.sizes,
            imported_reserves: self.imported.reserves,
            reserves,
            paid_growth: self.growth,
            intake: o.ledger.intake,
            light_queries: self.queries,
        }
    }

    fn established(plants: &mut Plants, support: Support) -> Result<Admitted, Unavailable> {
        let saved = tree::grown_conifer();
        if saved.policy != tree::POLICY
            || saved
                .tissues
                .iter()
                .filter(|t| t.role == Role::Root)
                .count()
                > MAX_ROOTS
            || saved
                .tissues
                .iter()
                .filter(|t| t.role == Role::Wood)
                .count()
                > MAX_WOOD
            || saved
                .tissues
                .iter()
                .filter(|t| matches!(t.role, Role::Shoot | Role::Cone))
                .count()
                > MAX_FOLIAGE
        {
            return Err(Unavailable::Capacity);
        }
        plants
            .admit(
                &saved,
                [0, 0],
                Some(support),
                &biology::Habitat::at_rest(support),
            )
            .map_err(|_| Unavailable::Placement)
    }

    fn new(support: Support, planting: Planting) -> Result<Self, Unavailable> {
        let mut config = plants::grass::physiology();
        config.max_tissues = MAX_TISSUES;
        // Every broken hinge may leave a separate living fragment.
        config.max_organisms = MAX_WOOD + 1;
        let mut plants = Plants::new(config, tree::GROWN_SEED).unwrap();
        let tree = Tree::new(tree::Traits::default(), [0, 0], [0, 1], support).unwrap();
        let (imported, initial_age) = match planting {
            Planting::Seed => {
                let id = tree
                    .plant(&mut plants, &biology::Habitat::at_rest(support))
                    .map_err(|_| Unavailable::Placement)?;
                let root = &plants.observe().tissues[0];
                let mut sizes = [0; 6];
                sizes[Role::Root.index()] = u64::from(root.size);
                (
                    Admitted {
                        organism: root.organism,
                        tissues: vec![id],
                        reserves: root.stores,
                        sizes,
                    },
                    0,
                )
            }
            Planting::Established => (Self::established(&mut plants, support)?, tree::GROWN_TICK),
        };
        Ok(Self {
            initial_age,
            plants,
            tree,
            brain: Conifer::default(),
            imported,
            wood: BTreeMap::new(),
            anchors: BTreeMap::new(),
            pulled: BTreeSet::new(),
            roots: Vec::new(),
            root_links: Vec::new(),
            fallen: 0,
            breaks: 0,
            growth: [0; 3],
            queries: 0,
            catches_snow: false,
            wet: 0,
        })
    }
}

#[cfg(test)]
mod tests;
