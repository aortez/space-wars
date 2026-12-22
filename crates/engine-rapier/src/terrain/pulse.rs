//! Short elastic response of the field at a real contact. A half-metre cell
//! weighs 0.25 t in the terrain solver. Match that mass with a slice of rock.
use super::{Terrain, Vec2, fines as dust};
use engine_material::ROCK;
use engine_terrain::{Brush, CellCoord, EditMode, MaterialId, TerrainEdit};

/// One unit of intact reference rock strength, in damage points.
pub const HARDNESS: u8 = 100;

pub const DEPTH: f32 = 1. / ROCK.density;
// A quarter cell per integration step. In the time followed here a
// longitudinal wave travels 7 m. A guard ring keeps the window edge away
// from the wave front. The patch only lives for this impact.
const SIDE: usize = 37;
// A 12 m transit at 0.5 m per cell, plus a six-cell guard ring.
const LONG_SIDE: usize = 61;
const LONG_STEPS: usize = 96;
const INTERVAL: usize = 4;
const _: () = assert!(LONG_STEPS.is_multiple_of(INTERVAL));
// A friable interface. Compression still needs rock's elastic limit.
// Once open, separating it is cheaper than pulverizing the rock within.
const BED_STRENGTH: f32 = 0.05;
const BED_TOUGHNESS: f32 = 0.012;
const STEPS: usize = 56;
const COURANT: f32 = 0.25;

struct Node {
    cell: CellCoord,
    durability: u8,
    peak: Vec2,
    strain_sq: f32,
    opening_sq: f32,
    bed: bool,
}

/// An impact in the local coordinates of one field. Work is the share
/// assigned to this face, in kJ.
#[derive(Clone, Copy, Debug)]
pub struct Source {
    pub entry: CellCoord,
    pub normal: Vec2,
    pub work: f32,
}

impl Source {
    fn expansion(self, at: CellCoord) -> Vec2 {
        let x = at.x - self.entry.x;
        let y = at.y - self.entry.y;
        if x.abs() + y.abs() <= 1 {
            (Vec2::new(x as f32, y as f32) + self.normal * 0.5).normalized()
        } else {
            Vec2::ZERO
        }
    }
}

pub struct Response {
    pub edits: Vec<TerrainEdit>,
    pub kicks: Vec<Kick>,
    pub fracture: f32,
    pub limited: usize,
}

/// One source cell and its motion in the frame of the struck field.
pub struct Kick {
    pub edit: usize,
    pub cell: CellCoord,
    pub velocity: Vec2,
    excess: f32,
    pub fine: bool,
}

pub fn solve(
    field: &Terrain,
    entry: CellCoord,
    normal: Vec2,
    work: f32,
    fine_room: Option<usize>,
    lifts: &mut [dust::Lift],
) -> Response {
    solve_traced(field, entry, normal, work, fine_room, lifts, |_, _| {})
}

pub fn solve_traced(
    field: &Terrain,
    entry: CellCoord,
    normal: Vec2,
    work: f32,
    fine_room: Option<usize>,
    lifts: &mut [dust::Lift],
    record: impl FnMut(CellCoord, f32),
) -> Response {
    run::<SIDE>(
        field,
        Source {
            entry,
            normal,
            work,
        },
        None,
        fine_room,
        lifts,
        record,
        None,
    )
}

mod wave;
pub use wave::{Sample, Wave};

