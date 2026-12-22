//! Evolvable polar policy for the creature senses and held control profile.
use crate::model::{MAX_MODEL_BYTES, ModelError};
use engine_common::brain_controls::{
    BrainBinding, CREATURE_PROFILE, CREATURE_SENSES, CREATURE_SLOTS,
};
use engine_rapier::world::polar::policy::CREATURE_SELF_FEATURES;
pub use engine_rapier::world::polar::{
    PolarSensor,
    policy::{
        CREATURE_OBJECT_WIDTH, CreatureObservation, SELF_DIVE_RECHARGING_INDEX,
        SELF_DIVE_RESERVE_INDEX, SELF_GOAL_RANGE, SELF_LEDGE_GRIP_INDEX, SELF_PREV_CTRL_RANGE,
        SELF_SUBMERGED_INDEX, SELF_TOUCH_RANGE, SELF_WATER_RANGE,
    },
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub use crate::evolution_draws::EvolutionDraws;
pub(crate) mod encoder;
pub(crate) mod layers;
use encoder::{CREATURE_FEATURE_EXTRAS, CompiledCreatureEncoder, Inputs, Tensor};
use layers::{
    DenseLinear, PackedLinear, all_finite, fast_sigmoid_16_into, fast_tanh_16_into,
    fast_tanh_pair16_into,
};
use std::sync::Arc;

pub const ARCHITECTURE: &str =
    "polar-conv8x8-rayconv-nearfield-diagrec48-hybrid16mgu16-topdown-water-v8";
pub const DECISION_TICKS: u32 = 1;
pub const PARAMETER_LIMIT: f32 = 8.0;
pub const TRUNK_UNITS: usize = 48;
/// Output width of the object-attention `query` projection (matching `object_fc2`).
pub const OBJECT_QUERY_UNITS: usize = encoder::OBJECT_QUERY_UNITS;
/// Fast fixed-leak units in `h2[0..16]` dedicated to reactive motor timing.
pub const FAST_RECURRENT_UNITS: usize = 16;
/// Minimal Gated Unit (MGU) input-gated latches in `h2[16..32]` for multi-second
/// event memory (dead-end turnarounds, fork choices, ledge/climb phases).
pub const LATCH_UNITS: usize = 16;
pub const RECURRENT_UNITS: usize = FAST_RECURRENT_UNITS + LATCH_UNITS;
/// Minimum per-unit leaky update rate `alpha` (~0.57 s half-life at 60 Hz).
pub const LEAK_ALPHA_MIN: f32 = 0.02;
/// Maximum per-unit leaky update rate `alpha` (~1-tick reactive update).
pub const LEAK_ALPHA_MAX: f32 = 0.98;
/// Initial leak logit for the fastest unit (`u00`, `alpha ≈ 0.90`).
pub const LEAK_LOGIT_FAST: f32 = 2.2;
/// Initial leak logit for the slowest fast-band unit in `h2[0..16]` (`u15`, `alpha ≈ 0.31`).
pub const LEAK_LOGIT_MID: f32 = -0.8;
/// Initial leak logit for the slowest diagonal `h1` unit (`u47`, `alpha ≈ 0.02`).
pub const LEAK_LOGIT_SLOW: f32 = -3.9;
/// Initial MGU latch gate bias range across `h2[16..32]` (`z ≈ 0.27` down to `z ≈ 0.011`
/// resting, able to hold multi-second state when closed and write in 1–2 ticks when triggered).
pub const LATCH_BIAS_FAST: f32 = -1.0;
pub const LATCH_BIAS_SLOW: f32 = -4.5;
/// Initial uniform bound for diagonal `h1` self-recurrence (`rec1.weight`).
const REC1_DIAG_INIT_LIMIT: f32 = 0.25;

/// Per-episode recurrent working memory carried across ticks for one [`C3Genome`] rollout:
/// a 48-unit diagonal leaky sensory-fusion layer (`h1`) feeding a 32-unit hybrid
/// decision trunk (`hidden` = `h2`: 16 fast leaky units + 16 MGU latches). Starts
/// at zero on episode entry and resets between visits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct C3State {
    pub h1: [f32; TRUNK_UNITS],
    pub hidden: [f32; RECURRENT_UNITS],
}

impl Default for C3State {
    fn default() -> Self {
        Self {
            h1: [0.0; TRUNK_UNITS],
            hidden: [0.0; RECURRENT_UNITS],
        }
    }
}

/// Whole-episode or single-tick causal knockout applied to a [`C3Genome`] without
/// altering its saved weights or training hot path.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum C3Lesion {
    #[default]
    None,
    /// Disable recurrent carry across all units in both `h1` and `h2` (stateless feedforward).
    NoMemory,
    /// Disable recurrent carry on the slower half of units in `h1` and `h2`, keeping fast units intact.
    NoSlowMem,
    /// Disable recurrent carry on the faster half of units in `h1` and `h2`, keeping slow units intact.
    NoFastMem,
    /// Zero the 23x64 polar occupancy grid (`geometry.cells`).
    NoCells,
    /// Clear the 23x64 polar water coverage map (`geometry.water_cells`), keeping immersion/reserve body state.
    NoWaterMap,
    /// Clear the water coverage map and reset water body state (`submerged_fraction`, `dive_reserve_fraction`, `dive_recharging`).
    NoWater,
    /// Zero the 128 polar depth rays (`geometry.rays`).
    NoRays,
    /// Zero the 8-sector body-touch ring and signed `ledge_grip` (`self_goal[31..40]`).
    NoTouch,
    /// Zero all masked object records (`objects`).
    NoObjects,
    /// Zero previous controls (`self_goal[27..31]`).
    NoPrevCtrl,
    /// Zero the local goal vector (`self_goal[0..2]`).
    NoGoal,
}

