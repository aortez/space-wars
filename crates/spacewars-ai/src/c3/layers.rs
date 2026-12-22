use super::encoder::Tensor;

/// Branchless, vectorizable minimax `[13/6]` rational `tanh(x)` approximation
/// (max error `< 5e-7`, worst observed `4.17e-7` at `x = 5.7402925` across all
/// finite `f32`; exact at `0`, saturating to `±1` for `|x| >= 9`, propagates
/// `NaN`, and is bit-identical across platforms without `libm`).
#[cfg(test)]
#[inline]
pub(super) fn fast_tanh(x: f32) -> f32 {
    let xc = x.clamp(-9.0, 9.0);
    let x2 = xc * xc;
    let p = (((((-2.760_768_4e-16_f32 * x2 + 2.000_188e-13_f32) * x2 - 8.604_672e-11_f32) * x2
        + 5.122_297_3e-8_f32)
        * x2
        + 1.485_722_35e-5_f32)
        * x2
        + 6.372_619_5e-4_f32)
        * x2
        + 4.893_524_6e-3_f32;
    let q = ((1.198_258_4e-6_f32 * x2 + 1.185_347_1e-4_f32) * x2 + 2.268_434_7e-3_f32) * x2
        + 4.893_525e-3_f32;
    ((p * xc) / q).clamp(-1.0, 1.0)
}

/// Evaluates the exact same minimax `[13/6]` rational `tanh(x)` polynomial
/// across 16 lanes in step-by-step passes so dual vector FP pipes overlap the
/// serial Horner dependency chain with 0 ULP change.
#[inline(always)]
pub(super) fn fast_tanh_16_into(x: &[f32; 16], out: &mut [f32; 16]) {
    let mut xc = [0.0_f32; 16];
    let mut x2 = [0.0_f32; 16];
    let mut p = [0.0_f32; 16];
    let mut q = [0.0_f32; 16];
    for i in 0..16 {
        let v = x[i].clamp(-9.0, 9.0);
        xc[i] = v;
        x2[i] = v * v;
    }
    for i in 0..16 {
        p[i] = -2.760_768_4e-16_f32 * x2[i] + 2.000_188e-13_f32;
    }
    for i in 0..16 {
        p[i] = p[i] * x2[i] - 8.604_672e-11_f32;
    }
    for i in 0..16 {
        p[i] = p[i] * x2[i] + 5.122_297_3e-8_f32;
    }
    for i in 0..16 {
        p[i] = p[i] * x2[i] + 1.485_722_35e-5_f32;
    }
    for i in 0..16 {
        p[i] = p[i] * x2[i] + 6.372_619_5e-4_f32;
    }
    for i in 0..16 {
        p[i] = p[i] * x2[i] + 4.893_524_6e-3_f32;
    }
    for i in 0..16 {
        q[i] = 1.198_258_4e-6_f32 * x2[i] + 1.185_347_1e-4_f32;
    }
    for i in 0..16 {
        q[i] = q[i] * x2[i] + 2.268_434_7e-3_f32;
    }
    for i in 0..16 {
        q[i] = q[i] * x2[i] + 4.893_525e-3_f32;
    }
    for i in 0..16 {
        out[i] = ((p[i] * xc[i]) / q[i]).clamp(-1.0, 1.0);
    }
}

/// Evaluates `sigmoid(x) = 0.5 + 0.5 * tanh(0.5 * x)` using `fast_tanh`,
/// matching `fast_sigmoid_16_into` bit-for-bit across platforms without `libm`.
#[cfg(test)]
#[inline]
pub(super) fn fast_sigmoid(x: f32) -> f32 {
    (0.5 + 0.5 * fast_tanh(x * 0.5)).clamp(0.0, 1.0)
}

/// Evaluates `sigmoid(x) = 0.5 + 0.5 * tanh(0.5 * x)` across 16 lanes using
/// `fast_tanh_16_into` so recurrent gates are bit-identical across platforms
/// without `libm`.
#[inline(always)]
pub(super) fn fast_sigmoid_16_into(x: &[f32; 16], out: &mut [f32; 16]) {
    let mut half = [0.0_f32; 16];
    for i in 0..16 {
        half[i] = x[i] * 0.5;
    }
    let mut t = [0.0_f32; 16];
    fast_tanh_16_into(&half, &mut t);
    for i in 0..16 {
        out[i] = (0.5 + 0.5 * t[i]).clamp(0.0, 1.0);
    }
}

