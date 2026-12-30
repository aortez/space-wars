//! Living planetary Evergreen forests and renewable timber-for-fuel harvesting
//! for Spacewars planets (One World Scale: meters, tonnes, seconds, 18 m/s²).
//!
//! Uses the same canonical `engine_core::plants::tree::Conifer` biology,
//! `engine_rapier::tree` hinged `WOOD` `Beam` mechanics, `root_grip` soil
//! anchors, and mass-conserving `WoodShape::crosscut` timber splitting shared
//! with Garden Lab and Clock — adapted to curved, rotating, orbiting,
//! destructible Spacewars planets:
//!
//! - **Rooted in real planet terrain:** Each root tissue anchors the tree's
//!   root plate directly to the planet rigid body wherever solid terrain
//!   remains. Cratering or mining beneath the roots releases unsupported
//!   anchors; losing all anchors uproots and kills the tree, toppling it
//!   physically onto the surface.
//! - **Real destructible battlefield cover:** Every trunk and bough segment is
//!   a solid rigid body hinged with `WOOD` beams. Orbital lasers char branches
//!   and shield targets behind them; cannon blasts impart real radial impulse
//!   that snaps overloaded limbs into harvestable fallen timber; wind bends
//!   crowns via aerodynamic drag.
//! - **Live bough pruning & crosscutting (`J / RB`):** Standing grounded and
//!   steady empty-handed beside a prunable outer bough or free fallen log
//!   drives a handsaw cut (`1.2 s`). Pruning detaches a live outer bough while
//!   keeping the tree healthy so it regrows over 6 s biological ticks;
//!   crosscutting a free `150 kg` fallen log splits it with exact mass
//!   conservation into a grippable `75.0 kg` (`0.50 × 0.50 m`) timber fuel
//!   block accepted directly by `FuelPress` for `HeavyTank` rocket propellant.

use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::FRAC_PI_2;

use super::*;
use engine_core::plants::{
    self, Admitted, Environment, Exposure, Intent, Observation, Plants, Role, Support, Tissue,
    tree::{self, Balance, Conifer, Hold, MAX_LOAD, Mechanics, Senses, Tree},
};
use engine_material::{Beam, Connection, WOOD};
use engine_rapier::{
    tree::{self as structure, Crosscut, LooseWood, Shape as WoodShape},
    world::{
        AnchorSpec, BodyId, BodyKind, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec,
        CollisionGroups, ConnectionSpec, JointId, JointRole, PhysicsId, PhysicsWorld,
    },
};

/// Non-colliding `PhysicsId` range reserved for planetary Evergreen forests
/// (`47_000..50_071`, `256` IDs per tree slot × up to `MAX_PLANETARY_TREES`).
const EVERGREEN_ID_BASE: u64 = 47_000;
const EVERGREEN_SLOT_STRIDE: u64 = 256;
pub const MAX_PLANETARY_TREES: usize = 12;
const MAX_TREES_PER_PLANET: usize = 3;

const MAX_WOOD: usize = 96;
const MAX_ROOTS: usize = 35;
const MAX_FOLIAGE: usize = 64;
const MAX_TISSUES: usize = MAX_WOOD + MAX_ROOTS + MAX_FOLIAGE;
const EVERGREEN_SEED_SALT: u64 = 0x4556_4552_4752_454E;

/// Fixed-tick biological growth interval (`6.0 s` = `360` ticks, matching Clock
/// and Spacewars grass physiology cadence).
pub const EVERGREEN_BIOLOGY_INTERVAL_TICKS: u64 = 360;
/// Hold time (`J / RB`) to prune an outer bough at its base hinge.
pub const EVERGREEN_PRUNE_SECONDS: f32 = 1.2;
/// Hold time (`J / RB`) to crosscut a free fallen log into a fuel block.
pub const EVERGREEN_CROSSCUT_SECONDS: f32 = 1.2;
/// Maximum pilot-to-seam reach (m) for handsaw pruning / crosscutting on foot.
pub const EVERGREEN_SAW_REACH: f32 = 2.25;
/// Maximum target speed relative to planet surface (m/s) for safe handsawing.
const EVERGREEN_MAX_TARGET_SPEED: f32 = 0.85;
/// Minimum mass (tonnes = `70 kg`) for a timber offcut to count as rocket
/// fuel feedstock (`size=1` horizontal `Crosscut::Half` yields exact `75.0 kg`).
pub const EVERGREEN_FUEL_MIN_MASS: f32 = 0.070;
/// Exact `75.0 kg` fuel-press threshold matching `FuelPress` / `ORE` boulders.
pub const EVERGREEN_FUEL_BLOCK_MASS: f32 = 0.075;

/// Direct cannon shell armor-equivalent damage on an Evergreen wood segment.
pub(crate) const EVERGREEN_SHELL_DAMAGE: f32 = 65.0;
/// Laser pulse energy-to-char-damage scale on Evergreen wood segments.
pub(crate) const EVERGREEN_LASER_DAMAGE_SCALE: f32 = 14.0;
/// Accumulated char/impact damage that severs a `WOOD` branch hinge.
const EVERGREEN_BRANCH_SEVER_THRESHOLD: f32 = 55.0;
/// Peak radial velocity impulse (m/s) imparted by a cannon blast onto nearby
/// Evergreen branches (overloading `WOOD` hinges organically).
const EVERGREEN_BLAST_DV: f32 = 14.0;

fn cell([x, y]: [i32; 2]) -> Vec2 {
    Vec2::new(x as f32, y as f32)
}

fn slot_base(slot: usize) -> u64 {
    EVERGREEN_ID_BASE + (slot as u64) * EVERGREEN_SLOT_STRIDE
}

fn collider(body: BodyId) -> ColliderId {
    ColliderId::new(body.entity, ColliderRole::PRIMARY, 0)
}

#[derive(Clone, Copy)]
struct Frame {
    at: Vec2,
    angle: f32,
}

impl Frame {
    fn of(world: &PhysicsWorld, body: BodyId) -> Option<Self> {
        let motion = world.motion(body)?;
        Some(Self {
            at: motion.position,
            angle: motion.angle,
        })
    }

    fn point(self, v: Vec2) -> Vec2 {
        self.at + v.rotate_radians(self.angle)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Branch {
    pub(crate) body: BodyId,
    pub(crate) parent: u64,
    pub(crate) shape: WoodShape,
    pub(crate) foliage: Vec<Tissue>,
    pub(crate) alive: bool,
    pub(crate) char_damage: f32,
}

impl Branch {
    pub(crate) fn hinge(&self) -> JointId {
        JointId::new(self.body.entity, JointRole::new(1))
    }

    fn frame(&self, world: &PhysicsWorld) -> Option<Frame> {
        let center = Frame::of(world, self.body)?;
        let angle = center.angle - self.shape.rest.1;
        Some(Frame {
            at: center.at - self.shape.rest.0.rotate_radians(angle),
            angle,
        })
    }

    fn collider(&self) -> ColliderSpec {
        ColliderSpec {
            mass_properties: Some(self.shape.mass),
            friction: 0.85,
            restitution: 0.0,
            ..ColliderSpec::cuboid(
                collider(self.body),
                self.shape.width * 0.5,
                self.shape.length * 0.5,
            )
        }
    }

    fn beam(&self) -> Beam {
        Beam::new(self.shape.width, self.shape.width, self.shape.length)
    }
}

/// A hinged outer branch segment eligible for handsaw pruning at its base hinge.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PrunableBranch {
    pub(crate) body: BodyId,
    pub(crate) hinge_pos: Vec2,
    pub(crate) position: Vec2,
    pub(crate) yield_mass: f32,
}

/// Recorded weapon hit on an Evergreen wood segment (applied cleanly right
/// after `shots::settle` / `lasers::fire`, matching `DefenseHit`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct EvergreenHit {
    pub(crate) entity: PhysicsId,
    pub(crate) damage: f32,
    pub(crate) point: Vec2,
    pub(crate) direction: Vec2,
}

