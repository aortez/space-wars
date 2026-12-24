//! Shared C3 feature extraction. Legacy flight policies use [`CompiledEncoder`]
//! (`rays_fc` 512->32); creature policies use [`CompiledCreatureEncoder`]
//! (1D circular ray conv + 16-sector max pool + compact 16-wide spatial heads).
use super::layers::{
    PackedLinear, SplitRow32, SplitRow64, all_finite, conv1_into, conv2_into, pool_into,
    ray_conv1_into, ray_conv2_into, ray_max_pool_into,
};
use engine_rapier::world::polar::policy::{BAND_EDGES_BODY_LENGTHS, DISTANCE_SCALE};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Spatial/object features appended after `self_goal` by [`CompiledCreatureEncoder`]:
/// `16` map + `16` rays + `6` nearest + `32` object attention = `70`.
pub(crate) const CREATURE_FEATURE_EXTRAS: usize = 70;
/// Output width of the object-attention `query` projection (matching `object_fc2`).
pub(crate) const OBJECT_QUERY_UNITS: usize = 32;

/// Converts normalized polar distance `d / DISTANCE_SCALE` (where `DISTANCE_SCALE`
/// is in body lengths) into monotonic near-field proximity in `[0, 1]`:
/// `hit / (1 + d_body_lengths / 2)` when `hit > 0`, and `0` on a miss.
///
/// Half-scale (`0.5`) sits at 2 body lengths (`4r`), giving ~11x sharper
/// close-range contrast around steps, lips, and low ceilings while staying
/// continuous with `0.0` at infinity/miss and strictly deterministic (no `libm`).
#[inline]
pub(crate) fn near_field_proximity(hit: f32, norm_distance: f32) -> f32 {
    if hit > 0.0 {
        let body_lengths = (norm_distance * DISTANCE_SCALE).max(0.0);
        hit / (1.0 + body_lengths * 0.5)
    } else {
        0.0
    }
}

