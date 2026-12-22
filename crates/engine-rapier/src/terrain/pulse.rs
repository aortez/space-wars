//! Short elastic response of the field at a real contact. A half-metre cell
//! weighs 0.25 t in the terrain solver. Match that mass with a slice of rock.
use super::{Terrain, Vec2, fines as dust};
use engine_material::ROCK;
use engine_terrain::{Brush, CellCoord, EditMode, MaterialId, TerrainEdit};

/// One unit of intact reference rock strength, in damage points.
pub const HARDNESS: u8 = 100;

pub const DEPTH: f32 = 1. / ROCK.density;
// A quarter cell per integration step. In the time followed here a
// longitudinal wave travels 7 m. A guard ring keeps the window edge away
// from the wave front. The patch only lives for this impact.
const SIDE: usize = 37;
// A 12 m transit at 0.5 m per cell, plus a six-cell guard ring.
const LONG_SIDE: usize = 61;
const LONG_STEPS: usize = 96;
const INTERVAL: usize = 4;
const _: () = assert!(LONG_STEPS.is_multiple_of(INTERVAL));
// A friable interface. Compression still needs rock's elastic limit.
// Once open, separating it is cheaper than pulverizing the rock within.
const BED_STRENGTH: f32 = 0.05;
const BED_TOUGHNESS: f32 = 0.012;
const STEPS: usize = 56;
const COURANT: f32 = 0.25;

struct Node {
    cell: CellCoord,
    durability: u8,
    // Displacement multiplied by wave speed / cell width. This gives the
    // spring extension and velocity the same units.
    offset: Vec2,
    velocity: Vec2,
    impulse: Vec2,
    peak: Vec2,
    strain_sq: f32,
    opening_sq: f32,
    signed_peak: f32,
    bed: bool,
}

/// An impact in the local coordinates of one field. Work is the share
/// assigned to this face, in kJ.
#[derive(Clone, Copy, Debug)]
pub struct Source {
    pub entry: CellCoord,
    pub normal: Vec2,
    pub work: f32,
}

impl Source {
    fn expansion(self, at: CellCoord) -> Vec2 {
        let x = at.x - self.entry.x;
        let y = at.y - self.entry.y;
        if x.abs() + y.abs() <= 1 {
            (Vec2::new(x as f32, y as f32) + self.normal * 0.5).normalized()
        } else {
            Vec2::ZERO
        }
    }
}

pub struct Response {
    pub edits: Vec<TerrainEdit>,
    pub kicks: Vec<Kick>,
    pub fracture: f32,
    pub limited: usize,
}

/// One source cell and its motion in the frame of the struck field.
pub struct Kick {
    pub edit: usize,
    pub cell: CellCoord,
    pub velocity: Vec2,
    excess: f32,
    pub fine: bool,
}

pub fn solve(
    field: &Terrain,
    entry: CellCoord,
    normal: Vec2,
    work: f32,
    fine_room: Option<usize>,
    lifts: &mut [dust::Lift],
) -> Response {
    solve_traced(field, entry, normal, work, fine_room, lifts, |_, _| {})
}

pub fn solve_traced(
    field: &Terrain,
    entry: CellCoord,
    normal: Vec2,
    work: f32,
    fine_room: Option<usize>,
    lifts: &mut [dust::Lift],
    record: impl FnMut(CellCoord, f32),
) -> Response {
    run::<SIDE>(
        field,
        Source {
            entry,
            normal,
            work,
        },
        None,
        fine_room,
        lifts,
        record,
        None,
    )
}

mod wave;
pub use wave::{Sample, Wave};