/// Recorded cannon blast near planetary Evergreen trees.
#[derive(Debug, Clone, Copy)]
pub(crate) struct EvergreenBlast {
    pub(crate) center: Vec2,
    pub(crate) radius: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EvergreenCutKind {
    PruneBough,
    CrosscutLog,
}

impl EvergreenCutKind {
    pub const fn duration(self) -> f32 {
        match self {
            Self::PruneBough => EVERGREEN_PRUNE_SECONDS,
            Self::CrosscutLog => EVERGREEN_CROSSCUT_SECONDS,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ActiveEvergreenCut {
    pub(crate) tree_slot: usize,
    pub(crate) target: BodyId,
    pub(crate) kind: EvergreenCutKind,
    pub(crate) cut: Option<Crosscut>,
    pub(crate) elapsed: f32,
    pub(crate) seam: Vec2,
    pub(crate) hand: Vec2,
}

/// Read-only HUD / render snapshot of a pilot's live handsaw interaction with
/// a planetary Evergreen branch or fallen log.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct EvergreenCutObservation {
    pub cutting: bool,
    pub ready_to_cut: bool,
    pub kind: EvergreenCutKind,
    pub progress: f32,
    pub target_position: Vec2,
    pub yield_mass: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seam: Option<Vec2>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hand: Option<Vec2>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_entity: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crosscut_fraction: Option<f32>,
}

/// Read-only summary of one living or felled planetary Evergreen tree.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct EvergreenTreeObservation {
    pub slot: usize,
    pub planet: usize,
    pub position: Vec2,
    pub angle: f32,
    pub rooted: bool,
    pub alive: bool,
    pub anchors: usize,
    pub pulled: usize,
    pub wood_segments: usize,
    pub live_wood: usize,
    pub breaks: usize,
    pub offcuts: usize,
    pub regrown_wood: usize,
}

/// Read-only snapshot of one harvested timber offcut block.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct EvergreenOffcutObservation {
    pub id: u64,
    pub tree_slot: usize,
    pub position: Vec2,
    pub angle: f32,
    pub half: Vec2,
    pub mass: f32,
}

struct PlanetHabitat {
    support: Support,
    supply: [u16; 2],
    light: BTreeMap<u64, u16>,
    probes: BTreeMap<[i32; 2], u16>,
    bare: BTreeSet<u64>,
    mechanics: Mechanics,
}

impl PlanetHabitat {
    fn at_rest(support: Support) -> Self {
        Self {
            support,
            supply: [1000, 1000],
            light: BTreeMap::new(),
            probes: BTreeMap::new(),
            bare: BTreeSet::new(),
            mechanics: Mechanics::default(),
        }
    }
}

impl Environment for PlanetHabitat {
    fn exposure(&self, t: &Tissue) -> Exposure {
        let dirt_contact = t.role == Role::Root
            && !self.bare.contains(&t.id)
            && t.cell[1] <= 0
            && self.supply[1] > 0;
        Exposure {
            dirt_contact,
            nutrients: if dirt_contact { self.supply[0] } else { 0 },
            water: if dirt_contact { self.supply[1] } else { 0 },
            light: self.light.get(&t.id).copied().unwrap_or(0),
            ..Default::default()
        }
    }

    fn support_valid(&self, support: Option<Support>, _: [i32; 2]) -> bool {
        support == Some(self.support)
    }

    fn space_available(&self, c: [i32; 2], role: Role, _: u16) -> bool {
        match role {
            Role::Root => self.supply[1] > 0 && c[1] <= 0 && c[0].abs() <= 6 && c[1] >= -6,
            Role::Wood | Role::Shoot | Role::Cone => c[1] > 0,
            _ => false,
        }
    }
}

impl Senses for PlanetHabitat {
    fn soil(&self, c: [i32; 2]) -> Option<[u16; 2]> {
        (self.supply[1] > 0 && c[1] <= 0 && c[0].abs() <= 6 && c[1] >= -6).then_some(self.supply)
    }

    fn light(&self, c: [i32; 2]) -> Option<u16> {
        self.probes.get(&c).copied()
    }

    fn balance(&self, id: u64) -> Option<Balance> {
        self.mechanics.balance.get(&id).copied()
    }

    fn hold(&self, id: u64) -> Option<Hold> {
        self.mechanics.holds.get(&id).copied()
    }
}

#[derive(Clone)]
pub(crate) struct PlanetaryEvergreen {
    pub(crate) slot: usize,
    pub(crate) planet: usize,
    pub(crate) planet_body: BodyId,
    plants: Plants,
    tree: Tree,
    brain: Conifer,
    imported: Admitted,
    pub(crate) wood: BTreeMap<u64, Branch>,
    pub(crate) offcuts: Vec<LooseWood>,
    pub(crate) anchors: BTreeMap<u64, JointId>,
    pub(crate) pulled: BTreeSet<u64>,
    roots: Vec<Tissue>,
    pub(crate) breaks: usize,
    pub(crate) regrown_wood: usize,
    pub(crate) loose_wood: bool,
    next_wood_index: usize,
    bio_tick_accum: u64,
    orbiting: bool,
    initial_wood_cells: BTreeSet<(u64, [i32; 2])>,
}

impl std::fmt::Debug for PlanetaryEvergreen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlanetaryEvergreen")
            .field("slot", &self.slot)
            .field("planet", &self.planet)
            .field("anchors", &self.anchors.len())
            .field("wood", &self.wood.len())
            .field("offcuts", &self.offcuts.len())
            .field("breaks", &self.breaks)
            .finish()
    }
}

impl PlanetaryEvergreen {
    pub(crate) fn plate(&self) -> BodyId {
        BodyId::new(PhysicsId::new(slot_base(self.slot)), BodyRole::PRIMARY)
    }

    fn wood_body(&self, index: usize) -> BodyId {
        BodyId::new(
            PhysicsId::new(slot_base(self.slot) + 1 + index as u64),
            BodyRole::PRIMARY,
        )
    }

    fn offcut_body(&self, wood_body: BodyId) -> BodyId {
        let index = wood_body.entity.value() - slot_base(self.slot) - 1;
        BodyId::new(
            PhysicsId::new(slot_base(self.slot) + 1 + MAX_WOOD as u64 + index),
            BodyRole::PRIMARY,
        )
    }

    fn dynamic_spec(&self, position: Vec2, angle: f32, velocity: Vec2, omega: f32) -> BodySpec {
        BodySpec {
            kind: BodyKind::Dynamic,
            position,
            angle,
            linear_velocity: velocity,
            angular_velocity: omega,
            linear_damping: if self.orbiting { 0.0 } else { structure::DRAG },
            angular_damping: structure::DRAG,
            can_sleep: !self.orbiting,
            ccd_enabled: !self.orbiting,
            additional_solver_iterations: 4,
            ..Default::default()
        }
    }

    pub(crate) fn rooted(&self, world: &PhysicsWorld) -> bool {
        self.anchors.values().any(|&j| world.contains_joint(j))
    }

