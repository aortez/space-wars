//! Evolvable polar policy for the creature senses and held control profile.
use crate::model::{MAX_MODEL_BYTES, ModelError};
use engine_common::brain_controls::{
    BrainBinding, CREATURE_PROFILE, CREATURE_SENSES, CREATURE_SLOTS,
};
use engine_rapier::world::polar::policy::CREATURE_SELF_FEATURES;
pub use engine_rapier::world::polar::{
    PolarSensor,
    policy::{CREATURE_OBJECT_WIDTH, CreatureObservation},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub use crate::evolution_draws::EvolutionDraws;
pub(crate) mod encoder;
pub(crate) mod layers;
use encoder::{CompiledEncoder, Inputs, Tensor};
use layers::{DenseLinear, PackedLinear, all_finite, fast_sigmoid_16_into};
use std::sync::Arc;

pub const ARCHITECTURE: &str = "polar-conv8x8-coordinates-set-attention32-mgu16-mlp64x64-v2";
pub const DECISION_TICKS: u32 = 1;
pub const PARAMETER_LIMIT: f32 = 8.0;
pub const RECURRENT_UNITS: usize = 16;

/// Per-episode recurrent working memory carried across ticks for one [`C3Genome`] rollout.
/// Starts at zero on episode entry and resets between visits.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct C3State {
    pub hidden: [f32; RECURRENT_UNITS],
}

/// Whole-episode or single-tick causal knockout applied to a [`C3Genome`] without
/// altering its saved weights or training hot path.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum C3Lesion {
    #[default]
    None,
    /// Clamp all 16 MGU units (`h[0..16]`) to zero (purely stateless knockout).
    NoMemory,
    /// Clamp the 8 slower MGU units (`h[8..16]`) to zero, keeping fast units intact.
    NoSlowMem,
    /// Clamp the 8 faster MGU units (`h[0..8]`) to zero, keeping slow units intact.
    NoFastMem,
    /// Zero the 23x64 polar occupancy grid (`geometry.cells`).
    NoCells,
    /// Zero the 128 polar depth rays (`geometry.rays`).
    NoRays,
    /// Zero all masked object records (`objects`).
    NoObjects,
    /// Zero previous controls (`self_goal[27..31]`).
    NoPrevCtrl,
    /// Zero the local goal vector (`self_goal[0..2]`).
    NoGoal,
}

impl C3Lesion {
    /// All active (non-`None`) causal knockouts in canonical analysis order.
    pub const KNOCKOUTS: [Self; 8] = [
        Self::NoMemory,
        Self::NoSlowMem,
        Self::NoFastMem,
        Self::NoCells,
        Self::NoRays,
        Self::NoObjects,
        Self::NoPrevCtrl,
        Self::NoGoal,
    ];

