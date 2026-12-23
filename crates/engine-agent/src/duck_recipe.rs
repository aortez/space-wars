//! Arrival on the Clock's duck courses. Every policy uses the same visit and
//! score.
use crate::{
    creature_task::{self, CreatureCase, CreatureEpisode, EpisodeDriver},
    evolution::EvolutionError,
    training_workers::EpisodePool,
};
use engine_common::{
    ClockDuckCoursePattern, ClockDuckOutcome, CoursePattern, CreatureTask,
    brain_controls::{CreatureControls, CreatureDecision},
};
pub use scenario_clock::duck_swim::{
    BANK_EXIT_VISIT_TICKS, DuckSwimCase, DuckSwimEpisode, DuckSwimKind, DuckSwimPairFitness,
    DuckSwimProgress, DuckSwimScore, SWIM_VISIT_TICKS,
};
pub use scenario_clock::duck_training::{DuckCase, DuckControls};
use scenario_clock::duck_training::{DuckDriver, DuckProgress, VISIT_TICKS};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use spacewars_ai::{
    c3::{C3Genome, C3State, DECISION_TICKS},
    evolution_draws::EvolutionDraws,
};
use std::{cmp::Ordering, ops::Add};

/// Version 5 moves a brain's duck by a push against drag and the floor's
/// friction. A full push still settles at the gait's speed, a weak one does
/// not move the duck, and it steers slowly in the air. Version 6 opens a
/// brain's exit when its duck has been to the far wall and back, and no
/// longer on a timer. Version 7 weakens the floor's friction from a quarter of
/// the drag at run speed to a tenth. Version 8 counts nothing after the third
/// crossing, which ends by the open exit, so another lap before leaving no
/// longer scores. Version 9 ranks a sooner exit higher. Version 10 counts only
/// gaps cleared on the crossing under way in `Score::gaps`, so course layouts
/// with more surfaces do not outrank faster exits. Version 11 adds 2D
/// multi-tier portal courses with geodesic progress and progressive curriculum
/// tiers (zeroing `crossings` on all exited visits so mixed-tier waypoint counts
/// and mixed 1D/2D course draws never ratchet promotion ahead of speed).
/// Version 12 requires genuine forward geodesic motion before crediting 2D
/// `gap_reached` and makes Tier 0 `steps` a round-trip (`entrance -> elevated
/// waypoint ahead -> exit back toward entrance`) so one-way ducks cannot exit
/// or collect free worse-door milestones without reading the goal. Version 13
/// adds variable jump height via early jump release cut (`JUMP_CUT_VELOCITY_SCALE`).
/// Version 14 keeps all 16 MGU gate biases inside sigmoid's active slope
/// (`[-0.5, -3.8]`), focuses Tier 2 `forks` on 2-story wall-vs-pit branching,
/// stratifies multi-slot curriculum review (`tier - 1` guaranteed), and
/// unblocks graduation exams from stale champion tiebreakers. Version 15 adds
/// short-hop arcs to the 2D reachability graph and scripted duck (`cut_time`
/// early jump release), lowers the overhead bridge on pit-branch `forks`
/// (`3.9–4.4r` clearance) so controlled short hops clear cleanly where full
/// jumps bonk, and tightens `parkour-2d` mid-tier island landings. Version 16
/// unifies organism energy across running, jumping, and ledge hanging
/// (`energy_fraction` in `CreatureBody`, break-even walking, sprint/ledge
/// drain, jump takeoff + ascent-hold cost with soft low-energy velocity
/// fatigue, shared identically by human players, scripted duck, and brains).
/// Version 17 adds gentle energy recovery while walking at full pace
/// (`+0.15/s`, linearly tapering from `+0.50/s` standing) so walking between
/// obstacles recharges burst-sprints and jumps while keeping exhausted
/// held-sprinting at `0` until Run is released.
/// Version 18 adds strict Transformice-style wall-jumping (`Away + Jump` on
/// live vertical wall contact or from a ledge hang, spending `0.17` takeoff +
/// `0.19/s` ascent hold with a hard `0.08` energy floor so climbs stay bounded)
/// and downward wall-slide damping while pushing into a vertical wall.
pub const RECIPE: &str = "clock_duck_arrival_v18";
pub const SCORE: &str = "exits_crossings_gaps_gap_reached_progress_ticks_v5";
pub const PATTERNS: [ClockDuckCoursePattern; ClockDuckCoursePattern::ALL.len()] =
    ClockDuckCoursePattern::ALL;