    pub(crate) fn connected<'a>(&'a self, world: &PhysicsWorld, mut branch: &'a Branch) -> bool {
        if !self.loose_wood {
            return true;
        }
        loop {
            if !world.contains_joint(branch.hinge()) {
                return false;
            }
            let Some(parent) = self.wood.get(&branch.parent) else {
                return true;
            };
            branch = parent;
        }
    }

    /// Free single-segment logs that parted from their parent and carry no
    /// hinged children, ready to be crosscut into grippable fuel blocks.
    pub(crate) fn loose_segments<'a>(
        &'a self,
        world: &'a PhysicsWorld,
    ) -> impl Iterator<Item = BodyId> + 'a {
        self.wood.iter().filter_map(move |(&id, branch)| {
            (self.loose_wood
                && world.contains_body(branch.body)
                && !world.contains_joint(branch.hinge())
                && !self
                    .wood
                    .values()
                    .any(|b| b.parent == id && world.contains_joint(b.hinge())))
            .then_some(branch.body)
        })
    }

    fn new_established(
        slot: usize,
        planet: usize,
        planet_body: BodyId,
        orbiting: bool,
    ) -> Option<Self> {
        let support = Support {
            body: slot_base(slot),
            generation: 1,
        };
        let mut config = plants::grass::physiology();
        config.max_tissues = MAX_TISSUES;
        config.max_organisms = MAX_WOOD + 1;
        let mut plants = Plants::new(config, tree::GROWN_SEED).ok()?;
        let tree = Tree::new(tree::Traits::default(), [0, 0], [0, 1], support).ok()?;
        let saved = tree::grown_conifer();
        if saved.policy != tree::POLICY {
            return None;
        }
        let imported = plants
            .admit(
                &saved,
                [0, 0],
                Some(support),
                &PlanetHabitat::at_rest(support),
            )
            .ok()?;
        Some(Self {
            slot,
            planet,
            planet_body,
            plants,
            tree,
            brain: Conifer::default(),
            imported,
            wood: BTreeMap::new(),
            offcuts: Vec::new(),
            anchors: BTreeMap::new(),
            pulled: BTreeSet::new(),
            roots: Vec::new(),
            breaks: 0,
            regrown_wood: 0,
            loose_wood: false,
            next_wood_index: 0,
            bio_tick_accum: 0,
            orbiting,
            initial_wood_cells: BTreeSet::new(),
        })
    }

    fn place(
        &mut self,
        world: &mut PhysicsWorld,
        planet_terrain: &crate::terrain::PlanetTerrain,
        origin_world: Vec2,
        up_world: Vec2,
        frame: motion::SurfaceFrame,
    ) -> bool {
        let o = self.plants.observe();
        let by_id: BTreeMap<_, _> = o.tissues.iter().map(|t| (t.id, t)).collect();
        let parents: BTreeMap<_, _> = o.connections.iter().map(|&(p, c)| (c, by_id[&p])).collect();
        let roots: Vec<_> = o
            .tissues
            .iter()
            .filter(|t| t.role == Role::Root)
            .map(|t| (t, parents.get(&t.id).copied()))
            .collect();
        if roots.is_empty() {
            return false;
        }
        let angle = rotation_for_direction(up_world);
        let plate_col = ColliderSpec {
            mass_properties: Some(structure::root_mass(cell, Vec2::ZERO, &roots)),
            sensor: true,
            collision_groups: CollisionGroups::NONE,
            ..ColliderSpec::cuboid(collider(self.plate()), 0.25, 0.25)
        };
        let vel = motion::point_velocity(frame, origin_world);
        if !world.insert_body(
            self.plate(),
            self.dynamic_spec(origin_world, angle, vel, frame.angular_velocity),
            &[plate_col],
        ) {
            return false;
        }
        self.sync(world, Some(planet_terrain));
        // Require at least 4 genuine bedrock/soil root anchors so a tree never
        // floats in mid-air or hangs off a single cliff corner.
        if self.anchors.len() < 4 {
            self.remove(world, None);
            return false;
        }
        // Record initial wood cells so regrowth into a pruned/broken site can
        // be tracked accurately.
        for (&id, b) in &self.wood {
            if let Some(t) = by_id.get(&id) {
                self.initial_wood_cells.insert((b.parent, t.cell));
            }
        }
        true
    }

    fn sync(
        &mut self,
        world: &mut PhysicsWorld,
        planet_terrain: Option<&crate::terrain::PlanetTerrain>,
    ) {
        let o = self.plants.observe();
        let by_id: BTreeMap<_, _> = o.tissues.iter().map(|t| (t.id, t)).collect();
        let parents: BTreeMap<_, _> = o.connections.iter().map(|&(p, c)| (c, by_id[&p])).collect();
        let roots: Vec<_> = o
            .tissues
            .iter()
            .filter(|t| t.role == Role::Root)
            .map(|t| (t, parents.get(&t.id).copied()))
            .collect();
        self.sync_plate(world, &roots, planet_terrain);

        for (&id, b) in &mut self.wood {
            let tissue = by_id.get(&id);
            b.alive = tissue.is_some_and(|t| t.health > 0);
            if tissue.is_none()
                && by_id.contains_key(&b.parent)
                && world.remove_connection(b.hinge())
            {
                self.loose_wood = true;
            }
        }

        for t in o.tissues.iter().filter(|t| t.role == Role::Wood) {
            let Some(&parent) = parents.get(&t.id) else {
                continue;
            };
            let on: Vec<_> = o
                .tissues
                .iter()
                .filter(|c| {
                    matches!(c.role, Role::Shoot | Role::Cone)
                        && parents.get(&c.id).is_some_and(|p| p.id == t.id)
                })
                .collect();
            let shape = structure::wood_shape(cell, t, parent, &on);
            let foliage: Vec<Tissue> = on.into_iter().cloned().collect();
            if let Some(b) = self.wood.get_mut(&t.id) {
                b.foliage = foliage;
                if b.shape != shape {
                    b.shape = shape;
                    if world.contains_body(b.body) {
                        let _ =
                            world.replace_colliders(b.body, ColliderRole::PRIMARY, &[b.collider()]);
                        world.refresh_mass_properties(b.body);
                        if world.contains_joint(b.hinge()) {
                            let _ = world.reshape_connection(b.hinge(), b.beam());
                        }
                    }
                }
                continue;
            }
            if self.next_wood_index >= MAX_WOOD {
                continue;
            }
            let (holder, frame) = if let Some(p) = self.wood.get(&parent.id) {
                let Some(f) = p.frame(world) else {
                    continue;
                };
                (p.body, f)
            } else {
                let Some(f) = Frame::of(world, self.plate()) else {
                    continue;
                };
                (self.plate(), f)
            };
            let Some(holder_motion) = world.motion(holder) else {
                continue;
            };
            let center = frame.point(shape.rest.0);
            let Some(center_vel) = world.velocity_at_point(holder, center) else {
                continue;
            };
            let body = self.wood_body(self.next_wood_index);
            self.next_wood_index += 1;
            let b = Branch {
                body,
                parent: parent.id,
                shape,
                foliage,
                alive: t.health > 0,
                char_damage: 0.0,
            };
            if !world.insert_body(
                b.body,
                self.dynamic_spec(
                    center,
                    shape.rest.1 + frame.angle,
                    center_vel,
                    holder_motion.angular_velocity,
                ),
                &[b.collider()],
            ) {
                continue;
            }
            world.join_piece(b.body.entity, self.plate().entity.value());
            if holder == self.plate() {
                world.pass_through(b.body.entity, self.planet_body.entity);
            }
            let root = frame.point(cell(parent.cell));
            if world
                .insert_connection(
                    b.hinge(),
                    ConnectionSpec {
                        root_body: holder,
                        body: b.body,
                        root,
                        axis: frame.point(cell(t.cell)) - root,
                        connection: Connection::new(WOOD, b.beam()).expect("valid wood beam"),
                        bends: true,
                    },
                )
                .is_err()
            {
                world.remove_entity(b.body.entity);
                continue;
            }
            if t.organism == self.imported.organism
                && self.initial_wood_cells.contains(&(parent.id, t.cell))
            {
                self.regrown_wood = self.regrown_wood.saturating_add(1);
            }
            self.wood.insert(t.id, b);
        }
    }

    fn sync_plate(
        &mut self,
        world: &mut PhysicsWorld,
        roots: &[(&Tissue, Option<&Tissue>)],
        planet_terrain: Option<&crate::terrain::PlanetTerrain>,
    ) {
        if roots.is_empty() || !world.contains_body(self.plate()) {
            return;
        }
        let changed = self.roots.len() != roots.len()
            || roots
                .iter()
                .zip(&self.roots)
                .any(|((t, _), old)| (t.id, t.size) != (old.id, old.size));
        if changed && !self.roots.is_empty() {
            let plate_col = ColliderSpec {
                mass_properties: Some(structure::root_mass(cell, Vec2::ZERO, roots)),
                sensor: true,
                collision_groups: CollisionGroups::NONE,
                ..ColliderSpec::cuboid(collider(self.plate()), 0.25, 0.25)
            };
            let _ = world.replace_colliders(self.plate(), ColliderRole::PRIMARY, &[plate_col]);
            world.refresh_mass_properties(self.plate());
        }
        self.roots = roots.iter().map(|(t, _)| (*t).clone()).collect();
        self.pulled
            .retain(|id| self.roots.iter().any(|t| t.id == *id));
        self.anchors.retain(|id, joint| {
            if self.roots.iter().any(|t| t.id == *id) {
                return true;
            }
            world.remove_connection(*joint);
            false
        });
        let Some(plate) = Frame::of(world, self.plate()) else {
            return;
        };
        for &(t, parent) in roots {
            if self.anchors.contains_key(&t.id) || self.pulled.contains(&t.id) {
                continue;
            }
            let at = plate.point(cell(t.cell));
            if let Some(pt) = planet_terrain {
                let in_solid = world
                    .world_point_to_body(self.planet_body, at)
                    .and_then(|local| pt.geometry.source_cell(&pt.field, local))
                    .is_some();
                if !in_solid {
                    continue;
                }
            } else {
                continue;
            }
            let Some(joint) = (1..=MAX_ROOTS as u32)
                .map(|i| JointId::new(self.plate().entity, JointRole::new(i)))
                .find(|j| !world.contains_joint(*j))
            else {
                continue;
            };
            let axis = parent
                .map_or(-Vec2::Y, |p| cell(t.cell) - cell(p.cell))
                .rotate_radians(plate.angle);
            if world
                .insert_anchor(
                    joint,
                    AnchorSpec {
                        support: self.planet_body,
                        body: self.plate(),
                        at,
                        axis,
                        connection: structure::root_grip(t.size),
                    },
                )
                .is_ok()
            {
                self.anchors.insert(t.id, joint);
            }
        }
    }

    pub(crate) fn separate(&mut self, world: &mut PhysicsWorld, joint: JointId) -> bool {
        if let Some((&id, _)) = self.anchors.iter().find(|(_, j)| **j == joint) {
            world.remove_connection(joint);
            self.anchors.remove(&id);
            self.pulled.insert(id);
            if self.anchors.is_empty() {
                // Uprooted tree loses all root contact and dies biologically;
                // release pass-through on the trunk base so it tumbles honestly
                // onto the planet surface.
                for r in &self.roots {
                    self.pulled.insert(r.id);
                }
                for b in self.wood.values() {
                    if !self.wood.contains_key(&b.parent) {
                        let _ = world.remove_pass_through(b.body.entity, self.planet_body.entity);
                    }
                }
                let o = self.plants.observe();
                for t in self.tree.own(&o) {
                    let _ = self.plants.damage(t.id, 100);
                }
                self.sync(world, None);
            }
            return true;
        }
        if let Some((&id, b)) = self.wood.iter().find(|(_, b)| b.hinge() == joint) {
            world.remove_connection(joint);
            self.breaks = self.breaks.saturating_add(1);
            self.loose_wood = true;
            let o = self.plants.observe();
            if o.connections.contains(&(b.parent, id)) {
                let _ = self.plants.detach(b.parent, id);
            }
            return true;
        }
        false
    }

    /// Release any root anchor whose supporting terrain cell was cratered or
    /// excavated away in the most recent `terrain::commit`.
    fn release_unsupported_roots(
        &mut self,
        world: &mut PhysicsWorld,
        planet_terrain: &crate::terrain::PlanetTerrain,
    ) {
        let mut lost = Vec::new();
        for (&_id, &joint) in &self.anchors {
            let supported = world.connection_pose(joint).is_some_and(|(at, angle)| {
                let axis = Vec2::from_radians(angle);
                [0.0_f32, 0.08, -0.08].into_iter().any(|offset| {
                    world
                        .world_point_to_body(self.planet_body, at + axis * offset)
                        .and_then(|local| {
                            planet_terrain
                                .geometry
                                .source_cell(&planet_terrain.field, local)
                        })
                        .is_some()
                })
            });
            if !supported {
                lost.push(joint);
            }
        }
        for joint in lost {
            self.separate(world, joint);
        }
    }

    /// Re-group detached branch pieces so broken limbs stop colliding only with
    /// their own intact sub-bough while colliding honestly with the standing
    /// tree and ground once clear.
    fn settle_fragments(&mut self, world: &mut PhysicsWorld) {
        if !self.loose_wood {
            return;
        }
        let mut pieces = BTreeMap::new();
        for (&id, b) in &self.wood {
            let piece = if world.contains_joint(b.hinge()) {
                pieces.get(&b.parent).copied().unwrap_or(0)
            } else {
                id
            };
            pieces.insert(id, piece);
        }
        let boxes: Vec<_> = self
            .wood
            .iter()
            .filter_map(|(id, b)| {
                let (min, max) = world.body_solid_bounds(b.body)?;
                Some((pieces[id], b.body.entity, min, max))
            })
            .collect();
        let mut touching = BTreeSet::new();
        for &(piece, entity, min, max) in &boxes {
            if piece == 0 {
                continue;
            }
            let next = self.wood[&piece].body.entity.value();
            let old = world.piece_of(entity);
            if old == Some(next) {
                continue;
            }
            if boxes.iter().any(|&(p, e, lo, hi)| {
                p != piece
                    && min.x < hi.x
                    && max.x > lo.x
                    && min.y < hi.y
                    && max.y > lo.y
                    && world.piece_of(e) == old
            }) {
                touching.insert(piece);
            }
        }
        for &(piece, entity, _, _) in &boxes {
            if piece != 0 && !touching.contains(&piece) {
                world.join_piece(entity, self.wood[&piece].body.entity.value());
            }
        }
        self.offcuts.retain(|p| world.contains_body(p.body));
    }

    fn measure_planetary_mechanics(
        &self,
        world: &PhysicsWorld,
        o: &Observation,
        planet_center: Vec2,
    ) -> Mechanics {
        let mut mechanics = Mechanics::default();
        let Some(roots_motion) = world.motion(self.plate()) else {
            return mechanics;
        };
        let thousandths = |v: f32| (v * 1000.0).round();
        let hold = |joint: JointId| {
            let state = world.connection(joint)?;
            state.failure.is_none().then(|| Hold {
                load: thousandths(state.load.utilization).clamp(0.0, f32::from(MAX_LOAD)) as u16,
                integrity: thousandths(state.connection.integrity()).clamp(0.0, 1000.0) as u16,
            })
        };
        let mut balance = Balance {
            lost: self.pulled.len() as u16,
            ..Balance::default()
        };
        let mut mass = 0.0_f32;
        let mut moment = Vec2::ZERO;
        for t in self.tree.own(o) {
            if let Some(b) = self.wood.get(&t.id) {
                if let Some(h) = hold(b.hinge()) {
                    balance.hinge_load = balance.hinge_load.max(h.load);
                    mechanics.holds.insert(t.id, h);
                }
                if let (Some(m), Some(c)) = (world.body_mass(b.body), world.center_of_mass(b.body))
                {
                    mass += m;
                    moment += c * m;
                }
            }
        }
        for (&tissue, &anchor) in &self.anchors {
            if let Some(h) = hold(anchor) {
                balance.anchors = balance.anchors.saturating_add(1);
                balance.anchor_load = balance.anchor_load.max(h.load);
                balance.capacity = balance.capacity.saturating_add(u32::from(h.integrity));
                balance.failing = balance.failing.saturating_add(u16::from(h.load > 1000));
                mechanics.holds.insert(tissue, h);
            }
        }
        balance.mass = thousandths(mass).clamp(0.0, u32::MAX as f32) as u32;
        let radial = roots_motion.position - planet_center;
        if radial.length_squared() > 1e-4 {
            let up = radial.normalized();
            let across = Vec2::new(up.y, -up.x);
            let tree_up = Vec2::Y.rotate_radians(roots_motion.angle);
            let clockwise = -libm::atan2f(up.x * tree_up.y - up.y * tree_up.x, up.dot(tree_up));
            balance.lean = Some(thousandths(clockwise) as i16);
            if mass > 0.0 {
                let offset = moment / mass - roots_motion.position;
                let read = |v: f32| thousandths(v).clamp(i32::MIN as f32, i32::MAX as f32) as i32;
                balance.center = Some([read(offset.dot(up)), read(offset.dot(across))]);
            }
        }
        mechanics.balance.insert(self.imported.organism, balance);
        mechanics
    }

    /// Advance one biological growth/regrowth tick (`6.0 s` interval) using
    /// live Spacewars sun direction and planetary root support.
    fn step_biology(
        &mut self,
        world: &mut PhysicsWorld,
        planet_terrain: Option<&crate::terrain::PlanetTerrain>,
        planet_center: Vec2,
        sun_pos: Option<Vec2>,
    ) {
        let Some(plate) = Frame::of(world, self.plate()) else {
            return;
        };
        let o = self.plants.observe();
        let radial_up = (plate.at - planet_center).normalized();
        let light_level: u16 = if let Some(sun) = sun_pos {
            let to_sun = (sun - plate.at).normalized();
            let cos_inc = radial_up.dot(to_sun).clamp(-0.2, 1.0);
            ((cos_inc.max(0.18)) * 960.0).clamp(180.0, 1000.0) as u16
        } else {
            920
        };
        let mut env = PlanetHabitat {
            support: self.tree.support,
            supply: if self.rooted(world) {
                [900, 900]
            } else {
                [0, 0]
            },
            light: BTreeMap::new(),
            probes: BTreeMap::new(),
            bare: self.pulled.clone(),
            mechanics: self.measure_planetary_mechanics(world, &o, planet_center),
        };
        for t in &o.tissues {
            if t.role == Role::Shoot && t.health > 0 {
                env.light.insert(t.id, light_level);
            }
        }
        for c in self.tree.probes(&o, &env) {
            env.probes.insert(c, light_level);
        }
        let mut intents = self.tree.plan(&o, &env, &env, &mut self.brain).intents;
        let mut wood_rem = MAX_WOOD.saturating_sub(self.next_wood_index);
        let mut roots_rem = MAX_ROOTS.saturating_sub(self.roots.len());
        let mut foliage_rem =
            MAX_FOLIAGE.saturating_sub(self.wood.values().map(|b| b.foliage.len()).sum::<usize>());
        intents.retain(|i| match i {
            Intent::Release { .. } => false,
            Intent::Grow { role, .. } => {
                let left = match role {
                    Role::Wood => &mut wood_rem,
                    Role::Root => &mut roots_rem,
                    _ => &mut foliage_rem,
                };
                if *left == 0 {
                    return false;
                }
                *left -= 1;
                true
            }
            _ => true,
        });
        if self.plants.tick(o.tick, false, 1, &intents, &env).is_ok() {
            let after = self.plants.observe();
            if self.breaks > 0 {
                let fragments = after
                    .tissues
                    .iter()
                    .map(|t| t.organism)
                    .filter(|&id| id != self.imported.organism);
                let (_, gone) = tree::withered_fragments(&after, fragments);
                if !gone.is_empty() {
                    let _ = self.plants.remove_many(&gone);
                }
            }
            self.sync(world, planet_terrain);
        }
    }

    /// Choose the best `Crosscut` for a free `loose_segments` log so horizontal
    /// `1.0 m` (`150 kg`) boughs split cleanly into `75.0 kg` fuel blocks and
    /// longer diagonal logs split into carryable `<= 106 kg` blocks.
    pub(crate) fn best_crosscut(
        &self,
        world: &PhysicsWorld,
        body: BodyId,
    ) -> Option<(Crosscut, f32)> {
        if !self.loose_segments(world).any(|b| b == body) {
            return None;
        }
        let branch = self.wood.values().find(|b| b.body == body)?;
        let offcut_body = self.offcut_body(body);
        if world.contains_entity(offcut_body.entity) || branch.shape.length < 0.95 {
            return None;
        }
        for choice in [Crosscut::Half, Crosscut::Quarter] {
            if branch.shape.length * (1.0 - choice.fraction()) >= 1.0 {
                continue;
            }
            let (base, _) = branch.shape.crosscut(choice);
            if base.mass.mass >= EVERGREEN_FUEL_MIN_MASS && base.mass.mass <= 0.115 {
                return Some((choice, base.mass.mass));
            }
        }
        None
    }

    /// Crosscut a free fallen `loose_segments` log into an exact mass-conserving
    /// grippable `LooseWood` timber fuel block + shortened needle-bearing tip.
    pub(crate) fn split_log(
        &mut self,
        world: &mut PhysicsWorld,
        terrain_wood: &mut BTreeMap<PhysicsId, LooseWood>,
        body: BodyId,
        cut: Crosscut,
    ) -> Option<LooseWood> {
        if !self.loose_segments(world).any(|b| b == body) {
            return None;
        }
        let (&id, branch) = self.wood.iter().find(|(_, b)| b.body == body)?;
        let piece_body = self.offcut_body(body);
        if world.contains_entity(piece_body.entity) {
            return None;
        }
        let (base, tip) = branch.shape.crosscut(cut);
        let motion = world.motion(body)?;
        let axis = Vec2::Y.rotate_radians(motion.angle);
        let origin = motion.position + axis * (base.length * 0.5);
        let tip_vel =
            world.velocity_at_point(body, origin + tip.mass.center.rotate_radians(motion.angle))?;
        let position = motion.position - axis * (tip.length * 0.5);
        let base_vel = world.velocity_at_point(body, position)?;
        let piece = LooseWood {
            body: piece_body,
            half: Vec2::new(base.length, base.width) * 0.5,
            rounded: false,
        };
        let mut col = ColliderSpec::cuboid(collider(piece_body), piece.half.x, piece.half.y);
        col.density = base.mass.mass / (4.0 * piece.half.x * piece.half.y);
        col.friction = 0.9;
        col.restitution = 0.0;
        let spec = self.dynamic_spec(
            position,
            motion.angle + FRAC_PI_2,
            base_vel,
            motion.angular_velocity,
        );
        if !world.insert_body(piece_body, spec, &[col]) {
            return None;
        }
        let branch = self.wood.get_mut(&id)?;
        branch.shape = tip;
        let _ = world.replace_colliders(body, ColliderRole::PRIMARY, &[branch.collider()]);
        world.refresh_mass_properties(body);
        let _ = world.set_pose(body, origin, motion.angle, true);
        let _ = world.set_velocity(body, tip_vel, motion.angular_velocity, true);
        self.offcuts.push(piece);
        terrain_wood.insert(piece_body.entity, piece);
        Some(piece)
    }

    /// List outer leaf-tip boughs (never trunk/leader) whose base hinge can be
    /// cleanly pruned on foot (either on the standing living crown or on a
    /// detached multi-segment fallen bough).
    pub(crate) fn prunable_branches(
        &self,
        world: &PhysicsWorld,
        frame: motion::SurfaceFrame,
    ) -> Vec<PrunableBranch> {
        let rooted = self.rooted(world);
        let connected_wood = if rooted {
            self.wood
                .values()
                .filter(|b| self.connected(world, b))
                .count()
        } else {
            0
        };
        let mut out = Vec::new();
        for (&id, branch) in &self.wood {
            if branch.shape.rest.0.x.abs() <= 0.1 || !world.contains_joint(branch.hinge()) {
                continue;
            }
            if !self.wood.contains_key(&branch.parent) {
                continue;
            }
            if self
                .wood
                .values()
                .any(|child| child.parent == id && world.contains_joint(child.hinge()))
            {
                continue;
            }
            if !world.joints_on(branch.body).all(|j| j == branch.hinge()) {
                continue;
            }
            if world.contains_entity(self.offcut_body(branch.body).entity)
                || branch.shape.length < 0.95
            {
                continue;
            }
            let Some(yield_mass) =
                [Crosscut::Half, Crosscut::Quarter]
                    .into_iter()
                    .find_map(|choice| {
                        (branch.shape.length * (1.0 - choice.fraction()) < 1.0).then(|| {
                            let (base, _) = branch.shape.crosscut(choice);
                            (base.mass.mass >= EVERGREEN_FUEL_MIN_MASS && base.mass.mass <= 0.115)
                                .then_some(base.mass.mass)
                        })?
                    })
            else {
                continue;
            };
            let standing = rooted && self.connected(world, branch);
            if standing && connected_wood < 10 {
                continue;
            }
            let Some(pose) = world.motion(branch.body) else {
                continue;
            };
            let surf_vel = motion::point_velocity(frame, pose.position);
            if (pose.linear_velocity - surf_vel).length() > EVERGREEN_MAX_TARGET_SPEED
                || (pose.angular_velocity - frame.angular_velocity).abs() > 1.0
            {
                continue;
            }
            let axis = Vec2::Y.rotate_radians(pose.angle);
            let hinge_pos = pose.position - axis * (branch.shape.length * 0.5);
            out.push(PrunableBranch {
                body: branch.body,
                hinge_pos,
                position: pose.position,
                yield_mass,
            });
        }
        out
    }

    /// Sever an eligible outer leaf-tip branch's parent hinge through canonical
    /// `separate` (updating live Rapier joints and plant biology so the standing
    /// tree stays healthy and can regrow into the freed cell).
    pub(crate) fn prune_branch(&mut self, world: &mut PhysicsWorld, body: BodyId) -> bool {
        let Some((&id, branch)) = self.wood.iter().find(|(_, b)| b.body == body) else {
            return false;
        };
        if branch.shape.rest.0.x.abs() <= 0.1
            || !world.contains_joint(branch.hinge())
            || !self.wood.contains_key(&branch.parent)
            || self
                .wood
                .values()
                .any(|child| child.parent == id && world.contains_joint(child.hinge()))
            || !world.joints_on(branch.body).all(|j| j == branch.hinge())
        {
            return false;
        }
        let hinge = branch.hinge();
        let parent_body = self.wood[&branch.parent].body;
        let on_ground = !self.connected(world, &self.wood[&branch.parent]);
        self.separate(world, hinge);
        let detached = !world.contains_joint(hinge);
        if detached
            && on_ground
            && let (Some(bm), Some(pm), Some(mb), Some(mp)) = (
                world.motion(body),
                world.motion(parent_body),
                world.body_mass(body),
                world.body_mass(parent_body),
            )
            && mp > 0.0
        {
            // Momentum-conserving saw-kerf nudge so fallen segments separate cleanly.
            let axis = Vec2::Y.rotate_radians(bm.angle);
            let dv = 0.45;
            let _ = world.set_velocity(
                body,
                bm.linear_velocity + axis * dv,
                bm.angular_velocity,
                true,
            );
            let _ = world.set_velocity(
                parent_body,
                pm.linear_velocity - axis * (dv * (mb / mp)),
                pm.angular_velocity,
                true,
            );
        }
        detached
    }

    fn remove(
        &self,
        world: &mut PhysicsWorld,
        mut terrain_wood: Option<&mut BTreeMap<PhysicsId, LooseWood>>,
    ) {
        for b in self.wood.values() {
            world.remove_entity(b.body.entity);
        }
        for p in &self.offcuts {
            world.remove_entity(p.body.entity);
            if let Some(wood) = terrain_wood.as_deref_mut() {
                wood.remove(&p.body.entity);
            }
        }
        world.remove_entity(self.plate().entity);
    }

    pub(crate) fn observe(&self, world: &PhysicsWorld) -> Option<EvergreenTreeObservation> {
        let plate = world.motion(self.plate())?;
        let o = self.plants.observe();
        let live_wood = o
            .tissues
            .iter()
            .filter(|t| {
                t.organism == self.imported.organism && t.role == Role::Wood && t.health > 0
            })
            .count();
        Some(EvergreenTreeObservation {
            slot: self.slot,
            planet: self.planet,
            position: plate.position,
            angle: plate.angle,
            rooted: self.rooted(world),
            alive: live_wood > 0,
            anchors: self.anchors.len(),
            pulled: self.pulled.len(),
            wood_segments: self.wood.len(),
            live_wood,
            breaks: self.breaks,
            offcuts: self
                .offcuts
                .iter()
                .filter(|p| world.contains_body(p.body))
                .count(),
            regrown_wood: self.regrown_wood,
        })
    }
}

