//! A packet represents a batch of fines, with the exact mass and inertia of
//! its part of the old cell. Until sixteen can be packed, every one is a real
//! grain with its own motion, contacts and support.
use super::*;
use crate::{
    terrain::{GrainRotation, GrainSeed, TerrainGrain},
    world::BodyMotion,
};
use engine_terrain::MaterialId;
use engine_terrain::{Cell, CellCoord, TerrainError};
use serde::Serialize;
use std::collections::BTreeSet;

mod packing;
/// A fine cloud is always a subdivision of half-metre terrain.
pub const CELL_SIZE: f32 = 0.5;
pub const FINES: u32 = 1 << 27;

pub const DIVISIONS: usize = 4;
pub const PER_CELL: usize = DIVISIONS * DIVISIONS;
pub const WIDTH: f32 = CELL_SIZE / DIVISIONS as f32;
const CAPACITY: usize = 24 * PER_CELL;
pub const WAIT: u8 = 18;
const LIFT_SPEED: f32 = 0.8;
// RMS spread relative to the launch speed. Its square is the share of
// launch energy in the expanding cloud. The rest moves the cloud as a whole.
pub const SCATTER: f32 = 0.35;

/// Each broken internal face pushes in opposite directions on its two
/// neighbours. These pairs add neither net momentum nor torque. Vary their
/// strengths by source location to avoid launching a regular grid. The
/// normalization below reserves the same energy for every fracture pattern.
fn expansion(at: Vec2, speed: f32) -> [Vec2; PER_CELL] {
    use engine_core::rng::{random_unit_f32, seeded_rng};
    let mut rng = seeded_rng(u64::from(at.x.to_bits()) << 32 | u64::from(at.y.to_bits()));
    let mut offsets = [Vec2::ZERO; PER_CELL];
    for i in 0..PER_CELL {
        let mut separate = |j: usize, axis: Vec2, plane: usize| {
            let strength = (plane * (DIVISIONS - plane)) as f32;
            let impulse = axis * (strength * (1. + 0.9 * (2. * random_unit_f32(&mut rng) - 1.)));
            offsets[i] -= impulse;
            offsets[j] += impulse;
        };
        let x = i % DIVISIONS + 1;
        let y = i / DIVISIONS + 1;
        if x < DIVISIONS {
            separate(i + 1, Vec2::X, x)
        }
        if y < DIVISIONS {
            separate(i + DIVISIONS, Vec2::Y, y)
        }
    }
    let mean_square = offsets.iter().map(|d| d.length_squared()).sum::<f32>() / PER_CELL as f32;
    offsets.map(|d| d * (speed / mean_square.sqrt()))
}

/// Live counts are in packets. Totals count transfers since reset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct DustReport {
    pub enabled: bool,
    pub initial_cells: u64,
    pub packets: usize,
    pub resting: usize,
    pub produced_cells: u64,
    pub packed_cells: u64,
    pub reopened_cells: u64,
    /// Times a settled packet moved upwards again, including wheel contact.
    pub relifted: u64,
    pub kept_coarse: u64,
    pub landing_cells: u64,
    pub landing_fines: u64,
}

#[derive(Debug, Clone)]
pub struct Packet {
    pub grain: TerrainGrain,
    pub on_starting_strip: bool,
    pub quiet: u8,
    pub landed: bool,
}
impl Packet {
    pub fn resting(&self) -> bool {
        self.quiet >= WAIT
    }
}

/// One resting packet samples one surface of the struck field.
pub struct Lift {
    pub cell: CellCoord,
    pub normal: Vec2,
    pub speed: f32,
    body: BodyId,
    pub from_crest: bool,
    up: Vec2,
}

