//! Evolution selection, island demes, adaptive mutation portfolio, and phase
//! tracking. Fitness compares term by term, so ties are exact.
use crate::duck_recipe::{DuckSwimPairFitness, Fitness};
use serde::{Deserialize, Serialize};
use spacewars_ai::c3::{C3Genome, EvolutionDraws, PARAMETER_LIMIT};
use std::{ops::Range, sync::Arc};

/// Multi-objective breeding selection key combining a global tie-averaged
/// percentile rank across all candidates on the same generation's courses with
/// exact dry and swim tie-breakers. Because `blended_rank` is computed globally
/// across the whole generation, migrants copied by [`migrate_ring`] remain
/// directly comparable across islands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectionKey {
    /// Scaled global tie-averaged percentile rank (`0..=1_000_000_000`).
    pub blended_rank: u64,
    pub dry: Fitness,
    pub swim: DuckSwimPairFitness,
}

/// Computes exact tie-averaged normalized percentile ranks in `[0.0, 1.0]`
/// for `keys` (0.0 = worst, 1.0 = best; ties receive the midpoint rank).
pub(super) fn tie_averaged_percentiles<K: Ord>(keys: &[K]) -> Vec<f64> {
    let n = keys.len();
    if n == 0 {
        return Vec::new();
    }
    if n == 1 {
        return vec![0.5];
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| keys[a].cmp(&keys[b]));
    let denom = (n - 1) as f64;
    let mut out = vec![0.0_f64; n];
    let mut start = 0usize;
    while start < n {
        let mut end = start + 1;
        while end < n && keys[order[end]] == keys[order[start]] {
            end += 1;
        }
        let avg = 0.5 * (start + end - 1) as f64 / denom;
        for &idx in &order[start..end] {
            out[idx] = avg;
        }
        start = end;
    }
    out
}

/// Builds a single candidate's blended selection key from global dry/swim
/// percentiles and the owning island's `swim_weight`.
pub(super) fn blended_selection_key(
    dry: Fitness,
    swim: DuckSwimPairFitness,
    dry_pct: f64,
    swim_pct: f64,
    swim_weight: f32,
) -> SelectionKey {
    let w = f64::from(swim_weight.clamp(0.0, 1.0));
    let combined = (1.0 - w) * dry_pct + w * swim_pct;
    let blended_rank = (combined.clamp(0.0, 1.0) * 1_000_000_000.0).round() as u64;
    SelectionKey {
        blended_rank,
        dry,
        // At zero weight, record wet telemetry separately and preserve
        // exact dry ties for selection and antithetic NES pairs.
        swim: if w == 0.0 {
            DuckSwimPairFitness::default()
        } else {
            swim
        },
    }
}

/// Builds blended breeding keys using global tie-averaged dry/swim percentiles
/// and a per-slot `swim_weight` callback (supporting per-island specialization
/// and optional paired `BankExit` percentile averaging), returning
/// `(dry_pct, swim_pct, keys)`.
pub(super) fn blended_selection_keys_with_paired_swim(
    dry: &[Fitness],
    swim: &[DuckSwimPairFitness],
    paired_bank_exit: Option<&[DuckSwimPairFitness]>,
    weight_for_slot: impl Fn(usize) -> f32,
) -> (Vec<f64>, Vec<f64>, Vec<SelectionKey>) {
    debug_assert_eq!(dry.len(), swim.len());
    let dry_pct = tie_averaged_percentiles(dry);
    let primary_swim_pct = tie_averaged_percentiles(swim);
    let swim_pct = if let Some(bank_exit) = paired_bank_exit {
        debug_assert_eq!(dry.len(), bank_exit.len());
        let bank_pct = tie_averaged_percentiles(bank_exit);
        primary_swim_pct
            .into_iter()
            .zip(bank_pct)
            .map(|(p, b)| 0.5 * (p + b))
            .collect()
    } else {
        primary_swim_pct
    };
    let keys = dry
        .iter()
        .zip(swim)
        .enumerate()
        .map(|(i, (&d, &s))| {
            blended_selection_key(d, s, dry_pct[i], swim_pct[i], weight_for_slot(i))
        })
        .collect();
    (dry_pct, swim_pct, keys)
}

#[cfg(test)]
pub(super) fn blended_selection_keys_by_slot(
    dry: &[Fitness],
    swim: &[DuckSwimPairFitness],
    weight_for_slot: impl Fn(usize) -> f32,
) -> (Vec<f64>, Vec<f64>, Vec<SelectionKey>) {
    blended_selection_keys_with_paired_swim(dry, swim, None, weight_for_slot)
}

/// Builds global tie-averaged blended breeding keys (`(1 - w) * dry_pct + w * swim_pct`)
/// across all candidates evaluated on the same generation's dry and swim courses.
#[cfg(test)]
pub(super) fn blended_selection_keys(
    dry: &[Fitness],
    swim: &[DuckSwimPairFitness],
    swim_weight: f32,
) -> Vec<SelectionKey> {
    blended_selection_keys_by_slot(dry, swim, |_| swim_weight).2
}

/// Generations without improvement before a plateau. Twice as many is stuck.
const STAGNATION_WINDOW: u32 = 5;
/// Generations over which mutation eases back after stagnation ends.
const RECOVERY_WINDOW: u32 = 3;
/// Default generations between fixed one-way ring migrations across islands
/// (`0` disables migration).
pub const MIGRATION_INTERVAL: u32 = 100;
/// Weight-distance threshold above which an island's NES leader change is
/// treated as a basin jump (e.g. migrant takeover), invalidating stale NES
/// momentum (`last_grad` and `path`) for that island.
pub const NES_BASE_JUMP_DISTANCE: f64 = 0.025;

/// Exponential moving average decay for mutation-arm credit updates.
const PORTFOLIO_ALPHA: f64 = 0.15;
/// Softmax temperature mapping arm credit EMA into child-slot shares.
const PORTFOLIO_TEMPERATURE: f64 = 0.12;
/// Minimum share reserved for every arm so neither fine tuning nor structured
/// escape arms are ever starved on any landscape shift.
pub const MIN_ARM_SHARE: f64 = 0.06;
/// Maximum share allowed for [`MutationArm::Fine`] during `Phase::Plateau`
/// so local-optimum noise cannot starve basin escapes.
const PLATEAU_FINE_CAP: f64 = 0.30;
/// Maximum share allowed for [`MutationArm::Fine`] during `Phase::Stuck`.
const STUCK_FINE_CAP: f64 = 0.12;
/// EMA smoothing factor for per-island Rank-NES evolution paths (~4-gen half-life).
const NES_PATH_BETA: f64 = 0.25;
/// Decay applied to an island's evolution path on generations with no NES signal.
const NES_PATH_IDLE_DECAY: f32 = 0.90;
/// Minimum evolution-path RMS before a stale idle path expires and frees its slot
/// back to fresh antithetic probes.
pub(super) const NES_PATH_MIN_RMS: f32 = 0.25;
/// Magic header and format version for compact binary `nes/<gen>.bin` snapshots.
const NES_MAGIC: &[u8; 8] = b"SWNESV01";

