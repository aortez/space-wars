//! One resident grove. The arena owns all rigid motion, including
//! the soil around its roots. Tissue cells are in the root plate's
//! resting frame, one meter apart as in Garden Lab.
use crate::{
    ClockState,
    arena::{Owner, Population, Unavailable, ids::canonical::EVERGREEN},
    layout::Layout,
};
use engine_common::ClockBranchRecovery;
use engine_core::{
    Vec2,
    plants::{
        self, Admitted, Observation, Plants, Role, Support, Tissue,
        tree::{self, Conifer, Tree},
    },
};
use engine_rapier::tree::{Crosscut, LooseWood, Shape as WoodShape};
use engine_rapier::world::*;
use std::collections::{BTreeMap, BTreeSet};

mod biology;
mod crosscut;
pub(crate) use crosscut::{Cut, PrunableBranch};
mod physics;
mod render;

pub const MAX_WOOD: usize = 96;
pub const MAX_ROOTS: usize = 35;
pub const MAX_FOLIAGE: usize = 64;
pub const MAX_TISSUES: usize = MAX_WOOD + MAX_ROOTS + MAX_FOLIAGE;
pub const MAX_LIGHT_QUERIES: usize = MAX_FOLIAGE + tree::MAX_PROBES;
/// One new seed per second. These rates apply only until the first snow.
const START_RATES: [u64; 3] = [32, 28, 24];
pub const MAX_TREES: usize = START_RATES.len();
const CROWN_HEIGHT: f32 = 16.;
const CROWN_RADIUS: f32 = 7.;
const BODIES_PER_TREE: usize = MAX_WOOD + 2;
// Each segment can give up one bare end. A sled can yield a tread
// or three thin boards. Each pass leaves the motor on a new deck.
const DECK_START: usize = MAX_TREES * (BODIES_PER_TREE + MAX_WOOD);
const CLEAT_START: usize = DECK_START + MAX_TREES;
const RISER_START: usize = CLEAT_START + MAX_TREES;
const SECOND_DECK: usize = RISER_START + MAX_TREES;
const THIRD_DECK: usize = SECOND_DECK + MAX_TREES;
const WOOD_BODIES: usize = THIRD_DECK + MAX_TREES;
pub(crate) const BUDGET: Population = Population {
    bodies: WOOD_BODIES,
    colliders: WOOD_BODIES,
    // Two step seams, a chock and five joints for a wall and roof.
    joints: MAX_TREES * (MAX_WOOD + MAX_ROOTS + 2 + 6),
};

/// The original hinge uses role 1 and a digit step uses PRIMARY.
/// Pins stay with the wood, including when the pilot leaves.
pub(crate) fn house_pin(body: BodyId) -> JointId {
    JointId::new(body.entity, JointRole::new(2))
}

const FOLIAGE: ColliderRole = ColliderRole::new(1);

/// Needle fans already have optical polygons with tissue identities.
/// Their temporary solver shapes must not shade their own receivers.
pub(crate) fn needle_catcher(id: ColliderId) -> bool {
    EVERGREEN.contains(&id.entity.value()) && id.role == FOLIAGE
}

