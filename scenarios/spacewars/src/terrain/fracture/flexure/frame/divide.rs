//! After a breach, trace the surviving pieces by their actual load paths.
//! An abutment can hold a cantilever. A gap can never carry force.
use super::*;
use std::ops::Range;

#[derive(Clone, Debug)]
pub struct RoofPanel {
    /// Indices in the combined stress map for this reading.
    pub cells: Range<usize>,
    pub peak: usize,
    pub reactions: [Vec2; 3],
    /// Weight in the rotating frame and downward contact force, in kN.
    pub weight: Vec2,
    pub pressure: f32,
    pub remaining: u8,
    pub damage: u8,
}

#[derive(Clone, Debug)]
pub(super) struct Panel {
    model: Arc<Frame>,
    history: VecDeque<Loads>,
}

impl Profile {
    pub(super) fn sections(&self) -> Vec<Self> {
        // Only links between cells conduct a load across the excavation.
        // Two roots fixed to the same bank need not share a section.
        let mut neighbors = vec![vec![]; self.cells.len()];
        for link in &self.links {
            if let End::Node(b) = link.b {
                neighbors[link.a].push(b);
                neighbors[b].push(link.a);
            }
        }
        let mut seen = vec![false; self.cells.len()];
        let mut sections = vec![];
        for &root in self.roof.iter().flatten() {
            if seen[root] {
                continue;
            }
            let mut todo = vec![root];
            let mut nodes = vec![];
            while let Some(i) = todo.pop() {
                if !std::mem::replace(&mut seen[i], true) {
                    nodes.push(i);
                    todo.extend_from_slice(&neighbors[i]);
                }
            }
            // Keep column order so the same band width still suffices.
            nodes.sort_unstable();
            let mut local = vec![None; self.cells.len()];
            for (i, &node) in nodes.iter().enumerate() {
                local[node] = Some(i);
            }
            let links: Vec<_> = self
                .links
                .iter()
                .filter_map(|link| {
                    Some(Link {
                        a: local[link.a]?,
                        b: match link.b {
                            End::Node(b) => End::Node(local[b]?),
                            bank => bank,
                        },
                        axis: link.axis,
                    })
                })
                .collect();
            if links.iter().any(|link| matches!(link.b, End::Bank(_))) {
                sections.push(Self {
                    cells: nodes.into_iter().map(|i| self.cells[i]).collect(),
                    roof: self.roof.map(|node| node.and_then(|i| local[i])),
                    links,
                    rows: self.rows,
                });
            }
        }
        sections
    }
}

impl Masonry {
    pub(in super::super) fn reset_panels(&mut self) {
        for panel in &mut self.panels {
            panel.history.clear();
        }
    }
}

impl Flexure {
    pub fn panel_count(&self) -> usize {
        self.frame.as_ref().map_or(0, |m| m.panels.len())
    }

    pub(super) fn divide(
        &mut self,
        field: &Terrain,
        low: CellCoord,
        profile: Profile,
    ) -> Option<BTreeSet<(i32, i32)>> {
        let frame = self.frame.as_mut()?;
        let mut previous = std::mem::take(&mut frame.panels);
        let mut owned = BTreeSet::new();
        for shape in profile.sections() {
            let panel = if let Some(index) = previous.iter().position(|p| p.model.profile == shape)
            {
                previous.swap_remove(index)
            } else {
                // Only the reshaped panel must prove its load again. Damage
                // already committed to the field survives on both sides.
                for c in &shape.cells {
                    let idx = (c.x - low.x) as usize * shape.rows + (c.y - low.y) as usize;
                    self.wear[idx] = 0.;
                }
                let Some(model) = Frame::new(shape, field.cell_size()) else {
                    continue;
                };
                Panel {
                    model: Arc::new(model),
                    history: VecDeque::with_capacity(WINDOW),
                }
            };
            owned.extend(panel.model.profile.cells.iter().map(|c| (c.x, c.y)));
            frame.panels.push(panel);
        }
        (!owned.is_empty()).then_some(owned)
    }