/// Evaluates `fast_tanh` across two independent 16-lane blocks (32 lanes total:
/// 4×`ymm` on AVX2 or 2×`zmm` on AVX-512) in lockstep to hide the 14-deep
/// Horner chain and vector division latency with 0 ULP change.
#[inline(always)]
pub(super) fn fast_tanh_pair16_into(
    a: &[f32; 16],
    b: &[f32; 16],
    out_a: &mut [f32; 16],
    out_b: &mut [f32; 16],
) {
    let mut xc_a = [0.0_f32; 16];
    let mut xc_b = [0.0_f32; 16];
    let mut x2_a = [0.0_f32; 16];
    let mut x2_b = [0.0_f32; 16];
    let mut p_a = [0.0_f32; 16];
    let mut p_b = [0.0_f32; 16];
    let mut q_a = [0.0_f32; 16];
    let mut q_b = [0.0_f32; 16];
    for i in 0..16 {
        let va = a[i].clamp(-9.0, 9.0);
        let vb = b[i].clamp(-9.0, 9.0);
        xc_a[i] = va;
        xc_b[i] = vb;
        x2_a[i] = va * va;
        x2_b[i] = vb * vb;
    }
    for i in 0..16 {
        p_a[i] = -2.760_768_4e-16_f32 * x2_a[i] + 2.000_188e-13_f32;
        p_b[i] = -2.760_768_4e-16_f32 * x2_b[i] + 2.000_188e-13_f32;
    }
    for i in 0..16 {
        p_a[i] = p_a[i] * x2_a[i] - 8.604_672e-11_f32;
        p_b[i] = p_b[i] * x2_b[i] - 8.604_672e-11_f32;
    }
    for i in 0..16 {
        p_a[i] = p_a[i] * x2_a[i] + 5.122_297_3e-8_f32;
        p_b[i] = p_b[i] * x2_b[i] + 5.122_297_3e-8_f32;
    }
    for i in 0..16 {
        p_a[i] = p_a[i] * x2_a[i] + 1.485_722_35e-5_f32;
        p_b[i] = p_b[i] * x2_b[i] + 1.485_722_35e-5_f32;
    }
    for i in 0..16 {
        p_a[i] = p_a[i] * x2_a[i] + 6.372_619_5e-4_f32;
        p_b[i] = p_b[i] * x2_b[i] + 6.372_619_5e-4_f32;
    }
    for i in 0..16 {
        p_a[i] = p_a[i] * x2_a[i] + 4.893_524_6e-3_f32;
        p_b[i] = p_b[i] * x2_b[i] + 4.893_524_6e-3_f32;
    }
    for i in 0..16 {
        q_a[i] = 1.198_258_4e-6_f32 * x2_a[i] + 1.185_347_1e-4_f32;
        q_b[i] = 1.198_258_4e-6_f32 * x2_b[i] + 1.185_347_1e-4_f32;
    }
    for i in 0..16 {
        q_a[i] = q_a[i] * x2_a[i] + 2.268_434_7e-3_f32;
        q_b[i] = q_b[i] * x2_b[i] + 2.268_434_7e-3_f32;
    }
    for i in 0..16 {
        q_a[i] = q_a[i] * x2_a[i] + 4.893_525e-3_f32;
        q_b[i] = q_b[i] * x2_b[i] + 4.893_525e-3_f32;
    }
    for i in 0..16 {
        out_a[i] = ((p_a[i] * xc_a[i]) / q_a[i]).clamp(-1.0, 1.0);
        out_b[i] = ((p_b[i] * xc_b[i]) / q_b[i]).clamp(-1.0, 1.0);
    }
}