fn run<const SIDE: usize>(
    field: &Terrain,
    first: Source,
    second: Option<Source>,
    fine_room: Option<usize>,
    lifts: &mut [dust::Lift],
    mut record: impl FnMut(CellCoord, f32),
    mut wave: Option<&mut Wave>,
) -> Response {
    let extended = wave.is_some();
    let steps = if extended { LONG_STEPS } else { STEPS };
    let radius = (SIDE / 2) as i32;
    let entry = second.map_or(first.entry, |b| {
        CellCoord::new(
            (first.entry.x + b.entry.x) / 2,
            (first.entry.y + b.entry.y) / 2,
        )
    });
    let width = field.cell_size();
    let mass = width * width;
    // A loose piece may occupy just a few cells of the wave window.
    // Preserve the grid indices and traversal order for the occupied part.
    let x_range = (-radius).max(-entry.x)..=(radius).min(field.width() as i32 - 1 - entry.x);
    let y_range = (-radius).max(-entry.y)..=(radius).min(field.height() as i32 - 1 - entry.y);
    let cells = x_range.clone().count() * y_range.clone().count();
    let mut nodes = Vec::with_capacity(cells);
    let mut bonds = Vec::with_capacity(cells * 4);
    let mut grid = [[usize::MAX; SIDE]; SIDE];
    let index = grid.as_flattened_mut();
    let mut weight = 0.;
    // The bonds are in scan order. Store each row's first bond so the
    // leading and trailing untouched rows need no spring calculations.
    let mut rows = [0; SIDE];
    for (row, y) in rows.iter_mut().zip(-radius..=radius) {
        *row = bonds.len();
        if !y_range.contains(&y) {
            continue;
        }
        for x in x_range.clone() {
            let at = CellCoord::new(entry.x + x, entry.y + y);
            let Some(cell) = field.cell(at).filter(|c| c.material != MaterialId::VOID) else {
                continue;
            };
            let i = nodes.len();
            let pos = (y + radius) as usize * SIDE + (x + radius) as usize;
            index[pos] = i;
            if x > -radius && index[pos - 1] != usize::MAX {
                bonds.push((index[pos - 1], i, Vec2::X, 2. / 3.));
            }
            if y > -radius && index[pos - SIDE] != usize::MAX {
                bonds.push((index[pos - SIDE], i, Vec2::Y, 2. / 3.));
            }
            // Diagonal braces transmit shear only inside a full square.
            // Two corners meeting across empty space cannot carry a load.
            if x > -radius
                && y > -radius
                && [pos - 1, pos - SIDE, pos - SIDE - 1]
                    .iter()
                    .all(|&p| index[p] != usize::MAX)
            {
                let unit = std::f32::consts::FRAC_1_SQRT_2;
                bonds.push((index[pos - SIDE - 1], i, Vec2::new(unit, unit), 1. / 3.));
                bonds.push((
                    index[pos - SIDE],
                    index[pos - 1],
                    Vec2::new(-unit, unit),
                    1. / 3.,
                ));
            }
            // The contact and its immediate face neighbours share a single
            // expansion, centred half a cell into the struck face. From here
            // only bonds between occupied faces can carry the disturbance.
            let velocity = first.expansion(at);
            weight += velocity.length_squared();
            nodes.push(Node {
                cell: at,
                durability: cell.durability,
                offset: Vec2::ZERO,
                velocity,
                impulse: Vec2::ZERO,
                peak: Vec2::ZERO,
                strain_sq: 0.,
                opening_sq: 0.,
                signed_peak: 0.,
                bed: wave.as_ref().is_some_and(|w| w.bed == cell.material),
            });
        }
    }
    // Follow the actual supporting cells. Only the outward half of
    // their motion can launch dirt resting on the surface.
    let mut supports: Vec<_> = lifts
        .iter_mut()
        .filter_map(|lift| {
            let x = lift.cell.x - entry.x + radius;
            let y = lift.cell.y - entry.y + radius;
            if !(0..SIDE as i32).contains(&x) || !(0..SIDE as i32).contains(&y) {
                return None;
            }
            let i = index[y as usize * SIDE + x as usize];
            (i != usize::MAX).then_some((i, lift))
        })
        .collect();
    let speed = (2. * first.work / (mass * weight)).sqrt();
    let mut work = first.work;
    if let Some(other) = second {
        // Both sources act on the same springs at the same instant. Cap
        // constructive overlap at the paid work. Destructive interference
        // loses energy and must never amplify a nearly cancelled velocity.
        let weight: f32 = nodes
            .iter()
            .map(|n| other.expansion(n.cell).length_squared())
            .sum();
        let speed_b = (2. * other.work / (mass * weight)).sqrt();
        let mut energy = 0.;
        for n in &mut nodes {
            n.velocity = n.velocity * speed + other.expansion(n.cell) * speed_b;
            energy += 0.5 * mass * n.velocity.length_squared();
        }
        work += other.work;
        let scale = if energy > work {
            (work / energy).sqrt()
        } else {
            1.
        };
        work = work.min(energy);
        for n in &mut nodes {
            n.velocity *= scale;
        }
    } else {
        for node in &mut nodes {
            node.velocity *= speed;
        }
    }
    for node in &mut nodes {
        node.peak = node.velocity;
    }
    // Calibrate a viscous loss to one cycle at the reference frequency
    // (wave speed / cell width). The transient is integrated in these units.
    let loss = -(1. - ROCK.damping).ln() / std::f32::consts::TAU;
    // Expansion reaches the source and its immediate neighbours. The
    // integrator adds impulses only after visiting every spring, so the
    // next step can reach at most one more row in either direction.
    // Include supporting packets as potential sources too.
    let mut reach = second.map_or(0, |b| {
        first.entry.y.abs_diff(b.entry.y).div_ceil(2) as usize
    });
    for (_, lift) in &supports {
        reach = reach.max(lift.cell.y.abs_diff(entry.y) as usize);
    }
    for step in 0..steps {
        for (i, lift) in &mut supports {
            lift.press(&mut nodes[*i].velocity, mass);
        }
        for node in &mut nodes {
            node.offset += node.velocity * COURANT;
            node.impulse = Vec2::ZERO;
        }
        // Vertical and diagonal springs are stored in the higher row.
        let span = reach + 1 + step;
        let start = rows[(SIDE / 2).saturating_sub(span)];
        let end = rows
            .get(SIDE / 2 + span + 2)
            .copied()
            .unwrap_or(bonds.len());
        for &(a, b, axis, k) in &bonds[start..end] {
            let stretch = (nodes[b].offset - nodes[a].offset).dot(axis);
            let rate = (nodes[b].velocity - nodes[a].velocity).dot(axis);
            let impulse = axis * (k * (stretch + rate * loss) * COURANT);
            nodes[a].impulse += impulse;
            nodes[b].impulse -= impulse;
            let strain_sq = stretch * stretch * k * 1.5;
            if extended {
                // Keep the first peak on a tie. A negative signed strain
                // closes the face, so it cannot raise the opening maximum.
                let signed = strain_sq.copysign(stretch);
                for i in [a, b] {
                    let n = &mut nodes[i];
                    n.opening_sq = n.opening_sq.max(signed);
                    n.signed_peak = if strain_sq > n.signed_peak.abs() {
                        signed
                    } else {
                        n.signed_peak
                    };
                }
            } else {
                nodes[a].strain_sq = nodes[a].strain_sq.max(strain_sq);
                nodes[b].strain_sq = nodes[b].strain_sq.max(strain_sq);
            }
        }
        if (step + 1).is_multiple_of(INTERVAL)
            && let Some(w) = wave.as_mut()
        {
            let mut frame = vec![];
            for node in &mut nodes {
                // Fold in all peaks, including those too small to display.
                node.strain_sq = node.strain_sq.max(node.signed_peak.abs());
                let signed_work = 0.5 * mass * node.signed_peak;
                if signed_work.abs() > 0.0001 {
                    frame.push(Sample {
                        cell: node.cell,
                        signed_work,
                        velocity: node.velocity,
                    });
                }
                node.signed_peak = 0.;
            }
            w.frames.push(frame);
        }
        for node in &mut nodes {
            node.velocity += node.impulse;
            if node.velocity.length_squared() > node.peak.length_squared() {
                node.peak = node.velocity;
            }
        }
    }

    let mut response = Response {
        edits: Vec::new(),
        kicks: Vec::new(),
        fracture: 0.,
        limited: 0,
    };
    // A packet exchanged momentum during the solve. Debit that delivery
    // once, before competing peaks can spend work on cuts and ejection.
    let lifted = lifts.iter().map(dust::Lift::energy).sum::<f32>();
    if lifted > work {
        let scale = (work / lifted).sqrt();
        for lift in lifts {
            lift.speed *= scale;
        }
        return response;
    }
    let work = work - lifted;
    let limit_sq = ROCK.strength.powi(2) / (ROCK.stiffness * ROCK.density);
    let cost = ROCK.toughness * width * width * DEPTH / f32::from(HARDNESS);
    // Stress below the elastic limit leaves no damage. Peaks occur at
    // different instants, so their sum can exceed the whole incoming budget.
    let price = |n: &Node| if n.bed { cost * BED_TOUGHNESS } else { cost };
    let load = |node: &Node| {
        let excess = (node.strain_sq - limit_sq).max(0.);
        0.5 * mass
            * if node.bed {
                excess.max(node.opening_sq - limit_sq * BED_STRENGTH.powi(2))
            } else {
                excess
            }
    };
    let demand = |node: &Node| load(node).min(price(node) * node.durability as f32);
    let total: f32 = nodes.iter().map(demand).sum();
    let fraction = if total > work { work / total } else { 1. };
    for node in nodes {
        record(node.cell, 0.5 * mass * node.strain_sq);
        let cost = price(&node);
        let spent = (demand(&node) * fraction / cost + 1e-5).floor() as u8;
        if spent == 0 {
            continue;
        }
        response.fracture += spent as f32 * cost;
        response.edits.push(TerrainEdit {
            brush: Brush::Circle {
                center: node.cell,
                radius: 0,
            },
            mode: EditMode::Damage(spent),
        });
        if spent >= node.durability {
            if node.bed {
                wave.as_mut().unwrap().failures.push(node.cell);
            }
            response.kicks.push(Kick {
                edit: response.edits.len() - 1,
                cell: node.cell,
                velocity: node.peak,
                excess: (load(&node) * fraction - spent as f32 * cost).max(0.),
                fine: false,
            });
        }
    }
    if let Some(room) = fine_room {
        response.subdivide(room, work, cost * f32::from(HARDNESS));
    }
    let kinetic: f32 = response
        .kicks
        .iter()
        .map(|k| 0.5 * mass * k.velocity.length_squared())
        .sum();
    if kinetic > 0. {
        // The peaks are not simultaneous. Cap their combined launch energy
        // at the unspent work surviving half a reference cycle.
        let recovered = (work - response.fracture).max(0.) * (1. - ROCK.damping).sqrt();
        let scale = (recovered / kinetic).min(1.).sqrt();
        for k in &mut response.kicks {
            k.velocity *= scale;
        }
    }
    response
}

