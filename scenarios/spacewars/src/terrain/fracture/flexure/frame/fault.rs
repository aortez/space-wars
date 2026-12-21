//! A gravity-loaded outcrop, without preselected beam sections.
//! Only a fully disconnected cluster becomes a rigid body.
use super::*;
pub(crate) mod shatter;
use std::collections::BTreeMap;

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
    open: BTreeSet<Edge>,
    pub report: Report,
}

struct Mesh {
    cells: Vec<CellCoord>,
    links: Vec<(Link, Edge)>,
    stride: usize,
}

impl Mesh {
    fn trace(field: &Terrain, base: i32, open: &BTreeSet<Edge>) -> Self {
        let mut cells = Vec::new();
        let mut indices = BTreeMap::new();
        for x in 0..field.width() as i32 {
            for y in base + 1..field.height() as i32 {
                let c = CellCoord::new(x, y);
                if solid(field, c) {
                    indices.insert((x, y), cells.len());
                    cells.push(c);
                }
            }
        }
        let mut links = Vec::new();
        let mut stride = 3;
        for (a, &CellCoord { x, y }) in cells.iter().enumerate() {
            for (dx, dy) in [(0, -1), (1, 0), (0, 1)] {
                let edge = (x, y + dy.min(0), dy != 0);
                if open.contains(&edge) {
                    continue;
                }
                let b = if y + dy == base && solid(field, CellCoord::new(x, base)) {
                    End::Bank(0)
                } else if dy >= 0
                    && let Some(&b) = indices.get(&(x + dx, y + dy))
                {
                    stride = stride.max(3 * (b - a + 1));
                    End::Node(b)
                } else {
                    continue;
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
        Self {
            cells,
            links,
            stride,
        }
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
    ) -> Option<(Edge, Face)> {
        let w = field.cell_size();
        let beam = Beam::new(pulse::DEPTH, w, w);
        let stiffness = Link::stiffness(beam);
        let mut k = Band::new(self.cells.len() * 3, self.stride);
        let links = self
            .links
            .iter()
            .map(|&(l, edge)| {
                let (ks, price) = properties(field, edge, beam, stiffness);
                l.assemble(&mut k, f64::from(w), ks);
                (l, edge, ks, price)
            })
            .collect::<Vec<_>>();
        if !k.factor() {
            return None;
        }
        let mut u = divide::weight(field, &self.cells, planet)
            .into_iter()
            .flat_map(|g| [f64::from(g.x), f64::from(g.y), 0.])
            .collect::<Vec<_>>();
        k.solve(&mut u);
        links
            .into_iter()
            .map(|(l, key, ks, price)| {
                let mut d = l.deformation(f64::from(w), &u);
                // Compression closes the face. Only opening, shear and bending pay for a crack.
                d[0] = d[0].max(0.);
                let energy = d
                    .into_iter()
                    .zip(ks)
                    .map(|(x, k)| 0.5 * x * x * k)
                    .sum::<f64>() as f32;
                let at = field.cell_center(self.cells[l.a]) + l.axis * (0.5 * w);
                (
                    key,
                    Face {
                        at,
                        normal: l.axis,
                        energy,
                        price,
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
        self.revision = Some(f.revision());
        self.open.retain(|&edge| {
            let (a, b) = ends(edge);
            solid(f, a) && solid(f, b)
        });
        let base = f
            .local_to_cell(Vec2::new(0., siege::ROAD - 0.25))
            .unwrap()
            .y;
        let mesh = Mesh::trace(f, base, &self.open);
        self.report.faces = mesh.links.len();
        self.report.peak = Face::default();
        self.report.stressed.clear();
        let mut groups = mesh.loose(None);
        let mut broken = None;
        if groups.is_empty() {
            if mesh.cells.is_empty() {
                return;
            }
            let Some((edge, face)) = mesh.peak(f, &state.planets[0], &mut self.report.stressed)
            else {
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
            let Ok(plan) = PreparedRelease::partition(f, groups.iter().cloned()) else {
                self.report.refused += 1;
                return;
            };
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
