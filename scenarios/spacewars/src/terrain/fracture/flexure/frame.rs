//! A plane frame cut from the actual underground cells. Each node has
//! two translations and one rotation. Only shared faces transfer force.
use super::*;
use std::sync::Arc;
mod band;
mod divide;
pub(crate) mod fault;
mod sparse;
use band::Band;
pub use divide::RoofPanel;

#[derive(Debug, Clone, Copy)]
pub struct StoneStress {
    pub local: Vec2,
    /// Critical surface stress in kPa. Negative means compression.
    pub stress: f32,
    pub limit: f32,
    /// Normal to the face carrying the critical stress, in planet axes.
    pub axis: Vec2,
}

#[derive(Debug, Clone)]
pub struct StressMap {
    /// Loads on the roof are balanced by the left, right and base
    /// reactions in kN, expressed in planet axes.
    pub reactions: [Vec2; 3],
    pub cells: Vec<StoneStress>,
    pub peak: usize,
    /// Individual solves after a breach. Each range indexes cells above.
    pub panels: Vec<RoofPanel>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Masonry {
    model: Option<Arc<Frame>>,
    panels: Vec<divide::Panel>,
    pub(super) latest: Option<StressMap>,
}

// Number cells by column. The top row receives the measured load.
#[derive(Clone, Debug, PartialEq)]
struct Profile {
    cells: Vec<CellCoord>,
    roof: [Option<usize>; Floor::WIDTH],
    links: Vec<Link>,
    rows: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    Node(usize),
    Bank(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Link {
    a: usize,
    b: End,
    axis: Vec2,
}

impl Profile {
    /// Count only supports still joined to the crown. The foot of a
    /// severed pier may still touch the ground on the far side of a gap.
    fn braced(&self) -> bool {
        let mut reached = vec![false; self.cells.len()];
        let Some(root) = self.roof[0] else {
            return false;
        };
        reached[root] = true;
        let mut supports = [false; 3];
        loop {
            let mut changed = false;
            for link in &self.links {
                match link.b {
                    End::Bank(i) => supports[i] |= reached[link.a],
                    End::Node(j) if reached[j] != reached[link.a] => {
                        reached[j] = true;
                        reached[link.a] = true;
                        changed = true;
                    }
                    _ => {}
                }
            }
            if supports.into_iter().filter(|&s| s).count() >= 2 {
                return true;
            }
            if !changed {
                return false;
            }
        }
    }

    fn trace(field: &Terrain, origin: CellCoord, rows: usize) -> Self {
        let rock = |x, y| {
            field
                .cell(CellCoord::new(x, y))
                .is_some_and(|c| c.material != MaterialId::VOID)
        };
        let w = Floor::WIDTH;
        let mut nodes = vec![None; w * rows];
        let mut cells = vec![];
        let mut roof = [None; Floor::WIDTH];
        for (i, top) in roof.iter_mut().enumerate() {
            let x = origin.x + i as i32;
            for j in 0..rows {
                let y = origin.y + j as i32;
                if rock(x, y) {
                    nodes[i * rows + j] = Some(cells.len());
                    cells.push(CellCoord::new(x, y));
                }
            }
            let crown = (i + 1) * rows - 1;
            *top = nodes[crown].or(nodes[crown - 1]);
        }
        let mut links = vec![];
        for (a, c) in cells.iter().enumerate() {
            let i = (c.x - origin.x) as usize;
            let j = (c.y - origin.y) as usize;
            let at = i * rows + j;
            let mut add = |axis, b| links.push(Link { a, b, axis });
            if i == 0 && rock(c.x - 1, c.y) {
                add(-Vec2::X, End::Bank(0));
            }
            if i + 1 < w {
                if let Some(b) = nodes[at + rows] {
                    add(Vec2::X, End::Node(b));
                }
            } else if rock(c.x + 1, c.y) {
                add(Vec2::X, End::Bank(1));
            }
            if j == 0 && rock(c.x, c.y - 1) {
                add(-Vec2::Y, End::Bank(2));
            }
            if j + 1 < rows
                && let Some(b) = nodes[at + 1]
            {
                add(Vec2::Y, End::Node(b));
            }
        }
        Self {
            cells,
            roof,
            links,
            rows,
        }
    }
}

impl Flexure {
    /// A two-bank roof can acquire a free edge without losing the pier.
    /// While the frame owns it, the ledge survey must leave it in place.
    pub(crate) fn braced_roof(
        &mut self,
        field: &Terrain,
        tick: u64,
    ) -> Option<impl Fn(CellCoord) -> bool + use<>> {
        if !matches!(
            self.floor,
            Floor::Quarry | Floor::Rupture | Floor::Divide | Floor::Rescue
        ) || self.handoff.is_some()
        {
            return None;
        }
        let zero = field.local_to_cell(Vec2::ZERO)?;
        let low = CellCoord::new(
            zero.x + Floor::LEFT,
            zero.y + self.floor.bottom() - Floor::CHAMBER,
        );
        let top = zero.y + Floor::TOP;
        let profile = Profile::trace(field, low, (top - low.y) as usize);
        let mut owned = None;
        if self.breach.is_some() || self.origin(field).is_none() {
            if matches!(self.floor, Floor::Divide | Floor::Rescue) {
                self.breach.get_or_insert(tick);
                owned = self.divide(field, low, profile);
            }
            if owned.is_none() {
                if self.floor != Floor::Quarry {
                    self.handoff = Some(tick);
                }
                return None;
            }
        } else if !profile.braced() {
            if self.floor != Floor::Quarry {
                self.handoff = Some(tick);
            }
            return None;
        }
        Some(move |c: CellCoord| {
            (low.x..low.x + Floor::WIDTH as i32).contains(&c.x)
                && (low.y..top).contains(&c.y)
                && owned.as_ref().is_none_or(|set| set.contains(&(c.x, c.y)))
        })
    }
}

#[derive(Clone, Debug)]
struct Frame {
    profile: Profile,
    factor: Band,
    section: Beam,
    stiffness: [f64; 3],
}

impl Link {
    // Axial extension, transverse slip relative to the mean rotation,
    // and change in angle. A rigid rotation costs no strain energy.
    fn modes(self, h: f64) -> [[f64; 6]; 3] {
        let (x, y) = (f64::from(self.axis.x), f64::from(self.axis.y));
        [
            [-x, -y, 0., x, y, 0.],
            [y, -x, -h / 2., -y, x, -h / 2.],
            [0., 0., -1., 0., 0., 1.],
        ]
    }

    fn indices(self) -> [usize; 6] {
        let a = self.a * 3;
        let b = match self.b {
            End::Node(i) => 3 * i,
            End::Bank(_) => return [a, a + 1, a + 2, usize::MAX, usize::MAX, usize::MAX],
        };
        [a, a + 1, a + 2, b, b + 1, b + 2]
    }
}

impl Link {
    fn stiffness(section: Beam) -> [f64; 3] {
        let width = section.length;
        let l = f64::from(width);
        let e = f64::from(ROCK.stiffness);
        let ea = e * f64::from(section.area());
        let ei = e * f64::from(section.second_moment());
        // Shear-flexible beams. Trial Poisson ratio 1/4 and rectangular
        // shear factor 5/6. Each bank fixes the neighbouring cell centre.
        let ga = ea / (2. * 1.25) * (5. / 6.);
        [ea / l, 1. / (l * l * l / (12. * ei) + l / ga), ei / l]
    }
    fn assemble(self, factor: &mut Band, l: f64, stiffness: [f64; 3]) {
        let ids = self.indices();
        let n = if matches!(self.b, End::Bank(_)) { 3 } else { 6 };
        for (mode, k) in self.modes(l).into_iter().zip(stiffness) {
            for i in 0..n {
                if mode[i] == 0. {
                    continue;
                }
                for j in 0..n {
                    if mode[j] != 0. {
                        factor.add(ids[i], ids[j], mode[i] * mode[j] * k);
                    }
                }
            }
        }
    }
    fn deformation(self, l: f64, u: &[f64]) -> [f64; 3] {
        let dofs = self.indices().map(|i| u.get(i).copied().unwrap_or(0.));
        self.modes(l)
            .map(|mode| mode.into_iter().zip(dofs).map(|(x, d)| x * d).sum::<f64>())
    }
}
impl Frame {
    fn new(profile: Profile, width: f32) -> Option<Self> {
        let section = Beam::new(pulse::DEPTH, width, width);
        let stiffness = Link::stiffness(section);
        let mut factor = Band::new(profile.cells.len(), profile.links.iter().copied());
        for &link in &profile.links {
            link.assemble(&mut factor, f64::from(width), stiffness);
        }
        factor.factor(None).then_some(Self {
            profile,
            factor,
            section,
            stiffness,
        })
    }

    fn solve(&self, loads: &Loads, weight: &[Vec2]) -> (Vec<Vec2>, [Vec2; 3]) {
        let mut u = vec![0.; 3 * self.profile.cells.len()];
        for (v, force) in u.as_chunks_mut::<3>().0.iter_mut().zip(weight) {
            v[0] = f64::from(force.x);
            v[1] = f64::from(force.y);
        }
        for (&node, &force) in self.profile.roof.iter().zip(loads) {
            if let Some(i) = node {
                u[3 * i + 1] -= f64::from(force);
            }
        }
        self.factor.solve(&mut u);
        let mut banks = [Vec2::ZERO; 3];
        let mut stresses = Vec::with_capacity(self.profile.links.len());
        for &link in &self.profile.links {
            let forces = link.deformation(f64::from(self.section.length), &u);
            let [axial, shear, moment]: [f32; 3] =
                std::array::from_fn(|i| (forces[i] * self.stiffness[i]) as f32);
            if let End::Bank(k) = link.b {
                banks[k] += link.axis * axial + Vec2::new(-link.axis.y, link.axis.x) * shear;
            }
            // The shared face lies at midspan. The section sees axial
            // stress plus bending at the two extreme fibres.
            let normal = axial / self.section.area();
            let bend = moment.abs() / self.section.section_modulus();
            stresses.push(Vec2::new(normal + bend, normal - bend));
        }
        (stresses, banks)
    }
}
impl Masonry {
    pub(super) fn measure(
        &mut self,
        field: &Terrain,
        base: CellCoord,
        bed: MaterialId,
        loads: &Loads,
        now: &Loads,
    ) -> Option<(usize, Section)> {
        let origin = CellCoord::new(base.x, base.y - Floor::CHAMBER);
        let top = field.local_to_cell(Vec2::ZERO)?.y + Floor::TOP;
        let profile = Profile::trace(field, origin, (top - origin.y) as usize);
        if self.model.as_ref().is_none_or(|m| m.profile != profile) {
            self.model = Some(Arc::new(Frame::new(profile, field.cell_size())?));
        }
        let (idx, section, map) = self
            .model
            .as_ref()?
            .read(field, origin, bed, loads, now, &[])?;
        self.latest = Some(map);
        Some((idx, section))
    }
}

impl Frame {
    fn read(
        &self,
        field: &Terrain,
        origin: CellCoord,
        bed: MaterialId,
        loads: &Loads,
        now: &Loads,
        weight: &[Vec2],
    ) -> Option<(usize, Section, StressMap)> {
        let (faces, reactions) = self.solve(loads, weight);
        let (instant, _) = self.solve(now, weight);
        let mut cells = self
            .profile
            .cells
            .iter()
            .map(|&at| StoneStress {
                local: field.cell_center(at),
                stress: 0.,
                limit: 1.,
                axis: Vec2::ZERO,
            })
            .collect::<Vec<_>>();
        let mut peak = 0;
        let mut current = 0.;
        for ((link, face), live) in self.profile.links.iter().zip(faces).zip(instant) {
            let mut check = |i: usize| {
                let c = field.cell(self.profile.cells[i]).unwrap();
                // Distinct tensile and compressive endurance. The friable
                // bedding course is a weak inclusion in the same rock.
                let (pull, press) = if c.material == bed {
                    (0.035, 0.06)
                } else {
                    (0.2, 0.6)
                };
                let scale = ROCK.strength
                    * (0.5 + 0.5 * f32::from(c.durability) / f32::from(pulse::HARDNESS));
                let (stress, limit, raw) = if face.x / pull > -face.y / press {
                    (face.x, pull * scale, live.x)
                } else {
                    (face.y, press * scale, -live.y)
                };
                let ratio = stress.abs() / limit;
                if ratio > cells[i].stress.abs() / cells[i].limit {
                    cells[i].stress = stress;
                    cells[i].limit = limit;
                    cells[i].axis = link.axis;
                    if i == peak || ratio > cells[peak].stress.abs() / cells[peak].limit {
                        peak = i;
                        current = raw.max(0.);
                    }
                }
            };
            check(link.a);
            if let End::Node(b) = link.b {
                check(b);
            }
        }
        let at = self.profile.cells[peak];
        let column = (at.x - origin.x) as usize;
        let idx = column * self.profile.rows + (at.y - origin.y) as usize;
        let critical = cells[peak];
        let map = StressMap {
            reactions,
            cells,
            peak,
            panels: vec![],
        };
        Some((
            idx,
            Section {
                tick: 0,
                loads: *loads,
                reactions: [reactions[0].y, reactions[1].y],
                moments: [0.; Floor::WIDTH],
                column,
                local: critical.local,
                stress: critical.stress.abs(),
                instant: current,
                limit: critical.limit,
                remaining: field.cell(at)?.durability,
                damage: 0,
            },
            map,
        ))
    }
}

#[cfg(test)]
mod tests;
