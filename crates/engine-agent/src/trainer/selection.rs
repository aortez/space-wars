//! DirtSim's evolution rules (its Evolution, TrainingPhaseTracker and
//! AdaptiveMutation): ranking, the kept genomes, tournaments and the training
//! phase that sets each child's mutation in an adaptive run. Fitness compares
//! term by term, so a tie is exact and DirtSim's epsilons have no use here.
use crate::duck_recipe::Fitness;
use serde::{Deserialize, Serialize};
use spacewars_ai::c3::{C3Genome, EvolutionDraws};
use std::sync::Arc;

/// Generations without improvement before a plateau. Twice as many is stuck.
const STAGNATION_WINDOW: u32 = 5;
/// Generations over which mutation eases back after stagnation ends.
const RECOVERY_WINDOW: u32 = 3;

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

/// The `count` genomes to keep from a ranking: the best, then a diversity
/// elite, the genome tied with the best whose weights are furthest from it,
/// then the rest in rank order.
pub(super) fn keep(
    ranked: &[usize],
    fitness: &[Fitness],
    genomes: &[Arc<C3Genome>],
    count: usize,
) -> Vec<usize> {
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
    /// Distinct weights that get N(0, sigma) added, spread over every layer.
    pub perturbations: usize,
    /// Weights redrawn from N(0, 2 sigma).
    pub resets: usize,
    pub sigma: f32,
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

    /// The mutation that breeds the next children: the baseline, raised on a
    /// plateau and more when stuck, and easing back from `previous`, the last
    /// generation's, during recovery.
    pub fn mutation(&self, baseline: Mutation, previous: Mutation) -> Mutation {
        let raised = |budget: usize, scale: f64, increase: usize| {
            budget
                .max((budget as f64 * scale).round() as usize)
                .max(budget + increase)
        };
        let sigma = |scale: f64, increase: f64| {
            let baseline = f64::from(baseline.sigma);
            baseline.max(baseline * scale).max(baseline + increase) as f32
        };
        let factor = (self.recovery.saturating_sub(1) as f64 / f64::from(RECOVERY_WINDOW)).min(1.);
        let eased = |baseline: usize, previous: usize| {
            if previous <= baseline {
                baseline
            } else {
                (baseline as f64 + (previous - baseline) as f64 * factor).round() as usize
            }
        };
        match self.phase() {
            Phase::Normal => baseline,
            Phase::Plateau => Mutation {
                perturbations: raised(baseline.perturbations, 1.5, 50),
                resets: raised(baseline.resets, 2., 1),
                sigma: sigma(1.25, 0.01),
            },
            Phase::Stuck => Mutation {
                perturbations: raised(baseline.perturbations, 2.5, 150),
                resets: raised(baseline.resets, 4., 2),
                sigma: sigma(1.6, 0.02),
            },
            Phase::Recovery => Mutation {
                perturbations: eased(baseline.perturbations, previous.perturbations),
                resets: eased(baseline.resets, previous.resets),
                sigma: if previous.sigma <= baseline.sigma {
                    baseline.sigma
                } else {
                    (f64::from(baseline.sigma)
                        + f64::from(previous.sigma - baseline.sigma) * factor)
                        as f32
                },
            },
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
    fn stagnation_raises_mutation_and_recovery_eases_it_back() {
        let baseline = Mutation {
            perturbations: 200,
            resets: 1,
            sigma: 0.05,
        };
        let mut tracker = PhaseTracker::default();
        let mut previous = baseline;
        let mut phases = Vec::new();
        let robust = [Some(10), None, Some(10)]
            .into_iter()
            .chain([None; 8])
            .chain([Some(20), Some(30), Some(40), Some(50)]);
        for fitness in robust {
            tracker.update(fitness.map(gaps));
            previous = tracker.mutation(baseline, previous);
            phases.push((tracker.phase(), previous.perturbations, previous.resets));
        }
        use Phase::*;
        assert_eq!(
            phases,
            [
                (Normal, 200, 1),
                (Normal, 200, 1),
                // An equal fitness is not an improvement.
                (Normal, 200, 1),
                (Normal, 200, 1),
                (Normal, 200, 1),
                (Plateau, 300, 2),
                (Plateau, 300, 2),
                (Plateau, 300, 2),
                (Plateau, 300, 2),
                (Plateau, 300, 2),
                (Stuck, 500, 4),
                // Each recovering generation eases from the one before.
                (Recovery, 400, 3),
                (Recovery, 267, 2),
                (Recovery, 200, 1),
                (Normal, 200, 1),
            ]
        );
        let stuck = PhaseTracker {
            stagnation: 2,
            ..Default::default()
        };
        assert!((stuck.mutation(baseline, baseline).sigma - 0.08).abs() < 1e-7);
    }
}