/// Partition `population` slots evenly across `islands` contiguous demes,
/// clamped so every island has at least two slots when possible.
pub(super) fn island_ranges(population: usize, islands: usize) -> Vec<Range<usize>> {
    if population == 0 {
        return Vec::new();
    }
    let count = islands.clamp(1, (population / 2).max(1));
    let base = population / count;
    let extra = population % count;
    let mut start = 0;
    (0..count)
        .map(|i| {
            let len = base + usize::from(i < extra);
            let range = start..start + len;
            start = range.end;
            range
        })
        .collect()
}

/// Which island range owns `slot` (defaults to `0` if out of bounds).
pub(super) fn island_of(ranges: &[Range<usize>], slot: usize) -> usize {
    ranges
        .iter()
        .position(|range| range.contains(&slot))
        .unwrap_or(0)
}

/// Scored genomes by key, children first on ties, then in scoring order.
/// Genomes from `first_child` on are children.
pub(super) fn rank<K: Ord>(fitness: &[K], first_child: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..fitness.len()).collect();
    order.sort_by(|&a, &b| {
        fitness[b]
            .cmp(&fitness[a])
            .then_with(|| (b >= first_child).cmp(&(a >= first_child)))
            .then(a.cmp(&b))
    });
    order
}

/// Rank a subset of candidate indices using the same ordering as [`rank`].
pub(super) fn rank_subset<K: Ord>(
    candidates: &[usize],
    fitness: &[K],
    first_child: usize,
) -> Vec<usize> {
    let mut order = candidates.to_vec();
    order.sort_by(|&a, &b| {
        fitness[b]
            .cmp(&fitness[a])
            .then_with(|| (b >= first_child).cmp(&(a >= first_child)))
            .then(a.cmp(&b))
    });
    order
}

/// The `count` genomes to keep from a ranking: the best, then a diversity
/// elite (the genome tied with the best whose weights are furthest from it),
/// then the rest in rank order.
pub(super) fn keep<K: PartialEq>(
    ranked: &[usize],
    fitness: &[K],
    genomes: &[Arc<C3Genome>],
    count: usize,
) -> Vec<usize> {
    if ranked.is_empty() || count == 0 {
        return Vec::new();
    }
    let best = ranked[0];
    let elite = ranked[1..]
        .iter()
        .copied()
        .filter(|&i| count > 1 && fitness[i] == fitness[best])
        .map(|i| (i, genomes[i].distance(&genomes[best])))
        .fold(
            None,
            |chosen: Option<(usize, f64)>, (i, distance)| match chosen {
                Some((_, furthest)) if distance <= furthest + 1e-12 => chosen,
                _ => Some((i, distance)),
            },
        )
        .map(|(i, _)| i);
    let mut kept = vec![best];
    kept.extend(elite);
    kept.extend(ranked[1..].iter().filter(|&&i| Some(i) != elite));
    kept.truncate(count.min(ranked.len()));
    kept
}

/// Keep up to `count` survivors from a single island's candidate indices.
pub(super) fn keep_subset<K: Ord>(
    candidates: &[usize],
    fitness: &[K],
    genomes: &[Arc<C3Genome>],
    first_child: usize,
    count: usize,
) -> Vec<usize> {
    let ranked = rank_subset(candidates, fitness, first_child);
    keep(&ranked, fitness, genomes, count)
}

/// Simultaneous fixed one-way ring migration across islands. Each island sends
/// a copy of its local leader (slot 0) to `(src + 1) % islands`, replacing the
/// lowest-ranked non-leader, non-pinned slot when distinct.
/// Setting `interval == 0` disables migration. Returns `true` if at least one
/// migrant moved.
#[cfg(test)]
pub(super) fn migrate_ring<T: Clone>(
    islands: &mut [Vec<(Arc<C3Genome>, T)>],
    generation: u32,
    interval: u32,
    pinned_champion: &str,
) -> bool {
    migrate_ring_mapped(islands, generation, interval, pinned_champion, |_, _, p| {
        p.clone()
    })
}

/// Like [`migrate_ring`], but lets callers adapt each migrating leader's
/// payload for `(src_island, dst_island)` (for example, rescoring a migrant's
/// [`SelectionKey`] under the recipient island's swim weight).
pub(super) fn migrate_ring_mapped<T: Clone>(
    islands: &mut [Vec<(Arc<C3Genome>, T)>],
    generation: u32,
    interval: u32,
    pinned_champion: &str,
    mut adapt: impl FnMut(usize, usize, &T) -> T,
) -> bool {
    let count = islands.len();
    if interval == 0 || count <= 1 || generation == 0 || !generation.is_multiple_of(interval) {
        return false;
    }
    let migrants: Vec<Option<(Arc<C3Genome>, T)>> =
        islands.iter().map(|isl| isl.first().cloned()).collect();
    let mut moved = false;
    for (src, migrant) in migrants.into_iter().enumerate() {
        let Some((genome, payload)) = migrant else {
            continue;
        };
        let dst = (src + 1) % count;
        let target = &mut islands[dst];
        if target.len() < 2 || target.iter().any(|(g, _)| g.id() == genome.id()) {
            continue;
        }
        // Replace the weakest non-leader slot that is not the pinned validated champion.
        if let Some(replace_pos) = (1..target.len())
            .rev()
            .find(|&pos| target[pos].0.id() != pinned_champion)
        {
            target[replace_pos] = (genome, adapt(src, dst, &payload));
            moved = true;
        }
    }
    moved
}

/// The fittest of `size` draws with replacement, the first drawn on ties.
pub(super) fn tournament<K: Ord>(fitness: &[K], size: usize, draws: &mut EvolutionDraws) -> usize {
    let mut chosen = draws.index(fitness.len());
    for _ in 1..size {
        let next = draws.index(fitness.len());
        if fitness[next] > fitness[chosen] {
            chosen = next;
        }
    }
    chosen
}

/// The middle sample, or the upper middle of an even number.
pub(super) fn median(samples: &[Fitness]) -> Fitness {
    let mut sorted = samples.to_vec();
    sorted.sort();
    sorted[sorted.len() / 2]
}

/// Each child's mutation budget.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mutation {
    /// Distinct weights that get N(0, sigma) added, spread over every layer
    /// (or focused in one layer for [`MutationArm::Layer`]).
    pub perturbations: usize,
    /// Weights redrawn from N(0, 2 sigma).
    pub resets: usize,
    pub sigma: f32,
}

