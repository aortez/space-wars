//! Bed exchange in the optional Dam trial. One terrain cell always travels
//! as sixteen mass samples. Their horizontal motion follows liquid volume.
use super::*;
use crate::material::Ground;
use engine_core::rng::{random_range_f32, seeded_rng};
use engine_rapier::{
    terrain::{MaterialEdit, PreparedRelease},
    world::CollisionGroups,
};
use engine_terrain::{Brush, Cell, CellCoord, CellDeposit, EditMode, TerrainEdit};
use engine_water::{Pool, TerrainFlow};

mod wheels;
pub use wheels::MudReport;
pub(super) use wheels::Wheels;

const N: usize = FIELD_WIDTH as usize;
const COUNT: usize = dust::PER_CELL;
const LIMIT: usize = 64 * COUNT;
const SCOUR_SPEED: f64 = 3.4;
const WEAR_DISTANCE: f64 = 6.0;
const LIFT_SPEED: f64 = 1.45;
const FALL_SPEED: f64 = 0.75;
const PACK_AFTER: f64 = 0.45;
const SAMPLE_TONNES: f64 = WIDTH * WIDTH / COUNT as f64;
// Experimental load at which a current has half its clear-water cutting rate.
const HALF_LOAD: f64 = 0.10;
// Longitudinal dispersivity in metres, well below one column width.
const DISPERSIVITY: f64 = 0.02;

/// Cuts and deposits are cumulative. Suspended and resting count current
/// samples (sixteen per cell). Travel is measured between column centres.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct SedimentReport {
    pub eroded_cells: u64,
    pub packed_cells: u64,
    pub suspended: usize,
    pub resting: usize,
    pub lifted_again: u64,
    pub farthest_m: f64,
}

#[derive(Clone, Serialize)]
struct Sample {
    source: usize,
    column: usize,
    fraction: f64,
    height: f64,
    mixing_height: f64,
    quiet: f64,
    landed: bool,
}

impl Sample {
    fn x(&self) -> f64 {
        (self.column as f64 + self.fraction - N as f64 / 2.) * WIDTH
    }

    // A small random walk models mixing inside a column, with variance
    // 2 * dispersivity * distance. Reflect at its ends. Only the water
    // transfer in carry() can move a sample into the next column.
    fn mix(&mut self, distance: f64, draw: f64) {
        let offset = draw * (6. * DISPERSIVITY * distance).sqrt() / WIDTH;
        let phase = (self.fraction + offset).rem_euclid(2.);
        self.fraction = 1. - (phase - 1.).abs();
    }

    // Treat each column as ordered by horizontal position. Its left face
    // adds a signed slice to a sample's volume rank. Only samples in the
    // outgoing slices cross a face. Donor limiting permits at most one hop.
    fn carry(&mut self, flow: TerrainFlow<'_>) {
        let i = self.column;
        let after = flow.volumes[i];
        let left = flow.transfers[i];
        let before = (after - left + flow.transfers[i + 1]).max(0.);
        let mut rank = self.fraction * before + left;
        if rank < 0. && left < 0. {
            self.column -= 1;
            rank += flow.volumes[self.column];
        } else if rank > after && flow.transfers[i + 1] > 0. {
            self.column += 1;
            rank -= after;
        }
        let volume = flow.volumes[self.column];
        if volume > 0. {
            self.fraction = (rank / volume).clamp(0., 1.);
        }
    }
}

#[derive(Clone, Serialize)]
pub(super) struct Sediment {
    wear: Vec<f64>,
    cutting: Vec<bool>,
    mix_step: u64,
    grains: Vec<Sample>,
    pub(super) deposits: Vec<CellCoord>,
    totals: SedimentReport,
}

fn surface(i: usize, bed: f64) -> CellCoord {
    CellCoord::new(
        i as i32,
        (bed / WIDTH + FIELD_HEIGHT as f64 / 2.).round() as i32 - 1,
    )
}

impl Sediment {
    pub(super) fn new() -> Self {
        Self {
            wear: vec![0.; N],
            cutting: vec![false; N],
            mix_step: 0,
            grains: Vec::new(),
            deposits: Vec::new(),
            totals: SedimentReport::default(),
        }
    }