/// A visit's score, compared term by term in field order. The first four
/// terms count what the duck achieved, and the last two measure how far it got
/// toward the next and how long it lived. A visit counts no crossings, gaps or
/// progress after its third crossing, which ends by the open exit. Progress,
/// including the part of a crossing under way, comes before survival. Every
/// gap on a course is there from the first tick, and if a duck that walks
/// toward the goal and falls ranked below one that stands still, standing
/// still would win. A fall only ends the visit: the duck keeps what it earned and loses
/// the time it had left. DirtSim can multiply a dead duck's points by the
/// square of the share of the visit it lived, because its floor starts empty
/// and any obstacles arrive one at a time.
///
/// An exit also counts the ticks the duck had left, so of two ducks that do
/// equally well the faster ranks higher, and a perfect visit is not the top
/// score. Gaps on completed crossings already count in `crossings`, so `gaps`
/// tracks only the crossing under way and is zero on an exited visit; otherwise
/// a course set that happened to draw more surfaces would outrank a faster exit
/// across generations and lock promotion onto high-gap draws. A champion keeps
/// the median score of its promotion check, as in
/// DirtSim; if a perfect visit were the top, a duck that played its check
/// perfectly by luck could never be replaced. DirtSim's score has no top
/// either, because a faster duck earns more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Score {
    pub exits: u32,
    /// Arrivals at the wall opposite the one last touched, at most three.
    pub crossings: u32,
    /// Gaps cleared on the crossing under way. Zero when a crossing finishes
    /// and on an exited visit.
    pub gaps: u32,
    /// 1 once the crossing under way has brought the duck to the edge of the
    /// gap ahead.
    pub gap_reached: u32,
    /// The furthest point of the crossing under way, in thousandths of the
    /// way across.
    pub progress: u32,
    /// Ticks alive. Only a fall cuts them short. An exit counts the whole
    /// visit and the ticks it had left, so a sooner exit ranks higher.
    pub ticks: u64,
}

impl Score {
    pub fn of(progress: DuckProgress) -> Self {
        Self::of_with_visit_ticks(progress, VISIT_TICKS)
    }

    pub fn of_for_case(progress: DuckProgress, case: CreatureCase) -> Self {
        Self::of_with_visit_ticks(progress, case.max_visit_ticks())
    }

    pub fn of_with_visit_ticks(progress: DuckProgress, visit_ticks: u64) -> Self {
        let exited = progress.outcome == Some(ClockDuckOutcome::Exited);
        Self {
            exits: u32::from(exited),
            crossings: if exited { 0 } else { progress.crossings },
            gaps: if exited { 0 } else { progress.crossing_cleared },
            gap_reached: if exited {
                0
            } else {
                u32::from(progress.gap_reached)
            },
            progress: if exited { 0 } else { progress.crossing_milli },
            ticks: if exited {
                visit_ticks + visit_ticks.saturating_sub(progress.tick)
            } else {
                progress.tick
            },
        }
    }

    /// The terms in order, for reports and plots.
    pub fn terms(self) -> [f64; 6] {
        [
            f64::from(self.exits),
            f64::from(self.crossings),
            f64::from(self.gaps),
            f64::from(self.gap_reached),
            f64::from(self.progress),
            self.ticks as f64,
        ]
    }

