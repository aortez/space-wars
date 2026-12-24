//! Resolve four neighboring cells together. Cells and joints retain the
//! (x, y) order of Mesh::trace, including the order in which cracks spend work.
use super::*;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering};
use wide::f32x4 as Four;

const FLAG_OPEN: u8 = 0x40;
const FLAG_SPECIAL: u8 = 0x80;

#[cfg(test)]
thread_local! {
    pub(super) static TEST_INJECT_WAVE_PANIC: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    pub(super) static TEST_FORCE_FALLBACK_AFTER_STEP: std::cell::Cell<usize> =
        const { std::cell::Cell::new(usize::MAX) };
    pub(super) static TEST_PARALLEL_JOIN_RUNS: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
    pub(super) static TEST_PARALLEL_BREAKS_RESOLVED: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

const Z: f32 = 0.0;
const M: f32 = f32::from_bits(!0u32);
const LANE_MASKS: [[f32; 4]; 16] = [
    [Z, Z, Z, Z],
    [M, Z, Z, Z],
    [Z, M, Z, Z],
    [M, M, Z, Z],
    [Z, Z, M, Z],
    [M, Z, M, Z],
    [Z, M, M, Z],
    [M, M, M, Z],
    [Z, Z, Z, M],
    [M, Z, Z, M],
    [Z, M, Z, M],
    [M, M, Z, M],
    [Z, Z, M, M],
    [M, Z, M, M],
    [Z, M, M, M],
    [M, M, M, M],
];

#[derive(Default, Clone, Copy)]
struct Cells {
    // Each row holds one component (x, y or spin) for four successive y values.
    u: [Four; 3],
    rate: [Four; 3],
}

#[inline(always)]
fn above(a: Four, b: Four) -> Four {
    #[cfg(target_arch = "aarch64")]
    {
        use core::arch::aarch64::{float32x4_t, vextq_f32};
        // SAFETY: `[f32; 4]` and `float32x4_t` have identical 16-byte layout.
        unsafe {
            let va: float32x4_t = core::mem::transmute(a.to_array());
            let vb: float32x4_t = core::mem::transmute(b.to_array());
            let out: [f32; 4] = core::mem::transmute(vextq_f32::<1>(va, vb));
            Four::from_array(out)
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
            Four::from_array(out)
        }
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    {
        let [_, x, y, z] = a.to_array();
        Four::from_array([x, y, z, b.as_array()[0]])
    }
}

#[inline(always)]
fn below(a: Four, b: Four) -> Four {
    #[cfg(target_arch = "aarch64")]
    {
        use core::arch::aarch64::{float32x4_t, vextq_f32};
        // SAFETY: `[f32; 4]` and `float32x4_t` have identical 16-byte layout.
        unsafe {
            let va: float32x4_t = core::mem::transmute(a.to_array());
            let vb: float32x4_t = core::mem::transmute(b.to_array());
            let out: [f32; 4] = core::mem::transmute(vextq_f32::<3>(va, vb));
            Four::from_array(out)
        }
    }
    #[cfg(target_arch = "x86_64")]
    {
        use core::arch::x86_64::{__m128, _mm_shuffle_ps};
        // SAFETY: SSE2 is baseline on x86_64; `[f32; 4]` and `__m128` share layout.
        unsafe {
            let va: __m128 = core::mem::transmute(a.to_array());
            let vb: __m128 = core::mem::transmute(b.to_array());
            let lo = _mm_shuffle_ps::<0b00_00_11_11>(va, vb);
            let res = _mm_shuffle_ps::<0b10_01_10_00>(lo, vb);
            let out: [f32; 4] = core::mem::transmute(res);
            Four::from_array(out)
        }
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    {
        let [x, y, z, _] = b.to_array();
        Four::from_array([a.as_array()[3], x, y, z])
    }
}

impl Cells {
    #[inline(always)]
    fn upper(self, next: Self) -> Self {
        Self {
            u: [
                above(self.u[0], next.u[0]),
                above(self.u[1], next.u[1]),
                above(self.u[2], next.u[2]),
            ],
            rate: [
                above(self.rate[0], next.rate[0]),
                above(self.rate[1], next.rate[1]),
                above(self.rate[2], next.rate[2]),
            ],
        }
    }

    fn get(&self, lane: usize) -> Node {
        let read = |components: [Four; 3]| {
            let [x, y, spin] = components.map(|c| c.as_array()[lane]);
            Motion {
                v: Vec2::new(x, y),
                spin,
            }
        };
        Node {
            u: read(self.u),
            rate: read(self.rate),
        }
    }

    fn set(&mut self, lane: usize, node: Node) {
        for (components, m) in [(&mut self.u, node.u), (&mut self.rate, node.rate)] {
            for (row, value) in components.iter_mut().zip([m.v.x, m.v.y, m.spin]) {
                row.as_mut_array()[lane] = value;
            }
        }
    }
}

// An open joint cannot break again, but retains its axial stiffness in
// compression. A missing joint also has zero stiffness in every direction.
#[derive(Clone, Copy)]
struct Faces {
    k: [Four; 3],
    price: Four,
}

impl Default for Faces {
    fn default() -> Self {
        Self {
            k: [Four::ZERO; 3],
            price: Four::splat(f32::INFINITY),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Response {
    axial: Four,
    shear: Four,
    bend: Four,
    sample: Four,
    energy: Four,
}

#[derive(Clone, Copy, Default)]
struct HitState {
    strip: usize,
    bottom: Incoming,
    right: Response,
    top: Response,
    ext_h: Four,
    ext_v: Four,
}

#[inline(always)]
fn eval_response<const UP: bool>(
    kx: Four,
    ky: Four,
    kt: Four,
    open_or_missing: Four,
    a: Cells,
    b: Cells,
    h: Four,
    damp: Four,
    dt: Four,
) -> Response {
    let (x, y_raw) = if UP {
        (b.u[1] - a.u[1], a.u[0] - b.u[0])
    } else {
        (b.u[0] - a.u[0], b.u[1] - a.u[1])
    };
    let y = y_raw - h * (a.u[2] + b.u[2]);
    let t = b.u[2] - a.u[2];

    let (rx, ry_raw) = if UP {
        (b.rate[1] - a.rate[1], a.rate[0] - b.rate[0])
    } else {
        (b.rate[0] - a.rate[0], b.rate[1] - a.rate[1])
    };
    let ry = ry_raw - h * (a.rate[2] + b.rate[2]);
    let rt = b.rate[2] - a.rate[2];

    let opening = x.fast_max(Four::ZERO);
    let closing = x.fast_min(Four::ZERO);
    let half = Four::splat(0.5);
    // Preserve scalar rounding. Only the axial terms square first.
    let energy = half * (kx * (opening * opening) + ky * (y * y) + kt * (t * t));
    let squeeze = half * kx * (closing * closing);
    let neg_squeeze = -squeeze;
    let sample = squeeze.simd_gt(energy).select(neg_squeeze, energy);
    let sample = open_or_missing.select(neg_squeeze, sample);

    let axial = kx * (x + damp * rx) * dt;
    let shear = ky * (y + damp * ry) * dt;
    let bend = kt * (t + damp * rt) * dt;
    Response {
        axial,
        shear,
        bend,
        sample,
        energy,
    }
}

#[inline(always)]
fn eval_response_intact<const UP: bool>(
    kx: Four,
    ky: Four,
    kt: Four,
    a: Cells,
    b: Cells,
    h: Four,
    damp: Four,
    dt: Four,
) -> Response {
    let (x, y_raw) = if UP {
        (b.u[1] - a.u[1], a.u[0] - b.u[0])
    } else {
        (b.u[0] - a.u[0], b.u[1] - a.u[1])
    };
    let y = y_raw - h * (a.u[2] + b.u[2]);
    let t = b.u[2] - a.u[2];

    let (rx, ry_raw) = if UP {
        (b.rate[1] - a.rate[1], a.rate[0] - b.rate[0])
    } else {
        (b.rate[0] - a.rate[0], b.rate[1] - a.rate[1])
    };
    let ry = ry_raw - h * (a.rate[2] + b.rate[2]);
    let rt = b.rate[2] - a.rate[2];

    let opening = x.fast_max(Four::ZERO);
    let closing = x.fast_min(Four::ZERO);
    let half = Four::splat(0.5);
    // Preserve scalar rounding. Only the axial terms square first.
    let energy = half * (kx * (opening * opening) + ky * (y * y) + kt * (t * t));
    let squeeze = half * kx * (closing * closing);
    let neg_squeeze = -squeeze;
    let sample = squeeze.simd_gt(energy).select(neg_squeeze, energy);

    let axial = kx * (x + damp * rx) * dt;
    let shear = ky * (y + damp * ry) * dt;
    let bend = kt * (t + damp * rt) * dt;
    Response {
        axial,
        shear,
        bend,
        sample,
        energy,
    }
}

#[inline(always)]
fn release_with_mask(r: &mut Response, open_mask: Four, extension: Four) {
    let closing = extension.simd_lt(Four::ZERO);
    let push = closing.select(r.axial.fast_min(Four::ZERO), Four::ZERO);
    r.axial = open_mask.select(push, r.axial);
    r.shear = open_mask.select(Four::ZERO, r.shear);
    r.bend = open_mask.select(Four::ZERO, r.bend);
}

// Force applied to the receiving neighbor strip (x/y already negated).
#[derive(Clone, Copy, Default)]
struct Incoming {
    fx: Four,
    fy: Four,
    spin: Four,
    sample: Four,
}

// 16-byte hot descriptor per strip (4 strips per 64-byte cache line).
// Uniform intact strips reconstruct `k` from `Wave::base_k` + `LANE_MASKS`,
// touching cold `full_faces` only for damaged strips (`FLAG_SPECIAL`) or on
// the rare fracture path (`energy >= min_price`).
#[derive(Clone, Copy)]
struct CompactStrip {
    right: u32,
    above: u32,
    min_price: f32,
    h_meta: u8,
    v_meta: u8,
    closed_h: u8,
    closed_v: u8,
}

impl CompactStrip {
    #[inline(always)]
    fn is_all_intact(self) -> bool {
        self.h_meta == 0x0F && self.v_meta == 0x0F && self.closed_h == 0x0F && self.closed_v == 0x0F
    }
}

impl Default for CompactStrip {
    fn default() -> Self {
        Self {
            right: 0,
            above: 0,
            min_price: f32::INFINITY,
            h_meta: 0,
            v_meta: 0,
            closed_h: 0,
            closed_v: 0,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Step {
    pub h: f32,
    pub damping: f32,
    pub dt: f32,
    pub mass: f32,
    pub inertia: f32,
}

#[derive(Clone, Copy)]
pub(super) struct ContactProjection {
    pub entry: usize,
    pub normal: Vec2,
    pub arm: f32,
    pub local_mass: f32,
    pub mass: f32,
    pub inertia: f32,
}

#[repr(align(64))]
struct CachePadded<T>(T);

pub(super) struct Wave {
    slots: Vec<(usize, usize)>,
    cells: Vec<Cells>,
    peaks: Vec<Four>,
    compact: Vec<CompactStrip>,
    base_k: [f32; 3],
    // Cold per-strip exact faces (`[horizontal, vertical]`), read only on
    // damaged strips (`FLAG_SPECIAL`) or when a joint breaks.
    full_faces: Vec<[Faces; 2]>,
    strip_joints: Vec<std::ops::Range<usize>>,
    // Compact L1-resident ring buffer indexed by `strip_idx & ring_mask`.
    from_left: Vec<Incoming>,
    ring_mask: usize,
    // Lazily populated double buffers and column-boundary split for 2-thread
    // lock-step wave stepping (`(mid, seam_strips)`).
    cells_next: Vec<Cells>,
    peaks_next: Vec<Four>,
    from_left_r: Vec<Incoming>,
    seam_pos: Vec<u16>,
    seam_right: Vec<Response>,
    par_split: Option<(usize, Vec<usize>)>,
}

impl Wave {
    pub fn new(coords: &[CellCoord], nodes: &[Node], links: &[Joint]) -> Self {
        // Allocate only occupied strips. Index zero supplies a harmless
        // neighbor where the shape ends. Gaps within a strip have no joints.
        let mut slots = Vec::with_capacity(coords.len());
        let mut cells = vec![Cells::default()];
        let mut previous = None;
        for (c, &node) in coords.iter().zip(nodes) {
            let key = (c.x, c.y / 4);
            if previous != Some(key) {
                cells.push(Cells::default());
                previous = Some(key);
            }
            let i = cells.len() - 1;
            let lane = (c.y % 4) as usize;
            cells[i].set(lane, node);
            slots.push((i, lane));
        }
        let n_strips = cells.len();
        let base_k = links
            .iter()
            .find(|l| l.k != [0.0, 0.0, 0.0])
            .map_or([0.0, 0.0, 0.0], |l| l.k);
        let mut compact = vec![CompactStrip::default(); n_strips];
        let mut full_faces = vec![[Faces::default(), Faces::default()]; n_strips];
        let mut strip_joints = vec![0..0; n_strips];
        let mut max_delta = 1usize;
        for (id, link) in links.iter().enumerate() {
            let (i, lane) = slots[link.a];
            let cs = &mut compact[i];
            if strip_joints[i].is_empty() {
                strip_joints[i].start = id;
            }
            strip_joints[i].end = id + 1;
            let bit = 1u8 << lane;
            let (faces, meta, closed) = if link.key.2 {
                if lane == 3 {
                    cs.above = slots[link.b].0 as u32;
                }
                (&mut full_faces[i][1], &mut cs.v_meta, &mut cs.closed_v)
            } else {
                let r = slots[link.b].0;
                cs.right = r as u32;
                debug_assert!(r > i);
                max_delta = max_delta.max(r - i);
                (&mut full_faces[i][0], &mut cs.h_meta, &mut cs.closed_h)
            };
            for (dest, k) in faces.k.iter_mut().zip(link.k) {
                dest.as_mut_array()[lane] = k;
            }
            if link.k == base_k {
                *meta |= bit;
            } else if link.k != [0.0, 0.0, 0.0] {
                *meta |= FLAG_SPECIAL | bit;
            }
            if !link.broken {
                faces.price.as_mut_array()[lane] = link.face.price;
                if link.face.price.is_finite() {
                    *closed |= bit;
                    cs.min_price = cs.min_price.min(link.face.price);
                }
            } else {
                *meta |= FLAG_OPEN;
            }
        }
        let ring_len = (max_delta + 1).next_power_of_two();
        let par_split = find_parallel_split(&compact);
        let (seam_pos, seam_right) = if let Some((mid, ref seam)) = par_split {
            let mut pos = vec![u16::MAX; mid];
            for (k, &strip) in seam.iter().enumerate() {
                pos[strip] = k as u16;
            }
            (pos, vec![Response::default(); seam.len()])
        } else {
            (Vec::new(), Vec::new())
        };
        Self {
            slots,
            cells,
            peaks: vec![Four::ZERO; n_strips],
            compact,
            base_k,
            full_faces,
            strip_joints,
            from_left: vec![Incoming::default(); ring_len],
            ring_mask: ring_len - 1,
            cells_next: Vec::new(),
            peaks_next: Vec::new(),
            from_left_r: Vec::new(),
            seam_pos,
            seam_right,
            par_split,
        }
    }

    pub fn drift(&mut self, dt: f32) {
        let vdt = Four::splat(dt);
        for cells in &mut self.cells {
            cells.u[0] += cells.rate[0] * vdt;
            cells.u[1] += cells.rate[1] * vdt;
            cells.u[2] += cells.rate[2] * vdt;
        }
    }

    pub fn get(&self, index: usize) -> Node {
        let (i, lane) = self.slots[index];
        self.cells[i].get(lane)
    }

    #[cfg(test)]
    pub fn set(&mut self, index: usize, node: Node) {
        let (i, lane) = self.slots[index];
        self.cells[i].set(lane, node);
    }

    #[cfg(test)]
    pub fn take_peak(&mut self, index: usize) -> f32 {
        let (i, lane) = self.slots[index];
        std::mem::take(&mut self.peaks[i].as_mut_array()[lane])
    }

    #[inline(always)]
    fn apply_contact(&mut self, c: ContactProjection) {
        let (i, lane) = self.slots[c.entry];
        let mut n = self.cells[i].get(lane);
        let penetration = n.u.v.dot(c.normal) + c.arm * n.u.spin;
        if penetration > 0. {
            let correction = c.local_mass * penetration;
            n.u.v -= c.normal * (correction / c.mass);
            n.u.spin -= c.arm * correction / c.inertia;
            let approach = c.local_mass * (n.rate.v.dot(c.normal) + c.arm * n.rate.spin).max(0.);
            n.rate.v -= c.normal * (approach / c.mass);
            n.rate.spin -= c.arm * approach / c.inertia;
        }
        self.cells[i].set(lane, n);
    }

    #[cfg(test)]
    pub fn transmit(
        &mut self,
        links: &[Joint],
        step: Step,
        ms: f32,
        burst: &mut Burst,
        open: &mut BTreeSet<Edge>,
    ) {
        if is_exact_pow2(step.mass) {
            self.transmit_step::<false, true, true>(links, step, ms, burst, open);
        } else {
            self.transmit_step::<false, false, true>(links, step, ms, burst, open);
        }
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub fn run_steps(
        &mut self,
        links: &[Joint],
        step: Step,
        contact: ContactProjection,
        first_step: usize,
        count: usize,
        total_steps: usize,
        burst: &mut Burst,
        open: &mut BTreeSet<Edge>,
    ) {
        self.run_frames_inner(
            links,
            step,
            contact,
            first_step,
            count,
            1,
            total_steps,
            burst,
            open,
            |_, _| {},
        );
    }

    /// Run all `frames` intervals of `interval` steps inside a single parallel
    /// region so the helper thread stays hot across frame boundaries without
    /// repeated condvar wakeups, falling back sequentially only on fracturing
    /// steps.
    #[allow(clippy::too_many_arguments)]
    pub fn run_all_frames(
        &mut self,
        cells: &[CellCoord],
        field: &Terrain,
        links: &[Joint],
        step: Step,
        contact: ContactProjection,
        interval: usize,
        frames: usize,
        total_steps: usize,
        burst: &mut Burst,
        open: &mut BTreeSet<Edge>,
    ) {
        let mut frame_bufs: Vec<Vec<(Vec2, f32)>> = Vec::with_capacity(frames);
        self.run_frames_inner(
            links,
            step,
            contact,
            1,
            interval,
            frames,
            total_steps,
            burst,
            open,
            |peaks, slots| {
                frame_bufs.push(
                    cells
                        .iter()
                        .enumerate()
                        .filter_map(|(i, &c)| {
                            let (strip, lane) = slots[i];
                            let load = std::mem::take(&mut peaks[strip].as_mut_array()[lane]);
                            (load.abs() > 0.0001).then(|| (field.cell_center(c), load))
                        })
                        .collect(),
                );
            },
        );
        burst.frames.extend(frame_bufs);
    }

    #[allow(clippy::too_many_arguments)]
    fn run_frames_inner(
        &mut self,
        links: &[Joint],
        step: Step,
        contact: ContactProjection,
        first_step: usize,
        interval: usize,
        frames: usize,
        total_steps: usize,
        burst: &mut Burst,
        open: &mut BTreeSet<Edge>,
        mut on_frame: impl FnMut(&mut [Four], &[(usize, usize)]) + Send,
    ) {
        let pow2_mass = is_exact_pow2(step.mass);
        let total_count = interval * frames;
        if total_count > 0 && self.par_split.is_some() && engine_core::parallel::enabled() {
            if pow2_mass {
                self.run_frames_parallel::<true>(
                    links,
                    step,
                    contact,
                    first_step,
                    interval,
                    total_count,
                    total_steps,
                    burst,
                    open,
                    &mut on_frame,
                );
            } else {
                self.run_frames_parallel::<false>(
                    links,
                    step,
                    contact,
                    first_step,
                    interval,
                    total_count,
                    total_steps,
                    burst,
                    open,
                    &mut on_frame,
                );
            }
            return;
        }
        self.run_frames_seq(
            links,
            step,
            contact,
            first_step,
            0,
            interval,
            total_count,
            total_steps,
            pow2_mass,
            burst,
            open,
            &mut on_frame,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn run_frames_seq(
        &mut self,
        links: &[Joint],
        step: Step,
        contact: ContactProjection,
        first_step: usize,
        step_offset: usize,
        interval: usize,
        total_count: usize,
        total_steps: usize,
        pow2_mass: bool,
        burst: &mut Burst,
        open: &mut BTreeSet<Edge>,
        on_frame: &mut (impl FnMut(&mut [Four], &[(usize, usize)]) + Send),
    ) {
        let mut can_break = refresh_min_prices(
            &mut self.compact,
            &self.full_faces,
            burst.fracture,
            burst.work,
        );
        for k in 0..total_count {
            let cur_step = first_step + k;
            let ms = cur_step as f32 * step.dt * 1000.;
            self.apply_contact(contact);
            let drift_next = cur_step < total_steps;
            let prev_breaks = burst.breaks.len();
            match (drift_next, pow2_mass, can_break) {
                (true, true, true) => {
                    self.transmit_step::<true, true, true>(links, step, ms, burst, open)
                }
                (false, true, true) => {
                    self.transmit_step::<false, true, true>(links, step, ms, burst, open)
                }
                (true, false, true) => {
                    self.transmit_step::<true, false, true>(links, step, ms, burst, open)
                }
                (false, false, true) => {
                    self.transmit_step::<false, false, true>(links, step, ms, burst, open)
                }
                (true, true, false) => {
                    self.transmit_step::<true, true, false>(links, step, ms, burst, open)
                }
                (false, true, false) => {
                    self.transmit_step::<false, true, false>(links, step, ms, burst, open)
                }
                (true, false, false) => {
                    self.transmit_step::<true, false, false>(links, step, ms, burst, open)
                }
                (false, false, false) => {
                    self.transmit_step::<false, false, false>(links, step, ms, burst, open)
                }
            }
            if can_break && burst.breaks.len() != prev_breaks {
                can_break = refresh_min_prices(
                    &mut self.compact,
                    &self.full_faces,
                    burst.fracture,
                    burst.work,
                );
            }
            if interval > 0 && (step_offset + k + 1).is_multiple_of(interval) {
                on_frame(&mut self.peaks, &self.slots);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn run_frames_parallel<const POW2_MASS: bool>(
        &mut self,
        links: &[Joint],
        step: Step,
        contact: ContactProjection,
        first_step: usize,
        interval: usize,
        total_count: usize,
        total_steps: usize,
        burst: &mut Burst,
        open: &mut BTreeSet<Edge>,
        on_frame: &mut (impl FnMut(&mut [Four], &[(usize, usize)]) + Send),
    ) {
        let n = self.compact.len();
        if self.cells_next.len() != n {
            self.cells_next.resize(n, Cells::default());
            self.peaks_next.resize(n, Four::ZERO);
            self.from_left_r
                .resize(self.ring_mask + 1, Incoming::default());
        }
        let Some((mid, seam)) = self.par_split.as_ref() else {
            self.run_frames_seq(
                links,
                step,
                contact,
                first_step,
                0,
                interval,
                total_count,
                total_steps,
                POW2_MASS,
                burst,
                open,
                on_frame,
            );
            return;
        };
        let mid = *mid;
        let initial_can_break = refresh_min_prices(
            &mut self.compact,
            &self.full_faces,
            burst.fracture,
            burst.work,
        );

        #[cfg(test)]
        let force_fallback_after = TEST_FORCE_FALLBACK_AFTER_STEP.with(std::cell::Cell::get);
        #[cfg(not(test))]
        let force_fallback_after = usize::MAX;

        if force_fallback_after == 0 {
            self.run_frames_seq(
                links,
                step,
                contact,
                first_step,
                0,
                interval,
                total_count,
                total_steps,
                POW2_MASS,
                burst,
                open,
                on_frame,
            );
            return;
        }

        // Separate Thread 0 and Thread 1 atomics onto distinct 64-byte
        // cache lines to eliminate false sharing across step barriers.
        let go = CachePadded((AtomicUsize::new(0), AtomicU8::new(0), AtomicU32::new(0)));
        let done = CachePadded((AtomicUsize::new(0), AtomicBool::new(false)));

        #[derive(Copy, Clone)]
        struct WavePtrs {
            cells: [*mut Cells; 2],
            peaks: [*mut Four; 2],
            fl_l: *mut Incoming,
            fl_r: *mut Incoming,
            compact: *mut CompactStrip,
            full: *mut [Faces; 2],
            seam_pos: *const u16,
            seam_right: *mut Response,
        }
        // SAFETY: Thread 0 exclusively writes `dst[1..mid]`, `fl_l`, and
        // `seam_right`, while Thread 1 exclusively writes `dst[mid..n]` and
        // `fl_r`. Both only read `src[0..n]`, `compact`, and `full` during
        // the parallel region; Thread 0 updates `src` (contact), `fl_r`
        // (seam), `compact`/`full` (in-place fracturing step), and `peaks`
        // (on frame boundaries) strictly while Thread 1 is parked before
        // `go.0.0.store(seq, Release)` and inspects results only after
        // `done.0.0.load(Acquire) == seq`.
        unsafe impl Send for WavePtrs {}
        unsafe impl Sync for WavePtrs {}

        let ptrs = WavePtrs {
            cells: [self.cells.as_mut_ptr(), self.cells_next.as_mut_ptr()],
            peaks: [self.peaks.as_mut_ptr(), self.peaks_next.as_mut_ptr()],
            fl_l: self.from_left.as_mut_ptr(),
            fl_r: self.from_left_r.as_mut_ptr(),
            compact: self.compact.as_mut_ptr(),
            full: self.full_faces.as_mut_ptr(),
            seam_pos: self.seam_pos.as_ptr(),
            seam_right: self.seam_right.as_mut_ptr(),
        };
        let ring_mask = self.ring_mask;
        let ring_len = ring_mask + 1;
        let base_k = self.base_k;
        let slots: &[(usize, usize)] = &self.slots;
        let strip_joints: &[std::ops::Range<usize>] = &self.strip_joints;
        let seam_slice: &[usize] = seam;
        let work = burst.work;
        #[cfg(test)]
        let inject_panic = TEST_INJECT_WAVE_PANIC.with(std::cell::Cell::get);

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

        let joined = engine_core::parallel::try_join(
            || {
                #[cfg(test)]
                TEST_PARALLEL_JOIN_RUNS.with(|c| c.set(c.get() + 1));
                let ptrs = ptrs;
                let _finish = FinishGuard(&go.0.0);
                let mut src_idx = 0usize;
                let mut seq = 0usize;
                let mut cur_s = 0usize;
                let mut can_break = initial_can_break;
                while cur_s < total_count {
                    if cur_s >= force_fallback_after {
                        break;
                    }
                    let cur_step = first_step + cur_s;
                    let drift_next = cur_step < total_steps;
                    let dst_idx = src_idx ^ 1;
                    let fracture = burst.fracture;
                    // SAFETY: Thread 1 is parked at `go` and does not read
                    // `src_idx`, `fl_r`, `compact`, `full`, or `seam_right`
                    // until `go` advances.
                    let seam_broke = unsafe {
                        apply_contact_ptr(ptrs.cells[src_idx], slots, contact);
                        if can_break {
                            seed_seam::<true>(
                                seam_slice,
                                ptrs.cells[src_idx],
                                ptrs.compact,
                                ptrs.full,
                                ptrs.fl_r,
                                ptrs.seam_right,
                                ring_mask,
                                base_k,
                                step,
                                fracture,
                                work,
                            )
                        } else {
                            seed_seam::<false>(
                                seam_slice,
                                ptrs.cells[src_idx],
                                ptrs.compact,
                                ptrs.full,
                                ptrs.fl_r,
                                ptrs.seam_right,
                                ring_mask,
                                base_k,
                                step,
                                fracture,
                                work,
                            )
                        }
                    };
                    let broke = if seam_broke {
                        true
                    } else {
                        seq += 1;
                        go.0.1.store(
                            (src_idx as u8) | ((drift_next as u8) << 1) | ((can_break as u8) << 2),
                            Ordering::Relaxed,
                        );
                        go.0.2.store(fracture.to_bits(), Ordering::Relaxed);
                        go.0.0.store(seq, Ordering::Release);
                        let hit_l = unsafe {
                            match (drift_next, can_break) {
                                (true, true) => {
                                    sweep_range_double_buf::<true, POW2_MASS, true, true>(
                                        1,
                                        mid,
                                        mid,
                                        Four::ZERO,
                                        Four::ZERO,
                                        Four::ZERO,
                                        Four::ZERO,
                                        ptrs.cells[src_idx],
                                        ptrs.cells[dst_idx],
                                        ptrs.peaks[src_idx],
                                        ptrs.peaks[dst_idx],
                                        ptrs.compact,
                                        ptrs.full,
                                        ptrs.fl_l,
                                        ring_mask,
                                        base_k,
                                        step,
                                        fracture,
                                        work,
                                        ptrs.seam_pos,
                                        ptrs.seam_right,
                                    )
                                }
                                (false, true) => {
                                    sweep_range_double_buf::<false, POW2_MASS, true, true>(
                                        1,
                                        mid,
                                        mid,
                                        Four::ZERO,
                                        Four::ZERO,
                                        Four::ZERO,
                                        Four::ZERO,
                                        ptrs.cells[src_idx],
                                        ptrs.cells[dst_idx],
                                        ptrs.peaks[src_idx],
                                        ptrs.peaks[dst_idx],
                                        ptrs.compact,
                                        ptrs.full,
                                        ptrs.fl_l,
                                        ring_mask,
                                        base_k,
                                        step,
                                        fracture,
                                        work,
                                        ptrs.seam_pos,
                                        ptrs.seam_right,
                                    )
                                }
                                (true, false) => {
                                    sweep_range_double_buf::<true, POW2_MASS, true, false>(
                                        1,
                                        mid,
                                        mid,
                                        Four::ZERO,
                                        Four::ZERO,
                                        Four::ZERO,
                                        Four::ZERO,
                                        ptrs.cells[src_idx],
                                        ptrs.cells[dst_idx],
                                        ptrs.peaks[src_idx],
                                        ptrs.peaks[dst_idx],
                                        ptrs.compact,
                                        ptrs.full,
                                        ptrs.fl_l,
                                        ring_mask,
                                        base_k,
                                        step,
                                        fracture,
                                        work,
                                        ptrs.seam_pos,
                                        ptrs.seam_right,
                                    )
                                }
                                (false, false) => {
                                    sweep_range_double_buf::<false, POW2_MASS, true, false>(
                                        1,
                                        mid,
                                        mid,
                                        Four::ZERO,
                                        Four::ZERO,
                                        Four::ZERO,
                                        Four::ZERO,
                                        ptrs.cells[src_idx],
                                        ptrs.cells[dst_idx],
                                        ptrs.peaks[src_idx],
                                        ptrs.peaks[dst_idx],
                                        ptrs.compact,
                                        ptrs.full,
                                        ptrs.fl_l,
                                        ring_mask,
                                        base_k,
                                        step,
                                        fracture,
                                        work,
                                        ptrs.seam_pos,
                                        ptrs.seam_right,
                                    )
                                }
                            }
                        };
                        #[cfg(test)]
                        if inject_panic == 1 {
                            panic!("injected shatter wave caller panic");
                        }
                        let d = loop {
                            let v = done.0.0.load(Ordering::Acquire);
                            if v >= seq {
                                break v;
                            }
                            std::hint::spin_loop();
                        };
                        if d == usize::MAX {
                            // Helper panicked; exit without consuming partial
                            // output so `try_join` propagates the helper panic.
                            break;
                        }
                        hit_l || done.0.1.load(Ordering::Relaxed)
                    };

                    if broke {
                        #[cfg(test)]
                        TEST_PARALLEL_BREAKS_RESOLVED.with(|c| c.set(c.get() + 1));
                        // Thread 1 is parked at `go`; resolve this fracturing
                        // step sequentially in place on `src_idx` without
                        // tearing down `try_join`.
                        let ms = cur_step as f32 * step.dt * 1000.;
                        unsafe {
                            let cells_s = std::slice::from_raw_parts_mut(ptrs.cells[src_idx], n);
                            let peaks_s = std::slice::from_raw_parts_mut(ptrs.peaks[src_idx], n);
                            let compact_s = std::slice::from_raw_parts_mut(ptrs.compact, n);
                            let full_s = std::slice::from_raw_parts_mut(ptrs.full, n);
                            let fl_l_s = std::slice::from_raw_parts_mut(ptrs.fl_l, ring_len);
                            let fl_r_s = std::slice::from_raw_parts_mut(ptrs.fl_r, ring_len);
                            fl_l_s.fill(Incoming::default());
                            fl_r_s.fill(Incoming::default());
                            if drift_next {
                                transmit_step_slices::<true, POW2_MASS, true>(
                                    cells_s,
                                    peaks_s,
                                    compact_s,
                                    full_s,
                                    fl_l_s,
                                    strip_joints,
                                    slots,
                                    ring_mask,
                                    base_k,
                                    links,
                                    step,
                                    ms,
                                    burst,
                                    open,
                                );
                            } else {
                                transmit_step_slices::<false, POW2_MASS, true>(
                                    cells_s,
                                    peaks_s,
                                    compact_s,
                                    full_s,
                                    fl_l_s,
                                    strip_joints,
                                    slots,
                                    ring_mask,
                                    base_k,
                                    links,
                                    step,
                                    ms,
                                    burst,
                                    open,
                                );
                            }
                            can_break =
                                refresh_min_prices(compact_s, full_s, burst.fracture, burst.work);
                        }
                        cur_s += 1;
                    } else {
                        src_idx = dst_idx;
                        cur_s += 1;
                    }

                    if interval > 0 && cur_s.is_multiple_of(interval) {
                        // SAFETY: Thread 1 is parked at `go`; Thread 0 has
                        // exclusive access to `peaks[src_idx]`.
                        let peaks_slice =
                            unsafe { std::slice::from_raw_parts_mut(ptrs.peaks[src_idx], n) };
                        on_frame(peaks_slice, slots);
                    }
                }
                (cur_s, src_idx)
            },
            || {
                let ptrs = ptrs;
                let mut abort_guard = WorkerAbortGuard(&done.0.0, false);
                let mut expected = 1usize;
                loop {
                    let g = loop {
                        let v = go.0.0.load(Ordering::Acquire);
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
                        panic!("injected shatter wave helper panic");
                    }
                    let flags = go.0.1.load(Ordering::Relaxed);
                    let src_idx = (flags & 1) as usize;
                    let dst_idx = src_idx ^ 1;
                    let drift_next = (flags & 2) != 0;
                    let can_break = (flags & 4) != 0;
                    let fracture = f32::from_bits(go.0.2.load(Ordering::Relaxed));
                    let hit_r = unsafe {
                        match (drift_next, can_break) {
                            (true, true) => sweep_range_double_buf::<true, POW2_MASS, false, true>(
                                mid,
                                n,
                                n,
                                Four::ZERO,
                                Four::splat(-0.0),
                                Four::ZERO,
                                Four::splat(-0.0),
                                ptrs.cells[src_idx],
                                ptrs.cells[dst_idx],
                                ptrs.peaks[src_idx],
                                ptrs.peaks[dst_idx],
                                ptrs.compact,
                                ptrs.full,
                                ptrs.fl_r,
                                ring_mask,
                                base_k,
                                step,
                                fracture,
                                work,
                                core::ptr::null(),
                                core::ptr::null(),
                            ),
                            (false, true) => {
                                sweep_range_double_buf::<false, POW2_MASS, false, true>(
                                    mid,
                                    n,
                                    n,
                                    Four::ZERO,
                                    Four::splat(-0.0),
                                    Four::ZERO,
                                    Four::splat(-0.0),
                                    ptrs.cells[src_idx],
                                    ptrs.cells[dst_idx],
                                    ptrs.peaks[src_idx],
                                    ptrs.peaks[dst_idx],
                                    ptrs.compact,
                                    ptrs.full,
                                    ptrs.fl_r,
                                    ring_mask,
                                    base_k,
                                    step,
                                    fracture,
                                    work,
                                    core::ptr::null(),
                                    core::ptr::null(),
                                )
                            }
                            (true, false) => {
                                sweep_range_double_buf::<true, POW2_MASS, false, false>(
                                    mid,
                                    n,
                                    n,
                                    Four::ZERO,
                                    Four::splat(-0.0),
                                    Four::ZERO,
                                    Four::splat(-0.0),
                                    ptrs.cells[src_idx],
                                    ptrs.cells[dst_idx],
                                    ptrs.peaks[src_idx],
                                    ptrs.peaks[dst_idx],
                                    ptrs.compact,
                                    ptrs.full,
                                    ptrs.fl_r,
                                    ring_mask,
                                    base_k,
                                    step,
                                    fracture,
                                    work,
                                    core::ptr::null(),
                                    core::ptr::null(),
                                )
                            }
                            (false, false) => {
                                sweep_range_double_buf::<false, POW2_MASS, false, false>(
                                    mid,
                                    n,
                                    n,
                                    Four::ZERO,
                                    Four::splat(-0.0),
                                    Four::ZERO,
                                    Four::splat(-0.0),
                                    ptrs.cells[src_idx],
                                    ptrs.cells[dst_idx],
                                    ptrs.peaks[src_idx],
                                    ptrs.peaks[dst_idx],
                                    ptrs.compact,
                                    ptrs.full,
                                    ptrs.fl_r,
                                    ring_mask,
                                    base_k,
                                    step,
                                    fracture,
                                    work,
                                    core::ptr::null(),
                                    core::ptr::null(),
                                )
                            }
                        }
                    };
                    done.0.1.store(hit_r, Ordering::Relaxed);
                    done.0.0.store(expected, Ordering::Release);
                    expected += 1;
                }
            },
        )
        .ok();

        let Some(((cur_s, src_idx), ())) = joined else {
            self.run_frames_seq(
                links,
                step,
                contact,
                first_step,
                0,
                interval,
                total_count,
                total_steps,
                POW2_MASS,
                burst,
                open,
                on_frame,
            );
            return;
        };
        if src_idx == 1 {
            std::mem::swap(&mut self.cells, &mut self.cells_next);
            std::mem::swap(&mut self.peaks, &mut self.peaks_next);
        }
        if cur_s < total_count {
            self.run_frames_seq(
                links,
                step,
                contact,
                first_step + cur_s,
                cur_s,
                interval,
                total_count - cur_s,
                total_steps,
                POW2_MASS,
                burst,
                open,
                on_frame,
            );
        }
    }

    #[cold]
    #[inline(never)]
    fn recompute_min_price(faces: &[Faces; 2], fracture: f32, work: f32) -> f32 {
        let mut mp = f32::INFINITY;
        for f in faces {
            for &p in f.price.as_array() {
                if p < mp && fracture + p <= work {
                    mp = p;
                }
            }
        }
        mp
    }

    #[cold]
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn break_both(
        cs: &mut CompactStrip,
        faces: &mut [Faces; 2],
        strip_links: &[Joint],
        slots: &[(usize, usize)],
        right_energy: Four,
        top_energy: Four,
        ms: f32,
        burst: &mut Burst,
        open: &mut BTreeSet<Edge>,
    ) -> CompactStrip {
        for link in strip_links {
            let lane = slots[link.a].1;
            let (energy, price, meta, closed) = if link.key.2 {
                (
                    top_energy.as_array()[lane],
                    &mut faces[1].price.as_mut_array()[lane],
                    &mut cs.v_meta,
                    &mut cs.closed_v,
                )
            } else {
                (
                    right_energy.as_array()[lane],
                    &mut faces[0].price.as_mut_array()[lane],
                    &mut cs.h_meta,
                    &mut cs.closed_h,
                )
            };
            if energy >= *price && burst.fracture + *price <= burst.work {
                burst.fracture += *price;
                burst.breaks.push(Split {
                    face: Face {
                        energy,
                        ..link.face
                    },
                    ms,
                });
                open.insert(link.key);
                *price = f32::INFINITY;
                *meta |= FLAG_OPEN;
                *closed &= !(1u8 << lane);
            }
        }
        cs.min_price = Self::recompute_min_price(faces, burst.fracture, burst.work);
        *cs
    }

    #[inline(always)]
    fn transmit_step<const DRIFT_NEXT: bool, const POW2_MASS: bool, const CAN_BREAK: bool>(
        &mut self,
        links: &[Joint],
        step: Step,
        ms: f32,
        burst: &mut Burst,
        open: &mut BTreeSet<Edge>,
    ) {
        transmit_step_slices::<DRIFT_NEXT, POW2_MASS, CAN_BREAK>(
            &mut self.cells,
            &mut self.peaks,
            &mut self.compact,
            &mut self.full_faces,
            &mut self.from_left,
            &self.strip_joints,
            &self.slots,
            self.ring_mask,
            self.base_k,
            links,
            step,
            ms,
            burst,
            open,
        );
    }
}

fn refresh_min_prices(
    compact: &mut [CompactStrip],
    full_faces: &[[Faces; 2]],
    fracture: f32,
    work: f32,
) -> bool {
    let mut any_breakable = false;
    for (cs, faces) in compact.iter_mut().zip(full_faces.iter()).skip(1) {
        if cs.min_price.is_finite() {
            if !(fracture + cs.min_price <= work) {
                cs.min_price = Wave::recompute_min_price(faces, fracture, work);
            }
            if cs.min_price.is_finite() {
                any_breakable = true;
            }
        }
    }
    any_breakable
}

#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn step_strip_slow_slices<const DRIFT_NEXT: bool, const POW2_MASS: bool>(
    cells: &mut [Cells],
    peaks: &mut [Four],
    compact: &mut [CompactStrip],
    full_faces: &mut [[Faces; 2]],
    from_left: &mut [Incoming],
    strip_joints: &[std::ops::Range<usize>],
    slots: &[(usize, usize)],
    ring_mask: usize,
    hit: HitState,
    links: &[Joint],
    step: Step,
    ms: f32,
    burst: &mut Burst,
    open: &mut BTreeSet<Edge>,
) -> Incoming {
    let i = hit.strip;
    let bottom = hit.bottom;
    let mut right = hit.right;
    let mut top = hit.top;
    let dt = Four::splat(step.dt);
    let h = Four::splat(step.h);
    let mass_or_inv = Four::splat(if POW2_MASS {
        1.0 / step.mass
    } else {
        step.mass
    });
    let inertia = Four::splat(step.inertia);

    let updated = Wave::break_both(
        &mut compact[i],
        &mut full_faces[i],
        &links[strip_joints[i].clone()],
        slots,
        right.energy,
        top.energy,
        ms,
        burst,
        open,
    );
    if (updated.h_meta & FLAG_OPEN) != 0 {
        let om = Four::from_array(LANE_MASKS[(!updated.closed_h & 0x0F) as usize]);
        release_with_mask(&mut right, om, hit.ext_h);
    }
    if (updated.v_meta & FLAG_OPEN) != 0 {
        let om = Four::from_array(LANE_MASKS[(!updated.closed_v & 0x0F) as usize]);
        release_with_mask(&mut top, om, hit.ext_v);
    }

    let right_idx = updated.right as usize;
    let left = std::mem::take(&mut from_left[i & ring_mask]);
    let h_top_shear = h * top.shear;
    let next = Incoming {
        fx: top.shear,
        fy: -top.axial,
        spin: h_top_shear - top.bend,
        sample: top.sample,
    };
    let down = Incoming {
        fx: below(bottom.fx, next.fx),
        fy: below(bottom.fy, next.fy),
        spin: below(bottom.spin, next.spin),
        sample: below(bottom.sample, next.sample),
    };
    let h_right_shear = h * right.shear;
    if right_idx != 0 {
        from_left[right_idx & ring_mask] = Incoming {
            fx: -right.axial,
            fy: -right.shear,
            spin: h_right_shear - right.bend,
            sample: right.sample,
        };
    }
    let mut peak = peaks[i];
    let mut peak_abs = peak.abs();
    for sample in [left.sample, down.sample, right.sample, top.sample] {
        let s_abs = sample.abs();
        peak = s_abs.simd_gt(peak_abs).select(sample, peak);
        peak_abs = peak_abs.fast_max(s_abs);
    }
    peaks[i] = peak;
    let x = left.fx + down.fx + right.axial - top.shear;
    let y = left.fy + down.fy + right.shear + top.axial;
    let spin = left.spin + down.spin + (h_right_shear + right.bend) + (h_top_shear + top.bend);
    let row = &mut cells[i];
    if POW2_MASS {
        row.rate[0] += x * mass_or_inv;
        row.rate[1] += y * mass_or_inv;
    } else {
        row.rate[0] += x / mass_or_inv;
        row.rate[1] += y / mass_or_inv;
    }
    row.rate[2] += spin / inertia;
    if DRIFT_NEXT {
        row.u[0] += row.rate[0] * dt;
        row.u[1] += row.rate[1] * dt;
        row.u[2] += row.rate[2] * dt;
    }
    next
}

/// Call-free hot sweep from `start..n`. Computes both faces before a single
/// combined fracture check so LLVM keeps all force math above the branch,
/// avoiding NEON-to-GPR serialization stalls and ABI register clobbers.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn transmit_fast_slices<const DRIFT_NEXT: bool, const POW2_MASS: bool, const CAN_BREAK: bool>(
    cells: &mut [Cells],
    peaks: &mut [Four],
    compact: &[CompactStrip],
    full_faces: &[[Faces; 2]],
    from_left: &mut [Incoming],
    ring_mask: usize,
    base_k: [f32; 3],
    start: usize,
    mut b_fx: Four,
    mut b_fy: Four,
    mut b_spin: Four,
    mut b_sample: Four,
    step: Step,
    out_hit: &mut HitState,
) -> bool {
    let n = compact.len();
    if start >= n {
        return false;
    }
    assert!(cells.len() >= n && peaks.len() >= n && full_faces.len() >= n);
    assert!(from_left.len() == ring_mask + 1);

    let dt = Four::splat(step.dt);
    let damp = Four::splat(step.damping);
    let h = Four::splat(step.h);
    let mass_or_inv = Four::splat(if POW2_MASS {
        1.0 / step.mass
    } else {
        step.mass
    });
    let inertia = Four::splat(step.inertia);
    let v_kx = Four::splat(base_k[0]);
    let v_ky = Four::splat(base_k[1]);
    let v_kt = Four::splat(base_k[2]);

    let cells_ptr = cells.as_mut_ptr();
    let peaks_ptr = peaks.as_mut_ptr();
    let compact_ptr = compact.as_ptr();
    let full_ptr = full_faces.as_ptr();
    let fl_ptr = from_left.as_mut_ptr();

    // SAFETY: `n == compact.len() <= cells.len(), peaks.len(), full_faces.len()`;
    // all `cs.right` and `cs.above` are valid strip indices `< n` constructed
    // in `Wave::new`; `idx & ring_mask < from_left.len()`.
    unsafe {
        for i in start..n {
            let cs = *compact_ptr.add(i);
            let right_idx = cs.right as usize;
            let above_idx = cs.above as usize;
            let a = *cells_ptr.add(i);

            let (right, top) = if cs.is_all_intact() {
                let b = *cells_ptr.add(right_idx);
                let right = eval_response_intact::<false>(v_kx, v_ky, v_kt, a, b, h, damp, dt);
                let ext_h = if CAN_BREAK {
                    b.u[0] - a.u[0]
                } else {
                    Four::ZERO
                };
                let c = a.upper(*cells_ptr.add(above_idx));
                let top = eval_response_intact::<true>(v_kx, v_ky, v_kt, a, c, h, damp, dt);
                if CAN_BREAK {
                    let min_p = Four::splat(cs.min_price);
                    if (right.energy.simd_ge(min_p) | top.energy.simd_ge(min_p)).any() {
                        *out_hit = HitState {
                            strip: i,
                            bottom: Incoming {
                                fx: b_fx,
                                fy: b_fy,
                                spin: b_spin,
                                sample: b_sample,
                            },
                            right,
                            top,
                            ext_h,
                            ext_v: c.u[1] - a.u[1],
                        };
                        return true;
                    }
                }
                (right, top)
            } else {
                let b = *cells_ptr.add(right_idx);
                let h_open = Four::from_array(LANE_MASKS[(!cs.closed_h & 0x0F) as usize]);
                let (hkx, hky, hkt) = if (cs.h_meta & FLAG_SPECIAL) == 0 {
                    let mask = Four::from_array(LANE_MASKS[(cs.h_meta & 0x0F) as usize]);
                    (v_kx & mask, v_ky & mask, v_kt & mask)
                } else {
                    let f = &(*full_ptr.add(i))[0];
                    (f.k[0], f.k[1], f.k[2])
                };
                let mut right = eval_response::<false>(hkx, hky, hkt, h_open, a, b, h, damp, dt);
                let ext_h = b.u[0] - a.u[0];
                if !CAN_BREAK && (cs.h_meta & FLAG_OPEN) != 0 {
                    release_with_mask(&mut right, h_open, ext_h);
                }

                let c = a.upper(*cells_ptr.add(above_idx));
                let v_open = Four::from_array(LANE_MASKS[(!cs.closed_v & 0x0F) as usize]);
                let (vkx, vky, vkt) = if (cs.v_meta & FLAG_SPECIAL) == 0 {
                    let mask = Four::from_array(LANE_MASKS[(cs.v_meta & 0x0F) as usize]);
                    (v_kx & mask, v_ky & mask, v_kt & mask)
                } else {
                    let f = &(*full_ptr.add(i))[1];
                    (f.k[0], f.k[1], f.k[2])
                };
                let mut top = eval_response::<true>(vkx, vky, vkt, v_open, a, c, h, damp, dt);
                let ext_v = c.u[1] - a.u[1];

                if CAN_BREAK {
                    let min_p = Four::splat(cs.min_price);
                    if (right.energy.simd_ge(min_p) | top.energy.simd_ge(min_p)).any() {
                        *out_hit = HitState {
                            strip: i,
                            bottom: Incoming {
                                fx: b_fx,
                                fy: b_fy,
                                spin: b_spin,
                                sample: b_sample,
                            },
                            right,
                            top,
                            ext_h,
                            ext_v,
                        };
                        return true;
                    }
                    if ((cs.h_meta | cs.v_meta) & FLAG_OPEN) != 0 {
                        if (cs.h_meta & FLAG_OPEN) != 0 {
                            release_with_mask(&mut right, h_open, ext_h);
                        }
                        if (cs.v_meta & FLAG_OPEN) != 0 {
                            release_with_mask(&mut top, v_open, ext_v);
                        }
                    }
                } else if (cs.v_meta & FLAG_OPEN) != 0 {
                    release_with_mask(&mut top, v_open, ext_v);
                }
                (right, top)
            };

            // Scatter once per cell in original order (left, below, right,
            // above). Keep the first signed peak on a tie.
            let fl_slot = fl_ptr.add(i & ring_mask);
            let left = *fl_slot;
            *fl_slot = Incoming::default();
            let h_top_shear = h * top.shear;
            let n_fx = top.shear;
            let n_fy = -top.axial;
            let n_spin = h_top_shear - top.bend;
            let n_sample = top.sample;
            let d_fx = below(b_fx, n_fx);
            let d_fy = below(b_fy, n_fy);
            let d_spin = below(b_spin, n_spin);
            let d_sample = below(b_sample, n_sample);
            b_fx = n_fx;
            b_fy = n_fy;
            b_spin = n_spin;
            b_sample = n_sample;

            let h_right_shear = h * right.shear;
            if right_idx != 0 {
                *fl_ptr.add(right_idx & ring_mask) = Incoming {
                    fx: -right.axial,
                    fy: -right.shear,
                    spin: h_right_shear - right.bend,
                    sample: right.sample,
                };
            }

            let mut peak = *peaks_ptr.add(i);
            let mut peak_abs = peak.abs();
            let l_abs = left.sample.abs();
            peak = l_abs.simd_gt(peak_abs).select(left.sample, peak);
            peak_abs = peak_abs.fast_max(l_abs);
            let d_abs = d_sample.abs();
            peak = d_abs.simd_gt(peak_abs).select(d_sample, peak);
            peak_abs = peak_abs.fast_max(d_abs);
            let r_abs = right.sample.abs();
            peak = r_abs.simd_gt(peak_abs).select(right.sample, peak);
            peak_abs = peak_abs.fast_max(r_abs);
            let t_abs = top.sample.abs();
            peak = t_abs.simd_gt(peak_abs).select(top.sample, peak);
            *peaks_ptr.add(i) = peak;

            let x = left.fx + d_fx + right.axial - top.shear;
            let y = left.fy + d_fy + right.shear + top.axial;
            let spin = left.spin + d_spin + (h_right_shear + right.bend) + (h_top_shear + top.bend);
            let row = &mut *cells_ptr.add(i);
            if POW2_MASS {
                row.rate[0] += x * mass_or_inv;
                row.rate[1] += y * mass_or_inv;
            } else {
                row.rate[0] += x / mass_or_inv;
                row.rate[1] += y / mass_or_inv;
            }
            row.rate[2] += spin / inertia;
            if DRIFT_NEXT {
                row.u[0] += row.rate[0] * dt;
                row.u[1] += row.rate[1] * dt;
                row.u[2] += row.rate[2] * dt;
            }
        }
    }
    false
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn transmit_step_slices<const DRIFT_NEXT: bool, const POW2_MASS: bool, const CAN_BREAK: bool>(
    cells: &mut [Cells],
    peaks: &mut [Four],
    compact: &mut [CompactStrip],
    full_faces: &mut [[Faces; 2]],
    from_left: &mut [Incoming],
    strip_joints: &[std::ops::Range<usize>],
    slots: &[(usize, usize)],
    ring_mask: usize,
    base_k: [f32; 3],
    links: &[Joint],
    step: Step,
    ms: f32,
    burst: &mut Burst,
    open: &mut BTreeSet<Edge>,
) {
    let mut start = 1usize;
    let mut bottom = Incoming::default();
    let mut hit = HitState::default();
    while start < compact.len() {
        if !transmit_fast_slices::<DRIFT_NEXT, POW2_MASS, CAN_BREAK>(
            cells,
            peaks,
            compact,
            full_faces,
            from_left,
            ring_mask,
            base_k,
            start,
            bottom.fx,
            bottom.fy,
            bottom.spin,
            bottom.sample,
            step,
            &mut hit,
        ) {
            break;
        }
        bottom = step_strip_slow_slices::<DRIFT_NEXT, POW2_MASS>(
            cells,
            peaks,
            compact,
            full_faces,
            from_left,
            strip_joints,
            slots,
            ring_mask,
            hit,
            links,
            step,
            ms,
            burst,
            open,
        );
        start = hit.strip + 1;
    }
}

#[inline(always)]
fn is_exact_pow2(v: f32) -> bool {
    v > 0.0 && v.is_finite() && (v.to_bits() & 0x7f_ffff) == 0
}

fn find_parallel_split(compact: &[CompactStrip]) -> Option<(usize, Vec<usize>)> {
    let n = compact.len();
    if n < 32 {
        return None;
    }
    let target = n / 2;
    let mut best_mid = None;
    for delta in 0..(n / 2) {
        for cand in [target + delta, target.saturating_sub(delta)] {
            if cand >= 8 && n - cand >= 8 && compact[cand - 1].above == 0 {
                best_mid = Some(cand);
                break;
            }
        }
        if best_mid.is_some() {
            break;
        }
    }
    let mid = best_mid?;
    let mut seam = Vec::new();
    for (i, cs) in compact.iter().enumerate().skip(1) {
        let r = cs.right as usize;
        let a = cs.above as usize;
        if i < mid {
            if a >= mid {
                return None;
            }
            if r >= mid {
                seam.push(i);
            }
        } else if (a != 0 && a < mid) || (r != 0 && r < mid) {
            return None;
        }
    }
    Some((mid, seam))
}

#[inline(always)]
unsafe fn apply_contact_ptr(cells_ptr: *mut Cells, slots: &[(usize, usize)], c: ContactProjection) {
    let (i, lane) = slots[c.entry];
    let cell = unsafe { &mut *cells_ptr.add(i) };
    let mut n = cell.get(lane);
    let penetration = n.u.v.dot(c.normal) + c.arm * n.u.spin;
    if penetration > 0. {
        let correction = c.local_mass * penetration;
        n.u.v -= c.normal * (correction / c.mass);
        n.u.spin -= c.arm * correction / c.inertia;
        let approach = c.local_mass * (n.rate.v.dot(c.normal) + c.arm * n.rate.spin).max(0.);
        n.rate.v -= c.normal * (approach / c.mass);
        n.rate.spin -= c.arm * approach / c.inertia;
    }
    cell.set(lane, n);
}

#[cold]
#[inline(never)]
fn face_actually_breaks(face: &Faces, energy: Four, fracture: f32, work: f32) -> bool {
    if !energy.simd_ge(face.price).any() {
        return false;
    }
    let e = energy.as_array();
    let p = face.price.as_array();
    for lane in 0..4 {
        if e[lane] >= p[lane] && fracture + p[lane] <= work {
            return true;
        }
    }
    false
}

#[cold]
#[inline(never)]
fn strip_actually_breaks(
    faces: &[Faces; 2],
    right_energy: Four,
    top_energy: Four,
    fracture: f32,
    work: f32,
) -> bool {
    if !(right_energy.simd_ge(faces[0].price) | top_energy.simd_ge(faces[1].price)).any() {
        return false;
    }
    for (e, p) in [
        (right_energy.as_array(), faces[0].price.as_array()),
        (top_energy.as_array(), faces[1].price.as_array()),
    ] {
        for lane in 0..4 {
            if e[lane] >= p[lane] && fracture + p[lane] <= work {
                return true;
            }
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
#[inline(always)]
unsafe fn seed_seam<const CAN_BREAK: bool>(
    seam: &[usize],
    src_cells: *const Cells,
    compact_ptr: *const CompactStrip,
    full_ptr: *const [Faces; 2],
    fl_r_ptr: *mut Incoming,
    seam_right_ptr: *mut Response,
    ring_mask: usize,
    base_k: [f32; 3],
    step: Step,
    fracture: f32,
    work: f32,
) -> bool {
    let dt = Four::splat(step.dt);
    let damp = Four::splat(step.damping);
    let h = Four::splat(step.h);
    let v_kx = Four::splat(base_k[0]);
    let v_ky = Four::splat(base_k[1]);
    let v_kt = Four::splat(base_k[2]);
    for (k, &i) in seam.iter().enumerate() {
        let cs = unsafe { *compact_ptr.add(i) };
        let right_idx = cs.right as usize;
        let a = unsafe { *src_cells.add(i) };
        let b = unsafe { *src_cells.add(right_idx) };
        let mut right = if cs.is_all_intact() {
            eval_response_intact::<false>(v_kx, v_ky, v_kt, a, b, h, damp, dt)
        } else {
            let h_open = Four::from_array(LANE_MASKS[(!cs.closed_h & 0x0F) as usize]);
            let (hkx, hky, hkt) = if (cs.h_meta & FLAG_SPECIAL) == 0 {
                let mask = Four::from_array(LANE_MASKS[(cs.h_meta & 0x0F) as usize]);
                (v_kx & mask, v_ky & mask, v_kt & mask)
            } else {
                let f = unsafe { &(*full_ptr.add(i))[0] };
                (f.k[0], f.k[1], f.k[2])
            };
            eval_response::<false>(hkx, hky, hkt, h_open, a, b, h, damp, dt)
        };
        if CAN_BREAK {
            let min_p = Four::splat(cs.min_price);
            if right.energy.simd_ge(min_p).any()
                && face_actually_breaks(
                    unsafe { &(*full_ptr.add(i))[0] },
                    right.energy,
                    fracture,
                    work,
                )
            {
                return true;
            }
        }
        if (cs.h_meta & FLAG_OPEN) != 0 {
            let h_open = Four::from_array(LANE_MASKS[(!cs.closed_h & 0x0F) as usize]);
            release_with_mask(&mut right, h_open, b.u[0] - a.u[0]);
        }
        let h_right_shear = h * right.shear;
        unsafe {
            *seam_right_ptr.add(k) = right;
            *fl_r_ptr.add(right_idx & ring_mask) = Incoming {
                fx: -right.axial,
                fy: -right.shear,
                spin: h_right_shear - right.bend,
                sample: right.sample,
            };
        }
    }
    false
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
unsafe fn sweep_range_double_buf<
    const DRIFT_NEXT: bool,
    const POW2_MASS: bool,
    const HAS_SEAM: bool,
    const CAN_BREAK: bool,
>(
    lo: usize,
    hi: usize,
    right_limit: usize,
    mut b_fx: Four,
    mut b_fy: Four,
    mut b_spin: Four,
    mut b_sample: Four,
    src_cells: *const Cells,
    dst_cells: *mut Cells,
    src_peaks: *const Four,
    dst_peaks: *mut Four,
    compact_ptr: *const CompactStrip,
    full_ptr: *const [Faces; 2],
    fl_ptr: *mut Incoming,
    ring_mask: usize,
    base_k: [f32; 3],
    step: Step,
    fracture: f32,
    work: f32,
    seam_pos_ptr: *const u16,
    seam_right_ptr: *const Response,
) -> bool {
    let dt = Four::splat(step.dt);
    let damp = Four::splat(step.damping);
    let h = Four::splat(step.h);
    let mass_or_inv = Four::splat(if POW2_MASS {
        1.0 / step.mass
    } else {
        step.mass
    });
    let inertia = Four::splat(step.inertia);
    let v_kx = Four::splat(base_k[0]);
    let v_ky = Four::splat(base_k[1]);
    let v_kt = Four::splat(base_k[2]);

    unsafe {
        for i in lo..hi {
            let cs = *compact_ptr.add(i);
            let right_idx = cs.right as usize;
            let above_idx = cs.above as usize;
            let mut a = *src_cells.add(i);
            let is_seam = HAS_SEAM && right_idx >= right_limit;

            let (right, top) = if is_seam {
                // `seed_seam` already evaluated, fracture-checked, and released
                // the horizontal seam response; reuse it directly.
                let right = *seam_right_ptr.add(*seam_pos_ptr.add(i) as usize);
                let c = a.upper(*src_cells.add(above_idx));
                let top = if cs.is_all_intact() {
                    let top = eval_response_intact::<true>(v_kx, v_ky, v_kt, a, c, h, damp, dt);
                    if CAN_BREAK {
                        let min_p = Four::splat(cs.min_price);
                        if top.energy.simd_ge(min_p).any()
                            && face_actually_breaks(
                                &(*full_ptr.add(i))[1],
                                top.energy,
                                fracture,
                                work,
                            )
                        {
                            return true;
                        }
                    }
                    top
                } else {
                    let v_open = Four::from_array(LANE_MASKS[(!cs.closed_v & 0x0F) as usize]);
                    let (vkx, vky, vkt) = if (cs.v_meta & FLAG_SPECIAL) == 0 {
                        let mask = Four::from_array(LANE_MASKS[(cs.v_meta & 0x0F) as usize]);
                        (v_kx & mask, v_ky & mask, v_kt & mask)
                    } else {
                        let f = &(*full_ptr.add(i))[1];
                        (f.k[0], f.k[1], f.k[2])
                    };
                    let mut top = eval_response::<true>(vkx, vky, vkt, v_open, a, c, h, damp, dt);
                    if CAN_BREAK {
                        let min_p = Four::splat(cs.min_price);
                        if top.energy.simd_ge(min_p).any()
                            && face_actually_breaks(
                                &(*full_ptr.add(i))[1],
                                top.energy,
                                fracture,
                                work,
                            )
                        {
                            return true;
                        }
                    }
                    if (cs.v_meta & FLAG_OPEN) != 0 {
                        release_with_mask(&mut top, v_open, c.u[1] - a.u[1]);
                    }
                    top
                };
                (right, top)
            } else {
                let b = *src_cells.add(right_idx);
                if cs.is_all_intact() {
                    let right = eval_response_intact::<false>(v_kx, v_ky, v_kt, a, b, h, damp, dt);
                    let c = a.upper(*src_cells.add(above_idx));
                    let top = eval_response_intact::<true>(v_kx, v_ky, v_kt, a, c, h, damp, dt);
                    if CAN_BREAK {
                        let min_p = Four::splat(cs.min_price);
                        if (right.energy.simd_ge(min_p) | top.energy.simd_ge(min_p)).any()
                            && strip_actually_breaks(
                                &*full_ptr.add(i),
                                right.energy,
                                top.energy,
                                fracture,
                                work,
                            )
                        {
                            return true;
                        }
                    }
                    (right, top)
                } else {
                    let h_open = Four::from_array(LANE_MASKS[(!cs.closed_h & 0x0F) as usize]);
                    let (hkx, hky, hkt) = if (cs.h_meta & FLAG_SPECIAL) == 0 {
                        let mask = Four::from_array(LANE_MASKS[(cs.h_meta & 0x0F) as usize]);
                        (v_kx & mask, v_ky & mask, v_kt & mask)
                    } else {
                        let f = &(*full_ptr.add(i))[0];
                        (f.k[0], f.k[1], f.k[2])
                    };
                    let mut right =
                        eval_response::<false>(hkx, hky, hkt, h_open, a, b, h, damp, dt);
                    let ext_h = b.u[0] - a.u[0];
                    if !CAN_BREAK && (cs.h_meta & FLAG_OPEN) != 0 {
                        release_with_mask(&mut right, h_open, ext_h);
                    }

                    let c = a.upper(*src_cells.add(above_idx));
                    let v_open = Four::from_array(LANE_MASKS[(!cs.closed_v & 0x0F) as usize]);
                    let (vkx, vky, vkt) = if (cs.v_meta & FLAG_SPECIAL) == 0 {
                        let mask = Four::from_array(LANE_MASKS[(cs.v_meta & 0x0F) as usize]);
                        (v_kx & mask, v_ky & mask, v_kt & mask)
                    } else {
                        let f = &(*full_ptr.add(i))[1];
                        (f.k[0], f.k[1], f.k[2])
                    };
                    let mut top = eval_response::<true>(vkx, vky, vkt, v_open, a, c, h, damp, dt);
                    let ext_v = c.u[1] - a.u[1];

                    if CAN_BREAK {
                        let min_p = Four::splat(cs.min_price);
                        if (right.energy.simd_ge(min_p) | top.energy.simd_ge(min_p)).any()
                            && strip_actually_breaks(
                                &*full_ptr.add(i),
                                right.energy,
                                top.energy,
                                fracture,
                                work,
                            )
                        {
                            return true;
                        }
                        if ((cs.h_meta | cs.v_meta) & FLAG_OPEN) != 0 {
                            if (cs.h_meta & FLAG_OPEN) != 0 {
                                release_with_mask(&mut right, h_open, ext_h);
                            }
                            if (cs.v_meta & FLAG_OPEN) != 0 {
                                release_with_mask(&mut top, v_open, ext_v);
                            }
                        }
                    } else if (cs.v_meta & FLAG_OPEN) != 0 {
                        release_with_mask(&mut top, v_open, ext_v);
                    }
                    (right, top)
                }
            };

            let fl_slot = fl_ptr.add(i & ring_mask);
            let left = *fl_slot;
            *fl_slot = Incoming::default();
            let h_top_shear = h * top.shear;
            let n_fx = top.shear;
            let n_fy = -top.axial;
            let n_spin = h_top_shear - top.bend;
            let n_sample = top.sample;
            let d_fx = below(b_fx, n_fx);
            let d_fy = below(b_fy, n_fy);
            let d_spin = below(b_spin, n_spin);
            let d_sample = below(b_sample, n_sample);
            b_fx = n_fx;
            b_fy = n_fy;
            b_spin = n_spin;
            b_sample = n_sample;

            let h_right_shear = h * right.shear;
            if right_idx != 0 && !is_seam {
                *fl_ptr.add(right_idx & ring_mask) = Incoming {
                    fx: -right.axial,
                    fy: -right.shear,
                    spin: h_right_shear - right.bend,
                    sample: right.sample,
                };
            }

            let mut peak = *src_peaks.add(i);
            let mut peak_abs = peak.abs();
            let l_abs = left.sample.abs();
            peak = l_abs.simd_gt(peak_abs).select(left.sample, peak);
            peak_abs = peak_abs.fast_max(l_abs);
            let d_abs = d_sample.abs();
            peak = d_abs.simd_gt(peak_abs).select(d_sample, peak);
            peak_abs = peak_abs.fast_max(d_abs);
            let r_abs = right.sample.abs();
            peak = r_abs.simd_gt(peak_abs).select(right.sample, peak);
            peak_abs = peak_abs.fast_max(r_abs);
            let t_abs = top.sample.abs();
            peak = t_abs.simd_gt(peak_abs).select(top.sample, peak);
            *dst_peaks.add(i) = peak;

            let x = left.fx + d_fx + right.axial - top.shear;
            let y = left.fy + d_fy + right.shear + top.axial;
            let spin = left.spin + d_spin + (h_right_shear + right.bend) + (h_top_shear + top.bend);
            if POW2_MASS {
                a.rate[0] += x * mass_or_inv;
                a.rate[1] += y * mass_or_inv;
            } else {
                a.rate[0] += x / mass_or_inv;
                a.rate[1] += y / mass_or_inv;
            }
            a.rate[2] += spin / inertia;
            if DRIFT_NEXT {
                a.u[0] += a.rate[0] * dt;
                a.u[1] += a.rate[1] * dt;
                a.u[2] += a.rate[2] * dt;
            }
            *dst_cells.add(i) = a;
        }
    }
    false
}
