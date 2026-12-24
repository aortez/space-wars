//! Filled marching squares with variable edge crossings. Diagonal-only material
//! stays disconnected. Convex regions are partitioned by nearest solid sample,
//! retaining a real source cell for drawing, contacts, mining and attachments.
use super::*;

#[derive(Clone, Copy)]
struct StackRegion {
    vertices: [Vec2; 6],
    nv: usize,
    owners: [CellCoord; 4],
    no: usize,
}

impl Default for StackRegion {
    fn default() -> Self {
        Self {
            vertices: [Vec2::ZERO; 6],
            nv: 0,
            owners: [CellCoord::new(0, 0); 4],
            no: 0,
        }
    }
}

fn crossing(t: &Terrain, mut a: CellCoord, mut b: CellCoord) -> Vec2 {
    if (a.y, a.x) > (b.y, b.x) {
        std::mem::swap(&mut a, &mut b);
    }
    let da = t.distance(a);
    let fraction = da / (da - t.distance(b));
    t.cell_center(a) + (t.cell_center(b) - t.cell_center(a)) * fraction
}

fn regions_stack(t: &Terrain, base: CellCoord) -> ([StackRegion; 2], usize) {
    let cells = [
        base,
        offset(base, 1, 0),
        offset(base, 1, 1),
        offset(base, 0, 1),
    ];
    let in_bounds = base.x >= 0
        && base.y >= 0
        && (base.x as u32) + 1 < t.width
        && (base.y as u32) + 1 < t.height;
    let mask = if in_bounds {
        let w = t.width as usize;
        let i00 = base.y as usize * w + base.x as usize;
        let raw = &t.cells;
        u8::from(raw[i00].material != MaterialId::VOID)
            | (u8::from(raw[i00 + 1].material != MaterialId::VOID) << 1)
            | (u8::from(raw[i00 + w + 1].material != MaterialId::VOID) << 2)
            | (u8::from(raw[i00 + w].material != MaterialId::VOID) << 3)
    } else {
        cells
            .iter()
            .enumerate()
            .fold(0, |m, (i, &c)| m | (u8::from(solid(t, c)) << i))
    };
    let mut out = [StackRegion::default(); 2];
    if mask == 0 {
        return (out, 0);
    }
    if mask == 5 || mask == 10 {
        let mut count = 0usize;
        for i in 0..4 {
            if mask & (1 << i) != 0 {
                let mut reg = StackRegion::default();
                reg.vertices[0] = t.cell_center(cells[i]);
                reg.vertices[1] = crossing(t, cells[i], cells[(i + 1) % 4]);
                reg.vertices[2] = crossing(t, cells[(i + 3) % 4], cells[i]);
                reg.nv = 3;
                reg.owners[0] = cells[i];
                reg.no = 1;
                out[count] = reg;
                count += 1;
            }
        }
        return (out, count);
    }
    let mut reg = StackRegion::default();
    for i in 0..4 {
        let next = (i + 1) % 4;
        let inside = mask & (1 << i) != 0;
        if inside {
            reg.vertices[reg.nv] = t.cell_center(cells[i]);
            reg.nv += 1;
            reg.owners[reg.no] = cells[i];
            reg.no += 1;
        }
        if inside != (mask & (1 << next) != 0) {
            reg.vertices[reg.nv] = crossing(t, cells[i], cells[next]);
            reg.nv += 1;
        }
    }
    out[0] = reg;
    (out, 1)
}

fn nearest_half_stack(
    vertices: &[Vec2],
    owner: Vec2,
    other: Vec2,
    out: &mut [Vec2; 12],
) -> usize {
    let middle = (owner + other) * 0.5;
    let normal = other - owner;
    let n = vertices.len();
    let mut len = 0usize;
    for i in 0..n {
        let a = vertices[i];
        let b = vertices[if i + 1 < n { i + 1 } else { 0 }];
        let da = (a - middle).dot(normal);
        let db = (b - middle).dot(normal);
        if da <= 0.0 {
            if len == 0 || out[len - 1] != a {
                out[len] = a;
                len += 1;
            }
        }
        if (da <= 0.0) != (db <= 0.0) {
            let pt = a + (b - a) * (da / (da - db));
            if len == 0 || out[len - 1] != pt {
                out[len] = pt;
                len += 1;
            }
        }
    }
    if len > 1 && out[0] == out[len - 1] {
        len -= 1;
    }
    len
}