    /// What the visit achieved.
    fn milestones(self) -> [u32; 4] {
        [self.exits, self.crossings, self.gaps, self.gap_reached]
    }

    /// How far the duck got toward its next milestone, and how long it lived.
    fn measures(self) -> (u32, u64) {
        (self.progress, self.ticks)
    }
}
impl Add for Score {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self {
            exits: self.exits + rhs.exits,
            crossings: self.crossings + rhs.crossings,
            gaps: self.gaps + rhs.gaps,
            gap_reached: self.gap_reached + rhs.gap_reached,
            progress: self.progress + rhs.progress,
            ticks: self.ticks + rhs.ticks,
        }
    }
}

/// A genome's fitness on courses that it visits from both doors, from each
/// door's total. The worse door's milestones decide, as DirtSim keeps the
/// worse of a duck's two sides. The better door's milestones come next, and
/// then each door's measures. The two doors meet their gaps from opposite
/// sides, and a duck learns to clear them from one door first. If the worse
/// door's progress came before the better door's milestones, a duck that
/// clears a gap from one door would lose to one that clears none and walks a
/// little further from the other, and a jump would survive only by chance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fitness {
    /// The door whose total ranks lower, term by term.
    pub worse: Score,
    pub better: Score,
}

impl Ord for Fitness {
    fn cmp(&self, other: &Self) -> Ordering {
        let key = |f: &Self| {
            (
                f.worse.milestones(),
                f.better.milestones(),
                f.worse.measures(),
                f.better.measures(),
            )
        };
        key(self).cmp(&key(other))
    }
}

impl PartialOrd for Fitness {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// How mirrored left-door and right-door scores across a course batch are
/// combined into [`Fitness`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MirrorAggregation {
    /// Sum all left-door visits and all right-door visits separately across
    /// the batch, then take `(left.min(right), left.max(right))`.
    #[default]
    ByDoor,
    /// Sum `[a.min(b), a.max(b)]` per mirrored course pair so solving a course
    /// from only one orientation cannot cancel an opposite-orientation failure
    /// on another course.
    PerPair,
}

/// Totals each door's visits. Each pair is one course, left door first.
pub fn merged(pairs: impl IntoIterator<Item = [Score; 2]>) -> Fitness {
    let [left, right] = pairs
        .into_iter()
        .fold([Score::default(); 2], |[left, right], [a, b]| {
            [left + a, right + b]
        });
    Fitness {
        worse: left.min(right),
        better: left.max(right),
    }
}

/// Totals the worse and better direction of each individual mirrored course pair.
/// Under this rule, `worse.exits` counts courses solved from both entrances and
/// `better.exits` counts courses solved from at least one entrance.
pub fn merged_per_pair(pairs: impl IntoIterator<Item = [Score; 2]>) -> Fitness {
    let [worse, better] = pairs
        .into_iter()
        .fold([Score::default(); 2], |[worse, better], [a, b]| {
            [worse + a.min(b), better + a.max(b)]
        });
    Fitness { worse, better }
}

/// Combines mirrored course pairs using the requested aggregation rule.
pub fn merged_with(
    pairs: impl IntoIterator<Item = [Score; 2]>,
    mode: MirrorAggregation,
) -> Fitness {
    match mode {
        MirrorAggregation::ByDoor => merged(pairs),
        MirrorAggregation::PerPair => merged_per_pair(pairs),
    }
}

// The top two bits of a course seed name its set, so no training course can
// be a robust or qualification course, across run seeds and generations.
// Both doors share the same world.
const TRAINING: u64 = 0;
const ROBUST: u64 = 1;
const QUALIFICATION: u64 = 2;
/// High index offset inside the `ROBUST` seed stream so primary-tier graduation
/// exams never overlap with normal `ROBUST_SAMPLES` sets.
const GRADUATION_CASE_OFFSET: usize = 1_000_000;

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

