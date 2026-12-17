//! Shared C3 feature extraction. The profile sizes its self block, masked
//! object records and output head. Every profile uses the same polar geometry.
use super::layers::{
    PackedLinear, SplitRow32, SplitRow64, all_finite, conv1_into, conv2_into, pool_into,
};
use engine_rapier::world::polar::policy::{BAND_EDGES_BODY_LENGTHS, DISTANCE_SCALE};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tensor {
    pub shape: Vec<usize>,
    pub values: Vec<f32>,
}

pub(crate) fn shapes(
    self_width: usize,
    object_width: usize,
    heads: usize,
) -> BTreeMap<String, Vec<usize>> {
    let mut expected = BTreeMap::new();
    for (name, input, output) in [
        ("map_fc", 192, 32),
        ("rays_fc", 512, 32),
        ("object_fc1", object_width - 1, 32),
        ("object_fc2", 32, 32),
        ("query", self_width, 32),
        ("fusion1", self_width + 102, 64),
        ("fusion2", 64, 64),
        ("actor", 64, heads),
    ] {
        expected.insert(format!("{name}.weight"), vec![output, input]);
        expected.insert(format!("{name}.bias"), vec![output]);
    }
    expected.insert("conv1.weight".into(), vec![8, 4, 3, 3]);
    expected.insert("conv1.bias".into(), vec![8]);
    expected.insert("conv2.weight".into(), vec![8, 8, 3, 3]);
    expected.insert("conv2.bias".into(), vec![8]);
    expected
}

pub(crate) struct Inputs<'a, const N: usize> {
    pub self_goal: &'a [f32],
    pub cells: &'a [[f32; 2]],
    pub rays: &'a [[f32; 4]],
    pub nearest: &'a [f32; 6],
    pub objects: &'a [[f32; N]],
}

const MAX_SELF_WIDTH: usize = 64;
const MAX_FUSION_INPUT: usize = MAX_SELF_WIDTH + 102;

/// Pre-indexed, packed C3 encoder built once from immutable weights so
/// inference runs without map lookups or heap allocations.
#[derive(Debug, Clone)]
pub(crate) struct CompiledEncoder {
    self_width: usize,
    object_payload_width: usize,
    conv1_weight: [[[[f32; 3]; 3]; 2]; 8],
    conv1_bias: [f32; 8],
    /// Pre-folded contribution of the two constant radial-coordinate channels
    /// (`BAND_EDGES_BODY_LENGTHS[y]` and `[y + 1]` divided by `DISTANCE_SCALE`)
    /// for each output `(channel, row)`.
    conv1_coord_bias: [[f32; 12]; 8],
    conv2_weight: [[[[f32; 3]; 3]; 8]; 8],
    conv2_bias: [f32; 8],
    map_fc: PackedLinear,
    rays_fc: PackedLinear,
    object_fc1: PackedLinear,
    object_fc2: PackedLinear,
    query: PackedLinear,
    fusion1: PackedLinear,
    fusion2: PackedLinear,
}

impl CompiledEncoder {
    pub(crate) fn new(weights: &BTreeMap<String, Tensor>) -> Result<Self, &'static str> {
        let get = |name: &str| weights.get(name).ok_or("missing C3 encoder tensor");
        let packed = |name: &str| {
            PackedLinear::from_tensors(
                get(&format!("{name}.weight"))?,
                get(&format!("{name}.bias"))?,
            )
        };

        let conv1_w = get("conv1.weight")?;
        let conv1_b = get("conv1.bias")?;
        if conv1_w.shape != [8, 4, 3, 3] || conv1_b.shape != [8] {
            return Err("invalid conv1 tensor shape");
        }
        let mut conv1_weight = [[[[0.0_f32; 3]; 3]; 2]; 8];
        let mut conv1_coord_bias = [[0.0_f32; 12]; 8];
        for (ch, (w_dst, bias_dst)) in conv1_weight
            .iter_mut()
            .zip(conv1_coord_bias.iter_mut())
            .enumerate()
        {
            let filter = &conv1_w.values[ch * 36..(ch + 1) * 36];
            for (ic, ic_dst) in w_dst.iter_mut().enumerate() {
                for (kr, kr_dst) in ic_dst.iter_mut().enumerate() {
                    let base = ic * 9 + kr * 3;
                    *kr_dst = [filter[base], filter[base + 1], filter[base + 2]];
                }
            }
            for (r, r_dst) in bias_dst.iter_mut().enumerate() {
                let mut offset = 0.0_f32;
                for ic in 2_usize..4 {
                    for kr in 0_usize..3 {
                        let Some(y) = (r * 2 + kr).checked_sub(1).filter(|&y| y < 23) else {
                            continue;
                        };
                        let edge = BAND_EDGES_BODY_LENGTHS[y + (ic - 2)] / DISTANCE_SCALE;
                        let base = ic * 9 + kr * 3;
                        offset += filter[base] * edge;
                        offset += filter[base + 1] * edge;
                        offset += filter[base + 2] * edge;
                    }
                }
                *r_dst = offset;
            }
        }
        let conv1_bias: [f32; 8] = conv1_b
            .values
            .as_slice()
            .try_into()
            .map_err(|_| "invalid conv1 bias")?;