    pub(super) fn transport(&mut self, flow: TerrainFlow<'_>) {
        debug_assert_eq!(flow.pool, 0);
        let mut speed = [0.; N];
        let mut mass = [0.; N];
        for g in &self.grains {
            mass[g.column] += SAMPLE_TONNES;
        }
        self.cutting.fill(false);
        for (i, speed) in speed.iter_mut().enumerate() {
            let left = flow.transfers[i];
            let right = flow.transfers[i + 1];
            let after = flow.volumes[i];
            let depth = after.max(after - left + right) / WIDTH;
            if depth <= 0. {
                continue;
            }
            // Depth-averaged through speed. A fast, paper-thin film has
            // little capacity to scour. Stagnant deep water does no work.
            *speed = (left + right).abs() / (2. * flow.dt * depth);
            if *speed > SCOUR_SPEED && after > 0. && self.grains.len() < LIMIT {
                self.cutting[i] = true;
                let exposure = (*speed - SCOUR_SPEED) * (depth / WIDTH).min(1.);
                let load = mass[i] / (after * HALF_LOAD);
                self.wear[i] += exposure * flow.dt / (1. + load);
            }
        }
        if self.grains.is_empty() {
            return;
        }
        let mut rng = seeded_rng(self.mix_step);
        self.mix_step = self.mix_step.wrapping_add(1);
        for g in &mut self.grains {
            let u = speed[g.column];
            let wet = flow.volumes[g.column] > 0.;
            if g.height > 0. || (wet && u > LIFT_SPEED) {
                if g.landed {
                    self.totals.lifted_again += 1;
                    g.landed = false;
                }
                g.carry(flow);
                let depth = flow.volumes[g.column] / WIDTH;
                if u > 0. && depth > 0. {
                    g.mix(u * flow.dt, f64::from(random_range_f32(&mut rng, -1., 1.)));
                }
                let rise = (u - LIFT_SPEED).clamp(0., 3.);
                g.height = (g.height + flow.dt * if rise > 0. { rise } else { -FALL_SPEED })
                    .clamp(0., depth * g.mixing_height);
                self.totals.farthest_m = self
                    .totals
                    .farthest_m
                    .max(g.source.abs_diff(g.column) as f64 * WIDTH);
            }
            g.quiet = if g.height == 0. && u < 0.55 {
                (g.quiet + flow.dt).min(PACK_AFTER)
            } else {
                0.
            };
            g.landed |= g.quiet >= PACK_AFTER;
        }
    }

    pub(super) fn bed_changed(&mut self, pool: &Pool, next: &[f64], field: &Terrain) {
        for (i, c) in pool.columns().enumerate() {
            if c.bed != next[i] {
                self.wear[i] = 0.;
            }
        }
        self.deposits
            .retain(|&c| field.cell(c).is_some_and(|x| x.material == DIRT));
    }