/// Terrain-owned registry of all living and felled planetary Evergreen trees.
#[derive(Debug, Clone, Default)]
pub(crate) struct EvergreenForest {
    pub(crate) trees: Vec<PlanetaryEvergreen>,
    pub(crate) hits: Vec<EvergreenHit>,
    pub(crate) blasts: Vec<EvergreenBlast>,
    pub(crate) total_prunes: u32,
    pub(crate) total_crosscuts: u32,
}

impl EvergreenForest {
    pub(crate) fn is_empty(&self) -> bool {
        self.trees.is_empty()
    }

    /// Iterator over root plate and branch bodies (excluding `offcuts`, which
    /// already live in `terrain.wood` and receive gravity/water/drag there).
    pub(crate) fn non_offcut_bodies<'a>(
        &'a self,
        world: &'a PhysicsWorld,
    ) -> impl Iterator<Item = BodyId> + 'a {
        self.trees.iter().flat_map(move |tree| {
            let plate = world.contains_body(tree.plate()).then_some(tree.plate());
            plate.into_iter().chain(
                tree.wood
                    .values()
                    .filter(move |b| world.contains_body(b.body))
                    .map(|b| b.body),
            )
        })
    }

    /// Iterator over branch bodies only (for wind drag and water buoyancy).
    pub(crate) fn branch_bodies<'a>(
        &'a self,
        world: &'a PhysicsWorld,
    ) -> impl Iterator<Item = BodyId> + 'a {
        self.trees.iter().flat_map(move |tree| {
            tree.wood
                .values()
                .filter(move |b| world.contains_body(b.body))
                .map(|b| b.body)
        })
    }

    pub(crate) fn all_branch_bodies(&self) -> impl Iterator<Item = BodyId> + '_ {
        self.trees
            .iter()
            .flat_map(|tree| tree.wood.values().map(|b| b.body))
    }

    pub(crate) fn contains_branch_entity(&self, entity: PhysicsId) -> bool {
        self.trees
            .iter()
            .any(|tree| tree.wood.values().any(|b| b.body.entity == entity))
    }

    pub(crate) fn is_offcut(&self, entity: PhysicsId) -> bool {
        self.trees
            .iter()
            .any(|tree| tree.offcuts.iter().any(|p| p.body.entity == entity))
    }

    pub(crate) fn fuel_offcuts(&self, world: &PhysicsWorld, min_mass: f32) -> Vec<LooseWood> {
        self.trees
            .iter()
            .flat_map(|tree| tree.offcuts.iter().copied())
            .filter(|p| {
                world
                    .body_mass(p.body)
                    .is_some_and(|m| m + 1e-5 >= min_mass)
            })
            .collect()
    }

    pub(crate) fn remove_offcut(&mut self, entity: PhysicsId) {
        for tree in &mut self.trees {
            tree.offcuts.retain(|p| p.body.entity != entity);
        }
    }

    pub(crate) fn release_unsupported_roots(
        &mut self,
        world: &mut PhysicsWorld,
        planet_index: usize,
        planet_terrain: &crate::terrain::PlanetTerrain,
    ) {
        for tree in &mut self.trees {
            if tree.planet == planet_index {
                tree.release_unsupported_roots(world, planet_terrain);
            }
        }
    }

    pub(crate) fn observe_severed_joints(&mut self, world: &mut PhysicsWorld) {
        if self.trees.is_empty() {
            return;
        }
        let severed = world.severed_connections().to_vec();
        for joint in severed {
            for tree in &mut self.trees {
                if tree.separate(world, joint) {
                    break;
                }
            }
        }
        for tree in &mut self.trees {
            tree.settle_fragments(world);
        }
    }
}

