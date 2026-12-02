//! Arrival on the Clock's duck courses. Every policy uses the same visit and
//! DirtSim's duck score.
use crate::{evolution::EvolutionError, training_workers::EpisodePool};
use engine_common::{
    ClockDuckCoursePattern, ClockDuckOutcome,
    brain_controls::{BodyProfile, CreatureControls, CreatureDecision},
};
pub use scenario_clock::duck_training::{DuckCase, DuckControls};
use scenario_clock::duck_training::{DuckDriver, DuckEpisode, DuckProgress, VISIT_TICKS};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use spacewars_ai::{
    c3::{C3Genome, DECISION_TICKS},
    evolution_draws::EvolutionDraws,
};
use std::ops::Add;

/// Version 3 opens the exit on its timer, as the live Clock does.
pub const RECIPE: &str = "clock_duck_arrival_v3";
pub const SCORE: &str = "dirtsim_duck_clock_v1";
pub const PATTERNS: [ClockDuckCoursePattern; 4] = [
    ClockDuckCoursePattern::Platforms,
    ClockDuckCoursePattern::Terraces,
    ClockDuckCoursePattern::TwoJump,
    ClockDuckCoursePattern::Shortcut,
];

const TICKS_PER_SECOND: f64 = 60.;

/// The points of DirtSim's duck score (its DuckEvaluator) for one visit. A
/// visit that ends in a fall keeps survival² of each.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Score {
    /// Up to 500 for the share of the visit survived. An exit survives all of it.
    pub survival: f64,
    /// 500 per crossing per 100 seconds alive, counting the furthest point of
    /// the crossing under way.
    pub crossing: f64,
    /// 100 per gap cleared per 100 seconds alive.
    pub clear_rate: f64,
    /// Up to 100 for the share of gaps cleared, discounted while there have
    /// been few of them.
    pub competence: f64,
    /// Up to 100 for coming within 10 duck widths of the open exit.
    pub exit_proximity: f64,
    /// 150 for leaving by the exit.
    pub exit_completion: f64,
}

impl Score {
    pub fn of(progress: DuckProgress) -> Self {
        let exited = progress.outcome == Some(ClockDuckOutcome::Exited);
        let seconds = progress.tick as f64 / TICKS_PER_SECOND;
        let survival = if exited {
            1.
        } else {
            (progress.tick as f64 / VISIT_TICKS as f64).clamp(0., 1.)
        };
        let per_100_seconds = |total: f64| {
            if seconds > 0. {
                100. * total / seconds
            } else {
                0.
            }
        };
        let crossings = f64::from(progress.crossings) + f64::from(progress.crossing_milli) / 1000.;
        let opportunities = f64::from(progress.opportunities);
        let cleared = f64::from(progress.cleared.min(progress.opportunities));
        let competence = if progress.opportunities > 0 {
            cleared / opportunities * (1. - (-opportunities / 3.).exp())
        } else {
            0.
        };
        let proximity = if exited {
            1.
        } else {
            progress.exit_distance_milli.map_or(0., |milli| {
                ((10. - f64::from(milli) / 1000.) / 10.).clamp(0., 1.)
            })
        };
        let score = Self {
            survival: 500. * survival,
            crossing: 500. * per_100_seconds(crossings),
            clear_rate: 100. * per_100_seconds(cleared),
            competence: 100. * competence,
            exit_proximity: 100. * proximity,
            exit_completion: if exited { 150. } else { 0. },
        };
        if progress.outcome == Some(ClockDuckOutcome::Fell) {
            score.scaled(survival * survival)
        } else {
            score
        }
    }

    pub fn fitness(self) -> f64 {
        self.survival
            + self.crossing
            + self.clear_rate
            + self.competence
            + self.exit_proximity
            + self.exit_completion
    }

    /// The fitness, then its points for survival, crossings, gaps and the exit.
    pub fn terms(self) -> [f64; 5] {
        [
            self.fitness(),
            self.survival,
            self.crossing,
            self.clear_rate + self.competence,
            self.exit_proximity + self.exit_completion,
        ]
    }