    pub const fn slug(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::NoMemory => "no_memory",
            Self::NoSlowMem => "no_slow_mem",
            Self::NoFastMem => "no_fast_mem",
            Self::NoCells => "no_cells",
            Self::NoRays => "no_rays",
            Self::NoObjects => "no_objects",
            Self::NoPrevCtrl => "no_prev_ctrl",
            Self::NoGoal => "no_goal",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "Intact",
            Self::NoMemory => "No Memory",
            Self::NoSlowMem => "No Slow Mem",
            Self::NoFastMem => "No Fast Mem",
            Self::NoCells => "No Cells",
            Self::NoRays => "No Rays",
            Self::NoObjects => "No Objects",
            Self::NoPrevCtrl => "No Prev Ctrl",
            Self::NoGoal => "No Goal",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::None => "Lesion",
            Self::NoMemory => "No Mem",
            Self::NoSlowMem => "No Slow",
            Self::NoFastMem => "No Fast",
            Self::NoCells => "No Cell",
            Self::NoRays => "No Ray",
            Self::NoObjects => "No Obj",
            Self::NoPrevCtrl => "No Prev",
            Self::NoGoal => "No Goal",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::None => Self::NoMemory,
            Self::NoMemory => Self::NoSlowMem,
            Self::NoSlowMem => Self::NoFastMem,
            Self::NoFastMem => Self::NoCells,
            Self::NoCells => Self::NoRays,
            Self::NoRays => Self::NoObjects,
            Self::NoObjects => Self::NoPrevCtrl,
            Self::NoPrevCtrl => Self::NoGoal,
            Self::NoGoal => Self::None,
        }
    }

    /// Bitmask of recurrent hidden units kept active (`bit i == 1` keeps `h[i]`).
    pub const fn hidden_mask(self) -> u16 {
        match self {
            Self::NoMemory => 0x0000,
            Self::NoSlowMem => 0x00FF,
            Self::NoFastMem => 0xFF00,
            _ => 0xFFFF,
        }
    }

    /// Applies any sensory-input knockout to `observation` in place.
    pub fn apply_observation(self, observation: &mut CreatureObservation) {
        match self {
            Self::NoCells => observation.geometry.cells.fill([0.0; 2]),
            Self::NoRays => observation.geometry.rays.fill([0.0; 4]),
            Self::NoObjects => observation.objects = [[0.0; CREATURE_OBJECT_WIDTH]; 32],
            Self::NoPrevCtrl => observation.self_goal[27..31].fill(0.0),
            Self::NoGoal => observation.self_goal[..2].fill(0.0),
            Self::None | Self::NoMemory | Self::NoSlowMem | Self::NoFastMem => {}
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GenomeFile {
    version: u32,
    architecture: String,
    binding: BrainBinding,
    cadence_ticks: u32,
    weights: BTreeMap<String, Tensor>,
}

/// A validated, immutable set of weights with a content-addressed identity.
#[derive(Debug, Clone)]
pub struct C3Genome {
    file: GenomeFile,
    id: String,
    compiled: Arc<CompiledGenome>,
}

#[derive(Debug)]
struct CompiledGenome {
    encoder: CompiledEncoder,
    rec_gate: PackedLinear,
    rec_cand: PackedLinear,
    actor: DenseLinear,
}

/// Signed contributions to each actor preactivation, before its output tanh,
/// plus the recurrent working memory and update-gate activations for this tick.
/// Row order is the creature control profile. Column j is the final hidden
/// activation j times that action's learned output weight j.
pub struct ActionTrace {
    pub outputs: [f32; 4],
    pub biases: [f32; 4],
    pub contributions: [[f32; 64]; 4],
    pub prev_hidden: [f32; RECURRENT_UNITS],
    pub hidden: [f32; RECURRENT_UNITS],
    pub gate: [f32; RECURRENT_UNITS],
}

/// Reference fan-in (`fusion2`, `actor`, `query`) where per-tensor mutation
/// sigma equals the caller's configured `sigma` unchanged.
const REFERENCE_FAN_IN: f32 = 64.0;
const MIN_TENSOR_SIGMA_SCALE: f32 = 0.35;
const MAX_TENSOR_SIGMA_SCALE: f32 = 2.0;

/// Fan-in-normalized step multiplier derived from a tensor's shape so wide
/// projections (`rays_fc`, `fan_in = 512` -> `0.35x`) do not inflate with noise
/// while narrow layers (`object_fc1`, `fan_in = 16` -> `2.0x`) move at the same
/// relative share of their Xavier init RMS. Biases keep `1.0x`.
fn tensor_sigma_scale(name: &str, shape: &[usize]) -> f32 {
    if name.ends_with(".bias") || shape.len() < 2 {
        return 1.0;
    }
    let fan_in: usize = shape[1..].iter().product();
    if fan_in == 0 {
        return 1.0;
    }
    (REFERENCE_FAN_IN / fan_in as f32)
        .sqrt()
        .clamp(MIN_TENSOR_SIGMA_SCALE, MAX_TENSOR_SIGMA_SCALE)
}

/// Splits a perturbation budget across logical layers: one per non-empty layer
/// while the budget lasts, then the rest weighted by `sqrt(layer_size)` (capped
/// at each layer's capacity) so compact decision, recurrent, and spatial layers
/// (`actor`, `conv1`, `object_fc1`, `rec_*`) keep evolving alongside wide dense
/// projections (`rays_fc`, `fusion1`) instead of being starved 60:1.
fn layer_budgets(sizes: &[usize], budget: usize) -> Vec<usize> {
    let total_cap: usize = sizes.iter().sum();
    let target = budget.min(total_cap);
    let mut shares = vec![0; sizes.len()];
    let mut left = target;
    for (share, &size) in shares.iter_mut().zip(sizes) {
        if left == 0 {
            break;
        }
        if size > 0 {
            *share = 1;
            left -= 1;
        }
    }
    if left == 0 {
        return shares;
    }
    let weights: Vec<f64> = sizes
        .iter()
        .zip(&shares)
        .map(|(&size, &share)| {
            if size > share {
                (size as f64).sqrt()
            } else {
                0.0
            }
        })
        .collect();
    let weight_sum: f64 = weights.iter().sum();
    if weight_sum <= 0.0 {
        return shares;
    }
    let mut remainders: Vec<(f64, usize, usize)> = Vec::with_capacity(sizes.len());
    let mut assigned = 0usize;
    for (i, (&size, &w)) in sizes.iter().zip(&weights).enumerate() {
        let room = size - shares[i];
        if room == 0 || w <= 0.0 {
            continue;
        }
        let exact = left as f64 * (w / weight_sum);
        let add = (exact.floor() as usize).min(room);
        shares[i] += add;
        assigned += add;
        if shares[i] < size {
            remainders.push((exact - add as f64, size, i));
        }
    }
    let mut extra = left - assigned;
    remainders.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    for &(_, _, i) in &remainders {
        if extra == 0 {
            break;
        }
        if shares[i] < sizes[i] {
            shares[i] += 1;
            extra -= 1;
        }
    }
    // If any layers capped out, spill remaining budget to the largest layers with room.
    if extra > 0 {
        let mut by_size: Vec<usize> = (0..sizes.len()).collect();
        by_size.sort_by_key(|&i| std::cmp::Reverse(sizes[i]));
        for i in by_size {
            if extra == 0 {
                break;
            }
            let room = sizes[i] - shares[i];
            let add = room.min(extra);
            shares[i] += add;
            extra -= add;
        }
    }
    shares
}

fn shapes() -> BTreeMap<String, Vec<usize>> {
    let mut expected = encoder::shapes(
        CREATURE_SELF_FEATURES.len(),
        CREATURE_OBJECT_WIDTH,
        CREATURE_SLOTS.len(),
    );
    let rec_in = 64 + RECURRENT_UNITS;
    expected.insert("fusion2.weight".into(), vec![64, rec_in]);
    expected.insert("rec_gate.weight".into(), vec![RECURRENT_UNITS, rec_in]);
    expected.insert("rec_gate.bias".into(), vec![RECURRENT_UNITS]);
    expected.insert("rec_cand.weight".into(), vec![RECURRENT_UNITS, rec_in]);
    expected.insert("rec_cand.bias".into(), vec![RECURRENT_UNITS]);
    expected
}

impl C3Genome {
    pub fn random(seed: u64, candidate: usize) -> Self {
        let mut rng = EvolutionDraws::new(seed, 0, candidate, b"initial");
        let weights = shapes()
            .into_iter()
            .map(|(name, shape)| {
                // A fan-in scaled uniform initialization keeps large ray and fusion
                // layers responsive to input. Retention gate biases span fast to
                // multi-second half-lives at 60 Hz; all other biases start at zero.
                let fan_in = shape[1..].iter().product::<usize>();
                let limit = (3.0 / fan_in as f32).sqrt();
                let count = shape.iter().product::<usize>();
                let values = if name == "rec_gate.bias" {
                    // Span fast (~0.02 s) to ~0.5 s resting half-lives at 60 Hz
                    // while staying in sigmoid's active slope so sensory events
                    // can still gate slow units open or latch them closed.
                    let denom = count.saturating_sub(1).max(1) as f32;
                    (0..count)
                        .map(|i| -0.5 - 3.3 * (i as f32 / denom))
                        .collect()
                } else if shape.len() == 1 {
                    vec![0.0; count]
                } else {
                    (0..count).map(|_| rng.signed() * limit).collect()
                };
                (name, Tensor { shape, values })
            })
            .collect();
        Self::from_file(GenomeFile {
            version: 1,
            architecture: ARCHITECTURE.into(),
            binding: BrainBinding::creature(),
            cadence_ticks: DECISION_TICKS,
            weights,
        })
    }

    fn from_file(file: GenomeFile) -> Self {
        // Field order, tensor names in ascending byte order and row-major f32
        // values are the v1 identity and mutation traversal contracts.
        let bytes = serde_json::to_vec(&file).expect("finite C3 parameters");
        let mut hash = Sha256::new();
        hash.update(b"spacewars.c3_genome.v1\0");
        hash.update(bytes);
        let encoder = CompiledEncoder::new(&file.weights).expect("validated C3 encoder weights");
        let rec_gate = PackedLinear::from_tensors(
            &file.weights["rec_gate.weight"],
            &file.weights["rec_gate.bias"],
        )
        .expect("validated C3 rec_gate weights");
        let rec_cand = PackedLinear::from_tensors(
            &file.weights["rec_cand.weight"],
            &file.weights["rec_cand.bias"],
        )
        .expect("validated C3 rec_cand weights");
        let actor =
            DenseLinear::from_tensors(&file.weights["actor.weight"], &file.weights["actor.bias"])
                .expect("validated C3 actor weights");
        Self {
            file,
            id: format!("{:x}", hash.finalize()),
            compiled: Arc::new(CompiledGenome {
                encoder,
                rec_gate,
                rec_cand,
                actor,
            }),
        }
    }

    /// Layer-balanced mutation. `resets` weights are redrawn from
    /// `N(0, 2 * local_sigma)` across layers weighted by `sqrt(layer_size)`,
    /// then `perturbations` distinct weights get `N(0, local_sigma)` added
    /// using `sqrt(layer_size)` layer budgets and fan-in-normalized step size
    /// (`local_sigma = sigma * tensor_sigma_scale`).
    pub fn mutated(
        &self,
        draws: &mut EvolutionDraws,
        perturbations: usize,
        resets: usize,
        sigma: f32,
    ) -> Result<Self, ModelError> {
        if !(0.0..=PARAMETER_LIMIT).contains(&sigma) {
            return Err(ModelError("invalid C3 mutation sigma".into()));
        }
        let mut file = self.file.clone();
        let mut layers: Vec<(&str, usize, usize)> = Vec::new();
        let mut scales: Vec<f32> = Vec::with_capacity(self.parameter_count());
        let mut offset = 0usize;
        for (name, tensor) in &self.file.weights {
            let layer = name.split('.').next().unwrap_or(name);
            let len = tensor.values.len();
            let scale = tensor_sigma_scale(name, &tensor.shape);
            scales.extend(std::iter::repeat_n(scale, len));
            match layers.last_mut() {
                Some((last, _, size)) if *last == layer => *size += len,
                _ => layers.push((layer, offset, len)),
            }
            offset += len;
        }
        let sizes: Vec<usize> = layers.iter().map(|(_, _, size)| *size).collect();
        let mut values: Vec<&mut f32> = file
            .weights
            .values_mut()
            .flat_map(|t| t.values.iter_mut())
            .collect();
        let resets = resets.min(values.len());
        let perturbations = perturbations.min(values.len() - resets);
        if resets > 0 && !layers.is_empty() {
            let layer_weights: Vec<usize> = sizes
                .iter()
                .map(|&s| ((s as f64).sqrt().round() as usize).max(1))
                .collect();
            let total_weight: usize = layer_weights.iter().sum();
            for _ in 0..resets {
                let mut pick = draws.index(total_weight);
                let mut chosen = layers.len() - 1;
                for (i, &w) in layer_weights.iter().enumerate() {
                    if pick < w {
                        chosen = i;
                        break;
                    }
                    pick -= w;
                }
                let (_, layer_offset, layer_size) = layers[chosen];
                let idx = layer_offset + draws.index(layer_size);
                let local_sigma = sigma * scales[idx];
                *values[idx] =
                    (draws.normal() * 2. * local_sigma).clamp(-PARAMETER_LIMIT, PARAMETER_LIMIT);
            }
        }
        for (&(_, layer_offset, layer_size), budget) in
            layers.iter().zip(layer_budgets(&sizes, perturbations))
        {
            for index in draws.distinct(layer_size, budget) {
                let idx = layer_offset + index;
                let local_sigma = sigma * scales[idx];
                let value = &mut *values[idx];
                *value = (*value + draws.normal() * local_sigma)
                    .clamp(-PARAMETER_LIMIT, PARAMETER_LIMIT);
            }
        }
        Ok(Self::from_file(file))
    }

    /// Focuses mutation onto one uniformly chosen logical layer (its weights
    /// and biases together) with fan-in-normalized step sizes so evolution can
    /// adjust a decision head or single sensory pathway without perturbing
    /// working layers elsewhere.
    pub fn mutated_single_layer(
        &self,
        draws: &mut EvolutionDraws,
        perturbations: usize,
        resets: usize,
        sigma: f32,
    ) -> Result<Self, ModelError> {
        if !(0.0..=PARAMETER_LIMIT).contains(&sigma) {
            return Err(ModelError("invalid C3 mutation sigma".into()));
        }
        let mut file = self.file.clone();
        let mut layers: Vec<(&str, usize, usize)> = Vec::new();
        let mut scales: Vec<f32> = Vec::with_capacity(self.parameter_count());
        let mut offset = 0usize;
        for (name, tensor) in &self.file.weights {
            let layer = name.split('.').next().unwrap_or(name);
            let len = tensor.values.len();
            let scale = tensor_sigma_scale(name, &tensor.shape);
            scales.extend(std::iter::repeat_n(scale, len));
            match layers.last_mut() {
                Some((last, _, size)) if *last == layer => *size += len,
                _ => layers.push((layer, offset, len)),
            }
            offset += len;
        }
        if layers.is_empty() {
            return Ok(Self::from_file(file));
        }
        let (_, layer_offset, layer_size) = layers[draws.index(layers.len())];
        let mut values: Vec<&mut f32> = file
            .weights
            .values_mut()
            .flat_map(|t| t.values.iter_mut())
            .collect();
        let resets = resets.min(layer_size);
        let perturbations = perturbations.min(layer_size);
        for index in draws.distinct(layer_size, resets) {
            let idx = layer_offset + index;
            let local_sigma = sigma * scales[idx];
            *values[idx] =
                (draws.normal() * 2. * local_sigma).clamp(-PARAMETER_LIMIT, PARAMETER_LIMIT);
        }
        for index in draws.distinct(layer_size, perturbations) {
            let idx = layer_offset + index;
            let local_sigma = sigma * scales[idx];
            let value = &mut *values[idx];
            *value =
                (*value + draws.normal() * local_sigma).clamp(-PARAMETER_LIMIT, PARAMETER_LIMIT);
        }
        Ok(Self::from_file(file))
    }

    /// Surgically mutates a single uniformly chosen output row of `actor`
    /// (`Move`, `Jump`, `Run`, or `Dive` — 64 weights + 1 bias) without
    /// altering any other output row or upstream vision/memory layer.
    /// Half of draws perform a polarity/re-centering escape (negating the row
    /// weights and bias at dampened scale plus noise) so deeply saturated
    /// binary heads (e.g. `Dive` stuck at 99.9% ON) can cross zero in one step.
    pub fn mutated_actor_row(
        &self,
        draws: &mut EvolutionDraws,
        sigma: f32,
    ) -> Result<Self, ModelError> {
        if !(0.0..=PARAMETER_LIMIT).contains(&sigma) {
            return Err(ModelError("invalid C3 mutation sigma".into()));
        }
        let mut file = self.file.clone();
        let Some(bias_tensor) = file.weights.get("actor.bias") else {
            return Ok(Self::from_file(file));
        };
        let rows = bias_tensor.values.len();
        if rows == 0 {
            return Ok(Self::from_file(file));
        }
        let row = draws.index(rows);
        let flip_escape = draws.index(2) == 0;
        if let Some(weight_tensor) = file.weights.get_mut("actor.weight") {
            let cols = weight_tensor.shape.get(1).copied().unwrap_or(0);
            let row_slice = &mut weight_tensor.values[row * cols..(row + 1) * cols];
            let weight_sigma = sigma * if flip_escape { 2.0 } else { 2.5 };
            for w in row_slice {
                let base = if flip_escape { -*w * 0.5 } else { *w };
                *w =
                    (base + draws.normal() * weight_sigma).clamp(-PARAMETER_LIMIT, PARAMETER_LIMIT);
            }
        }
        if let Some(bias_tensor) = file.weights.get_mut("actor.bias") {
            let bias_sigma = sigma * if flip_escape { 4.0 } else { 3.0 };
            let b = &mut bias_tensor.values[row];
            let base = if flip_escape { -*b * 0.5 } else { *b };
            *b = (base + draws.normal() * bias_sigma).clamp(-PARAMETER_LIMIT, PARAMETER_LIMIT);
        }
        Ok(Self::from_file(file))
    }

    /// The root mean square difference between two genomes' weights.
    pub fn distance(&self, other: &Self) -> f64 {
        let (sum, count) = self
            .file
            .weights
            .values()
            .zip(other.file.weights.values())
            .flat_map(|(a, b)| a.values.iter().zip(&b.values))
            .fold((0., 0_usize), |(sum, count), (a, b)| {
                (sum + (f64::from(*a) - f64::from(*b)).powi(2), count + 1)
            });
        (sum / count.max(1) as f64).sqrt()
    }

    /// Root mean square magnitude of each logical layer (weights and biases grouped by prefix),
    /// in deterministic layer-name order.
    pub fn layer_rms(&self) -> Vec<(String, f64)> {
        let mut grouped: Vec<(&str, f64, usize)> = Vec::new();
        for (name, tensor) in &self.file.weights {
            let layer = name.split('.').next().unwrap_or(name);
            let sum_sq: f64 = tensor.values.iter().map(|&v| f64::from(v).powi(2)).sum();
            match grouped.last_mut() {
                Some((last, sum, count)) if *last == layer => {
                    *sum += sum_sq;
                    *count += tensor.values.len();
                }
                _ => grouped.push((layer, sum_sq, tensor.values.len())),
            }
        }
        grouped
            .into_iter()
            .map(|(layer, sum, count)| (layer.to_owned(), (sum / count.max(1) as f64).sqrt()))
            .collect()
    }

    /// Root mean square parameter difference per logical layer between two genomes,
    /// in deterministic layer-name order.
    pub fn layer_distance(&self, other: &Self) -> Vec<(String, f64)> {
        let mut grouped: Vec<(&str, f64, usize)> = Vec::new();
        for ((name, a), (_, b)) in self.file.weights.iter().zip(other.file.weights.iter()) {
            let layer = name.split('.').next().unwrap_or(name);
            let sum_sq: f64 = a
                .values
                .iter()
                .zip(&b.values)
                .map(|(&va, &vb)| (f64::from(va) - f64::from(vb)).powi(2))
                .sum();
            let count = a.values.len().min(b.values.len());
            match grouped.last_mut() {
                Some((last, sum, total)) if *last == layer => {
                    *sum += sum_sq;
                    *total += count;
                }
                _ => grouped.push((layer, sum_sq, count)),
            }
        }
        grouped
            .into_iter()
            .map(|(layer, sum, count)| (layer.to_owned(), (sum / count.max(1) as f64).sqrt()))
            .collect()
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn binding(&self) -> &BrainBinding {
        &self.file.binding
    }

    pub fn parameter_count(&self) -> usize {
        self.file.weights.values().map(|t| t.values.len()).sum()
    }

    pub fn to_json(&self) -> Result<Vec<u8>, ModelError> {
        serde_json::to_vec(&self.file).map_err(|e| ModelError(e.to_string()))
    }

    pub fn from_json(bytes: &[u8]) -> Result<Self, ModelError> {
        if bytes.len() > MAX_MODEL_BYTES {
            return Err(ModelError("C3 file exceeds the size limit".into()));
        }
        let file: GenomeFile =
            serde_json::from_slice(bytes).map_err(|e| ModelError(e.to_string()))?;
        if file.version != 1
            || file.architecture != ARCHITECTURE
            || file.binding.profile != CREATURE_PROFILE
            || file.binding.senses != CREATURE_SENSES
            || file.cadence_ticks != DECISION_TICKS
        {
            return Err(ModelError("incompatible C3 genome contract".into()));
        }
        for required in ["move", "jump"] {
            if !file
                .binding
                .required_controls
                .iter()
                .any(|slot| slot == required)
            {
                return Err(ModelError(format!("C3 genome must require {required}")));
            }
        }
        let expected = shapes();
        if file.weights.len() != expected.len() {
            return Err(ModelError("invalid C3 tensor count".into()));
        }
        for (name, shape) in expected {
            let tensor = file
                .weights
                .get(&name)
                .ok_or_else(|| ModelError(format!("missing C3 tensor {name}")))?;
            if tensor.shape != shape
                || tensor.values.len() != shape.iter().product::<usize>()
                || tensor
                    .values
                    .iter()
                    .any(|v| !(-PARAMETER_LIMIT..=PARAMETER_LIMIT).contains(v))
            {
                return Err(ModelError(format!("invalid C3 tensor {name}")));
            }
        }
        Ok(Self::from_file(file))
    }

    /// Returns `(rec_gate_bias, outgoing_fusion2_rms)` for each of the 16 MGU
    /// memory units so offline and live analysis tools can inspect evolved
    /// retention timescales and readout weight magnitudes.
    pub fn recurrent_unit_stats(&self) -> [(f32, f32); RECURRENT_UNITS] {
        let gate_bias = &self.file.weights["rec_gate.bias"].values;
        let f2 = &self.file.weights["fusion2.weight"].values;
        let cols = 64 + RECURRENT_UNITS;
        std::array::from_fn(|unit| {
            let sum_sq: f64 = (0..64)
                .map(|row| f64::from(f2[row * cols + 64 + unit]).powi(2))
                .sum();
            (gate_bias[unit], (sum_sq / 64.0).sqrt() as f32)
        })
    }

    /// The body decoder validates the four post-activation outputs together
    /// and records a neutral decision if any slot is invalid. Advances `state`
    /// in place with the new recurrent hidden vector.
    pub fn infer(
        &self,
        observation: &CreatureObservation,
        state: &mut C3State,
    ) -> Result<[f32; 4], ModelError> {
        let (_, actions, next_state, _) = self.forward(observation, state)?;
        *state = next_state;
        Ok(actions)
    }

    /// Evaluates one decision with a causal [`C3Lesion`] applied, advancing
    /// `state` (with lesioned recurrent units kept clamped to zero).
    pub fn infer_lesioned(
        &self,
        observation: &CreatureObservation,
        state: &mut C3State,
        lesion: C3Lesion,
    ) -> Result<[f32; 4], ModelError> {
        if lesion == C3Lesion::None {
            return self.infer(observation, state);
        }
        let (_, actions, next_state, _) = self.forward_lesioned(observation, state, lesion)?;
        *state = next_state;
        Ok(actions)
    }

    /// Evaluates one decision against `state` without mutating it (for single-tick
    /// sensory ablation and probe analysis).
    pub fn infer_with_state(
        &self,
        observation: &CreatureObservation,
        state: &C3State,
    ) -> Result<[f32; 4], ModelError> {
        Ok(self.forward(observation, state)?.1)
    }

    /// Evaluates one decision against `state` under `lesion` without mutating
    /// `state` (for single-tick sensory attribution during live lesion replays).
    pub fn infer_with_lesioned_state(
        &self,
        observation: &CreatureObservation,
        state: &C3State,
        lesion: C3Lesion,
    ) -> Result<[f32; 4], ModelError> {
        if lesion == C3Lesion::None {
            return self.infer_with_state(observation, state);
        }
        Ok(self.forward_lesioned(observation, state, lesion)?.1)
    }

    /// Inspect the same forward pass as inference, advancing `state` and retaining
    /// each output unit's signed terms plus recurrent state/gate activations.
    pub fn inspect(
        &self,
        observation: &CreatureObservation,
        state: &mut C3State,
    ) -> Result<ActionTrace, ModelError> {
        self.inspect_lesioned(observation, state, C3Lesion::None)
    }

    /// Inspects one forward pass under `lesion`, advancing `state` identically
    /// to [`Self::infer_lesioned`].
    pub fn inspect_lesioned(
        &self,
        observation: &CreatureObservation,
        state: &mut C3State,
        lesion: C3Lesion,
    ) -> Result<ActionTrace, ModelError> {
        let prev_hidden = state.hidden;
        let (encoded, outputs, next_state, gate) = if lesion == C3Lesion::None {
            self.forward(observation, state)?
        } else {
            self.forward_lesioned(observation, state, lesion)?
        };
        *state = next_state;
        let weights = self.compiled.actor.weights();
        let contributions = std::array::from_fn(|action| {
            let row = &weights[action * encoded.len()..][..encoded.len()];
            std::array::from_fn(|unit| encoded[unit] * row[unit])
        });
        Ok(ActionTrace {
            outputs,
            biases: self
                .compiled
                .actor
                .bias()
                .try_into()
                .expect("validated actor bias shape"),
            contributions,
            prev_hidden,
            hidden: next_state.hidden,
            gate,
        })
    }

    fn forward(
        &self,
        observation: &CreatureObservation,
        state: &C3State,
    ) -> Result<ForwardOutput, ModelError> {
        if !all_finite(&state.hidden) {
            return Err(ModelError("invalid C3 recurrent state".into()));
        }
        let h1 = self
            .compiled
            .encoder
            .encode_trunk(Inputs {
                self_goal: &observation.self_goal,
                cells: &observation.geometry.cells,
                rays: &observation.geometry.rays,
                nearest: &observation.geometry.nearest,
                objects: &observation.objects,
            })
            .map_err(|err| ModelError(err.into()))?;

        let mut rec_in = [0.0_f32; 64 + RECURRENT_UNITS];
        rec_in[..64].copy_from_slice(&h1);
        rec_in[64..].copy_from_slice(&state.hidden);

        let mut gate_pre = [0.0_f32; RECURRENT_UNITS];
        self.compiled
            .rec_gate
            .run_into(&rec_in, &mut gate_pre, false);
        let mut gate = [0.0_f32; RECURRENT_UNITS];
        fast_sigmoid_16_into(&gate_pre, &mut gate);

        let mut cand = [0.0_f32; RECURRENT_UNITS];
        self.compiled.rec_cand.run_into(&rec_in, &mut cand, true);

        let mut next_h = [0.0_f32; RECURRENT_UNITS];
        for i in 0..RECURRENT_UNITS {
            let prev = state.hidden[i];
            next_h[i] = (prev + gate[i] * (cand[i] - prev)).clamp(-1.0, 1.0);
        }

        rec_in[64..].copy_from_slice(&next_h);
        let encoded = self.compiled.encoder.run_fusion2(&rec_in);
        let mut actions = [0.0_f32; 4];
        self.compiled.actor.run_into(&encoded, &mut actions, true);
        Ok((encoded, actions, C3State { hidden: next_h }, gate))
    }

    #[cold]
    fn forward_lesioned(
        &self,
        observation: &CreatureObservation,
        state: &C3State,
        lesion: C3Lesion,
    ) -> Result<ForwardOutput, ModelError> {
        if !all_finite(&state.hidden) {
            return Err(ModelError("invalid C3 recurrent state".into()));
        }
        let mut masked_obs;
        let obs_ref = match lesion {
            C3Lesion::NoCells
            | C3Lesion::NoRays
            | C3Lesion::NoObjects
            | C3Lesion::NoPrevCtrl
            | C3Lesion::NoGoal => {
                masked_obs = observation.clone();
                lesion.apply_observation(&mut masked_obs);
                &masked_obs
            }
            _ => observation,
        };
        let mask = lesion.hidden_mask();
        let mut prev_h = state.hidden;
        for (i, h) in prev_h.iter_mut().enumerate() {
            if (mask >> i) & 1 == 0 {
                *h = 0.0;
            }
        }
        let h1 = self
            .compiled
            .encoder
            .encode_trunk(Inputs {
                self_goal: &obs_ref.self_goal,
                cells: &obs_ref.geometry.cells,
                rays: &obs_ref.geometry.rays,
                nearest: &obs_ref.geometry.nearest,
                objects: &obs_ref.objects,
            })
            .map_err(|err| ModelError(err.into()))?;

        let mut rec_in = [0.0_f32; 64 + RECURRENT_UNITS];
        rec_in[..64].copy_from_slice(&h1);
        rec_in[64..].copy_from_slice(&prev_h);

        let mut gate_pre = [0.0_f32; RECURRENT_UNITS];
        self.compiled
            .rec_gate
            .run_into(&rec_in, &mut gate_pre, false);
        let mut gate = [0.0_f32; RECURRENT_UNITS];
        fast_sigmoid_16_into(&gate_pre, &mut gate);

        let mut cand = [0.0_f32; RECURRENT_UNITS];
        self.compiled.rec_cand.run_into(&rec_in, &mut cand, true);

        let mut next_h = [0.0_f32; RECURRENT_UNITS];
        for i in 0..RECURRENT_UNITS {
            if (mask >> i) & 1 == 0 {
                gate[i] = 0.0;
                next_h[i] = 0.0;
            } else {
                let prev = prev_h[i];
                next_h[i] = (prev + gate[i] * (cand[i] - prev)).clamp(-1.0, 1.0);
            }
        }

        rec_in[64..].copy_from_slice(&next_h);
        let encoded = self.compiled.encoder.run_fusion2(&rec_in);
        let mut actions = [0.0_f32; 4];
        self.compiled.actor.run_into(&encoded, &mut actions, true);
        Ok((encoded, actions, C3State { hidden: next_h }, gate))
    }
}

/// `(encoded_fusion2, action_outputs, next_recurrent_state, update_gate)`
type ForwardOutput = ([f32; 64], [f32; 4], C3State, [f32; RECURRENT_UNITS]);

#[cfg(test)]
mod tests;
