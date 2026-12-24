//! Short elastic response of the field at a real contact. A half-metre cell
//! weighs 0.25 t in the terrain solver. Match that mass with a slice of rock.
use super::{Terrain, Vec2, fines as dust};
use engine_material::ROCK;
use engine_terrain::{Brush, CellCoord, EditMode, MaterialId, TerrainEdit};
use std::sync::atomic::{AtomicUsize, Ordering};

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
    run::<SIDE, false>(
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

const MAX_STRIDE: usize = 68;
const MAX_GRID_LEN: usize = (LONG_SIDE + 2) * MAX_STRIDE;

struct PulseScratch {
    solid: Vec<bool>,
    ox: Vec<f32>,
    oy: Vec<f32>,
    vx: Vec<f32>,
    vy: Vec<f32>,
    peak_x: Vec<f32>,
    peak_y: Vec<f32>,
    strain_sq: Vec<f32>,
    opening_sq: Vec<f32>,
    signed_peak: Vec<f32>,
    mask_h: Vec<f32>,
    mask_v: Vec<f32>,
    mask_d: Vec<f32>,
}

impl PulseScratch {
    fn new() -> Self {
        Self {
            solid: vec![false; MAX_GRID_LEN],
            ox: vec![0.0; MAX_GRID_LEN],
            oy: vec![0.0; MAX_GRID_LEN],
            vx: vec![0.0; MAX_GRID_LEN],
            vy: vec![0.0; MAX_GRID_LEN],
            peak_x: vec![0.0; MAX_GRID_LEN],
            peak_y: vec![0.0; MAX_GRID_LEN],
            strain_sq: vec![0.0; MAX_GRID_LEN],
            opening_sq: vec![0.0; MAX_GRID_LEN],
            signed_peak: vec![0.0; MAX_GRID_LEN],
            mask_h: vec![0.0; MAX_GRID_LEN],
            mask_v: vec![0.0; MAX_GRID_LEN],
            mask_d: vec![0.0; MAX_GRID_LEN],
        }
    }

    fn reset(&mut self, len: usize) {
        self.solid[..len].fill(false);
        self.ox[..len].fill(0.0);
        self.oy[..len].fill(0.0);
        self.vx[..len].fill(0.0);
        self.vy[..len].fill(0.0);
        self.peak_x[..len].fill(0.0);
        self.peak_y[..len].fill(0.0);
        self.strain_sq[..len].fill(0.0);
        self.opening_sq[..len].fill(0.0);
        self.signed_peak[..len].fill(0.0);
        self.mask_h[..len].fill(0.0);
        self.mask_v[..len].fill(0.0);
        self.mask_d[..len].fill(0.0);
    }
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_INJECT_PULSE_PANIC: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

std::thread_local! {
    static PULSE_SCRATCH: std::cell::RefCell<PulseScratch> =
        std::cell::RefCell::new(PulseScratch::new());
}

#[inline(always)]
fn above_1(a: wide::f32x4, b: wide::f32x4) -> wide::f32x4 {
    #[cfg(target_arch = "aarch64")]
    {
        use core::arch::aarch64::{float32x4_t, vextq_f32};
        // SAFETY: `[f32; 4]` and `float32x4_t` have identical 16-byte layout.
        unsafe {
            let va: float32x4_t = core::mem::transmute(a.to_array());
            let vb: float32x4_t = core::mem::transmute(b.to_array());
            let out: [f32; 4] = core::mem::transmute(vextq_f32::<1>(va, vb));
            wide::f32x4::from_array(out)
        }
    }
    #[cfg(target_arch = "x86_64")]
    {
        use core::arch::x86_64::{__m128, _mm_shuffle_ps};
        // SAFETY: SSE2 is baseline on x86_64; `[f32; 4]` and `__m128` share layout.
        unsafe {
            let va: __m128 = core::mem::transmute(a.to_array());
            let vb: __m128 = core::mem::transmute(b.to_array());
            let hi = _mm_shuffle_ps::<0b00_00_11_10>(va, vb);
            let res = _mm_shuffle_ps::<0b10_01_10_01>(va, hi);
            let out: [f32; 4] = core::mem::transmute(res);
            wide::f32x4::from_array(out)
        }
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    {
        let [_, x, y, z] = a.to_array();
        wide::f32x4::from_array([x, y, z, b.as_array()[0]])
    }
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
unsafe fn emit_frame_row_ptr(
    frame: &mut Vec<Sample>,
    base: usize,
    r_lo: usize,
    r_hi: usize,
    cy: i32,
    base_cell_x: i32,
    half_mass: f32,
    grid: PulseGridPtrs,
) {
    use wide::f32x4 as Four;
    let v_zero = Four::ZERO;
    let v_half_mass = Four::splat(half_mass);
    let v_thresh = Four::splat(0.0001);
    let mut gx = r_lo;
    unsafe {
        while gx + 3 <= r_hi {
            let slot = base + gx;
            let sp = load4_ptr(grid.signed_peak, slot);
            if sp.simd_ne(v_zero).any() {
                let sp_abs = sp.abs();
                let st = load4_ptr(grid.strain_sq, slot);
                store4_ptr(grid.strain_sq, slot, sp_abs.simd_gt(st).select(sp_abs, st));
                // `sweep_pulse_row` starts from `+0.0` and only overwrites a
                // lane when `st > |sp|`, so normal accumulation never leaves
                // `-0.0` in `signed_peak`; zeroing all 4 lanes is therefore
                // identical to clearing only nonzero lanes.
                store4_ptr(grid.signed_peak, slot, v_zero);
                let sw = sp * v_half_mass;
                if sw.abs().simd_gt(v_thresh).any() {
                    let sw_arr = sw.to_array();
                    for (lane, &signed_work) in sw_arr.iter().enumerate() {
                        if signed_work.abs() > 0.0001 {
                            let lane_slot = slot + lane;
                            frame.push(Sample {
                                cell: CellCoord::new(base_cell_x + (gx + lane) as i32, cy),
                                signed_work,
                                velocity: Vec2::new(
                                    *grid.vx.add(lane_slot),
                                    *grid.vy.add(lane_slot),
                                ),
                            });
                        }
                    }
                }
            }
            gx += 4;
        }
        while gx <= r_hi {
            let slot = base + gx;
            let sp = *grid.signed_peak.add(slot);
            if sp != 0.0 {
                let sp_abs = sp.abs();
                let st_slot = grid.strain_sq.add(slot);
                if sp_abs > *st_slot {
                    *st_slot = sp_abs;
                }
                let signed_work = half_mass * sp;
                if signed_work.abs() > 0.0001 {
                    frame.push(Sample {
                        cell: CellCoord::new(base_cell_x + gx as i32, cy),
                        signed_work,
                        velocity: Vec2::new(*grid.vx.add(slot), *grid.vy.add(slot)),
                    });
                }
                *grid.signed_peak.add(slot) = 0.0;
            }
            gx += 1;
        }
    }
}

#[inline(always)]
unsafe fn load4_ptr(buf: *const f32, idx: usize) -> wide::f32x4 {
    // SAFETY: padded grid has stride `MAX_STRIDE >= SIDE + 4` and active
    // `gx <= SIDE` so `idx + 4` stays within the allocation.
    let arr = unsafe { core::ptr::read_unaligned(buf.add(idx) as *const [f32; 4]) };
    wide::f32x4::from_array(arr)
}

#[inline(always)]
unsafe fn store4_ptr(buf: *mut f32, idx: usize, v: wide::f32x4) {
    // SAFETY: padded grid has stride `MAX_STRIDE >= SIDE + 4` and active
    // `gx <= SIDE` so `idx + 4` stays within the allocation.
    unsafe {
        core::ptr::write_unaligned(buf.add(idx) as *mut [f32; 4], v.to_array());
    }
}

#[inline(always)]
fn zero_range_stride(buf: &mut [f32; MAX_STRIDE], lo: usize, hi: usize) {
    let mut gx = lo;
    while gx <= hi {
        // SAFETY: `hi <= SIDE` and `MAX_STRIDE >= SIDE + 4`.
        unsafe { store4_ptr(buf.as_mut_ptr(), gx, wide::f32x4::ZERO) };
        gx += 4;
    }
}

struct SeamDown {
    touched: bool,
    s_lo: usize,
    s_hi: usize,
    v_imp: [f32; MAX_STRIDE],
    d2_iy: [f32; MAX_STRIDE],
    d1_p: [f32; MAX_STRIDE],
    v_sgn: [f32; MAX_STRIDE],
    stv: [f32; MAX_STRIDE],
    d2_sgn: [f32; MAX_STRIDE],
    std2: [f32; MAX_STRIDE],
    d1_sgn_p: [f32; MAX_STRIDE],
}

impl Default for SeamDown {
    fn default() -> Self {
        Self {
            touched: false,
            s_lo: 0,
            s_hi: 0,
            v_imp: [0.0; MAX_STRIDE],
            d2_iy: [0.0; MAX_STRIDE],
            d1_p: [0.0; MAX_STRIDE],
            v_sgn: [0.0; MAX_STRIDE],
            stv: [0.0; MAX_STRIDE],
            d2_sgn: [0.0; MAX_STRIDE],
            std2: [0.0; MAX_STRIDE],
            d1_sgn_p: [0.0; MAX_STRIDE],
        }
    }
}

#[derive(Copy, Clone)]
struct PulseGridPtrs {
    ox: *mut f32,
    oy: *mut f32,
    vx: *mut f32,
    vy: *mut f32,
    peak_x: *mut f32,
    peak_y: *mut f32,
    strain_sq: *mut f32,
    opening_sq: *mut f32,
    signed_peak: *mut f32,
    mask_h: *const f32,
    mask_v: *const f32,
    mask_d: *const f32,
    row_drifted: *mut bool,
}

// SAFETY: During the parallel extended-pulse region, Thread 0 writes only rows
// `< y_mid` (plus `opening_sq`/`signed_peak` on row `y_mid`) while Thread 1
// writes only rows `> y_mid` and reads `ox/oy/vx/vy` on row `y_mid` without
// mutating row `y_mid`. Both synchronize via `Acquire`/`Release` step handshakes.
unsafe impl Send for PulseGridPtrs {}
unsafe impl Sync for PulseGridPtrs {}

#[allow(clippy::too_many_arguments)]
#[inline(always)]
unsafe fn finalize_row_ptr(
    gy: usize,
    x_simd_start: usize,
    x_simd_end: usize,
    row_min_x: &[usize; MAX_STRIDE],
    row_max_x: &[usize; MAX_STRIDE],
    row_has_support: &[bool; MAX_STRIDE],
    grid: PulseGridPtrs,
    row_ix: &[f32; MAX_STRIDE],
    row_iy: &[f32; MAX_STRIDE],
    v_courant: wide::f32x4,
    drift_next: bool,
    frame: Option<&mut Vec<Sample>>,
    half_mass: f32,
    base_cell_x: i32,
    base_cell_y: i32,
) {
    if row_max_x[gy] == 0 {
        return;
    }
    let r_lo = x_simd_start.max(row_min_x[gy]);
    let r_hi = x_simd_end.min(row_max_x[gy]);
    if r_lo > r_hi {
        return;
    }
    let base = gy * MAX_STRIDE;
    unsafe {
        if let Some(frame) = frame {
            emit_frame_row_ptr(
                frame,
                base,
                r_lo,
                r_hi,
                base_cell_y + gy as i32,
                base_cell_x,
                half_mass,
                grid,
            );
        }
        let do_drift = drift_next && !row_has_support[gy];
        let mut gx = r_lo;
        while gx <= r_hi {
            let idx = base + gx;
            let nvx = load4_ptr(grid.vx, idx) + load4_ptr(row_ix.as_ptr(), gx);
            let nvy = load4_ptr(grid.vy, idx) + load4_ptr(row_iy.as_ptr(), gx);
            store4_ptr(grid.vx, idx, nvx);
            store4_ptr(grid.vy, idx, nvy);
            let px = load4_ptr(grid.peak_x, idx);
            let py = load4_ptr(grid.peak_y, idx);
            let better = (nvx * nvx + nvy * nvy).simd_gt(px * px + py * py);
            store4_ptr(grid.peak_x, idx, better.select(nvx, px));
            store4_ptr(grid.peak_y, idx, better.select(nvy, py));
            if do_drift {
                let nox = load4_ptr(grid.ox, idx) + nvx * v_courant;
                let noy = load4_ptr(grid.oy, idx) + nvy * v_courant;
                store4_ptr(grid.ox, idx, nox);
                store4_ptr(grid.oy, idx, noy);
            }
            gx += 4;
        }
        *grid.row_drifted.add(gy) = do_drift;
    }
}

#[allow(clippy::too_many_arguments)]
#[inline(always)]
unsafe fn sweep_pulse_row<const EXTENDED: bool, const CAPTURE_SEAM: bool>(
    gy: usize,
    x_simd_start: usize,
    x_simd_end: usize,
    clear_lo: usize,
    clear_hi: usize,
    row_min_x: &[usize; MAX_STRIDE],
    row_max_x: &[usize; MAX_STRIDE],
    row_has_bed: &[bool; MAX_STRIDE],
    grid: PulseGridPtrs,
    prev_ix: &mut [f32; MAX_STRIDE],
    prev_iy: &mut [f32; MAX_STRIDE],
    cur_ix: &mut [f32; MAX_STRIDE],
    cur_iy: &mut [f32; MAX_STRIDE],
    mut seam: Option<&mut SeamDown>,
    v_courant: wide::f32x4,
    v_loss: wide::f32x4,
) -> bool {
    use wide::f32x4 as Four;
    if CAPTURE_SEAM && let Some(s) = seam.as_deref_mut() {
        s.touched = false;
    }
    if row_max_x[gy] == 0 {
        return false;
    }
    let b_lo = x_simd_start.max(row_min_x[gy]);
    let b_hi = x_simd_end.min(row_max_x[gy]);
    if b_lo > b_hi {
        return false;
    }
    let s_lo = b_lo.saturating_sub(1).max(1);
    let s_hi = b_hi;
    let base = gy * MAX_STRIDE;
    let below = (gy - 1) * MAX_STRIDE;

    if clear_lo < s_lo {
        zero_range_stride(cur_ix, clear_lo, s_lo - 1);
        zero_range_stride(cur_iy, clear_lo, s_lo - 1);
    }
    if s_hi < clear_hi {
        zero_range_stride(cur_ix, s_hi + 1, clear_hi);
        zero_range_stride(cur_iy, s_hi + 1, clear_hi);
    }

    let down_bed = EXTENDED && row_has_bed[gy - 1];
    let cur_bed = EXTENDED && row_has_bed[gy];

    let v_k_ortho = Four::splat(2.0 / 3.0);
    let v_k_diag = Four::splat(1.0 / 3.0);
    let v_u = Four::splat(std::f32::consts::FRAC_1_SQRT_2);
    let v_neg_u = Four::splat(-std::f32::consts::FRAC_1_SQRT_2);
    let v_one_five = Four::splat(1.5);
    let v_zero = Four::ZERO;

    let mut next_h_imp = Four::ZERO;
    let mut next_h_sgn = Four::ZERO;
    let mut next_d1_ix = Four::ZERO;
    let mut next_d1_sgn = Four::ZERO;
    let mut next_d2_iy = Four::ZERO;
    let mut next_d2_sgn = Four::ZERO;

    if CAPTURE_SEAM && let Some(s) = seam.as_deref_mut() {
        s.touched = true;
        s.s_lo = s_lo;
        s.s_hi = s_hi;
    }

    let mut gx = s_lo + ((s_hi - s_lo) / 4) * 4;
    unsafe {
        loop {
            let cur = base + gx;
            let down = below + gx;

            let ox_c = load4_ptr(grid.ox, cur);
            let oy_c = load4_ptr(grid.oy, cur);
            let vx_c = load4_ptr(grid.vx, cur);
            let vy_c = load4_ptr(grid.vy, cur);
            let ox_d = load4_ptr(grid.ox, down);
            let oy_d = load4_ptr(grid.oy, down);
            let vx_d = load4_ptr(grid.vx, down);
            let vy_d = load4_ptr(grid.vy, down);

            // Vertical bond: (down -> cur), axis = (0, 1), k = 2/3.
            let mv = load4_ptr(grid.mask_v, cur);
            let sv = oy_c - oy_d;
            let rv = vy_c - vy_d;
            let v_imp = (v_k_ortho * (sv + rv * v_loss) * v_courant) & mv;
            let stv = (sv * sv * v_k_ortho * v_one_five) & mv;
            let v_sgn = sv.simd_lt(v_zero).select(-stv, stv);

            // Horizontal bond: (left -> cur), axis = (1, 0), k = 2/3.
            let ox_l = load4_ptr(grid.ox, cur - 1);
            let vx_l = load4_ptr(grid.vx, cur - 1);
            let mh = load4_ptr(grid.mask_h, cur);
            let sh = ox_c - ox_l;
            let rh = vx_c - vx_l;
            let h_imp = (v_k_ortho * (sh + rh * v_loss) * v_courant) & mh;
            let sth = (sh * sh * v_k_ortho * v_one_five) & mh;
            let h_sgn = sh.simd_lt(v_zero).select(-sth, sth);

            // Diagonal 2: (down -> left), axis = (-u, +u), k = 1/3 (ix == -iy).
            let oy_l = load4_ptr(grid.oy, cur - 1);
            let vy_l = load4_ptr(grid.vy, cur - 1);
            let md = load4_ptr(grid.mask_d, cur);
            let sd2 = (ox_l - ox_d) * v_neg_u + (oy_l - oy_d) * v_u;
            let rd2 = (vx_l - vx_d) * v_neg_u + (vy_l - vy_d) * v_u;
            let sc2 = v_k_diag * (sd2 + rd2 * v_loss) * v_courant;
            let d2_iy = (v_u * sc2) & md;
            let std2 = (sd2 * sd2 * v_k_diag * v_one_five) & md;
            let d2_sgn = sd2.simd_lt(v_zero).select(-std2, std2);

            // Diagonal 1: (dl -> cur), axis = (+u, +u), k = 1/3 (iy == ix).
            let ox_dl = load4_ptr(grid.ox, down - 1);
            let oy_dl = load4_ptr(grid.oy, down - 1);
            let vx_dl = load4_ptr(grid.vx, down - 1);
            let vy_dl = load4_ptr(grid.vy, down - 1);
            let sd1 = (ox_c - ox_dl) * v_u + (oy_c - oy_dl) * v_u;
            let rd1 = (vx_c - vx_dl) * v_u + (vy_c - vy_dl) * v_u;
            let sc1 = v_k_diag * (sd1 + rd1 * v_loss) * v_courant;
            let d1_ix = (v_u * sc1) & md;
            let std1 = (sd1 * sd1 * v_k_diag * v_one_five) & md;
            let d1_sgn = sd1.simd_lt(v_zero).select(-std1, std1);

            let h_p = above_1(h_imp, next_h_imp);
            let d1_p = above_1(d1_ix, next_d1_ix);
            let d2_p = above_1(d2_iy, next_d2_iy);
            next_h_imp = h_imp;
            next_d1_ix = d1_ix;
            next_d2_iy = d2_iy;

            let ix_c = ((v_zero - h_imp) - d1_ix) + h_p + d2_p;
            let iy_c = ((v_zero - v_imp) - d1_ix) - d2_p;
            store4_ptr(cur_ix.as_mut_ptr(), gx, ix_c);
            store4_ptr(cur_iy.as_mut_ptr(), gx, iy_c);

            let h_sgn_p = above_1(h_sgn, next_h_sgn);
            let d1_sgn_p = above_1(d1_sgn, next_d1_sgn);
            let d2_sgn_p = above_1(d2_sgn, next_d2_sgn);
            next_h_sgn = h_sgn;
            next_d1_sgn = d1_sgn;
            next_d2_sgn = d2_sgn;

            if CAPTURE_SEAM {
                let s = seam.as_deref_mut().expect("seam capture buffer");
                store4_ptr(s.v_imp.as_mut_ptr(), gx, v_imp);
                store4_ptr(s.d2_iy.as_mut_ptr(), gx, d2_iy);
                store4_ptr(s.d1_p.as_mut_ptr(), gx, d1_p);
                store4_ptr(s.v_sgn.as_mut_ptr(), gx, v_sgn);
                store4_ptr(s.stv.as_mut_ptr(), gx, stv);
                store4_ptr(s.d2_sgn.as_mut_ptr(), gx, d2_sgn);
                store4_ptr(s.std2.as_mut_ptr(), gx, std2);
                store4_ptr(s.d1_sgn_p.as_mut_ptr(), gx, d1_sgn_p);
            } else {
                let ix_d = load4_ptr(prev_ix.as_ptr(), gx) - d2_iy + d1_p;
                let iy_d = load4_ptr(prev_iy.as_ptr(), gx) + v_imp + d2_iy + d1_p;
                store4_ptr(prev_ix.as_mut_ptr(), gx, ix_d);
                store4_ptr(prev_iy.as_mut_ptr(), gx, iy_d);
            }

            if EXTENDED {
                if !CAPTURE_SEAM {
                    if down_bed {
                        let op_d = load4_ptr(grid.opening_sq, down)
                            .fast_max(v_sgn)
                            .fast_max(d2_sgn)
                            .fast_max(d1_sgn_p);
                        store4_ptr(grid.opening_sq, down, op_d);
                    }
                    let mut sp_d = load4_ptr(grid.signed_peak, down);
                    let mut sp_d_abs = sp_d.abs();
                    for (sg, st) in [(v_sgn, stv), (d2_sgn, std2), (d1_sgn_p, d1_sgn_p.abs())] {
                        sp_d = st.simd_gt(sp_d_abs).select(sg, sp_d);
                        sp_d_abs = sp_d_abs.fast_max(st);
                    }
                    store4_ptr(grid.signed_peak, down, sp_d);
                }

                if cur_bed {
                    let op_c = load4_ptr(grid.opening_sq, cur)
                        .fast_max(h_sgn)
                        .fast_max(v_sgn)
                        .fast_max(d1_sgn)
                        .fast_max(h_sgn_p)
                        .fast_max(d2_sgn_p);
                    store4_ptr(grid.opening_sq, cur, op_c);
                }
                let mut sp_c = load4_ptr(grid.signed_peak, cur);
                let mut sp_c_abs = sp_c.abs();
                for (sg, st) in [
                    (h_sgn, sth),
                    (v_sgn, stv),
                    (d1_sgn, std1),
                    (h_sgn_p, h_sgn_p.abs()),
                    (d2_sgn_p, d2_sgn_p.abs()),
                ] {
                    sp_c = st.simd_gt(sp_c_abs).select(sg, sp_c);
                    sp_c_abs = sp_c_abs.fast_max(st);
                }
                store4_ptr(grid.signed_peak, cur, sp_c);
            } else {
                let st_d = load4_ptr(grid.strain_sq, down)
                    .fast_max(stv)
                    .fast_max(std2)
                    .fast_max(d1_sgn_p.abs());
                store4_ptr(grid.strain_sq, down, st_d);

                let st_c = load4_ptr(grid.strain_sq, cur)
                    .fast_max(sth)
                    .fast_max(stv)
                    .fast_max(std1)
                    .fast_max(h_sgn_p.abs())
                    .fast_max(d2_sgn_p.abs());
                store4_ptr(grid.strain_sq, cur, st_c);
            }

            if gx == s_lo {
                break;
            }
            gx -= 4;
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
#[inline(always)]
unsafe fn apply_seam_down_extended(
    y_mid: usize,
    seam: &SeamDown,
    row_has_bed: &[bool; MAX_STRIDE],
    grid: PulseGridPtrs,
    prev_ix: &mut [f32; MAX_STRIDE],
    prev_iy: &mut [f32; MAX_STRIDE],
) {
    if !seam.touched {
        return;
    }
    let down_base = y_mid * MAX_STRIDE;
    let down_bed = row_has_bed[y_mid];
    let mut gx = seam.s_lo + ((seam.s_hi - seam.s_lo) / 4) * 4;
    unsafe {
        loop {
            let down = down_base + gx;
            let v_imp = load4_ptr(seam.v_imp.as_ptr(), gx);
            let d2_iy = load4_ptr(seam.d2_iy.as_ptr(), gx);
            let d1_p = load4_ptr(seam.d1_p.as_ptr(), gx);
            let ix_d = load4_ptr(prev_ix.as_ptr(), gx) - d2_iy + d1_p;
            let iy_d = load4_ptr(prev_iy.as_ptr(), gx) + v_imp + d2_iy + d1_p;
            store4_ptr(prev_ix.as_mut_ptr(), gx, ix_d);
            store4_ptr(prev_iy.as_mut_ptr(), gx, iy_d);

            let v_sgn = load4_ptr(seam.v_sgn.as_ptr(), gx);
            let stv = load4_ptr(seam.stv.as_ptr(), gx);
            let d2_sgn = load4_ptr(seam.d2_sgn.as_ptr(), gx);
            let std2 = load4_ptr(seam.std2.as_ptr(), gx);
            let d1_sgn_p = load4_ptr(seam.d1_sgn_p.as_ptr(), gx);
            if down_bed {
                let op_d = load4_ptr(grid.opening_sq, down)
                    .fast_max(v_sgn)
                    .fast_max(d2_sgn)
                    .fast_max(d1_sgn_p);
                store4_ptr(grid.opening_sq, down, op_d);
            }
            let mut sp_d = load4_ptr(grid.signed_peak, down);
            let mut sp_d_abs = sp_d.abs();
            for (sg, st) in [(v_sgn, stv), (d2_sgn, std2), (d1_sgn_p, d1_sgn_p.abs())] {
                sp_d = st.simd_gt(sp_d_abs).select(sg, sp_d);
                sp_d_abs = sp_d_abs.fast_max(st);
            }
            store4_ptr(grid.signed_peak, down, sp_d);

            if gx == seam.s_lo {
                break;
            }
            gx -= 4;
        }
    }
}

fn run<const SIDE: usize, const EXTENDED: bool>(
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
    const STRIDE: usize = MAX_STRIDE;
    debug_assert!(SIDE + 4 <= STRIDE);
    debug_assert_eq!(EXTENDED, wave.is_some());

    let extended = EXTENDED;
    let steps = if EXTENDED { LONG_STEPS } else { STEPS };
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
    let work = PULSE_SCRATCH.with(|cell| {
        let mut scratch = cell.borrow_mut();
        scratch.reset(grid_len);
        let PulseScratch {
            solid,
            ox,
            oy,
            vx,
            vy,
            peak_x,
            peak_y,
            strain_sq,
            opening_sq,
            signed_peak,
            mask_h,
            mask_v,
            mask_d,
        } = &mut *scratch;
        let all_bits = f32::from_bits(!0u32);

        // Remember grid slot per occupied node in exact original scan order, plus
        // occupied bounds per row so empty sky above a surface is skipped.
        let mut node_slots = Vec::with_capacity(cells_cap);
        let mut row_min_x = [SIDE + 1; STRIDE];
        let mut row_max_x = [0usize; STRIDE];
        let mut row_has_bed = [false; STRIDE];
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
                    mask_h[slot] = all_bits;
                }
                if solid[slot - STRIDE] {
                    mask_v[slot] = all_bits;
                }
                if solid[slot - 1] && solid[slot - STRIDE] && solid[slot - STRIDE - 1] {
                    mask_d[slot] = all_bits;
                }
                let velocity = first.expansion(at);
                weight += velocity.length_squared();
                vx[slot] = velocity.x;
                vy[slot] = velocity.y;
                let is_bed = wave.as_ref().is_some_and(|w| w.bed == cell.material);
                if is_bed {
                    row_has_bed[gy] = true;
                }
                node_slots.push(slot);
                nodes.push(Node {
                    cell: at,
                    durability: cell.durability,
                    peak: Vec2::ZERO,
                    strain_sq: 0.,
                    opening_sq: 0.,
                    bed: is_bed,
                });
            }
        }

        // Follow the actual supporting cells. Only the outward half of
        // their motion can launch dirt resting on the surface.
        let mut row_has_support = [false; STRIDE];
        let mut supports: Vec<_> = lifts
            .iter_mut()
            .filter_map(|lift| {
                let x = lift.cell.x - entry.x + radius;
                let y = lift.cell.y - entry.y + radius;
                if !(0..SIDE as i32).contains(&x) || !(0..SIDE as i32).contains(&y) {
                    return None;
                }
                let gy = y as usize + 1;
                let slot = gy * STRIDE + (x as usize + 1);
                if solid[slot] {
                    row_has_support[gy] = true;
                    Some((slot, lift))
                } else {
                    None
                }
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

        let loss = -libm::logf(1. - ROCK.damping) / std::f32::consts::TAU;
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

        let v_courant = Four::splat(COURANT);
        let v_loss = Four::splat(loss);

        let mut prev_ix = [0.0_f32; STRIDE];
        let mut prev_iy = [0.0_f32; STRIDE];
        let mut cur_ix = [0.0_f32; STRIDE];
        let mut cur_iy = [0.0_f32; STRIDE];
        let mut row_drifted = [false; STRIDE];

        let center = SIDE / 2 + 1;
        let half_mass = 0.5 * mass;
        let base_cell_x = entry.x - radius - 1;
        let base_cell_y = entry.y - radius - 1;

        let grid = PulseGridPtrs {
            ox: ox.as_mut_ptr(),
            oy: oy.as_mut_ptr(),
            vx: vx.as_mut_ptr(),
            vy: vy.as_mut_ptr(),
            peak_x: peak_x.as_mut_ptr(),
            peak_y: peak_y.as_mut_ptr(),
            strain_sq: strain_sq.as_mut_ptr(),
            opening_sq: opening_sq.as_mut_ptr(),
            signed_peak: signed_peak.as_mut_ptr(),
            mask_h: mask_h.as_ptr(),
            mask_v: mask_v.as_ptr(),
            mask_d: mask_d.as_ptr(),
            row_drifted: row_drifted.as_mut_ptr(),
        };

        let mut ran_parallel = false;
        if EXTENDED && engine_core::parallel::enabled() {
            #[repr(align(64))]
            struct CachePadded<T>(T);

            #[derive(Copy, Clone, Default)]
            struct ParStepParams {
                y_mid: usize,
                y_hi: usize,
                x_simd_start: usize,
                x_simd_end: usize,
                clear_lo: usize,
                clear_hi: usize,
                drift_next: bool,
                emit_frame: bool,
            }
            struct SharedSeam {
                params: CachePadded<std::cell::UnsafeCell<ParStepParams>>,
                seam: CachePadded<std::cell::UnsafeCell<SeamDown>>,
                frame_hi: std::cell::UnsafeCell<Vec<Sample>>,
            }
            impl SharedSeam {
                #[inline(always)]
                fn params(&self) -> *mut ParStepParams {
                    self.params.0.get()
                }
                #[inline(always)]
                fn seam(&self) -> *mut SeamDown {
                    self.seam.0.get()
                }
                #[inline(always)]
                fn frame_hi(&self) -> *mut Vec<Sample> {
                    self.frame_hi.get()
                }
            }
            // SAFETY: Thread 0 writes `params` strictly before `go.0.store(seq, Release)`
            // and reads `seam`/`frame_hi` strictly after `done.0.load(Acquire) == seq`.
            // Thread 1 reads `params` strictly after `go.0.load(Acquire) == seq` and
            // writes `seam`/`frame_hi` strictly before `done.0.store(seq, Release)`.
            unsafe impl Sync for SharedSeam {}

            struct FinishGuard<'a>(&'a AtomicUsize);
            impl Drop for FinishGuard<'_> {
                fn drop(&mut self) {
                    self.0.store(usize::MAX, Ordering::Release);
                }
            }
            struct WorkerAbortGuard<'a>(&'a AtomicUsize, bool);
            impl Drop for WorkerAbortGuard<'_> {
                fn drop(&mut self) {
                    if !self.1 {
                        self.0.store(usize::MAX, Ordering::Release);
                    }
                }
            }

            let go = CachePadded(AtomicUsize::new(0));
            let done = CachePadded(AtomicUsize::new(0));
            let shared = SharedSeam {
                params: CachePadded(std::cell::UnsafeCell::new(ParStepParams::default())),
                seam: CachePadded(std::cell::UnsafeCell::new(SeamDown::default())),
                frame_hi: std::cell::UnsafeCell::new(Vec::new()),
            };
            let row_min_ref = &row_min_x;
            let row_max_ref = &row_max_x;
            let row_bed_ref = &row_has_bed;
            let row_sup_ref = &row_has_support;
            let mut par_wave = wave.as_deref_mut();
            #[cfg(test)]
            let inject_panic = TEST_INJECT_PULSE_PANIC.with(std::cell::Cell::get);

            let joined = engine_core::parallel::try_join(
                || {
                    let grid = grid;
                    let shared = &shared;
                    let _finish = FinishGuard(&go.0);
                    let mut seq = 0usize;
                    for step in 0..steps {
                        for (slot, lift) in &mut supports {
                            let s = *slot;
                            // SAFETY: Thread 1 is parked at `go`; exclusive access to `vx`/`vy`.
                            unsafe {
                                let mut vel = Vec2::new(*grid.vx.add(s), *grid.vy.add(s));
                                lift.press(&mut vel, mass);
                                *grid.vx.add(s) = vel.x;
                                *grid.vy.add(s) = vel.y;
                            }
                        }

                        let span_y = reach_y + 1 + step;
                        let span_x = reach_x + 1 + step;
                        let y_lo = center.saturating_sub(span_y).max(min_occ_y);
                        let y_hi = (center + span_y + 1).min(max_occ_y);
                        if y_lo > y_hi {
                            if (step + 1).is_multiple_of(INTERVAL)
                                && let Some(w) = par_wave.as_mut()
                            {
                                w.frames.push(vec![]);
                            }
                            continue;
                        }
                        assert!(y_lo >= 1 && y_hi < STRIDE);
                        let x_lo = center.saturating_sub(span_x).max(1);
                        let x_hi = (center + span_x + 1).min(SIDE);
                        let x_simd_start = x_lo.saturating_sub(1).max(1);
                        let x_simd_end = (x_hi + 1).min(SIDE);
                        let row_y_lo = y_lo.saturating_sub(1).max(min_occ_y);

                        // SAFETY: Thread 1 is parked at `go`; exclusive access to grid.
                        unsafe {
                            for gy in row_y_lo..=y_hi {
                                if *grid.row_drifted.add(gy) || row_max_ref[gy] == 0 {
                                    continue;
                                }
                                let r_lo = x_simd_start.max(row_min_ref[gy]);
                                let r_hi = x_simd_end.min(row_max_ref[gy]);
                                if r_lo <= r_hi {
                                    let base = gy * STRIDE;
                                    let mut gx = r_lo;
                                    while gx <= r_hi {
                                        let idx = base + gx;
                                        let nox = load4_ptr(grid.ox, idx)
                                            + load4_ptr(grid.vx, idx) * v_courant;
                                        let noy = load4_ptr(grid.oy, idx)
                                            + load4_ptr(grid.vy, idx) * v_courant;
                                        store4_ptr(grid.ox, idx, nox);
                                        store4_ptr(grid.oy, idx, noy);
                                        gx += 4;
                                    }
                                }
                                *grid.row_drifted.add(gy) = true;
                            }
                        }

                        let emit_frame = (step + 1).is_multiple_of(INTERVAL);
                        let mut frame = if emit_frame { Some(Vec::new()) } else { None };
                        let drift_next = step + 1 < steps;
                        let clear_lo = x_simd_start.saturating_sub(1).max(1);
                        let clear_hi = x_simd_end;
                        zero_range_stride(&mut prev_ix, clear_lo, clear_hi);
                        zero_range_stride(&mut prev_iy, clear_lo, clear_hi);

                        // Balance work by active cell count across the two halves.
                        let mut total_cells = 0usize;
                        for gy in y_lo..=y_hi {
                            if row_max_ref[gy] != 0 {
                                let lo = x_simd_start.max(row_min_ref[gy]);
                                let hi = x_simd_end.min(row_max_ref[gy]);
                                if lo <= hi {
                                    total_cells += hi - lo + 1;
                                }
                            }
                        }
                        let split_mid = if y_hi >= y_lo + 3 && total_cells >= 200 {
                            let half = total_cells / 2;
                            let mut acc = 0usize;
                            let mut chosen = None;
                            for gy in y_lo..y_hi {
                                if row_max_ref[gy] != 0 {
                                    let lo = x_simd_start.max(row_min_ref[gy]);
                                    let hi = x_simd_end.min(row_max_ref[gy]);
                                    if lo <= hi {
                                        acc += hi - lo + 1;
                                    }
                                }
                                if acc >= half {
                                    chosen = Some(gy);
                                    break;
                                }
                            }
                            chosen
                        } else {
                            None
                        };

                        if let Some(y_mid) = split_mid {
                            seq += 1;
                            unsafe {
                                *shared.params() = ParStepParams {
                                    y_mid,
                                    y_hi,
                                    x_simd_start,
                                    x_simd_end,
                                    clear_lo,
                                    clear_hi,
                                    drift_next,
                                    emit_frame,
                                };
                            }
                            go.0.store(seq, Ordering::Release);

                            unsafe {
                                for gy in y_lo..=y_mid {
                                    let cur_touched = sweep_pulse_row::<true, false>(
                                        gy,
                                        x_simd_start,
                                        x_simd_end,
                                        clear_lo,
                                        clear_hi,
                                        row_min_ref,
                                        row_max_ref,
                                        row_bed_ref,
                                        grid,
                                        &mut prev_ix,
                                        &mut prev_iy,
                                        &mut cur_ix,
                                        &mut cur_iy,
                                        None,
                                        v_courant,
                                        v_loss,
                                    );
                                    if gy > row_y_lo {
                                        finalize_row_ptr(
                                            gy - 1,
                                            x_simd_start,
                                            x_simd_end,
                                            row_min_ref,
                                            row_max_ref,
                                            row_sup_ref,
                                            grid,
                                            &prev_ix,
                                            &prev_iy,
                                            v_courant,
                                            drift_next,
                                            frame.as_mut(),
                                            half_mass,
                                            base_cell_x,
                                            base_cell_y,
                                        );
                                    }
                                    if cur_touched {
                                        std::mem::swap(&mut prev_ix, &mut cur_ix);
                                        std::mem::swap(&mut prev_iy, &mut cur_iy);
                                    } else {
                                        zero_range_stride(&mut prev_ix, clear_lo, clear_hi);
                                        zero_range_stride(&mut prev_iy, clear_lo, clear_hi);
                                    }
                                }
                            }

                            #[cfg(test)]
                            if inject_panic == 1 {
                                panic!("injected pulse caller panic");
                            }

                            let d = loop {
                                let v = done.0.load(Ordering::Acquire);
                                if v >= seq {
                                    break v;
                                }
                                std::hint::spin_loop();
                            };
                            if d == usize::MAX {
                                // Helper panicked; abort immediately so `try_join`
                                // propagates the helper panic instead of hanging.
                                break;
                            }

                            // Merge the seam row `y_mid` in exact sequential order,
                            // finalize it, and append upper-half frame samples.
                            unsafe {
                                let seam = &*shared.seam();
                                apply_seam_down_extended(
                                    y_mid,
                                    seam,
                                    row_bed_ref,
                                    grid,
                                    &mut prev_ix,
                                    &mut prev_iy,
                                );
                                finalize_row_ptr(
                                    y_mid,
                                    x_simd_start,
                                    x_simd_end,
                                    row_min_ref,
                                    row_max_ref,
                                    row_sup_ref,
                                    grid,
                                    &prev_ix,
                                    &prev_iy,
                                    v_courant,
                                    drift_next,
                                    frame.as_mut(),
                                    half_mass,
                                    base_cell_x,
                                    base_cell_y,
                                );
                                if let Some(f) = frame.as_mut() {
                                    f.extend((*shared.frame_hi()).drain(..));
                                }
                            }
                        } else {
                            unsafe {
                                for gy in y_lo..=y_hi {
                                    let cur_touched = sweep_pulse_row::<true, false>(
                                        gy,
                                        x_simd_start,
                                        x_simd_end,
                                        clear_lo,
                                        clear_hi,
                                        row_min_ref,
                                        row_max_ref,
                                        row_bed_ref,
                                        grid,
                                        &mut prev_ix,
                                        &mut prev_iy,
                                        &mut cur_ix,
                                        &mut cur_iy,
                                        None,
                                        v_courant,
                                        v_loss,
                                    );
                                    if gy > row_y_lo {
                                        finalize_row_ptr(
                                            gy - 1,
                                            x_simd_start,
                                            x_simd_end,
                                            row_min_ref,
                                            row_max_ref,
                                            row_sup_ref,
                                            grid,
                                            &prev_ix,
                                            &prev_iy,
                                            v_courant,
                                            drift_next,
                                            frame.as_mut(),
                                            half_mass,
                                            base_cell_x,
                                            base_cell_y,
                                        );
                                    }
                                    if cur_touched {
                                        std::mem::swap(&mut prev_ix, &mut cur_ix);
                                        std::mem::swap(&mut prev_iy, &mut cur_iy);
                                    } else {
                                        zero_range_stride(&mut prev_ix, clear_lo, clear_hi);
                                        zero_range_stride(&mut prev_iy, clear_lo, clear_hi);
                                    }
                                }
                                finalize_row_ptr(
                                    y_hi,
                                    x_simd_start,
                                    x_simd_end,
                                    row_min_ref,
                                    row_max_ref,
                                    row_sup_ref,
                                    grid,
                                    &prev_ix,
                                    &prev_iy,
                                    v_courant,
                                    drift_next,
                                    frame.as_mut(),
                                    half_mass,
                                    base_cell_x,
                                    base_cell_y,
                                );
                            }
                        }

                        if let (Some(frame), Some(w)) = (frame, par_wave.as_mut()) {
                            w.frames.push(frame);
                        }
                    }
                },
                || {
                    let grid = grid;
                    let shared = &shared;
                    let mut abort_guard = WorkerAbortGuard(&done.0, false);
                    let mut w_prev_ix = [0.0_f32; STRIDE];
                    let mut w_prev_iy = [0.0_f32; STRIDE];
                    let mut w_cur_ix = [0.0_f32; STRIDE];
                    let mut w_cur_iy = [0.0_f32; STRIDE];
                    let mut expected = 1usize;
                    loop {
                        let g = loop {
                            let v = go.0.load(Ordering::Acquire);
                            if v >= expected {
                                break v;
                            }
                            std::hint::spin_loop();
                        };
                        if g == usize::MAX {
                            abort_guard.1 = true;
                            break;
                        }
                        #[cfg(test)]
                        if inject_panic == 2 {
                            panic!("injected pulse helper panic");
                        }
                        unsafe {
                            let p = *shared.params();
                            let seam = &mut *shared.seam();
                            let frame_hi = &mut *shared.frame_hi();
                            frame_hi.clear();
                            let mut f_opt = if p.emit_frame { Some(frame_hi) } else { None };

                            // Row `y_mid + 1`: capture down contributions into `seam`
                            // without touching row `y_mid` outputs.
                            let first_gy = p.y_mid + 1;
                            let first_touched = sweep_pulse_row::<true, true>(
                                first_gy,
                                p.x_simd_start,
                                p.x_simd_end,
                                p.clear_lo,
                                p.clear_hi,
                                row_min_ref,
                                row_max_ref,
                                row_bed_ref,
                                grid,
                                &mut w_prev_ix,
                                &mut w_prev_iy,
                                &mut w_cur_ix,
                                &mut w_cur_iy,
                                Some(seam),
                                v_courant,
                                v_loss,
                            );
                            if first_touched {
                                std::mem::swap(&mut w_prev_ix, &mut w_cur_ix);
                                std::mem::swap(&mut w_prev_iy, &mut w_cur_iy);
                            } else {
                                zero_range_stride(&mut w_prev_ix, p.clear_lo, p.clear_hi);
                                zero_range_stride(&mut w_prev_iy, p.clear_lo, p.clear_hi);
                            }

                            for gy in (first_gy + 1)..=p.y_hi {
                                let cur_touched = sweep_pulse_row::<true, false>(
                                    gy,
                                    p.x_simd_start,
                                    p.x_simd_end,
                                    p.clear_lo,
                                    p.clear_hi,
                                    row_min_ref,
                                    row_max_ref,
                                    row_bed_ref,
                                    grid,
                                    &mut w_prev_ix,
                                    &mut w_prev_iy,
                                    &mut w_cur_ix,
                                    &mut w_cur_iy,
                                    None,
                                    v_courant,
                                    v_loss,
                                );
                                finalize_row_ptr(
                                    gy - 1,
                                    p.x_simd_start,
                                    p.x_simd_end,
                                    row_min_ref,
                                    row_max_ref,
                                    row_sup_ref,
                                    grid,
                                    &w_prev_ix,
                                    &w_prev_iy,
                                    v_courant,
                                    p.drift_next,
                                    f_opt.as_deref_mut(),
                                    half_mass,
                                    base_cell_x,
                                    base_cell_y,
                                );
                                if cur_touched {
                                    std::mem::swap(&mut w_prev_ix, &mut w_cur_ix);
                                    std::mem::swap(&mut w_prev_iy, &mut w_cur_iy);
                                } else {
                                    zero_range_stride(&mut w_prev_ix, p.clear_lo, p.clear_hi);
                                    zero_range_stride(&mut w_prev_iy, p.clear_lo, p.clear_hi);
                                }
                            }
                            finalize_row_ptr(
                                p.y_hi,
                                p.x_simd_start,
                                p.x_simd_end,
                                row_min_ref,
                                row_max_ref,
                                row_sup_ref,
                                grid,
                                &w_prev_ix,
                                &w_prev_iy,
                                v_courant,
                                p.drift_next,
                                f_opt.as_deref_mut(),
                                half_mass,
                                base_cell_x,
                                base_cell_y,
                            );
                        }
                        done.0.store(expected, Ordering::Release);
                        expected += 1;
                    }
                },
            );
            ran_parallel = joined.is_ok();
        }

        if !ran_parallel {
            for step in 0..steps {
                for (slot, lift) in &mut supports {
                    let s = *slot;
                    unsafe {
                        let mut vel = Vec2::new(*grid.vx.add(s), *grid.vy.add(s));
                        lift.press(&mut vel, mass);
                        *grid.vx.add(s) = vel.x;
                        *grid.vy.add(s) = vel.y;
                    }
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
                assert!(y_lo >= 1 && y_hi < STRIDE);
                let x_lo = center.saturating_sub(span_x).max(1);
                let x_hi = (center + span_x + 1).min(SIDE);
                let x_simd_start = x_lo.saturating_sub(1).max(1);
                let x_simd_end = (x_hi + 1).min(SIDE);
                let row_y_lo = y_lo.saturating_sub(1).max(min_occ_y);

                // Drift only rows not already pre-drifted by the previous step
                // (step 0, newly entered frontier rows, and rows with surface lifts).
                unsafe {
                    for gy in row_y_lo..=y_hi {
                        if *grid.row_drifted.add(gy) || row_max_x[gy] == 0 {
                            continue;
                        }
                        let r_lo = x_simd_start.max(row_min_x[gy]);
                        let r_hi = x_simd_end.min(row_max_x[gy]);
                        if r_lo <= r_hi {
                            let base = gy * STRIDE;
                            let mut gx = r_lo;
                            while gx <= r_hi {
                                let idx = base + gx;
                                let nox =
                                    load4_ptr(grid.ox, idx) + load4_ptr(grid.vx, idx) * v_courant;
                                let noy =
                                    load4_ptr(grid.oy, idx) + load4_ptr(grid.vy, idx) * v_courant;
                                store4_ptr(grid.ox, idx, nox);
                                store4_ptr(grid.oy, idx, noy);
                                gx += 4;
                            }
                        }
                        *grid.row_drifted.add(gy) = true;
                    }
                }

                let emit_frame = extended && (step + 1).is_multiple_of(INTERVAL);
                let mut frame = if emit_frame { Some(Vec::new()) } else { None };
                let drift_next = step + 1 < steps;

                let clear_lo = x_simd_start.saturating_sub(1).max(1);
                let clear_hi = x_simd_end;
                zero_range_stride(&mut prev_ix, clear_lo, clear_hi);
                zero_range_stride(&mut prev_iy, clear_lo, clear_hi);

                // Single streaming row pass scanning chunks right-to-left: each
                // chunk needs only lane 0 of the right neighbor (6 carry regs),
                // eliminating both per-row bond arrays and duplicate eval_chunk.
                unsafe {
                    for gy in y_lo..=y_hi {
                        let cur_touched = sweep_pulse_row::<EXTENDED, false>(
                            gy,
                            x_simd_start,
                            x_simd_end,
                            clear_lo,
                            clear_hi,
                            &row_min_x,
                            &row_max_x,
                            &row_has_bed,
                            grid,
                            &mut prev_ix,
                            &mut prev_iy,
                            &mut cur_ix,
                            &mut cur_iy,
                            None,
                            v_courant,
                            v_loss,
                        );
                        if gy > row_y_lo {
                            finalize_row_ptr(
                                gy - 1,
                                x_simd_start,
                                x_simd_end,
                                &row_min_x,
                                &row_max_x,
                                &row_has_support,
                                grid,
                                &prev_ix,
                                &prev_iy,
                                v_courant,
                                drift_next,
                                frame.as_mut(),
                                half_mass,
                                base_cell_x,
                                base_cell_y,
                            );
                        }
                        if cur_touched {
                            std::mem::swap(&mut prev_ix, &mut cur_ix);
                            std::mem::swap(&mut prev_iy, &mut cur_iy);
                        } else {
                            zero_range_stride(&mut prev_ix, clear_lo, clear_hi);
                            zero_range_stride(&mut prev_iy, clear_lo, clear_hi);
                        }
                    }

                    // Finalize the top active row `y_hi`.
                    finalize_row_ptr(
                        y_hi,
                        x_simd_start,
                        x_simd_end,
                        &row_min_x,
                        &row_max_x,
                        &row_has_support,
                        grid,
                        &prev_ix,
                        &prev_iy,
                        v_courant,
                        drift_next,
                        frame.as_mut(),
                        half_mass,
                        base_cell_x,
                        base_cell_y,
                    );
                }

                if let (Some(frame), Some(w)) = (frame, wave.as_mut()) {
                    w.frames.push(frame);
                }
            }
        }

        for (node, &slot) in nodes.iter_mut().zip(&node_slots) {
            node.peak = Vec2::new(peak_x[slot], peak_y[slot]);
            node.strain_sq = strain_sq[slot];
            node.opening_sq = opening_sq[slot];
        }
        work
    });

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
