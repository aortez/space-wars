//! A packet represents a batch of fines, with the exact mass and inertia of
//! its part of the old cell. Until sixteen can be packed, every one is a real
//! grain with its own motion, contacts and support.
use super::*;
use engine_rapier::{
    terrain::{GrainSeed, TerrainGrain},
    world::BodyMotion,
};
use engine_terrain::{Cell, CellCoord, TerrainError};
use std::collections::BTreeSet;

mod packing;
#[cfg(test)]
mod tests;

pub(super) const DIVISIONS: usize = 4;
pub(super) const PER_CELL: usize = DIVISIONS * DIVISIONS;
const WIDTH: f32 = CELL_SIZE / DIVISIONS as f32;
const CAPACITY: usize = 24 * PER_CELL;
const WAIT: u8 = 18;
const LIFT_SPEED: f32 = 0.8;
// RMS spread relative to the launch speed. Its square is the share of
// launch energy in the expanding cloud. The rest moves the cloud as a whole.
const SCATTER: f32 = 0.35;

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

#[derive(Clone)]
pub(crate) struct Packet {
    pub grain: TerrainGrain,
    pub on_starting_strip: bool,
    quiet: u8,
    landed: bool,
}
impl Packet {
    pub(crate) fn resting(&self) -> bool {
        self.quiet >= WAIT
    }
}

/// One resting packet samples one surface of the struck field.
pub(super) struct Lift {
    pub cell: CellCoord,
    pub normal: Vec2,
    pub speed: f32,
    body: BodyId,
    from_crest: bool,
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

    pub fn apply(&self, world: &mut PhysicsWorld, angle: f32, report: &mut ResponseReport) {
        let delta = self.normal.rotate_radians(angle) * self.speed;
        if delta.y > LIFT_SPEED {
            world.apply_velocity_delta(self.body, delta, true);
            report.kinetic += self.energy();
            report.shaken += 1;
            report.crest_shaken += usize::from(self.from_crest);
        }
    }
}

#[derive(Clone)]
pub(crate) struct Dust {
    pub packets: Vec<Packet>,
    pub totals: DustReport,
    // Only for marking deposited cells while they still belong to the floor.
    pub deposits: BTreeSet<(i32, i32)>,
    cursor: usize,
}

impl Dust {
    pub(super) fn new() -> Self {
        Self {
            packets: Vec::new(),
            totals: DustReport {
                enabled: true,
                ..Default::default()
            },
            deposits: BTreeSet::new(),
            cursor: 0,
        }
    }

    pub(crate) fn report(&self) -> DustReport {
        DustReport {
            reopened_cells: self.totals.packed_cells - self.deposits.len() as u64,
            packets: self.packets.len(),
            resting: self.packets.iter().filter(|p| p.resting()).count(),
            ..self.totals
        }
    }

    pub(super) fn room(&self) -> Option<usize> {
        self.totals
            .enabled
            .then(|| (CAPACITY - self.packets.len()) / PER_CELL)
    }

    pub(crate) fn cells(&self) -> usize {
        self.packets.len() / PER_CELL
    }

    pub(crate) fn contains(&self, id: PhysicsId) -> bool {
        // IDs increase on creation and packing preserves their order.
        self.packets
            .binary_search_by_key(&id, |p| p.grain.id())
            .is_ok()
    }

    pub(super) fn supported(&self, world: &PhysicsWorld, field: &TerrainFragment) -> Vec<Lift> {
        self.packets
            .iter()
            .filter(|p| p.resting())
            .filter_map(|p| {
                let contact = world
                    .surface_contacts(p.grain.collider())
                    .filter(|c| c.collider.entity == field.id && quiet_support(c))
                    .max_by(|a, b| a.normal.y.total_cmp(&b.normal.y))?
                    .local_surface;
                let cell = field.geometry.contact_cell(
                    &field.terrain,
                    contact.position,
                    contact.normal,
                )?;
                Some(Lift {
                    body: p.grain.body(),
                    from_crest: p.on_starting_strip,
                    cell,
                    normal: contact.normal,
                    speed: 0.,
                })
            })
            .collect()
    }