/// Record a direct laser or cannon hit onto an Evergreen branch body.
pub(crate) fn record_evergreen_hit(
    terrain: &mut crate::terrain::TerrainState,
    entity: PhysicsId,
    damage: f32,
    point: Vec2,
    direction: Vec2,
) -> bool {
    if terrain.evergreens.is_empty() || !terrain.evergreens.contains_branch_entity(entity) {
        return false;
    }
    terrain.evergreens.hits.push(EvergreenHit {
        entity,
        damage,
        point,
        direction,
    });
    true
}

/// Record a cannon blast detonation near planetary Evergreen trees.
pub(crate) fn record_evergreen_blast(
    terrain: &mut crate::terrain::TerrainState,
    center: Vec2,
    radius: f32,
) {
    if terrain.evergreens.is_empty() {
        return;
    }
    terrain
        .evergreens
        .blasts
        .push(EvergreenBlast { center, radius });
}

/// Apply queued laser hits and cannon blasts onto Evergreen branches: impart
/// real radial blast impulses, char hit tissues, sever damaged `WOOD` hinges,
/// and emit wood/ember spark bursts.
pub(crate) fn apply_evergreen_damage(state: &mut SpacewarsState) {
    let hits = std::mem::take(&mut state.terrain.evergreens.hits);
    let blasts = std::mem::take(&mut state.terrain.evergreens.blasts);
    if hits.is_empty() && blasts.is_empty() {
        return;
    }
    let mut sparks: Vec<(Vec2, Vec2, f32, u64)> = Vec::new();

    for hit in hits {
        for tree in &mut state.terrain.evergreens.trees {
            let found = tree
                .wood
                .iter_mut()
                .find(|(_, b)| b.body.entity == hit.entity)
                .map(|(&tid, b)| {
                    b.char_damage += hit.damage;
                    let sever = b.char_damage >= EVERGREEN_BRANCH_SEVER_THRESHOLD;
                    (tid, b.body, b.hinge(), sever)
                });
            if let Some((tid, body, hinge, sever)) = found {
                let _ = tree
                    .plants
                    .damage(tid, (hit.damage * 0.6).min(100.0) as u16);
                let dir = if hit.direction.length_squared() > 1e-6 {
                    hit.direction.normalized()
                } else {
                    Vec2::Y
                };
                if hit.damage >= 20.0 {
                    let _ = state.physics.world.apply_velocity_delta(
                        body,
                        dir * (hit.damage * 0.08).min(8.0),
                        true,
                    );
                }
                if sever && state.physics.world.contains_joint(hinge) {
                    tree.separate(&mut state.physics.world, hinge);
                }
                sparks.push((hit.point, dir, hit.damage, 0xE7E2_0000 ^ hit.entity.value()));
                break;
            }
        }
    }

    for blast in blasts {
        for tree in &mut state.terrain.evergreens.trees {
            let mut to_sever: Vec<(u64, JointId)> = Vec::new();
            for (&tid, branch) in &mut tree.wood {
                let Some(pose) = state.physics.world.motion(branch.body) else {
                    continue;
                };
                let delta = pose.position - blast.center;
                let dist = delta.length();
                if dist > blast.radius {
                    continue;
                }
                let frac = (1.0 - dist / blast.radius).clamp(0.0, 1.0);
                let dir = if dist > 1e-4 { delta / dist } else { Vec2::Y };
                let _ = state.physics.world.apply_velocity_delta(
                    branch.body,
                    dir * (EVERGREEN_BLAST_DV * frac),
                    true,
                );
                branch.char_damage += 85.0 * frac;
                if (dist <= blast.radius * 0.55
                    || branch.char_damage >= EVERGREEN_BRANCH_SEVER_THRESHOLD)
                    && state.physics.world.contains_joint(branch.hinge())
                {
                    to_sever.push((tid, branch.hinge()));
                }
            }
            for (tid, hinge) in to_sever {
                let _ = tree.plants.damage(tid, 45);
                tree.separate(&mut state.physics.world, hinge);
            }
        }
    }

    for (point, dir, damage, salt) in sparks {
        crate::spawn_impact_particles(
            state,
            dir,
            point,
            point,
            Color::rgb(0.85, 0.50, 0.22),
            (damage * 0.25).clamp(2.0, 10.0),
            0.8,
            salt,
        );
    }
}

