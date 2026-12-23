//! Deterministic, edge-connected components. Splitting transfers cells; it does
//! not destroy material or award any recovery.

use super::*;

#[derive(Debug, Clone, PartialEq)]
pub struct DetachedTerrain {
    pub terrain: Terrain,
    /// Origin of the cropped field in the original field's local coordinates.
    pub parent_offset: Vec2,
}

struct ComponentMeta {
    count: usize,
    bounds: CellBounds,
}

fn scan_components<T: Copy + Eq>(
    cells: &[Cell],
    w: usize,
    h: usize,
    zero: T,
    from_id: fn(usize) -> T,
) -> (Vec<T>, Vec<ComponentMeta>, usize) {
    let mut labels = vec![zero; cells.len()];
    let mut components: Vec<ComponentMeta> = Vec::new();
    let mut spans: Vec<(u32, u32, u32)> = Vec::new();
    let mut largest = 0usize;

    for y in 0..h {
        let row_start = y * w;
        let mut x = 0usize;
        while x < w {
            if labels[row_start + x] != zero || cells[row_start + x].material == MaterialId::VOID {
                x += 1;
                continue;
            }
            let id = from_id(components.len() + 1);
            let x0 = x;
            let mut x1 = x + 1;
            while x1 < w
                && labels[row_start + x1] == zero
                && cells[row_start + x1].material != MaterialId::VOID
            {
                x1 += 1;
            }
            labels[row_start + x0..row_start + x1].fill(id);
            let mut count = x1 - x0;
            let mut min_x = x0;
            let mut max_x = x1 - 1;
            let mut min_y = y;
            let mut max_y = y;

            spans.clear();
            spans.push((y as u32, x0 as u32, x1 as u32));
            while let Some((sy, sx0, sx1)) = spans.pop() {
                let sy = sy as usize;
                let sx0 = sx0 as usize;
                let sx1 = sx1 as usize;
                let mut scan_row = |ny: usize| {
                    let nrow = ny * w;
                    let mut cx = sx0;
                    while cx < sx1 {
                        if labels[nrow + cx] != zero
                            || cells[nrow + cx].material == MaterialId::VOID
                        {
                            cx += 1;
                            continue;
                        }
                        let mut lx = cx;
                        while lx > 0
                            && labels[nrow + lx - 1] == zero
                            && cells[nrow + lx - 1].material != MaterialId::VOID
                        {
                            lx -= 1;
                        }
                        let mut rx = cx + 1;
                        while rx < w
                            && labels[nrow + rx] == zero
                            && cells[nrow + rx].material != MaterialId::VOID
                        {
                            rx += 1;
                        }
                        labels[nrow + lx..nrow + rx].fill(id);
                        count += rx - lx;
                        min_x = min_x.min(lx);
                        max_x = max_x.max(rx - 1);
                        min_y = min_y.min(ny);
                        max_y = max_y.max(ny);
                        spans.push((ny as u32, lx as u32, rx as u32));
                        cx = rx;
                    }
                };
                if sy > 0 {
                    scan_row(sy - 1);
                }
                if sy + 1 < h {
                    scan_row(sy + 1);
                }
            }

            if components.is_empty() || count > components[largest].count {
                largest = components.len();
            }
            components.push(ComponentMeta {
                count,
                bounds: CellBounds {
                    min: CellCoord::new(min_x as i32, min_y as i32),
                    max: CellCoord::new(max_x as i32, max_y as i32),
                },
            });
            x = x1;
        }
    }
    (labels, components, largest)
}

fn collect_and_detach<T: Copy + Eq>(
    terrain: &mut Terrain,
    labels: &[T],
    components: &[ComponentMeta],
    largest: usize,
    from_id: fn(usize) -> T,
) -> Result<Vec<DetachedTerrain>, TerrainError> {
    if components.len() <= 1 {
        return Ok(Vec::new());
    }
    if terrain.revision == u64::MAX {
        return Err(TerrainError("terrain revision exhausted"));
    }
    let w = terrain.width as usize;
    let mut detached_indices: Vec<Vec<u32>> = Vec::with_capacity(components.len() - 1);
    let mut fragments = Vec::with_capacity(components.len() - 1);
    // Build and validate every destination before mutating the source.
    for (index, component) in components.iter().enumerate() {
        if index == largest {
            continue;
        }
        let target = from_id(index + 1);
        let mut indices = Vec::with_capacity(component.count);
        for y in component.bounds.min.y as usize..=component.bounds.max.y as usize {
            let row = y * w;
            for x in component.bounds.min.x as usize..=component.bounds.max.x as usize {
                let cell_idx = row + x;
                if labels[cell_idx] == target {
                    indices.push(cell_idx as u32);
                }
            }
        }
        fragments.push(terrain.copy_region_cells(&indices, component.bounds)?);
        detached_indices.push(indices);
    }
    terrain.revision += 1;
    let columns = terrain.width.div_ceil(CHUNK_SIZE);
    for indices in &detached_indices {
        for &index in indices {
            terrain.cells[index as usize] = Cell::VOID;
            if let Some(distances) = &mut terrain.distances {
                distances[index as usize] = -distances[index as usize].abs();
            }
            let chunk = (index / terrain.width / CHUNK_SIZE) * columns
                + (index % terrain.width / CHUNK_SIZE);
            terrain.chunk_revisions[chunk as usize] = terrain.revision;
        }
    }
    Ok(fragments)
}

impl Terrain {
    /// Keep the largest edge-connected component in this field and transfer all
    /// others into tightly cropped fields. Corner contact alone does not connect
    /// cells. Ties and fragment order use each component's first row-major cell.
    ///
    /// The retained field's dimensions and coordinates stay unchanged. New fields
    /// start at revision zero and preserve every cell's material and durability.
    /// Only transferred cells dirty the retained field. An empty or connected
    /// field is a no-op. Call after actual removals, not after durability changes.
    pub fn detach_disconnected(&mut self) -> Result<Vec<DetachedTerrain>, TerrainError> {
        let w = self.width as usize;
        let h = self.height as usize;
        // On a 4-connected grid of N cells, at most ceil(N / 2) components can exist,
        // so `u16` labels suffice whenever `N <= 131_068` (halving working-set memory).
        if self.cells.len() <= 131_068 {
            let (labels, components, largest) =
                scan_components(&self.cells, w, h, 0u16, |id| id as u16);
            collect_and_detach(self, &labels, &components, largest, |id| id as u16)
        } else {
            let (labels, components, largest) =
                scan_components(&self.cells, w, h, 0u32, |id| id as u32);
            collect_and_detach(self, &labels, &components, largest, |id| id as u32)
        }
    }
}

#[cfg(test)]
mod tests;