pub(crate) fn visit_owned_polygons(t: &Terrain, owner: CellCoord, mut visit: impl FnMut(&[Vec2])) {
    if !solid(t, owner) {
        return;
    }
    let owner_center = t.cell_center(owner);
    let mut buf_a = [Vec2::ZERO; 12];
    let mut buf_b = [Vec2::ZERO; 12];
    for (dx, dy) in [(-1, -1), (0, -1), (0, 0), (-1, 0)] {
        let (regs, n_regs) = regions_stack(t, offset(owner, dx, dy));
        for region in &regs[..n_regs] {
            if !region.owners[..region.no].contains(&owner) {
                continue;
            }
            let mut nv = region.nv;
            buf_a[..nv].copy_from_slice(&region.vertices[..nv]);
            for &other in &region.owners[..region.no] {
                if other != owner {
                    nv = nearest_half_stack(
                        &buf_a[..nv],
                        owner_center,
                        t.cell_center(other),
                        &mut buf_b,
                    );
                    std::mem::swap(&mut buf_a, &mut buf_b);
                }
            }
            visit(&buf_a[..nv]);
        }
    }
}

pub(crate) fn owned_polygons(t: &Terrain, owner: CellCoord) -> Vec<SolidPolygon> {
    let Some(cell) = t.cell(owner).filter(|c| c.material != MaterialId::VOID) else {
        return Vec::new();
    };
    let material = cell.material;
    let mut polygons = Vec::new();
    visit_owned_polygons(t, owner, |verts| {
        polygons.push(SolidPolygon {
            vertices: verts.to_vec(),
            source: owner,
            material,
            owns_cell: polygons.is_empty(),
        });
    });
    polygons
}

pub(crate) fn chunk(t: &Terrain, id: ChunkId) -> (Vec<SolidRect>, Vec<SolidPolygon>) {
    let bounds = t.chunk_bounds(id).expect("valid chunk");
    let cw = (bounds.max.x - bounds.min.x + 1) as usize;
    let ch = (bounds.max.y - bounds.min.y + 1) as usize;
    const PAD_SIDE: usize = CHUNK_SIZE as usize + 2;
    let mut solid_pad = [false; PAD_SIDE * PAD_SIDE];
    let w = t.width as i32;
    let h = t.height as i32;
    for dy in 0..(ch + 2) {
        let gy = bounds.min.y - 1 + dy as i32;
        if gy < 0 || gy >= h {
            continue;
        }
        let row_src = gy as usize * t.width as usize;
        let row_dst = dy * PAD_SIDE;
        for dx in 0..(cw + 2) {
            let gx = bounds.min.x - 1 + dx as i32;
            if gx >= 0 && gx < w {
                solid_pad[row_dst + dx] = t.cells[row_src + gx as usize].material != MaterialId::VOID;
            }
        }
    }
    let mut row_all3 = [false; PAD_SIDE * CHUNK_SIZE as usize];
    for dy in 0..(ch + 2) {
        let srow = dy * PAD_SIDE;
        let drow = dy * CHUNK_SIZE as usize;
        for lx in 0..cw {
            row_all3[drow + lx] =
                solid_pad[srow + lx] && solid_pad[srow + lx + 1] && solid_pad[srow + lx + 2];
        }
    }
    let mut is_interior = [false; (CHUNK_SIZE * CHUNK_SIZE) as usize];
    for ly in 0..ch {
        let r0 = ly * CHUNK_SIZE as usize;
        let r1 = (ly + 1) * CHUNK_SIZE as usize;
        let r2 = (ly + 2) * CHUNK_SIZE as usize;
        for lx in 0..cw {
            is_interior[r0 + lx] =
                row_all3[r0 + lx] && row_all3[r1 + lx] && row_all3[r2 + lx];
        }
    }
    let min_x = bounds.min.x;
    let min_y = bounds.min.y;
    let rectangles = rectangles_matching(t, id, |c| {
        is_interior[((c.y - min_y) as u32 * CHUNK_SIZE + (c.x - min_x) as u32) as usize]
    });
    let mut polygons = Vec::new();
    for ly in 0..ch {
        let y = min_y + ly as i32;
        let srow = (ly + 1) * PAD_SIDE + 1;
        let irow = ly * CHUNK_SIZE as usize;
        for lx in 0..cw {
            if solid_pad[srow + lx] && !is_interior[irow + lx] {
                let owner = CellCoord::new(min_x + lx as i32, y);
                let material = t.cells[y as usize * t.width as usize + owner.x as usize].material;
                let mut first = true;
                visit_owned_polygons(t, owner, |verts| {
                    polygons.push(SolidPolygon {
                        vertices: verts.to_vec(),
                        source: owner,
                        material,
                        owns_cell: first,
                    });
                    first = false;
                });
            }
        }
    }
    (rectangles, polygons)
}

