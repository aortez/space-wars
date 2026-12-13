use super::encoder::Tensor;

/// Branchless, vectorizable minimax `[13/6]` rational `tanh(x)` approximation
/// (max error `< 5e-7`, worst observed `4.17e-7` at `x = 5.7402925` across all
/// finite `f32`; exact at `0`, saturating to `±1` for `|x| >= 9`, propagates
/// `NaN`, and is bit-identical across platforms without `libm`).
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

/// Linear layer packed into 8-output-row strips (`[out_blocks][in_dim][8]`) so
/// every output neuron keeps the exact left-to-right IEEE-754 accumulation
/// order while executing 8-wide SIMD across output neurons.
#[derive(Debug, Clone)]
pub(crate) struct PackedLinear {
    in_dim: usize,
    out_dim: usize,
    blocks: Vec<[f32; 8]>,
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
            || !out_dim.is_multiple_of(8)
            || bias.shape[0] != out_dim
            || weight.values.len() != out_dim * in_dim
            || bias.values.len() != out_dim
        {
            return Err("invalid packed linear tensor shape");
        }
        let num_blocks = out_dim / 8;
        let mut blocks = vec![[0.0; 8]; num_blocks * in_dim];
        for b in 0..num_blocks {
            let base_row = b * 8;
            let dst = &mut blocks[b * in_dim..(b + 1) * in_dim];
            for k in 0..8 {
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

    pub(crate) fn in_dim(&self) -> usize {
        self.in_dim
    }

    #[inline]
    pub(crate) fn run_into(&self, x: &[f32], out: &mut [f32], activation: bool) {
        debug_assert_eq!(x.len(), self.in_dim);
        debug_assert_eq!(out.len(), self.out_dim);
        for (block_idx, (out_chunk, bias_chunk)) in out
            .chunks_exact_mut(8)
            .zip(self.bias.chunks_exact(8))
            .enumerate()
        {
            let mut acc = [
                bias_chunk[0],
                bias_chunk[1],
                bias_chunk[2],
                bias_chunk[3],
                bias_chunk[4],
                bias_chunk[5],
                bias_chunk[6],
                bias_chunk[7],
            ];
            let block = &self.blocks[block_idx * self.in_dim..(block_idx + 1) * self.in_dim];
            for (&xj, w) in x.iter().zip(block) {
                for k in 0..8 {
                    acc[k] += w[k] * xj;
                }
            }
            if activation {
                for k in 0..8 {
                    out_chunk[k] = fast_tanh(acc[k]);
                }
            } else {
                out_chunk.copy_from_slice(&acc);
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
            *dst = if activation { v.tanh() } else { v };
        }
    }
}

/// Branchless SIMD-friendly finite check over a contiguous float slice.
/// For every finite `f32`, `v * 0.0` is `±0.0`; for `±Inf` or `NaN`, it is
/// `NaN`, which propagates through the lane additions and fails `== 0.0`.
#[inline]
pub(super) fn all_finite(values: &[f32]) -> bool {
    let mut acc = [0.0_f32; 4];
    let chunks = values.chunks_exact(4);
    let rem = chunks.remainder();
    for chunk in chunks {
        acc[0] += chunk[0] * 0.0;
        acc[1] += chunk[1] * 0.0;
        acc[2] += chunk[2] * 0.0;
        acc[3] += chunk[3] * 0.0;
    }
    let mut ok = (acc[0] + acc[1]) + (acc[2] + acc[3]);
    for &v in rem {
        ok += v * 0.0;
    }
    ok == 0.0
}

/// Even/odd split row for stride-2 circular 3×3 convolution (`conv1`, width 64).
/// `even[0] = col[63]`, `even[a + 1] = col[2*a + 1]`, `odd[a] = col[2*a]`.
/// Keeps `map_in` under 12 KiB (fitting in 32 KiB L1d on Zen 2) while giving
/// contiguous taps `even[a]`, `odd[a]`, and `even[a + 1]`.
#[derive(Clone, Copy)]
pub(super) struct SplitRow64 {
    pub(super) even: [f32; 33],
    pub(super) odd: [f32; 32],
}

impl SplitRow64 {
    pub(super) const ZERO: Self = Self {
        even: [0.0; 33],
        odd: [0.0; 32],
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

/// Stride-two 3×3 convolution for `conv1`: 2 dynamic cell channels (`23 × 64`
/// split into even/odd streams), writing directly into the split `conv2`
/// input buffer (`8 × 12` of width 32), with constant radial coordinate
/// channels 2 and 3 pre-folded into `coord_bias[channel][row]`.
pub(super) fn conv1_into(
    x: &[[SplitRow64; 23]; 2],
    weights: &[[[[f32; 3]; 3]; 2]; 8],
    bias: &[f32; 8],
    coord_bias: &[[f32; 12]; 8],
    out: &mut [[SplitRow32; 12]; 8],
) {
    for (((ch_w, &b), ch_coord), plane) in
        weights.iter().zip(bias).zip(coord_bias).zip(out.iter_mut())
    {
        for (r, (row_out, &c_off)) in plane.iter_mut().zip(ch_coord).enumerate() {
            // Process 16 outputs at a time (4 XMM registers) so accumulators
            // stay in registers across all `ic × kr` passes without spilling.
            let mut activated = [0.0_f32; 32];
            for half in 0..2 {
                let base = half * 16;
                let mut sums = [b; 16];
                for (ic_plane, kernel) in x.iter().zip(ch_w) {
                    for (kr, &[w0, w1, w2]) in kernel.iter().enumerate() {
                        let Some(y) = (r * 2 + kr).checked_sub(1).filter(|&y| y < 23) else {
                            continue;
                        };
                        let row = &ic_plane[y];
                        let s0 = &row.even[base..base + 16];
                        let s1 = &row.odd[base..base + 16];
                        let s2 = &row.even[base + 1..base + 17];
                        for (a, sum) in sums.iter_mut().enumerate() {
                            let s = *sum + w0 * s0[a];
                            let s = s + w1 * s1[a];
                            *sum = s + w2 * s2[a];
                        }
                    }
                }
                let dst = &mut activated[base..base + 16];
                for (d, s) in dst.iter_mut().zip(sums) {
                    *d = fast_tanh(s + c_off);
                }
            }
            for a in 0..16 {
                row_out.odd[a] = activated[a * 2];
                row_out.even[a + 1] = activated[a * 2 + 1];
            }
            row_out.even[0] = row_out.even[16];
        }
    }
}

/// Stride-two 3×3 convolution for `conv2`: 8 channels of `12 × 32` split into
/// even/odd streams, writing `8 × 6 × 16`.
pub(super) fn conv2_into(
    x: &[[SplitRow32; 12]; 8],
    weights: &[[[[f32; 3]; 3]; 8]; 8],
    bias: &[f32; 8],
    out: &mut [[[f32; 16]; 6]; 8],
) {
    for ((ch_w, &b), plane) in weights.iter().zip(bias).zip(out.iter_mut()) {
        for (r, row_out) in plane.iter_mut().enumerate() {
            let mut sums = [b; 16];
            for (ic_plane, kernel) in x.iter().zip(ch_w) {
                for (kr, &[w0, w1, w2]) in kernel.iter().enumerate() {
                    let Some(y) = (r * 2 + kr).checked_sub(1).filter(|&y| y < 12) else {
                        continue;
                    };
                    let row = &ic_plane[y];
                    let s0 = &row.even[0..16];
                    let s1 = &row.odd;
                    let s2 = &row.even[1..17];
                    for (a, sum) in sums.iter_mut().enumerate() {
                        let s = *sum + w0 * s0[a];
                        let s = s + w1 * s1[a];
                        *sum = s + w2 * s2[a];
                    }
                }
            }
            for (dst, s) in row_out.iter_mut().zip(sums) {
                *dst = fast_tanh(s);
            }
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