/// Curriculum training courses at 2D tier `tier` (0..=5). For `tier > 0` and
/// `count >= 2`, mixes ~75% courses at `tier` with ~25% deterministic review
/// courses drawn from earlier tiers `0..tier` so foundational skills stay sharp.
pub fn curriculum_training_cases(
    seed: u64,
    generation: u64,
    tier: u8,
    count: usize,
) -> Result<Vec<[DuckCase; 2]>, EvolutionError> {
    curriculum_courses(seed, generation, 0, tier, count, TRAINING)
}

/// Fresh curriculum courses for one sample of a generation's robust check.
pub fn curriculum_robust_cases(
    seed: u64,
    generation: u64,
    sample: usize,
    tier: u8,
    count: usize,
) -> Result<Vec<[DuckCase; 2]>, EvolutionError> {
    curriculum_courses(seed, generation, sample * count, tier, count, ROBUST)
}

/// Pure primary-tier courses for a 2D curriculum graduation exam (zero easier
/// review courses) drawn from an independent offset in the `ROBUST` stream.
pub fn curriculum_graduation_cases(
    seed: u64,
    generation: u64,
    tier: u8,
    count: usize,
) -> Result<Vec<[DuckCase; 2]>, EvolutionError> {
    if count == 0 {
        return Err(EvolutionError("Choose at least one graduation case".into()));
    }
    let tier = tier.min((ClockDuckCoursePattern::CURRICULUM_2D.len() - 1) as u8);
    let pattern = ClockDuckCoursePattern::from_tier_2d(tier).expect("clamped 2D curriculum tier");
    Ok((0..count)
        .map(|slot| {
            let mut case = DuckCase::seeded(case_seed(
                seed,
                generation,
                GRADUATION_CASE_OFFSET + slot,
                ROBUST,
            ));
            case.pattern = pattern;
            mirrored(case)
        })
        .collect())
}

