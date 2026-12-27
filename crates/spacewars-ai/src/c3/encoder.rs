//! Shared C3 feature extraction. Legacy flight policies use [`CompiledEncoder`]
//! (`rays_fc` 512->32, 2-ch polar cells, 3×8 pool, single-head object attention);
//! creature policies use [`CompiledCreatureEncoder`] (3-ch solid+hazard polar
//! conv with 3×16 22.5° radial pool, 1D circular ray conv keeping 32×11.25°
//! sectors, and 4-head masked object attention).
use super::layers::{
    PackedLinear, SplitRow32, SplitRow64, all_finite, conv1_into, conv2_into, pool_into,
    pool_radial_into, ray_conv1_into, ray_conv2_into,
};
use engine_rapier::world::polar::policy::{
    BAND_EDGES_BODY_LENGTHS, DISTANCE_SCALE, POLAR_CELL_COUNT,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Spatial/object features appended after `self_goal` by [`CompiledCreatureEncoder`]:
/// `16` map + `16` rays + `6` nearest + `32` object attention = `70`.
pub(crate) const CREATURE_FEATURE_EXTRAS: usize = 70;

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
    object_width: usize,
    trunk_units: usize,
    recurrent_units: usize,
    heads: usize,
) -> BTreeMap<String, Vec<usize>> {
    let mut expected = BTreeMap::new();
    for (name, input, output) in [
        ("map_fc", 384, 16),
        ("ray_fc", 256, 16),
        ("object_fc1", object_width - 1, 32),
        ("object_fc2", 32, 32),
        ("query", self_width, 32),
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
    pub hazard_cells: &'a [f32],
    pub rays: &'a [[f32; 4]],
    pub nearest: &'a [f32; 6],
    pub objects: &'a [[f32; N]],
}

const MAX_SELF_WIDTH: usize = 64;
const MAX_FUSION_INPUT: usize = MAX_SELF_WIDTH + 102;

/// Shared 2-layer circular polar-grid CNN (`conv1 -> conv2 -> pool -> map_fc`).
#[derive(Debug, Clone)]
struct CompiledMapConv {
    conv1_weight: [[[[f32; 3]; 3]; 2]; 8],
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
    fn new(weights: &BTreeMap<String, Tensor>, expected_out: usize) -> Result<Self, &'static str> {
        let get = |name: &str| weights.get(name).ok_or("missing C3 encoder tensor");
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

        let map_fc = PackedLinear::from_tensors(get("map_fc.weight")?, get("map_fc.bias")?)?;
        if map_fc.in_dim() != 192 || get("map_fc.bias")?.values.len() != expected_out {
            return Err("invalid map_fc tensor shape");
        }
        Ok(Self {
            conv1_weight,
            conv1_bias,
            conv1_coord_bias,
            conv2_weight,
            conv2_bias,
            map_fc,
        })
    }

    #[inline]
    fn encode_into(&self, cells: &[[f32; 2]], out: &mut [f32]) {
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
        self.map_fc.run_into(&pooled_map, out, true);
    }
}

/// Creature 2-layer circular polar-grid CNN (`conv1` 3 dynamic + 2 radial coord
/// channels -> `conv2` -> radial-only 3×16 pool keeping 22.5° sectors -> `map_fc` 384->16).
#[derive(Debug, Clone)]
struct CompiledCreatureMapConv {
    conv1_weight: [[[[f32; 3]; 3]; 3]; 8],
    conv1_bias: [f32; 8],
    /// Pre-folded contribution of the two constant radial-coordinate channels
    /// (`BAND_EDGES_BODY_LENGTHS[y]` and `[y + 1]` divided by `DISTANCE_SCALE`)
    /// for each output `(channel, row)`.
    conv1_coord_bias: [[f32; 12]; 8],
    conv2_weight: [[[[f32; 3]; 3]; 8]; 8],
    conv2_bias: [f32; 8],
    map_fc: PackedLinear,
}

