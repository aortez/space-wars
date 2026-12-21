//! Sustained pressure on the roof and supports of the second chamber.
//! In Rupture a surviving frame can carry a new load after a stone opens.
use super::*;
use crate::siege::Floor;
use engine_material::{Beam, ROCK};
use std::collections::{BTreeSet, VecDeque};

mod frame;
pub(crate) use frame::fault;
pub use frame::{RoofPanel, StoneStress, StressMap};

type Loads = [f32; Floor::WIDTH];
// At the lab's fixed 60 Hz, require 200 ms of uninterrupted bearing.
const WINDOW: usize = 12;
const MAX_SPEED: f32 = 0.5;
// Batch partial damage, but always commit the last point of a crack.
const SCORE: u8 = 5;

#[derive(Debug, Clone, Copy)]
pub struct Section {
    pub tick: u64,
    /// Vertical loads and side bank reactions in kN, left to right.
    /// A pier can carry the rest through the base (see StressMap).
    pub loads: Loads,
    pub reactions: [f32; 2],
    /// Simple beam moments at the column centres in kN m. Zero for a frame.
    pub moments: Loads,
    pub column: usize,
    pub local: Vec2,
    /// Critical stress magnitude and long-term limit in kPa.
    pub stress: f32,
    /// Unfiltered stress at the same section, in kPa.
    pub instant: f32,
    pub limit: f32,
    pub remaining: u8,
    pub damage: u8,
}

#[derive(Clone, Debug)]
struct Sample {
    revision: u64,
    loads: Loads,
    dt: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct StoneFailure {
    pub tick: u64,
    /// Stress on the failing face just before the stone left the frame.
    pub stone: StoneStress,
}

#[derive(Clone, Debug)]
pub struct Flexure {
    floor: Floor,
    bed: MaterialId,
    pending: Option<Sample>,
    history: VecDeque<Loads>,
    wear: Vec<f32>,
    frame: Option<frame::Masonry>,
    /// Committed pressure breaks in the frame, one per removed stone.
    pub failures: Vec<StoneFailure>,
    /// Tick when the ledge survey took over permanently.
    pub handoff: Option<u64>,
    /// First missing top stone in Divide. A lower ligament may still connect the sides.
    pub breach: Option<u64>,
    /// Frozen at handoff. Absent while collecting fresh contacts.
    pub latest: Option<Section>,
    /// First tick with a committed score on the underside.
    pub first: Option<u64>,
    /// First pressure breakthrough, even if later stones also open.
    pub opened: Option<u64>,
    pub damage: u32,
    pub stale: u32,
    pub refused: u32,
    pub limited: u32,
}

fn bend(loads: &Loads, width: f32) -> ([f32; 2], Loads) {
    // A simply supported beam. Resolve both reactions, then cut at
    // each column centre and sum moments of the forces to its left.
    let mut banks = [0., 0.];
    for (i, &load) in loads.iter().enumerate() {
        let distance = (i as f32 + 0.5) / Floor::WIDTH as f32;
        banks[0] += load * (1. - distance);
        banks[1] += load * distance;
    }
    let mut shear = banks[0];
    let mut moment = 0.;
    let mut moments = [0.; Floor::WIDTH];
    for (i, &load) in loads.iter().enumerate() {
        moment += shear * width * 0.5;
        moments[i] = moment.max(0.);
        shear -= load;
        moment += shear * width * 0.5;
    }
    (banks, moments)
}

// Reject a single sharp spike without moving its force to a different
// column. Drop whole solves so the reactions still balance every load.
fn sustained(history: &VecDeque<Loads>) -> Loads {
    let mut order: [(usize, f32); WINDOW] = std::array::from_fn(|i| (i, history[i].iter().sum()));
    order.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut loads = [0.; Floor::WIDTH];
    for &(i, _) in &order[1..WINDOW - 1] {
        for (a, f) in loads.iter_mut().zip(history[i]) {
            *a += f / (WINDOW - 2) as f32;
        }
    }
    loads
}

impl Flexure {
    pub(crate) fn new(floor: Floor, bed: MaterialId, irregular: bool) -> Self {
        Self {
            floor,
            bed,
            pending: None,
            history: VecDeque::with_capacity(WINDOW),
            wear: vec![
                0.;
                Floor::WIDTH
                    * if irregular {
                        (Floor::TOP - floor.bottom() + Floor::CHAMBER) as usize
                    } else {
                        1
                    }
            ],
            frame: irregular.then(frame::Masonry::default),
            latest: None,
            first: None,
            opened: None,
            handoff: None,
            breach: None,
            failures: Vec::new(),
            damage: 0,
            stale: 0,
            refused: 0,
            limited: 0,
        }
    }

    pub fn stress_map(&self) -> Option<&StressMap> {
        self.frame.as_ref()?.latest.as_ref()
    }