/// Multi-scale mutation strategies in the adaptive portfolio.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MutationArm {
    /// Small whole-network step for local motor/timing refinement.
    Fine,
    /// User-configured baseline whole-network step.
    #[default]
    Base,
    /// Moderated whole-network exploration step with extra resets.
    Explore,
    /// Focused mutation inside a single uniformly chosen logical layer.
    Layer,
    /// Surgical mutation of a single `actor` output row (`Move`/`Jump`/`Run`/`Dive`)
    /// to tune, zero-recenter, or flip saturated discrete heads.
    Head,
    /// Coupled mutation of one `h2` recurrent unit's full circuit across
    /// `fusion2`, `rec2` (row, col, leak), and `actor`.
    Unit,
    /// Antithetic dense probes around island leaders plus Rank-NES consensus
    /// and evolution-path momentum proposals driven by exact `Fitness` ranking.
    Nes,
}

impl MutationArm {
    pub const ALL: [Self; 7] = [
        Self::Fine,
        Self::Base,
        Self::Explore,
        Self::Layer,
        Self::Head,
        Self::Unit,
        Self::Nes,
    ];

    pub const COUNT: usize = Self::ALL.len();

    pub const fn index(self) -> usize {
        match self {
            Self::Fine => 0,
            Self::Base => 1,
            Self::Explore => 2,
            Self::Layer => 3,
            Self::Head => 4,
            Self::Unit => 5,
            Self::Nes => 6,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Fine => "fine",
            Self::Base => "base",
            Self::Explore => "explore",
            Self::Layer => "layer",
            Self::Head => "head",
            Self::Unit => "unit",
            Self::Nes => "nes",
        }
    }

    /// Minimum guaranteed share for `self` during `Phase::Stuck`.
    /// Concentrates escape budget on structured arms (`Nes`, `Layer`, `Unit`,
    /// `Head`) rather than destructive whole-network explosions.
    pub const fn stuck_floor(self) -> f64 {
        match self {
            Self::Layer => 0.20,
            Self::Nes => 0.18,
            Self::Unit => 0.14,
            Self::Head => 0.10,
            Self::Explore | Self::Fine | Self::Base => MIN_ARM_SHARE,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MutationScope {
    AllLayers,
    SingleLayer,
    ActorRow,
    RecurrentUnit,
    RankNes,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct MutationSpec {
    pub arm: MutationArm,
    pub mutation: Mutation,
    pub scope: MutationScope,
}

fn unit_coupled_mean() -> f64 {
    let base = spacewars_ai::c3::TRUNK_UNITS + 1 + (spacewars_ai::c3::RECURRENT_UNITS * 2 - 1) + 4;
    let fast = base + 1 + spacewars_ai::c3::LATCH_UNITS;
    let latch = base
        + 1
        + spacewars_ai::c3::TRUNK_UNITS
        + spacewars_ai::c3::RECURRENT_UNITS
        + spacewars_ai::c3::LATCH_UNITS
        - 1
        + spacewars_ai::c3::OBJECT_QUERY_UNITS;
    (spacewars_ai::c3::FAST_RECURRENT_UNITS * fast + spacewars_ai::c3::LATCH_UNITS * latch) as f64
        / spacewars_ai::c3::RECURRENT_UNITS as f64
}

/// Concrete mutation parameters for `arm` derived relative to the configured
/// `baseline` and current stagnation `phase`.
pub(super) fn arm_spec(arm: MutationArm, baseline: Mutation, phase: Phase) -> MutationSpec {
    if baseline.perturbations == 0 && baseline.resets == 0 {
        return MutationSpec {
            arm,
            mutation: Mutation {
                perturbations: 0,
                resets: 0,
                sigma: 0.0,
            },
            scope: match arm {
                MutationArm::Layer => MutationScope::SingleLayer,
                MutationArm::Head => MutationScope::ActorRow,
                MutationArm::Unit => MutationScope::RecurrentUnit,
                MutationArm::Nes => MutationScope::RankNes,
                _ => MutationScope::AllLayers,
            },
        };
    }
    let scale_budget = |budget: usize, factor: f64, min_increase: usize| -> usize {
        if budget == 0 {
            0
        } else {
            budget
                .max((budget as f64 * factor).round() as usize)
                .max(budget + min_increase)
        }
    };
    let scale_sigma = |sigma: f32, factor: f64, min_increase: f64| -> f32 {
        if sigma <= 0.0 {
            0.0
        } else {
            let b = f64::from(sigma);
            b.max(b * factor)
                .max(b + min_increase)
                .min(f64::from(PARAMETER_LIMIT)) as f32
        }
    };
    match arm {
        MutationArm::Fine => MutationSpec {
            arm,
            mutation: Mutation {
                perturbations: if baseline.perturbations == 0 {
                    0
                } else {
                    (baseline.perturbations / 4).max(1)
                },
                resets: 0,
                sigma: (baseline.sigma * 0.4).min(PARAMETER_LIMIT),
            },
            scope: MutationScope::AllLayers,
        },
        MutationArm::Base => MutationSpec {
            arm,
            mutation: baseline,
            scope: MutationScope::AllLayers,
        },
        MutationArm::Explore => MutationSpec {
            arm,
            mutation: Mutation {
                perturbations: scale_budget(baseline.perturbations, 1.6, 80),
                resets: if baseline.resets == 0
                    && (baseline.perturbations == 0 || baseline.sigma == 0.0)
                {
                    0
                } else {
                    baseline
                        .resets
                        .max(baseline.resets * 2)
                        .max(baseline.resets + 1)
                },
                sigma: scale_sigma(baseline.sigma, 1.35, 0.015),
            },
            scope: MutationScope::AllLayers,
        },
        MutationArm::Layer => {
            let mutation = if phase == Phase::Stuck {
                Mutation {
                    perturbations: scale_budget(baseline.perturbations, 1.5, 50),
                    resets: if baseline.resets == 0 {
                        0
                    } else {
                        baseline.resets.max(baseline.resets * 2)
                    },
                    sigma: scale_sigma(baseline.sigma, 1.25, 0.01),
                }
            } else {
                baseline
            };
            MutationSpec {
                arm,
                mutation,
                scope: MutationScope::SingleLayer,
            }
        }
        MutationArm::Head => {
            let sigma = if phase == Phase::Stuck {
                scale_sigma(baseline.sigma, 1.5, 0.02)
            } else {
                baseline.sigma
            };
            MutationSpec {
                arm,
                mutation: Mutation {
                    perturbations: spacewars_ai::c3::RECURRENT_UNITS + 1,
                    resets: 0,
                    sigma,
                },
                scope: MutationScope::ActorRow,
            }
        }
        MutationArm::Unit => {
            let sigma = if phase == Phase::Stuck {
                scale_sigma(baseline.sigma, 1.35, 0.015)
            } else {
                baseline.sigma
            };
            // Exact coupled counts: 133 params for a fast leaky unit, 244 for an MGU latch
            // (including its 32 top-down `query.weight` attention weights; mean 188.5).
            MutationSpec {
                arm,
                mutation: Mutation {
                    perturbations: unit_coupled_mean().round() as usize,
                    resets: 0,
                    sigma,
                },
                scope: MutationScope::RecurrentUnit,
            }
        }
        MutationArm::Nes => {
            let (perturbations, sigma) = if phase == Phase::Stuck {
                (
                    scale_budget(baseline.perturbations, 1.5, 100),
                    scale_sigma(baseline.sigma, 1.3, 0.012),
                )
            } else {
                (baseline.perturbations, baseline.sigma)
            };
            MutationSpec {
                arm,
                mutation: Mutation {
                    perturbations,
                    resets: 0,
                    sigma,
                },
                scope: MutationScope::RankNes,
            }
        }
    }
}

/// Measured child outcomes for a single mutation arm in one generation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArmStats {
    pub arm: MutationArm,
    pub children: u32,
    /// Children that scored strictly higher than their own parent on the same courses.
    pub beat_parent: u32,
    /// Children kept in their island's surviving population.
    pub survived: u32,
    /// Target allocation share used to breed this generation's children.
    pub share: f32,
}

/// Per-generation island and mutation-effectiveness telemetry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MutationStats {
    pub islands: usize,
    pub migrated: bool,
    /// True when the validated champion was outside its island's top-K on this
    /// draw and was kept by pinning.
    pub champion_pinned: bool,
    pub child_beat_parent_fraction: f32,
    pub child_survived_fraction: f32,
    /// Which mutation arm bred the generation's global leader (None if a
    /// retained parent led this generation).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leader_arm: Option<MutationArm>,
    /// Number of islands whose NES momentum (`last_grad` + `path`) was
    /// invalidated this generation because their NES base jumped by at least
    /// [`NES_BASE_JUMP_DISTANCE`].
    #[serde(default)]
    pub nes_resets: u32,
    pub arms: Vec<ArmStats>,
}

/// Adaptive multi-scale mutation portfolio using EMA credit and bounded
/// softmax with a per-arm floor and stagnation-aware escape floors.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MutationPortfolio {
    ema: [f64; MutationArm::COUNT],
}

impl Default for MutationPortfolio {
    fn default() -> Self {
        Self {
            ema: [1.0 / MutationArm::COUNT as f64; MutationArm::COUNT],
        }
    }
}

impl MutationPortfolio {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Raw EMA-driven target child share for each [`MutationArm::ALL`], summing
    /// to `1.0` with every arm guaranteed at least [`MIN_ARM_SHARE`].
    pub fn shares(&self) -> [f64; MutationArm::COUNT] {
        let max_ema = self.ema.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let exps: [f64; MutationArm::COUNT] =
            std::array::from_fn(|i| libm::exp((self.ema[i] - max_ema) / PORTFOLIO_TEMPERATURE));
        let sum: f64 = exps.iter().sum();
        let adaptive_pool = 1.0 - (MutationArm::COUNT as f64) * MIN_ARM_SHARE;
        let uniform = 1.0 / MutationArm::COUNT as f64;
        std::array::from_fn(|i| {
            let prob = if sum > 0.0 { exps[i] / sum } else { uniform };
            MIN_ARM_SHARE + adaptive_pool * prob
        })
    }

