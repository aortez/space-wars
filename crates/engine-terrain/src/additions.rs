//! Convex patches added by a local material edit. Used to validate growth
//! without treating unchanged supporting terrain as a new obstruction.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

type Point = [f64; 2];
type Polygon = Vec<Point>;

/// Local preview workspace for alternative edits against one immutable field.
/// Reuses old geometry and alternative tiles with identical reconstruction inputs.
/// Drop this workspace after the edit decision to release its tile caches.
pub struct SurfaceAdditionPreview<'a> {
    previous: &'a Terrain,
    surface: TerrainSurface,
    owners: BTreeMap<(i32, i32), Vec<Polygon>>,
    tiles: BTreeMap<(i32, i32), Vec<Polygon>>,
    alternatives: BTreeMap<(i32, i32), Vec<TileAddition>>,
    clipping: PolygonScratch,
}

struct TileAddition {
    samples: [u32; 25],
    patches: Vec<Vec<Vec2>>,
}

impl TerrainSurface {
    pub fn addition_preview(self, previous: &Terrain) -> SurfaceAdditionPreview<'_> {
        SurfaceAdditionPreview {
            previous,
            surface: self,
            owners: BTreeMap::new(),
            tiles: BTreeMap::new(),
            alternatives: BTreeMap::new(),
            clipping: PolygonScratch::default(),
        }
    }

    /// Preview the new solid area minus the previous surface as convex patches
    /// in field-local coordinates. Reads only local reconstruction samples; a
    /// rejected placement does not need a complete chunk-cache rebuild.
    /// Both fields must have the same layout. `changed` lists every edited
    /// material/sample coordinate. This is geometry, never material quantity.
    pub fn added_surface(
        self,
        previous: &Terrain,
        terrain: &Terrain,
        changed: &[CellCoord],
    ) -> Vec<Vec<Vec2>> {
        self.addition_preview(previous)
            .added_surface(terrain, changed)
    }

    /// Preview depositing one vacant cell without cloning the full terrain.
    /// Produces the exact same patches and order as cloning `terrain`, applying
    /// `deposit_cells(&[deposit])`, and calling `added_surface`.
    pub fn preview_single_deposit(
        self,
        terrain: &mut Terrain,
        deposit: CellDeposit,
    ) -> Result<Vec<Vec<Vec2>>, TerrainError> {
        if deposit.cell_size != terrain.cell_size
            || terrain.cell(deposit.coordinate) != Some(Cell::VOID)
            || deposit.cell.durability == 0
            || terrain
                .material(deposit.cell.material)
                .is_none_or(|material| deposit.cell.durability > material.hardness)
        {
            return Err(TerrainError("invalid material deposit"));
        }
        let halo = i32::from(self != TerrainSurface::Blocks);
        let at = deposit.coordinate;
        let mut tiles = Vec::with_capacity(((2 * halo + 1) * (2 * halo + 1)) as usize);
        for y in at.y - halo..=at.y + halo {
            for x in at.x - halo..=at.x + halo {
                tiles.push((y, x));
            }
        }
        let mut clipping = PolygonScratch::default();
        let mut old_owners = BTreeMap::new();
        let mut old_tiles = Vec::with_capacity(tiles.len());
        let half = terrain.cell_size() * 0.5;
        for &(y, x) in &tiles {
            let center = terrain.cell_center(CellCoord::new(x, y));
            let clip = rectangle(
                center - Vec2::new(half, half),
                center + Vec2::new(half, half),
            );
            let old = patches_in_tile(
                terrain,
                self,
                CellCoord::new(x, y),
                &clip,
                &mut old_owners,
                &mut clipping,
            );
            old_tiles.push((clip, old));
        }

        let index = at.y as usize * terrain.width as usize + at.x as usize;
        let old_cell = terrain.cells[index];
        let old_distance = terrain.distances.as_ref().map(|d| d[index]);
        terrain.cells[index] = deposit.cell;
        if let Some(distances) = &mut terrain.distances {
            distances[index] = terrain.cell_size * 0.5;
        }

        let mut result = Vec::new();
        let mut new_owners = BTreeMap::new();
        let mut pieces = Vec::new();
        let mut remaining = Vec::new();
        let epsilon_area = f64::from(terrain.cell_size()).powi(2) * 1.0e-10;
        for (&(y, x), (clip, old)) in tiles.iter().zip(&old_tiles) {
            let new_patches = patches_in_tile(
                terrain,
                self,
                CellCoord::new(x, y),
                clip,
                &mut new_owners,
                &mut clipping,
            );
            subtract_old_patches(
                new_patches,
                old,
                epsilon_area,
                &mut clipping,
                &mut pieces,
                &mut remaining,
                &mut result,
            );
        }

        terrain.cells[index] = old_cell;
        if let (Some(distances), Some(prev)) = (&mut terrain.distances, old_distance) {
            distances[index] = prev;
        }
        Ok(result)
    }
}