/// Linear layer packed into 16-output-row strips (`[out_blocks][in_dim][16]`) so
/// every output neuron keeps the exact left-to-right IEEE-754 accumulation
/// order while executing 2×8-wide AVX2 or 16-wide AVX-512 SIMD across outputs.
#[derive(Debug, Clone)]
pub(crate) struct PackedLinear {
    in_dim: usize,
    out_dim: usize,
    blocks: Vec<[f32; 16]>,
    bias: Vec<f32>,
}

impl PackedLinear {
    pub(crate) fn from_tensors(weight: &Tensor, bias: &Tensor) -> Result<Self, &'static str> {
        if weight.shape.len() != 2 || bias.shape.len() != 1 {
            return Err("invalid linear tensor rank");
        }
        let out_dim = weight.shape[0];
        let in_dim = weight.shape[1];
        if out_dim == 0
            || !out_dim.is_multiple_of(16)
            || bias.shape[0] != out_dim
            || weight.values.len() != out_dim * in_dim
            || bias.values.len() != out_dim
        {
            return Err("invalid packed linear tensor shape");
        }
        let num_blocks = out_dim / 16;
        let mut blocks = vec![[0.0; 16]; num_blocks * in_dim];
        for b in 0..num_blocks {
            let base_row = b * 16;
            let dst = &mut blocks[b * in_dim..(b + 1) * in_dim];
            for k in 0..16 {
                let src = &weight.values[(base_row + k) * in_dim..(base_row + k + 1) * in_dim];
                for (j, &w) in src.iter().enumerate() {
                    dst[j][k] = w;
                }
            }
        }
        Ok(Self {
            in_dim,
            out_dim,
            blocks,
            bias: bias.values.clone(),
        })
    }

    /// Packs two row-aligned weight matrices `[out_dim, in_a]` and
    /// `[out_dim, in_b]` horizontally into a single `PackedLinear` with
    /// `in_dim = in_a + in_b`, preserving left-to-right IEEE-754 order
    /// (`bias + weight_a * x_a + weight_b * x_b`).
    pub(crate) fn from_concat(
        weight_a: &Tensor,
        weight_b: &Tensor,
        bias: &Tensor,
    ) -> Result<Self, &'static str> {
        let out_dim = weight_a.shape.first().copied().unwrap_or(0);
        Self::from_concat_rows(weight_a, weight_b, bias, 0..out_dim)
    }

    /// Packs a 16-aligned row slice `rows` of two row-aligned weight matrices
    /// `[total_out, in_a]` and `[total_out, in_b]` plus `bias[rows]` into a
    /// single `PackedLinear` with `out_dim = rows.len()` and `in_dim = in_a + in_b`.
    pub(crate) fn from_concat_rows(
        weight_a: &Tensor,
        weight_b: &Tensor,
        bias: &Tensor,
        rows: std::ops::Range<usize>,
    ) -> Result<Self, &'static str> {
        if weight_a.shape.len() != 2 || weight_b.shape.len() != 2 || bias.shape.len() != 1 {
            return Err("invalid linear tensor rank");
        }
        let total_out = weight_a.shape[0];
        let in_a = weight_a.shape[1];
        let in_b = weight_b.shape[1];
        let out_dim = rows.len();
        if total_out == 0
            || out_dim == 0
            || rows.end > total_out
            || !out_dim.is_multiple_of(16)
            || weight_b.shape[0] != total_out
            || bias.shape[0] != total_out
            || weight_a.values.len() != total_out * in_a
            || weight_b.values.len() != total_out * in_b
            || bias.values.len() != total_out
        {
            return Err("invalid concatenated packed linear tensor shape");
        }
        let in_dim = in_a + in_b;
        let num_blocks = out_dim / 16;
        let mut blocks = vec![[0.0; 16]; num_blocks * in_dim];
        for b in 0..num_blocks {
            let base_row = rows.start + b * 16;
            let dst = &mut blocks[b * in_dim..(b + 1) * in_dim];
            for k in 0..16 {
                let src_a = &weight_a.values[(base_row + k) * in_a..(base_row + k + 1) * in_a];
                for (j, &w) in src_a.iter().enumerate() {
                    dst[j][k] = w;
                }
                let src_b = &weight_b.values[(base_row + k) * in_b..(base_row + k + 1) * in_b];
                for (j, &w) in src_b.iter().enumerate() {
                    dst[in_a + j][k] = w;
                }
            }
        }
        Ok(Self {
            in_dim,
            out_dim,
            blocks,
            bias: bias.values[rows].to_vec(),
        })
    }

    pub(crate) fn in_dim(&self) -> usize {
        self.in_dim
    }

    #[inline]
    pub(crate) fn run_into(&self, x: &[f32], out: &mut [f32], activation: bool) {
        debug_assert_eq!(x.len(), self.in_dim);
        debug_assert_eq!(out.len(), self.out_dim);
        for (block_idx, (out_chunk, bias_chunk)) in out
            .as_chunks_mut::<16>()
            .0
            .iter_mut()
            .zip(self.bias.as_chunks::<16>().0)
            .enumerate()
        {
            let mut acc = *bias_chunk;
            let block = &self.blocks[block_idx * self.in_dim..(block_idx + 1) * self.in_dim];
            for (&xj, w) in x.iter().zip(block) {
                for k in 0..16 {
                    acc[k] += w[k] * xj;
                }
            }
            if activation {
                fast_tanh_16_into(&acc, out_chunk);
            } else {
                *out_chunk = acc;
            }
        }
    }

    /// Evaluates 4 input vectors simultaneously for a 32-output layer (`object_fc1` / `object_fc2`),
    /// reusing every loaded weight strip 4× in registers with identical left-to-right IEEE-754 order.
    #[inline]
    pub(crate) fn run_batch4_32_into(
        &self,
        xs: [&[f32]; 4],
        outs: &mut [[f32; 32]; 4],
        activation: bool,
    ) {
        debug_assert_eq!(self.out_dim, 32);
        for block_idx in 0..2 {
            let bias_slice: [f32; 16] = self.bias[block_idx * 16..(block_idx + 1) * 16]
                .try_into()
                .unwrap();
            let mut a0 = bias_slice;
            let mut a1 = bias_slice;
            let mut a2 = bias_slice;
            let mut a3 = bias_slice;
            let block = &self.blocks[block_idx * self.in_dim..(block_idx + 1) * self.in_dim];
            let x0 = xs[0];
            let x1 = xs[1];
            let x2 = xs[2];
            let x3 = xs[3];
            for (j, w) in block.iter().enumerate() {
                let v0 = x0[j];
                let v1 = x1[j];
                let v2 = x2[j];
                let v3 = x3[j];
                for k in 0..16 {
                    let wk = w[k];
                    a0[k] += wk * v0;
                    a1[k] += wk * v1;
                    a2[k] += wk * v2;
                    a3[k] += wk * v3;
                }
            }
            let base = block_idx * 16;
            let [o0, o1, o2, o3] = outs;
            let d0: &mut [f32; 16] = (&mut o0[base..base + 16]).try_into().unwrap();
            let d1: &mut [f32; 16] = (&mut o1[base..base + 16]).try_into().unwrap();
            let d2: &mut [f32; 16] = (&mut o2[base..base + 16]).try_into().unwrap();
            let d3: &mut [f32; 16] = (&mut o3[base..base + 16]).try_into().unwrap();
            if activation {
                fast_tanh_pair16_into(&a0, &a1, d0, d1);
                fast_tanh_pair16_into(&a2, &a3, d2, d3);
            } else {
                *d0 = a0;
                *d1 = a1;
                *d2 = a2;
                *d3 = a3;
            }
        }
    }
}

