//! Evolution selection, island demes, adaptive mutation portfolio, and phase
//! tracking. Fitness compares term by term, so ties are exact.
use crate::duck_recipe::Fitness;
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
/// Minimum share reserved for every arm so neither fine tuning nor heavy
/// exploration is ever starved on any landscape shift.
pub const MIN_ARM_SHARE: f64 = 0.08;
/// Maximum share allowed for [`MutationArm::Fine`] during `Phase::Plateau`
/// so local-optimum noise cannot starve basin escapes.
const PLATEAU_FINE_CAP: f64 = 0.35;
/// Maximum share allowed for [`MutationArm::Fine`] during `Phase::Stuck`.
const STUCK_FINE_CAP: f64 = 0.15;
/// Minimum share guaranteed to each escape arm (`Explore`, `Layer`, `Head`)
/// during `Phase::Stuck`.
const STUCK_ESCAPE_FLOOR: f64 = 0.16;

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

/// Scored genomes by fitness, children first on ties, then in scoring order.
/// Genomes from `first_child` on are children.
pub(super) fn rank(fitness: &[Fitness], first_child: usize) -> Vec<usize> {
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
pub(super) fn rank_subset(
    candidates: &[usize],
    fitness: &[Fitness],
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
) -> Vec<usize> {
    let ranked = rank_subset(candidates, fitness, first_child);
    keep(&ranked, fitness, genomes, count)
}

/// Simultaneous rotating ring migration across islands. Each island sends a
/// copy of its local leader (slot 0) to `(src + step) % islands`, replacing
/// the lowest-ranked non-leader, non-pinned-champion slot when distinct.
/// Returns `true` if at least one migrant moved.
pub(super) fn migrate_ring(
    islands: &mut [Vec<(Arc<C3Genome>, Fitness)>],
    generation: u32,
    pinned_champion: &str,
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
pub(super) fn tournament(fitness: &[Fitness], size: usize, draws: &mut EvolutionDraws) -> usize {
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
    /// Heavy whole-network step with extra resets for basin escapes.
    Explore,
    /// Focused mutation inside a single uniformly chosen logical layer.
    Layer,
    /// Surgical mutation of a single `actor` output row (`Move`/`Jump`/`Run`/`Dive`)
    /// to flip saturated discrete heads without perturbing vision or memory.
    Head,
}

impl MutationArm {
    pub const ALL: [Self; 5] = [
        Self::Fine,
        Self::Base,
        Self::Explore,
        Self::Layer,
        Self::Head,
    ];

    pub const fn index(self) -> usize {
        match self {
            Self::Fine => 0,
            Self::Base => 1,
            Self::Explore => 2,
            Self::Layer => 3,
            Self::Head => 4,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Fine => "fine",
            Self::Base => "base",
            Self::Explore => "explore",
            Self::Layer => "layer",
            Self::Head => "head",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MutationScope {
    AllLayers,
    SingleLayer,
    ActorRow,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct MutationSpec {
    pub arm: MutationArm,
    pub mutation: Mutation,
    pub scope: MutationScope,
}

/// Concrete mutation parameters for `arm` derived relative to the configured
/// `baseline` and current stagnation `phase`.
pub(super) fn arm_spec(arm: MutationArm, baseline: Mutation, phase: Phase) -> MutationSpec {
    if baseline.perturbations == 0 && baseline.resets == 0 && baseline.sigma == 0.0 {
        return MutationSpec {
            arm,
            mutation: baseline,
            scope: match arm {
                MutationArm::Layer => MutationScope::SingleLayer,
                MutationArm::Head => MutationScope::ActorRow,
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
                perturbations: scale_budget(baseline.perturbations, 2.5, 150),
                resets: if baseline.resets == 0 && baseline.perturbations == 0 {
                    0
                } else {
                    baseline
                        .resets
                        .max(baseline.resets * 4)
                        .max(baseline.resets + 2)
                },
                sigma: scale_sigma(baseline.sigma, 1.6, 0.02),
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
    ema: [f64; 5],
}

impl Default for MutationPortfolio {
    fn default() -> Self {
        Self { ema: [0.20; 5] }
    }
}

impl MutationPortfolio {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Raw EMA-driven target child share for each [`MutationArm::ALL`], summing
    /// to `1.0` with every arm guaranteed at least [`MIN_ARM_SHARE`].
    pub fn shares(&self) -> [f64; 5] {
        let max_ema = self.ema.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let exps: [f64; 5] =
            std::array::from_fn(|i| ((self.ema[i] - max_ema) / PORTFOLIO_TEMPERATURE).exp());
        let sum: f64 = exps.iter().sum();
        let adaptive_pool = 1.0 - 5.0 * MIN_ARM_SHARE;
        std::array::from_fn(|i| {
            let prob = if sum > 0.0 { exps[i] / sum } else { 0.20 };
            MIN_ARM_SHARE + adaptive_pool * prob
        })
    }

    /// Phase-adjusted target shares. During `Phase::Plateau` and `Phase::Stuck`,
    /// caps `Fine` so safe local-optimum noise cannot starve `Explore`, `Layer`,
    /// and `Head` escape arms.
    pub fn shares_for_phase(&self, phase: Phase) -> [f64; 5] {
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
            for (i, v) in s.iter_mut().enumerate() {
                if i != fine_idx {
                    *v += excess
                        * if other_sum > 0.0 {
                            *v / other_sum
                        } else {
                            0.25
                        };
                }
            }
        }
        if phase == Phase::Stuck {
            let escape_idxs = [
                MutationArm::Explore.index(),
                MutationArm::Layer.index(),
                MutationArm::Head.index(),
            ];
            let mut deficit = 0.0;
            for idx in escape_idxs {
                if s[idx] < STUCK_ESCAPE_FLOOR {
                    deficit += STUCK_ESCAPE_FLOOR - s[idx];
                    s[idx] = STUCK_ESCAPE_FLOOR;
                }
            }
            if deficit > 0.0 {
                let donors = [MutationArm::Fine.index(), MutationArm::Base.index()];
                let available: f64 = donors
                    .iter()
                    .map(|&i| (s[i] - MIN_ARM_SHARE).max(0.0))
                    .sum();
                if available > 0.0 {
                    let take_ratio = (deficit / available).min(1.0);
                    for i in donors {
                        let slack = (s[i] - MIN_ARM_SHARE).max(0.0);
                        s[i] -= slack * take_ratio;
                    }
                }
                let total: f64 = s.iter().sum();
                if total > 0.0 {
                    for v in &mut s {
                        *v /= total;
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
        let mut counts = [0usize; 5];
        let mut remainders = [(0.0_f64, 0usize); 5];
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
        let mut placed = [0usize; 5];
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
    pub fn observe(&mut self, arm_stats: &[ArmStats; 5], leader_arm: Option<MutationArm>) {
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
            pert += shares[i] * m.perturbations as f64;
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
            g[3].id()
        ));
        // On schedule, g[3] is pinned champion in island 1 so island 1 skips replacement,
        // while islands 0 and 2 receive migrants into their slot 1.
        assert!(migrate_ring(&mut islands, MIGRATION_INTERVAL, g[3].id()));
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
        assert!(initial.iter().all(|&s| (s - 0.20).abs() < 1e-9));

        // Feed 20 generations where `Fine` consistently beats parents and survives,
        // while `Explore` fails to beat parents.
        for _ in 0..20 {
            let stats = [
                ArmStats {
                    arm: MutationArm::Fine,
                    children: 10,
                    beat_parent: 6,
                    survived: 9,
                    share: 0.20,
                },
                ArmStats {
                    arm: MutationArm::Base,
                    children: 10,
                    beat_parent: 2,
                    survived: 5,
                    share: 0.20,
                },
                ArmStats {
                    arm: MutationArm::Explore,
                    children: 10,
                    beat_parent: 0,
                    survived: 1,
                    share: 0.20,
                },
                ArmStats {
                    arm: MutationArm::Layer,
                    children: 10,
                    beat_parent: 2,
                    survived: 4,
                    share: 0.20,
                },
                ArmStats {
                    arm: MutationArm::Head,
                    children: 10,
                    beat_parent: 0,
                    survived: 1,
                    share: 0.20,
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

        // When Stuck, `Fine` is capped and escape arms (`Explore`, `Layer`, `Head`) are protected.
        let stuck = portfolio.shares_for_phase(Phase::Stuck);
        assert!(
            stuck[MutationArm::Fine.index()] <= STUCK_FINE_CAP + 1e-9,
            "{stuck:?}"
        );
        for escape in [MutationArm::Explore, MutationArm::Layer, MutationArm::Head] {
            assert!(
                stuck[escape.index()] >= STUCK_ESCAPE_FLOOR - 1e-9,
                "{escape:?}: {stuck:?}"
            );
        }
        assert!((stuck.iter().sum::<f64>() - 1.0).abs() < 1e-9);

        // Interleaved assignment spreads every active arm across all 5 islands of 10.
        let plan = portfolio.assign_children(50, Phase::Stuck);
        assert_eq!(plan.len(), 50);
        for island in plan.chunks_exact(10) {
            assert!(island.contains(&MutationArm::Fine));
            assert!(island.contains(&MutationArm::Explore));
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
        assert_eq!(explore.perturbations, 500);
        assert!((explore.sigma - 0.08).abs() < 1e-6);
        assert!(
            layer_stuck.perturbations > layer_normal.perturbations
                && layer_stuck.sigma > layer_normal.sigma
        );
    }
}