/// Applies near-field proximity scaling to the 6-float `nearest` surface summary
/// `[hit, d / DISTANCE_SCALE, rel_x / DISTANCE_SCALE, rel_y / DISTANCE_SCALE, vx, vy]`
/// so close surfaces span `0..0.8+` instead of `0..0.02` while preserving direction
/// and relative surface velocity.
#[inline]
pub(crate) fn encode_near_field_nearest(nearest: &[f32; 6]) -> [f32; 6] {
    let hit = nearest[0];
    if hit <= 0.0 {
        return [0.0; 6];
    }
    let d_norm = nearest[1].max(0.0);
    let prox = near_field_proximity(hit, d_norm);
    let (dx, dy) = if d_norm > 1e-6 {
        let scale = prox / d_norm;
        (nearest[2] * scale, nearest[3] * scale)
    } else {
        (0.0, 0.0)
    };
    [hit, prox, dx, dy, nearest[4], nearest[5]]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tensor {
    pub shape: Vec<usize>,
    pub values: Vec<f32>,
}

/// Exact `f32` values of `sin((j + 0.5) * TAU / 128)` for quadrant 0 (`j = 0..32`),
/// matching [`PolarSensor`](engine_rapier::world::polar::PolarSensor)'s mid-subsector
/// ray bearings. All 128 `(sin, cos)` pairs follow by exact quadrant symmetry with
/// zero `libm` calls, guaranteeing bit-identical compilation across platforms.
const RAY_QUADRANT_SIN: [f32; 32] = [
    0.024541229_f32,
    0.07356457_f32,
    0.12241068_f32,
    0.17096189_f32,
    0.21910124_f32,
    0.26671275_f32,
    0.31368175_f32,
    0.35989505_f32,
    0.4052413_f32,
    0.44961134_f32,
    0.4928982_f32,
    0.53499764_f32,
    0.57580817_f32,
    0.6152316_f32,
    0.65317285_f32,
    0.68954057_f32,
    0.7242471_f32,
    0.7572088_f32,
    0.7883464_f32,
    0.8175848_f32,
    0.8448536_f32,
    0.87008697_f32,
    0.8932243_f32,
    0.9142098_f32,
    0.9329928_f32,
    0.94952816_f32,
    0.96377605_f32,
    0.9757021_f32,
    0.98527765_f32,
    0.99247956_f32,
    0.99729043_f32,
    0.9996988_f32,
];

/// Deterministic `(sin, cos)` of polar ray `index` (`0..128`), derived from
/// [`RAY_QUADRANT_SIN`] by exact quadrant symmetry.
#[inline]
pub(crate) const fn ray_bearing_sin_cos(index: usize) -> (f32, f32) {
    let idx = index & 127;
    let q = idx >> 5;
    let j = idx & 31;
    let s = RAY_QUADRANT_SIN[j];
    let c = RAY_QUADRANT_SIN[31 - j];
    match q {
        0 => (s, c),
        1 => (c, -s),
        2 => (-s, -c),
        _ => (-c, s),
    }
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

pub(crate) fn creature_shapes(
    self_width: usize,
    query_context_width: usize,
    object_width: usize,
    trunk_units: usize,
    recurrent_units: usize,
    heads: usize,
) -> BTreeMap<String, Vec<usize>> {
    let mut expected = BTreeMap::new();
    for (name, input, output) in [
        ("map_fc", 192, 16),
        ("ray_fc", 128, 16),
        ("object_fc1", object_width - 1, OBJECT_QUERY_UNITS),
        ("object_fc2", OBJECT_QUERY_UNITS, OBJECT_QUERY_UNITS),
        (
            "query",
            self_width + query_context_width,
            OBJECT_QUERY_UNITS,
        ),
        ("fusion1", self_width + CREATURE_FEATURE_EXTRAS, trunk_units),
        ("fusion2", trunk_units, recurrent_units),
        ("actor", recurrent_units, heads),
    ] {
        expected.insert(format!("{name}.weight"), vec![output, input]);
        expected.insert(format!("{name}.bias"), vec![output]);
    }
    expected.insert("conv1.weight".into(), vec![8, 5, 3, 3]);
    expected.insert("conv1.bias".into(), vec![8]);
    expected.insert("conv2.weight".into(), vec![8, 8, 3, 3]);
    expected.insert("conv2.bias".into(), vec![8]);
    expected.insert("ray_conv1.weight".into(), vec![8, 6, 5]);
    expected.insert("ray_conv1.bias".into(), vec![8]);
    expected.insert("ray_conv2.weight".into(), vec![8, 8, 5]);
    expected.insert("ray_conv2.bias".into(), vec![8]);
    expected
}

pub(crate) struct Inputs<'a, const N: usize> {
    pub self_goal: &'a [f32],
    pub cells: &'a [[f32; 2]],
    pub water_cells: &'a [f32],
    pub rays: &'a [[f32; 4]],
    pub nearest: &'a [f32; 6],
    pub objects: &'a [[f32; N]],
}

const MAX_SELF_WIDTH: usize = 64;
const MAX_QUERY_WIDTH: usize = MAX_SELF_WIDTH + 32;
const MAX_FUSION_INPUT: usize = MAX_SELF_WIDTH + 102;

/// Shared 2-layer circular polar-grid CNN (`conv1 -> conv2 -> pool -> map_fc`).
/// Supports 2 dynamic solid channels (flight `[8, 4, 3, 3]`) or 2 solid + 1
/// optional water coverage channel (creatures `[8, 5, 3, 3]`).
#[derive(Debug, Clone)]
struct CompiledMapConv {
    conv1_weight: [[[[f32; 3]; 3]; 2]; 8],
    conv1_water_weight: Option<[[[f32; 3]; 3]; 8]>,
    conv1_bias: [f32; 8],
    /// Pre-folded contribution of the two constant radial-coordinate channels
    /// (`BAND_EDGES_BODY_LENGTHS[y]` and `[y + 1]` divided by `DISTANCE_SCALE`)
    /// for each output `(channel, row)`.
    conv1_coord_bias: [[f32; 12]; 8],
    conv2_weight: [[[[f32; 3]; 3]; 8]; 8],
    conv2_bias: [f32; 8],
    map_fc: PackedLinear,
}

impl CompiledMapConv {
    fn new(
        weights: &BTreeMap<String, Tensor>,
        expected_out: usize,
        dynamic_channels: usize,
    ) -> Result<Self, &'static str> {
        debug_assert!(dynamic_channels == 2 || dynamic_channels == 3);
        let get = |name: &str| weights.get(name).ok_or("missing C3 encoder tensor");
        let conv1_w = get("conv1.weight")?;
        let conv1_b = get("conv1.bias")?;
        let total_in = dynamic_channels + 2;
        if conv1_w.shape != [8, total_in, 3, 3] || conv1_b.shape != [8] {
            return Err("invalid conv1 tensor shape");
        }
        let mut conv1_weight = [[[[0.0_f32; 3]; 3]; 2]; 8];
        let mut conv1_water_weight = (dynamic_channels == 3).then_some([[[0.0_f32; 3]; 3]; 8]);
        let mut conv1_coord_bias = [[0.0_f32; 12]; 8];
        let per_ch_stride = total_in * 9;
        for (ch, (w_dst, bias_dst)) in conv1_weight
            .iter_mut()
            .zip(conv1_coord_bias.iter_mut())
            .enumerate()
        {
            let filter = &conv1_w.values[ch * per_ch_stride..(ch + 1) * per_ch_stride];
            for (ic, ic_dst) in w_dst.iter_mut().enumerate() {
                for (kr, kr_dst) in ic_dst.iter_mut().enumerate() {
                    let base = ic * 9 + kr * 3;
                    *kr_dst = [filter[base], filter[base + 1], filter[base + 2]];
                }
            }
            if let Some(water_w) = conv1_water_weight.as_mut() {
                for (kr, kr_dst) in water_w[ch].iter_mut().enumerate() {
                    let base = 2 * 9 + kr * 3;
                    *kr_dst = [filter[base], filter[base + 1], filter[base + 2]];
                }
            }
            for (r, r_dst) in bias_dst.iter_mut().enumerate() {
                let mut offset = 0.0_f32;
                for ic in dynamic_channels..total_in {
                    for kr in 0_usize..3 {
                        let Some(y) = (r * 2 + kr).checked_sub(1).filter(|&y| y < 23) else {
                            continue;
                        };
                        let edge =
                            BAND_EDGES_BODY_LENGTHS[y + (ic - dynamic_channels)] / DISTANCE_SCALE;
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

        let map_fc = PackedLinear::from_tensors(get("map_fc.weight")?, get("map_fc.bias")?)?;
        if map_fc.in_dim() != 192 || get("map_fc.bias")?.values.len() != expected_out {
            return Err("invalid map_fc tensor shape");
        }
        Ok(Self {
            conv1_weight,
            conv1_water_weight,
            conv1_bias,
            conv1_coord_bias,
            conv2_weight,
            conv2_bias,
            map_fc,
        })
    }

    #[inline]
    fn encode_into(&self, cells: &[[f32; 2]], water_cells: &[f32], out: &mut [f32]) {
        let mut map_in = [[SplitRow64::ZERO; 23]; 2];
        let [ch0_plane, ch1_plane] = &mut map_in;
        for r in 0..23 {
            let row_cells = &cells[r * 64..(r + 1) * 64];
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

        let mut water_plane = [SplitRow64::ZERO; 23];
        let water_arg = if let Some(water_w) = self.conv1_water_weight.as_ref()
            && !water_cells.is_empty()
        {
            for r in 0..23 {
                let row_water = &water_cells[r * 64..(r + 1) * 64];
                let dst = &mut water_plane[r];
                for a in 0..16 {
                    dst.p0[a] = row_water[a * 4];
                    dst.p1[a] = row_water[a * 4 + 1];
                    dst.p2[a] = row_water[a * 4 + 2];
                    dst.p3[a + 1] = row_water[a * 4 + 3];
                }
                dst.p3[0] = dst.p3[16];
            }
            Some((&water_plane, water_w))
        } else {
            None
        };

        let mut conv1_out = [[SplitRow32::ZERO; 12]; 8];
        conv1_into(
            &map_in,
            &self.conv1_weight,
            water_arg,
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
        self.map_fc.run_into(&pooled_map, out, true);
    }
}

/// Shared masked object set-attention encoder (`object_fc1 -> object_fc2` attended by `query`).
#[derive(Debug, Clone)]
struct CompiledObjectAttention {
    object_fc1: PackedLinear,
    object_fc2: PackedLinear,
    query: PackedLinear,
}

impl CompiledObjectAttention {
    fn new(weights: &BTreeMap<String, Tensor>) -> Result<Self, &'static str> {
        let get = |name: &str| weights.get(name).ok_or("missing C3 encoder tensor");
        let packed = |name: &str| {
            PackedLinear::from_tensors(
                get(&format!("{name}.weight"))?,
                get(&format!("{name}.bias"))?,
            )
        };
        Ok(Self {
            object_fc1: packed("object_fc1")?,
            object_fc2: packed("object_fc2")?,
            query: packed("query")?,
        })
    }

    fn query_width(&self) -> usize {
        self.query.in_dim()
    }

    fn self_width(&self) -> usize {
        self.query.in_dim()
    }

    fn object_payload_width(&self) -> usize {
        self.object_fc1.in_dim()
    }

    #[inline]
    fn encode_into<const N: usize>(
        &self,
        self_goal: &[f32],
        objects_in: &[[f32; N]],
        pooled: &mut [f32; 32],
    ) {
        let mut query = [0.0_f32; 32];
        self.query.run_into(self_goal, &mut query, false);

        let mut objects = [[0.0_f32; 32]; 32];
        let mut scores = [0.0_f32; 32];
        let mut active_indices = [0_usize; 32];
        let mut obj_count = 0_usize;
        for (idx, row) in objects_in.iter().enumerate() {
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
                &objects_in[active_indices[pos]][1..],
                &objects_in[active_indices[pos + 1]][1..],
                &objects_in[active_indices[pos + 2]][1..],
                &objects_in[active_indices[pos + 3]][1..],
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
            let row = &objects_in[active_indices[pos]];
            self.object_fc1.run_into(&row[1..], &mut obj_hidden, true);
            let dst = &mut objects[pos];
            self.object_fc2.run_into(&obj_hidden, dst, true);
            scores[pos] = dst.iter().zip(&query).map(|(a, b)| a * b).sum::<f32>() * inv_sqrt_32;
            pos += 1;
        }

        *pooled = [0.0_f32; 32];
        if obj_count > 0 {
            let active_scores = &scores[..obj_count];
            let max = active_scores
                .iter()
                .copied()
                .fold(f32::NEG_INFINITY, f32::max);
            let mut weights = [0.0_f32; 32];
            let mut total = 0.0_f32;
            for (dst, &score) in weights[..obj_count].iter_mut().zip(active_scores) {
                let w = libm::expf(score - max);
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
    }

    /// Inspection-only softmax attention weights over all 32 object slots
    /// (`0.0` for absent rows, summing to `1.0` across present rows).
    #[cold]
    fn attention_weights_into<const N: usize>(
        &self,
        self_goal: &[f32],
        objects_in: &[[f32; N]],
        out: &mut [f32; 32],
    ) {
        *out = [0.0_f32; 32];
        let mut query = [0.0_f32; 32];
        self.query.run_into(self_goal, &mut query, false);

        let inv_sqrt_32 = 1.0 / (32.0_f32).sqrt();
        let mut active_indices = [0_usize; 32];
        let mut scores = [0.0_f32; 32];
        let mut obj_count = 0_usize;
        let mut obj_hidden = [0.0_f32; 32];
        let mut obj_out = [0.0_f32; 32];
        for (idx, row) in objects_in.iter().enumerate() {
            if row[0] == 0.0 {
                continue;
            }
            self.object_fc1.run_into(&row[1..], &mut obj_hidden, true);
            self.object_fc2.run_into(&obj_hidden, &mut obj_out, true);
            active_indices[obj_count] = idx;
            scores[obj_count] =
                obj_out.iter().zip(&query).map(|(a, b)| a * b).sum::<f32>() * inv_sqrt_32;
            obj_count += 1;
        }
        if obj_count == 0 {
            return;
        }
        let max = scores[..obj_count]
            .iter()
            .copied()
            .fold(f32::NEG_INFINITY, f32::max);
        let mut total = 0.0_f32;
        for score in &mut scores[..obj_count] {
            *score = libm::expf(*score - max);
            total += *score;
        }
        if total > 0.0 && total.is_finite() {
            for (&idx, &w) in active_indices[..obj_count].iter().zip(&scores[..obj_count]) {
                out[idx] = w / total;
            }
        }
    }
}

/// Pre-indexed, packed legacy flight encoder (`rays_fc` 512->32, `map_fc` 192->32,
/// `fusion1`/`fusion2` 64-wide) used by `learned_flight`.
#[derive(Debug, Clone)]
pub(crate) struct CompiledEncoder {
    self_width: usize,
    object_payload_width: usize,
    map: CompiledMapConv,
    rays_fc: PackedLinear,
    objects: CompiledObjectAttention,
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
        let map = CompiledMapConv::new(weights, 32, 2)?;
        let rays_fc = packed("rays_fc")?;
        let objects = CompiledObjectAttention::new(weights)?;
        let fusion1 = packed("fusion1")?;
        let fusion2 = packed("fusion2")?;
        let self_width = objects.self_width();
        if self_width > MAX_SELF_WIDTH
            || fusion1.in_dim() != self_width + 102
            || fusion2.in_dim() < 64
        {
            return Err("unsupported C3 self feature width");
        }

        Ok(Self {
            self_width,
            object_payload_width: objects.object_payload_width(),
            map,
            rays_fc,
            objects,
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

        let mut map_feat = [0.0_f32; 32];
        self.map.encode_into(inputs.cells, &[], &mut map_feat);

        let mut rays_feat = [0.0_f32; 32];
        self.rays_fc
            .run_into(inputs.rays.as_flattened(), &mut rays_feat, true);

        let mut pooled = [0.0_f32; 32];
        self.objects
            .encode_into(inputs.self_goal, inputs.objects, &mut pooled);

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

/// Pre-indexed, packed lean structured creature encoder (`C3 v7`):
/// - `cells`: 2D circular polar conv (`conv1 -> conv2 -> pool -> map_fc` 192->16)
/// - `rays`: near-field inverse-proximity 1D circular conv with pre-folded
///   `(sin, cos)` bearings (`ray_conv1 -> ray_conv2 -> max-pool 16 sectors -> ray_fc` 128->16)
/// - `objects`: masked set attention (`object_fc1 -> object_fc2`) driven by a
///   top-down `query` conditioned on `[self_goal(40), prev_latch(16)]`
#[derive(Debug, Clone)]
pub(crate) struct CompiledCreatureEncoder {
    self_width: usize,
    query_context_width: usize,
    object_payload_width: usize,
    map: CompiledMapConv,
    ray_conv1_weight: [[[f32; 5]; 4]; 8],
    /// Pre-folded `ray_conv1.bias[ch]` plus constant `(sin, cos)` bearing
    /// channels for every `(channel, output_pos)` in `8 × 64`.
    ray_conv1_coord_bias: [[f32; 64]; 8],
    ray_conv2_weight: [[[f32; 5]; 8]; 8],
    ray_conv2_bias: [f32; 8],
    ray_fc: PackedLinear,
    objects: CompiledObjectAttention,
}

impl CompiledCreatureEncoder {
    pub(crate) fn new(
        weights: &BTreeMap<String, Tensor>,
        query_context_width: usize,
    ) -> Result<Self, &'static str> {
        let get = |name: &str| {
            weights
                .get(name)
                .ok_or("missing C3 creature encoder tensor")
        };
        let map = CompiledMapConv::new(weights, 16, 3)?;

        let rc1_w = get("ray_conv1.weight")?;
        let rc1_b = get("ray_conv1.bias")?;
        if rc1_w.shape != [8, 6, 5] || rc1_b.shape != [8] {
            return Err("invalid ray_conv1 tensor shape");
        }
        let mut ray_conv1_weight = [[[0.0_f32; 5]; 4]; 8];
        let mut ray_conv1_coord_bias = [[0.0_f32; 64]; 8];
        for (ch, (w_dst, bias_dst)) in ray_conv1_weight
            .iter_mut()
            .zip(ray_conv1_coord_bias.iter_mut())
            .enumerate()
        {
            let filter = &rc1_w.values[ch * 30..(ch + 1) * 30];
            for (ic, ic_dst) in w_dst.iter_mut().enumerate() {
                let base = ic * 5;
                *ic_dst = [
                    filter[base],
                    filter[base + 1],
                    filter[base + 2],
                    filter[base + 3],
                    filter[base + 4],
                ];
            }
            let base_bias = rc1_b.values[ch];
            for (p, b_dst) in bias_dst.iter_mut().enumerate() {
                let mut offset = base_bias;
                for k in 0..5 {
                    let ray_idx = (p * 2 + k + 126) % 128;
                    let (sin_a, cos_a) = ray_bearing_sin_cos(ray_idx);
                    offset += filter[4 * 5 + k] * sin_a;
                    offset += filter[5 * 5 + k] * cos_a;
                }
                *b_dst = offset;
            }
        }

        let rc2_w = get("ray_conv2.weight")?;
        let rc2_b = get("ray_conv2.bias")?;
        if rc2_w.shape != [8, 8, 5] || rc2_b.shape != [8] {
            return Err("invalid ray_conv2 tensor shape");
        }
        let mut ray_conv2_weight = [[[0.0_f32; 5]; 8]; 8];
        for (ch, ch_dst) in ray_conv2_weight.iter_mut().enumerate() {
            let filter = &rc2_w.values[ch * 40..(ch + 1) * 40];
            for (ic, ic_dst) in ch_dst.iter_mut().enumerate() {
                let base = ic * 5;
                *ic_dst = [
                    filter[base],
                    filter[base + 1],
                    filter[base + 2],
                    filter[base + 3],
                    filter[base + 4],
                ];
            }
        }
        let ray_conv2_bias: [f32; 8] = rc2_b
            .values
            .as_slice()
            .try_into()
            .map_err(|_| "invalid ray_conv2 bias")?;

        let ray_fc = PackedLinear::from_tensors(get("ray_fc.weight")?, get("ray_fc.bias")?)?;
        if ray_fc.in_dim() != 128 || get("ray_fc.bias")?.values.len() != 16 {
            return Err("invalid ray_fc tensor shape");
        }

        let objects = CompiledObjectAttention::new(weights)?;
        let query_width = objects.query_width();
        let self_width = query_width
            .checked_sub(query_context_width)
            .ok_or("query width smaller than query context width")?;
        if self_width == 0 || self_width > MAX_SELF_WIDTH || query_width > MAX_QUERY_WIDTH {
            return Err("unsupported C3 self or query feature width");
        }
        let fusion1_in = get("fusion1.weight")?.shape.get(1).copied().unwrap_or(0);
        if fusion1_in != self_width + CREATURE_FEATURE_EXTRAS {
            return Err("C3 query self width does not match fusion1 input width");
        }

        Ok(Self {
            self_width,
            query_context_width,
            object_payload_width: objects.object_payload_width(),
            map,
            ray_conv1_weight,
            ray_conv1_coord_bias,
            ray_conv2_weight,
            ray_conv2_bias,
            ray_fc,
            objects,
        })
    }

    /// Runs the polar map conv, 1D circular ray conv, and top-down object-attention
    /// encoders (`query` driven by `[self_goal, query_context]`), writing
    /// `[self_goal, map_feat(16), ray_feat(16), nearest(6), pooled(32)]`
    /// into `out` and returning its length (`self_width + 70`).
    pub(crate) fn encode_features<const N: usize>(
        &self,
        inputs: Inputs<'_, N>,
        query_context: &[f32],
        out: &mut [f32],
    ) -> Result<usize, &'static str> {
        let len = self.self_width + CREATURE_FEATURE_EXTRAS;
        if out.len() < len
            || inputs.self_goal.len() != self.self_width
            || query_context.len() != self.query_context_width
            || N != self.object_payload_width + 1
            || inputs.cells.len() != 1472
            || (!inputs.water_cells.is_empty() && inputs.water_cells.len() != 1472)
            || inputs.rays.len() != 128
            || inputs.objects.len() != 32
            || !all_finite(inputs.self_goal)
            || !all_finite(query_context)
            || !all_finite(inputs.cells.as_flattened())
            || !all_finite(inputs.water_cells)
            || !all_finite(inputs.rays.as_flattened())
            || !all_finite(inputs.nearest)
            || !all_finite(inputs.objects.as_flattened())
        {
            return Err("invalid polar policy input shape or value");
        }
        if inputs.objects.iter().any(|o| o[0] != 0.0 && o[0] != 1.0) {
            return Err("invalid object mask");
        }

        let mut map_feat = [0.0_f32; 16];
        self.map
            .encode_into(inputs.cells, inputs.water_cells, &mut map_feat);

        let mut near_rays = [[0.0_f32; 4]; 128];
        for (dst, src) in near_rays.iter_mut().zip(inputs.rays.iter()) {
            *dst = [src[0], near_field_proximity(src[0], src[1]), src[2], src[3]];
        }
        let mut rc1_out = [[0.0_f32; 64]; 8];
        ray_conv1_into(
            &near_rays,
            &self.ray_conv1_weight,
            &self.ray_conv1_coord_bias,
            &mut rc1_out,
        );
        let mut rc2_out = [[0.0_f32; 32]; 8];
        ray_conv2_into(
            &rc1_out,
            &self.ray_conv2_weight,
            &self.ray_conv2_bias,
            &mut rc2_out,
        );
        let mut pooled_rays = [0.0_f32; 128];
        ray_max_pool_into(&rc2_out, &mut pooled_rays);
        let mut ray_feat = [0.0_f32; 16];
        self.ray_fc.run_into(&pooled_rays, &mut ray_feat, true);

        let s = self.self_width;
        let query_len = s + self.query_context_width;
        let mut query_in = [0.0_f32; MAX_QUERY_WIDTH];
        query_in[..s].copy_from_slice(inputs.self_goal);
        query_in[s..query_len].copy_from_slice(query_context);
        let mut pooled = [0.0_f32; 32];
        self.objects
            .encode_into(&query_in[..query_len], inputs.objects, &mut pooled);

        let nearest_feat = encode_near_field_nearest(inputs.nearest);
        out[..s].copy_from_slice(inputs.self_goal);
        out[s..s + 16].copy_from_slice(&map_feat);
        out[s + 16..s + 32].copy_from_slice(&ray_feat);
        out[s + 32..s + 38].copy_from_slice(&nearest_feat);
        out[s + 38..s + 70].copy_from_slice(&pooled);
        Ok(len)
    }

    /// Inspection-only top-down object attention softmax weights for `[self_goal, query_context]`.
    #[cold]
    pub(crate) fn object_attention_weights<const N: usize>(
        &self,
        self_goal: &[f32],
        query_context: &[f32],
        objects: &[[f32; N]; 32],
    ) -> [f32; 32] {
        let mut weights = [0.0_f32; 32];
        let s = self.self_width;
        let query_len = s + self.query_context_width;
        if self_goal.len() != s
            || query_context.len() != self.query_context_width
            || N != self.object_payload_width + 1
            || !all_finite(self_goal)
            || !all_finite(query_context)
            || !all_finite(objects.as_flattened())
        {
            return weights;
        }
        let mut query_in = [0.0_f32; MAX_QUERY_WIDTH];
        query_in[..s].copy_from_slice(self_goal);
        query_in[s..query_len].copy_from_slice(query_context);
        self.objects
            .attention_weights_into(&query_in[..query_len], objects, &mut weights);
        weights
    }
}