/// Small row-major linear layer for output heads (`actor`, `critic`, `goal_output`).
#[derive(Debug, Clone)]
pub(crate) struct DenseLinear {
    in_dim: usize,
    out_dim: usize,
    weights: Vec<f32>,
    bias: Vec<f32>,
}

impl DenseLinear {
    pub(crate) fn from_tensors(weight: &Tensor, bias: &Tensor) -> Result<Self, &'static str> {
        if weight.shape.len() != 2 || bias.shape.len() != 1 {
            return Err("invalid linear tensor rank");
        }
        let out_dim = weight.shape[0];
        let in_dim = weight.shape[1];
        if bias.shape[0] != out_dim
            || weight.values.len() != out_dim * in_dim
            || bias.values.len() != out_dim
        {
            return Err("invalid dense linear tensor shape");
        }
        Ok(Self {
            in_dim,
            out_dim,
            weights: weight.values.clone(),
            bias: bias.values.clone(),
        })
    }

    pub(crate) fn out_dim(&self) -> usize {
        self.out_dim
    }

    pub(crate) fn weights(&self) -> &[f32] {
        &self.weights
    }

    pub(crate) fn bias(&self) -> &[f32] {
        &self.bias
    }

    #[inline]
    pub(crate) fn run_into(&self, x: &[f32], out: &mut [f32], activation: bool) {
        debug_assert_eq!(x.len(), self.in_dim);
        debug_assert_eq!(out.len(), self.out_dim);
        for ((row, &b), dst) in self
            .weights
            .chunks_exact(self.in_dim)
            .zip(&self.bias)
            .zip(out.iter_mut())
        {
            let v = row.iter().zip(x).fold(b, |sum, (&w, &xi)| sum + w * xi);
            *dst = if activation { libm::tanhf(v) } else { v };
        }
    }
}