impl C3Lesion {
    /// All active (non-`None`) causal knockouts in canonical analysis order.
    pub const KNOCKOUTS: [Self; 11] = [
        Self::NoMemory,
        Self::NoSlowMem,
        Self::NoFastMem,
        Self::NoCells,
        Self::NoWaterMap,
        Self::NoWater,
        Self::NoRays,
        Self::NoTouch,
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
            Self::NoWaterMap => "no_water_map",
            Self::NoWater => "no_water",
            Self::NoRays => "no_rays",
            Self::NoTouch => "no_touch",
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
            Self::NoWaterMap => "No Water Map",
            Self::NoWater => "No Water",
            Self::NoRays => "No Rays",
            Self::NoTouch => "No Touch",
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
            Self::NoWaterMap => "No H2O",
            Self::NoWater => "No Wet",
            Self::NoRays => "No Ray",
            Self::NoTouch => "No Tch",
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
            Self::NoCells => Self::NoWaterMap,
            Self::NoWaterMap => Self::NoWater,
            Self::NoWater => Self::NoRays,
            Self::NoRays => Self::NoTouch,
            Self::NoTouch => Self::NoObjects,
            Self::NoObjects => Self::NoPrevCtrl,
            Self::NoPrevCtrl => Self::NoGoal,
            Self::NoGoal => Self::None,
        }
    }

    pub const fn modifies_observation(self) -> bool {
        matches!(
            self,
            Self::NoCells
                | Self::NoWaterMap
                | Self::NoWater
                | Self::NoRays
                | Self::NoTouch
                | Self::NoObjects
                | Self::NoPrevCtrl
                | Self::NoGoal
        )
    }

    /// Bitmask of recurrent hidden units kept active (`bit i == 1` keeps unit `i`)
    /// for a recurrent layer of `units` width (`units <= 64`, split into equal fast/slow halves).
    pub const fn hidden_mask_for(self, units: usize) -> u64 {
        let half = units / 2;
        let low = if half >= 64 {
            u64::MAX
        } else {
            (1u64 << half) - 1
        };
        match self {
            Self::NoMemory => 0,
            Self::NoSlowMem => low,
            Self::NoFastMem => low << half,
            _ => u64::MAX,
        }
    }

    /// Bitmask of `h2` decision-trunk units kept active (`bit i == 1` keeps unit `i`).
    pub const fn hidden_mask(self) -> u64 {
        self.hidden_mask_for(RECURRENT_UNITS)
    }

    /// Applies any sensory-input knockout to `observation` in place.
    pub fn apply_observation(self, observation: &mut CreatureObservation) {
        match self {
            Self::NoCells => observation.geometry.cells.fill([0.0; 2]),
            Self::NoWaterMap => observation.geometry.water_cells.clear(),
            Self::NoWater => {
                observation.geometry.water_cells.clear();
                observation.self_goal[SELF_SUBMERGED_INDEX] = 0.0;
                observation.self_goal[SELF_DIVE_RESERVE_INDEX] = observation.self_goal[26];
                observation.self_goal[SELF_DIVE_RECHARGING_INDEX] = 0.0;
            }
            Self::NoRays => observation.geometry.rays.fill([0.0; 4]),
            Self::NoTouch => {
                observation.self_goal[SELF_TOUCH_RANGE].fill(0.0);
                observation.self_goal[SELF_LEDGE_GRIP_INDEX] = 0.0;
            }
            Self::NoObjects => observation.objects = [[0.0; CREATURE_OBJECT_WIDTH]; 32],
            Self::NoPrevCtrl => observation.self_goal[SELF_PREV_CTRL_RANGE].fill(0.0),
            Self::NoGoal => observation.self_goal[SELF_GOAL_RANGE].fill(0.0),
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
    encoder: CompiledCreatureEncoder,
    fusion1: PackedLinear,
    rec1_diag: [f32; TRUNK_UNITS],
    alpha1: [f32; TRUNK_UNITS],
    fusion2_fast: PackedLinear,
    fusion2_latch: PackedLinear,
    latch_gate: PackedLinear,
    alpha2: [f32; FAST_RECURRENT_UNITS],
    actor: DenseLinear,
}

/// Signed contributions to each actor preactivation, before its output tanh,
/// plus the recurrent working memory and update-gate activations for this tick.
/// Row order is the creature control profile. Column j is the final hidden
/// activation j times that action's learned output weight j.
pub struct ActionTrace {
    pub outputs: [f32; 4],
    pub biases: [f32; 4],
    pub contributions: [[f32; RECURRENT_UNITS]; 4],
    pub prev_hidden: [f32; RECURRENT_UNITS],
    pub hidden: [f32; RECURRENT_UNITS],
    pub gate: [f32; RECURRENT_UNITS],
    /// Top-down softmax object-attention weights for each of the 32 object slots
    /// (`0.0` for absent rows or under `C3Lesion::NoObjects`).
    pub object_attention: [f32; 32],
}

/// Dense-perturbation scale factor applied on top of `tensor_sigma_scale` when
/// perturbing all weights simultaneously (antithetic Rank-NES probes and
/// directional consensus/momentum steps). With `REFERENCE_FAN_IN = 64` and
/// `sigma = 0.05`, total genome L2 perturbation is `~0.52` (`~0.65` when Stuck),
/// matching `base`/`layer` rather than overshooting `explore` across 5 layers.
pub const DENSE_SIGMA_FACTOR: f32 = 0.08;
const REC1_DIAG_DECAY_TARGET_RMS: f32 = 0.35;
const BIAS_DECAY_TARGET_RMS: f32 = 0.25;
const EXCESS_RMS_THRESHOLD_MULT: f32 = 2.5;
const READOUT_BASE_WEIGHT_DECAY: f32 = 0.001;
const EXCESS_RMS_WEIGHT_DECAY: f32 = 0.004;

/// Reference fan-in (`64`) where per-tensor mutation sigma equals the caller's
/// configured `sigma` unchanged.
const REFERENCE_FAN_IN: f32 = 64.0;
const MIN_TENSOR_SIGMA_SCALE: f32 = 0.35;
const MAX_TENSOR_SIGMA_SCALE: f32 = 2.0;

/// Fan-in-normalized step multiplier derived from a tensor's shape so wider
/// projections (`map_fc`, `fan_in = 192` -> `0.58x`) do not inflate with noise
/// while narrow layers (`object_fc1`, `fan_in = 17` -> `1.94x`) move at the
/// same relative share of their Xavier init RMS. Biases and 1D tensors
/// (`rec1.weight`, `*.leak`) keep `1.0x`.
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
/// (`actor`, `conv1`, `ray_conv1`, `rec1`, `rec2`) keep evolving alongside
/// wider dense projections (`fusion1`, `map_fc`, `ray_fc`).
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

fn leak_alphas_from_logits<const N: usize>(logits: &[f32]) -> [f32; N] {
    debug_assert_eq!(logits.len(), N);
    debug_assert!(N.is_multiple_of(16));
    let mut out = [0.0_f32; N];
    for block in 0..(N / 16) {
        let base = block * 16;
        let inp: &[f32; 16] = logits[base..base + 16].try_into().unwrap();
        let mut sig = [0.0_f32; 16];
        fast_sigmoid_16_into(inp, &mut sig);
        for k in 0..16 {
            out[base + k] = sig[k].clamp(LEAK_ALPHA_MIN, LEAK_ALPHA_MAX);
        }
    }
    out
}

#[inline]
fn tanh_trunk_into(pre: &[f32; TRUNK_UNITS], out: &mut [f32; TRUNK_UNITS]) {
    let a: &[f32; 16] = (&pre[0..16]).try_into().unwrap();
    let b: &[f32; 16] = (&pre[16..32]).try_into().unwrap();
    let c: &[f32; 16] = (&pre[32..48]).try_into().unwrap();
    let (ab, c_dst) = out.split_at_mut(32);
    let (a_dst, b_dst) = ab.split_at_mut(16);
    fast_tanh_pair16_into(a, b, a_dst.try_into().unwrap(), b_dst.try_into().unwrap());
    fast_tanh_16_into(c, c_dst.try_into().unwrap());
}

fn shapes() -> BTreeMap<String, Vec<usize>> {
    let mut expected = encoder::creature_shapes(
        CREATURE_SELF_FEATURES.len(),
        LATCH_UNITS,
        CREATURE_OBJECT_WIDTH,
        TRUNK_UNITS,
        RECURRENT_UNITS,
        CREATURE_SLOTS.len(),
    );
    expected.insert("rec1.weight".into(), vec![TRUNK_UNITS]);
    expected.insert("rec1.leak".into(), vec![TRUNK_UNITS]);
    expected.insert("rec2.weight".into(), vec![RECURRENT_UNITS, RECURRENT_UNITS]);
    expected.insert("rec2.leak".into(), vec![FAST_RECURRENT_UNITS]);
    expected.insert("latch_gate.x_weight".into(), vec![LATCH_UNITS, TRUNK_UNITS]);
    expected.insert(
        "latch_gate.r_weight".into(),
        vec![LATCH_UNITS, RECURRENT_UNITS],
    );
    expected.insert("latch_gate.bias".into(), vec![LATCH_UNITS]);
    expected
}

impl C3Genome {
    pub fn random(seed: u64, candidate: usize) -> Self {
        let mut rng = EvolutionDraws::new(seed, 0, candidate, b"initial");
        let weights = shapes()
            .into_iter()
            .map(|(name, shape)| {
                // A fan-in scaled uniform initialization keeps wide spatial and fusion
                // layers responsive to input. Leaky recurrent rates span reactive
                // (~1-tick) to slow retention; MGU latch gate biases span closed-by-default
                // multi-second hold ladders; diagonal `rec1.weight` starts modestly scaled
                // so `h1` stays stable; other biases start at zero.
                let fan_in = shape[1..].iter().product::<usize>();
                let limit = (3.0 / fan_in as f32).sqrt();
                let count = shape.iter().product::<usize>();
                let values = if name == "rec1.leak" {
                    let denom = count.saturating_sub(1).max(1) as f32;
                    let span = LEAK_LOGIT_FAST - LEAK_LOGIT_SLOW;
                    (0..count)
                        .map(|i| LEAK_LOGIT_FAST - span * (i as f32 / denom))
                        .collect()
                } else if name == "rec2.leak" {
                    let denom = count.saturating_sub(1).max(1) as f32;
                    let span = LEAK_LOGIT_FAST - LEAK_LOGIT_MID;
                    (0..count)
                        .map(|i| LEAK_LOGIT_FAST - span * (i as f32 / denom))
                        .collect()
                } else if name == "latch_gate.bias" {
                    let denom = count.saturating_sub(1).max(1) as f32;
                    let span = LATCH_BIAS_FAST - LATCH_BIAS_SLOW;
                    (0..count)
                        .map(|i| LATCH_BIAS_FAST - span * (i as f32 / denom))
                        .collect()
                } else if name == "rec1.weight" {
                    (0..count)
                        .map(|_| rng.signed() * REC1_DIAG_INIT_LIMIT)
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
        let encoder = CompiledCreatureEncoder::new(&file.weights, LATCH_UNITS)
            .expect("validated C3 encoder weights");
        let fusion1 = PackedLinear::from_tensors(
            &file.weights["fusion1.weight"],
            &file.weights["fusion1.bias"],
        )
        .expect("validated C3 fusion1 weights");
        let rec1_diag: [f32; TRUNK_UNITS] = file.weights["rec1.weight"]
            .values
            .as_slice()
            .try_into()
            .expect("validated C3 rec1 diagonal weights");
        let alpha1 = leak_alphas_from_logits::<TRUNK_UNITS>(&file.weights["rec1.leak"].values);
        let fusion2_fast = PackedLinear::from_concat_rows(
            &file.weights["fusion2.weight"],
            &file.weights["rec2.weight"],
            &file.weights["fusion2.bias"],
            0..FAST_RECURRENT_UNITS,
        )
        .expect("validated C3 fusion2 fast weights");
        let fusion2_latch = PackedLinear::from_concat_rows(
            &file.weights["fusion2.weight"],
            &file.weights["rec2.weight"],
            &file.weights["fusion2.bias"],
            FAST_RECURRENT_UNITS..RECURRENT_UNITS,
        )
        .expect("validated C3 fusion2 latch weights");
        let latch_gate = PackedLinear::from_concat(
            &file.weights["latch_gate.x_weight"],
            &file.weights["latch_gate.r_weight"],
            &file.weights["latch_gate.bias"],
        )
        .expect("validated C3 latch_gate weights");
        let alpha2 =
            leak_alphas_from_logits::<FAST_RECURRENT_UNITS>(&file.weights["rec2.leak"].values);
        let actor =
            DenseLinear::from_tensors(&file.weights["actor.weight"], &file.weights["actor.bias"])
                .expect("validated C3 actor weights");
        Self {
            file,
            id: format!("{:x}", hash.finalize()),
            compiled: Arc::new(CompiledGenome {
                encoder,
                fusion1,
                rec1_diag,
                alpha1,
                fusion2_fast,
                fusion2_latch,
                latch_gate,
                alpha2,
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
    /// (`Move`, `Jump`, `Run`, or `Dive` — `RECURRENT_UNITS` weights + 1 bias)
    /// without altering any other output row or upstream vision/memory layer.
    /// Cycles three modes: gentle row tuning, zero-recentering (halving row
    /// weights and centering bias near zero so dead heads like `Run` can wake
    /// conditionally), and polarity-flip escape (negating dampened weights and
    /// bias so deeply saturated heads can cross zero in one step).
    pub fn mutated_actor_row(
        &self,
        draws: &mut EvolutionDraws,
        sigma: f32,
    ) -> Result<Self, ModelError> {
        if !(0.0..=PARAMETER_LIMIT).contains(&sigma) {
            return Err(ModelError("invalid C3 mutation sigma".into()));
        }
        if sigma == 0.0 {
            return Ok(self.clone());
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
        // 0 = tune, 1 = zero-recenter, 2 = polarity flip escape
        let mode = draws.index(3);
        if let Some(weight_tensor) = file.weights.get_mut("actor.weight") {
            let cols = weight_tensor.shape.get(1).copied().unwrap_or(0);
            let row_slice = &mut weight_tensor.values[row * cols..(row + 1) * cols];
            let weight_sigma = sigma * if mode == 0 { 1.0 } else { 1.25 };
            for w in row_slice {
                let base = match mode {
                    0 => *w,
                    1 => *w * 0.5,
                    _ => -*w * 0.5,
                };
                *w =
                    (base + draws.normal() * weight_sigma).clamp(-PARAMETER_LIMIT, PARAMETER_LIMIT);
            }
        }
        if let Some(bias_tensor) = file.weights.get_mut("actor.bias") {
            let bias_sigma = sigma
                * match mode {
                    0 => 1.5,
                    1 => 2.0,
                    _ => 2.5,
                };
            let b = &mut bias_tensor.values[row];
            let base = match mode {
                0 => *b,
                1 => 0.0,
                _ => -*b * 0.5,
            };
            *b = (base + draws.normal() * bias_sigma).clamp(-PARAMETER_LIMIT, PARAMETER_LIMIT);
        }
        Ok(Self::from_file(file))
    }

    /// Mutates one uniformly chosen `h2` recurrent unit's complete coupled
    /// circuit across `fusion2`, `rec2`, `latch_gate`, and `actor` simultaneously:
    /// - `fusion2.weight[u, *]` + `fusion2.bias[u]` (sensory intake into unit `u`)
    /// - `rec2.weight[u, *]` + `rec2.weight[*, u]` (recurrence)
    /// - fast leaky (`u < 16`): `rec2.leak[u]` + `latch_gate.r_weight[*, u]`
    /// - MGU latch (`u >= 16`, `m = u - 16`): `latch_gate.x_weight[m, *]` +
    ///   `latch_gate.r_weight[m, *]` + `latch_gate.r_weight[*, u]` + `latch_gate.bias[m]` +
    ///   top-down attention column `query.weight[*, self_width + m]`
    /// - `actor.weight[*, u]` (action readout from unit `u`)
    pub fn mutated_recurrent_unit(
        &self,
        draws: &mut EvolutionDraws,
        sigma: f32,
    ) -> Result<Self, ModelError> {
        if !(0.0..=PARAMETER_LIMIT).contains(&sigma) {
            return Err(ModelError("invalid C3 mutation sigma".into()));
        }
        if sigma == 0.0 {
            return Ok(self.clone());
        }
        let mut file = self.file.clone();
        let unit = draws.index(RECURRENT_UNITS);
        let perturb = |v: &mut f32, local_sigma: f32, draws: &mut EvolutionDraws| {
            *v = (*v + draws.normal() * local_sigma).clamp(-PARAMETER_LIMIT, PARAMETER_LIMIT);
        };
        if let Some(f2_w) = file.weights.get_mut("fusion2.weight") {
            let scale = tensor_sigma_scale("fusion2.weight", &f2_w.shape);
            let cols = f2_w.shape[1];
            for w in &mut f2_w.values[unit * cols..(unit + 1) * cols] {
                perturb(w, sigma * scale, draws);
            }
        }
        if let Some(f2_b) = file.weights.get_mut("fusion2.bias") {
            perturb(&mut f2_b.values[unit], sigma, draws);
        }
        if let Some(r2_w) = file.weights.get_mut("rec2.weight") {
            let scale = tensor_sigma_scale("rec2.weight", &r2_w.shape);
            let cols = r2_w.shape[1];
            for w in &mut r2_w.values[unit * cols..(unit + 1) * cols] {
                perturb(w, sigma * scale, draws);
            }
            for row in 0..r2_w.shape[0] {
                if row != unit {
                    perturb(&mut r2_w.values[row * cols + unit], sigma * scale, draws);
                }
            }
        }
        if unit < FAST_RECURRENT_UNITS {
            if let Some(r2_l) = file.weights.get_mut("rec2.leak") {
                perturb(&mut r2_l.values[unit], sigma * 1.5, draws);
            }
            if let Some(lg_r) = file.weights.get_mut("latch_gate.r_weight") {
                let scale = tensor_sigma_scale("latch_gate.r_weight", &lg_r.shape);
                let cols = lg_r.shape[1];
                for row in 0..lg_r.shape[0] {
                    perturb(&mut lg_r.values[row * cols + unit], sigma * scale, draws);
                }
            }
        } else {
            let m = unit - FAST_RECURRENT_UNITS;
            if let Some(lg_x) = file.weights.get_mut("latch_gate.x_weight") {
                let scale = tensor_sigma_scale("latch_gate.x_weight", &lg_x.shape);
                let cols = lg_x.shape[1];
                for w in &mut lg_x.values[m * cols..(m + 1) * cols] {
                    perturb(w, sigma * scale, draws);
                }
            }
            if let Some(lg_r) = file.weights.get_mut("latch_gate.r_weight") {
                let scale = tensor_sigma_scale("latch_gate.r_weight", &lg_r.shape);
                let cols = lg_r.shape[1];
                for w in &mut lg_r.values[m * cols..(m + 1) * cols] {
                    perturb(w, sigma * scale, draws);
                }
                for row in 0..lg_r.shape[0] {
                    if row != m {
                        perturb(&mut lg_r.values[row * cols + unit], sigma * scale, draws);
                    }
                }
            }
            if let Some(lg_b) = file.weights.get_mut("latch_gate.bias") {
                perturb(&mut lg_b.values[m], sigma * 1.5, draws);
            }
            if let Some(q_w) = file.weights.get_mut("query.weight") {
                let scale = tensor_sigma_scale("query.weight", &q_w.shape);
                let cols = q_w.shape[1];
                let q_col = CREATURE_SELF_FEATURES.len() + m;
                for row in 0..q_w.shape[0] {
                    perturb(&mut q_w.values[row * cols + q_col], sigma * scale, draws);
                }
            }
        }
        if let Some(act_w) = file.weights.get_mut("actor.weight") {
            let scale = tensor_sigma_scale("actor.weight", &act_w.shape);
            let cols = act_w.shape[1];
            for row in 0..act_w.shape[0] {
                perturb(&mut act_w.values[row * cols + unit], sigma * scale, draws);
            }
        }
        Ok(Self::from_file(file))
    }

    /// Generates an antithetic (mirrored) pair of dense full-genome probes
    /// `(parent + step * eps, parent - step * eps)` together with the raw
    /// unit-Gaussian perturbation vector `eps` for Rank-NES gradient estimation.
    pub fn mutated_antithetic_pair(
        &self,
        draws: &mut EvolutionDraws,
        sigma: f32,
    ) -> Result<(Self, Self, Vec<f32>), ModelError> {
        if !(0.0..=PARAMETER_LIMIT).contains(&sigma) {
            return Err(ModelError("invalid C3 mutation sigma".into()));
        }
        let param_count = self.parameter_count();
        let mut eps = Vec::with_capacity(param_count);
        let mut plus = self.file.clone();
        let mut minus = self.file.clone();
        let dense_sigma = sigma * DENSE_SIGMA_FACTOR;
        for ((name, t_plus), (_, t_minus)) in plus.weights.iter_mut().zip(minus.weights.iter_mut())
        {
            let step = dense_sigma * tensor_sigma_scale(name, &t_plus.shape);
            for (vp, vm) in t_plus.values.iter_mut().zip(t_minus.values.iter_mut()) {
                let z = draws.normal();
                eps.push(z);
                let delta = step * z;
                let base = *vp;
                *vp = (base + delta).clamp(-PARAMETER_LIMIT, PARAMETER_LIMIT);
                *vm = (base - delta).clamp(-PARAMETER_LIMIT, PARAMETER_LIMIT);
            }
        }
        Ok((Self::from_file(plus), Self::from_file(minus), eps))
    }

    /// Applies a dense parameter-space direction normalized to unit RMS and
    /// scaled by `sigma * DENSE_SIGMA_FACTOR * tensor_sigma_scale`, used for
    /// Rank-NES consensus and evolution-path momentum proposals.
    pub fn with_scaled_direction(&self, direction: &[f32], sigma: f32) -> Result<Self, ModelError> {
        if !(0.0..=PARAMETER_LIMIT).contains(&sigma) {
            return Err(ModelError("invalid C3 mutation sigma".into()));
        }
        let param_count = self.parameter_count();
        if direction.len() != param_count {
            return Err(ModelError("C3 direction length mismatch".into()));
        }
        if sigma == 0.0 || param_count == 0 {
            return Ok(self.clone());
        }
        let sum_sq: f64 = direction.iter().map(|&v| f64::from(v).powi(2)).sum();
        let rms = (sum_sq / param_count as f64).sqrt();
        if !rms.is_finite() || rms <= 1e-12 {
            return Ok(self.clone());
        }
        let inv_rms = (1.0 / rms) as f32;
        let dense_sigma = sigma * DENSE_SIGMA_FACTOR;
        let mut file = self.file.clone();
        let mut offset = 0usize;
        for (name, tensor) in &mut file.weights {
            let step = dense_sigma * tensor_sigma_scale(name, &tensor.shape) * inv_rms;
            for v in &mut tensor.values {
                *v = (*v + step * direction[offset]).clamp(-PARAMETER_LIMIT, PARAMETER_LIMIT);
                offset += 1;
            }
        }
        Ok(Self::from_file(file))
    }

    /// Applies gentle weight decay to prevent readout layers (`actor`, `query`)
    /// from saturating and locking out upstream recurrent/spatial learning.
    /// Leak logits (`rec1.leak`, `rec2.leak`) and MGU latch gate biases
    /// (`latch_gate.bias`) are never decayed so evolved multi-second retention
    /// timescales stay intact.
    pub fn with_soft_weight_decay(&self) -> Self {
        let mut file = self.file.clone();
        let mut changed = false;
        for (name, tensor) in &mut file.weights {
            if name.ends_with(".leak") || name == "latch_gate.bias" || tensor.values.is_empty() {
                continue;
            }
            let target_rms = if name.ends_with(".bias") {
                BIAS_DECAY_TARGET_RMS
            } else if tensor.shape.len() < 2 {
                REC1_DIAG_DECAY_TARGET_RMS
            } else {
                let fan_in: usize = tensor.shape[1..].iter().product();
                (1.0 / fan_in.max(1) as f32).sqrt()
            };
            let sum_sq: f64 = tensor.values.iter().map(|&v| f64::from(v).powi(2)).sum();
            let rms = (sum_sq / tensor.values.len() as f64).sqrt() as f32;
            let mut decay = if name.starts_with("actor.") || name.starts_with("query.") {
                READOUT_BASE_WEIGHT_DECAY
            } else {
                0.0
            };
            let threshold = target_rms * EXCESS_RMS_THRESHOLD_MULT;
            if rms > threshold {
                let excess = (rms / threshold - 1.0).min(2.0);
                decay += EXCESS_RMS_WEIGHT_DECAY * excess;
            }
            if decay > 0.0 {
                let keep = 1.0 - decay;
                for v in &mut tensor.values {
                    *v *= keep;
                }
                changed = true;
            }
        }
        if changed {
            Self::from_file(file)
        } else {
            self.clone()
        }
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

    /// Returns `(gate_bias_or_leak_logit, outgoing_actor_rms)` for each of the
    /// `h2` decision-layer recurrent units (`rec2.leak[0..16]` for fast leaky
    /// units and `latch_gate.bias[0..16]` for MGU latches).
    pub fn recurrent_unit_stats(&self) -> [(f32, f32); RECURRENT_UNITS] {
        let leak_logits = &self.file.weights["rec2.leak"].values;
        let latch_biases = &self.file.weights["latch_gate.bias"].values;
        let actor_w = &self.file.weights["actor.weight"].values;
        let rows = CREATURE_SLOTS.len();
        std::array::from_fn(|unit| {
            let sum_sq: f64 = (0..rows)
                .map(|row| f64::from(actor_w[row * RECURRENT_UNITS + unit]).powi(2))
                .sum();
            let bias = if unit < FAST_RECURRENT_UNITS {
                leak_logits[unit]
            } else {
                latch_biases[unit - FAST_RECURRENT_UNITS]
            };
            (bias, (sum_sq / rows as f64).sqrt() as f32)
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
        let mut masked_obs;
        let obs_ref = if lesion.modifies_observation() {
            masked_obs = observation.clone();
            lesion.apply_observation(&mut masked_obs);
            &masked_obs
        } else {
            observation
        };
        let mut prev_latch = [0.0_f32; LATCH_UNITS];
        let mask2 = lesion.hidden_mask_for(RECURRENT_UNITS);
        for (m, slot) in prev_latch.iter_mut().enumerate() {
            let u = FAST_RECURRENT_UNITS + m;
            if (mask2 >> u) & 1 != 0 {
                *slot = prev_hidden[u];
            }
        }
        let object_attention = self.compiled.encoder.object_attention_weights(
            &obs_ref.self_goal,
            &prev_latch,
            &obs_ref.objects,
        );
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
            object_attention,
        })
    }

    fn forward(
        &self,
        observation: &CreatureObservation,
        state: &C3State,
    ) -> Result<ForwardOutput, ModelError> {
        if !valid_recurrent_state(state) {
            return Err(ModelError("invalid C3 recurrent state".into()));
        }
        const FEAT_WIDTH: usize = CREATURE_SELF_FEATURES.len() + CREATURE_FEATURE_EXTRAS;
        let mut feat = [0.0_f32; FEAT_WIDTH];
        let feat_len = self
            .compiled
            .encoder
            .encode_features(
                Inputs {
                    self_goal: &observation.self_goal,
                    cells: &observation.geometry.cells,
                    water_cells: &observation.geometry.water_cells,
                    rays: &observation.geometry.rays,
                    nearest: &observation.geometry.nearest,
                    objects: &observation.objects,
                },
                &state.hidden[FAST_RECURRENT_UNITS..],
                &mut feat,
            )
            .map_err(|err| ModelError(err.into()))?;
        if !all_finite(&feat[..feat_len]) {
            return Err(ModelError("non-finite encoded C3 features".into()));
        }

        let mut pre1 = [0.0_f32; TRUNK_UNITS];
        self.compiled
            .fusion1
            .run_into(&feat[..feat_len], &mut pre1, false);
        for i in 0..TRUNK_UNITS {
            pre1[i] += self.compiled.rec1_diag[i] * state.h1[i];
        }
        let mut cand1 = [0.0_f32; TRUNK_UNITS];
        tanh_trunk_into(&pre1, &mut cand1);
        let mut next_h1 = [0.0_f32; TRUNK_UNITS];
        for i in 0..TRUNK_UNITS {
            let prev = state.h1[i];
            next_h1[i] = (prev + self.compiled.alpha1[i] * (cand1[i] - prev)).clamp(-1.0, 1.0);
        }

        let mut f2_in = [0.0_f32; TRUNK_UNITS + RECURRENT_UNITS];
        f2_in[..TRUNK_UNITS].copy_from_slice(&next_h1);
        f2_in[TRUNK_UNITS..].copy_from_slice(&state.hidden);

        let mut gate_pre = [0.0_f32; LATCH_UNITS];
        self.compiled
            .latch_gate
            .run_into(&f2_in, &mut gate_pre, false);
        let mut latch_z = [0.0_f32; LATCH_UNITS];
        fast_sigmoid_16_into(&gate_pre, &mut latch_z);

        let mut cand_fast = [0.0_f32; FAST_RECURRENT_UNITS];
        self.compiled
            .fusion2_fast
            .run_into(&f2_in, &mut cand_fast, true);

        for i in 0..LATCH_UNITS {
            f2_in[TRUNK_UNITS + FAST_RECURRENT_UNITS + i] *= latch_z[i];
        }
        let mut cand_latch = [0.0_f32; LATCH_UNITS];
        self.compiled
            .fusion2_latch
            .run_into(&f2_in, &mut cand_latch, true);

        let mut next_h2 = [0.0_f32; RECURRENT_UNITS];
        let mut gate = [0.0_f32; RECURRENT_UNITS];
        for i in 0..FAST_RECURRENT_UNITS {
            let a = self.compiled.alpha2[i];
            gate[i] = a;
            let prev = state.hidden[i];
            next_h2[i] = (prev + a * (cand_fast[i] - prev)).clamp(-1.0, 1.0);
        }
        for m in 0..LATCH_UNITS {
            let u = FAST_RECURRENT_UNITS + m;
            let z = latch_z[m];
            gate[u] = z;
            let prev = state.hidden[u];
            next_h2[u] = (prev + z * (cand_latch[m] - prev)).clamp(-1.0, 1.0);
        }

        let mut actions = [0.0_f32; 4];
        self.compiled.actor.run_into(&next_h2, &mut actions, true);
        Ok((
            next_h2,
            actions,
            C3State {
                h1: next_h1,
                hidden: next_h2,
            },
            gate,
        ))
    }

    #[cold]
    fn forward_lesioned(
        &self,
        observation: &CreatureObservation,
        state: &C3State,
        lesion: C3Lesion,
    ) -> Result<ForwardOutput, ModelError> {
        if !valid_recurrent_state(state) {
            return Err(ModelError("invalid C3 recurrent state".into()));
        }
        let mut masked_obs;
        let obs_ref = if lesion.modifies_observation() {
            masked_obs = observation.clone();
            lesion.apply_observation(&mut masked_obs);
            &masked_obs
        } else {
            observation
        };
        let mask1 = lesion.hidden_mask_for(TRUNK_UNITS);
        let mask2 = lesion.hidden_mask_for(RECURRENT_UNITS);
        let mut prev_h1 = state.h1;
        let mut prev_h2 = state.hidden;
        for (i, slot) in prev_h1.iter_mut().enumerate() {
            if (mask1 >> i) & 1 == 0 {
                *slot = 0.0;
            }
        }
        for (i, slot) in prev_h2.iter_mut().enumerate() {
            if (mask2 >> i) & 1 == 0 {
                *slot = 0.0;
            }
        }

        const FEAT_WIDTH: usize = CREATURE_SELF_FEATURES.len() + CREATURE_FEATURE_EXTRAS;
        let mut feat = [0.0_f32; FEAT_WIDTH];
        let feat_len = self
            .compiled
            .encoder
            .encode_features(
                Inputs {
                    self_goal: &obs_ref.self_goal,
                    cells: &obs_ref.geometry.cells,
                    water_cells: &obs_ref.geometry.water_cells,
                    rays: &obs_ref.geometry.rays,
                    nearest: &obs_ref.geometry.nearest,
                    objects: &obs_ref.objects,
                },
                &prev_h2[FAST_RECURRENT_UNITS..],
                &mut feat,
            )
            .map_err(|err| ModelError(err.into()))?;
        if !all_finite(&feat[..feat_len]) {
            return Err(ModelError("non-finite encoded C3 features".into()));
        }

        let mut pre1 = [0.0_f32; TRUNK_UNITS];
        self.compiled
            .fusion1
            .run_into(&feat[..feat_len], &mut pre1, false);
        for i in 0..TRUNK_UNITS {
            pre1[i] += self.compiled.rec1_diag[i] * prev_h1[i];
        }
        let mut cand1 = [0.0_f32; TRUNK_UNITS];
        tanh_trunk_into(&pre1, &mut cand1);
        let mut active_h1 = [0.0_f32; TRUNK_UNITS];
        let mut carried_h1 = [0.0_f32; TRUNK_UNITS];
        for i in 0..TRUNK_UNITS {
            if (mask1 >> i) & 1 == 0 {
                // Lesioned units keep instantaneous feedforward sensory flow
                // while carrying zero recurrent state into the next tick.
                active_h1[i] = cand1[i];
                carried_h1[i] = 0.0;
            } else {
                let prev = prev_h1[i];
                let h = (prev + self.compiled.alpha1[i] * (cand1[i] - prev)).clamp(-1.0, 1.0);
                active_h1[i] = h;
                carried_h1[i] = h;
            }
        }

        let mut f2_in = [0.0_f32; TRUNK_UNITS + RECURRENT_UNITS];
        f2_in[..TRUNK_UNITS].copy_from_slice(&active_h1);
        f2_in[TRUNK_UNITS..].copy_from_slice(&prev_h2);

        let mut gate_pre = [0.0_f32; LATCH_UNITS];
        self.compiled
            .latch_gate
            .run_into(&f2_in, &mut gate_pre, false);
        let mut latch_z = [0.0_f32; LATCH_UNITS];
        fast_sigmoid_16_into(&gate_pre, &mut latch_z);

        let mut cand_fast = [0.0_f32; FAST_RECURRENT_UNITS];
        self.compiled
            .fusion2_fast
            .run_into(&f2_in, &mut cand_fast, true);

        for i in 0..LATCH_UNITS {
            f2_in[TRUNK_UNITS + FAST_RECURRENT_UNITS + i] *= latch_z[i];
        }
        let mut cand_latch = [0.0_f32; LATCH_UNITS];
        self.compiled
            .fusion2_latch
            .run_into(&f2_in, &mut cand_latch, true);

        let mut active_h2 = [0.0_f32; RECURRENT_UNITS];
        let mut carried_h2 = [0.0_f32; RECURRENT_UNITS];
        let mut eff_gate = [0.0_f32; RECURRENT_UNITS];
        for i in 0..FAST_RECURRENT_UNITS {
            if (mask2 >> i) & 1 == 0 {
                active_h2[i] = cand_fast[i];
                carried_h2[i] = 0.0;
                eff_gate[i] = 0.0;
            } else {
                let a = self.compiled.alpha2[i];
                let prev = prev_h2[i];
                let h = (prev + a * (cand_fast[i] - prev)).clamp(-1.0, 1.0);
                active_h2[i] = h;
                carried_h2[i] = h;
                eff_gate[i] = a;
            }
        }
        for m in 0..LATCH_UNITS {
            let u = FAST_RECURRENT_UNITS + m;
            if (mask2 >> u) & 1 == 0 {
                active_h2[u] = cand_latch[m];
                carried_h2[u] = 0.0;
                eff_gate[u] = 0.0;
            } else {
                let z = latch_z[m];
                let prev = prev_h2[u];
                let h = (prev + z * (cand_latch[m] - prev)).clamp(-1.0, 1.0);
                active_h2[u] = h;
                carried_h2[u] = h;
                eff_gate[u] = z;
            }
        }

        let mut actions = [0.0_f32; 4];
        self.compiled.actor.run_into(&active_h2, &mut actions, true);
        Ok((
            active_h2,
            actions,
            C3State {
                h1: carried_h1,
                hidden: carried_h2,
            },
            eff_gate,
        ))
    }
}

/// Valid recurrent states are finite and stay within the clamped `[-1, 1]` range.
fn valid_recurrent_state(state: &C3State) -> bool {
    state
        .h1
        .iter()
        .chain(&state.hidden)
        .all(|v| v.is_finite() && v.abs() <= 1.0)
}

/// `(active_h2, action_outputs, next_recurrent_state, effective_leak_alphas)`
type ForwardOutput = (
    [f32; RECURRENT_UNITS],
    [f32; 4],
    C3State,
    [f32; RECURRENT_UNITS],
);

#[cfg(test)]
mod tests;