/// Needle or cone fan polygon in world coordinates (matching Clock's optical
/// spray geometry so Spacewars renders identical pine silhouettes).
pub(crate) fn spray_polygon(
    branch: &Branch,
    world: &PhysicsWorld,
    t: &Tissue,
) -> Option<Vec<Vec2>> {
    let pose = branch.frame(world)?;
    let center = cell(t.cell);
    let end = branch.shape.rest.0
        + (Vec2::Y * branch.shape.length * 0.5).rotate_radians(branch.shape.rest.1);
    let along = (center - end).normalized();
    let across = Vec2::new(along.y, -along.x);
    let (base, center, span, reach) = if t.role == Role::Cone {
        let radii = structure::cone_radii(t, &plants::grass::physiology());
        let top = end + along * (0.5 * branch.shape.width);
        (top, top + along * radii.y, radii.x, radii.y)
    } else {
        (end, center, 0.52, 0.15 * f32::from(t.size))
    };
    Some(
        [
            center + across * span,
            center + along * reach,
            center - across * span,
            base,
        ]
        .map(|p| pose.point(p))
        .to_vec(),
    )
}

#[derive(Debug, Clone, Copy)]
struct SawCandidate {
    tree_slot: usize,
    target: BodyId,
    kind: EvergreenCutKind,
    cut: Option<Crosscut>,
    yield_mass: f32,
    seam: Vec2,
    target_pos: Vec2,
    distance: f32,
}

impl SurfaceSortieState {
    /// Seed living established Evergreen trees across dry, clear planets in a
    /// material Spacewars match without modifying grass/moss/terrain hashes.
    /// Safe to call right after `enable_match_plants_with_climate`.
    pub fn enable_planetary_evergreens(&mut self, seed: u64) -> usize {
        if !self.world.terrain.evergreens.is_empty() {
            return self.world.terrain.evergreens.trees.len();
        }
        // Cap revolute locked-axis Baumgarte softness for orbiting trees so
        // sub-millimeter `f32` quantization at 1000–3500 m orbital coordinates
        // never explodes into impulses during short CCD remainder substeps
        // while keeping full rigidity (`erp ≈ 0.94`) on ordinary 60 Hz steps.
        self.world.physics.world.set_hinge_softness(2000.0, 5.0);
        let mut rng = seeded_rng(seed ^ EVERGREEN_SEED_SALT);
        let planet_count = self.world.planets.len();
        let mut planted = 0usize;
        for planet_index in 0..planet_count {
            if self.world.terrain.evergreens.trees.len() >= MAX_PLANETARY_TREES {
                break;
            }
            if self
                .planting
                .as_ref()
                .is_some_and(|p| p.barren.iter().any(|b| b.planet == planet_index))
            {
                continue;
            }
            if !self.world.terrain.planets.contains_key(&planet_index) {
                continue;
            }
            let planet_rad = self.world.planets[planet_index].radius;
            let frame = self.planet_frame(planet_index);
            let mut on_planet = 0usize;
            let try_bearing = |this: &mut Self, bearing: f32, on_planet: &mut usize| -> bool {
                if *on_planet >= MAX_TREES_PER_PLANET
                    || this.world.terrain.evergreens.trees.len() >= MAX_PLANETARY_TREES
                {
                    return false;
                }
                let up = Vec2::from_radians(bearing);
                let right = Vec2::new(up.y, -up.x);
                let Some(surface) =
                    this.evergreen_surface_point(planet_index, frame, planet_rad, up)
                else {
                    return false;
                };
                if !this.evergreen_site_clear(planet_index, surface, up, right) {
                    return false;
                }
                if this.plant_evergreen_at(planet_index, surface).is_some() {
                    *on_planet += 1;
                    return true;
                }
                false
            };

            // On vegetated Planetary Start homeworlds, try a scenic conifer
            // just beyond the 22 m pad clearance (~25..42 m along the rim) so
            // forests are visible on the launch horizon without obstructing work.
            let pad_bearing = self
                .world
                .terrain
                .heavy_launches
                .iter()
                .find(|h| h.planet == planet_index)
                .and_then(|h| self.heavy_pad_pose_for(h.owner))
                .map(|(origin, _, _)| {
                    let d = origin - frame.position;
                    libm::atan2f(d.y, d.x)
                });
            if let Some(pb) = pad_bearing {
                for offset in [0.46_f32, -0.46, 0.62, -0.62, 0.80, -0.80] {
                    if try_bearing(self, pb + offset, &mut on_planet) {
                        planted += 1;
                        break;
                    }
                }
            }

            let start_idx = (random_range_f32(&mut rng, 0.0, 24.0) as usize) % 24;
            for step in 0..24 {
                if on_planet >= MAX_TREES_PER_PLANET
                    || self.world.terrain.evergreens.trees.len() >= MAX_PLANETARY_TREES
                {
                    break;
                }
                let bearing = ((start_idx + step) % 24) as f32 * (core::f32::consts::TAU / 24.0);
                if try_bearing(self, bearing, &mut on_planet) {
                    planted += 1;
                }
            }
        }
        planted
    }

