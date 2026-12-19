//! Local failure of a saturated bed. Forces come from the actual solver
//! contacts. The shell and water paths retain their existing material pools.
use super::*;
use crate::material::Ground;
use engine_rapier::terrain::GrainSeed;
use engine_water::Pool;

mod slides;

type WheelIds = [([BodyId; 3], [ColliderId; 2]); 2];

// kJ per intact, fully soaked cell. Neglect the small speeds left by
// constraint stabilization. The normal impulse sets a shear budget.
const CUT_WORK: f32 = 18.;
const SLIP_FLOOR: f32 = 0.12;
const TRACTION: f32 = 0.38;

/// Cumulative release counts since reset. Open cells are current. The
/// compression total counts lost pore space, including repeat loading.
#[derive(Default, Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SoilReport {
    pub ruts: bool,
    pub slides: bool,
    pub dug: [u64; 2],
    pub open: usize,
    pub compressed_m3: f64,
    pub slips: u64,
    pub shed: u64,
    pub detached: u64,
}

#[derive(Clone, Default, Serialize)]
struct Column {
    soaked: f32,
    faces: [slides::Face; 2],
    work: f32,
}

#[derive(Clone, Serialize)]
pub(super) struct Soil {
    report: SoilReport,
    columns: Vec<Column>,
    cuts: Vec<CellCoord>,
}

impl Duel {
    fn soil(&self) -> Option<&Soil> {
        self.response.as_ref()?.flood.as_ref()?.soil.as_ref()
    }
    pub fn soil_report(&self) -> Option<SoilReport> {
        Some(self.soil()?.report)
    }
    /// Original centres of wheel cuts that have not yet filled in.
    pub fn wheel_cuts(&self) -> impl Iterator<Item = Vec2> + '_ {
        self.soil().into_iter().flat_map(|soil| {
            soil.cuts
                .iter()
                .map(|&p| self.terrain[0].terrain.cell_center(p))
        })
    }
}

#[derive(Clone, Copy)]
struct Cut {
    cell: CellCoord,
    seat: usize,
    work: f32,
    direction: f32,
}

impl Soil {
    pub(super) fn new(ruts: bool, slides: bool) -> Self {
        Self {
            report: SoilReport {
                ruts,
                slides,
                ..Default::default()
            },
            columns: vec![Column::default(); FIELD_WIDTH as usize],
            cuts: Vec::new(),
        }
    }
    pub(super) fn refresh(&mut self, before: &[f64], after: &[f64], field: &Terrain) {
        for (i, c) in self.columns.iter_mut().enumerate() {
            if before[i] != after[i] {
                *c = Column::default();
            } else {
                // A changed valley floor exposes a new foot on the adjacent
                // face. Its failure history belongs to the old contact.
                for (side, low) in [i.checked_sub(1), i.checked_add(1)].into_iter().enumerate() {
                    if let Some(j) = low
                        && j < after.len()
                        && before[j] != after[j]
                    {
                        c.faces[side] = slides::Face::default();
                    }
                }
            }
        }
        self.cuts.retain(|&at| {
            field
                .cell(at)
                .is_some_and(|c| c.material == MaterialId::VOID)
        });
        self.report.open = self.cuts.len();
    }

    pub(super) fn step(
        &mut self,
        physics: &mut PhysicsWorld,
        ground: &mut Ground<'_>,
        dust: &mut dust::Dust,
        silt: &mut Sediment,
        pool: &Pool,
        wheels: Option<WheelIds>,
    ) -> bool {
        if self.report.ruts {
            for (c, w) in self.columns.iter_mut().zip(pool.columns()) {
                let wet = (w.volume / (WIDTH * WIDTH)).min(1.) as f32;
                let tau = if wet > c.soaked { 1.25 } else { 4. };
                c.soaked += (wet - c.soaked) * (DT / tau);
            }
            if let Some(wheels) = wheels
                && let Some(cut) = self.tread(physics, &ground.terrain[0], silt, pool, wheels)
                && self.excavate(physics, ground, dust, cut)
            {
                return true;
            }
        }
        self.report.slides && self.slump(physics, ground, dust, pool)
    }

