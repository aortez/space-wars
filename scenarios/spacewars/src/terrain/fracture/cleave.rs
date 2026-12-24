//! Three rock sections, each a moving terrain body. A separate bond
//! bridges each pair of touching cells through the depth of the slab.
use super::*;
use engine_material::{Beam, Connection, ROCK};
use engine_rapier::{
    terrain::fines::CELL_SIZE as CELL,
    world::{AnchorSpec, BodyId, Flexure, JointId, JointRole},
};

const LAYERS: usize = 3;
// Columns immediately to the left of each joint in the planet grid.
const CUTS: [i32; 4] = [-13, -7, 6, 12];
const SEPARATION: f32 = ROCK.toughness * CELL * CELL * pulse::DEPTH;

const BOTTOM: i32 = 40;
const GAUGE_Y: f32 = BOTTOM as f32 * CELL;

fn top(heavy: bool) -> i32 {
    BOTTOM + if heavy { 22 } else { 16 }
}

pub(crate) fn cell(x: i32, y: i32, heavy: bool) -> bool {
    let x = x.abs();
    match x {
        0..=6 => (BOTTOM..top(heavy)).contains(&y),
        7..=12 => (BOTTOM..BOTTOM + LAYERS as i32).contains(&y),
        13..=42 => y <= 42 && (y >= 38 || x > 22),
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Layer {
    /// Remaining strength on the weaker face. Zero once severed.
    pub strength: u8,
    /// Stored energy / fracture cost at the last solve with both faces.
    pub ratio: f32,
    pub broken: Option<u64>,
    /// Energy released by a mechanical break. A cutter pays separately.
    pub work_kj: f32,
    pub cost_kj: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Section {
    /// Bottom to top. Shear is the magnitude of the sum of filtered
    /// transverse reactions across surviving layers, in kN.
    pub layers: [Layer; LAYERS],
    pub shear: f32,
    pub opened: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Span {
    /// Left bank, left shoulder, right shoulder, right bank.
    pub joints: [Section; 4],
    /// Initial tonnes on the left, in the middle and on the right.
    pub mass: [f32; 3],
    /// First tick without a bonded path to either bank. Contact can
    /// still hold up a detached section.
    pub released: [Option<u64>; 3],
    /// Drop of the crown's original bottom centre in the planet frame (m).
    pub sag: f32,
}
#[derive(Clone, Debug)]
struct Bond {
    joint: Flexure,
    faces: [CellCoord; 2],
    signed: f32,
}
#[derive(Clone, Debug)]
pub(crate) struct Slab {
    parts: [BodyId; 3],
    bonds: [[Bond; LAYERS]; 4],
    gauge: Vec2,
    pub report: Span,
}

pub(crate) fn install(state: &mut SpacewarsState, heavy: bool) {
    let ground = &state.terrain.planets[&0];
    let planet = ground.assembly.body();
    let field = &ground.field;
    let center = field.local_to_cell(Vec2::ZERO).unwrap();
    let groups = CUTS.windows(2).map(|pair| {
        let mut cells = Vec::new();
        for x in pair[0] + 1..=pair[1] {
            for y in BOTTOM..top(heavy) {
                if cell(x, y, heavy) {
                    cells.push(CellCoord::new(center.x + x, center.y + y));
                }
            }
        }
        cells
    });
    let plan = PreparedRelease::partition(field, groups).unwrap();
    assert_eq!(plan.fragment_count(), 3);
    let first = state.terrain.next_fragment;
    commit_release(state, planet.entity, plan, 0).unwrap();
    let parts = [0, 1, 2].map(|i| state.terrain.fragments[&(first + i)].assembly.body());
    let world = &mut state.physics.world;
    let p = world.motion(planet).unwrap();
    let rotate = |x: Vec2| GrainRotation::Wide.rotate(x, p.angle);
    let axis = rotate(Vec2::X);
    let local = |world: &PhysicsWorld, id, at: Vec2| {
        let b = world.motion(id).unwrap();
        GrainRotation::Wide.rotate(at - b.position, -b.angle)
    };
    let gauge = local(world, parts[1], p.position + rotate(Vec2::new(0., GAUGE_Y)));
    let mut report = Span {
        mass: parts.map(|b| world.body_mass(b).unwrap()),
        ..Default::default()
    };
    let chain = [planet, parts[0], parts[1], parts[2], planet];
    let bonds = std::array::from_fn(|i| {
        let mut ends = [chain[i], chain[i + 1]];
        let direction = if i == 3 {
            ends.reverse();
            -axis
        } else {
            axis
        };
        std::array::from_fn(|j| {
            let at = p.position
                + rotate(Vec2::new(
                    (CUTS[i] as f32 + 0.5) * CELL,
                    GAUGE_Y + CELL * j as f32,
                ));
            let faces = std::array::from_fn(|side| {
                let b = ends[side];
                let pt = at + direction * ((side as f32 - 0.5) * CELL);
                let field = state.terrain.field(b.entity).unwrap();
                let c = field.local_to_cell(local(world, b, pt)).unwrap();
                assert_eq!(field.cell(c).unwrap().durability, pulse::HARDNESS);
                c
            });
            let spec = AnchorSpec {
                support: ends[0],
                body: ends[1],
                at,
                axis: direction,
                connection: Connection::new(ROCK, Beam::new(pulse::DEPTH, CELL, CELL)).unwrap(),
            };
            let id = JointId::new(ends[1].entity, JointRole::new(1 + (i * LAYERS + j) as u32));
            let joint = Flexure::insert_anchor(world, id, spec).unwrap();
            report.joints[i].layers[j].strength = pulse::HARDNESS;
            Bond {
                joint,
                faces,
                signed: 0.,
            }
        })
    });
    state.terrain.fracture.as_mut().unwrap().slab = Some(Box::new(Slab {
        parts,
        bonds,
        gauge,
        report,
    }));
}

impl Slab {
    pub(crate) fn attached(&self, id: PhysicsId) -> bool {
        self.parts
            .iter()
            .enumerate()
            .any(|(i, b)| b.entity == id && self.report.released[i].is_none())
    }

    pub(super) fn audit(&self, world: &PhysicsWorld) -> Result<(), TerrainError> {
        for (links, section) in self.bonds.iter().zip(&self.report.joints) {
            for (link, r) in links.iter().zip(&section.layers) {
                if link.joint.sample(world).is_some() != r.broken.is_none()
                    || (r.strength == 0) != r.broken.is_some()
                    || ![r.ratio, r.cost_kj, r.work_kj, section.shear]
                        .into_iter()
                        .all(f32::is_finite)
                    || r.cost_kj > r.work_kj + 0.001
                {
                    return Err(TerrainError("invalid roof bond"));
                }
            }
        }
        Ok(())
    }

    fn step(&mut self, state: &mut SpacewarsState, tick: u64, dt: f32) {
        let world = &mut state.physics.world;
        if let Some(b) = world.motion(self.parts[1]) {
            let p = world
                .motion(state.terrain.planets[&0].assembly.body())
                .unwrap();
            let tip = b.position - p.position + GrainRotation::Wide.rotate(self.gauge, b.angle);
            self.report.sag = GAUGE_Y - GrainRotation::Wide.rotate(tip, -p.angle).y;
        }
        for (links, section) in self.bonds.iter_mut().zip(&mut self.report.joints) {
            section.shear = 0.;
            for (link, r) in links.iter_mut().zip(&mut section.layers) {
                if r.broken.is_some() {
                    continue;
                }
                let hp = link
                    .joint
                    .ends()
                    .into_iter()
                    .zip(link.faces)
                    .map(|(body, c)| {
                        state
                            .terrain
                            .field(body.entity)
                            .and_then(|f| f.cell(c))
                            .map_or(0, |c| c.durability)
                    })
                    .min()
                    .unwrap()
                    .min(r.strength);
                // A missing face severs only this bond. The remaining layers
                // see the changed stiffness on the next solve.
                if hp < r.strength {
                    link.joint
                        .soften(world, f32::from(hp) / f32::from(pulse::HARDNESS));
                    r.strength = hp;
                    if hp == 0 {
                        r.broken = Some(tick);
                        continue;
                    }
                }
                // Refresh after a terrain edit has no new solver impulse.
                if dt > 0. {
                    let sample = link.joint.sample(world).unwrap();
                    let force = sample.impulse.y * world.solver_iterations() as f32 / dt;
                    link.signed += (force - link.signed) * dt / (dt + 0.12);
                    let energy =
                        sample.linear_energy + 0.5 * sample.stiffness * sample.turn * sample.turn;
                    let cost = SEPARATION * f32::from(hp) / f32::from(pulse::HARDNESS);
                    r.ratio = energy / cost;
                    if energy >= cost {
                        r.work_kj = link.joint.soften(world, 0.).unwrap();
                        r.cost_kj = cost;
                        r.strength = 0;
                        r.broken = Some(tick);
                        continue;
                    }
                }
                section.shear += link.signed;
            }
            section.shear = section.shear.abs();
            if section.layers.iter().all(|l| l.broken.is_some()) {
                section.opened.get_or_insert(tick);
            }
        }
        for (i, t) in self.report.released.iter_mut().enumerate() {
            let cut = |s: &Section| s.opened.is_some();
            if self.report.joints[..=i].iter().any(cut)
                && self.report.joints[i + 1..].iter().any(cut)
            {
                t.get_or_insert(tick);
            }
        }
    }
}

pub(super) fn update(state: &mut SpacewarsState, tick: u64, dt: f32) {
    if let Some(mut slab) = state.terrain.fracture.as_mut().and_then(|t| t.slab.take()) {
        slab.step(state, tick, dt);
        state.terrain.fracture.as_mut().unwrap().slab = Some(slab);
    }
}