    /// Walk radially inward along `up` directly against the planet's `Terrain`
    /// field so planting works even on tick 0 when `material_queries_dirty` may
    /// be set from earlier soil installation.
    fn evergreen_surface_point(
        &self,
        planet: usize,
        frame: motion::SurfaceFrame,
        planet_rad: f32,
        up: Vec2,
    ) -> Option<Vec2> {
        let pt = self.world.terrain.planets.get(&planet)?;
        let outer = planet_rad + 6.0;
        let inner = (planet_rad * 0.45).max(4.0);
        let mut r = outer;
        while r >= inner {
            let world_pt = frame.position + up * r;
            let local = (world_pt - frame.position).rotate_radians(-frame.angle);
            if pt.geometry.source_cell(&pt.field, local).is_some() {
                return Some(world_pt);
            }
            r -= 0.25;
        }
        None
    }

    fn evergreen_site_clear(&self, planet: usize, surface: Vec2, up: Vec2, right: Vec2) -> bool {
        // Keep clear of water/lakes across the root plate footprint.
        for dx in [-3.5_f32, 0.0, 3.5] {
            if self
                .world
                .is_world_point_wet(planet, surface + right * dx, 0.6)
            {
                return false;
            }
        }
        // Keep well clear of ships, pilots, tanks, bases, garrisons, ore seams,
        // outposts, and launch pads.
        if self
            .planned_garrison_ground(planet)
            .is_some_and(|g| g.distance_to(surface) < 14.0)
        {
            return false;
        }
        let frame = self.planet_frame(planet);
        let planet_rad = self.world.planets[planet].radius;
        if self
            .world
            .terrain
            .planetary_ore_seams
            .iter()
            .any(|&(p, bearing)| {
                p == planet
                    && (frame.position + Vec2::from_radians(frame.angle + bearing) * planet_rad)
                        .distance_to(surface)
                        < 14.0
            })
        {
            return false;
        }
        if self
            .world
            .ships
            .iter()
            .any(|s| !s.dead && (s.position + SHIP_PIVOT).distance_to(surface) < 16.0)
        {
            return false;
        }
        if self.pilots.iter().any(|p| {
            p.snapshot(&self.world.physics)
                .is_some_and(|s| s.motion.position.distance_to(surface) < 14.0)
        }) {
            return false;
        }
        if self
            .world
            .physics
            .tanks
            .bodies()
            .into_iter()
            .filter_map(|b| self.world.physics.world.motion(b))
            .any(|m| m.position.distance_to(surface) < 14.0)
        {
            return false;
        }
        if let Some(base) = self.world.physics.bases.live.get(&planet)
            && self
                .world
                .physics
                .world
                .motion(base.id.body())
                .is_some_and(|m| m.position.distance_to(surface) < 16.0)
        {
            return false;
        }
        for heavy in &self.world.terrain.heavy_launches {
            if heavy.planet == planet
                && let Some((pad_origin, _, _)) = self.heavy_pad_pose_for(heavy.owner)
                && pad_origin.distance_to(surface) < 22.0
            {
                return false;
            }
        }
        for outpost in &self.world.terrain.forward_outposts {
            if outpost.planet == planet {
                let (pad_origin, _, _) = outpost.pad_pose(self.planet_frame(planet));
                if pad_origin.distance_to(surface) < 18.0 {
                    return false;
                }
            }
        }
        if self.world.terrain.evergreens.trees.iter().any(|t| {
            t.planet == planet
                && self
                    .world
                    .physics
                    .world
                    .motion(t.plate())
                    .is_some_and(|m| m.position.distance_to(surface) < 15.0)
        }) {
            return false;
        }
        // Verify clear air envelope for the crown above the root collar.
        let planet_entity = self.world.physics.planet_body(planet).entity;
        let crown_center = surface + up * 8.2;
        self.world.physics.world.current_cuboid_is_clear(
            crown_center,
            rotation_for_direction(up),
            Vec2::new(6.2, 7.6),
            CollisionGroups::ALL,
            &[planet_entity],
        )
    }

    /// Plant one established living `PlanetaryEvergreen` rooted at `surface_point`
    /// on `planet`. Returns its tree slot index on success.
    pub fn plant_evergreen_at(&mut self, planet: usize, surface_point: Vec2) -> Option<usize> {
        if self.world.terrain.evergreens.trees.len() >= MAX_PLANETARY_TREES {
            return None;
        }
        let slot = self.world.terrain.evergreens.trees.len();
        let frame = self.planet_frame(planet);
        let up = (surface_point - frame.position).normalized();
        if up.length_squared() < 1e-4 {
            return None;
        }
        let planet_body = self.world.physics.planet_body(planet);
        let orbiting =
            self.world.planets.len() > 1 || frame.linear_velocity.length_squared() > 1e-4;
        let mut tree = PlanetaryEvergreen::new_established(slot, planet, planet_body, orbiting)?;
        // Seat the root collar 0.25 m into the curved rim so root anchors grip
        // deep solid bedrock cleanly across the curved planet crust.
        let root_origin = surface_point - up * 0.25;
        let placed = {
            let Some(pt) = self.world.terrain.planets.get(&planet) else {
                return None;
            };
            tree.place(&mut self.world.physics.world, pt, root_origin, up, frame)
        };
        if !placed {
            return None;
        }
        self.world.terrain.evergreens.trees.push(tree);
        Some(slot)
    }

    /// Advance biological growth/regrowth ticks for all planetary Evergreen
    /// trees (`6.0 s` cadence) and reconcile any severed wood joints.
    pub(super) fn step_evergreens(&mut self) {
        if self.world.terrain.evergreens.is_empty() {
            return;
        }
        self.world
            .terrain
            .evergreens
            .observe_severed_joints(&mut self.world.physics.world);
        let sun_pos = self.world.sun.map(|s| s.position);
        let planets = &self.world.planets;
        let planet_terrains = &self.world.terrain.planets;
        let physics_world = &mut self.world.physics.world;
        for tree in &mut self.world.terrain.evergreens.trees {
            tree.bio_tick_accum = tree.bio_tick_accum.saturating_add(1);
            if tree.bio_tick_accum >= EVERGREEN_BIOLOGY_INTERVAL_TICKS {
                tree.bio_tick_accum = 0;
                if let Some(planet) = planets.get(tree.planet) {
                    tree.step_biology(
                        physics_world,
                        planet_terrains.get(&tree.planet),
                        planet.position,
                        sun_pos,
                    );
                }
            }
        }
    }