    /// Phase-adjusted target shares. During `Phase::Plateau` and `Phase::Stuck`,
    /// caps `Fine` and enforces per-arm stuck floors so structured escape arms
    /// (`Nes`, `Layer`, `Unit`, `Head`) cannot be starved by local-optimum noise.
    pub fn shares_for_phase(&self, phase: Phase) -> [f64; MutationArm::COUNT] {
        let mut s = self.shares();
        let fine_idx = MutationArm::Fine.index();
        let cap = match phase {
            Phase::Plateau => Some(PLATEAU_FINE_CAP),
            Phase::Stuck => Some(STUCK_FINE_CAP),
            Phase::Normal | Phase::Recovery => None,
        };
        if let Some(cap) = cap
            && s[fine_idx] > cap
        {
            let excess = s[fine_idx] - cap;
            s[fine_idx] = cap;
            let other_sum: f64 = s
                .iter()
                .enumerate()
                .filter(|&(i, _)| i != fine_idx)
                .map(|(_, &v)| v)
                .sum();
            let fallback = 1.0 / (MutationArm::COUNT - 1) as f64;
            for (i, v) in s.iter_mut().enumerate() {
                if i != fine_idx {
                    *v += excess
                        * if other_sum > 0.0 {
                            *v / other_sum
                        } else {
                            fallback
                        };
                }
            }
        }
        if phase == Phase::Stuck {
            let floors: [f64; MutationArm::COUNT] =
                std::array::from_fn(|i| MutationArm::ALL[i].stuck_floor().max(MIN_ARM_SHARE));
            let mut deficit = 0.0;
            for i in 0..MutationArm::COUNT {
                if s[i] < floors[i] {
                    deficit += floors[i] - s[i];
                    s[i] = floors[i];
                }
            }
            if deficit > 0.0 {
                let available: f64 = (0..MutationArm::COUNT)
                    .map(|i| (s[i] - floors[i]).max(0.0))
                    .sum();
                if available > 0.0 {
                    let take_ratio = (deficit / available).min(1.0);
                    for i in 0..MutationArm::COUNT {
                        let slack = (s[i] - floors[i]).max(0.0);
                        s[i] -= slack * take_ratio;
                    }
                }
            }
        }
        s
    }

    /// Assigns an arm to each of `total_children` slots deterministically,
    /// evenly interleaved so every island receives a balanced mix of arms.
    pub fn assign_children(&self, total_children: usize, phase: Phase) -> Vec<MutationArm> {
        if total_children == 0 {
            return Vec::new();
        }
        let shares = self.shares_for_phase(phase);
        let mut counts = [0usize; MutationArm::COUNT];
        let mut remainders = [(0.0_f64, 0usize); MutationArm::COUNT];
        let mut assigned_total = 0usize;
        for (i, &share) in shares.iter().enumerate() {
            let exact = share * total_children as f64;
            let floor = exact.floor() as usize;
            counts[i] = floor;
            assigned_total += floor;
            remainders[i] = (exact - floor as f64, i);
        }
        remainders.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let mut leftover = total_children.saturating_sub(assigned_total);
        for &(_, idx) in &remainders {
            if leftover == 0 {
                break;
            }
            counts[idx] += 1;
            leftover -= 1;
        }
        // Smooth weighted interleaving across child slots so every island slice
        // receives proportional coverage of each active arm.
        let mut placed = [0usize; MutationArm::COUNT];
        let mut plan = Vec::with_capacity(total_children);
        for _ in 0..total_children {
            let mut best_arm = 0usize;
            let mut best_pos = f64::INFINITY;
            for (i, (&used, &limit)) in placed.iter().zip(&counts).enumerate() {
                if used >= limit {
                    continue;
                }
                let pos = (used as f64 + 0.5) / limit as f64;
                if pos < best_pos {
                    best_pos = pos;
                    best_arm = i;
                }
            }
            placed[best_arm] += 1;
            plan.push(MutationArm::ALL[best_arm]);
        }
        plan
    }