        let conv2_w = get("conv2.weight")?;
        let conv2_b = get("conv2.bias")?;
        if conv2_w.shape != [8, 8, 3, 3] || conv2_b.shape != [8] {
            return Err("invalid conv2 tensor shape");
        }
        let mut conv2_weight = [[[[0.0_f32; 3]; 3]; 8]; 8];
        for (ch, ch_dst) in conv2_weight.iter_mut().enumerate() {
            let filter = &conv2_w.values[ch * 72..(ch + 1) * 72];
            for (ic, ic_dst) in ch_dst.iter_mut().enumerate() {
                for (kr, kr_dst) in ic_dst.iter_mut().enumerate() {
                    let base = ic * 9 + kr * 3;
                    *kr_dst = [filter[base], filter[base + 1], filter[base + 2]];
                }
            }
        }
        let conv2_bias: [f32; 8] = conv2_b
            .values
            .as_slice()
            .try_into()
            .map_err(|_| "invalid conv2 bias")?;

        let map_fc = packed("map_fc")?;
        let rays_fc = packed("rays_fc")?;
        let object_fc1 = packed("object_fc1")?;
        let object_fc2 = packed("object_fc2")?;
        let query = packed("query")?;
        let fusion1 = packed("fusion1")?;
        let fusion2 = packed("fusion2")?;
        let self_width = query.in_dim();
        if self_width > MAX_SELF_WIDTH
            || fusion1.in_dim() != self_width + 102
            || fusion2.in_dim() < 64
        {
            return Err("unsupported C3 self feature width");
        }

