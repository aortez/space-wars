//! Scan the initial field for bridges or watch later occupancy changes for
//! new ledges. Color changes, partial cuts and planet spin open no edges.
use super::*;
use engine_terrain::ChunkId;
use std::collections::BTreeSet;

const NEIGHBORS: [(i32, i32); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];

#[derive(Clone, Debug)]
pub(crate) struct Survey {
    shoulders: bool,
    revision: u64,
    solid: Vec<bool>,
    deferred: BTreeSet<(i32, i32)>,
}

impl Survey {
    pub(crate) fn new(field: &Terrain, shoulders: bool) -> Self {
        Self {
            shoulders,
            deferred: BTreeSet::new(),
            revision: field.revision(),
            solid: field
                .cells()
                .iter()
                .map(|c| c.material != MaterialId::VOID)
                .collect(),
        }
    }

    fn changes(&mut self, field: &Terrain) -> (Vec<CellCoord>, bool) {
        let mut added = false;
        let mut opened = Vec::new();
        for i in 0..field.chunk_count() {
            let id = ChunkId(i as u32);
            if field.chunk_revision(id).unwrap() <= self.revision {
                continue;
            }
            let b = field.chunk_bounds(id).unwrap();
            for y in b.min.y..=b.max.y {
                for x in b.min.x..=b.max.x {
                    let index = y as usize * field.width() as usize + x as usize;
                    let solid = field.cells()[index].material != MaterialId::VOID;
                    if self.solid[index] && !solid {
                        opened.push(CellCoord::new(x, y));
                    }
                    added |= !self.solid[index] && solid;
                    self.solid[index] = solid;
                }
            }
        }
        self.revision = field.revision();
        (opened, added)
    }
}

fn trace(field: &Terrain, c: CellCoord, bridge: bool) -> Option<Span> {
    let radial = field.cell_center(c);
    // Gravity chooses the inspection axis only. Actual gravitational
    // acceleration and failure are left to the solver, including off axis.
    let columns = if bridge {
        field.bridge_columns(c, -radial)?
    } else {
        field.overhang_columns(c, -radial)?
    };
    let up = if radial.x.abs() > radial.y.abs() {
        Vec2::new(radial.x.signum(), 0.)
    } else {
        Vec2::new(0., radial.y.signum())
    };
    let along = |c: CellCoord| if up.y == 0. { c.y } else { c.x };
    let d = (along(columns[1][0]) - along(columns[0][0])).signum();
    let step = if up.y == 0. {
        CellCoord::new(0, d)
    } else {
        CellCoord::new(d, 0)
    };
    Some(Span {
        columns,
        step,
        up,
        bridge,
    })
}

pub(super) fn discover(state: &mut SpacewarsState, tick: u64) {
    let t = &mut state.terrain;
    let Some(trial) = t.fracture.as_mut() else {
        return;
    };
    let Some(survey) = trial.survey.as_mut() else {
        return;
    };
    let field = &t.planets[&0].field;
    if survey.revision == field.revision() {
        return;
    }
    let shoulders = survey.shoulders;
    let (holes, added) = survey.changes(field);
    if holes.is_empty() {
        // A deposit can reconnect panels without opening a ledge.
        if added
            && let Some(f) = trial.flexure.as_mut()
            && f.breach.is_some()
        {
            let _ = f.braced_roof(field, tick);
        }
        return;
    }
    let braced = trial
        .flexure
        .as_mut()
        .and_then(|f| f.braced_roof(field, tick));
    let mut seeds = std::mem::take(&mut survey.deferred);
    let mut deferred = BTreeSet::new();
    for hole in holes {
        for (dx, dy) in NEIGHBORS {
            let c = CellCoord::new(hole.x + dx, hole.y + dy);
            if field
                .cell(c)
                .is_some_and(|c| c.material != MaterialId::VOID)
            {
                seeds.insert((c.y, c.x));
            }
        }
    }
    while let Some((y, x)) = seeds.pop_first() {
        // Re-read after every transfer. A second opening may identify
        // the very same shelf, or a separate shelf on the opposite wall.
        let field = &state.terrain.planets[&0].field;
        let seed = CellCoord::new(x, y);
        let span = if shoulders {
            shoulder::trace(field, seed)
        } else {
            trace(field, seed, false)
        };
        let Some(span) = span else {
            continue;
        };
        for c in span.columns.iter().flatten() {
            seeds.remove(&(c.y, c.x));
        }
        if let Some(owns) = &braced
            && span.columns.iter().flatten().copied().any(owns)
        {
            // Reinspect this tip even if the next hole is at the far
            // end of the span, e.g. a failing pier across the tunnel.
            deferred.insert((y, x));
            continue;
        }
        if span.install(state, tick) {
            let t = &mut state.terrain;
            let trial = t.fracture.as_mut().unwrap();
            // Do not interpret the partition itself as another excavation.
            trial.survey.as_mut().unwrap().changes(&t.planets[&0].field);
        }
    }
    if let Some(survey) = state
        .terrain
        .fracture
        .as_mut()
        .and_then(|f| f.survey.as_mut())
    {
        survey.deferred = deferred;
    }
}

/// Scan the initial field once, before vehicles settle. Each accepted roof
/// leaves the planet field immediately, so a second starting point cannot
/// admit it again. The excavation sites retain their one-sided survey.
pub(crate) fn bridges(state: &mut SpacewarsState) {
    let field = &state.terrain.planets[&0].field;
    let (w, h) = (field.width() as i32, field.height() as i32);
    for y in 0..h {
        for x in 0..w {
            let field = &state.terrain.planets[&0].field;
            let c = CellCoord::new(x, y);
            if field.cell(c).unwrap().material == MaterialId::VOID {
                continue;
            }
            if let Some(span) = trace(field, c, true) {
                span.install(state, 0);
            }
        }
    }
}