    fn origin(&self, field: &Terrain) -> Option<CellCoord> {
        let zero = field.local_to_cell(Vec2::ZERO)?;
        let base = CellCoord::new(zero.x + Floor::LEFT, zero.y + self.floor.bottom());
        // A frame follows the actual contacts at the two walls and
        // the foot of each pier. Only the load surface has to be intact.
        if self.breach.is_some() {
            return Some(base);
        }
        if self.frame.is_some() {
            let top = zero.y + Floor::TOP - 1;
            for x in base.x..base.x + Floor::WIDTH as i32 {
                if field.cell(CellCoord::new(x, top))?.material == MaterialId::VOID {
                    return None;
                }
            }
            return Some(base);
        }
        // Require the full rectangular section including its two banks.
        for y in base.y..zero.y + Floor::TOP {
            for x in base.x - 1..=base.x + Floor::WIDTH as i32 {
                if field.cell(CellCoord::new(x, y))?.material == MaterialId::VOID {
                    return None;
                }
            }
        }
        Some(base)
    }

    pub(crate) fn sample(
        &mut self,
        world: &PhysicsWorld,
        planet: &PlanetTerrain,
        objects: &BTreeSet<u64>,
        dt: f32,
    ) {
        self.pending = None;
        if self.handoff.is_some() || !dt.is_finite() || dt <= 0. {
            return;
        }
        let field = &planet.field;
        let Some(origin) = self.origin(field) else {
            return;
        };
        let top = origin.y + Floor::TOP - self.floor.bottom() - 1;
        let id = planet.assembly.body();
        let budget = std::cell::Cell::new(8192);
        let mut loads = [0.; Floor::WIDTH];
        let Some(ground) = world.motion(id) else {
            return;
        };
        let top_y = field.cell_center(CellCoord::new(origin.x, top)).y + 0.5 * field.cell_size();
        // Only the chunks along this face can transmit pressure. Contacts
        // within the pile already contribute to the bottom reactions.
        for chunk in planet.geometry.chunks() {
            let bounds = field.chunk_bounds(chunk.id).unwrap();
            if top < bounds.min.y
                || top - i32::from(self.breach.is_some()) > bounds.max.y
                || bounds.max.x < origin.x
                || bounds.min.x >= origin.x + Floor::WIDTH as i32
            {
                continue;
            }
            for collider in planet.assembly.chunk_collider_ids(chunk) {
                for c in world.surface_contacts_bounded(collider, &budget) {
                    if c.normal_impulse <= 0. || !objects.contains(&c.collider.entity.value()) {
                        continue;
                    }
                    let Some(v) = world.velocity_at_point(id, c.position) else {
                        continue;
                    };
                    if (v - c.velocity).length() > MAX_SPEED {
                        continue;
                    }
                    let Some(m) = world
                        .collider_body(c.collider)
                        .and_then(|b| world.motion(b))
                    else {
                        continue;
                    };
                    let rot = GrainRotation::Wide;
                    let angle = m.angle - ground.angle;
                    let k = -rot.rotate(c.local_surface.normal, angle).y;
                    if k < 0.75 {
                        continue;
                    }
                    let p = rot.rotate(m.position - ground.position, -ground.angle)
                        + rot.rotate(c.local_surface.position, angle);
                    let Some(at) =
                        field.local_to_cell(Vec2::new(p.x, top_y - 0.5 * field.cell_size()))
                    else {
                        continue;
                    };
                    let Some(load) = loads.get_mut((at.x - origin.x) as usize) else {
                        continue;
                    };
                    // After a top stone tears out, the next course can
                    // still take direct hits. Never bridge a gap with load.
                    let face = if self.breach.is_some()
                        && field.cell(at).unwrap().material == MaterialId::VOID
                    {
                        top_y - field.cell_size()
                    } else {
                        top_y
                    };
                    if (p.y - face).abs() <= 0.08 {
                        *load += c.normal_impulse * k / dt;
                    }
                }
                if budget.get() == 0 {
                    self.limited += 1;
                    return;
                }
            }
        }
        if self.breach.is_some() || loads.iter().any(|&f| f > 0.) {
            self.pending = Some(Sample {
                revision: field.revision(),
                loads,
                dt,
            });
        }
    }

    fn beam(&self, field: &Terrain, loads: Loads, now: &Loads) -> (usize, Section) {
        let width = field.cell_size();
        let height = (Floor::TOP - self.floor.bottom()) as f32 * width;
        let z = Beam::new(pulse::DEPTH, height, width * Floor::WIDTH as f32).section_modulus();
        let (reactions, moments) = bend(&loads, width);
        let origin = self.origin(field).unwrap();
        // Score only the most overstressed tensile face. Missing material
        // on the top or bottom invalidates the intact beam altogether.
        let (column, at, remaining, stress, limit) = moments
            .iter()
            .enumerate()
            .map(|(i, &moment)| {
                let at = CellCoord::new(origin.x + i as i32, origin.y);
                let cell = field.cell(at).unwrap();
                let strength = if cell.material == self.bed { 0.1 } else { 0.2 };
                let limit = ROCK.strength
                    * strength
                    * (0.5 + 0.5 * f32::from(cell.durability) / f32::from(pulse::HARDNESS));
                (i, at, cell.durability, moment / z, limit)
            })
            .max_by(|a, b| (a.3 / a.4).total_cmp(&(b.3 / b.4)))
            .unwrap();
        let instant = bend(now, width).1[column] / z;
        (
            column,
            Section {
                tick: 0,
                loads,
                reactions,
                moments,
                column,
                local: field.cell_center(at),
                stress,
                limit,
                instant,
                remaining,
                damage: 0,
            },
        )
    }