fn run<const SIDE: usize>(
    field: &Terrain,
    first: Source,
    second: Option<Source>,
    fine_room: Option<usize>,
    lifts: &mut [dust::Lift],
    mut record: impl FnMut(CellCoord, f32),
    mut wave: Option<&mut Wave>,
) -> Response {
    use wide::f32x4 as Four;

    // Padded regular grid: columns 1..=SIDE, rows 1..=SIDE, with a 1-cell zero
    // border on all sides and a 4-lane-aligned row stride so 4-wide SIMD loads
    // at x-1, x, and x+1 never cross bounds.
    const STRIDE: usize = 68;
    debug_assert!(SIDE + 4 <= STRIDE);

    let extended = wave.is_some();
    let steps = if extended { LONG_STEPS } else { STEPS };
    let radius = (SIDE / 2) as i32;
    let entry = second.map_or(first.entry, |b| {
        CellCoord::new(
            (first.entry.x + b.entry.x) / 2,
            (first.entry.y + b.entry.y) / 2,
        )
    });
    let width = field.cell_size();
    let mass = width * width;
    let x_range = (-radius).max(-entry.x)..=(radius).min(field.width() as i32 - 1 - entry.x);
    let y_range = (-radius).max(-entry.y)..=(radius).min(field.height() as i32 - 1 - entry.y);
    let cells_cap = x_range.clone().count() * y_range.clone().count();
    let mut nodes = Vec::with_capacity(cells_cap);

    let grid_len = (SIDE + 2) * STRIDE;
    let mut solid = vec![false; grid_len];
    let mut ox = vec![0.0_f32; grid_len];
    let mut oy = vec![0.0_f32; grid_len];
    let mut vx = vec![0.0_f32; grid_len];
    let mut vy = vec![0.0_f32; grid_len];
    let mut ix = vec![0.0_f32; grid_len];
    let mut iy = vec![0.0_f32; grid_len];
    let mut peak_x = vec![0.0_f32; grid_len];
    let mut peak_y = vec![0.0_f32; grid_len];
    let mut strain_sq = vec![0.0_f32; grid_len];
    let mut opening_sq = vec![0.0_f32; grid_len];
    let mut signed_peak = vec![0.0_f32; grid_len];
    let mut mask_h = vec![0.0_f32; grid_len];
    let mut mask_v = vec![0.0_f32; grid_len];
    let mut mask_d = vec![0.0_f32; grid_len];

    // Remember grid slot per occupied node in exact original scan order, plus
    // occupied bounds per row so empty sky above a surface is skipped.
    let mut node_slots = Vec::with_capacity(cells_cap);
    let mut row_min_x = [SIDE + 1; STRIDE];
    let mut row_max_x = [0usize; STRIDE];
    let mut min_occ_y = SIDE + 1;
    let mut max_occ_y = 0usize;
    let mut weight = 0.0_f32;
    for y in -radius..=radius {
        if !y_range.contains(&y) {
            continue;
        }
        let gy = (y + radius) as usize + 1;
        for x in x_range.clone() {
            let at = CellCoord::new(entry.x + x, entry.y + y);
            let Some(cell) = field.cell(at).filter(|c| c.material != MaterialId::VOID) else {
                continue;
            };
            let gx = (x + radius) as usize + 1;
            let slot = gy * STRIDE + gx;
            solid[slot] = true;
            row_min_x[gy] = row_min_x[gy].min(gx);
            row_max_x[gy] = row_max_x[gy].max(gx);
            min_occ_y = min_occ_y.min(gy);
            max_occ_y = max_occ_y.max(gy);
            if solid[slot - 1] {
                mask_h[slot] = 1.0;
            }
            if solid[slot - STRIDE] {
                mask_v[slot] = 1.0;
            }
            if solid[slot - 1] && solid[slot - STRIDE] && solid[slot - STRIDE - 1] {
                mask_d[slot] = 1.0;
            }
            let velocity = first.expansion(at);
            weight += velocity.length_squared();
            vx[slot] = velocity.x;
            vy[slot] = velocity.y;
            node_slots.push(slot);
            nodes.push(Node {
                cell: at,
                durability: cell.durability,
                peak: Vec2::ZERO,
                strain_sq: 0.,
                opening_sq: 0.,
                bed: wave.as_ref().is_some_and(|w| w.bed == cell.material),
            });
        }
    }

    // Follow the actual supporting cells. Only the outward half of
    // their motion can launch dirt resting on the surface.
    let mut supports: Vec<_> = lifts
        .iter_mut()
        .filter_map(|lift| {
            let x = lift.cell.x - entry.x + radius;
            let y = lift.cell.y - entry.y + radius;
            if !(0..SIDE as i32).contains(&x) || !(0..SIDE as i32).contains(&y) {
                return None;
            }
            let slot = (y as usize + 1) * STRIDE + (x as usize + 1);
            solid[slot].then_some((slot, lift))
        })
        .collect();

    let speed = (2. * first.work / (mass * weight)).sqrt();
    let mut work = first.work;
    if let Some(other) = second {
        let weight: f32 = nodes
            .iter()
            .map(|n| other.expansion(n.cell).length_squared())
            .sum();
        let speed_b = (2. * other.work / (mass * weight)).sqrt();
        let mut energy = 0.;
        for (n, &slot) in nodes.iter_mut().zip(&node_slots) {
            let v = Vec2::new(vx[slot], vy[slot]) * speed + other.expansion(n.cell) * speed_b;
            vx[slot] = v.x;
            vy[slot] = v.y;
            energy += 0.5 * mass * v.length_squared();
        }
        work += other.work;
        let scale = if energy > work {
            (work / energy).sqrt()
        } else {
            1.
        };
        work = work.min(energy);
        for &slot in &node_slots {
            vx[slot] *= scale;
            vy[slot] *= scale;
        }
    } else {
        for &slot in &node_slots {
            vx[slot] *= speed;
            vy[slot] *= speed;
        }
    }
    for &slot in &node_slots {
        peak_x[slot] = vx[slot];
        peak_y[slot] = vy[slot];
    }

    let loss = -(1. - ROCK.damping).ln() / std::f32::consts::TAU;
    let mut reach_y = second.map_or(0, |b| {
        first.entry.y.abs_diff(b.entry.y).div_ceil(2) as usize
    });
    let mut reach_x = second.map_or(0, |b| {
        first.entry.x.abs_diff(b.entry.x).div_ceil(2) as usize
    });
    for (_, lift) in &supports {
        reach_y = reach_y.max(lift.cell.y.abs_diff(entry.y) as usize);
        reach_x = reach_x.max(lift.cell.x.abs_diff(entry.x) as usize);
    }

    #[inline(always)]
    fn load4(buf: &[f32], idx: usize) -> Four {
        let arr: [f32; 4] = buf[idx..idx + 4].try_into().unwrap();
        Four::from(arr)
    }
    #[inline(always)]
    fn store4(buf: &mut [f32], idx: usize, v: Four) {
        buf[idx..idx + 4].copy_from_slice(&v.to_array());
    }

    let v_courant = Four::splat(COURANT);
    let v_loss = Four::splat(loss);
    let v_k_ortho = Four::splat(2.0 / 3.0);
    let v_k_diag = Four::splat(1.0 / 3.0);
    let v_u = Four::splat(std::f32::consts::FRAC_1_SQRT_2);
    let v_neg_u = Four::splat(-std::f32::consts::FRAC_1_SQRT_2);
    let v_one_five = Four::splat(1.5);
    let v_zero = Four::ZERO;

    // Per-row scratch buffers for exact-order 4-wide SIMD bond evaluation.
    let mut h_imp = [0.0_f32; STRIDE];
    let mut h_str = [0.0_f32; STRIDE];
    let mut h_sgn = [0.0_f32; STRIDE];
    let mut v_imp = [0.0_f32; STRIDE];
    let mut v_str = [0.0_f32; STRIDE];
    let mut v_sgn = [0.0_f32; STRIDE];
    let mut d1_ix = [0.0_f32; STRIDE];
    let mut d1_iy = [0.0_f32; STRIDE];
    let mut d1_str = [0.0_f32; STRIDE];
    let mut d1_sgn = [0.0_f32; STRIDE];
    let mut d2_ix = [0.0_f32; STRIDE];
    let mut d2_iy = [0.0_f32; STRIDE];
    let mut d2_str = [0.0_f32; STRIDE];
    let mut d2_sgn = [0.0_f32; STRIDE];

    let center = SIDE / 2 + 1;

    for step in 0..steps {
        for (slot, lift) in &mut supports {
            let mut vel = Vec2::new(vx[*slot], vy[*slot]);
            lift.press(&mut vel, mass);
            vx[*slot] = vel.x;
            vy[*slot] = vel.y;
        }

        // Exact advancing bounding box intersected with occupied terrain rows.
        let span_y = reach_y + 1 + step;
        let span_x = reach_x + 1 + step;
        let y_lo = center.saturating_sub(span_y).max(min_occ_y);
        let y_hi = (center + span_y + 1).min(max_occ_y);
        if y_lo > y_hi {
            if (step + 1).is_multiple_of(INTERVAL)
                && let Some(w) = wave.as_mut()
            {
                w.frames.push(vec![]);
            }
            continue;
        }
        let x_lo = center.saturating_sub(span_x).max(1);
        let x_hi = (center + span_x + 1).min(SIDE);
        let x_simd_start = x_lo.saturating_sub(1).max(1);
        let x_simd_end = (x_hi + 1).min(SIDE);
        let row_y_lo = y_lo.saturating_sub(1).max(min_occ_y);

        // Drift offsets and clear impulses inside occupied cells of the active window.
        for gy in row_y_lo..=y_hi {
            if row_max_x[gy] == 0 {
                continue;
            }
            let r_lo = x_simd_start.max(row_min_x[gy]);
            let r_hi = x_simd_end.min(row_max_x[gy]);
            if r_lo > r_hi {
                continue;
            }
            let base = gy * STRIDE;
            let mut gx = r_lo;
            while gx <= r_hi {
                let idx = base + gx;
                let nox = load4(&ox, idx) + load4(&vx, idx) * v_courant;
                let noy = load4(&oy, idx) + load4(&vy, idx) * v_courant;
                store4(&mut ox, idx, nox);
                store4(&mut oy, idx, noy);
                store4(&mut ix, idx, v_zero);
                store4(&mut iy, idx, v_zero);
                gx += 4;
            }
        }

        // Evaluate all four bond families per active row in 4-wide SIMD, then
        // scatter into row gy and gy-1 in the exact original scan order.
        for gy in y_lo..=y_hi {
            if row_max_x[gy] == 0 {
                continue;
            }
            let b_lo = x_simd_start.max(row_min_x[gy]);
            let b_hi = x_simd_end.min(row_max_x[gy]);
            if b_lo > b_hi {
                continue;
            }
            // Scattering updates gx-1 (via H(gx), D2(gx), D1(gx)) so include b_lo-1.
            let s_lo = b_lo.saturating_sub(1).max(1);
            let s_hi = b_hi;
            let base = gy * STRIDE;
            let below = (gy - 1) * STRIDE;

            // Zero sentinels just outside [b_lo..=b_hi] for gx and gx+1 reads.
            if s_lo < b_lo {
                h_imp[s_lo] = 0.0;
                h_str[s_lo] = 0.0;
                h_sgn[s_lo] = 0.0;
                v_imp[s_lo] = 0.0;
                v_str[s_lo] = 0.0;
                v_sgn[s_lo] = 0.0;
                d1_ix[s_lo] = 0.0;
                d1_iy[s_lo] = 0.0;
                d1_str[s_lo] = 0.0;
                d1_sgn[s_lo] = 0.0;
                d2_ix[s_lo] = 0.0;
                d2_iy[s_lo] = 0.0;
                d2_str[s_lo] = 0.0;
                d2_sgn[s_lo] = 0.0;
            }
            let sentinel = (b_hi + 4).min(STRIDE - 1);
            for gx in b_hi + 1..=sentinel {
                h_imp[gx] = 0.0;
                h_str[gx] = 0.0;
                h_sgn[gx] = 0.0;
                v_imp[gx] = 0.0;
                v_str[gx] = 0.0;
                v_sgn[gx] = 0.0;
                d1_ix[gx] = 0.0;
                d1_iy[gx] = 0.0;
                d1_str[gx] = 0.0;
                d1_sgn[gx] = 0.0;
                d2_ix[gx] = 0.0;
                d2_iy[gx] = 0.0;
                d2_str[gx] = 0.0;
                d2_sgn[gx] = 0.0;
            }

            let mut gx = b_lo;
            while gx <= b_hi {
                let cur = base + gx;
                let left = cur - 1;
                let down = below + gx;
                let dl = down - 1;

                let ox_c = load4(&ox, cur);
                let oy_c = load4(&oy, cur);
                let vx_c = load4(&vx, cur);
                let vy_c = load4(&vy, cur);
                let ox_l = load4(&ox, left);
                let oy_l = load4(&oy, left);
                let vx_l = load4(&vx, left);
                let vy_l = load4(&vy, left);
                let ox_d = load4(&ox, down);
                let oy_d = load4(&oy, down);
                let vx_d = load4(&vx, down);
                let vy_d = load4(&vy, down);
                let ox_dl = load4(&ox, dl);
                let oy_dl = load4(&oy, dl);
                let vx_dl = load4(&vx, dl);
                let vy_dl = load4(&vy, dl);

                // Horizontal bond: (left -> cur), axis = (1, 0), k = 2/3.
                let mh = load4(&mask_h, cur);
                let mh_on = mh.simd_gt(v_zero);
                let sh = ox_c - ox_l;
                let rh = vx_c - vx_l;
                let ih = mh_on.select(v_k_ortho * (sh + rh * v_loss) * v_courant, v_zero);
                let sth = mh_on.select(sh * sh * v_k_ortho * v_one_five, v_zero);
                let sgh = sh.simd_lt(v_zero).select(-sth, sth);
                store4(&mut h_imp, gx, ih);
                store4(&mut h_str, gx, sth);
                store4(&mut h_sgn, gx, sgh);

                // Vertical bond: (down -> cur), axis = (0, 1), k = 2/3.
                let mv = load4(&mask_v, cur);
                let mv_on = mv.simd_gt(v_zero);
                let sv = oy_c - oy_d;
                let rv = vy_c - vy_d;
                let iv = mv_on.select(v_k_ortho * (sv + rv * v_loss) * v_courant, v_zero);
                let stv = mv_on.select(sv * sv * v_k_ortho * v_one_five, v_zero);
                let sgv = sv.simd_lt(v_zero).select(-stv, stv);
                store4(&mut v_imp, gx, iv);
                store4(&mut v_str, gx, stv);
                store4(&mut v_sgn, gx, sgv);

                // Diagonal 1: (dl -> cur), axis = (+u, +u), k = 1/3.
                let md = load4(&mask_d, cur);
                let md_on = md.simd_gt(v_zero);
                let sd1 = (ox_c - ox_dl) * v_u + (oy_c - oy_dl) * v_u;
                let rd1 = (vx_c - vx_dl) * v_u + (vy_c - vy_dl) * v_u;
                let sc1 = v_k_diag * (sd1 + rd1 * v_loss) * v_courant;
                let id1x = md_on.select(v_u * sc1, v_zero);
                let std1 = md_on.select(sd1 * sd1 * v_k_diag * v_one_five, v_zero);
                let sgd1 = sd1.simd_lt(v_zero).select(-std1, std1);
                store4(&mut d1_ix, gx, id1x);
                store4(&mut d1_iy, gx, id1x);
                store4(&mut d1_str, gx, std1);
                store4(&mut d1_sgn, gx, sgd1);

                // Diagonal 2: (down -> left), axis = (-u, +u), k = 1/3.
                let sd2 = (ox_l - ox_d) * v_neg_u + (oy_l - oy_d) * v_u;
                let rd2 = (vx_l - vx_d) * v_neg_u + (vy_l - vy_d) * v_u;
                let sc2 = v_k_diag * (sd2 + rd2 * v_loss) * v_courant;
                let id2x = md_on.select(v_neg_u * sc2, v_zero);
                let id2y = md_on.select(v_u * sc2, v_zero);
                let std2 = md_on.select(sd2 * sd2 * v_k_diag * v_one_five, v_zero);
                let sgd2 = sd2.simd_lt(v_zero).select(-std2, std2);
                store4(&mut d2_ix, gx, id2x);
                store4(&mut d2_iy, gx, id2y);
                store4(&mut d2_str, gx, std2);
                store4(&mut d2_sgn, gx, sgd2);

                gx += 4;
            }

            // Apply row gy's contributions to row gy-1 (terms 6, 7, 8) and
            // row gy (terms 1..5) in exact original bond order.
            let mut gx = s_lo;
            while gx <= s_hi {
                let cur = base + gx;
                let down = below + gx;

                // Contributions to row gy-1: +V(gx), +D2(gx), +D1(gx+1).
                let mut ix_d = load4(&ix, down);
                let mut iy_d = load4(&iy, down);
                iy_d += load4(&v_imp, gx);
                ix_d += load4(&d2_ix, gx);
                iy_d += load4(&d2_iy, gx);
                ix_d += load4(&d1_ix, gx + 1);
                iy_d += load4(&d1_iy, gx + 1);
                store4(&mut ix, down, ix_d);
                store4(&mut iy, down, iy_d);

                // Contributions to row gy: -H(gx), -V(gx), -D1(gx), +H(gx+1), -D2(gx+1).
                let mut ix_c = load4(&ix, cur);
                let mut iy_c = load4(&iy, cur);
                ix_c -= load4(&h_imp, gx);
                iy_c -= load4(&v_imp, gx);
                ix_c -= load4(&d1_ix, gx);
                iy_c -= load4(&d1_iy, gx);
                ix_c += load4(&h_imp, gx + 1);
                ix_c -= load4(&d2_ix, gx + 1);
                iy_c -= load4(&d2_iy, gx + 1);
                store4(&mut ix, cur, ix_c);
                store4(&mut iy, cur, iy_c);

                if extended {
                    let mut op_d = load4(&opening_sq, down);
                    let mut sp_d = load4(&signed_peak, down);
                    for (st, sg) in [
                        (load4(&v_str, gx), load4(&v_sgn, gx)),
                        (load4(&d2_str, gx), load4(&d2_sgn, gx)),
                        (load4(&d1_str, gx + 1), load4(&d1_sgn, gx + 1)),
                    ] {
                        op_d = op_d.fast_max(sg);
                        sp_d = st.simd_gt(sp_d.abs()).select(sg, sp_d);
                    }
                    store4(&mut opening_sq, down, op_d);
                    store4(&mut signed_peak, down, sp_d);

                    let mut op_c = load4(&opening_sq, cur);
                    let mut sp_c = load4(&signed_peak, cur);
                    for (st, sg) in [
                        (load4(&h_str, gx), load4(&h_sgn, gx)),
                        (load4(&v_str, gx), load4(&v_sgn, gx)),
                        (load4(&d1_str, gx), load4(&d1_sgn, gx)),
                        (load4(&h_str, gx + 1), load4(&h_sgn, gx + 1)),
                        (load4(&d2_str, gx + 1), load4(&d2_sgn, gx + 1)),
                    ] {
                        op_c = op_c.fast_max(sg);
                        sp_c = st.simd_gt(sp_c.abs()).select(sg, sp_c);
                    }
                    store4(&mut opening_sq, cur, op_c);
                    store4(&mut signed_peak, cur, sp_c);
                } else {
                    let mut st_d = load4(&strain_sq, down);
                    st_d = st_d
                        .fast_max(load4(&v_str, gx))
                        .fast_max(load4(&d2_str, gx))
                        .fast_max(load4(&d1_str, gx + 1));
                    store4(&mut strain_sq, down, st_d);

                    let mut st_c = load4(&strain_sq, cur);
                    st_c = st_c
                        .fast_max(load4(&h_str, gx))
                        .fast_max(load4(&v_str, gx))
                        .fast_max(load4(&d1_str, gx))
                        .fast_max(load4(&h_str, gx + 1))
                        .fast_max(load4(&d2_str, gx + 1));
                    store4(&mut strain_sq, cur, st_c);
                }

                gx += 4;
            }
        }

        if (step + 1).is_multiple_of(INTERVAL)
            && let Some(w) = wave.as_mut()
        {
            let mut frame = vec![];
            for (node, &slot) in nodes.iter().zip(&node_slots) {
                let sp = signed_peak[slot];
                strain_sq[slot] = strain_sq[slot].max(sp.abs());
                let signed_work = 0.5 * mass * sp;
                if signed_work.abs() > 0.0001 {
                    frame.push(Sample {
                        cell: node.cell,
                        signed_work,
                        velocity: Vec2::new(vx[slot], vy[slot]),
                    });
                }
                signed_peak[slot] = 0.0;
            }
            w.frames.push(frame);
        }

        // Update velocities and peak velocities inside occupied cells of the active window.
        for gy in row_y_lo..=y_hi {
            if row_max_x[gy] == 0 {
                continue;
            }
            let r_lo = x_simd_start.max(row_min_x[gy]);
            let r_hi = x_simd_end.min(row_max_x[gy]);
            if r_lo > r_hi {
                continue;
            }
            let base = gy * STRIDE;
            let mut gx = r_lo;
            while gx <= r_hi {
                let idx = base + gx;
                let nvx = load4(&vx, idx) + load4(&ix, idx);
                let nvy = load4(&vy, idx) + load4(&iy, idx);
                store4(&mut vx, idx, nvx);
                store4(&mut vy, idx, nvy);
                let px = load4(&peak_x, idx);
                let py = load4(&peak_y, idx);
                let better = (nvx * nvx + nvy * nvy).simd_gt(px * px + py * py);
                store4(&mut peak_x, idx, better.select(nvx, px));
                store4(&mut peak_y, idx, better.select(nvy, py));
                gx += 4;
            }
        }
    }

    for (node, &slot) in nodes.iter_mut().zip(&node_slots) {
        node.peak = Vec2::new(peak_x[slot], peak_y[slot]);
        node.strain_sq = strain_sq[slot];
        node.opening_sq = opening_sq[slot];
    }

    let mut response = Response {
        edits: Vec::new(),
        kicks: Vec::new(),
        fracture: 0.,
        limited: 0,
    };
    // A packet exchanged momentum during the solve. Debit that delivery
    // once, before competing peaks can spend work on cuts and ejection.
    let lifted = lifts.iter().map(dust::Lift::energy).sum::<f32>();
    if lifted > work {
        let scale = (work / lifted).sqrt();
        for lift in lifts {
            lift.speed *= scale;
        }
        return response;
    }
    let work = work - lifted;
    let limit_sq = ROCK.strength.powi(2) / (ROCK.stiffness * ROCK.density);
    let cost = ROCK.toughness * width * width * DEPTH / f32::from(HARDNESS);
    // Stress below the elastic limit leaves no damage. Peaks occur at
    // different instants, so their sum can exceed the whole incoming budget.
    let price = |n: &Node| if n.bed { cost * BED_TOUGHNESS } else { cost };
    let load = |node: &Node| {
        let excess = (node.strain_sq - limit_sq).max(0.);
        0.5 * mass
            * if node.bed {
                excess.max(node.opening_sq - limit_sq * BED_STRENGTH.powi(2))
            } else {
                excess
            }
    };
    let demand = |node: &Node| load(node).min(price(node) * node.durability as f32);
    let total: f32 = nodes.iter().map(demand).sum();
    let fraction = if total > work { work / total } else { 1. };
    for node in nodes {
        record(node.cell, 0.5 * mass * node.strain_sq);
        let cost = price(&node);
        let spent = (demand(&node) * fraction / cost + 1e-5).floor() as u8;
        if spent == 0 {
            continue;
        }
        response.fracture += spent as f32 * cost;
        response.edits.push(TerrainEdit {
            brush: Brush::Circle {
                center: node.cell,
                radius: 0,
            },
            mode: EditMode::Damage(spent),
        });
        if spent >= node.durability {
            if node.bed {
                wave.as_mut().unwrap().failures.push(node.cell);
            }
            response.kicks.push(Kick {
                edit: response.edits.len() - 1,
                cell: node.cell,
                velocity: node.peak,
                excess: (load(&node) * fraction - spent as f32 * cost).max(0.),
                fine: false,
            });
        }
    }
    if let Some(room) = fine_room {
        response.subdivide(room, work, cost * f32::from(HARDNESS));
    }
    let kinetic: f32 = response
        .kicks
        .iter()
        .map(|k| 0.5 * mass * k.velocity.length_squared())
        .sum();
    if kinetic > 0. {
        // The peaks are not simultaneous. Cap their combined launch energy
        // at the unspent work surviving half a reference cycle.
        let recovered = (work - response.fracture).max(0.) * (1. - ROCK.damping).sqrt();
        let scale = (recovered / kinetic).min(1.).sqrt();
        for k in &mut response.kicks {
            k.velocity *= scale;
        }
    }
    response
}