    pub(in super::super) fn commit_panels(
        &mut self,
        state: &mut SpacewarsState,
        dust: &mut Dust,
        sample: Sample,
        tick: u64,
    ) {
        let field = &state.terrain.planets[&0].field;
        let zero = field.local_to_cell(Vec2::ZERO).unwrap();
        let low = CellCoord::new(
            zero.x + Floor::LEFT,
            zero.y + self.floor.bottom() - Floor::CHAMBER,
        );
        let planet = state.planets[0];
        let mut readings = vec![];
        for panel in &mut self.frame.as_mut().unwrap().panels {
            let model = &panel.model;
            let now = std::array::from_fn(|i| {
                if model.profile.roof[i].is_some() {
                    sample.loads[i]
                } else {
                    0.
                }
            });
            if panel.history.len() == WINDOW {
                panel.history.pop_front();
            }
            panel.history.push_back(now);
            if panel.history.len() < WINDOW {
                continue;
            }
            let loads = sustained(&panel.history);
            let forces = weight(field, &model.profile.cells, &planet);
            if let Some(reading) = model.read(field, low, self.bed, &loads, &now, &forces) {
                let total = forces.iter().copied().fold(Vec2::ZERO, |a, v| a + v);
                readings.push((reading, total));
            }
        }
        // Take all measurements before spending any wear. The panels have
        // disjoint cells and bank contacts, so each has its own critical face.
        let mut combined = StressMap {
            cells: vec![],
            reactions: [Vec2::ZERO; 3],
            peak: 0,
            panels: vec![],
        };
        let mut peak: Option<Section> = None;
        let mut loads = [0.; Floor::WIDTH];
        for ((idx, mut section, map), weight) in readings {
            section.tick = tick;
            self.score(
                state,
                dust,
                sample.dt,
                idx,
                &mut section,
                Some(map.cells[map.peak]),
            );
            let start = combined.cells.len();
            let at = start + map.peak;
            if peak.is_none_or(|s| section.stress / section.limit > s.stress / s.limit) {
                peak = Some(section);
                combined.peak = at;
            }
            for (a, b) in combined.reactions.iter_mut().zip(map.reactions) {
                *a += b;
            }
            for (a, b) in loads.iter_mut().zip(section.loads) {
                *a += b;
            }
            combined.cells.extend(map.cells);
            combined.panels.push(RoofPanel {
                cells: start..combined.cells.len(),
                peak: at,
                reactions: map.reactions,
                weight,
                pressure: section.loads.iter().sum(),
                remaining: section.remaining,
                damage: section.damage,
            });
        }
        self.latest = peak.map(|mut report| {
            report.loads = loads;
            report.reactions = [combined.reactions[0].y, combined.reactions[1].y];
            report
        });
        self.frame.as_mut().unwrap().latest = peak.map(|_| combined);
    }
}

// In planet axes the parent sphere pulls inward and spin relieves
// some of that pull. Omit solar tides across this nine metre chamber.
pub(super) fn weight(field: &Terrain, cells: &[CellCoord], planet: &PlanetState) -> Vec<Vec2> {
    let center = GravityParticipant::spherical_source(
        GravityId::new(1),
        Vec2::ZERO,
        planet.mass,
        planet.radius,
    );
    let config = GravityConfig {
        backend: GravityBackend::Exact,
        softening: GRAVITY_SOFTENING,
        interaction_scale: GRAVITY / siege::STEP.as_secs_f32(),
    };
    let mass = field.cell_size().powi(2);
    cells
        .iter()
        .map(|&c| {
            let p = field.cell_center(c);
            let g = engine_gravity::sample_acceleration(p, &[center], config);
            (g + p * planet.wrapper_omega.powi(2)) * mass
        })
        .collect()
}