impl SurfaceAdditionPreview<'_> {
    /// Same result and patch order as `TerrainSurface::added_surface`. Cache
    /// entries include the full local material/sample stencil, not revisions:
    /// independent alternative fields can have the same revision.
    pub fn added_surface(&mut self, terrain: &Terrain, changed: &[CellCoord]) -> Vec<Vec<Vec2>> {
        let previous = self.previous;
        assert_eq!(
            (previous.width(), previous.height(), previous.cell_size()),
            (terrain.width(), terrain.height(), terrain.cell_size())
        );
        let halo = i32::from(self.surface != TerrainSurface::Blocks);
        let mut tiles = BTreeSet::new();
        for c in changed {
            for y in c.y - halo..=c.y + halo {
                for x in c.x - halo..=c.x + halo {
                    // Interpolated samples can extend slightly beyond the
                    // finite field. Include those ghost tiles in clearance.
                    tiles.insert((y, x));
                }
            }
        }
        let mut result = Vec::new();
        // Neighboring tiles inspect the same owners. Reconstruct each owner's
        // polygons once per immutable field, retaining the original tile,
        // owner, polygon and clipping order (including very thin patches).
        let mut new_owners = BTreeMap::new();
        let mut pieces = Vec::new();
        let mut remaining = Vec::new();
        let epsilon_area = f64::from(terrain.cell_size()).powi(2) * 1.0e-10;
        for (y, x) in tiles {
            let cell = CellCoord::new(x, y);
            let samples = tile_samples(terrain, self.surface, cell);
            let alternatives = self.alternatives.entry((y, x)).or_default();
            if let Some(cached) = alternatives.iter().find(|a| a.samples == samples) {
                result.extend(cached.patches.iter().cloned());
                continue;
            }
            if samples == tile_samples(previous, self.surface, cell) {
                alternatives.push(TileAddition {
                    samples,
                    patches: Vec::new(),
                });
                continue;
            }
            let center = terrain.cell_center(CellCoord::new(x, y));
            let half = terrain.cell_size() * 0.5;
            let min = center - Vec2::new(half, half);
            let max = center + Vec2::new(half, half);
            let clip = rectangle(min, max);
            let old = self.tiles.entry((y, x)).or_insert_with(|| {
                patches_in_tile(
                    previous,
                    self.surface,
                    CellCoord::new(x, y),
                    &clip,
                    &mut self.owners,
                    &mut self.clipping,
                )
            });
            let mut added = Vec::new();
            let new_patches = patches_in_tile(
                terrain,
                self.surface,
                CellCoord::new(x, y),
                &clip,
                &mut new_owners,
                &mut self.clipping,
            );
            subtract_old_patches(
                new_patches,
                old,
                epsilon_area,
                &mut self.clipping,
                &mut pieces,
                &mut remaining,
                &mut added,
            );
            result.extend(added.iter().cloned());
            alternatives.push(TileAddition {
                samples,
                patches: added,
            });
        }
        result
    }
}

fn tile_samples(t: &Terrain, surface: TerrainSurface, tile: CellCoord) -> [u32; 25] {
    let mut samples = [0; 25];
    // A tile clips owners at most one cell away. Each owner reads its 3x3
    // neighborhood, so the complete dependency is 5x5, including ghost cells.
    let halo = if surface == TerrainSurface::Blocks {
        0
    } else {
        2
    };
    for y in -halo..=halo {
        for x in -halo..=halo {
            let c = CellCoord::new(tile.x + x, tile.y + y);
            samples[((y + 2) * 5 + x + 2) as usize] = if surface == TerrainSurface::Interpolated {
                t.distance(c).to_bits()
            } else {
                u32::from(t.cell(c).is_some_and(|c| c.material != MaterialId::VOID))
            };
        }
    }
    samples
}

fn is_interior_solid(t: &Terrain, c: CellCoord) -> bool {
    (-1..=1).all(|dy| {
        (-1..=1).all(|dx| {
            t.cell(CellCoord::new(c.x + dx, c.y + dy))
                .is_some_and(|cell| cell.material != MaterialId::VOID)
        })
    })
}