/// Branchless SIMD-friendly finite check over a contiguous float slice.
/// For every finite `f32`, `v * 0.0` is `±0.0`; for `±Inf` or `NaN`, it is
/// `NaN`, which propagates through the lane additions and fails `== 0.0`.
#[inline]
pub(super) fn all_finite(values: &[f32]) -> bool {
    let mut acc = [0.0_f32; 16];
    let (chunks, rem) = values.as_chunks::<16>();
    for chunk in chunks {
        for (a, &v) in acc.iter_mut().zip(chunk) {
            *a += v * 0.0;
        }
    }
    let mut ok = 0.0_f32;
    for a in acc {
        ok += a;
    }
    for &v in rem {
        ok += v * 0.0;
    }
    ok == 0.0
}

/// Stride-4 split row for stride-2 circular 3×3 convolution (`conv1`, width 64)
/// that writes directly into `conv2`'s even/odd `SplitRow32` without a
/// temporary buffer or scalar deinterleave scatter:
/// - `p0[k] = col[4*k]`, `p1[k] = col[4*k + 1]`, `p2[k] = col[4*k + 2]`
/// - `p3[0] = col[63]`, `p3[k + 1] = col[4*k + 3]`
#[derive(Clone, Copy)]
pub(super) struct SplitRow64 {
    pub(super) p0: [f32; 16],
    pub(super) p1: [f32; 16],
    pub(super) p2: [f32; 16],
    pub(super) p3: [f32; 17],
}

impl SplitRow64 {
    pub(super) const ZERO: Self = Self {
        p0: [0.0; 16],
        p1: [0.0; 16],
        p2: [0.0; 16],
        p3: [0.0; 17],
    };
}

/// Even/odd split row for stride-2 circular 3×3 convolution (`conv2`, width 32).
/// Keeps `conv1_out` at 12.6 KiB so `conv2`'s working set stays comfortably
/// inside a 32 KiB L1d cache.
#[derive(Clone, Copy)]
pub(super) struct SplitRow32 {
    pub(super) even: [f32; 17],
    pub(super) odd: [f32; 16],
}

impl SplitRow32 {
    pub(super) const ZERO: Self = Self {
        even: [0.0; 17],
        odd: [0.0; 16],
    };
}

/// Stride-two 3×3 convolution for `conv1`: 2 solid dynamic cell channels
/// (`23 × 64` split into stride-4 streams) plus an optional 3rd dynamic water
/// coverage channel (`water`), writing directly into the split `conv2` input
/// buffer (`8 × 12` of width 32), with constant radial coordinate channels
/// pre-folded into `coord_bias[channel][row]`.
///
/// When `water` is `None`, the 3rd channel loop is skipped completely, which
/// is bit-identical to passing an all-zero water plane.
pub(super) type WaterConv1Input<'a> = (&'a [SplitRow64; 23], &'a [[[f32; 3]; 3]; 8]);