    fn reset_loads(&mut self) {
        self.history.clear();
        self.wear.fill(0.);
    }

    fn clear_window(&mut self) {
        if let Some(frame) = &mut self.frame {
            frame.reset_panels();
        }
        self.reset_loads();
        self.clear_reading();
    }

    fn clear_reading(&mut self) {
        self.latest = None;
        if let Some(f) = &mut self.frame {
            f.latest = None
        }
    }

    pub(super) fn commit(&mut self, state: &mut SpacewarsState, dust: &mut Dust) {
        if self.handoff.is_some() {
            return;
        }
        let Some(sample) = self.pending.take() else {
            self.clear_window();
            return;
        };
        let field = &state.terrain.planets[&0].field;
        if field.revision() != sample.revision {
            self.stale += 1;
            self.clear_window();
            return;
        }
        let tick = (state.tick + 1).saturating_sub(siege::WARMUP);
        if self.breach.is_some() {
            self.commit_panels(state, dust, sample, tick);
            return;
        }
        if self.history.len() == WINDOW {
            self.history.pop_front();
        }
        self.history.push_back(sample.loads);
        if self.history.len() < WINDOW {
            self.clear_reading();
            return;
        }
        let loads = sustained(&self.history);
        let (idx, mut report) = if let Some(frame) = &mut self.frame {
            let zero = field.local_to_cell(Vec2::ZERO).unwrap();
            let base = CellCoord::new(zero.x + Floor::LEFT, zero.y + self.floor.bottom());
            let Some(reading) = frame.measure(field, base, self.bed, &loads, &sample.loads) else {
                self.clear_window();
                return;
            };
            reading
        } else {
            self.beam(field, loads, &sample.loads)
        };
        report.tick = tick;
        let stone = self.stress_map().map(|map| map.cells[map.peak]);
        self.score(state, dust, sample.dt, idx, &mut report, stone);
        self.latest = Some(report);
    }

    fn score(
        &mut self,
        state: &mut SpacewarsState,
        dust: &mut Dust,
        dt: f32,
        idx: usize,
        report: &mut Section,
        stone: Option<StoneStress>,
    ) {
        let field = &state.terrain.planets[&0].field;
        let Section {
            tick,
            stress,
            instant,
            limit,
            remaining,
            ..
        } = *report;
        let at = field.local_to_cell(report.local).unwrap();
        let crush = stone.is_some_and(|s| s.stress < 0.);
        let wear = &mut self.wear[idx];
        // A previous overload cannot finish an unloaded section.
        *wear += 60. * dt * (stress.min(instant) / limit - 1.).clamp(0., 2.);
        if *wear >= f32::from(SCORE.min(remaining)) {
            let damage = (*wear as u8).min(remaining);
            let id = physics::planet_entity(0);
            // A compressed grain-sized neck must not stay wedged as a
            // full clod. Use the same zero-kick abrasion as a loaded block.
            let paid = if crush {
                cutter::abrade(
                    state,
                    dust,
                    id,
                    at,
                    damage,
                    cutter::Launch::Grains([Vec2::ZERO; PER_CELL]),
                )
                .is_some()
            } else {
                let edit = TerrainEdit {
                    brush: Brush::Circle {
                        center: at,
                        radius: 0,
                    },
                    mode: EditMode::Damage(damage),
                };
                let plan = PreparedRelease::new(field, &[edit]).unwrap();
                release(state, id, plan, 0).is_some()
            };
            if paid {
                report.damage = damage;
                report.remaining -= damage;
                *wear -= f32::from(damage);
                self.first.get_or_insert(tick);
                self.damage += u32::from(damage);
                if report.remaining == 0 {
                    self.opened.get_or_insert(tick);
                    if let Some(stone) = stone {
                        self.failures.push(StoneFailure { tick, stone });
                    }
                    if self.breach.is_some() {
                        // The survey resets only the panels whose shapes changed.
                        return;
                    }
                    if matches!(self.floor, Floor::Rupture | Floor::Divide | Floor::Rescue) {
                        // Durability stays on surviving cells. Do not reuse
                        // contact impulses or fractional wear across a break.
                        self.reset_loads();
                    } else {
                        self.handoff = Some(tick);
                    }
                }
            } else {
                *wear = 0.;
                self.refused += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests;
