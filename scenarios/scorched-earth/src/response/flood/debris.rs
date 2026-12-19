//! Project the current rigid debris into partially occupied water columns.
//! The union is important when coarse cell outlines overlap at a fracture.
use super::*;
use crate::material::Ground;
use engine_terrain::CellCoord;
use engine_water::TerrainLayer;

// Sixteen samples per half metre resolve even a fine packet by four pixels.
// Water can pass through pores in the rubble. A full row leaves 20% open.
const LANES: usize = u16::BITS as usize;
const PITCH: f64 = WIDTH / LANES as f64;
const SOLID: f64 = 0.8;
const LEFT: f64 = -(FIELD_WIDTH as f64) * WIDTH * 0.5;

#[derive(Default)]
struct Raster {
    rows: Vec<(usize, i32, u16)>,
}

impl Raster {
    fn stamp(&mut self, at: Vec2, reach: f32, inside: impl Fn(Vec2) -> bool) {
        let column = |x: f32| ((f64::from(x) - LEFT) / WIDTH).floor() as usize;
        let row = |y: f32| (f64::from(y) / PITCH).floor() as i32;
        for i in column(at.x - reach)..=column(at.x + reach).min(FIELD_WIDTH as usize - 1) {
            let left = LEFT + i as f64 * WIDTH;
            for j in row(at.y - reach)..=row(at.y + reach) {
                let dy = ((f64::from(j) + 0.5) * PITCH) as f32 - at.y;
                let mut bits = 0u16;
                for lane in 0..LANES {
                    let dx = (left + (lane as f64 + 0.5) * PITCH) as f32 - at.x;
                    if inside(Vec2::new(dx, dy)) {
                        bits |= 1 << lane;
                    }
                }
                if bits != 0 {
                    self.rows.push((i, j, bits));
                }
            }
        }
    }

    fn tile(&mut self, at: Vec2, angle: f32) {
        let (sin, cos) = angle.sin_cos();
        let half = CELL_SIZE * 0.5;
        self.stamp(at, half * (cos.abs() + sin.abs()), |d| {
            (d.x * cos + d.y * sin).abs() < half && (d.y * cos - d.x * sin).abs() < half
        });
    }

    fn circle(&mut self, at: Vec2, radius: f32) {
        self.stamp(at, radius, |d| d.length_squared() <= radius * radius);
    }

    fn layers(mut self, bed: &[f64]) -> Vec<TerrainLayer> {
        self.rows.sort_unstable_by_key(|&(i, j, _)| (i, j));
        let mut result: Vec<TerrainLayer> = Vec::new();
        for row in self.rows.chunk_by(|a, b| a.0 == b.0 && a.1 == b.1) {
            let (column, j, _) = row[0];
            let bottom = f64::from(j) * PITCH;
            if bottom < bed[column] {
                continue;
            }
            let cover = row.iter().fold(0u16, |bits, r| bits | r.2);
            let fraction = SOLID * f64::from(cover.count_ones()) / LANES as f64;
            if let Some(last) = result.last_mut()
                && last.column == column
                && last.top == bottom
                && last.fraction == fraction
            {
                last.top += PITCH;
            } else {
                result.push(TerrainLayer {
                    column,
                    bottom,
                    top: bottom + PITCH,
                    fraction,
                });
            }
        }
        result
    }
}

impl Flood {
    pub(super) fn sync_debris(
        &mut self,
        physics: &PhysicsWorld,
        ground: &Ground<'_>,
        dust: &dust::Dust,
    ) {
        let mut raster = Raster::default();
        for grain in ground
            .loose
            .iter()
            .chain(dust.packets.iter().map(|p| &p.grain))
        {
            let at = physics.motion(grain.body()).unwrap().position;
            raster.circle(at, grain.radius());
        }
        // Fixed terrain is already the bed. Project every occupied cell of
        // a detached body, including holes and rotation, in its local frame.
        for part in &ground.terrain[1..] {
            let pose = physics.motion(part.assembly.body()).unwrap();
            let field = &part.terrain;
            let width = field.width() as usize;
            for (i, cell) in field.cells().iter().enumerate() {
                if cell.material == MaterialId::VOID {
                    continue;
                }
                let local =
                    field.cell_center(CellCoord::new((i % width) as i32, (i / width) as i32));
                raster.tile(pose.position + local.rotate_radians(pose.angle), pose.angle);
            }
        }
        let layers = raster.layers(&self.world.pools()[0].spec().bed);
        self.world
            .set_terrain_layers(0, &layers)
            .expect("ordered bands above the bed");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlap_is_a_union_and_the_fixed_bed_clips_a_rotating_cell() {
        let mut bed = [0.; FIELD_WIDTH as usize];
        let mut raster = Raster::default();
        raster.tile(Vec2::new(0., 0.25), 0.);
        raster.circle(Vec2::new(0., 0.25), 0.25);
        let layers = raster.layers(&bed);
        assert_eq!(
            layers,
            vec![TerrainLayer {
                column: FIELD_WIDTH as usize / 2,
                bottom: 0.,
                top: 0.5,
                fraction: SOLID
            }]
        );
        let mut raster = Raster::default();
        raster.tile(Vec2::ZERO, std::f32::consts::FRAC_PI_4);
        let area: f64 = raster
            .layers(&bed)
            .iter()
            .map(|b| (b.top - b.bottom) * b.fraction * WIDTH)
            .sum();
        assert!((area - 0.125 * SOLID).abs() < 0.01);
        bed.fill(1.);
        let mut raster = Raster::default();
        raster.tile(Vec2::ZERO, 0.);
        assert!(raster.layers(&bed).is_empty());
    }
}