impl CompiledCreatureMapConv {
    fn new(weights: &BTreeMap<String, Tensor>, expected_out: usize) -> Result<Self, &'static str> {
        let get = |name: &str| {
            weights
                .get(name)
                .ok_or("missing C3 creature encoder tensor")
        };
        let conv1_w = get("conv1.weight")?;
        let conv1_b = get("conv1.bias")?;
        if conv1_w.shape != [8, 5, 3, 3] || conv1_b.shape != [8] {
            return Err("invalid conv1 tensor shape");
        }
        let mut conv1_weight = [[[[0.0_f32; 3]; 3]; 3]; 8];
        let mut conv1_coord_bias = [[0.0_f32; 12]; 8];
        for (ch, (w_dst, bias_dst)) in conv1_weight
            .iter_mut()
            .zip(conv1_coord_bias.iter_mut())
            .enumerate()
        {
            let filter = &conv1_w.values[ch * 45..(ch + 1) * 45];
            for (ic, ic_dst) in w_dst.iter_mut().enumerate() {
                for (kr, kr_dst) in ic_dst.iter_mut().enumerate() {
                    let base = ic * 9 + kr * 3;
                    *kr_dst = [filter[base], filter[base + 1], filter[base + 2]];
                }
            }
            for (r, r_dst) in bias_dst.iter_mut().enumerate() {
                let mut offset = 0.0_f32;
                for ic in 3_usize..5 {
                    for kr in 0_usize..3 {
                        let Some(y) = (r * 2 + kr).checked_sub(1).filter(|&y| y < 23) else {
                            continue;
                        };
                        let edge = BAND_EDGES_BODY_LENGTHS[y + (ic - 3)] / DISTANCE_SCALE;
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
        if map_fc.in_dim() != 384 || get("map_fc.bias")?.values.len() != expected_out {
            return Err("invalid map_fc tensor shape");
        }
        Ok(Self {
            conv1_weight,
            conv1_bias,
            conv1_coord_bias,
            conv2_weight,
            conv2_bias,
            map_fc,
        })
    }

    #[inline]
    fn encode_into(&self, cells: &[[f32; 2]], hazard_cells: &[f32], out: &mut [f32]) {
        let mut map_in = [[SplitRow64::ZERO; 23]; 3];
        let [ch0_plane, ch1_plane, ch2_plane] = &mut map_in;
        let has_hazards = hazard_cells.len() == POLAR_CELL_COUNT;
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
            if has_hazards {
                let row_haz = &hazard_cells[r * 64..(r + 1) * 64];
                let ch2 = &mut ch2_plane[r];
                for a in 0..16 {
                    ch2.p0[a] = row_haz[a * 4];
                    ch2.p1[a] = row_haz[a * 4 + 1];
                    ch2.p2[a] = row_haz[a * 4 + 2];
                    ch2.p3[a + 1] = row_haz[a * 4 + 3];
                }
                ch2.p3[0] = ch2.p3[16];
            }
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

        let mut pooled_map = [0.0_f32; 384];
        pool_radial_into(&conv2_out, &mut pooled_map);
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

    /// 4-head (`4 × 8 = 32`) masked object set-attention using the same 32-wide
    /// `query` and `object_fc2` projections with zero extra parameters so the
    /// policy can attend simultaneously to bullets, enemies, pickups, and goals.
    #[inline]
    fn encode_multihead4_into<const N: usize>(
        &self,
        self_goal: &[f32],
        objects_in: &[[f32; N]],
        pooled: &mut [f32; 32],
    ) {
        const HEADS: usize = 4;
        const HEAD_DIM: usize = 8;
        let inv_sqrt_head = 1.0 / libm::sqrtf(HEAD_DIM as f32);

        let mut query = [0.0_f32; 32];
        self.query.run_into(self_goal, &mut query, false);

        let mut objects = [[0.0_f32; 32]; 32];
        let mut active_indices = [0_usize; 32];
        let mut obj_count = 0_usize;
        for (idx, row) in objects_in.iter().enumerate() {
            if row[0] != 0.0 {
                active_indices[obj_count] = idx;
                obj_count += 1;
            }
        }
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
                objects[pos + k] = batch_out[k];
            }
            pos += 4;
        }
        let mut obj_hidden = [0.0_f32; 32];
        while pos < obj_count {
            let row = &objects_in[active_indices[pos]];
            self.object_fc1.run_into(&row[1..], &mut obj_hidden, true);
            self.object_fc2
                .run_into(&obj_hidden, &mut objects[pos], true);
            pos += 1;
        }

        *pooled = [0.0_f32; 32];
        if obj_count > 0 {
            let mut scores = [0.0_f32; 32];
            let mut weights = [0.0_f32; 32];
            for head in 0..HEADS {
                let off = head * HEAD_DIM;
                let q = &query[off..off + HEAD_DIM];
                let mut max = f32::NEG_INFINITY;
                for (i, obj) in objects[..obj_count].iter().enumerate() {
                    let s = obj[off..off + HEAD_DIM]
                        .iter()
                        .zip(q)
                        .map(|(a, b)| a * b)
                        .sum::<f32>()
                        * inv_sqrt_head;
                    scores[i] = s;
                    if s > max {
                        max = s;
                    }
                }
                let mut total = 0.0_f32;
                for (dst, &score) in weights[..obj_count].iter_mut().zip(&scores[..obj_count]) {
                    let w = libm::expf(score - max);
                    *dst = w;
                    total += w;
                }
                let inv_total = 1.0 / total;
                let dst_slice = &mut pooled[off..off + HEAD_DIM];
                for (obj, &w) in objects[..obj_count].iter().zip(&weights[..obj_count]) {
                    let norm = w * inv_total;
                    for (dst, &v) in dst_slice.iter_mut().zip(&obj[off..off + HEAD_DIM]) {
                        *dst += v * norm;
                    }
                }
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
        let map = CompiledMapConv::new(weights, 32)?;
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
        self.map.encode_into(inputs.cells, &mut map_feat);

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

/// Pre-indexed, packed lean structured creature encoder (`C3 v6`):
/// - `cells` + `hazard_cells`: 2D circular polar conv (`conv1` 3 dyn + 2 coord ->
///   `conv2` -> radial-only 3×16 pool keeping 22.5° sectors -> `map_fc` 384->16)
/// - `rays`: 1D circular conv with pre-folded `(sin, cos)` bearings
///   (`ray_conv1 -> ray_conv2` 8×32 keeping 11.25° sectors -> `ray_fc` 256->16)
/// - `objects`: 4-head (`4 × 8`) masked set attention (`object_fc1 -> object_fc2` attended by `query`)
#[derive(Debug, Clone)]
pub(crate) struct CompiledCreatureEncoder {
    self_width: usize,
    object_payload_width: usize,
    map: CompiledCreatureMapConv,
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
    pub(crate) fn new(weights: &BTreeMap<String, Tensor>) -> Result<Self, &'static str> {
        let get = |name: &str| {
            weights
                .get(name)
                .ok_or("missing C3 creature encoder tensor")
        };
        let map = CompiledCreatureMapConv::new(weights, 16)?;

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
        if ray_fc.in_dim() != 256 || get("ray_fc.bias")?.values.len() != 16 {
            return Err("invalid ray_fc tensor shape");
        }

        let objects = CompiledObjectAttention::new(weights)?;
        let self_width = objects.self_width();
        if self_width > MAX_SELF_WIDTH {
            return Err("unsupported C3 self feature width");
        }

        Ok(Self {
            self_width,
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

    /// Runs the polar map conv, 1D circular ray conv, and object-attention
    /// encoders, writing `[self_goal, map_feat(16), ray_feat(16), nearest(6), pooled(32)]`
    /// into `out` and returning its length (`self_width + 70`).
    pub(crate) fn encode_features<const N: usize>(
        &self,
        inputs: Inputs<'_, N>,
        out: &mut [f32],
    ) -> Result<usize, &'static str> {
        let len = self.self_width + CREATURE_FEATURE_EXTRAS;
        if out.len() < len
            || inputs.self_goal.len() != self.self_width
            || N != self.object_payload_width + 1
            || inputs.cells.len() != 1472
            || (!inputs.hazard_cells.is_empty() && inputs.hazard_cells.len() != POLAR_CELL_COUNT)
            || inputs.rays.len() != 128
            || inputs.objects.len() != 32
            || !all_finite(inputs.self_goal)
            || !all_finite(inputs.cells.as_flattened())
            || !all_finite(inputs.hazard_cells)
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
            .encode_into(inputs.cells, inputs.hazard_cells, &mut map_feat);

        let mut rc1_out = [[0.0_f32; 64]; 8];
        ray_conv1_into(
            inputs.rays,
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
        let mut ray_feat = [0.0_f32; 16];
        self.ray_fc
            .run_into(rc2_out.as_flattened(), &mut ray_feat, true);

        let mut pooled = [0.0_f32; 32];
        self.objects
            .encode_multihead4_into(inputs.self_goal, inputs.objects, &mut pooled);

        let s = self.self_width;
        out[..s].copy_from_slice(inputs.self_goal);
        out[s..s + 16].copy_from_slice(&map_feat);
        out[s + 16..s + 32].copy_from_slice(&ray_feat);
        out[s + 32..s + 38].copy_from_slice(inputs.nearest);
        out[s + 38..s + 70].copy_from_slice(&pooled);
        Ok(len)
    }
}