impl Lift {
    /// During compression the support pushes the packet. It cannot pull
    /// it back on the return stroke. Exchange only the closing component
    /// and give the cell the opposite impulse before the next spring step.
    pub fn press(&mut self, velocity: &mut Vec2, cell_mass: f32) {
        let closing = self.normal.dot(*velocity) - self.speed;
        if closing > 0. {
            let common = closing / (cell_mass + WIDTH * WIDTH);
            self.speed += common * cell_mass;
            *velocity -= self.normal * (common * WIDTH * WIDTH);
        }
    }

    pub fn energy(&self) -> f32 {
        0.5 * WIDTH * WIDTH * self.speed * self.speed
    }

    pub fn apply(&self, world: &mut PhysicsWorld, angle: f32) -> bool {
        let delta = self.normal.rotate_radians(angle) * self.speed;
        if delta.dot(self.up) > LIFT_SPEED {
            world.apply_velocity_delta(self.body, delta, true);
            return true;
        }
        false
    }
}

/// The reference body supplies both the local vertical and the velocity
/// at each contact. A rotating crust can move metres during the quiet wait.
#[derive(Debug, Clone, Copy, Default)]
struct Frame {
    planet: Option<BodyId>,
}

/// Hoisted reference frame for repeated per-grain checks in one step.
#[derive(Debug, Clone, Copy)]
pub(super) struct CachedFrame {
    body: Option<crate::world::BodyFrame>,
}

impl CachedFrame {
    pub(super) fn up(self, point: Vec2) -> Vec2 {
        self.body
            .map_or(Vec2::Y, |b| (point - b.position()).normalized())
    }

    pub(super) fn velocity(self, point: Vec2) -> Vec2 {
        self.body.map_or(Vec2::ZERO, |b| b.velocity_at(point))
    }

    pub(super) fn supports(self, c: &crate::world::SurfaceContact, up: Vec2) -> bool {
        self.supports_contact(c.position, c.normal, c.separation, up, &mut || c.velocity)
    }

    pub(super) fn supports_contact(
        self,
        position: Vec2,
        normal: Vec2,
        separation: f32,
        up: Vec2,
        velocity: &mut dyn FnMut() -> Vec2,
    ) -> bool {
        // A grain wedged between two neighbors on a curved surface may
        // transfer its load through very shallow contacts. Require actual
        // compression for these. Packing still traces a path of decreasing
        // radius to a solid footing with a substantial upward normal.
        if separation > 0.005 {
            return false;
        }
        let lift = normal.dot(up);
        (lift > 0.25 || (self.body.is_some() && separation <= 0. && lift > 0.))
            && (velocity() - self.velocity(position)).length_squared() < 0.22 * 0.22
    }
}