const HALF: Vec2 = Vec2::new(2.5, 3.5);
const OFFSET: Vec2 = Vec2::new(0., -3.);
/// The root collar is at grade. Only the half-meter of soil above it
/// meets the floor, other residents and water. The remaining depth lives
/// below the bank, with the mass and anchors of the entire soil volume.
const SURFACE: Vec2 = Vec2::new(HALF.x, (HALF.y + OFFSET.y) * 0.5);
const SOIL_CENTER: Vec2 = Vec2::new(0., SURFACE.y - HALF.y);
/// Each planting keeps its own range even if a neighbour leaves.
fn root_body(slot: usize) -> u64 {
    assert!(slot < MAX_TREES);
    EVERGREEN.start + (slot * BODIES_PER_TREE) as u64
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

/// Only this event owns the remaining sites and the fast clock. An
/// interruption leaves the trees already planted and cancels the rest.
pub(crate) struct GrowIn {
    pub elapsed: u64,
    sites: Vec<f32>,
}

impl GrowIn {
    fn new(layout: Layout, first: f32, seed: u64) -> Self {
        // Bit zero chose the first bank. When headroom is tight, the
        // two gaps are the only planting sites.
        let count = MAX_TREES - ((seed >> 1) % MAX_TREES as u64) as usize;
        let mut sites = vec![first];
        if count > 1 {
            if layout.floor_y + CROWN_HEIGHT > layout.digit_band()[0] {
                sites.push(-first);
            } else {
                // Step in from the opposite entrance, keeping the left
                // crown near the lamp outside the leading zero's shadow.
                let inset = if first > 0. { 2. } else { 4. };
                sites.push(-first + first.signum() * inset);
                if count == 3 {
                    // The leading zero on the hours can shade the same
                    // patch all morning. The minutes keep opening gaps.
                    let gap = layout.digit_origin(3).x - layout.pitch * 0.5;
                    sites.push(gap + ((seed >> 3) % 3) as f32);
                }
            }
        }
        Self { elapsed: 0, sites }
    }

    fn due(&self) -> Option<(usize, f32)> {
        let hz = u64::from(crate::FIXED_HZ);
        if self.elapsed == 0 || self.elapsed % hz != 0 {
            return None;
        }
        let slot = (self.elapsed / hz) as usize;
        Some((slot, *self.sites.get(slot)?))
    }

    fn step(&mut self, grove: &mut [Evergreen], world: &mut PhysicsWorld) {
        let hz = u64::from(crate::FIXED_HZ);
        for tree in grove {
            let local = self.elapsed - tree.slot as u64 * hz;
            let rate = START_RATES[tree.slot];
            for _ in local * rate / hz..(local + 1) * rate / hz {
                tree.grow_tick(world);
            }
        }
        self.elapsed += 1;
    }
}

enum Planting {
    Seed,
    Established,
}

/// Each new wood segment contributes at most one entry to each collection,
/// even after the old body has fallen out of the arena.
#[derive(Default)]
struct Recovery {
    sites: BTreeSet<(u64, [i32; 2])>,
    best_needle: BTreeMap<u64, u16>,
}

impl Recovery {
    fn new_wood(&mut self, wood: &Tissue, parent: u64) {
        // A surviving parent grows back into the same cell. Further segments
        // of the lost bough have new parents, so they continue this attempt.
        if wood.cell[0] != 0 && !self.sites.insert((parent, wood.cell)) {
            self.best_needle.insert(wood.id, 0);
        }
    }

    fn observe(&mut self, tissues: &[Tissue], parents: &BTreeMap<u64, &Tissue>, organism: u64) {
        if self.best_needle.is_empty() {
            return;
        }
        for fan in tissues
            .iter()
            .filter(|t| t.role == Role::Shoot && t.organism == organism && t.health > 0)
        {
            // A second cut farther out starts its own attempt. Credit only
            // the closest replacement between this fan and the trunk.
            let mut id = fan.id;
            while let Some(wood) = parents.get(&id) {
                if wood.role != Role::Wood || wood.cell[0] == 0 || wood.health == 0 {
                    break;
                }
                if let Some(best) = self.best_needle.get_mut(&wood.id) {
                    *best = (*best).max(fan.size);
                    break;
                }
                id = wood.id;
            }
        }
    }

    fn counts(&self) -> ClockBranchRecovery {
        ClockBranchRecovery {
            started: self.best_needle.len(),
            sprouted: self.best_needle.values().filter(|&&n| n > 0).count(),
            matured: self
                .best_needle
                .values()
                .filter(|&&n| n >= tree::MATURE)
                .count(),
        }
    }
}

pub(crate) struct Evergreen {
    slot: usize,
    initial_age: u64,
    plants: Plants,
    tree: Tree,
    brain: Conifer,
    imported: Admitted,
    wood: BTreeMap<u64, Branch>,
    offcuts: Vec<LooseWood>,
    /// The first board sawn on the stand and the original length of its half log.
    plank_stock: Option<(BodyId, f32)>,
    recovery: Recovery,
    anchors: BTreeMap<u64, JointId>,
    pulled: BTreeSet<u64>,
    roots: Vec<Tissue>,
    root_links: Vec<(Vec2, Vec2)>,
    fallen: usize,
    breaks: usize,
    /// A branch can come loose by shedding or by breaking under load.
    loose_wood: bool,
    growth: [u64; 3],
    queries: usize,
    catches_snow: bool,
    wet: usize,
}

/// The top end of a living leader, in the same pose as the wood collider.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Treetop {
    pub body: BodyId,
    pub feet: Vec2,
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
    pub recovery: ClockBranchRecovery,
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

fn site_clear(
    world: Option<&PhysicsWorld>,
    duck: Option<&crate::events::duck::DuckEvent>,
    floor: f32,
    x: f32,
    extra_excluded: &[PhysicsId],
) -> bool {
    // Leave room for the full crown before disturbing the bank.
    if let Some(duck) = duck {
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
    world.is_none_or(|world| {
        let top = floor + CROWN_HEIGHT;
        let bottom = floor + 0.01;
        let mut excluded = Vec::with_capacity(1 + extra_excluded.len());
        // The face catches snow only. On a shallow display the
        // crown's narrow tip sits in a gap between these cells.
        excluded.push(PhysicsId::new(
            crate::arena::ids::canonical::SNOW_DIGITS.start,
        ));
        excluded.extend_from_slice(extra_excluded);
        world.current_cuboid_is_clear(
            Vec2::new(x, (top + bottom) * 0.5),
            0.,
            Vec2::new(CROWN_RADIUS, (top - bottom) * 0.5),
            CollisionGroups::ALL,
            &excluded,
        )
    })
}

impl ClockState {
    pub(super) fn advance_grow_in(&mut self) -> bool {
        let Some(crate::events::ActiveEvent::Snow(storm)) = &mut self.active_event else {
            return false;
        };
        let Some(growth) = &mut storm.growth else {
            return false;
        };
        let Some(first) = self.grove.first() else {
            storm.growth = None;
            return false;
        };
        let world = self.arena.held_mut(Owner::Evergreen).unwrap();
        if let Some((slot, x)) = growth.due() {
            // A visitor can enter after the first seed. Skip a newly
            // occupied site without disturbing a tree that already grew.
            let floor = Layout::new(self.config.aspect_ratio).floor_y;
            if site_clear(Some(world), self.duck_visit.as_deref(), floor, x, &[])
                && let Ok(mut tree) =
                    Evergreen::new(slot, first.tree.support.generation, Planting::Seed)
            {
                tree.place(world, Vec2::new(x, floor));
                tree.catch_snow(world, true);
                self.grove.push(tree);
            }
        }
        growth.step(&mut self.grove, world);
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
        if layout.floor_y + CROWN_HEIGHT > layout.digit_band()[0]
            && outside + CROWN_RADIUS > layout.face_origin.x
        {
            layout.digit_origin(1).x - layout.pitch * 0.5
        } else {
            outside
        }
    }

    fn admit_evergreen_at(&mut self, x: f32) -> Result<(), Unavailable> {
        self.plant_at(x, Planting::Established)
    }

    pub(crate) fn seed_site(&self, seed: u64) -> Option<f32> {
        self.seed_site_excluding(seed, &[])
    }

    pub(crate) fn seed_site_excluding(
        &self,
        seed: u64,
        extra_excluded: &[PhysicsId],
    ) -> Option<f32> {
        let x = self.left_bank();
        let first = if seed & 1 == 0 { x } else { -x };
        [first, -first]
            .into_iter()
            .find(|&x| self.bank_clear_excluding(x, extra_excluded))
    }

    fn bank_clear(&self, x: f32) -> bool {
        self.bank_clear_excluding(x, &[])
    }

    fn bank_clear_excluding(&self, x: f32, extra_excluded: &[PhysicsId]) -> bool {
        site_clear(
            self.arena.world(),
            self.duck_visit.as_deref(),
            Layout::new(self.aspect_ratio()).floor_y,
            x,
            extra_excluded,
        )
    }

    pub(crate) fn plant_evergreen(&mut self, seed: u64) -> Result<GrowIn, Unavailable> {
        let x = self.seed_site(seed).ok_or(Unavailable::Placement)?;
        self.plant_at(x, Planting::Seed)?;
        Ok(GrowIn::new(Layout::new(self.aspect_ratio()), x, seed))
    }

    fn plant_at(&mut self, x: f32, planting: Planting) -> Result<(), Unavailable> {
        if !self.grove.is_empty() {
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
        let mut tree = Evergreen::new(0, self.arena.accounting().granted + 1, planting)?;
        let world = self.arena.claim_resident(Owner::Evergreen, layout);
        tree.place(world, origin);
        if matches!(self.active_event, Some(crate::events::ActiveEvent::Snow(_))) {
            tree.catch_snow(world, true);
        }
        self.grove.push(tree);
        self.sync_event_schedule();
        Ok(())
    }

    /// The first surviving tree, including the single-tree lab fixture.
    pub fn evergreen(&self) -> Option<EvergreenState> {
        Some(
            self.grove
                .first()?
                .inspect(self.arena.held(Owner::Evergreen)?),
        )
    }

    pub fn evergreens(&self) -> Vec<EvergreenState> {
        self.grove
            .iter()
            .map(|tree| tree.inspect(self.arena.held(Owner::Evergreen).unwrap()))
            .collect()
    }
}

impl Evergreen {
    fn body(&self, index: usize) -> BodyId {
        BodyId::new(
            PhysicsId::new(self.tree.support.body + index as u64),
            BodyRole::PRIMARY,
        )
    }

    pub(crate) fn ball(&self) -> BodyId {
        self.body(0)
    }

    fn plate(&self) -> BodyId {
        self.body(1)
    }

    fn soil(&self, world: &PhysicsWorld) -> Frame {
        let surface = Frame::of(world, self.ball());
        Frame {
            at: surface.point(SOIL_CENTER),
            ..surface
        }
    }

    fn inspect(&self, world: &PhysicsWorld) -> EvergreenState {
        let biology = self.plants.observe();
        let part = |body, tissue, half, attached, alive| Part {
            body,
            tissue,
            half,
            attached,
            alive,
            motion: world.motion(body).unwrap(),
            mass: world.body_mass(body).unwrap(),
        };
        EvergreenState {
            imported: self.imported.clone(),
            age: self.initial_age + biology.tick,
            paid_growth: self.growth,
            recovery: self.recovery.counts(),
            ball: part(self.ball(), None, SURFACE, false, false),
            plate: part(
                self.plate(),
                Some(self.imported.tissues[0]),
                Vec2::ZERO,
                !self.anchors.is_empty(),
                self.roots.iter().any(|t| t.health > 0),
            ),
            wood: self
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
                .chain(
                    self.offcuts
                        .iter()
                        .filter(|piece| world.contains_body(piece.body))
                        .map(|piece| part(piece.body, None, piece.half, false, false)),
                )
                .collect(),
            anchors: self
                .anchors
                .iter()
                .map(|(&id, &joint)| (id, joint))
                .collect(),
            pulled: self.pulled.len(),
            breaks: self.breaks,
            fallen: self.fallen,
            light_queries: self.queries,
            submerged_parts: self.wet,
            biology,
        }
    }

    pub(crate) fn summary(&self) -> engine_common::ClockEvergreen {
        let o = self.plants.observe();
        let mut reserves = [0; 3];
        for t in &o.tissues {
            for (sum, stored) in reserves.iter_mut().zip(t.stores) {
                *sum += stored;
            }
        }
        engine_common::ClockEvergreen {
            body: self.tree.support.body,
            organism: self.imported.organism,
            age: self.initial_age + o.tick,
            living: o.tissues.iter().filter(|t| t.health > 0).count(),
            tissues: o.tissues.len(),
            wood: self.wood.len() + self.offcuts.len(),
            recovery: self.recovery.counts(),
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

    fn new(slot: usize, generation: u64, planting: Planting) -> Result<Self, Unavailable> {
        let support = Support {
            body: root_body(slot),
            generation,
        };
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
            slot,
            initial_age,
            plants,
            tree,
            brain: Conifer::default(),
            imported,
            wood: BTreeMap::new(),
            offcuts: Vec::new(),
            plank_stock: None,
            recovery: Recovery::default(),
            anchors: BTreeMap::new(),
            pulled: BTreeSet::new(),
            roots: Vec::new(),
            root_links: Vec::new(),
            fallen: 0,
            breaks: 0,
            loose_wood: false,
            growth: [0; 3],
            queries: 0,
            catches_snow: false,
            wet: 0,
        })
    }
}

#[cfg(test)]
mod tests;