impl Response {
    /// Split only when the local peak can pay for the extra fracture planes.
    /// A peak is a test for eligibility, never a second supply of energy.
    fn subdivide(&mut self, room: usize, work: f32, break_cost: f32) {
        let cost = (2 * (dust::DIVISIONS - 1)) as f32 * break_cost;
        let mut eligible: Vec<_> = self.kicks.iter_mut().filter(|k| k.excess >= cost).collect();
        // Prefer the most strained cells when the pool is nearly full.
        // The edit list itself must stay in terrain release order.
        eligible.sort_by(|a, b| b.excess.total_cmp(&a.excess));
        for (i, kick) in eligible.into_iter().enumerate() {
            if self.fracture + cost > work {
                break;
            }
            if i >= room {
                self.limited += 1;
                continue;
            }
            self.fracture += cost;
            kick.fine = true;
        }
    }
}

use super::{BodyMotion, GrainSeed, MaterialEdit, PhysicsWorld, PreparedRelease, TerrainGrain};
/// Preserve the source cells and their relative launch velocities across
/// the cut. The parent can disappear when its last cell is released.
pub struct Ejecta {
    coarse: Vec<Vec2>,
    fine: Vec<(GrainSeed, Vec2)>,
}
impl Response {
    pub fn prepare(&self, source: &Terrain) -> (PreparedRelease, Ejecta) {
        let fine: Vec<_> = self
            .kicks
            .iter()
            .filter(|k| k.fine)
            .map(|kick| {
                (
                    GrainSeed {
                        cell: source.cell(kick.cell).unwrap(),
                        cell_size: source.cell_size(),
                        parent_offset: source.cell_center(kick.cell),
                    },
                    kick.velocity,
                )
            })
            .collect();
        let mut edits: Vec<_> = self
            .edits
            .iter()
            .copied()
            .map(MaterialEdit::Release)
            .collect();
        // These cells transfer directly to the fine pool. The ordinary
        // loose pool must never create a second, full-size copy.
        for kick in self.kicks.iter().filter(|k| k.fine) {
            edits[kick.edit] = MaterialEdit::Discard(self.edits[kick.edit]);
        }
        let plan = PreparedRelease::from_edits(source, edits).expect("local edits");

        let coarse = self
            .kicks
            .iter()
            .filter(|k| !k.fine)
            .map(|k| k.velocity)
            .collect();
        (plan, Ejecta { fine, coarse })
    }
}
impl Ejecta {
    pub fn fine_count(&self) -> usize {
        self.fine.len()
    }

    /// Commit already gave full-size clods the point velocity of their
    /// parent. Add only the relative kick, in the same order as the edits.
    pub fn launch<'a>(
        self,
        world: &mut PhysicsWorld,
        dust: &mut dust::Dust,
        next_id: &mut u64,
        motion: BodyMotion,
        center: Vec2,
        grains: impl Iterator<Item = &'a TerrainGrain>,
    ) -> f32 {
        let mut energy = 0.;
        for (grain, kick) in grains.zip(self.coarse) {
            let body = grain.body();
            let delta = dust.rotation.rotate(kick, motion.angle);
            energy += 0.5 * world.body_mass(body).unwrap() * delta.length_squared();
            world.apply_velocity_delta(body, delta, true);
        }
        for (seed, velocity) in self.fine {
            energy += dust.scatter(world, next_id, motion, center, seed, velocity);
        }
        energy
    }
}