impl Frame {
    pub(super) fn cache(self, world: &PhysicsWorld) -> CachedFrame {
        CachedFrame {
            body: self.planet.map(|id| world.body_frame(id).unwrap()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Dust {
    pub rotation: GrainRotation,
    pub groups: CollisionGroups,
    pub packets: Vec<Packet>,
    pub totals: DustReport,
    // Only for marking deposited cells while they still belong to the floor.
    pub deposits: BTreeSet<(i32, i32)>,
    cursor: usize,
    frame: Frame,
    kinematics_scratch: Vec<(Vec2, Vec2, f32, rapier2d::prelude::ColliderHandle)>,
    settle_scratch: Vec<(Option<CellCoord>, bool, f32)>,
}

impl Dust {
    pub fn new() -> Self {
        Self {
            rotation: GrainRotation::default(),
            groups: CollisionGroups::new(FINES, u32::MAX),
            packets: Vec::new(),
            totals: DustReport {
                enabled: true,
                ..Default::default()
            },
            deposits: BTreeSet::new(),
            cursor: 0,
            frame: Frame::default(),
            kinematics_scratch: Vec::new(),
            settle_scratch: Vec::new(),
        }
    }

    pub fn on_planet(body: BodyId) -> Self {
        Self {
            frame: Frame { planet: Some(body) },
            ..Self::new()
        }
    }

    pub fn report(&self) -> DustReport {
        DustReport {
            reopened_cells: self.totals.packed_cells - self.deposits.len() as u64,
            packets: self.packets.len(),
            resting: self.packets.iter().filter(|p| p.resting()).count(),
            ..self.totals
        }
    }

    pub fn room(&self) -> Option<usize> {
        self.totals
            .enabled
            .then(|| (CAPACITY - self.packets.len()) / PER_CELL)
    }

    pub fn cells(&self) -> usize {
        self.packets.len() / PER_CELL
    }

    pub fn contains(&self, id: PhysicsId) -> bool {
        // IDs increase on creation and packing preserves their order.
        self.packets
            .binary_search_by_key(&id, |p| p.grain.id())
            .is_ok()
    }

    pub fn supported(&self, world: &PhysicsWorld, field: &TerrainFragment) -> Vec<Lift> {
        self.supported_by(world, field.id, &field.terrain, &field.geometry)
    }

    pub fn supported_by(
        &self,
        world: &PhysicsWorld,
        id: PhysicsId,
        terrain: &Terrain,
        geometry: &TerrainGeometry,
    ) -> Vec<Lift> {
        let frame = self.frame.cache(world);
        self.packets
            .iter()
            .filter(|p| p.resting())
            .filter_map(|p| {
                let up = frame.up(world.motion(p.grain.body()).unwrap().position);
                let contact = world
                    .surface_contacts(p.grain.collider())
                    .filter(|c| c.collider.entity == id && frame.supports(c, up))
                    .max_by(|a, b| a.normal.dot(up).total_cmp(&b.normal.dot(up)))?
                    .local_surface;
                let cell = geometry.contact_cell(terrain, contact.position, contact.normal)?;
                Some(Lift {
                    body: p.grain.body(),
                    from_crest: p.on_starting_strip,
                    up,
                    cell,
                    normal: contact.normal,
                    speed: 0.,
                })
            })
            .collect()
    }

    pub fn audit(&self, world: &PhysicsWorld, ground: &Terrain) -> Result<(), TerrainError> {
        if self.packets.len() > CAPACITY
            || !self.packets.len().is_multiple_of(PER_CELL)
            || self
                .packets
                .windows(2)
                .any(|p| p[0].grain.id() >= p[1].grain.id())
            || self.deposits.len() as u64 > self.totals.packed_cells
            || self.deposits.iter().any(|&(x, y)| {
                ground
                    .cell(CellCoord::new(x, y))
                    .is_none_or(|c| c.material == MaterialId::VOID)
            })
            || self.totals.packed_cells + self.cells() as u64
                != self.totals.initial_cells + self.totals.produced_cells
        {
            return Err(TerrainError("unbalanced fine material"));
        }
        for packet in &self.packets {
            let grain = &packet.grain;
            if ground
                .material(grain.cell().material)
                .is_none_or(|m| grain.cell().durability > m.hardness)
                || grain.cell().durability == 0
                || grain.cell_size() != WIDTH
                || world.body_mass(grain.body()) != Some(WIDTH * WIDTH)
                || world.collider_body(grain.collider()) != Some(grain.body())
            {
                return Err(TerrainError("invalid fine packet"));
            }
        }
        Ok(())
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    fn insert(
        &mut self,
        world: &mut PhysicsWorld,
        next_id: &mut u64,
        parent: BodyMotion,
        center: Vec2,
        cell: Cell,
        offset: Vec2,
    ) -> BodyId {
        let (seed, parent) = self.rotation.project(
            GrainSeed {
                cell,
                cell_size: WIDTH,
                parent_offset: offset,
            },
            parent,
        );
        let grain = TerrainGrain::insert(
            world,
            PhysicsId::new(*next_id),
            seed,
            parent,
            center,
            TerrainSpec {
                collision_groups: self.groups,
                ..TerrainSpec::default()
            },
        )
        .expect("reserved fine grain");
        *next_id += 1;
        let id = grain.body();
        // Small grains lose speed faster than whole clods, with the same gravity.
        // World-space drag would brake grains against a moving crust and
        // bring escaping material back. The planetary trial has no air.
        if self.frame.planet.is_none() {
            world.set_damping(id, 1.6, 3.);
        }
        self.packets.push(Packet {
            grain,
            quiet: 0,
            landed: false,
            on_starting_strip: false,
        });
        id
    }

    /// A controlled comparison. Both banks have this same level strip.
    /// Include the loose layer in initial material before the first step.
    pub fn coat(
        &mut self,
        world: &mut PhysicsWorld,
        next_id: &mut u64,
        bank: &TerrainFragment,
        crest: Vec2,
    ) {
        self.coat_surface(world, next_id, bank.assembly.body(), &bank.terrain, crest);
    }

    /// One cell's worth of loose material at a level local crest.
    pub fn coat_surface(
        &mut self,
        world: &mut PhysicsWorld,
        next_id: &mut u64,
        body: BodyId,
        terrain: &Terrain,
        crest: Vec2,
    ) {
        let pose = world.motion(body).unwrap();
        let at = terrain
            .local_to_cell(crest - Vec2::splat(CELL_SIZE * 0.5))
            .unwrap();
        let cell = terrain.cell(at).unwrap();
        for i in 0..PER_CELL {
            let x = (i as f32 - 0.5 * (PER_CELL - 1) as f32) * WIDTH * 1.5;
            let at = crest + Vec2::new(x, WIDTH * 0.5);
            self.insert(world, next_id, pose, pose.position, cell, at);
            self.packets.last_mut().unwrap().on_starting_strip = true;
        }
        self.totals.initial_cells += 1;
    }

    /// Pay for lateral scatter from the cell's launch energy. Parent
    /// translation and spin come from the physical position of each grain.
    pub fn scatter(
        &mut self,
        world: &mut PhysicsWorld,
        next_id: &mut u64,
        parent: BodyMotion,
        center: Vec2,
        seed: GrainSeed,
        velocity: Vec2,
    ) -> f32 {
        let spread = expansion(seed.parent_offset, SCATTER * velocity.length());
        let drift = velocity * (1. - SCATTER * SCATTER).sqrt();
        self.launch(
            world,
            next_id,
            parent,
            center,
            seed,
            spread.map(|d| drift + d),
        )
    }

    /// Release one admitted cell with an individual velocity increment for
    /// each grain, in parent-local row order, starting at the bottom left.
    /// Returns kinetic energy relative to the original rigid motion in kJ.
    pub fn launch(
        &mut self,
        world: &mut PhysicsWorld,
        next_id: &mut u64,
        parent: BodyMotion,
        center: Vec2,
        seed: GrainSeed,
        increments: [Vec2; PER_CELL],
    ) -> f32 {
        let mut energy = 0.;
        for row in 0..DIVISIONS {
            for column in 0..DIVISIONS {
                let coord = |n: usize| (n as f32 + 0.5) * WIDTH - CELL_SIZE * 0.5;
                let offset = Vec2::new(coord(column), coord(row));
                let id = self.insert(
                    world,
                    next_id,
                    parent,
                    center,
                    seed.cell,
                    seed.parent_offset + offset,
                );
                let delta = self
                    .rotation
                    .rotate(increments[row * DIVISIONS + column], parent.angle);
                energy += 0.5 * WIDTH * WIDTH * delta.length_squared();
                world.apply_velocity_delta(id, delta, true);
            }
        }
        self.totals.produced_cells += 1;
        energy
    }

    /// Pay for the relative motion of a freshly exposed cell from the
    /// propagating crack's remaining budget. Opposing pushes separate
    /// neighbours without drifting or spinning the group.
    pub fn separate_cell(
        &self,
        world: &mut PhysicsWorld,
        first: usize,
        at: Vec2,
        angle: f32,
        work: f32,
    ) -> f32 {
        let group = &self.packets[first..];
        if group.is_empty() || work <= 0. {
            return 0.;
        }
        assert_eq!(group.len(), PER_CELL);
        let speed = (2. * work / (CELL_SIZE * CELL_SIZE)).sqrt();
        let mut energy = 0.;
        for (p, v) in group.iter().zip(expansion(at, speed)) {
            let delta = self.rotation.rotate(v, angle);
            world.apply_velocity_delta(p.grain.body(), delta, true);
            energy += 0.5 * WIDTH * WIDTH * delta.length_squared();
        }
        energy
    }

    // A fast grain can cross the floor in one step. A grain just released
    // from a falling cell's square corner can start inside the floor too.
    // Use the exposed surface of the owning cell, never an internal triangle
    // edge. Probe in the support frame and remove only relative inward speed.
    pub fn constrain(&self, world: &mut PhysicsWorld, ground: &TerrainFragment) {
        self.constrain_on(
            world,
            ground.assembly.body(),
            &ground.terrain,
            &ground.geometry,
        );
    }

    fn constrain_on(
        &self,
        world: &mut PhysicsWorld,
        body: BodyId,
        field: &Terrain,
        geometry: &TerrainGeometry,
    ) {
        let pose = world.motion(body).unwrap();
        let frame = self.frame.cache(world);
        let inv_sc = self.rotation.sin_cos(-pose.angle);
        let fwd_sc = self.rotation.sin_cos(pose.angle);
        for p in &self.packets {
            let id = p.grain.body();
            let (position, linear_velocity, angular_velocity) = world.kinematics(id).unwrap();
            let point = GrainRotation::rotate_with(position - pose.position, inv_sc);
            let Some(cell) = geometry.source_cell(field, point) else {
                continue;
            };
            let Some((outside, normal)) =
                self.clearance(field, geometry, point, cell, p.grain.radius())
            else {
                continue;
            };
            let angle = world.motion(id).unwrap().angle;
            let outside = pose.position + GrainRotation::rotate_with(outside, fwd_sc);
            let normal = GrainRotation::rotate_with(normal, fwd_sc);
            let into = (linear_velocity - frame.velocity(outside))
                .dot(normal)
                .min(0.);
            world.set_pose(id, outside, angle, true);
            world.set_velocity(id, linear_velocity - normal * into, angular_velocity, true);
        }
    }

    fn constrain_on_cached(
        &mut self,
        world: &mut PhysicsWorld,
        body: BodyId,
        field: &Terrain,
        geometry: &TerrainGeometry,
        frame: CachedFrame,
    ) {
        let pose = world.motion(body).unwrap();
        let inv_sc = self.rotation.sin_cos(-pose.angle);
        let fwd_sc = self.rotation.sin_cos(pose.angle);
        self.kinematics_scratch.clear();
        self.kinematics_scratch.reserve(self.packets.len());
        for p in &self.packets {
            let id = p.grain.body();
            let (mut position, mut linear_velocity, angular_velocity, collider_handle) = world
                .single_collider_kinematics(id, p.grain.collider())
                .unwrap();
            let point = GrainRotation::rotate_with(position - pose.position, inv_sc);
            if let Some(cell) = geometry.source_cell(field, point)
                && let Some((outside, normal)) =
                    self.clearance(field, geometry, point, cell, p.grain.radius())
            {
                let angle = world.motion(id).unwrap().angle;
                let outside = pose.position + GrainRotation::rotate_with(outside, fwd_sc);
                let normal = GrainRotation::rotate_with(normal, fwd_sc);
                let into = (linear_velocity - frame.velocity(outside))
                    .dot(normal)
                    .min(0.);
                let new_vel = linear_velocity - normal * into;
                world.set_pose(id, outside, angle, true);
                world.set_velocity(id, new_vel, angular_velocity, true);
                position = outside;
                linear_velocity = new_vel;
            }
            self.kinematics_scratch.push((
                position,
                linear_velocity,
                angular_velocity,
                collider_handle,
            ));
        }
    }

    // Interpolated planet surfaces partition a slope among nearby
    // samples. In a narrow groove the owner of a penetrating point can
    // have no exposed edge. Only accept a real exterior face, within
    // half a cell, with space for the center on its outward side.
    fn clearance(
        &self,
        field: &Terrain,
        geometry: &TerrainGeometry,
        point: Vec2,
        owner: CellCoord,
        radius: f32,
    ) -> Option<(Vec2, Vec2)> {
        let check = |cell, direction| {
            let (at, normal) = geometry.project_source_surface(field, cell, point, direction)?;
            let outside = at + normal * radius;
            (at.distance_to(point) <= CELL_SIZE * 0.5
                && geometry.source_cell(field, outside).is_none())
            .then_some((outside, normal))
        };
        let outward = (point - field.cell_center(owner)).normalized();
        let direct = check(owner, outward);
        if direct.is_some() || self.frame.planet.is_none() {
            return direct;
        }
        let mut best = None;
        for y in owner.y - 1..=owner.y + 1 {
            for x in owner.x - 1..=owner.x + 1 {
                let cell = CellCoord::new(x, y);
                for direction in [Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y] {
                    if let Some((outside, normal)) = check(cell, direction) {
                        let d = outside.distance_to(point);
                        if best.is_none_or(|(previous, _, _)| d < previous) {
                            best = Some((d, outside, normal));
                        }
                    }
                }
            }
        }
        best.map(|(_, p, n)| (p, n))
    }

    pub fn settle(&mut self, world: &mut PhysicsWorld, ground: &mut TerrainFragment, tick: u64) {
        if let Some(chunks) = self.settle_on(world, ground.into(), tick) {
            ground.edited_chunks = chunks;
            ground.hash = ground.terrain.hash();
        }
    }

    /// Measure rest relative to the surface. Return changed chunks only when
    /// sixteen compatible packets really became one supported solid cell.
    pub fn settle_on(
        &mut self,
        world: &mut PhysicsWorld,
        ground: TerrainBodyMut<'_>,
        tick: u64,
    ) -> Option<Vec<ChunkId>> {
        if self.packets.is_empty() {
            return None;
        }
        let frame = self.frame.cache(world);
        let body = ground.assembly.body();
        let spin = world.kinematics(body).unwrap().2;
        let frame_body = self.frame.planet.and_then(|id| world.body_handle(id));
        if self.packets.len() >= 96 && engine_core::parallel::enabled() {
            let pose = world.motion(body).unwrap();
            let inv_sc = self.rotation.sin_cos(-pose.angle);
            let fwd_sc = self.rotation.sin_cos(pose.angle);
            let field = &*ground.terrain;
            let geometry = &*ground.geometry;
            let world_ref = &*world;
            let n = self.packets.len();
            self.settle_scratch.resize(n, (None, false, 0.0));
            let eval = |slice: &[Packet], out: &mut [(Option<CellCoord>, bool, f32)]| {
                for (p, dst) in slice.iter().zip(out.iter_mut()) {
                    let (position, linear_velocity, angular_velocity, collider_handle) = world_ref
                        .single_collider_kinematics(p.grain.body(), p.grain.collider())
                        .unwrap();
                    let point = GrainRotation::rotate_with(position - pose.position, inv_sc);
                    if let Some(cell) = geometry.source_cell(field, point) {
                        *dst = (Some(cell), false, 0.0);
                        continue;
                    }
                    let up = frame.up(position);
                    let relative = linear_velocity - frame.velocity(position);
                    let still = relative.length_squared() < 0.22 * 0.22
                        && (angular_velocity - spin).abs() * WIDTH < 0.35
                        && world_ref.has_supporting_contact_handle(
                            collider_handle,
                            up,
                            frame_body,
                            |pos| frame.velocity(pos),
                        );
                    let lift_dot = if !still && p.landed {
                        relative.dot(up)
                    } else {
                        0.0
                    };
                    *dst = (None, still, lift_dot);
                }
            };
            let mid = n / 2;
            let (left_pkts, right_pkts) = self.packets.split_at(mid);
            let (left_out, right_out) = self.settle_scratch.split_at_mut(mid);
            engine_core::parallel::join(
                || eval(left_pkts, left_out),
                || eval(right_pkts, right_out),
            );
            for i in 0..n {
                let (penetrated, mut still, mut lift_dot) = self.settle_scratch[i];
                if let Some(cell) = penetrated {
                    let id = self.packets[i].grain.body();
                    let radius = self.packets[i].grain.radius();
                    let collider_id = self.packets[i].grain.collider();
                    let (mut position, mut linear_velocity, angular_velocity, collider_handle) =
                        world.single_collider_kinematics(id, collider_id).unwrap();
                    let point = GrainRotation::rotate_with(position - pose.position, inv_sc);
                    if let Some((outside, normal)) =
                        self.clearance(ground.terrain, ground.geometry, point, cell, radius)
                    {
                        let angle = world.motion(id).unwrap().angle;
                        let outside = pose.position + GrainRotation::rotate_with(outside, fwd_sc);
                        let normal = GrainRotation::rotate_with(normal, fwd_sc);
                        let into = (linear_velocity - frame.velocity(outside))
                            .dot(normal)
                            .min(0.);
                        let new_vel = linear_velocity - normal * into;
                        world.set_pose(id, outside, angle, true);
                        world.set_velocity(id, new_vel, angular_velocity, true);
                        position = outside;
                        linear_velocity = new_vel;
                    }
                    let up = frame.up(position);
                    let relative = linear_velocity - frame.velocity(position);
                    still = relative.length_squared() < 0.22 * 0.22
                        && (angular_velocity - spin).abs() * WIDTH < 0.35
                        && world.has_supporting_contact_handle(
                            collider_handle,
                            up,
                            frame_body,
                            |pos| frame.velocity(pos),
                        );
                    lift_dot = relative.dot(up);
                }
                let p = &mut self.packets[i];
                if still {
                    p.quiet = p.quiet.saturating_add(1).min(WAIT);
                    if p.resting() {
                        p.landed = true;
                    }
                } else {
                    p.quiet = 0;
                    if p.landed && lift_dot > LIFT_SPEED {
                        self.totals.relifted += 1;
                        p.landed = false;
                    }
                }
            }
        } else {
            self.constrain_on_cached(world, body, ground.terrain, ground.geometry, frame);
            for (p, &(position, linear_velocity, angular_velocity, collider_handle)) in
                self.packets.iter_mut().zip(self.kinematics_scratch.iter())
            {
                let up = frame.up(position);
                let relative = linear_velocity - frame.velocity(position);
                let still = relative.length_squared() < 0.22 * 0.22
                    && (angular_velocity - spin).abs() * WIDTH < 0.35
                    && world.has_supporting_contact_handle(
                        collider_handle,
                        up,
                        frame_body,
                        |pos| frame.velocity(pos),
                    );
                if still {
                    p.quiet = p.quiet.saturating_add(1).min(WAIT);
                    if p.resting() {
                        p.landed = true;
                    }
                } else {
                    p.quiet = 0;
                    if p.landed && relative.dot(up) > LIFT_SPEED {
                        self.totals.relifted += 1;
                        p.landed = false;
                    }
                }
            }
        }
        if tick.is_multiple_of(6) {
            return self.pack_on(world, ground);
        }
        None
    }
}

impl Default for Dust {
    fn default() -> Self {
        Self::new()
    }
}
impl<'a> From<&'a mut TerrainFragment> for TerrainBodyMut<'a> {
    fn from(f: &'a mut TerrainFragment) -> Self {
        Self {
            terrain: &mut f.terrain,
            geometry: &mut f.geometry,
            assembly: &mut f.assembly,
        }
    }
}