    fn tread(
        &mut self,
        physics: &PhysicsWorld,
        base: &TerrainFragment,
        silt: &mut Sediment,
        pool: &Pool,
        wheels: WheelIds,
    ) -> Option<Cut> {
        let mut best: Option<Cut> = None;
        for e in physics.contact_events() {
            let (other, sign, hit) = if e.collider_a.entity == base.id {
                (e.collider_b, 1., e.local_contact_a)
            } else if e.collider_b.entity == base.id {
                (e.collider_a, -1., e.local_contact_b)
            } else {
                continue;
            };
            let Some(hit) = hit else { continue };
            let normal = e.normal * sign;
            let load = e.impulse.dot(e.normal);
            if normal.y < 0.45 || load <= 0. {
                continue;
            }
            let Some((seat, wheel)) =
                wheels
                    .iter()
                    .enumerate()
                    .find_map(|(seat, (bodies, colliders))| {
                        colliders
                            .iter()
                            .position(|&c| c == other)
                            .map(|i| (seat, bodies[i + 1]))
                    })
            else {
                continue;
            };
            let Some(at) = base
                .geometry
                .contact_cell(&base.terrain, hit.position, hit.normal)
            else {
                continue;
            };
            let i = at.x as usize;
            let c = &mut self.columns[i];
            let top = base.terrain.cell_center(at).y + CELL_SIZE * 0.5;
            if at.y == 0 || f64::from(top) != pool.spec().bed[i] || c.soaked < 0.35 {
                continue;
            }
            self.report.compressed_m3 += silt.compact(i, f64::from(load * c.soaked));
            // Relative patch velocity already includes rim rotation. Pure
            // rolling cancels translation exactly on a stationary floor.
            let Some(point) = e.point else { continue };
            let tangent = Vec2::new(normal.y, -normal.x);
            let slip = physics
                .velocity_at_point(wheel, point)
                .unwrap()
                .dot(tangent);
            if slip.abs() <= SLIP_FLOOR {
                continue;
            }
            let cell = base.terrain.cell(at).unwrap();
            let threshold = CUT_WORK * (cell.durability as f32 / HARDNESS as f32).max(0.25);
            c.work = (c.work + TRACTION * load * (slip.abs() - SLIP_FLOOR) * c.soaked)
                .min(threshold * 2.);
            if c.work >= threshold && best.is_none_or(|b| c.work > b.work) {
                best = Some(Cut {
                    cell: at,
                    seat,
                    work: c.work,
                    direction: slip.signum(),
                });
            }
        }
        best
    }

    fn excavate(
        &mut self,
        physics: &mut PhysicsWorld,
        ground: &mut Ground<'_>,
        dust: &mut dust::Dust,
        cut: Cut,
    ) -> bool {
        if dust.room().unwrap_or_default() == 0 {
            return false;
        }
        let source = &ground.terrain[0];
        let body = source.assembly.body();
        let pose = physics.motion(body).unwrap();
        let center = physics.center_of_mass(body).unwrap();
        let seed = GrainSeed {
            cell: source.terrain.cell(cut.cell).unwrap(),
            cell_size: CELL_SIZE,
            parent_offset: source.terrain.cell_center(cut.cell),
        };
        if !take_cell(physics, ground, dust, cut.cell, dust::PER_CELL) {
            return false;
        }
        // Put at most a quarter of the shear budget into ejecta. The same
        // sixteen physical grains used by shells start inside the cut.
        let speed = (0.5 * cut.work / (CELL_SIZE * CELL_SIZE)).sqrt().min(8.);
        let velocity = Vec2::new(cut.direction * 0.6, 0.8) * speed;
        dust.scatter(physics, ground.next_id, pose, center, seed, velocity);
        self.cuts.push(cut.cell);
        self.report.open = self.cuts.len();
        self.report.dug[cut.seat] += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_exhausted_id_range_does_not_leave_an_empty_rut() {
        let mut s = ScorchedState::terrain_trial(Landscape::Dam, 7);
        s.command(Command::Ruts);
        let (mut ground, Some(trial)) = s.duel.materials() else {
            unreachable!()
        };
        assert!(trial.dust.room().unwrap() > 0);
        ground.ids_end = *ground.next_id;
        let cell = CellCoord::new(FIELD_WIDTH as i32 / 2, FIELD_HEIGHT as i32 / 2 + floor(0));
        let hash = ground.terrain[0].hash;
        let mut soil = Soil::new(true, false);
        let cut = Cut {
            cell,
            seat: 0,
            work: CUT_WORK,
            direction: 1.,
        };
        assert!(!soil.excavate(&mut s.physics, &mut ground, &mut trial.dust, cut));
        assert_eq!(ground.terrain[0].hash, hash);
        assert_eq!(soil.report.dug, [0; 2]);
        assert!(soil.cuts.is_empty());
        s.audit().unwrap();
    }
}
