//! A gravity-loaded outcrop, without preselected beam sections.
//! Only a fully disconnected cluster becomes a rigid body.
use super::*;
pub(crate) mod shatter;

#[derive(Clone, Copy, Debug, Default)]
pub struct Face {
    pub at: Vec2,
    pub normal: Vec2,
    pub energy: f32,
    pub price: f32,
}

impl Face {
    pub fn ratio(self) -> f32 {
        if self.price > 0. {
            self.energy / self.price
        } else {
            0.
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Crack {
    pub tick: u64,
    pub face: Face,
}

#[derive(Clone, Copy, Debug)]
pub struct Fall {
    pub tick: u64,
    pub tonnes: f32,
    pub pieces: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    /// Most stressed face before this solve's possible break.
    pub peak: Face,
    pub stressed: Vec<Face>,
    pub faces: usize,
    pub cracks: Vec<Crack>,
    pub falls: Vec<Fall>,
    pub refused: usize,
}

// Lower or left cell, and whether its neighbour is above.
type Edge = (i32, i32, bool);
#[derive(Clone, Debug, Default)]
pub(crate) struct Fault {
    revision: Option<u64>,
    support: Option<Arc<Support>>,
    open: BTreeSet<Edge>,
    pub report: Report,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Member {
    link: Link,
    edge: Edge,
    stiffness: [f64; 3],
    price: f32,
}

// Share the last successful factor across snapshots. Gravity and the
// stress on each face are evaluated again, even if every row matches.
#[derive(Clone, Debug)]
struct Support {
    width: f32,
    cells: Vec<CellCoord>,
    links: Vec<Member>,
    factor: sparse::SparseFactor,
}

impl Support {
    #[cfg(test)]
    fn unchanged(&self, links: &[Member], cells: usize) -> usize {
        // Mesh::trace visits links in order of their lower numbered end.
        // A changed link affects both diagonals, so stop before the first
        // endpoint in either list. This also covers insertions and removals.
        let first = self
            .links
            .iter()
            .zip(links)
            .take_while(|(a, b)| a == b)
            .count();
        let changed = |edges: &[Member], count| edges.get(first).map_or(count, |e| e.link.a);
        changed(&self.links, self.cells.len()).min(changed(links, cells))
    }

    /// Collect removed or weakened links between `self` and `next` when the
    /// cell set is identical. Returns `None` if any link was added, strengthened
    /// or more than four links changed.
    fn removed_links(&self, next: &[Member]) -> Option<Vec<(Link, [f64; 3])>> {
        let mut removed = Vec::new();
        let mut i = 0;
        let mut j = 0;
        while i < self.links.len() || j < next.len() {
            match (self.links.get(i), next.get(j)) {
                (Some(a), Some(b)) if a.edge == b.edge && a.link == b.link => {
                    if a.stiffness != b.stiffness {
                        let dk = [
                            a.stiffness[0] - b.stiffness[0],
                            a.stiffness[1] - b.stiffness[1],
                            a.stiffness[2] - b.stiffness[2],
                        ];
                        if dk.iter().any(|&v| v < 0.0) {
                            return None;
                        }
                        removed.push((a.link, dk));
                    }
                    i += 1;
                    j += 1;
                }
                (Some(a), Some(b)) if (a.link.a, a.edge) < (b.link.a, b.edge) => {
                    removed.push((a.link, a.stiffness));
                    i += 1;
                }
                (Some(a), None) => {
                    removed.push((a.link, a.stiffness));
                    i += 1;
                }
                _ => return None,
            }
            if removed.len() > 4 {
                return None;
            }
        }
        Some(removed)
    }
}

struct Mesh {
    cells: Vec<CellCoord>,
    links: Vec<(Link, Edge)>,
}

impl Mesh {
    fn trace(field: &Terrain, base: i32, open: &BTreeSet<Edge>) -> Self {
        let mut cells = Vec::new();
        for x in 0..field.width() as i32 {
            for y in base + 1..field.height() as i32 {
                let c = CellCoord::new(x, y);
                if solid(field, c) {
                    cells.push(c);
                }
            }
        }
        // Cells are ordered by (x, y). An upper neighbour can only be
        // the next cell. The search for right neighbours never backs up.
        let mut right = 0;
        let mut links = Vec::with_capacity(cells.len() * 2);
        for (a, &CellCoord { x, y }) in cells.iter().enumerate() {
            while right < cells.len() && (cells[right].x, cells[right].y) < (x + 1, y) {
                right += 1;
            }
            for (dx, dy) in [(0, -1), (1, 0), (0, 1)] {
                let edge = (x, y + dy.min(0), dy != 0);
                if open.contains(&edge) {
                    continue;
                }
                let b = if y + dy == base && solid(field, CellCoord::new(x, base)) {
                    End::Bank(0)
                } else {
                    let b = if dx == 1 { right } else { a + 1 };
                    if dy < 0 || cells.get(b) != Some(&CellCoord::new(x + dx, y + dy)) {
                        continue;
                    }
                    End::Node(b)
                };
                links.push((
                    Link {
                        a,
                        b,
                        axis: Vec2::new(dx as f32, dy as f32),
                    },
                    edge,
                ));
            }
        }
        Self { cells, links }
    }

    fn loose(&self, skip: Option<Edge>) -> Vec<Vec<CellCoord>> {
        let bank = self.cells.len();
        let mut graph = vec![Vec::new(); bank + 1];
        for &(link, key) in &self.links {
            if Some(key) == skip {
                continue;
            }
            let b = match link.b {
                End::Node(b) => b,
                End::Bank(_) => bank,
            };
            graph[link.a].push(b);
            graph[b].push(link.a);
        }
        let mut seen = vec![false; bank + 1];
        let mut groups = Vec::new();
        for i in std::iter::once(bank).chain(0..bank) {
            if seen[i] {
                continue;
            }
            let mut todo = vec![i];
            seen[i] = true;
            let mut group = Vec::new();
            while let Some(k) = todo.pop() {
                if i != bank {
                    group.push(self.cells[k]);
                }
                for &j in &graph[k] {
                    if !seen[j] {
                        seen[j] = true;
                        todo.push(j);
                    }
                }
            }
            if i != bank {
                groups.push(group);
            }
        }
        groups
    }

    fn peak(
        &self,
        field: &Terrain,
        planet: &PlanetState,
        stress: &mut Vec<Face>,
        support: &mut Option<Arc<Support>>,
    ) -> Option<(Edge, Face)> {
        let w = field.cell_size();
        let beam = Beam::new(pulse::DEPTH, w, w);
        let stiffness = Link::stiffness(beam);
        #[cfg(feature = "ccd-diagnostics")]
        let trace_assemble = crate::step_diagnostics::Scope::new("hill.assemble");
        let links = self
            .links
            .iter()
            .map(|&(l, edge)| {
                let (ks, price) = properties(field, edge, beam, stiffness);
                Member {
                    link: l,
                    edge,
                    stiffness: ks,
                    price,
                }
            })
            .collect::<Vec<_>>();
        let woodbury = support
            .as_ref()
            .filter(|s| s.width == w && s.cells == self.cells)
            .and_then(|s| s.removed_links(&links).map(|removed| (s, removed)));
        if let Some((prev, removed)) = woodbury {
            #[cfg(feature = "ccd-diagnostics")]
            drop(trace_assemble);
            #[cfg(feature = "ccd-diagnostics")]
            let trace_solve = crate::step_diagnostics::Scope::new("hill.solve");
            let mut u = divide::weight(field, &self.cells, planet)
                .into_iter()
                .flat_map(|g| [f64::from(g.x), f64::from(g.y), 0.])
                .collect::<Vec<_>>();
            let ok = prev.factor.solve_woodbury(&removed, f64::from(w), &mut u);
            #[cfg(feature = "ccd-diagnostics")]
            drop(trace_solve);
            if ok {
                return Self::score_peak(field, &self.cells, &links, w, &u, stress);
            }
        } else {
            #[cfg(feature = "ccd-diagnostics")]
            drop(trace_assemble);
        }

        #[cfg(feature = "ccd-diagnostics")]
        let trace_assemble2 = crate::step_diagnostics::Scope::new("hill.assemble");
        let reuse_vals = support
            .take()
            .and_then(|prev| Arc::try_unwrap(prev).ok())
            .map(|prev| prev.factor.into_vals());
        let raw_links: Vec<_> = links.iter().map(|m| m.link).collect();
        let mut k = sparse::SparseFactor::new_with_buf(&self.cells, &raw_links, reuse_vals);
        for m in &links {
            k.add_link(m.link, f64::from(w), m.stiffness);
        }
        #[cfg(feature = "ccd-diagnostics")]
        drop(trace_assemble2);
        #[cfg(feature = "ccd-diagnostics")]
        let trace_factor = crate::step_diagnostics::Scope::new("hill.factor");
        if !k.factor() {
            return None;
        }
        #[cfg(feature = "ccd-diagnostics")]
        drop(trace_factor);
        #[cfg(feature = "ccd-diagnostics")]
        let trace_solve = crate::step_diagnostics::Scope::new("hill.solve");
        let mut u = divide::weight(field, &self.cells, planet)
            .into_iter()
            .flat_map(|g| [f64::from(g.x), f64::from(g.y), 0.])
            .collect::<Vec<_>>();
        k.solve(&mut u);
        #[cfg(feature = "ccd-diagnostics")]
        drop(trace_solve);
        let next = support.insert(Arc::new(Support {
            width: w,
            cells: self.cells.clone(),
            links,
            factor: k,
        }));
        Self::score_peak(field, &self.cells, &next.links, w, &u, stress)
    }

    fn score_peak(
        field: &Terrain,
        cells: &[CellCoord],
        links: &[Member],
        w: f32,
        u: &[f64],
        stress: &mut Vec<Face>,
    ) -> Option<(Edge, Face)> {
        links
            .iter()
            .map(|m| {
                let l = m.link;
                let mut d = l.deformation(f64::from(w), u);
                // Compression closes the face. Only opening, shear and bending pay for a crack.
                d[0] = d[0].max(0.);
                let energy = d
                    .into_iter()
                    .zip(m.stiffness)
                    .map(|(x, k)| 0.5 * x * x * k)
                    .sum::<f64>() as f32;
                let at = field.cell_center(cells[l.a]) + l.axis * (0.5 * w);
                (
                    m.edge,
                    Face {
                        at,
                        normal: l.axis,
                        energy,
                        price: m.price,
                    },
                )
            })
            .inspect(|(_, face)| {
                if face.ratio() >= 0.01 {
                    stress.push(*face);
                }
            })
            .max_by(|a, b| a.1.ratio().total_cmp(&b.1.ratio()))
    }
}
// Both the supported hill and the moving rock use the weaker neighbour.
fn properties(field: &Terrain, edge: Edge, beam: Beam, stiffness: [f64; 3]) -> ([f64; 3], f32) {
    let (a, b) = ends(edge);
    let hp = field
        .cell(a)
        .unwrap()
        .durability
        .min(field.cell(b).unwrap().durability);
    let remaining = f64::from(hp) / f64::from(pulse::HARDNESS);
    let price = ROCK.toughness * beam.area() * beam.length * remaining as f32;
    (stiffness.map(|v| v * remaining), price)
}

fn solid(f: &Terrain, at: CellCoord) -> bool {
    f.cell(at).is_some_and(|c| c.material != MaterialId::VOID)
}
fn ends((x, y, up): Edge) -> (CellCoord, CellCoord) {
    (
        CellCoord::new(x, y),
        CellCoord::new(x + i32::from(!up), y + i32::from(up)),
    )
}

impl Fault {
    fn solve(&mut self, state: &mut SpacewarsState, tick: u64) {
        let ground = &state.terrain.planets[&0];
        let f = &ground.field;
        if self.revision == Some(f.revision()) {
            return;
        }
        #[cfg(feature = "ccd-diagnostics")]
        let _trace_support = crate::step_diagnostics::Scope::new("hill.support");
        self.revision = Some(f.revision());
        self.open.retain(|&edge| {
            let (a, b) = ends(edge);
            solid(f, a) && solid(f, b)
        });
        let base = f
            .local_to_cell(Vec2::new(0., siege::ROAD - 0.25))
            .unwrap()
            .y;
        #[cfg(feature = "ccd-diagnostics")]
        let trace_mesh = crate::step_diagnostics::Scope::new("hill.trace");
        let mesh = Mesh::trace(f, base, &self.open);
        self.report.faces = mesh.links.len();
        self.report.peak = Face::default();
        self.report.stressed.clear();
        let mut groups = mesh.loose(None);
        #[cfg(feature = "ccd-diagnostics")]
        drop(trace_mesh);
        let mut broken = None;
        if groups.is_empty() {
            if mesh.cells.is_empty() {
                self.support = None;
                return;
            }
            let Some((edge, face)) = mesh.peak(
                f,
                &state.planets[0],
                &mut self.report.stressed,
                &mut self.support,
            ) else {
                self.report.refused += 1;
                return;
            };
            self.report.peak = face;
            self.report
                .stressed
                .sort_by(|a, b| b.ratio().total_cmp(&a.ratio()));
            self.report.stressed.truncate(32);
            if face.energy < face.price {
                return;
            }
            groups = mesh.loose(Some(edge));
            broken = Some(edge);
        }
        if !groups.is_empty() {
            #[cfg(feature = "ccd-diagnostics")]
            let trace_partition = crate::step_diagnostics::Scope::new("hill.partition");
            let Ok(plan) = PreparedRelease::partition(f, groups.iter().cloned()) else {
                self.report.refused += 1;
                return;
            };
            #[cfg(feature = "ccd-diagnostics")]
            drop(trace_partition);
            let id = ground.assembly.body().entity;
            let first = state.terrain.next_fragment;
            let Some((pieces, tonnes)) = commit_release(state, id, plan, 0) else {
                self.report.refused += 1;
                return;
            };
            if let Some(blocks) = state
                .terrain
                .fracture
                .as_mut()
                .and_then(|t| t.landings.as_mut())
                .and_then(|l| l.shatter.as_mut())
            {
                for (i, group) in groups.iter().enumerate() {
                    let id = physics::primary_body(PhysicsId::new(first + i as u64));
                    blocks.inherit(id, group, &self.open);
                }
            }
            self.support = None;
            self.report.falls.push(Fall {
                tick,
                pieces,
                tonnes,
            });
        }
        if let Some(edge) = broken {
            self.open.insert(edge);
            self.report.cracks.push(Crack {
                tick,
                face: self.report.peak,
            });
        }
        self.revision = None;
    }
}

pub(crate) fn advance(state: &mut SpacewarsState, tick: u64) {
    if let Some(mut rock) = state.terrain.fracture.as_mut().and_then(|t| t.fault.take()) {
        rock.solve(state, tick);
        state.terrain.fracture.as_mut().unwrap().fault = Some(rock);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::siege::Escape;

    #[test]
    fn excavation_and_successive_cracks_match_fresh_solves() {
        let run = Escape::Park;
        let mut game = run.start(7);
        for _ in 1..65 {
            run.step(&mut game);
        }
        let fault = |s: &mut siege::Siege| {
            s.world
                .terrain
                .fracture
                .as_mut()
                .unwrap()
                .fault
                .as_mut()
                .unwrap()
                .support
                .take()
        };
        for tick in 65..=67 {
            let mut cold = game.clone();
            let old = fault(&mut cold).unwrap();
            run.step(&mut cold);
            run.step(&mut game);
            let expected = cold.fault().unwrap();
            let actual = game.fault().unwrap();
            assert_eq!(actual.cracks.len(), (tick - 64) as usize);
            assert_eq!(actual.stressed.len(), expected.stressed.len());
            for (a, b) in actual.stressed.iter().zip(&expected.stressed) {
                assert_eq!((a.at, a.normal, a.price), (b.at, b.normal, b.price));
                assert_eq!(a.energy.to_bits(), b.energy.to_bits());
            }
            let fresh = fault(&mut cold);
            if tick < 67 {
                let next = fresh.unwrap();
                let rows = old.unchanged(&next.links, next.cells.len());
                assert!(rows > 0 && rows < next.cells.len());
            } else {
                assert_eq!(actual.falls[0].tick, tick);
                assert!(fresh.is_none() && fault(&mut game).is_none());
            }
        }
    }
}