fn poly_bounds(p: &[Point]) -> (f64, f64, f64, f64) {
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for &[x, y] in p {
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    (min_x, max_x, min_y, max_y)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ConvexRelation {
    Disjoint,
    Contained,
    Overlaps,
}

/// Classifies two CCW convex polygons `subject` and `obstacle` before
/// subtraction so disjoint pairs stay unsplit (avoiding exponential fragment
/// growth across unrelated tile quadrants) and covered polygons drop at once.
fn convex_relation(subject: &[Point], obstacle: &[Point]) -> ConvexRelation {
    if subject.len() < 3 || obstacle.len() < 3 {
        return ConvexRelation::Disjoint;
    }
    let (s_min_x, s_max_x, s_min_y, s_max_y) = poly_bounds(subject);
    let (o_min_x, o_max_x, o_min_y, o_max_y) = poly_bounds(obstacle);
    if s_max_x <= o_min_x || o_max_x <= s_min_x || s_max_y <= o_min_y || o_max_y <= s_min_y {
        return ConvexRelation::Disjoint;
    }
    let mut all_inside = true;
    for (a, b) in edges(obstacle) {
        let mut any_positive = false;
        for &v in subject {
            let d = cross(a, b, v);
            if d > 0.0 {
                any_positive = true;
            } else if d < 0.0 {
                all_inside = false;
            }
        }
        if !any_positive {
            return ConvexRelation::Disjoint;
        }
    }
    if all_inside {
        return ConvexRelation::Contained;
    }
    for (a, b) in edges(subject) {
        if obstacle.iter().all(|&v| cross(a, b, v) <= 0.0) {
            return ConvexRelation::Disjoint;
        }
    }
    ConvexRelation::Overlaps
}

fn subtract_old_patches(
    new_patches: Vec<Polygon>,
    old: &[Polygon],
    epsilon_area: f64,
    clipping: &mut PolygonScratch,
    pieces: &mut Vec<Polygon>,
    remaining: &mut Vec<Polygon>,
    out: &mut Vec<Vec<Vec2>>,
) {
    for polygon in new_patches {
        pieces.clear();
        pieces.push(polygon);
        for obstacle in old {
            remaining.clear();
            for p in pieces.drain(..) {
                match convex_relation(&p, obstacle) {
                    ConvexRelation::Disjoint => remaining.push(p),
                    ConvexRelation::Contained => {}
                    ConvexRelation::Overlaps => clipping.subtract_into(p, obstacle, remaining),
                }
            }
            std::mem::swap(pieces, remaining);
            pieces.retain(|p| area(p) > epsilon_area);
            if pieces.is_empty() {
                break;
            }
        }
        out.extend(
            pieces
                .drain(..)
                .filter(|p| area(p) > epsilon_area)
                .map(|p| {
                    p.into_iter()
                        .map(|v| Vec2::new(v[0] as f32, v[1] as f32))
                        .collect()
                }),
        );
    }
}

fn patches_in_tile(
    t: &Terrain,
    surface: TerrainSurface,
    cell: CellCoord,
    clip: &Polygon,
    owners: &mut BTreeMap<(i32, i32), Vec<Polygon>>,
    clipping: &mut PolygonScratch,
) -> Vec<Polygon> {
    let mut result = Vec::new();
    let clip_min_x = clip[0][0];
    let clip_max_x = clip[2][0];
    let clip_min_y = clip[0][1];
    let clip_max_y = clip[2][1];
    let halo = i32::from(surface != TerrainSurface::Blocks);
    for y in cell.y - halo..=cell.y + halo {
        for x in cell.x - halo..=cell.x + halo {
            let owner = CellCoord::new(x, y);
            if t.cell(owner).is_none_or(|c| c.material == MaterialId::VOID) {
                continue;
            }
            if surface == TerrainSurface::Blocks {
                result.push(clip.clone());
                continue;
            }
            // An interior solid cell's exact owned surface is its own unit
            // square, which fills `cell` when `owner == cell` and has zero
            // interior overlap with any neighboring tile.
            if is_interior_solid(t, owner) {
                if owner == cell {
                    result.push(clip.clone());
                }
                continue;
            }
            let polygons = owners.entry((y, x)).or_insert_with(|| match surface {
                TerrainSurface::Contour => {
                    let mut polygons = vec![surface::cell_polygon(t, owner)];
                    polygons.extend(surface::fills(t, owner).into_iter().map(|p| p.vertices));
                    polygons
                        .into_iter()
                        .map(|vertices| vertices.iter().map(|v| [v.x.into(), v.y.into()]).collect())
                        .collect()
                }
                TerrainSurface::Interpolated => {
                    let mut out = Vec::new();
                    surface::interpolated::visit_owned_polygons(t, owner, |vertices| {
                        out.push(vertices.iter().map(|v| [v.x.into(), v.y.into()]).collect());
                    });
                    out
                }
                TerrainSurface::Blocks => unreachable!(),
            });
            for polygon in polygons {
                let (p_min_x, p_max_x, p_min_y, p_max_y) = poly_bounds(polygon);
                if p_max_x <= clip_min_x
                    || p_min_x >= clip_max_x
                    || p_max_y <= clip_min_y
                    || p_min_y >= clip_max_y
                {
                    continue;
                }
                if p_min_x >= clip_min_x
                    && p_max_x <= clip_max_x
                    && p_min_y >= clip_min_y
                    && p_max_y <= clip_max_y
                {
                    result.push(polygon.clone());
                    continue;
                }
                let mut p = polygon.clone();
                let n = clip.len();
                for i in 0..n {
                    let a = clip[i];
                    let b = clip[if i + 1 < n { i + 1 } else { 0 }];
                    clipping.clip(&mut p, a, b, true);
                    if p.is_empty() {
                        break;
                    }
                }
                if !p.is_empty() {
                    result.push(p);
                }
            }
        }
    }
    result
}

fn rectangle(min: Vec2, max: Vec2) -> Polygon {
    vec![
        [min.x.into(), min.y.into()],
        [max.x.into(), min.y.into()],
        [max.x.into(), max.y.into()],
        [min.x.into(), max.y.into()],
    ]
}
fn edges(p: &[Point]) -> impl Iterator<Item = (Point, Point)> + '_ {
    p.iter()
        .copied()
        .zip(p.iter().copied().cycle().skip(1))
        .take(p.len())
}
#[inline(always)]
fn cross(a: Point, b: Point, p: Point) -> f64 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}
#[inline]
fn area(p: &[Point]) -> f64 {
    let n = p.len();
    if n < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..n {
        let a = p[i];
        let b = p[if i + 1 < n { i + 1 } else { 0 }];
        sum += a[0] * b[1] - a[1] * b[0];
    }
    sum.abs() * 0.5
}
// Scratch belongs to a single preview, never terrain state. Keep the same
// half-plane arithmetic, vertex order and degenerate-polygon handling while
// reusing intermediate storage between edges, tiles and alternative edits.
#[derive(Default)]
struct PolygonScratch {
    clipped: Polygon,
    outside: Polygon,
}

