//! A plane frame cut from the actual underground cells. Each node has
//! two translations and one rotation. Only shared faces transfer force.
use super::*;
use std::sync::Arc;
mod band;
use band::Band;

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
}

#[derive(Clone, Debug, Default)]
pub(super) struct Masonry {
    model: Option<Arc<Frame>>,
    pub(super) latest: Option<StressMap>,
}

// Number cells by column. The top row receives the measured load.
#[derive(Clone, Debug, PartialEq)]
struct Profile {
    cells: Vec<CellCoord>,
    roof: [usize; Floor::WIDTH],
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
        reached[self.roof[0]] = true;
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

    fn trace(field: &Terrain, origin: CellCoord, rows: usize) -> Option<Self> {
        let rock = |x, y| {
            field
                .cell(CellCoord::new(x, y))
                .is_some_and(|c| c.material != MaterialId::VOID)
        };
        let w = Floor::WIDTH;
        let mut nodes = vec![None; w * rows];
        let mut cells = vec![];
        let mut roof = [0; Floor::WIDTH];
        for (i, top) in roof.iter_mut().enumerate() {
            let x = origin.x + i as i32;
            for j in 0..rows {
                let y = origin.y + j as i32;
                if rock(x, y) {
                    nodes[i * rows + j] = Some(cells.len());
                    cells.push(CellCoord::new(x, y));
                }
            }
            *top = nodes[(i + 1) * rows - 1]?;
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
        Some(Self {
            cells,
            roof,
            links,
            rows,
        })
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
        if !matches!(self.floor, Floor::Quarry | Floor::Rupture) || self.handoff.is_some() {
            return None;
        }
        let Some((low, top)) = self.braced_bounds(field) else {
            if self.floor == Floor::Rupture {
                self.handoff = Some(tick);
            }
            return None;
        };
        Some(move |c: CellCoord| {
            (low.x..low.x + Floor::WIDTH as i32).contains(&c.x) && (low.y..top).contains(&c.y)
        })
    }

    fn braced_bounds(&self, field: &Terrain) -> Option<(CellCoord, i32)> {
        let base = self.origin(field)?;
        let low = CellCoord::new(base.x, base.y - Floor::CHAMBER);
        let top = base.y + Floor::TOP - self.floor.bottom();
        let profile = Profile::trace(field, low, (top - low.y) as usize)?;
        profile.braced().then_some((low, top))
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

impl Frame {
    fn new(profile: Profile, width: f32) -> Option<Self> {
        let section = Beam::new(pulse::DEPTH, width, width);
        let l = f64::from(width);
        let e = f64::from(ROCK.stiffness);
        let ea = e * f64::from(section.area());
        let ei = e * f64::from(section.second_moment());
        // Shear-flexible beams. Trial Poisson ratio 1/4 and rectangular
        // shear factor 5/6. Each bank fixes the neighbouring cell centre.
        let ga = ea / (2. * 1.25) * (5. / 6.);
        let stiffness = [ea / l, 1. / (l * l * l / (12. * ei) + l / ga), ei / l];
        let mut factor = Band::new(3 * profile.cells.len(), 3 * (profile.rows + 1));
        for &link in &profile.links {
            let ids = link.indices();
            let n = if matches!(link.b, End::Bank(_)) { 3 } else { 6 };
            for (mode, k) in link.modes(l).into_iter().zip(stiffness) {
                for i in 0..n {
                    for j in 0..n {
                        factor.add(ids[i], ids[j], mode[i] * mode[j] * k);
                    }
                }
            }
        }
        factor.factor().then_some(Self {
            profile,
            factor,
            section,
            stiffness,
        })
    }

    fn solve(&self, loads: &Loads) -> (Vec<Vec2>, [Vec2; 3]) {
        let mut u = vec![0.; 3 * self.profile.cells.len()];
        for (&i, &force) in self.profile.roof.iter().zip(loads) {
            u[3 * i + 1] = -f64::from(force);
        }
        self.factor.solve(&mut u);
        let mut banks = [Vec2::ZERO; 3];
        let mut stresses = Vec::with_capacity(self.profile.links.len());
        for &link in &self.profile.links {
            let dofs = link.indices().map(|i| u.get(i).copied().unwrap_or(0.));
            let forces = link
                .modes(f64::from(self.section.length))
                .map(|mode| mode.into_iter().zip(dofs).map(|(x, d)| x * d).sum::<f64>());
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
        let profile = Profile::trace(field, origin, (top - origin.y) as usize)?;
        if self.model.as_ref().is_none_or(|m| m.profile != profile) {
            self.model = Some(Arc::new(Frame::new(profile, field.cell_size())?));
        }
        let m = self.model.as_ref()?;
        let (faces, reactions) = m.solve(loads);
        let (instant, _) = m.solve(now);
        let mut cells = m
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
        for ((link, face), live) in m.profile.links.iter().zip(faces).zip(instant) {
            let mut check = |i: usize| {
                let c = field.cell(m.profile.cells[i]).unwrap();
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
        let at = m.profile.cells[peak];
        let column = (at.x - origin.x) as usize;
        let idx = column * m.profile.rows + (at.y - origin.y) as usize;
        let critical = cells[peak];
        self.latest = Some(StressMap {
            reactions,
            cells,
            peak,
        });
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
        ))
    }
}

#[cfg(test)]
mod tests;