impl Response {
    /// Split only when the local peak can pay for the extra fracture planes.
    /// A peak is a test for eligibility, never a second supply of energy.
    fn subdivide(&mut self, room: usize, work: f32, break_cost: f32) {
        let cost = (2 * (dust::DIVISIONS - 1)) as f32 * break_cost;
        let mut eligible: Vec<_> = self.kicks.iter_mut().filter(|k| k.excess >= cost).collect();
        // Prefer the most strained cells when the pool is nearly full.
        // The edit list itself must stay in terrain release order.
        eligible.sort_by(|a, b| b.excess.total_cmp(&a.excess));
        for (i, kick) in eligible.into_iter().enumerate() {
            if self.fracture + cost > work {
                break;
            }
            if i >= room {
                self.limited += 1;
                continue;
            }
            self.fracture += cost;
            kick.fine = true;
        }
    }
}

use super::{BodyMotion, GrainSeed, MaterialEdit, PhysicsWorld, PreparedRelease, TerrainGrain};
/// Preserve the source cells and their relative launch velocities across
/// the cut. The parent can disappear when its last cell is released.
pub struct Ejecta {
    coarse: Vec<Vec2>,
    fine: Vec<(GrainSeed, Vec2)>,
}
impl Response {
    pub fn prepare(&self, source: &Terrain) -> (PreparedRelease, Ejecta) {
        let fine: Vec<_> = self
            .kicks
            .iter()
            .filter(|k| k.fine)
            .map(|kick| {
                (
                    GrainSeed {
                        cell: source.cell(kick.cell).unwrap(),
                        cell_size: source.cell_size(),
                        parent_offset: source.cell_center(kick.cell),
                    },
                    kick.velocity,
                )
            })
            .collect();
        let mut edits: Vec<_> = self
            .edits
            .iter()
            .copied()
            .map(MaterialEdit::Release)
            .collect();
        // These cells transfer directly to the fine pool. The ordinary
        // loose pool must never create a second, full-size copy.
        for kick in self.kicks.iter().filter(|k| k.fine) {
            edits[kick.edit] = MaterialEdit::Discard(self.edits[kick.edit]);
        }
        let plan = PreparedRelease::from_edits(source, edits).expect("local edits");

        let coarse = self
            .kicks
            .iter()
            .filter(|k| !k.fine)
            .map(|k| k.velocity)
            .collect();
        (plan, Ejecta { fine, coarse })
    }
}
impl Ejecta {
    pub fn fine_count(&self) -> usize {
        self.fine.len()
    }

    /// Commit already gave full-size clods the point velocity of their
    /// parent. Add only the relative kick, in the same order as the edits.
    pub fn launch<'a>(
        self,
        world: &mut PhysicsWorld,
        dust: &mut dust::Dust,
        next_id: &mut u64,
        motion: BodyMotion,
        center: Vec2,
        grains: impl Iterator<Item = &'a TerrainGrain>,
    ) -> f32 {
        let mut energy = 0.;
        for (grain, kick) in grains.zip(self.coarse) {
            let body = grain.body();
            let delta = dust.rotation.rotate(kick, motion.angle);
            energy += 0.5 * world.body_mass(body).unwrap() * delta.length_squared();
            world.apply_velocity_delta(body, delta, true);
        }
        for (seed, velocity) in self.fine {
            energy += dust.scatter(world, next_id, motion, center, seed, velocity);
        }
        energy
    }
}