impl PolygonScratch {
    #[inline]
    fn clip(&mut self, p: &mut Polygon, a: Point, b: Point, inside: bool) {
        half_plane_into(p, a, b, inside, &mut self.clipped);
        std::mem::swap(p, &mut self.clipped);
    }

    fn subtract_into(&mut self, mut subject: Polygon, clip: &Polygon, outside: &mut Vec<Polygon>) {
        let n = clip.len();
        for i in 0..n {
            let a = clip[i];
            let b = clip[if i + 1 < n { i + 1 } else { 0 }];
            half_plane_into(&subject, a, b, false, &mut self.outside);
            if !self.outside.is_empty() {
                outside.push(std::mem::take(&mut self.outside));
            }
            self.clip(&mut subject, a, b, true);
            if subject.is_empty() {
                break;
            }
        }
    }
}

#[inline]
fn half_plane_into(p: &[Point], a: Point, b: Point, inside: bool, out: &mut Polygon) {
    out.clear();
    let n = p.len();
    if n == 0 {
        return;
    }
    let sign = if inside { 1.0 } else { -1.0 };
    for i in 0..n {
        let start = p[i];
        let end = p[if i + 1 < n { i + 1 } else { 0 }];
        let ds = cross(a, b, start) * sign;
        let de = cross(a, b, end) * sign;
        if ds >= 0.0 {
            out.push(start);
        }
        if (ds >= 0.0) != (de >= 0.0) {
            let t = ds / (ds - de);
            out.push([
                start[0] + t * (end[0] - start[0]),
                start[1] + t * (end[1] - start[1]),
            ]);
        }
    }
    out.dedup();
    if out.first() == out.last() {
        out.pop();
    }
    if out.len() < 3 {
        out.clear();
    }
}

#[cfg(test)]
mod tests;