    fn scaled(self, factor: f64) -> Self {
        Self {
            survival: self.survival * factor,
            crossing: self.crossing * factor,
            clear_rate: self.clear_rate * factor,
            competence: self.competence * factor,
            exit_proximity: self.exit_proximity * factor,
            exit_completion: self.exit_completion * factor,
        }
    }
}
impl Add for Score {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self {
            survival: self.survival + rhs.survival,
            crossing: self.crossing + rhs.crossing,
            clear_rate: self.clear_rate + rhs.clear_rate,
            competence: self.competence + rhs.competence,
            exit_proximity: self.exit_proximity + rhs.exit_proximity,
            exit_completion: self.exit_completion + rhs.exit_completion,
        }
    }
}

/// A genome's score on courses that it visits from both doors: the average
/// of its visits from each door, then the worse door, as DirtSim merges a
/// duck's runs from its two sides.
pub fn merged(pairs: impl IntoIterator<Item = [Score; 2]>) -> Score {
    let mut doors = [Score::default(); 2];
    let mut courses = 0;
    for pair in pairs {
        for (door, score) in doors.iter_mut().zip(pair) {
            *door = *door + score;
        }
        courses += 1;
    }
    let [left, right] = doors.map(|door| door.scaled(1. / f64::from(courses.max(1))));
    if right.fitness() < left.fitness() {
        right
    } else {
        left
    }
}

// The top two bits of a course seed name its set, so no training course can
// be a robust or qualification course, across run seeds and generations.
// Both doors share the same world.
const TRAINING: u64 = 0;
const ROBUST: u64 = 1;
const QUALIFICATION: u64 = 2;

fn case_seed(run: u64, generation: u64, index: usize, set: u64) -> u64 {
    let mut hash = Sha256::new();
    hash.update(b"spacewars.clock_duck_cases.v1\0");
    for term in [run, generation, index as u64, set] {
        hash.update(term.to_le_bytes());
    }
    (u64::from_le_bytes(hash.finalize()[..8].try_into().unwrap()) >> 2) | (set << 62)
}

/// One course entered from the left, then from the right.
fn mirrored(case: DuckCase) -> [DuckCase; 2] {
    [
        DuckCase {
            entrance_right: false,
            ..case
        },
        DuckCase {
            entrance_right: true,
            ..case
        },
    ]
}

/// A generation's training courses, each visited from both doors.
pub fn training_cases(
    seed: u64,
    generation: u64,
    mix: &[ClockDuckCoursePattern],
    count: usize,
) -> Result<Vec<[DuckCase; 2]>, EvolutionError> {
    courses(seed, generation, 0, mix, count, TRAINING)
}

/// Fresh courses for one sample of a generation's robust check.
pub fn robust_cases(
    seed: u64,
    generation: u64,
    sample: usize,
    mix: &[ClockDuckCoursePattern],
    count: usize,
) -> Result<Vec<[DuckCase; 2]>, EvolutionError> {
    courses(seed, generation, sample * count, mix, count, ROBUST)
}

fn courses(
    seed: u64,
    generation: u64,
    first: usize,
    mix: &[ClockDuckCoursePattern],
    count: usize,
    set: u64,
) -> Result<Vec<[DuckCase; 2]>, EvolutionError> {
    if count == 0
        || mix.is_empty()
        || mix.len() > PATTERNS.len()
        || mix.iter().enumerate().any(|(i, p)| mix[..i].contains(p))
    {
        return Err(EvolutionError(
            "Choose at least one training case and distinct course patterns".into(),
        ));
    }
    Ok((first..first + count)
        .map(|i| {
            let mut case = DuckCase::seeded(case_seed(seed, generation, i, set));
            case.pattern = mix[(case.seed % mix.len() as u64) as usize];
            mirrored(case)
        })
        .collect())
}