fn curriculum_courses(
    seed: u64,
    generation: u64,
    first: usize,
    tier: u8,
    count: usize,
    set: u64,
) -> Result<Vec<[DuckCase; 2]>, EvolutionError> {
    if count == 0 {
        return Err(EvolutionError("Choose at least one training case".into()));
    }
    let tier = tier.min((ClockDuckCoursePattern::CURRICULUM_2D.len() - 1) as u8);
    Ok((0..count)
        .map(|slot| {
            let mut case = DuckCase::seeded(case_seed(seed, generation, first + slot, set));
            let chosen_tier = creature_task::curriculum_slot_tier(tier, count, slot, case.seed);
            case.pattern = ClockDuckCoursePattern::from_tier_2d(chosen_tier)
                .expect("clamped 2D curriculum tier");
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
    if patterns.iter().all(|p| !p.is_2d()) {
        (0..)
            .map(|i| DuckCase::seeded(case_seed(seed, 0, i, QUALIFICATION)))
            .filter(|case| patterns.contains(&case.pattern))
            .take(count)
            .map(mirrored)
            .collect()
    } else {
        (0..count)
            .map(|i| {
                let mut case = DuckCase::seeded(case_seed(seed, 0, i, QUALIFICATION));
                case.pattern = patterns[(case.seed % patterns.len() as u64) as usize];
                mirrored(case)
            })
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reference {
    Scripted,
    Random,
}

/// Lightweight per-visit motor and state counters accumulated during normal
/// evaluation without extra physics queries.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VisitBehavior {
    pub active_ticks: u32,
    pub run_ticks: u32,
    pub jump_ticks: u32,
    pub dive_ticks: u32,
    pub jump_presses: u32,
    pub grounded_jump_presses: u32,
    pub ledge_ticks: u32,
    pub airborne_ticks: u32,
    pub goal_far_ticks: u32,
    pub goal_push_ticks: u32,
    #[serde(default)]
    pub wall_jumps: u32,
    #[serde(default)]
    pub wall_slide_ticks: u32,
    #[serde(default)]
    pub ledge_catches: u32,
    #[serde(default)]
    pub ledge_dive_releases: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Visit {
    pub case: CreatureCase,
    pub reference: Option<Reference>,
    pub progress: DuckProgress,
    pub score: Score,
    pub invalid_decisions: u32,
    pub decision_ticks: u32,
    /// Entry n applies before stepping tick n * decision_ticks.
    pub controls: Vec<DuckControls>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behavior: Option<VisitBehavior>,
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
            && (1..=self.case.max_total_ticks()).contains(&self.progress.tick);
        let expected = if self.reference == Some(Reference::Scripted) {
            0
        } else {
            self.progress.tick.div_ceil(u64::from(DECISION_TICKS)) as usize
        };
        if !terminal
            || self.decision_ticks != DECISION_TICKS
            || self.controls.len() != expected
            || self.score != Score::of_for_case(self.progress, self.case)
            || self
                .controls
                .iter()
                .any(|c| !(-1000..=1000).contains(&c.move_milli))
        {
            return Err(EvolutionError("Invalid creature replay".into()));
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
    pub fn episode_driver(&self) -> EpisodeDriver {
        if self.reference == Some(Reference::Scripted) {
            EpisodeDriver::Scripted
        } else {
            EpisodeDriver::External
        }
    }
}

pub(crate) fn record_visit_behavior(
    behavior: &mut VisitBehavior,
    observation: &spacewars_ai::c3::CreatureObservation,
    ledge: bool,
    wall_slide_ticks: u32,
    wall_jumps: u32,
    controls: DuckControls,
    prev_jump: &mut bool,
    prev_ledge: &mut bool,
    prev_ledge_dive: &mut bool,
) {
    let grounded = observation.self_goal[18] > 0.5;
    behavior.active_ticks = behavior.active_ticks.saturating_add(1);
    behavior.run_ticks += u32::from(controls.run);
    behavior.jump_ticks += u32::from(controls.jump);
    behavior.dive_ticks += u32::from(controls.dive);
    behavior.ledge_ticks += u32::from(ledge);
    behavior.wall_slide_ticks = behavior.wall_slide_ticks.max(wall_slide_ticks);
    behavior.wall_jumps = behavior.wall_jumps.max(wall_jumps);
    behavior.airborne_ticks += u32::from(!grounded);
    if ledge && !*prev_ledge {
        behavior.ledge_catches = behavior.ledge_catches.saturating_add(1);
    }
    if *prev_ledge && !ledge && *prev_ledge_dive {
        behavior.ledge_dive_releases = behavior.ledge_dive_releases.saturating_add(1);
    }
    *prev_ledge = ledge;
    *prev_ledge_dive = ledge && controls.dive;
    if controls.jump && !*prev_jump {
        behavior.jump_presses += 1;
        behavior.grounded_jump_presses += u32::from(grounded || ledge);
    }
    *prev_jump = controls.jump;
    let goal_x = observation.self_goal[0];
    // `self_goal[0]` is local goal x / (DISTANCE_SCALE * 2 * radius); > 1/75 means |dx| > radius.
    if goal_x.abs() > (1.0 / 75.0) {
        behavior.goal_far_ticks += 1;
        if controls.move_milli.abs() >= 100 && f32::from(controls.move_milli) * goal_x > 0.0 {
            behavior.goal_push_ticks += 1;
        }
    }
}

pub fn run_model(
    case: impl Into<CreatureCase>,
    model: &C3Genome,
    capture: bool,
) -> Result<Visit, EvolutionError> {
    run_model_masked(case, model, capture, false)
}

pub fn run_model_masked(
    case: impl Into<CreatureCase>,
    model: &C3Genome,
    capture: bool,
    mask_water_map: bool,
) -> Result<Visit, EvolutionError> {
    let case = case.into();
    let body = case.body_profile();
    model.binding().bind(&body).map_err(EvolutionError)?;
    let episode = CreatureEpisode::new(case, EpisodeDriver::External)
        .map_err(|e| EvolutionError(e.into()))?;
    let sensor = episode
        .shared_sensor()
        .map_err(|e| EvolutionError(e.into()))?;
    let mut observation = Default::default();
    let mut state = C3State::default();
    let mut behavior = VisitBehavior::default();
    let mut prev_jump = false;
    let mut prev_ledge = false;
    let mut prev_ledge_dive = false;
    let (mut visit, final_wall_jumps, final_wall_slide_ticks) =
        run_with_wall_totals(episode, case, None, capture, |episode| {
            episode
                .observation_into(&sensor, &mut observation)
                .map_err(|e| EvolutionError(e.into()))?;
            if mask_water_map {
                observation.geometry.water_cells.clear();
            }
            let output = model
                .infer(&observation, &mut state)
                .map_err(|e| EvolutionError(e.to_string()))?;
            let decision = CreatureControls::decode(&output, &body);
            record_visit_behavior(
                &mut behavior,
                &observation,
                episode.secondary_posture(),
                episode.wall_slide_ticks(),
                episode.wall_jumps(),
                decision.controls,
                &mut prev_jump,
                &mut prev_ledge,
                &mut prev_ledge_dive,
            );
            Ok(decision)
        })?;
    behavior.wall_jumps = behavior.wall_jumps.max(final_wall_jumps);
    behavior.wall_slide_ticks = behavior.wall_slide_ticks.max(final_wall_slide_ticks);
    if behavior.active_ticks > 0 {
        visit.behavior = Some(behavior);
    }
    Ok(visit)
}

/// Evaluates `model` on one 15-second composite bank-to-bank swimming case
/// using Clock's production duck physics and `creature_polar_v4` senses.
/// Setting `mask_water_map = true` leaves `water_cells` empty while preserving
/// immersion, dive reserve, and recharge state for matched A/B vision studies.
pub fn run_swim_model(
    case: DuckSwimCase,
    model: &C3Genome,
    mask_water_map: bool,
) -> Result<DuckSwimProgress, EvolutionError> {
    let body = engine_common::brain_controls::BodyProfile::duck();
    model.binding().bind(&body).map_err(EvolutionError)?;
    let mut episode = DuckSwimEpisode::new(case).map_err(|e| EvolutionError(e.into()))?;
    let sensor = episode
        .shared_sensor()
        .map_err(|e| EvolutionError(e.into()))?;
    let mut observation = Default::default();
    let mut state = C3State::default();
    let mut controls = DuckControls::default();
    while !episode.done() {
        if episode
            .progress()
            .tick
            .is_multiple_of(u64::from(DECISION_TICKS))
        {
            episode
                .observation_with_water_map_into(&sensor, !mask_water_map, &mut observation)
                .map_err(|e| EvolutionError(e.into()))?;
            let output = model
                .infer(&observation, &mut state)
                .map_err(|e| EvolutionError(e.to_string()))?;
            controls = CreatureControls::decode(&output, &body).controls;
        }
        episode.step(controls);
    }
    Ok(episode.progress())
}

pub fn run_reference(
    case: impl Into<CreatureCase>,
    policy: Reference,
    capture: bool,
) -> Result<Visit, EvolutionError> {
    let case = case.into();
    let body = case.body_profile();
    let driver = match policy {
        Reference::Scripted => EpisodeDriver::Scripted,
        Reference::Random => EpisodeDriver::External,
    };
    let episode = CreatureEpisode::new(case, driver).map_err(|e| EvolutionError(e.into()))?;
    let mut draws = EvolutionDraws::new(
        case.seed(),
        0,
        usize::from(case.entrance_right()),
        b"clock_duck_random_controls_v1",
    );
    run(episode, case, Some(policy), capture, |_| {
        let output: [f32; 4] = std::array::from_fn(|_| draws.signed());
        Ok(CreatureControls::decode(&output, &body))
    })
}

fn run(
    episode: CreatureEpisode,
    case: CreatureCase,
    reference: Option<Reference>,
    capture: bool,
    decide: impl FnMut(&CreatureEpisode) -> Result<CreatureDecision, EvolutionError>,
) -> Result<Visit, EvolutionError> {
    run_with_wall_totals(episode, case, reference, capture, decide).map(|(visit, _, _)| visit)
}

fn run_with_wall_totals(
    mut episode: CreatureEpisode,
    case: CreatureCase,
    reference: Option<Reference>,
    capture: bool,
    mut decide: impl FnMut(&CreatureEpisode) -> Result<CreatureDecision, EvolutionError>,
) -> Result<(Visit, u32, u32), EvolutionError> {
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
    let final_wall_jumps = episode.wall_jumps();
    let final_wall_slide_ticks = episode.wall_slide_ticks();
    Ok((
        Visit {
            case,
            reference,
            progress,
            score: Score::of_for_case(progress, case),
            invalid_decisions,
            decision_ticks: DECISION_TICKS,
            controls: trace,
            behavior: None,
        },
        final_wall_jumps,
        final_wall_slide_ticks,
    ))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SuiteResult {
    pub episodes: usize,
    pub exits: usize,
    pub falls: usize,
    pub both_doors_exited: usize,
    /// The total from the worse door, then from the better door.
    pub fitness: Fitness,
    /// Each course's visits from the left and right doors.
    pub pairs: Vec<[Visit; 2]>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeldOutReport {
    pub recipe: String,
    pub scoring: String,
    pub decision_ticks: u32,
    pub pattern: Option<CoursePattern>,
    pub seed: u64,
    pub genome: String,
    pub candidate: SuiteResult,
    pub scripted: SuiteResult,
    pub random: SuiteResult,
}

fn suite(
    cases: &[[CreatureCase; 2]],
    pool: Option<&EpisodePool>,
    evaluate: impl Fn(CreatureCase) -> Result<Visit, EvolutionError> + Sync,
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
        fitness: merged(pairs.iter().map(|pair| pair.each_ref().map(|v| v.score))),
        pairs,
    })
}

/// Scores a genome, the scripted reference and random play on qualification courses
/// for any supported [`CreatureTask`].
pub fn evaluate_held_out_for_task(
    task: CreatureTask,
    model: &C3Genome,
    seed: u64,
    count: usize,
    pattern: Option<CoursePattern>,
    pool: Option<&EpisodePool>,
) -> Result<HeldOutReport, EvolutionError> {
    if !(1..=256).contains(&count) {
        return Err(EvolutionError(
            "Held-out case count must be 1–256 mirrored pairs".into(),
        ));
    }
    if let Some(p) = pattern
        && p.task() != task
    {
        return Err(EvolutionError(format!(
            "Pattern {} does not belong to task {}",
            p.slug(),
            task.slug()
        )));
    }
    let patterns = pattern.map_or_else(
        || match task {
            CreatureTask::ClockDuck => PATTERNS.into_iter().map(CoursePattern::ClockDuck).collect(),
            CreatureTask::SpacelingFlat | CreatureTask::SpacelingPlanet => task.curriculum_tiers(),
        },
        |p| vec![p],
    );
    let cases = creature_task::qualification_cases(task, seed, count, &patterns);
    Ok(HeldOutReport {
        recipe: creature_task::recipe_id(task).into(),
        scoring: creature_task::score_id(task).into(),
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

/// Scores a genome, the scripted duck and random play on Clock duck qualification courses.
pub fn evaluate_held_out(
    model: &C3Genome,
    seed: u64,
    count: usize,
    pattern: Option<ClockDuckCoursePattern>,
    pool: Option<&EpisodePool>,
) -> Result<HeldOutReport, EvolutionError> {
    evaluate_held_out_for_task(
        CreatureTask::ClockDuck,
        model,
        seed,
        count,
        pattern.map(CoursePattern::ClockDuck),
        pool,
    )
}

#[cfg(test)]
mod tests;