pub(crate) fn source_cell(t: &Terrain, p: Vec2) -> Option<CellCoord> {
    let base = t.local_to_cell(p - Vec2::new(0.5, 0.5) * t.cell_size())?;
    let cells = [
        base,
        offset(base, 1, 0),
        offset(base, 1, 1),
        offset(base, 0, 1),
    ];
    let in_bounds = base.x >= 0
        && base.y >= 0
        && (base.x as u32) + 1 < t.width
        && (base.y as u32) + 1 < t.height;
    let mask = if in_bounds {
        let w = t.width as usize;
        let i00 = base.y as usize * w + base.x as usize;
        let raw = &t.cells;
        u8::from(raw[i00].material != MaterialId::VOID)
            | (u8::from(raw[i00 + 1].material != MaterialId::VOID) << 1)
            | (u8::from(raw[i00 + w + 1].material != MaterialId::VOID) << 2)
            | (u8::from(raw[i00 + w].material != MaterialId::VOID) << 3)
    } else {
        let mut m = 0u8;
        for (i, &c) in cells.iter().enumerate() {
            m |= u8::from(solid(t, c)) << i;
        }
        m
    };
    if mask == 0 {
        return None;
    }
    if mask == 15 {
        let centers = [
            t.cell_center(cells[0]),
            t.cell_center(cells[1]),
            t.cell_center(cells[2]),
            t.cell_center(cells[3]),
        ];
        if (p.x >= centers[0].x
            && p.x <= centers[1].x
            && p.y >= centers[0].y
            && p.y <= centers[3].y)
            || contains(&centers, p)
        {
            return (0..4)
                .min_by(|&a, &b| {
                    (p - centers[a])
                        .length_squared()
                        .total_cmp(&(p - centers[b]).length_squared())
                })
                .map(|i| cells[i]);
        }
        return None;
    }
    if mask == 5 || mask == 10 {
        for i in 0..4 {
            if mask & (1 << i) == 0 {
                continue;
            }
            let verts = [
                t.cell_center(cells[i]),
                crossing(t, cells[i], cells[(i + 1) % 4]),
                crossing(t, cells[(i + 3) % 4], cells[i]),
            ];
            if contains(&verts, p) {
                return Some(cells[i]);
            }
        }
        return None;
    }
    let mut verts = [Vec2::ZERO; 6];
    let mut nv = 0usize;
    let mut owners = [base; 4];
    let mut no = 0usize;
    let mut cut_start = Vec2::ZERO;
    let mut cut_end = Vec2::ZERO;
    let mut cuts = 0usize;
    let centers = [
        t.cell_center(cells[0]),
        t.cell_center(cells[1]),
        t.cell_center(cells[2]),
        t.cell_center(cells[3]),
    ];
    let p_in_square =
        p.x >= centers[0].x && p.x <= centers[1].x && p.y >= centers[0].y && p.y <= centers[3].y;
    for i in 0..4 {
        let next = (i + 1) % 4;
        let inside = mask & (1 << i) != 0;
        if inside {
            verts[nv] = centers[i];
            nv += 1;
            owners[no] = cells[i];
            no += 1;
        }
        let next_inside = mask & (1 << next) != 0;
        if inside != next_inside {
            let cr = crossing(t, cells[i], cells[next]);
            verts[nv] = cr;
            nv += 1;
            if inside {
                cut_start = cr;
            } else {
                cut_end = cr;
            }
            cuts += 1;
        }
    }
    let inside_poly = if p_in_square && cuts == 2 {
        let edge = cut_end - cut_start;
        cross(edge, p - cut_start) >= -edge.length_squared() * 1.0e-6
    } else {
        contains(&verts[..nv], p)
    };
    if inside_poly {
        return owners[..no].iter().copied().min_by(|&a, &b| {
            (p - t.cell_center(a))
                .length_squared()
                .total_cmp(&(p - t.cell_center(b)).length_squared())
        });
    }
    None
}

#[cfg(test)]
mod tests;