    /// Updates arm credit EMAs from this generation's measured child outcomes.
    pub fn observe(
        &mut self,
        arm_stats: &[ArmStats; MutationArm::COUNT],
        leader_arm: Option<MutationArm>,
    ) {
        for (i, arm) in MutationArm::ALL.into_iter().enumerate() {
            let stat = &arm_stats[i];
            if stat.children == 0 {
                continue;
            }
            let improve = f64::from(stat.beat_parent) / f64::from(stat.children);
            let survive = f64::from(stat.survived) / f64::from(stat.children);
            let leader_bonus = if leader_arm == Some(arm) { 0.25 } else { 0.0 };
            let reward = (0.65 * improve + 0.35 * survive + leader_bonus).min(1.0);
            self.ema[i] = (1.0 - PORTFOLIO_ALPHA) * self.ema[i] + PORTFOLIO_ALPHA * reward;
        }
    }

    /// Share-weighted effective mutation summary across the portfolio arms.
    pub fn effective_mutation(&self, baseline: Mutation, phase: Phase) -> Mutation {
        let shares = self.shares_for_phase(phase);
        let uniform = shares.iter().all(|&s| s == shares[0]);
        let (mut pert, mut resets, mut sigma) = (0.0_f64, 0.0_f64, 0.0_f64);
        for (i, arm) in MutationArm::ALL.into_iter().enumerate() {
            let m = arm_spec(arm, baseline, phase).mutation;
            let pert_f = if arm == MutationArm::Unit && m.perturbations > 0 {
                unit_coupled_mean()
            } else {
                m.perturbations as f64
            };
            let w = if uniform { 1.0 } else { shares[i] };
            pert += w * pert_f;
            resets += w * m.resets as f64;
            sigma += w * f64::from(m.sigma);
        }
        if uniform {
            let n = shares.len() as f64;
            pert /= n;
            resets /= n;
            sigma /= n;
        }
        Mutation {
            perturbations: pert.round() as usize,
            resets: resets.round() as usize,
            sigma: sigma as f32,
        }
    }
}

/// Per-island Rank-NES consensus direction (`last_grad`) and smoothed evolution
/// path (`path`), stored in unit-RMS parameter space (zero-length when absent).
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct NesIslandState {
    pub last_grad: Vec<f32>,
    pub path: Vec<f32>,
}

impl NesIslandState {
    pub fn path_rms(&self) -> f32 {
        if self.path.is_empty() {
            return 0.0;
        }
        let sum_sq: f64 = self.path.iter().map(|&v| f64::from(v).powi(2)).sum();
        (sum_sq / self.path.len() as f64).sqrt() as f32
    }
}

/// Persistent per-island Rank-NES + evolution-path state carried across
/// generations for exact bit-deterministic resume.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct NesState {
    pub islands: Vec<NesIslandState>,
}

impl NesState {
    pub fn reset(&mut self) {
        self.islands.clear();
    }

    pub fn clear_island(&mut self, idx: usize) {
        if let Some(slot) = self.islands.get_mut(idx) {
            slot.last_grad.clear();
            slot.path.clear();
        }
    }

    pub fn island(&self, idx: usize) -> Option<&NesIslandState> {
        self.islands.get(idx)
    }

