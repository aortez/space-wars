//! Saturated banks. A steep exposed face can lose bearing strength at
//! its wet foot. The resulting fracture releases clods and cuts a slab
//! loose. Gravity and collisions determine where those bodies end up.
use super::*;

#[derive(Clone, Default, Serialize)]
pub(super) struct Face {
    wet: f32,
    strain: f32,
}

#[derive(Clone, Copy)]
struct Failure {
    column: usize,
    foot: i32,
    toward: i32,
    strain: f32,
}

impl Duel {
    /// The most strained face. Bottom, top and fraction of failure strain.
    pub fn bank_strain(&self) -> Option<(Vec2, Vec2, f32)> {
        let soil = self.soil()?;
        if !soil.report.slides {
            return None;
        }
        let spec = self.water()?.pools()[0].spec();
        soil.columns
            .iter()
            .enumerate()
            .flat_map(|(i, c)| {
                c.faces.iter().enumerate().filter_map(move |(side, f)| {
                    if f.strain <= 0. {
                        return None;
                    }
                    let j = if side == 0 { i - 1 } else { i + 1 };
                    let x = (spec.left + (i + side) as f64 * WIDTH) as f32;
                    Some((
                        Vec2::new(x, spec.bed[j] as f32),
                        Vec2::new(x, spec.bed[i] as f32),
                        f.strain.min(1.),
                    ))
                })
            })
            .max_by(|a, b| a.2.total_cmp(&b.2))
    }
}

impl Soil {
    pub(super) fn slump(
        &mut self,
        physics: &mut PhysicsWorld,
        ground: &mut Ground<'_>,
        dust: &mut dust::Dust,
        pool: &Pool,
    ) -> bool {
        let field = &ground.terrain[0].terrain;
        let bed = &pool.spec().bed;
        let mut best: Option<Failure> = None;
        for (low, water) in pool.columns().enumerate() {
            for (side, toward) in [-1, 1].into_iter().enumerate() {
                let high = (low as i32 - toward) as usize;
                if high >= bed.len() {
                    continue;
                }
                let face = &mut self.columns[high].faces[side];
                let drop = bed[high] - bed[low];
                if drop < 2. * WIDTH {
                    *face = Face::default();
                    continue;
                }
                let foot = ((water.bed / WIDTH) + FIELD_HEIGHT as f64 * 0.5) as i32;
                if foot <= 0 {
                    *face = Face::default();
                    continue;
                }
                let Some(toe) = field
                    .cell(CellCoord::new(high as i32, foot))
                    .filter(|cell| cell.material == DIRT)
                else {
                    *face = Face::default();
                    continue;
                };
                let depth = water.volume / WIDTH;
                // A shallow film at the foot cannot saturate an entire
                // tall bank. The wetting target scales with exposed height.
                let target = (depth / (drop * 0.75)).min(1.) as f32;
                face.wet += (target - face.wet) * DT / 3.;
                // Compare the weight of the exposed column with the
                // remaining strength of its toe, both as metres of soil.
                let strength = (11. - 10.25 * face.wet) * (toe.durability as f32 / HARDNESS as f32);
                let overload = drop as f32 - strength;
                if overload <= 0. || face.wet < 0.4 {
                    face.strain = (face.strain - DT).max(0.);
                    continue;
                }
                face.strain = (face.strain + DT * (overload / CELL_SIZE).min(2.)).min(2.);
                if face.strain >= 1. && best.is_none_or(|b| face.strain > b.strain) {
                    best = Some(Failure {
                        column: high,
                        foot,
                        toward,
                        strain: face.strain,
                    });
                }
            }
        }
        let Some(f) = best else { return false };
        let toe = CellCoord::new(f.column as i32, f.foot);
        let mut path = vec![remove(toe)];
        let back = toe.x - f.toward;
        // A vertical crack behind the exposed face. A freestanding
        // column already has a free back, so only the foot needs to fail.
        let top = (bed[f.column] / WIDTH + FIELD_HEIGHT as f64 * 0.5) as i32 - 1;
        for y in toe.y + 1..=top {
            let seam = CellCoord::new(back, y);
            if field.cell(seam).is_some_and(|c| c.material == DIRT) {
                path.push(remove(seam));
            }
        }
        let plan = PreparedRelease::new(field, &path).expect("wet face");
        let grains = plan.grain_count();
        let pieces = plan.fragment_count();
        if ground.commit_cut(physics, 0, plan, dust, 0).is_err() {
            return false;
        }
        self.report.slips += 1;
        self.report.shed += grains as u64;
        self.report.detached += pieces as u64;
        true
    }
}