pub(super) fn conv1_into(
    x: &[[SplitRow64; 23]; 2],
    weights: &[[[[f32; 3]; 3]; 2]; 8],
    water: Option<WaterConv1Input<'_>>,
    bias: &[f32; 8],
    coord_bias: &[[f32; 12]; 8],
    out: &mut [[SplitRow32; 12]; 8],
) {
    for r in 0..12 {
        let kr_lo = usize::from(r == 0);
        let kr_hi = 3 - usize::from(r == 11);
        for ch in 0..8 {
            let b = bias[ch];
            let c_off = coord_bias[ch][r];
            let ch_w = &weights[ch];
            let mut sums_odd = [b; 16];
            let mut sums_even = [b; 16];
            for (ic_plane, kernel) in x.iter().zip(ch_w) {
                for (kr, &[w0, w1, w2]) in kernel.iter().enumerate().take(kr_hi).skip(kr_lo) {
                    let row = &ic_plane[r * 2 + kr - 1];
                    let p3_lo = &row.p3[0..16];
                    let p3_hi = &row.p3[1..17];
                    for a in 0..16 {
                        let p1a = row.p1[a];
                        let so = sums_odd[a] + w0 * p3_lo[a];
                        let so = so + w1 * row.p0[a];
                        sums_odd[a] = so + w2 * p1a;
                        let se = sums_even[a] + w0 * p1a;
                        let se = se + w1 * row.p2[a];
                        sums_even[a] = se + w2 * p3_hi[a];
                    }
                }
            }
            if let Some((water_plane, water_weights)) = water {
                let kernel = &water_weights[ch];
                for (kr, &[w0, w1, w2]) in kernel.iter().enumerate().take(kr_hi).skip(kr_lo) {
                    let row = &water_plane[r * 2 + kr - 1];
                    let p3_lo = &row.p3[0..16];
                    let p3_hi = &row.p3[1..17];
                    for a in 0..16 {
                        let p1a = row.p1[a];
                        let so = sums_odd[a] + w0 * p3_lo[a];
                        let so = so + w1 * row.p0[a];
                        sums_odd[a] = so + w2 * p1a;
                        let se = sums_even[a] + w0 * p1a;
                        let se = se + w1 * row.p2[a];
                        sums_even[a] = se + w2 * p3_hi[a];
                    }
                }
            }
            for a in 0..16 {
                sums_odd[a] += c_off;
                sums_even[a] += c_off;
            }
            let row_out = &mut out[ch][r];
            let even_dst: &mut [f32; 16] = (&mut row_out.even[1..17]).try_into().unwrap();
            fast_tanh_pair16_into(&sums_odd, &sums_even, &mut row_out.odd, even_dst);
            row_out.even[0] = row_out.even[16];
        }
    }
}

/// Stride-two 3×3 convolution for `conv2`: 8 channels of `12 × 32` split into
/// even/odd streams, writing `8 × 6 × 16`. Processes output channels in pairs
/// to halve input loads and overlap 32-lane `fast_tanh` evaluations.
pub(super) fn conv2_into(
    x: &[[SplitRow32; 12]; 8],
    weights: &[[[[f32; 3]; 3]; 8]; 8],
    bias: &[f32; 8],
    out: &mut [[[f32; 16]; 6]; 8],
) {
    for r in 0..6 {
        let kr_lo = usize::from(r == 0);
        for pair in 0..4 {
            let ch0 = pair * 2;
            let ch1 = ch0 + 1;
            let w_ch0 = &weights[ch0];
            let w_ch1 = &weights[ch1];
            let mut sums0 = [bias[ch0]; 16];
            let mut sums1 = [bias[ch1]; 16];
            for ic in 0..8 {
                let ic_plane = &x[ic];
                let k0 = &w_ch0[ic];
                let k1 = &w_ch1[ic];
                for kr in kr_lo..3 {
                    let row = &ic_plane[r * 2 + kr - 1];
                    let s0 = &row.even[0..16];
                    let s1 = &row.odd;
                    let s2 = &row.even[1..17];
                    let [a0, a1, a2] = k0[kr];
                    let [b0, b1, b2] = k1[kr];
                    for a in 0..16 {
                        let x0 = s0[a];
                        let x1 = s1[a];
                        let x2 = s2[a];
                        let v0 = sums0[a] + a0 * x0;
                        let v0 = v0 + a1 * x1;
                        sums0[a] = v0 + a2 * x2;
                        let v1 = sums1[a] + b0 * x0;
                        let v1 = v1 + b1 * x1;
                        sums1[a] = v1 + b2 * x2;
                    }
                }
            }
            let [p0, p1] = &mut out[ch0..=ch1] else {
                unreachable!()
            };
            fast_tanh_pair16_into(&sums0, &sums1, &mut p0[r], &mut p1[r]);
        }
    }
}

