//! Evolvable polar policy for the creature senses and held control profile.
use crate::model::{MAX_MODEL_BYTES, ModelError};
use engine_common::brain_controls::{
    BrainBinding, CREATURE_PROFILE, CREATURE_SENSES, CREATURE_SLOTS,
};
use engine_rapier::world::polar::policy::CREATURE_SELF_FEATURES;
pub use engine_rapier::world::polar::policy::{CREATURE_OBJECT_WIDTH, CreatureObservation};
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

/// Signed contributions to each actor preactivation, before its output tanh.
/// Row order is the creature control profile. Column j is the final hidden
/// activation j times that action's learned output weight j.
pub struct ActionTrace {
    pub outputs: [f32; 4],
    pub biases: [f32; 4],
    pub contributions: [[f32; 64]; 4],
}

/// DirtSim's split of a perturbation budget over layers: one for each layer
/// in order while the budget lasts, the rest by layer size rounded down, and
/// what rounding leaves to the largest layers.
fn layer_budgets(sizes: &[usize], budget: usize) -> Vec<usize> {
    let mut shares = vec![0; sizes.len()];
    let floor = budget.min(sizes.len());
    shares[..floor].fill(1);
    let remaining = budget - floor;
    let total: usize = sizes.iter().sum();
    if remaining == 0 || total == 0 {
        return shares;
    }
    for (share, size) in shares.iter_mut().zip(sizes) {
        *share += remaining * size / total;
    }
    // Rounding down leaves less than one per layer.
    let leftover = budget - shares.iter().sum::<usize>();
    let mut largest: Vec<usize> = (0..sizes.len()).collect();
    largest.sort_by_key(|&i| std::cmp::Reverse(sizes[i]));
    for i in largest.into_iter().take(leftover) {
        shares[i] += 1;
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
                    let denom = count.saturating_sub(1).max(1) as f32;
                    (0..count)
                        .map(|i| -0.5 - 5.0 * (i as f32 / denom))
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

    /// DirtSim's mutation. `resets` weights anywhere are redrawn from
    /// N(0, 2σ), then `perturbations` distinct weights get N(0, σ) added.
    /// Each layer, its weights with its biases, gets one perturbation while
    /// they last and the rest go by layer size, so the small layers keep
    /// changing but are not swamped.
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
        let mut layers: Vec<(&str, usize)> = Vec::new();
        for (name, tensor) in &self.file.weights {
            let layer = name.split('.').next().unwrap_or(name);
            match layers.last_mut() {
                Some((last, size)) if *last == layer => *size += tensor.values.len(),
                _ => layers.push((layer, tensor.values.len())),
            }
        }
        let sizes: Vec<usize> = layers.iter().map(|(_, size)| *size).collect();
        let mut values: Vec<&mut f32> = file
            .weights
            .values_mut()
            .flat_map(|t| t.values.iter_mut())
            .collect();
        let resets = resets.min(values.len());
        let perturbations = perturbations.min(values.len() - resets);
        for index in draws.distinct(values.len(), resets) {
            *values[index] = (draws.normal() * 2. * sigma).clamp(-PARAMETER_LIMIT, PARAMETER_LIMIT);
        }
        let mut offset = 0;
        for (size, budget) in sizes.iter().zip(layer_budgets(&sizes, perturbations)) {
            for index in draws.distinct(*size, budget) {
                let value = &mut *values[offset + index];
                *value = (*value + draws.normal() * sigma).clamp(-PARAMETER_LIMIT, PARAMETER_LIMIT);
            }
            offset += size;
        }
        Ok(Self::from_file(file))
    }

    /// Focuses mutation onto one uniformly chosen logical layer (its weights
    /// and biases together) so evolution can adjust a decision head or single
    /// sensory pathway without perturbing working layers elsewhere.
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
        let mut offset = 0usize;
        for (name, tensor) in &self.file.weights {
            let layer = name.split('.').next().unwrap_or(name);
            let len = tensor.values.len();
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
            *values[layer_offset + index] =
                (draws.normal() * 2. * sigma).clamp(-PARAMETER_LIMIT, PARAMETER_LIMIT);
        }
        for index in draws.distinct(layer_size, perturbations) {
            let value = &mut *values[layer_offset + index];
            *value = (*value + draws.normal() * sigma).clamp(-PARAMETER_LIMIT, PARAMETER_LIMIT);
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

    /// The body decoder validates the four post-activation outputs together
    /// and records a neutral decision if any slot is invalid. Advances `state`
    /// in place with the new recurrent hidden vector.
    pub fn infer(
        &self,
        observation: &CreatureObservation,
        state: &mut C3State,
    ) -> Result<[f32; 4], ModelError> {
        let (_, actions, next_state) = self.forward(observation, state)?;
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

    /// Inspect the same forward pass as inference, advancing `state` and retaining
    /// each output unit's signed terms for the replay inspector.
    pub fn inspect(
        &self,
        observation: &CreatureObservation,
        state: &mut C3State,
    ) -> Result<ActionTrace, ModelError> {
        let (hidden, outputs, next_state) = self.forward(observation, state)?;
        *state = next_state;
        let weights = self.compiled.actor.weights();
        let contributions = std::array::from_fn(|action| {
            let row = &weights[action * hidden.len()..][..hidden.len()];
            std::array::from_fn(|unit| hidden[unit] * row[unit])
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
        })
    }

    fn forward(
        &self,
        observation: &CreatureObservation,
        state: &C3State,
    ) -> Result<([f32; 64], [f32; 4], C3State), ModelError> {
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
        Ok((encoded, actions, C3State { hidden: next_h }))
    }
}

#[cfg(test)]
mod tests;