        Ok(Self {
            self_width,
            object_payload_width: object_fc1.in_dim(),
            conv1_weight,
            conv1_bias,
            conv1_coord_bias,
            conv2_weight,
            conv2_bias,
            map_fc,
            rays_fc,
            object_fc1,
            object_fc2,
            query,
            fusion1,
            fusion2,
        })
    }

    /// Runs the full stateless encoder (`fusion1 -> fusion2`), used by flight policies
    /// whose `fusion2` takes `fusion1`'s 64-wide output directly.
    pub(crate) fn encode<const N: usize>(
        &self,
        inputs: Inputs<'_, N>,
    ) -> Result<[f32; 64], &'static str> {
        if self.fusion2.in_dim() != 64 {
            return Err("encoder expects recurrent fusion2 input");
        }
        let h1 = self.encode_trunk(inputs)?;
        Ok(self.run_fusion2(&h1))
    }

    /// Runs the spatial/attention encoders through `fusion1`, returning the
    /// 64-wide post-tanh sensory trunk for stateless callers (`learned_flight`).
    pub(crate) fn encode_trunk<const N: usize>(
        &self,
        inputs: Inputs<'_, N>,
    ) -> Result<[f32; 64], &'static str> {
        let mut fusion_in = [0.0_f32; MAX_FUSION_INPUT];
        let len = self.encode_features(inputs, &mut fusion_in)?;
        let mut h1 = [0.0_f32; 64];
        self.fusion1.run_into(&fusion_in[..len], &mut h1, true);
        Ok(h1)
    }

    /// Runs the polar conv, depth-ray, and object-attention encoders and writes
    /// the concatenated `[self_goal, map_feat, rays_feat, nearest, pooled]`
    /// feature vector into `out`, returning its length (`self_width + 102`).
    pub(crate) fn encode_features<const N: usize>(
        &self,
        inputs: Inputs<'_, N>,
        out: &mut [f32],
    ) -> Result<usize, &'static str> {
        let len = self.self_width + 102;
        if out.len() < len
            || inputs.self_goal.len() != self.self_width
            || N != self.object_payload_width + 1
            || inputs.cells.len() != 1472
            || inputs.rays.len() != 128
            || inputs.objects.len() != 32
            || !all_finite(inputs.self_goal)
            || !all_finite(inputs.cells.as_flattened())
            || !all_finite(inputs.rays.as_flattened())
            || !all_finite(inputs.nearest)
            || !all_finite(inputs.objects.as_flattened())
        {
            return Err("invalid polar policy input shape or value");
        }
        if inputs.objects.iter().any(|o| o[0] != 0.0 && o[0] != 1.0) {
            return Err("invalid object mask");
        }

        let mut map_in = [[SplitRow64::ZERO; 23]; 2];
        let [ch0_plane, ch1_plane] = &mut map_in;
        for r in 0..23 {
            let row_cells = &inputs.cells[r * 64..(r + 1) * 64];
            let ch0 = &mut ch0_plane[r];
            let ch1 = &mut ch1_plane[r];
            for a in 0..16 {
                let c0 = row_cells[a * 4];
                let c1 = row_cells[a * 4 + 1];
                let c2 = row_cells[a * 4 + 2];
                let c3 = row_cells[a * 4 + 3];
                ch0.p0[a] = c0[0];
                ch0.p1[a] = c1[0];
                ch0.p2[a] = c2[0];
                ch0.p3[a + 1] = c3[0];
                ch1.p0[a] = c0[1];
                ch1.p1[a] = c1[1];
                ch1.p2[a] = c2[1];
                ch1.p3[a + 1] = c3[1];
            }
            ch0.p3[0] = ch0.p3[16];
            ch1.p3[0] = ch1.p3[16];
        }

        let mut conv1_out = [[SplitRow32::ZERO; 12]; 8];
        conv1_into(
            &map_in,
            &self.conv1_weight,
            &self.conv1_bias,
            &self.conv1_coord_bias,
            &mut conv1_out,
        );

        let mut conv2_out = [[[0.0_f32; 16]; 6]; 8];
        conv2_into(
            &conv1_out,
            &self.conv2_weight,
            &self.conv2_bias,
            &mut conv2_out,
        );

        let mut pooled_map = [0.0_f32; 192];
        pool_into(&conv2_out, &mut pooled_map);

        let mut map_feat = [0.0_f32; 32];
        self.map_fc.run_into(&pooled_map, &mut map_feat, true);

        let mut rays_feat = [0.0_f32; 32];
        self.rays_fc
            .run_into(inputs.rays.as_flattened(), &mut rays_feat, true);

        let mut query = [0.0_f32; 32];
        self.query.run_into(inputs.self_goal, &mut query, false);

        let mut objects = [[0.0_f32; 32]; 32];
        let mut scores = [0.0_f32; 32];
        let mut active_indices = [0_usize; 32];
        let mut obj_count = 0_usize;
        for (idx, row) in inputs.objects.iter().enumerate() {
            if row[0] != 0.0 {
                active_indices[obj_count] = idx;
                obj_count += 1;
            }
        }
        let inv_sqrt_32 = 1.0 / (32.0_f32).sqrt();
        let mut batch_hidden = [[0.0_f32; 32]; 4];
        let mut batch_out = [[0.0_f32; 32]; 4];
        let mut pos = 0_usize;
        while pos + 4 <= obj_count {
            let xs = [
                &inputs.objects[active_indices[pos]][1..],
                &inputs.objects[active_indices[pos + 1]][1..],
                &inputs.objects[active_indices[pos + 2]][1..],
                &inputs.objects[active_indices[pos + 3]][1..],
            ];
            self.object_fc1
                .run_batch4_32_into(xs, &mut batch_hidden, true);
            let hs = [
                &batch_hidden[0][..],
                &batch_hidden[1][..],
                &batch_hidden[2][..],
                &batch_hidden[3][..],
            ];
            self.object_fc2.run_batch4_32_into(hs, &mut batch_out, true);
            for k in 0..4 {
                let dst = &mut objects[pos + k];
                *dst = batch_out[k];
                scores[pos + k] =
                    dst.iter().zip(&query).map(|(a, b)| a * b).sum::<f32>() * inv_sqrt_32;
            }
            pos += 4;
        }
        let mut obj_hidden = [0.0_f32; 32];
        while pos < obj_count {
            let row = &inputs.objects[active_indices[pos]];
            self.object_fc1.run_into(&row[1..], &mut obj_hidden, true);
            let dst = &mut objects[pos];
            self.object_fc2.run_into(&obj_hidden, dst, true);
            scores[pos] = dst.iter().zip(&query).map(|(a, b)| a * b).sum::<f32>() * inv_sqrt_32;
            pos += 1;
        }

        let mut pooled = [0.0_f32; 32];
        if obj_count > 0 {
            let active_scores = &scores[..obj_count];
            let max = active_scores
                .iter()
                .copied()
                .fold(f32::NEG_INFINITY, f32::max);
            let mut weights = [0.0_f32; 32];
            let mut total = 0.0_f32;
            for (dst, &score) in weights[..obj_count].iter_mut().zip(active_scores) {
                let w = (score - max).exp();
                *dst = w;
                total += w;
            }
            for (obj, &w) in objects[..obj_count].iter().zip(&weights[..obj_count]) {
                let norm = w / total;
                for (dst, &v) in pooled.iter_mut().zip(obj) {
                    *dst += v * norm;
                }
            }
        }

        let s = self.self_width;
        out[..s].copy_from_slice(inputs.self_goal);
        out[s..s + 32].copy_from_slice(&map_feat);
        out[s + 32..s + 64].copy_from_slice(&rays_feat);
        out[s + 64..s + 70].copy_from_slice(inputs.nearest);
        out[s + 70..s + 102].copy_from_slice(&pooled);
        Ok(len)
    }

    /// Evaluates `fusion2` on `h1` (64-wide) for stateless flight encoders.
    #[inline]
    pub(crate) fn run_fusion2(&self, input: &[f32]) -> [f32; 64] {
        let mut h2 = [0.0_f32; 64];
        self.fusion2.run_into(input, &mut h2, true);
        h2
    }
}