    pub(crate) fn audit(&self, world: &PhysicsWorld, ground: &Terrain) -> Result<(), TerrainError> {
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
                    .is_none_or(|c| c.material != DIRT)
            })
            || self.totals.packed_cells + self.cells() as u64
                != self.totals.initial_cells + self.totals.produced_cells
        {
            return Err(TerrainError("unbalanced fine material"));
        }
        for packet in &self.packets {
            let grain = &packet.grain;
            if grain.cell().material != DIRT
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

    pub(crate) fn observe(&self, world: &PhysicsWorld) -> serde_json::Value {
        let packets: Vec<_> = self
            .packets
            .iter()
            .map(|p| {
                let m = world.motion(p.grain.body()).unwrap();
                (
                    p.grain.id().value(),
                    p.grain.cell(),
                    p.quiet,
                    p.landed,
                    p.on_starting_strip,
                    m.position.x,
                    m.position.y,
                    m.angle,
                    m.linear_velocity.x,
                    m.linear_velocity.y,
                    m.angular_velocity,
                )
            })
            .collect();
        serde_json::json!({"report":self.report(),"cursor":self.cursor,"packets":packets,"deposits":self.deposits})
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
        let grain = TerrainGrain::insert(
            world,
            PhysicsId::new(*next_id),
            GrainSeed {
                cell,
                cell_size: WIDTH,
                parent_offset: offset,
            },
            parent,
            center,
            TerrainSpec {
                collision_groups: engine_rapier::world::CollisionGroups::new(FINES, u32::MAX),
                ..TerrainSpec::default()
            },
        )
        .expect("reserved fine grain");
        *next_id += 1;
        let id = grain.body();
        // Small grains lose speed faster than whole clods, with the same gravity.
        world.set_damping(id, 1.6, 3.);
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
    pub(super) fn coat(
        &mut self,
        world: &mut PhysicsWorld,
        next_id: &mut u64,
        bank: &TerrainFragment,
    ) {
        let pose = world.motion(bank.assembly.body()).unwrap();
        let at = bank
            .terrain
            .local_to_cell(CREST - Vec2::splat(CELL_SIZE * 0.5))
            .unwrap();
        let cell = bank.terrain.cell(at).unwrap();
        for i in 0..PER_CELL {
            let x = (i as f32 - 0.5 * (PER_CELL - 1) as f32) * WIDTH * 1.5;
            let at = CREST + Vec2::new(x, WIDTH * 0.5);
            self.insert(world, next_id, pose, pose.position, cell, at);
            self.packets.last_mut().unwrap().on_starting_strip = true;
        }
        self.totals.initial_cells = 1;
    }

    /// Pay for lateral scatter from the cell's launch energy. Parent
    /// translation and spin come from the physical position of each grain.
    pub(super) fn scatter(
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
                let delta = (drift + spread[row * DIVISIONS + column]).rotate_radians(parent.angle);
                energy += 0.5 * WIDTH * WIDTH * delta.length_squared();
                world.apply_velocity_delta(id, delta, true);
            }
        }
        self.totals.produced_cells += 1;
        energy
    }

    // A fast grain can cross the floor in one step. A grain just released
    // from a falling cell's square corner can start inside the floor too.
    // Use the exposed surface of the owning cell, never an internal triangle
    // edge. The trial's fixed bank is at the world origin without rotation.
    fn constrain(&self, world: &mut PhysicsWorld, ground: &TerrainFragment) {
        let field = &ground.terrain;
        for p in &self.packets {
            let id = p.grain.body();
            let m = world.motion(id).unwrap();
            let Some(cell) = ground.geometry.source_cell(field, m.position) else {
                continue;
            };
            let outward = (m.position - field.cell_center(cell)).normalized();
            let Some((at, normal)) = ground
                .geometry
                .project_source_surface(field, cell, m.position, outward)
            else {
                continue;
            };
            let r = p.grain.radius();
            if at.distance_to(m.position) > CELL_SIZE * 0.5 {
                continue;
            }
            let outside = at + normal * r;
            if ground.geometry.source_cell(field, outside).is_some() {
                continue;
            }
            let into = m.linear_velocity.dot(normal).min(0.);
            world.set_pose(id, outside, m.angle, true);
            world.set_velocity(
                id,
                m.linear_velocity - normal * into,
                m.angular_velocity,
                true,
            );
        }
    }

    pub(crate) fn settle(
        &mut self,
        world: &mut PhysicsWorld,
        ground: &mut TerrainFragment,
        tick: u64,
    ) {
        if self.packets.is_empty() {
            return;
        }
        self.constrain(world, ground);
        for p in &mut self.packets {
            let m = world.motion(p.grain.body()).unwrap();
            let still = m.linear_velocity.length_squared() < 0.22 * 0.22
                && m.angular_velocity.abs() * WIDTH < 0.35
                && world
                    .surface_contacts(p.grain.collider())
                    .any(|c| quiet_support(&c));
            if still {
                p.quiet = p.quiet.saturating_add(1).min(WAIT);
                if p.resting() {
                    p.landed = true;
                }
            } else {
                p.quiet = 0;
                if p.landed && m.linear_velocity.y > LIFT_SPEED {
                    self.totals.relifted += 1;
                    p.landed = false;
                }
            }
        }
        if tick.is_multiple_of(6) {
            self.pack(world, ground);
        }
    }
}

fn quiet_support(c: &engine_rapier::world::SurfaceContact) -> bool {
    c.normal.y > 0.25 && c.separation <= 0.005 && c.velocity.length_squared() < 0.22 * 0.22
}