pub(super) fn pool_into(x: &[[[f32; 16]; 6]; 8], out: &mut [f32; 192]) {
    let mut dst = 0;
    for plane in x {
        for r in 0..3 {
            let top = &plane[r * 2];
            let bot = &plane[r * 2 + 1];
            for a in 0..8 {
                let c = a * 2;
                out[dst] = (top[c] + top[c + 1] + bot[c] + bot[c + 1]) * 0.25;
                dst += 1;
            }
        }
    }
}

/// Stride-two kernel-5 1D circular convolution for `ray_conv1`: 4 dynamic ray
/// channels (`[hit, dist, rel_vx, rel_vy]`) over 128 polar rays plus pre-folded
/// `(sin, cos)` angular coordinate bias (`coord_bias`), writing `8 × 64`.
/// Output `p` is centered on input ray `2*p`, tapping `(2*p + k - 2) mod 128`
/// for `k = 0..5`.
pub(super) fn ray_conv1_into(
    rays: &[[f32; 4]],
    weights: &[[[f32; 5]; 4]; 8],
    coord_bias: &[[f32; 64]; 8],
    out: &mut [[f32; 64]; 8],
) {
    debug_assert_eq!(rays.len(), 128);
    let mut even = [[0.0_f32; 66]; 4];
    let mut odd = [[0.0_f32; 66]; 4];
    for p in 0..64 {
        let e = rays[p * 2];
        let o = rays[p * 2 + 1];
        for ic in 0..4 {
            even[ic][p + 1] = e[ic];
            odd[ic][p + 1] = o[ic];
        }
    }
    for ic in 0..4 {
        even[ic][0] = even[ic][64];
        even[ic][65] = even[ic][1];
        odd[ic][0] = odd[ic][64];
        odd[ic][65] = odd[ic][1];
    }

    for ch in 0..8 {
        let w = &weights[ch];
        let cb = &coord_bias[ch];
        for half in 0..2 {
            let base0 = half * 32;
            let base1 = base0 + 16;
            let mut s0: [f32; 16] = (&cb[base0..base0 + 16]).try_into().unwrap();
            let mut s1: [f32; 16] = (&cb[base1..base1 + 16]).try_into().unwrap();
            for ic in 0..4 {
                let e = &even[ic];
                let o = &odd[ic];
                let [a0, a1, a2, a3, a4] = w[ic];
                let e0a: &[f32; 16] = (&e[base0..base0 + 16]).try_into().unwrap();
                let o0a: &[f32; 16] = (&o[base0..base0 + 16]).try_into().unwrap();
                let e1a: &[f32; 16] = (&e[base0 + 1..base0 + 17]).try_into().unwrap();
                let o1a: &[f32; 16] = (&o[base0 + 1..base0 + 17]).try_into().unwrap();
                let e2a: &[f32; 16] = (&e[base0 + 2..base0 + 18]).try_into().unwrap();
                for p in 0..16 {
                    let v = s0[p] + a0 * e0a[p];
                    let v = v + a1 * o0a[p];
                    let v = v + a2 * e1a[p];
                    let v = v + a3 * o1a[p];
                    s0[p] = v + a4 * e2a[p];
                }
                let e0b: &[f32; 16] = (&e[base1..base1 + 16]).try_into().unwrap();
                let o0b: &[f32; 16] = (&o[base1..base1 + 16]).try_into().unwrap();
                let e1b: &[f32; 16] = (&e[base1 + 1..base1 + 17]).try_into().unwrap();
                let o1b: &[f32; 16] = (&o[base1 + 1..base1 + 17]).try_into().unwrap();
                let e2b: &[f32; 16] = (&e[base1 + 2..base1 + 18]).try_into().unwrap();
                for p in 0..16 {
                    let v = s1[p] + a0 * e0b[p];
                    let v = v + a1 * o0b[p];
                    let v = v + a2 * e1b[p];
                    let v = v + a3 * o1b[p];
                    s1[p] = v + a4 * e2b[p];
                }
            }
            let (d0, d1) = out[ch][base0..base0 + 32].split_at_mut(16);
            fast_tanh_pair16_into(&s0, &s1, d0.try_into().unwrap(), d1.try_into().unwrap());
        }
    }
}