    pub(super) fn exchange(
        &mut self,
        physics: &mut PhysicsWorld,
        ground: &mut Ground<'_>,
        dust: &mut dust::Dust,
        pool: &Pool,
        tick: u64,
    ) {
        if self.grains.len() < LIMIT {
            let field = &ground.terrain[0].terrain;
            let candidate = self
                .wear
                .iter()
                .enumerate()
                .filter_map(|(i, &wear)| {
                    if !self.cutting[i] || wear == 0. {
                        return None;
                    }
                    let at = surface(i, pool.spec().bed[i]);
                    let cell = field.cell(at)?;
                    let excess =
                        wear - WEAR_DISTANCE * f64::from(cell.durability) / f64::from(HARDNESS);
                    (at.y > 0 && cell.material == DIRT && excess >= 0.).then_some((excess, at))
                })
                .max_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, at)) = candidate {
                self.lift(physics, ground, dust, at, pool);
                return;
            }
        }
        if !self.grains.is_empty() && tick.is_multiple_of(6) {
            self.pack(physics, &mut ground.terrain[0], pool, tick / 6);
        }
    }

    fn lift(
        &mut self,
        physics: &mut PhysicsWorld,
        ground: &mut Ground<'_>,
        dust: &mut dust::Dust,
        at: CellCoord,
        pool: &Pool,
    ) {
        // Discard from the coarse pool only. The same commit that cuts the
        // field releases any unsupported islands as ordinary physical bodies.
        let edit = TerrainEdit {
            brush: Brush::Circle {
                center: at,
                radius: 0,
            },
            mode: EditMode::Remove,
        };
        let plan =
            PreparedRelease::from_edits(&ground.terrain[0].terrain, [MaterialEdit::Discard(edit)])
                .expect("exposed cell");
        let end = ground.next_id.checked_add(plan.fragment_count() as u64);
        if plan.discarded_cells() != 1
            || end.is_none_or(|end| {
                end > ground.ids_end
                    || (*ground.next_id..end).any(|id| physics.contains_entity(PhysicsId::new(id)))
            })
            || ground.commit(physics, vec![(0, plan)]).is_err()
        {
            return;
        }
        dust.deposits.retain(|&(x, y)| {
            ground.terrain[0]
                .terrain
                .cell(CellCoord::new(x, y))
                .is_some_and(|c| c.material == DIRT)
        });
        let column = at.x as usize;
        let depth = pool.columns().nth(column).unwrap().volume / WIDTH;
        for j in 0..COUNT {
            // Stratify both axes without lining up all the highest samples
            // at one side of the cell. Seven spans all sixteen ranks.
            let mixing_height = ((j * 7 % COUNT) as f64 + 0.5) / COUNT as f64;
            self.grains.push(Sample {
                source: column,
                column,
                fraction: (j as f64 + 0.5) / COUNT as f64,
                height: depth.min(WIDTH) * mixing_height,
                mixing_height,
                quiet: 0.,
                landed: false,
            });
        }
        self.totals.eroded_cells += 1;
    }

    fn pack(
        &mut self,
        physics: &mut PhysicsWorld,
        ground: &mut TerrainFragment,
        pool: &Pool,
        pass: u64,
    ) {
        let mut counts = [0usize; N];
        for g in &self.grains {
            if g.quiet >= PACK_AFTER {
                counts[g.column] += 1;
            }
        }
        let sites: Vec<_> = counts
            .iter()
            .enumerate()
            .filter(|(_, n)| **n > 0)
            .map(|(i, _)| i)
            .collect();
        // A permanent obstacle must neither monopolize the previews nor
        // trigger an unbounded number of geometry rebuilds on one tick.
        if sites.is_empty() {
            return;
        }
        let mut budget = 3;
        for &i in sites
            .iter()
            .cycle()
            .skip(pass as usize % sites.len())
            .take(sites.len())
        {
            let mut at = surface(i, pool.spec().bed[i]);
            // No new towers: the next layer needs a shoulder at both sides.
            if at.y < 0
                || pool.spec().bed[i.saturating_sub(1)] < pool.spec().bed[i]
                || pool.spec().bed[(i + 1).min(N - 1)] < pool.spec().bed[i]
            {
                continue;
            }
            at.y += 1;
            let field = &ground.terrain;
            if field.cell(at) != Some(Cell::VOID) {
                continue;
            }
            let center = field.cell_center(at);
            let mut nearby: Vec<_> = self
                .grains
                .iter()
                .enumerate()
                .filter_map(|(j, g)| {
                    let dx = (g.x() - f64::from(center.x)).abs();
                    (g.quiet >= PACK_AFTER
                        && dx <= 1.5 * WIDTH
                        && pool.spec().bed[i] == pool.spec().bed[g.column])
                        .then_some((dx, j))
                })
                .collect();
            if nearby.len() < COUNT {
                continue;
            }
            if budget == 0 {
                break;
            }
            budget -= 1;
            nearby.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut proposed = field.clone();
            proposed
                .deposit_cells(&[CellDeposit {
                    coordinate: at,
                    cell: Cell {
                        material: DIRT,
                        durability: HARDNESS,
                    },
                    cell_size: CELL_SIZE,
                }])
                .expect("supported deposit");
            let patches = ground
                .geometry
                .surface()
                .added_surface(field, &proposed, &[at]);
            let pose = physics.motion(ground.assembly.body()).unwrap();
            if !physics.current_polygons_are_clear(
                pose.position,
                pose.angle,
                &patches,
                CollisionGroups::ALL,
                &[ground.id],
            ) {
                continue;
            }
            ground.terrain = proposed;
            ground.edited_chunks = ground.geometry.refresh(&ground.terrain);
            ground
                .assembly
                .synchronize(physics, &ground.terrain, &ground.geometry)
                .expect("valid deposit");
            ground.hash = ground.terrain.hash();
            let mut indices: Vec<_> = nearby.iter().take(COUNT).map(|(_, j)| *j).collect();
            indices.sort_unstable();
            for j in indices.into_iter().rev() {
                self.grains.swap_remove(j);
            }
            self.deposits.push(at);
            self.totals.packed_cells += 1;
            break;
        }
    }

    pub(super) fn points<'a>(&'a self, pool: &'a Pool) -> impl Iterator<Item = (Vec2, bool)> + 'a {
        self.grains.iter().map(|g| {
            (
                Vec2::new(g.x() as f32, (pool.spec().bed[g.column] + g.height) as f32),
                g.height == 0.,
            )
        })
    }
    pub(super) fn cells(&self) -> usize {
        self.grains.len() / COUNT
    }
    pub(super) fn report(&self) -> SedimentReport {
        let resting = self.grains.iter().filter(|g| g.height == 0.).count();
        SedimentReport {
            resting,
            suspended: self.grains.len() - resting,
            ..self.totals
        }
    }
    pub(super) fn audit(&self, field: &Terrain) -> Result<(), TerrainError> {
        if self.grains.len() > LIMIT
            || !self.grains.len().is_multiple_of(COUNT)
            || self.totals.packed_cells + self.cells() as u64 != self.totals.eroded_cells
            || self.grains.iter().any(|g| {
                g.column >= N
                    || !(0.0..=1.0).contains(&g.fraction)
                    || !g.height.is_finite()
                    || g.height < 0.
            })
            || self
                .deposits
                .iter()
                .any(|&at| field.cell(at).is_none_or(|c| c.material != DIRT))
        {
            return Err(TerrainError("unbalanced sediment"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
