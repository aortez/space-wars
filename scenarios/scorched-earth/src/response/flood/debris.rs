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
    rows: Vec<(usize, i32, u16, usize)>,
    owner: usize,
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
                    self.rows.push((i, j, bits, self.owner));
                }
            }
        }
    }

    fn tile(&mut self, at: Vec2, angle: f32) {
        let (sin, cos) = libm::sincosf(angle);
        let half = CELL_SIZE * 0.5;
        self.stamp(at, half * (cos.abs() + sin.abs()), |d| {
            (d.x * cos + d.y * sin).abs() < half && (d.y * cos - d.x * sin).abs() < half
        });
    }

    fn circle(&mut self, at: Vec2, radius: f32) {
        self.stamp(at, radius, |d| d.length_squared() <= radius * radius);
    }

    fn layers(mut self, bed: &[f64], mut spans: Option<&mut Vec<Span>>) -> Vec<TerrainLayer> {
        self.rows
            .sort_unstable_by_key(|&(i, j, _, owner)| (i, j, owner));
        let mut result: Vec<TerrainLayer> = Vec::new();
        for row in self.rows.chunk_by(|a, b| a.0 == b.0 && a.1 == b.1) {
            let (column, j, _, _) = row[0];
            let bottom = f64::from(j) * PITCH;
            if bottom < bed[column] {
                continue;
            }
            let mut cover = 0u16;
            for &(_, _, bits, owner) in row {
                let fresh = bits & !cover;
                if fresh != 0
                    && owner != 0
                    && let Some(out) = &mut spans
                {
                    out.push(Span {
                        column,
                        bottom,
                        bits: fresh,
                        index: owner - 1,
                    });
                }
                cover |= bits;
            }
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

/// A slab owns only its share of a row, even where grain outlines overlap.
/// Clip to the current waterline after flow. Each small rectangle contributes
/// its own second moment as well as its lever arm about the slab's centre.
#[derive(Clone, Copy)]
pub(super) struct Span {
    pub column: usize,
    pub index: usize,
    bottom: f64,
    bits: u16,
}
impl Span {
    pub(super) fn integrate(
        &self,
        c: &engine_water::Column,
        center: Vec2,
        m: &mut engine_water::immersion::Immersion,
    ) {
        let height = (c.surface - self.bottom).clamp(0., PITCH);
        if height == 0. {
            return;
        }
        let area = height * PITCH * SOLID;
        let y = self.bottom + height * 0.5 - f64::from(center.y);
        let mut bits = self.bits;
        while bits != 0 {
            let x = c.left + (f64::from(bits.trailing_zeros()) + 0.5) * PITCH - f64::from(center.x);
            bits &= bits - 1;
            m.area += area;
            m.first_moment[0] += x * area;
            m.first_moment[1] += y * area;
            m.polar_moment += area * (x * x + y * y + (height * height + PITCH * PITCH) / 12.);
            m.flow[0] += c.velocity * area;
            m.flow_torque -= c.velocity * area * y;
        }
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
        if let Some(r) = &mut self.reservoir {
            r.bodies.clear();
            r.spans.clear();
        }
        for part in &ground.terrain[1..] {
            if let Some(r) = &mut self.reservoir {
                r.bodies
                    .push((part.assembly.body(), part.terrain.revision()));
                raster.owner = r.bodies.len();
            }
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
        let layers = raster.layers(
            &self.world.pools()[0].spec().bed,
            self.reservoir.as_mut().map(|r| &mut r.spans),
        );
        if !self.debris {
            return;
        }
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
        let layers = raster.layers(&bed, None);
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
            .layers(&bed, None)
            .iter()
            .map(|b| (b.top - b.bottom) * b.fraction * WIDTH)
            .sum();
        assert!((area - 0.125 * SOLID).abs() < 0.01);
        bed.fill(1.);
        let mut raster = Raster::default();
        raster.tile(Vec2::ZERO, 0.);
        assert!(raster.layers(&bed, None).is_empty());
    }
}

#[cfg(test)]
mod footprint_tests {
    use super::*;
    use engine_water::{Column, immersion::Immersion};

    #[test]
    fn overlapping_tiles_share_one_footprint_and_the_waterline_clips_its_moments() {
        let mut raster = Raster {
            owner: 1,
            ..Default::default()
        };
        raster.tile(Vec2::new(0., 0.25), 0.);
        raster.owner = 2;
        raster.tile(Vec2::new(0., 0.25), 0.);
        let mut spans = Vec::new();
        let layers = raster.layers(&[0.; FIELD_WIDTH as usize], Some(&mut spans));
        assert_eq!(layers.len(), 1);
        let h = 0.237;
        let water = Column {
            left: -0.25,
            width: 0.5,
            bed: 0.,
            bed_edges: [0.; 2],
            surface: h,
            volume: 0.5 * h * (1. - SOLID),
            displaced: 0.5 * h * SOLID,
            velocity: 2.,
        };
        let mut m = Immersion::default();
        for span in spans {
            assert_eq!(span.index, 0);
            span.integrate(&water, Vec2::ZERO, &mut m);
        }
        let area = water.displaced;
        assert!((m.area - area).abs() < 1e-10);
        assert!(m.first_moment[0].abs() < 1e-10);
        assert!((m.first_moment[1] - h * area / 2.).abs() < 1e-10);
        assert!((m.polar_moment - area * (h * h / 3. + 0.25 / 12.)).abs() < 1e-10);
        assert!((m.flow_torque + h * area).abs() < 1e-10);
    }
}
