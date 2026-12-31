//! Evolution selection, island demes, adaptive mutation portfolio, and phase
//! tracking. Fitness compares term by term, so ties are exact.
use crate::duck_recipe::{Fitness, FitnessOrder};
use serde::{Deserialize, Serialize};
use spacewars_ai::c3::{C3Genome, EvolutionDraws, PARAMETER_LIMIT};
use std::{ops::Range, sync::Arc};

/// Generations without improvement before a plateau. Twice as many is stuck.
const STAGNATION_WINDOW: u32 = 5;
/// Generations over which mutation eases back after stagnation ends.
const RECOVERY_WINDOW: u32 = 3;
/// Generations between simultaneous ring migrations across islands.
/// Spaced far enough apart that island demes actually diverge before sharing leaders.
pub const MIGRATION_INTERVAL: u32 = 100;

/// Exponential moving average decay for mutation-arm credit updates.
const PORTFOLIO_ALPHA: f64 = 0.15;
/// Softmax temperature mapping arm credit EMA into child-slot shares.
const PORTFOLIO_TEMPERATURE: f64 = 0.12;
/// Minimum share reserved for every arm so neither fine tuning nor structured
/// escape arms are ever starved on any landscape shift.
pub const MIN_ARM_SHARE: f64 = 0.06;
/// Maximum share allowed for [`MutationArm::Micro`] during `Phase::Plateau`
/// so neutral surgical ties cannot crowd out basin escapes.
const PLATEAU_MICRO_CAP: f64 = 0.25;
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

/// Scored genomes by fitness under `order`, children first on ties, then in
/// scoring order. Genomes from `first_child` on are children.
pub(super) fn rank(fitness: &[Fitness], first_child: usize, order: FitnessOrder) -> Vec<usize> {
    let mut ranked: Vec<usize> = (0..fitness.len()).collect();
    ranked.sort_by(|&a, &b| {
        order
            .cmp(&fitness[b], &fitness[a])
            .then_with(|| (b >= first_child).cmp(&(a >= first_child)))
            .then(a.cmp(&b))
    });
    ranked
}

/// Rank a subset of candidate indices using the same ordering as [`rank`].
pub(super) fn rank_subset(
    candidates: &[usize],
    fitness: &[Fitness],
    first_child: usize,
    order: FitnessOrder,
) -> Vec<usize> {
    let mut ranked = candidates.to_vec();
    ranked.sort_by(|&a, &b| {
        order
            .cmp(&fitness[b], &fitness[a])
            .then_with(|| (b >= first_child).cmp(&(a >= first_child)))
            .then(a.cmp(&b))
    });
    ranked
}