/// Courses that no run trains or checks on, for judging a genome afterward.
pub fn qualification_cases(
    seed: u64,
    count: usize,
    patterns: &[ClockDuckCoursePattern],
) -> Vec<[DuckCase; 2]> {
    if patterns.is_empty() {
        return Vec::new();
    }
    (0..)
        .map(|i| DuckCase::seeded(case_seed(seed, 0, i, QUALIFICATION)))
        .filter(|case| patterns.contains(&case.pattern))
        .take(count)
        .map(mirrored)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reference {
    Scripted,
    Random,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Visit {
    pub case: DuckCase,
    pub reference: Option<Reference>,
    pub progress: DuckProgress,
    pub score: Score,
    pub invalid_decisions: u32,
    pub decision_ticks: u32,
    /// Entry n applies before stepping tick n * decision_ticks.
    pub controls: Vec<DuckControls>,
}
impl Visit {
    pub fn control_at(&self, tick: u64) -> DuckControls {
        self.controls
            .get((tick / u64::from(self.decision_ticks)) as usize)
            .copied()
            .unwrap_or_default()
    }
    pub fn validate_replay(&self) -> Result<(), EvolutionError> {
        let terminal = self.progress.outcome.is_some()
            && (1..=scenario_clock::DUCK_TICKS).contains(&self.progress.tick);
        let expected = if self.reference == Some(Reference::Scripted) {
            0
        } else {
            self.progress.tick.div_ceil(u64::from(DECISION_TICKS)) as usize
        };
        if !terminal
            || self.decision_ticks != DECISION_TICKS
            || self.controls.len() != expected
            || self.score != Score::of(self.progress)
            || self
                .controls
                .iter()
                .any(|c| !(-1000..=1000).contains(&c.move_milli))
        {
            return Err(EvolutionError("Invalid Clock duck replay".into()));
        }
        Ok(())
    }
    pub fn driver(&self) -> DuckDriver {
        if self.reference == Some(Reference::Scripted) {
            DuckDriver::Scripted
        } else {
            DuckDriver::External
        }
    }
}

pub fn run_model(case: DuckCase, model: &C3Genome, capture: bool) -> Result<Visit, EvolutionError> {
    let body = BodyProfile::duck();
    model.binding().bind(&body).map_err(EvolutionError)?;
    let episode =
        DuckEpisode::new(case, DuckDriver::External).map_err(|e| EvolutionError(e.into()))?;
    let sensor = episode.sensor().map_err(|e| EvolutionError(e.into()))?;
    run(episode, case, None, capture, |episode| {
        let observation = episode
            .observation(&sensor)
            .map_err(|e| EvolutionError(e.into()))?;
        let output = model
            .infer(&observation)
            .map_err(|e| EvolutionError(e.to_string()))?;
        Ok(CreatureControls::decode(&output, &body))
    })
}

pub fn run_reference(
    case: DuckCase,
    policy: Reference,
    capture: bool,
) -> Result<Visit, EvolutionError> {
    let driver = match policy {
        Reference::Scripted => DuckDriver::Scripted,
        Reference::Random => DuckDriver::External,
    };
    let episode = DuckEpisode::new(case, driver).map_err(|e| EvolutionError(e.into()))?;
    let mut draws = EvolutionDraws::new(
        case.seed,
        0,
        usize::from(case.entrance_right),
        b"clock_duck_random_controls_v1",
    );
    run(episode, case, Some(policy), capture, |_| {
        let output: [f32; 4] = std::array::from_fn(|_| draws.signed());
        Ok(CreatureControls::decode(&output, &BodyProfile::duck()))
    })
}

fn run(
    mut episode: DuckEpisode,
    case: DuckCase,
    reference: Option<Reference>,
    capture: bool,
    mut decide: impl FnMut(&DuckEpisode) -> Result<CreatureDecision, EvolutionError>,
) -> Result<Visit, EvolutionError> {
    let mut controls = DuckControls::default();
    let mut trace = Vec::new();
    let mut invalid_decisions = 0;
    let progress = loop {
        if episode
            .progress()
            .tick
            .is_multiple_of(u64::from(DECISION_TICKS))
            && reference != Some(Reference::Scripted)
        {
            if episode.controls_active() {
                let decision = decide(&episode)?;
                controls = decision.controls;
                invalid_decisions += u32::from(decision.invalid);
            }
            if capture {
                trace.push(controls);
            }
        }
        let progress = episode.step(controls);
        if progress.outcome.is_some() {
            break progress;
        }
    };
    Ok(Visit {
        case,
        reference,
        progress,
        score: Score::of(progress),
        invalid_decisions,
        decision_ticks: DECISION_TICKS,
        controls: trace,
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SuiteResult {
    pub episodes: usize,
    pub exits: usize,
    pub falls: usize,
    pub both_doors_exited: usize,
    /// Each door's average, then the worse door.
    pub score: Score,
    /// Each course's visits from the left and right doors.
    pub pairs: Vec<[Visit; 2]>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeldOutReport {
    pub recipe: String,
    pub scoring: String,
    pub decision_ticks: u32,
    pub pattern: Option<ClockDuckCoursePattern>,
    pub seed: u64,
    pub genome: String,
    pub candidate: SuiteResult,
    pub scripted: SuiteResult,
    pub random: SuiteResult,
}

fn suite(
    cases: &[[DuckCase; 2]],
    pool: Option<&EpisodePool>,
    evaluate: impl Fn(DuckCase) -> Result<Visit, EvolutionError> + Sync,
) -> Result<SuiteResult, EvolutionError> {
    let cases: Vec<_> = cases.iter().flatten().copied().collect();
    let visits: Vec<_> = match pool {
        Some(pool) => pool.map(&cases, |case| evaluate(*case)),
        None => cases.into_iter().map(evaluate).collect(),
    };
    let mut visits = visits.into_iter();
    let mut pairs = Vec::new();
    while let Some(left) = visits.next() {
        pairs.push([left?, visits.next().expect("paired cases")?]);
    }
    let ended = |outcome| {
        pairs
            .iter()
            .flatten()
            .filter(|v| v.progress.outcome == Some(outcome))
            .count()
    };
    Ok(SuiteResult {
        episodes: pairs.len() * 2,
        exits: ended(ClockDuckOutcome::Exited),
        falls: ended(ClockDuckOutcome::Fell),
        both_doors_exited: pairs
            .iter()
            .filter(|pair| {
                pair.iter()
                    .all(|v| v.progress.outcome == Some(ClockDuckOutcome::Exited))
            })
            .count(),
        score: merged(pairs.iter().map(|pair| pair.each_ref().map(|v| v.score))),
        pairs,
    })
}

/// Scores a genome, the scripted duck and random play on qualification courses.
pub fn evaluate_held_out(
    model: &C3Genome,
    seed: u64,
    count: usize,
    pattern: Option<ClockDuckCoursePattern>,
    pool: Option<&EpisodePool>,
) -> Result<HeldOutReport, EvolutionError> {
    if !(1..=256).contains(&count) {
        return Err(EvolutionError(
            "Held-out case count must be 1–256 mirrored pairs".into(),
        ));
    }
    let patterns = pattern.map_or(PATTERNS.to_vec(), |p| vec![p]);
    let cases = qualification_cases(seed, count, &patterns);
    Ok(HeldOutReport {
        recipe: RECIPE.into(),
        scoring: SCORE.into(),
        decision_ticks: DECISION_TICKS,
        pattern,
        seed,
        genome: model.id().into(),
        candidate: suite(&cases, pool, |case| run_model(case, model, false))?,
        scripted: suite(&cases, pool, |case| {
            run_reference(case, Reference::Scripted, false)
        })?,
        random: suite(&cases, pool, |case| {
            run_reference(case, Reference::Random, false)
        })?,
    })
}

#[cfg(test)]
mod tests;
