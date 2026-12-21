//! Follow fill through successive changes of state. Sampling the source
//! before release distinguishes a hit on the bank from one on the floor.
use super::*;

#[derive(Clone, Debug, Default)]
pub struct Excavated {
    pub tick: u64,
    /// Centres on the planet immediately before ejection, one per source cell.
    pub coarse: Vec<Vec2>,
    pub fine: Vec<Vec2>,
    /// Other fill carried off in pieces of solid terrain.
    pub detached: usize,
}

impl Excavated {
    pub fn cells(&self) -> usize {
        self.coarse.len() + self.fine.len() + self.detached
    }

    pub(in crate::terrain::fracture) fn sample(
        source: PhysicsId,
        field: &Terrain,
        result: &pulse::Response,
    ) -> Option<Self> {
        if source != physics::planet_entity(0) {
            return None;
        }
        let mut fill = Self::default();
        for kick in &result.kicks {
            if field.cell(kick.cell).is_some_and(|c| c.material == FILL) {
                let sites = if kick.fine {
                    &mut fill.fine
                } else {
                    &mut fill.coarse
                };
                sites.push(field.cell_center(kick.cell));
            }
        }
        Some(fill)
    }

    // Only after a successful commit can we count newly detached bodies.
    pub(in crate::terrain::fracture) fn finish(
        mut self,
        state: &SpacewarsState,
        first_piece: u64,
    ) -> Option<Box<Self>> {
        self.detached = state
            .terrain
            .fragments
            .range(first_piece..)
            .map(|(_, f)| solid_fill(f))
            .sum();
        if self.cells() == 0 {
            return None;
        }
        self.tick = (state.tick + 1).saturating_sub(siege::WARMUP);
        Some(Box::new(self))
    }
}

fn solid_fill(f: &TerrainFragment) -> usize {
    f.terrain
        .cells()
        .iter()
        .filter(|c| c.material == FILL)
        .count()
}

/// Same body's centre of mass and orientation relative to the planet.
#[derive(Clone, Copy, Debug)]
pub struct Summit {
    pub id: u64,
    pub at: Vec2,
    pub angle: f32,
    pub tonnes: f32,
}

impl Flow {
    pub fn initial_packets(&self) -> usize {
        self.initial() * PER_CELL
    }

    pub fn accounted_packets(&self) -> usize {
        (self.loose.len() + self.packed.len() + self.on_rocks) * PER_CELL + self.fines.len()
    }

    pub(super) fn survey(&mut self, state: &SpacewarsState, tick: u64) {
        let p = &state.planets[0];
        let local = |v: Vec2| GrainRotation::Wide.rotate(v - p.position, -p.wrapper_angle);
        let world = &state.physics.world;
        let trial = state.terrain.fracture.as_ref().unwrap();
        self.fines.clear();
        for packet in &trial.dust.packets {
            if packet.grain.cell().material == FILL {
                self.fines
                    .push(local(world.motion(packet.grain.body()).unwrap().position));
            }
        }
        self.on_rocks = 0;
        self.summit = None;
        for (&id, f) in &state.terrain.fragments {
            self.on_rocks += solid_fill(f);
            let body = f.assembly.body();
            let tonnes = world.body_mass(body).unwrap();
            // Ignore the tiny chips that can precede the main release.
            if self.summit_id.is_none() && tonnes > 12. {
                self.summit_id = Some(id);
            }
            if self.summit_id == Some(id) {
                self.summit = Some(Summit {
                    id,
                    at: local(world.center_of_mass(body).unwrap()),
                    angle: world.motion(body).unwrap().angle - p.wrapper_angle,
                    tonnes,
                });
            }
        }

        // Track occupied sites, not particle identities. Repacking can
        // fill the same hole with different grains.
        let cut = trial.last.excavated.as_deref().filter(|c| c.tick == tick);
        let changed = self.revision != Some(state.terrain.planets[&0].field.revision());
        let before =
            (changed && cut.is_none() && self.last_cut.is_some()).then(|| self.packed.clone());
        self.locate(state);
        if let Some(c) = cut {
            self.reopened = c
                .coarse
                .iter()
                .chain(&c.fine)
                .filter(|at| self.reformed.contains(at))
                .count();
            self.last_cut = Some(tick);
            self.reformed.clear();
        } else if let Some(old) = before {
            self.reformed.retain(|at| self.packed.contains(at));
            self.reformed
                .extend(self.packed.iter().filter(|at| !old.contains(at)).copied());
        }
    }
}