    pub fn update_island(&mut self, idx: usize, grad: Option<Vec<f32>>) {
        if self.islands.len() <= idx {
            self.islands.resize_with(idx + 1, NesIslandState::default);
        }
        let slot = &mut self.islands[idx];
        match grad {
            Some(g) => {
                if slot.path.len() == g.len() {
                    let keep = (1.0 - NES_PATH_BETA) as f32;
                    let add = NES_PATH_BETA as f32;
                    for (p, &gv) in slot.path.iter_mut().zip(&g) {
                        *p = keep * *p + add * gv;
                    }
                } else {
                    slot.path = g.clone();
                }
                slot.last_grad = g;
            }
            None => {
                slot.last_grad.clear();
                if !slot.path.is_empty() {
                    for p in &mut slot.path {
                        *p *= NES_PATH_IDLE_DECAY;
                    }
                    if slot.path_rms() < NES_PATH_MIN_RMS {
                        slot.path.clear();
                    }
                }
            }
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(NES_MAGIC);
        out.extend_from_slice(&(self.islands.len() as u32).to_le_bytes());
        for isl in &self.islands {
            out.extend_from_slice(&(isl.last_grad.len() as u32).to_le_bytes());
            for &v in &isl.last_grad {
                out.extend_from_slice(&v.to_le_bytes());
            }
            out.extend_from_slice(&(isl.path.len() as u32).to_le_bytes());
            for &v in &isl.path {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        out
    }

    pub fn from_bytes(bytes: &[u8], expected_dim: usize) -> Result<Self, String> {
        if bytes.len() < 12 || &bytes[..8] != NES_MAGIC {
            return Err("invalid NES state header".into());
        }
        let mut pos = 8usize;
        let read_u32 = |pos: &mut usize| -> Result<u32, String> {
            let slice = bytes
                .get(*pos..*pos + 4)
                .ok_or_else(|| "truncated NES state".to_owned())?;
            *pos += 4;
            Ok(u32::from_le_bytes(slice.try_into().unwrap()))
        };
        let read_vec = |pos: &mut usize| -> Result<Vec<f32>, String> {
            let len = read_u32(pos)? as usize;
            if len != 0 && len != expected_dim {
                return Err(format!(
                    "NES vector dimension mismatch: got {len}, expected {expected_dim}"
                ));
            }
            let byte_len = len
                .checked_mul(4)
                .ok_or_else(|| "NES state vector overflow".to_owned())?;
            let slice = bytes
                .get(*pos..*pos + byte_len)
                .ok_or_else(|| "truncated NES vector".to_owned())?;
            *pos += byte_len;
            let mut v = Vec::with_capacity(len);
            for &chunk in slice.as_chunks::<4>().0 {
                let f = f32::from_le_bytes(chunk);
                if !f.is_finite() {
                    return Err("non-finite value in NES state".into());
                }
                v.push(f);
            }
            Ok(v)
        };
        let count = read_u32(&mut pos)? as usize;
        if count > 64 {
            return Err("excessive NES island count".into());
        }
        let mut islands = Vec::with_capacity(count);
        for _ in 0..count {
            let last_grad = read_vec(&mut pos)?;
            let path = read_vec(&mut pos)?;
            islands.push(NesIslandState { last_grad, path });
        }
        if pos != bytes.len() {
            return Err("trailing bytes in NES state".into());
        }
        Ok(Self { islands })
    }
}

/// Computes a tie-averaged centered-rank antithetic Natural ES gradient across
/// mirrored probe pairs `(key_plus, key_minus, eps)` using exact ordering on `K`.
/// Exact ties cancel identically (`0.0`); returns a unit-RMS direction or `None`
/// when all pairs tie.
pub(super) fn rank_nes_gradient<K: Ord + Copy>(pairs: &[(K, K, &[f32])]) -> Option<Vec<f32>> {
    let m = pairs.len();
    if m == 0 {
        return None;
    }
    let dim = pairs[0].2.len();
    if dim == 0 || pairs.iter().any(|(_, _, eps)| eps.len() != dim) {
        return None;
    }
    let n = m * 2;
    let mut ranked: Vec<(K, usize, bool)> = Vec::with_capacity(n);
    for (idx, (fp, fm, _)) in pairs.iter().enumerate() {
        ranked.push((*fp, idx, true));
        ranked.push((*fm, idx, false));
    }
    ranked.sort_by_key(|a| a.0);

    let denom = (n - 1) as f64;
    let mut u_plus = vec![0.0_f64; m];
    let mut u_minus = vec![0.0_f64; m];
    let mut start = 0usize;
    while start < n {
        let mut end = start + 1;
        while end < n && ranked[end].0 == ranked[start].0 {
            end += 1;
        }
        let avg_rank = 0.5 * (start + end - 1) as f64;
        let util = avg_rank / denom - 0.5;
        for &(_, pair_idx, is_plus) in &ranked[start..end] {
            if is_plus {
                u_plus[pair_idx] = util;
            } else {
                u_minus[pair_idx] = util;
            }
        }
        start = end;
    }

    let mut acc = vec![0.0_f64; dim];
    let mut any_signal = false;
    for (k, (_, _, eps)) in pairs.iter().enumerate() {
        let diff = u_plus[k] - u_minus[k];
        if diff == 0.0 {
            continue;
        }
        any_signal = true;
        for (dst, &e) in acc.iter_mut().zip(*eps) {
            *dst += diff * f64::from(e);
        }
    }
    if !any_signal {
        return None;
    }
    let sum_sq: f64 = acc.iter().map(|&v| v * v).sum();
    let rms = (sum_sq / dim as f64).sqrt();
    if !rms.is_finite() || rms <= 1e-12 {
        return None;
    }
    Some(acc.into_iter().map(|v| (v / rms) as f32).collect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Normal,
    /// No improvement for 5 generations. An adaptive run's children explore
    /// with more mutation.
    Plateau,
    /// No improvement for 10 generations. An adaptive run's children mutate
    /// more still.
    Stuck,
    /// Improving again after stagnation. An adaptive run's mutation eases
    /// back to the baseline.
    Recovery,
}

/// How long the robust best has gone without improving.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PhaseTracker {
    /// The robust fitness of the last improvement.
    best: Option<Fitness>,
    since_improvement: u32,
    stagnation: u32,
    recovery: u32,
}

impl PhaseTracker {
    #[cfg(test)]
    pub(crate) fn since_improvement(&self) -> u32 {
        self.since_improvement
    }

    pub fn phase(&self) -> Phase {
        if self.stagnation >= 2 {
            Phase::Stuck
        } else if self.stagnation >= 1 {
            Phase::Plateau
        } else if self.recovery > 0 {
            Phase::Recovery
        } else {
            Phase::Normal
        }
    }

    /// Records a generation's robust fitness, when its robust check ran.
    pub fn update(&mut self, robust: Option<Fitness>) {
        let was_recovery = self.phase() == Phase::Recovery;
        let was_stagnated = self.stagnation > 0;
        match robust.filter(|&fitness| self.best.is_none_or(|best| fitness > best)) {
            Some(fitness) => {
                self.best = Some(fitness);
                self.since_improvement = 0;
                self.stagnation = 0;
                self.recovery = if was_stagnated {
                    RECOVERY_WINDOW
                } else if was_recovery {
                    self.recovery.saturating_sub(1)
                } else {
                    0
                };
            }
            None => {
                self.since_improvement += 1;
                self.stagnation = match self.since_improvement {
                    n if n >= 2 * STAGNATION_WINDOW => 2,
                    n if n >= STAGNATION_WINDOW => 1,
                    _ => 0,
                };
                self.recovery = self.recovery.saturating_sub(1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gaps(gaps: u32) -> Fitness {
        let score = crate::duck_recipe::Score {
            gaps,
            ..Default::default()
        };
        Fitness {
            worse: score,
            better: score,
        }
    }

    #[test]
    fn children_win_ties_and_the_diversity_elite_is_the_furthest_tied_genome() {
        let genomes: Vec<_> = (0..5).map(|i| Arc::new(C3Genome::random(9, i))).collect();
        // Genomes 3 and 4 are children.
        let fitness = [7, 9, 9, 9, 3].map(gaps);
        let ranked = rank(&fitness, 3);
        assert_eq!(ranked, [3, 1, 2, 0, 4]);
        let furthest = if genomes[1].distance(&genomes[3]) >= genomes[2].distance(&genomes[3]) {
            1
        } else {
            2
        };
        let kept = keep(&ranked, &fitness, &genomes, 3);
        assert_eq!(kept[..2], [3, furthest]);
        assert_eq!(kept.len(), 3);
        // Without a tie the ranking stands, and one kept genome is the best.
        assert_eq!(keep(&[1, 0], &[2, 5].map(gaps), &genomes, 2), [1, 0]);
        assert_eq!(keep(&ranked, &fitness, &genomes, 1), [3]);
    }

    #[test]
    fn island_ranges_partition_evenly_and_clamp_small_populations() {
        assert_eq!(
            island_ranges(50, 5),
            vec![0..10, 10..20, 20..30, 30..40, 40..50]
        );
        assert_eq!(island_ranges(12, 5), vec![0..3, 3..6, 6..8, 8..10, 10..12]);
        assert_eq!(island_ranges(4, 5), vec![0..2, 2..4]);
        assert_eq!(island_ranges(3, 5), vec![0..3]);
        assert_eq!(island_ranges(50, 1), vec![0..50]);
    }

    #[test]
    fn ring_migration_uses_fixed_one_way_ring_respects_interval_and_pinned_champion() {
        let g: Vec<_> = (0..6).map(|i| Arc::new(C3Genome::random(17, i))).collect();
        let mut islands = vec![
            vec![(g[0].clone(), gaps(10)), (g[1].clone(), gaps(1))],
            vec![(g[2].clone(), gaps(9)), (g[3].clone(), gaps(2))],
            vec![(g[4].clone(), gaps(8)), (g[5].clone(), gaps(3))],
        ];
        // Interval 0 disables migration completely.
        assert!(!migrate_ring(
            &mut islands,
            MIGRATION_INTERVAL,
            0,
            g[3].id()
        ));
        // Off-schedule generation does not migrate.
        assert!(!migrate_ring(
            &mut islands,
            MIGRATION_INTERVAL - 1,
            MIGRATION_INTERVAL,
            g[3].id()
        ));
        // On schedule, g[3] is pinned champion in island 1 so island 1 skips replacement,
        // while fixed one-way ring (0 -> 1 -> 2 -> 0) moves g[4] -> island 0 and g[2] -> island 2.
        assert!(migrate_ring(
            &mut islands,
            MIGRATION_INTERVAL,
            MIGRATION_INTERVAL,
            g[3].id()
        ));
        assert_eq!(islands[0][0].0.id(), g[0].id());
        assert_eq!(islands[0][1].0.id(), g[4].id());
        assert_eq!(islands[1][0].0.id(), g[2].id());
        assert_eq!(islands[1][1].0.id(), g[3].id());
        assert_eq!(islands[2][0].0.id(), g[4].id());
        assert_eq!(islands[2][1].0.id(), g[2].id());
    }

    #[test]
    fn mutation_portfolio_adapts_shares_to_winning_arm_and_caps_fine_when_stuck() {
        let mut portfolio = MutationPortfolio::default();
        let initial = portfolio.shares();
        let expected_uniform = 1.0 / MutationArm::COUNT as f64;
        assert!(initial.iter().all(|&s| (s - expected_uniform).abs() < 1e-9));

        // Feed 20 generations where `Fine` consistently beats parents and survives,
        // while `Explore` fails to beat parents.
        for _ in 0..20 {
            let stats = [
                ArmStats {
                    arm: MutationArm::Fine,
                    children: 10,
                    beat_parent: 6,
                    survived: 9,
                    share: 0.14,
                },
                ArmStats {
                    arm: MutationArm::Base,
                    children: 10,
                    beat_parent: 2,
                    survived: 5,
                    share: 0.14,
                },
                ArmStats {
                    arm: MutationArm::Explore,
                    children: 10,
                    beat_parent: 0,
                    survived: 1,
                    share: 0.14,
                },
                ArmStats {
                    arm: MutationArm::Layer,
                    children: 10,
                    beat_parent: 2,
                    survived: 4,
                    share: 0.14,
                },
                ArmStats {
                    arm: MutationArm::Head,
                    children: 10,
                    beat_parent: 0,
                    survived: 1,
                    share: 0.14,
                },
                ArmStats {
                    arm: MutationArm::Unit,
                    children: 10,
                    beat_parent: 1,
                    survived: 2,
                    share: 0.14,
                },
                ArmStats {
                    arm: MutationArm::Nes,
                    children: 10,
                    beat_parent: 1,
                    survived: 2,
                    share: 0.16,
                },
            ];
            portfolio.observe(&stats, Some(MutationArm::Fine));
        }
        let adapted = portfolio.shares_for_phase(Phase::Normal);
        assert!(adapted[MutationArm::Fine.index()] > 0.45, "{adapted:?}");
        assert!(
            adapted[MutationArm::Explore.index()] >= MIN_ARM_SHARE - 1e-9,
            "{adapted:?}"
        );
        assert!((adapted.iter().sum::<f64>() - 1.0).abs() < 1e-9);

        // When Stuck, `Fine` is capped and every arm meets its stuck floor.
        let stuck = portfolio.shares_for_phase(Phase::Stuck);
        assert!(
            stuck[MutationArm::Fine.index()] <= STUCK_FINE_CAP + 1e-9,
            "{stuck:?}"
        );
        for arm in MutationArm::ALL {
            assert!(
                stuck[arm.index()] >= arm.stuck_floor() - 1e-9,
                "{arm:?}: {stuck:?}"
            );
        }
        assert!((stuck.iter().sum::<f64>() - 1.0).abs() < 1e-9);

        // Interleaved assignment spreads active arms across islands.
        let plan = portfolio.assign_children(50, Phase::Stuck);
        assert_eq!(plan.len(), 50);
        for island in plan.as_chunks::<25>().0 {
            assert!(island.contains(&MutationArm::Fine));
            assert!(island.contains(&MutationArm::Nes));
            assert!(island.contains(&MutationArm::Unit));
            assert!(island.contains(&MutationArm::Layer));
            assert!(island.contains(&MutationArm::Head));
        }
    }

    #[test]
    fn stagnation_tracks_plateau_stuck_recovery_and_boosts_layer_arm_when_stuck() {
        let baseline = Mutation {
            perturbations: 200,
            resets: 1,
            sigma: 0.05,
        };
        let mut tracker = PhaseTracker::default();
        let mut phases = Vec::new();
        let robust = [Some(10), None, Some(10)]
            .into_iter()
            .chain([None; 8])
            .chain([Some(20), Some(30), Some(40), Some(50)]);
        for fitness in robust {
            tracker.update(fitness.map(gaps));
            phases.push(tracker.phase());
        }
        use Phase::*;
        assert_eq!(
            phases,
            [
                Normal, Normal, // An equal fitness is not an improvement.
                Normal, Normal, Normal, Plateau, Plateau, Plateau, Plateau, Plateau, Stuck,
                Recovery, Recovery, Recovery, Normal,
            ]
        );
        let fine = arm_spec(MutationArm::Fine, baseline, Normal).mutation;
        let explore = arm_spec(MutationArm::Explore, baseline, Normal).mutation;
        let layer_normal = arm_spec(MutationArm::Layer, baseline, Normal).mutation;
        let layer_stuck = arm_spec(MutationArm::Layer, baseline, Stuck).mutation;
        assert_eq!(fine.perturbations, 50);
        assert!((fine.sigma - 0.02).abs() < 1e-6);
        assert_eq!(explore.perturbations, 320);
        assert!((explore.sigma - 0.0675).abs() < 1e-6);
        assert!(
            layer_stuck.perturbations > layer_normal.perturbations
                && layer_stuck.sigma > layer_normal.sigma
        );
    }

    #[test]
    fn rank_nes_gradient_cancels_ties_aligns_with_winners_and_round_trips_state() {
        let e0 = [1.0_f32, 0.0, 0.0, 0.0];
        let e1 = [0.0_f32, 1.0, 0.0, 0.0];
        // Exact ties produce None (zero noise).
        assert!(rank_nes_gradient(&[(gaps(5), gaps(5), &e0)]).is_none());

        // Pair 0: plus beats minus strongly; Pair 1: minus beats plus; gradient aligns (+e0, -e1).
        let g = rank_nes_gradient(&[(gaps(10), gaps(1), &e0), (gaps(2), gaps(9), &e1)])
            .expect("non-tied gradient");
        assert!(g[0] > 0.5 && g[1] < -0.5, "{g:?}");
        assert_eq!(g[2], 0.0);
        assert_eq!(g[3], 0.0);
        let rms = (g.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>() / 4.0).sqrt();
        assert!((rms - 1.0).abs() < 1e-6);

        // Swapping (plus, minus) negates the gradient identically.
        let g_flip =
            rank_nes_gradient(&[(gaps(1), gaps(10), &e0), (gaps(9), gaps(2), &e1)]).unwrap();
        for (a, b) in g.iter().zip(&g_flip) {
            assert!((a + b).abs() < 1e-6);
        }

        // Binary state round-trip is bit-identical and validates expected dimension.
        let mut state = NesState::default();
        state.update_island(0, Some(g.clone()));
        state.update_island(1, None);
        let bytes = state.to_bytes();
        let restored = NesState::from_bytes(&bytes, 4).unwrap();
        assert_eq!(state, restored);
        assert!(NesState::from_bytes(&bytes, 8).is_err());

        // Idle decay attenuates path RMS and clears stale paths once below NES_PATH_MIN_RMS.
        let initial_rms = state.island(0).unwrap().path_rms();
        assert!((initial_rms - 1.0).abs() < 1e-5);
        for _ in 0..5 {
            state.update_island(0, None);
        }
        let mid_rms = state.island(0).unwrap().path_rms();
        assert!(mid_rms > NES_PATH_MIN_RMS && mid_rms < 0.65, "{mid_rms}");
        for _ in 0..15 {
            state.update_island(0, None);
        }
        assert!(state.island(0).unwrap().path.is_empty());
    }

    #[test]
    fn effective_mutation_rounds_uniform_half_integer_budgets_without_ulp_drift() {
        let portfolio = MutationPortfolio::default();
        let baseline = Mutation {
            perturbations: 225,
            resets: 1,
            sigma: 0.05,
        };
        // Nominal Normal-phase arm budgets: [56, 225, 360, 225, 33, 188.5, 225];
        // exact mean = 1312.5 / 7 = 187.5 -> rounds to 188.
        let eff = portfolio.effective_mutation(baseline, Phase::Normal);
        assert_eq!(eff.perturbations, 188);
    }

    #[test]
    fn global_tie_averaged_blended_ranks_handle_ties_and_preserve_migrant_comparability() {
        use crate::duck_recipe::{DuckSwimPairFitness, DuckSwimScore};

        let dry = vec![gaps(1), gaps(1), gaps(5), gaps(10)];
        let mk_swim = |stages: u8, leg: u32| {
            let s = DuckSwimScore {
                completed: false,
                stages_reached: stages,
                leg_progress_milli: leg,
                completion_ticks: u64::MAX,
            };
            DuckSwimPairFitness::from_pair(s, s)
        };
        let swim = vec![
            mk_swim(2, 500), // tied worst dry (pct = 1/6), best swim (pct = 1.0)
            mk_swim(0, 100), // tied worst dry (pct = 1/6), worst swim (pct = 0.0)
            mk_swim(1, 300), // 2nd best dry (pct = 2/3), 2nd swim (pct = 1/3)
            mk_swim(1, 800), // best dry (pct = 1.0), 3rd swim (pct = 2/3)
        ];

        let dry_pct = tie_averaged_percentiles(&dry);
        assert!((dry_pct[0] - 1.0 / 6.0).abs() < 1e-12);
        assert!((dry_pct[1] - 1.0 / 6.0).abs() < 1e-12);
        assert!((dry_pct[2] - 2.0 / 3.0).abs() < 1e-12);
        assert!((dry_pct[3] - 1.0).abs() < 1e-12);

        let zero = blended_selection_keys(&dry, &swim, 0.0);
        assert_eq!(zero[0], zero[1]);
        assert_eq!(rank(&zero, 1), rank(&dry, 1));
        let eps: &[f32] = &[1.0, -1.0];
        assert!(rank_nes_gradient(&[(zero[0], zero[1], eps)]).is_none());

        let keys = blended_selection_keys(&dry, &swim, 0.20);
        // 80/20 keeps best dry on top, breaks the dry tie cleanly in favor of the better swimmer,
        // and preserves global ordering when a migrant moves between islands.
        assert!(keys[3] > keys[2]);
        assert!(keys[0] > keys[1]);
        assert!(keys[2] > keys[0]);

        let g = |seed| Arc::new(C3Genome::random(seed, 0));
        let mut islands = vec![
            vec![(g(1), (dry[3], keys[3])), (g(2), (dry[2], keys[2]))],
            vec![(g(3), (dry[0], keys[0])), (g(4), (dry[1], keys[1]))],
        ];
        assert!(migrate_ring(&mut islands, 500, 500, "none"));
        // Island 0's global top leader migrated into Island 1 keeping its global SelectionKey,
        // so it outranks Island 1's local leader on the next generation's tournament/NES base.
        assert_eq!(islands[1][1].1.1, keys[3]);
        assert!(islands[1][1].1.1 > islands[1][0].1.1);

        // Heterogeneous per-island swim weights rescore migrants under the recipient island's
        // weight so a wet-only specialist cannot forge a dry-island rank upon migration.
        let weights = [0.75_f32, 0.15_f32];
        let (dp, sp, het) =
            blended_selection_keys_by_slot(&dry, &swim, |slot| weights[usize::from(slot >= 2)]);
        // Slot 0 (dry=1/6, swim=1.0) scores high on wet Island 0 (0.75), while Slot 3
        // (dry=1.0, swim=2/3) scores high on dry Island 1 (0.15).
        assert!(het[0].blended_rank > 750_000_000);
        let mut het_islands = vec![
            vec![(g(10), (0usize, het[0])), (g(11), (1usize, het[1]))],
            vec![(g(12), (3usize, het[3])), (g(13), (2usize, het[2]))],
        ];
        assert!(migrate_ring_mapped(
            &mut het_islands,
            250,
            250,
            "none",
            |_src, dst, &(idx, _)| (
                idx,
                blended_selection_key(dry[idx], swim[idx], dp[idx], sp[idx], weights[dst])
            )
        ));
        let migrant_on_dry = het_islands[1][1].1.1;
        let expected_on_dry = blended_selection_key(dry[0], swim[0], dp[0], sp[0], weights[1]);
        assert_eq!(migrant_on_dry, expected_on_dry);
        assert!(migrant_on_dry < het_islands[1][0].1.1);

        // Paired primary + BankExit swim blending rewards a genome strong on BOTH
        // over a one-trick diver or one-trick bank climber on the same generation.
        let flat_dry = vec![dry[0]; 3];
        let primary_sw = vec![
            mk_swim(2, 500), // pure diver (primary #1, bank #3)
            mk_swim(0, 100), // pure climber (primary #3, bank #1)
            mk_swim(1, 800), // generalist (primary #2, ties bank #1)
        ];
        let paired_be = vec![mk_swim(0, 100), mk_swim(1, 900), mk_swim(1, 900)];
        let (_, paired_sp, paired_keys) = blended_selection_keys_with_paired_swim(
            &flat_dry,
            &primary_sw,
            Some(&paired_be),
            |_| 0.75,
        );
        assert!(paired_sp[2] > paired_sp[0]);
        assert!(paired_sp[2] > paired_sp[1]);
        assert!(paired_keys[2] > paired_keys[0]);
        assert!(paired_keys[2] > paired_keys[1]);
    }
}