/// The `count` genomes to keep from a ranking: the best, then a diversity
/// elite (the genome tied with the best whose weights are furthest from it),
/// then the rest in rank order.
pub(super) fn keep(
    ranked: &[usize],
    fitness: &[Fitness],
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
pub(super) fn keep_subset(
    candidates: &[usize],
    fitness: &[Fitness],
    genomes: &[Arc<C3Genome>],
    first_child: usize,
    count: usize,
    order: FitnessOrder,
) -> Vec<usize> {
    let ranked = rank_subset(candidates, fitness, first_child, order);
    keep(&ranked, fitness, genomes, count)
}

/// Simultaneous rotating ring migration across islands. Each island sends a
/// copy of its local leader (slot 0) to `(src + step) % islands`, replacing
/// the lowest-ranked non-leader, non-pinned-champion slot when distinct.
/// When `protect_dst` is set (the exploratory wild island during stagnation),
/// incoming migrants skip that island while it may still export its own leader.
/// Returns `true` if at least one migrant moved.
pub(super) fn migrate_ring(
    islands: &mut [Vec<(Arc<C3Genome>, Fitness)>],
    generation: u32,
    pinned_champion: &str,
    protect_dst: Option<usize>,
) -> bool {
    let count = islands.len();
    if count <= 1 || generation == 0 || !generation.is_multiple_of(MIGRATION_INTERVAL) {
        return false;
    }
    let step = 1 + (((generation / MIGRATION_INTERVAL) - 1) as usize % (count - 1));
    let migrants: Vec<Option<(Arc<C3Genome>, Fitness)>> =
        islands.iter().map(|isl| isl.first().cloned()).collect();
    let mut moved = false;
    for (src, migrant) in migrants.into_iter().enumerate() {
        let Some((genome, fit)) = migrant else {
            continue;
        };
        let dst = (src + step) % count;
        if protect_dst == Some(dst) {
            continue;
        }
        let target = &mut islands[dst];
        if target.len() < 2 || target.iter().any(|(g, _)| g.id() == genome.id()) {
            continue;
        }
        // Replace the weakest non-leader slot that is not the pinned validated champion.
        if let Some(replace_pos) = (1..target.len())
            .rev()
            .find(|&pos| target[pos].0.id() != pinned_champion)
        {
            target[replace_pos] = (genome, fit);
            moved = true;
        }
    }
    moved
}

/// The fittest of `size` draws with replacement, the first drawn on ties.
pub(super) fn tournament(
    fitness: &[Fitness],
    size: usize,
    draws: &mut EvolutionDraws,
    order: FitnessOrder,
) -> usize {
    let mut chosen = draws.index(fitness.len());
    for _ in 1..size {
        let next = draws.index(fitness.len());
        if order.gt(&fitness[next], &fitness[chosen]) {
            chosen = next;
        }
    }
    chosen
}

/// The middle sample, or the upper middle of an even number.
pub(super) fn median(samples: &[Fitness], order: FitnessOrder) -> Fitness {
    let mut sorted = samples.to_vec();
    sorted.sort_by(|a, b| order.cmp(a, b));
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
    /// Surgical single-layer step (~8 weights, small sigma, no weight decay) for
    /// incremental timing/retention edits on brittle multi-tier or deterministic
    /// policies without disturbing the rest of the network.
    Micro,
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
    pub const ALL: [Self; 8] = [
        Self::Micro,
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
            Self::Micro => 0,
            Self::Fine => 1,
            Self::Base => 2,
            Self::Explore => 3,
            Self::Layer => 4,
            Self::Head => 5,
            Self::Unit => 6,
            Self::Nes => 7,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Micro => "micro",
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
    /// Concentrates escape budget on structured arms (`Layer`, `Nes`, `Unit`,
    /// `Head`) while preserving a surgical `Micro` slice for brittle policies
    /// (and leaving ~9% adaptive slack for whichever arm starts surviving).
    pub const fn stuck_floor(self) -> f64 {
        match self {
            Self::Layer => 0.21,
            Self::Nes => 0.20,
            Self::Unit => 0.14,
            Self::Micro | Self::Head | Self::Explore => 0.08,
            Self::Fine | Self::Base => MIN_ARM_SHARE,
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
        - 1;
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
                MutationArm::Micro | MutationArm::Layer => MutationScope::SingleLayer,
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
        MutationArm::Micro => MutationSpec {
            arm,
            mutation: Mutation {
                perturbations: if baseline.perturbations == 0 {
                    0
                } else {
                    (baseline.perturbations / 25).clamp(1, 8)
                },
                resets: usize::from(baseline.perturbations == 0 && baseline.resets > 0),
                sigma: (baseline.sigma * 0.2).min(PARAMETER_LIMIT),
            },
            scope: MutationScope::SingleLayer,
        },
        MutationArm::Fine => MutationSpec {
            arm,
            mutation: Mutation {
                perturbations: if baseline.perturbations == 0 {
                    0
                } else {
                    (baseline.perturbations / 4).max(1)
                },
                resets: usize::from(baseline.perturbations == 0 && baseline.resets > 0),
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
            // Exact coupled counts: 133 params for a fast leaky unit, 212 for an MGU latch (mean 172.5).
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

    /// Phase-adjusted target shares. During `Phase::Plateau`, caps `Fine` and
    /// `Micro` so local noise cannot crowd out escapes; during `Phase::Stuck`,
    /// caps `Fine` and enforces per-arm stuck floors so structured escape arms
    /// (`Layer`, `Nes`, `Unit`, `Head`) and surgical `Micro` edits stay active.
    pub fn shares_for_phase(&self, phase: Phase) -> [f64; MutationArm::COUNT] {
        let mut s = self.shares();
        let caps: &[(usize, f64)] = match phase {
            Phase::Plateau => &[
                (MutationArm::Micro.index(), PLATEAU_MICRO_CAP),
                (MutationArm::Fine.index(), PLATEAU_FINE_CAP),
            ],
            Phase::Stuck => &[(MutationArm::Fine.index(), STUCK_FINE_CAP)],
            Phase::Normal | Phase::Recovery => &[],
        };
        if !caps.is_empty() {
            let mut capped = [false; MutationArm::COUNT];
            let mut excess = 0.0;
            for &(idx, cap) in caps {
                if s[idx] > cap {
                    excess += s[idx] - cap;
                    s[idx] = cap;
                    capped[idx] = true;
                }
            }
            // Redistribute excess across uncapped arms without pushing another
            // capped arm past its cap.
            while excess > 1e-12 {
                let mut free_sum = 0.0;
                let mut free_count = 0usize;
                for (i, &v) in s.iter().enumerate() {
                    if !capped[i] {
                        free_sum += v;
                        free_count += 1;
                    }
                }
                if free_count == 0 {
                    break;
                }
                let fallback = 1.0 / free_count as f64;
                for (i, v) in s.iter_mut().enumerate() {
                    if !capped[i] {
                        *v += excess
                            * if free_sum > 0.0 {
                                *v / free_sum
                            } else {
                                fallback
                            };
                    }
                }
                excess = 0.0;
                for &(idx, cap) in caps {
                    if !capped[idx] && s[idx] > cap {
                        excess += s[idx] - cap;
                        s[idx] = cap;
                        capped[idx] = true;
                    }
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
        let (mut pert, mut resets, mut sigma) = (0.0_f64, 0.0_f64, 0.0_f64);
        for (i, arm) in MutationArm::ALL.into_iter().enumerate() {
            let m = arm_spec(arm, baseline, phase).mutation;
            let pert_f = if arm == MutationArm::Unit && m.perturbations > 0 {
                unit_coupled_mean()
            } else {
                m.perturbations as f64
            };
            pert += shares[i] * pert_f;
            resets += shares[i] * m.resets as f64;
            sigma += shares[i] * f64::from(m.sigma);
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
/// mirrored probe pairs `(fitness_plus, fitness_minus, eps)` using `order`.
/// Exact ties cancel identically (`0.0`); returns a unit-RMS direction or
/// `None` when all pairs tie.
pub(super) fn rank_nes_gradient(
    pairs: &[(Fitness, Fitness, &[f32])],
    order: FitnessOrder,
) -> Option<Vec<f32>> {
    let m = pairs.len();
    if m == 0 {
        return None;
    }
    let dim = pairs[0].2.len();
    if dim == 0 || pairs.iter().any(|(_, _, eps)| eps.len() != dim) {
        return None;
    }
    let n = m * 2;
    let mut ranked: Vec<(Fitness, usize, bool)> = Vec::with_capacity(n);
    for (idx, (fp, fm, _)) in pairs.iter().enumerate() {
        ranked.push((*fp, idx, true));
        ranked.push((*fm, idx, false));
    }
    ranked.sort_by(|a, b| order.cmp(&a.0, &b.0));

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
    pub fn update(&mut self, robust: Option<Fitness>, order: FitnessOrder) {
        let was_recovery = self.phase() == Phase::Recovery;
        let was_stagnated = self.stagnation > 0;
        match robust.filter(|&fitness| self.best.is_none_or(|best| order.gt(&fitness, &best))) {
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
            review: None,
        }
    }

    #[test]
    fn children_win_ties_and_the_diversity_elite_is_the_furthest_tied_genome() {
        let genomes: Vec<_> = (0..5).map(|i| Arc::new(C3Genome::random(9, i))).collect();
        // Genomes 3 and 4 are children.
        let fitness = [7, 9, 9, 9, 3].map(gaps);
        let ranked = rank(&fitness, 3, FitnessOrder::plain());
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
    fn ring_migration_rotates_and_never_evicts_pinned_champion_or_local_leader() {
        let g: Vec<_> = (0..6).map(|i| Arc::new(C3Genome::random(17, i))).collect();
        let mut islands = vec![
            vec![(g[0].clone(), gaps(10)), (g[1].clone(), gaps(1))],
            vec![(g[2].clone(), gaps(9)), (g[3].clone(), gaps(2))],
            vec![(g[4].clone(), gaps(8)), (g[5].clone(), gaps(3))],
        ];
        // Off-schedule generation does not migrate.
        assert!(!migrate_ring(
            &mut islands,
            MIGRATION_INTERVAL - 1,
            g[3].id(),
            None
        ));
        // On schedule, g[3] is pinned champion in island 1 so island 1 skips replacement,
        // while islands 0 and 2 receive migrants into their slot 1.
        assert!(migrate_ring(
            &mut islands,
            MIGRATION_INTERVAL,
            g[3].id(),
            None
        ));
        assert_eq!(islands[0][0].0.id(), g[0].id());
        assert_eq!(islands[0][1].0.id(), g[4].id());
        assert_eq!(islands[1][0].0.id(), g[2].id());
        assert_eq!(islands[1][1].0.id(), g[3].id());
        assert_eq!(islands[2][0].0.id(), g[4].id());
        assert_eq!(islands[2][1].0.id(), g[2].id());
    }

    #[test]
    fn ring_migration_protects_wild_island_from_incoming_migrants_while_exporting() {
        let g: Vec<_> = (0..6).map(|i| Arc::new(C3Genome::random(23, i))).collect();
        let mut islands = vec![
            vec![(g[0].clone(), gaps(10)), (g[1].clone(), gaps(1))],
            vec![(g[2].clone(), gaps(9)), (g[3].clone(), gaps(2))],
            vec![(g[4].clone(), gaps(8)), (g[5].clone(), gaps(3))],
        ];
        // Island 2 is protected as the wild exploratory island: it must NOT receive
        // g[2] from island 1, while island 0 still receives island 2's exported g[4].
        assert!(migrate_ring(
            &mut islands,
            MIGRATION_INTERVAL,
            g[0].id(),
            Some(2)
        ));
        assert_eq!(islands[2][0].0.id(), g[4].id());
        assert_eq!(islands[2][1].0.id(), g[5].id());
        assert_eq!(islands[0][1].0.id(), g[4].id());
        assert_eq!(islands[1][1].0.id(), g[0].id());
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
                    arm: MutationArm::Micro,
                    children: 10,
                    beat_parent: 1,
                    survived: 2,
                    share: 0.125,
                },
                ArmStats {
                    arm: MutationArm::Fine,
                    children: 10,
                    beat_parent: 6,
                    survived: 9,
                    share: 0.125,
                },
                ArmStats {
                    arm: MutationArm::Base,
                    children: 10,
                    beat_parent: 2,
                    survived: 5,
                    share: 0.125,
                },
                ArmStats {
                    arm: MutationArm::Explore,
                    children: 10,
                    beat_parent: 0,
                    survived: 1,
                    share: 0.125,
                },
                ArmStats {
                    arm: MutationArm::Layer,
                    children: 10,
                    beat_parent: 2,
                    survived: 4,
                    share: 0.125,
                },
                ArmStats {
                    arm: MutationArm::Head,
                    children: 10,
                    beat_parent: 0,
                    survived: 1,
                    share: 0.125,
                },
                ArmStats {
                    arm: MutationArm::Unit,
                    children: 10,
                    beat_parent: 1,
                    survived: 2,
                    share: 0.125,
                },
                ArmStats {
                    arm: MutationArm::Nes,
                    children: 10,
                    beat_parent: 1,
                    survived: 2,
                    share: 0.125,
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
            assert!(island.contains(&MutationArm::Micro));
            assert!(island.contains(&MutationArm::Fine));
            assert!(island.contains(&MutationArm::Nes));
            assert!(island.contains(&MutationArm::Unit));
            assert!(island.contains(&MutationArm::Layer));
            assert!(island.contains(&MutationArm::Head));
        }
    }

    #[test]
    fn micro_arm_uses_surgical_single_layer_spec_and_scales_when_only_survivor_in_stuck() {
        let baseline = Mutation {
            perturbations: 200,
            resets: 1,
            sigma: 0.05,
        };
        let spec = arm_spec(MutationArm::Micro, baseline, Phase::Stuck);
        assert_eq!(spec.scope, MutationScope::SingleLayer);
        assert_eq!(spec.mutation.perturbations, 8);
        assert_eq!(spec.mutation.resets, 0);
        assert!((spec.mutation.sigma - 0.01).abs() < 1e-6);

        // When only `Micro` survives on a brittle landscape, Plateau keeps it
        // within PLATEAU_MICRO_CAP while Stuck lets it capture the adaptive slack
        // above its stuck floor without violating any escape arm's floor.
        let mut portfolio = MutationPortfolio::default();
        for _ in 0..25 {
            let stats = MutationArm::ALL.map(|arm| ArmStats {
                arm,
                children: 10,
                beat_parent: u32::from(arm == MutationArm::Micro),
                survived: if arm == MutationArm::Micro { 4 } else { 0 },
                share: 1.0 / MutationArm::COUNT as f32,
            });
            portfolio.observe(&stats, Some(MutationArm::Micro));
        }
        let plateau = portfolio.shares_for_phase(Phase::Plateau);
        assert!(
            plateau[MutationArm::Micro.index()] <= PLATEAU_MICRO_CAP + 1e-9,
            "{plateau:?}"
        );
        assert!((plateau.iter().sum::<f64>() - 1.0).abs() < 1e-9);

        let stuck = portfolio.shares_for_phase(Phase::Stuck);
        assert!(
            stuck[MutationArm::Micro.index()] > MutationArm::Micro.stuck_floor() + 0.05,
            "Micro should absorb stuck adaptive slack when it is the lone surviving arm: {stuck:?}"
        );
        for arm in MutationArm::ALL {
            assert!(
                stuck[arm.index()] >= arm.stuck_floor() - 1e-9,
                "{arm:?}: {stuck:?}"
            );
        }
        assert!((stuck.iter().sum::<f64>() - 1.0).abs() < 1e-9);

        // Reset-only baseline (`perturbations = 0, resets > 0`) must still yield
        // a surgical single-weight reset so `Micro` never breeds exact clones.
        let reset_only = Mutation {
            perturbations: 0,
            resets: 1,
            sigma: 0.05,
        };
        let micro_reset = arm_spec(MutationArm::Micro, reset_only, Phase::Normal);
        assert_eq!(micro_reset.mutation.perturbations, 0);
        assert_eq!(micro_reset.mutation.resets, 1);
        assert!((micro_reset.mutation.sigma - 0.01).abs() < 1e-6);

        // Cascading cap redistribution: capping `Micro` at 0.25 pushes `Fine`
        // above 0.30, so the second pass must cap `Fine` too and distribute the
        // remaining mass evenly across the six uncapped arms.
        let cascading = MutationPortfolio {
            ema: [0.60, 0.54, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        };
        let cascaded = cascading.shares_for_phase(Phase::Plateau);
        assert!(
            (cascaded[MutationArm::Micro.index()] - PLATEAU_MICRO_CAP).abs() < 1e-9,
            "{cascaded:?}"
        );
        assert!(
            (cascaded[MutationArm::Fine.index()] - PLATEAU_FINE_CAP).abs() < 1e-9,
            "{cascaded:?}"
        );
        for arm in &MutationArm::ALL[2..] {
            assert!(
                (cascaded[arm.index()] - 0.075).abs() < 1e-9,
                "{arm:?}: {cascaded:?}"
            );
        }
        assert!((cascaded.iter().sum::<f64>() - 1.0).abs() < 1e-9);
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
            tracker.update(fitness.map(gaps), FitnessOrder::plain());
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
        assert!(rank_nes_gradient(&[(gaps(5), gaps(5), &e0)], FitnessOrder::plain()).is_none());

        // Pair 0: plus beats minus strongly; Pair 1: minus beats plus; gradient aligns (+e0, -e1).
        let g = rank_nes_gradient(
            &[(gaps(10), gaps(1), &e0), (gaps(2), gaps(9), &e1)],
            FitnessOrder::plain(),
        )
        .expect("non-tied gradient");
        assert!(g[0] > 0.5 && g[1] < -0.5, "{g:?}");
        assert_eq!(g[2], 0.0);
        assert_eq!(g[3], 0.0);
        let rms = (g.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>() / 4.0).sqrt();
        assert!((rms - 1.0).abs() < 1e-6);

        // Swapping (plus, minus) negates the gradient identically.
        let g_flip = rank_nes_gradient(
            &[(gaps(1), gaps(10), &e0), (gaps(9), gaps(2), &e1)],
            FitnessOrder::plain(),
        )
        .unwrap();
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
}