/// Stride-two kernel-5 1D circular convolution for `ray_conv2`: 8 channels of
/// length 64, writing `8 × 32`. Output `p` taps `(2*p + k - 2) mod 64`.
pub(super) fn ray_conv2_into(
    x: &[[f32; 64]; 8],
    weights: &[[[f32; 5]; 8]; 8],
    bias: &[f32; 8],
    out: &mut [[f32; 32]; 8],
) {
    let mut even = [[0.0_f32; 34]; 8];
    let mut odd = [[0.0_f32; 34]; 8];
    for ic in 0..8 {
        let src = &x[ic];
        for p in 0..32 {
            even[ic][p + 1] = src[p * 2];
            odd[ic][p + 1] = src[p * 2 + 1];
        }
        even[ic][0] = even[ic][32];
        even[ic][33] = even[ic][1];
        odd[ic][0] = odd[ic][32];
        odd[ic][33] = odd[ic][1];
    }

    for ch in 0..8 {
        let w = &weights[ch];
        let mut s0 = [bias[ch]; 16];
        let mut s1 = [bias[ch]; 16];
        for ic in 0..8 {
            let e = &even[ic];
            let o = &odd[ic];
            let [a0, a1, a2, a3, a4] = w[ic];
            let e0a: &[f32; 16] = (&e[0..16]).try_into().unwrap();
            let o0a: &[f32; 16] = (&o[0..16]).try_into().unwrap();
            let e1a: &[f32; 16] = (&e[1..17]).try_into().unwrap();
            let o1a: &[f32; 16] = (&o[1..17]).try_into().unwrap();
            let e2a: &[f32; 16] = (&e[2..18]).try_into().unwrap();
            for p in 0..16 {
                let v = s0[p] + a0 * e0a[p];
                let v = v + a1 * o0a[p];
                let v = v + a2 * e1a[p];
                let v = v + a3 * o1a[p];
                s0[p] = v + a4 * e2a[p];
            }
            let e0b: &[f32; 16] = (&e[16..32]).try_into().unwrap();
            let o0b: &[f32; 16] = (&o[16..32]).try_into().unwrap();
            let e1b: &[f32; 16] = (&e[17..33]).try_into().unwrap();
            let o1b: &[f32; 16] = (&o[17..33]).try_into().unwrap();
            let e2b: &[f32; 16] = (&e[18..34]).try_into().unwrap();
            for p in 0..16 {
                let v = s1[p] + a0 * e0b[p];
                let v = v + a1 * o0b[p];
                let v = v + a2 * e1b[p];
                let v = v + a3 * o1b[p];
                s1[p] = v + a4 * e2b[p];
            }
        }
        let (d0, d1) = out[ch].split_at_mut(16);
        fast_tanh_pair16_into(&s0, &s1, d0.try_into().unwrap(), d1.try_into().unwrap());
    }
}

/// Stride-two 1D max pool reducing `8 × 32` circular ray features to `8 × 16`
/// (`22.5°` angular sectors) while preserving narrow gap and corner spikes.
pub(super) fn ray_max_pool_into(x: &[[f32; 32]; 8], out: &mut [f32; 128]) {
    let mut dst = 0;
    for plane in x {
        for s in 0..16 {
            out[dst] = plane[s * 2].max(plane[s * 2 + 1]);
            dst += 1;
        }
    }
}
