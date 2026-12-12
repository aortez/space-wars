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

/// Stride-two 3×3 convolution for `conv1`: 2 dynamic cell channels (`23 × 64`
/// with 1-element circular left halo → `[f32; 65]`), writing directly into the
/// padded `conv2` input buffer (`8 × 12 × 33`), with constant radial coordinate
/// channels 2 and 3 pre-folded into `coord_bias[channel][row]`.
pub(super) fn conv1_into(
    x: &[[[f32; 65]; 23]; 2],
    weights: &[[[[f32; 3]; 3]; 2]; 8],
    bias: &[f32; 8],
    coord_bias: &[[f32; 12]; 8],
    out: &mut [[[f32; 33]; 12]; 8],
) {
    for (((ch_w, &b), ch_coord), plane) in
        weights.iter().zip(bias).zip(coord_bias).zip(out.iter_mut())
    {
        for (r, (row_out, &c_off)) in plane.iter_mut().zip(ch_coord).enumerate() {
            let sums = &mut row_out[1..33];
            sums.fill(b);
            for (ic_plane, kernel) in x.iter().zip(ch_w) {
                for (kr, &[w0, w1, w2]) in kernel.iter().enumerate() {
                    let Some(y) = (r * 2 + kr).checked_sub(1).filter(|&y| y < 23) else {
                        continue;
                    };
                    let row = &ic_plane[y];
                    for (a, sum) in sums.iter_mut().enumerate() {
                        let col = a * 2;
                        *sum += w0 * row[col];
                        *sum += w1 * row[col + 1];
                        *sum += w2 * row[col + 2];
                    }
                }
            }
            for sum in sums.iter_mut() {
                *sum = fast_tanh(*sum + c_off);
            }
            row_out[0] = row_out[32];
        }
    }
}

/// Stride-two 3×3 convolution for `conv2`: 8 channels of `12 × 32` with
/// 1-element circular left halo (`[f32; 33]`), writing `8 × 6 × 16`.
pub(super) fn conv2_into(
    x: &[[[f32; 33]; 12]; 8],
    weights: &[[[[f32; 3]; 3]; 8]; 8],
    bias: &[f32; 8],
    out: &mut [[[f32; 16]; 6]; 8],
) {
    for ((ch_w, &b), plane) in weights.iter().zip(bias).zip(out.iter_mut()) {
        for (r, sums) in plane.iter_mut().enumerate() {
            sums.fill(b);
            for (ic_plane, kernel) in x.iter().zip(ch_w) {
                for (kr, &[w0, w1, w2]) in kernel.iter().enumerate() {
                    let Some(y) = (r * 2 + kr).checked_sub(1).filter(|&y| y < 12) else {
                        continue;
                    };
                    let row = &ic_plane[y];
                    for (a, sum) in sums.iter_mut().enumerate() {
                        let col = a * 2;
                        *sum += w0 * row[col];
                        *sum += w1 * row[col + 1];
                        *sum += w2 * row[col + 2];
                    }
                }
            }
            for sum in sums.iter_mut() {
                *sum = fast_tanh(*sum);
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