    /// Find the closest eligible handsaw target (Priority 1: free fallen
    /// `loose_segments` log to crosscut into a fuel block; Priority 2: prunable
    /// outer bough hinge) within [`EVERGREEN_SAW_REACH`] of `player` on foot.
    /// When `locked` is provided (active mid-cut target), preserve lock onto
    /// that target as long as it remains valid within `EVERGREEN_SAW_REACH + 0.25`.
    fn nearby_saw_candidate(
        &self,
        player: usize,
        locked: Option<(BodyId, EvergreenCutKind)>,
    ) -> Option<SawCandidate> {
        if self.world.terrain.evergreens.is_empty() {
            return None;
        }
        let pilot = self.pilots.get(player)?;
        if pilot.vitals.is_some_and(|v| !v.alive()) {
            return None;
        }
        let suit = self.spaceling_snapshot(player)?;
        let world = &self.world.physics.world;

        // Priority 1: crosscut a free fallen log into a 75 kg fuel block.
        let mut best_log: Option<SawCandidate> = None;
        let mut locked_cand: Option<SawCandidate> = None;
        for tree in &self.world.terrain.evergreens.trees {
            let frame = self.planet_frame(tree.planet);
            for body in tree.loose_segments(world) {
                let Some((choice, yield_mass)) = tree.best_crosscut(world, body) else {
                    continue;
                };
                let Some(pose) = world.motion(body) else {
                    continue;
                };
                let surf_vel = motion::point_velocity(frame, pose.position);
                if (pose.linear_velocity - surf_vel).length() > EVERGREEN_MAX_TARGET_SPEED {
                    continue;
                }
                let Some(branch) = tree.wood.values().find(|b| b.body == body) else {
                    continue;
                };
                let axis = Vec2::Y.rotate_radians(pose.angle);
                let seam = pose.position + axis * (branch.shape.length * (choice.fraction() - 0.5));
                let dist = suit
                    .motion
                    .position
                    .distance_to(seam)
                    .min(suit.motion.position.distance_to(pose.position));
                let is_locked = locked == Some((body, EvergreenCutKind::CrosscutLog));
                let reach = if is_locked {
                    EVERGREEN_SAW_REACH + 0.25
                } else {
                    EVERGREEN_SAW_REACH
                };
                let standing_on = suit
                    .support
                    .is_some_and(|s| s.collider.entity == body.entity);
                if !standing_on && dist > reach {
                    continue;
                }
                let cand = SawCandidate {
                    tree_slot: tree.slot,
                    target: body,
                    kind: EvergreenCutKind::CrosscutLog,
                    cut: Some(choice),
                    yield_mass,
                    seam,
                    target_pos: pose.position,
                    distance: dist,
                };
                if is_locked {
                    locked_cand = Some(cand);
                }
                if best_log.is_none_or(|b| {
                    cand.distance < b.distance - 1e-5
                        || ((cand.distance - b.distance).abs() <= 1e-5
                            && cand.target.entity < b.target.entity)
                }) {
                    best_log = Some(cand);
                }
            }
        }
        if locked_cand.is_some() {
            return locked_cand;
        }
        if best_log.is_some() {
            return best_log;
        }

        // Priority 2: prune an outer leaf-tip bough at its base hinge.
        let mut best_prune: Option<SawCandidate> = None;
        for tree in &self.world.terrain.evergreens.trees {
            let frame = self.planet_frame(tree.planet);
            for prunable in tree.prunable_branches(world, frame) {
                let dist_hinge = suit.motion.position.distance_to(prunable.hinge_pos);
                let dist_body = suit.motion.position.distance_to(prunable.position);
                let dist = dist_hinge.min(dist_body);
                let is_locked = locked == Some((prunable.body, EvergreenCutKind::PruneBough));
                let reach = if is_locked {
                    EVERGREEN_SAW_REACH + 0.25
                } else {
                    EVERGREEN_SAW_REACH
                };
                let standing_on = suit
                    .support
                    .is_some_and(|s| s.collider.entity == prunable.body.entity);
                if !standing_on && dist > reach {
                    continue;
                }
                let cand = SawCandidate {
                    tree_slot: tree.slot,
                    target: prunable.body,
                    kind: EvergreenCutKind::PruneBough,
                    cut: None,
                    yield_mass: prunable.yield_mass,
                    seam: prunable.hinge_pos,
                    target_pos: prunable.position,
                    distance: dist,
                };
                if is_locked {
                    return Some(cand);
                }
                if best_prune.is_none_or(|b| {
                    cand.distance < b.distance - 1e-5
                        || ((cand.distance - b.distance).abs() <= 1e-5
                            && cand.target.entity < b.target.entity)
                }) {
                    best_prune = Some(cand);
                }
            }
        }
        best_prune
    }

    /// Advance handsaw pruning / crosscutting on `J / RB` while `player` stands
    /// grounded, steady, and empty-handed beside an Evergreen branch or fallen log.
    pub(super) fn control_evergreens(&mut self, player: usize, dt: f32) {
        if self.world.terrain.evergreens.is_empty() {
            if let Some(pilot) = self.pilots.get_mut(player) {
                pilot.evergreen_cut = None;
            }
            return;
        }
        let fasten_held = self
            .pilots
            .get(player)
            .is_some_and(|p| p.wing_input && p.controls_armed);
        let busy = self
            .pilots
            .get(player)
            .is_some_and(|p| p.salvage_cut.is_some())
            || self.pilot_has_active_construction_work(player);
        if !fasten_held || busy {
            if let Some(pilot) = self.pilots.get_mut(player) {
                pilot.evergreen_cut = None;
            }
            return;
        }
        let locked = self
            .pilots
            .get(player)
            .and_then(|p| p.evergreen_cut.map(|c| (c.target, c.kind)));
        let Some(cand) = self.nearby_saw_candidate(player, locked) else {
            self.pilots[player].evergreen_cut = None;
            return;
        };
        let Some((suit, holding)) = self.pilots[player].body().and_then(|body| {
            let suit = body.snapshot(&self.world.physics.world)?;
            let holding = body.grip(&self.world.physics.world).is_some();
            Some((suit, holding))
        }) else {
            self.pilots[player].evergreen_cut = None;
            return;
        };
        if !suit.grounded() || suit.needs_get_up() || suit.relative_speed.abs() > 0.42 || holding {
            self.pilots[player].evergreen_cut = None;
            return;
        }

        let dir = (cand.seam - suit.motion.position).normalized();
        let hand = suit.motion.position + dir * 0.34;
        let prev = self.pilots[player].evergreen_cut;
        let elapsed = if prev.is_some_and(|p| p.target == cand.target && p.kind == cand.kind) {
            prev.unwrap().elapsed + dt
        } else {
            dt
        };
        self.pilots[player].evergreen_cut = Some(ActiveEvergreenCut {
            tree_slot: cand.tree_slot,
            target: cand.target,
            kind: cand.kind,
            cut: cand.cut,
            elapsed,
            seam: cand.seam,
            hand,
        });

        if elapsed >= cand.kind.duration() {
            self.complete_evergreen_cut(cand);
            self.pilots[player].evergreen_cut = None;
        }
    }

    fn complete_evergreen_cut(&mut self, cand: SawCandidate) {
        let mut completed = false;
        let world = &mut self.world.physics.world;
        let terrain_wood = &mut self.world.terrain.wood;
        if let Some(tree) = self.world.terrain.evergreens.trees.get_mut(cand.tree_slot) {
            match cand.kind {
                EvergreenCutKind::PruneBough => {
                    if tree.prune_branch(world, cand.target) {
                        self.world.terrain.evergreens.total_prunes =
                            self.world.terrain.evergreens.total_prunes.saturating_add(1);
                        completed = true;
                    }
                }
                EvergreenCutKind::CrosscutLog => {
                    if let Some(choice) = cand.cut
                        && tree
                            .split_log(world, terrain_wood, cand.target, choice)
                            .is_some()
                    {
                        self.world.terrain.evergreens.total_crosscuts = self
                            .world
                            .terrain
                            .evergreens
                            .total_crosscuts
                            .saturating_add(1);
                        completed = true;
                    }
                }
            }
        }
        if completed {
            let spark_seed = 0xE7E2_C070 ^ cand.target.entity.value() ^ self.world.tick;
            crate::spawn_impact_particles(
                &mut self.world,
                Vec2::Y,
                cand.seam,
                cand.seam,
                Color::rgb(0.95, 0.74, 0.38),
                3.5,
                0.7,
                spark_seed,
            );
        }
    }

    /// Read-only observation of `player`'s handsaw and nearest prunable bough
    /// or fallen log in reach.
    pub fn evergreen_cut_observation(&self, player: usize) -> Option<EvergreenCutObservation> {
        let pilot = self.pilots.get(player)?;
        if pilot.salvage_cut.is_some() || self.pilot_has_active_construction_work(player) {
            return None;
        }
        if let Some(active) = pilot.evergreen_cut {
            let target_position = self
                .world
                .physics
                .world
                .motion(active.target)
                .map_or(active.seam, |m| m.position);
            return Some(EvergreenCutObservation {
                cutting: true,
                ready_to_cut: true,
                kind: active.kind,
                progress: (active.elapsed / active.kind.duration()).clamp(0.0, 1.0),
                target_position,
                yield_mass: EVERGREEN_FUEL_BLOCK_MASS,
                seam: Some(active.seam),
                hand: Some(active.hand),
                target_entity: Some(active.target.entity.value()),
                crosscut_fraction: active.cut.map(Crosscut::fraction),
            });
        }
        let cand = self.nearby_saw_candidate(player, None)?;
        let body = pilot.body()?;
        let suit = body.snapshot(&self.world.physics.world)?;
        let holding = body.grip(&self.world.physics.world).is_some();
        let ready = suit.grounded()
            && !suit.needs_get_up()
            && suit.relative_speed.abs() <= 0.42
            && !holding;
        Some(EvergreenCutObservation {
            cutting: false,
            ready_to_cut: ready,
            kind: cand.kind,
            progress: 0.0,
            target_position: cand.target_pos,
            yield_mass: cand.yield_mass,
            seam: Some(cand.seam),
            hand: None,
            target_entity: Some(cand.target.entity.value()),
            crosscut_fraction: cand.cut.map(Crosscut::fraction),
        })
    }

    /// Snapshot of all live planetary Evergreen trees.
    pub fn evergreen_trees(&self) -> Vec<EvergreenTreeObservation> {
        let world = &self.world.physics.world;
        self.world
            .terrain
            .evergreens
            .trees
            .iter()
            .filter_map(|t| t.observe(world))
            .collect()
    }

    /// Snapshot of all harvested grippable Evergreen timber offcuts.
    pub fn evergreen_offcuts(&self) -> Vec<EvergreenOffcutObservation> {
        let world = &self.world.physics.world;
        self.world
            .terrain
            .evergreens
            .trees
            .iter()
            .flat_map(|tree| {
                tree.offcuts.iter().filter_map(move |piece| {
                    let pose = world.motion(piece.body)?;
                    let mass = world.body_mass(piece.body)?;
                    Some(EvergreenOffcutObservation {
                        id: piece.body.entity.value(),
                        tree_slot: tree.slot,
                        position: pose.position,
                        angle: pose.angle,
                        half: piece.half,
                        mass,
                    })
                })
            })
            .collect()
    }

    pub fn evergreen_prunes_completed(&self) -> u32 {
        self.world.terrain.evergreens.total_prunes
    }

    pub fn evergreen_crosscuts_completed(&self) -> u32 {
        self.world.terrain.evergreens.total_crosscuts
    }
}

#[cfg(test)]
mod tests;
