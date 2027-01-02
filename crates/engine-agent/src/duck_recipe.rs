//! Arrival on the Clock's duck courses. Every policy uses the same visit and
//! score.
use crate::{
    creature_task::{self, CreatureAction, CreatureCase, CreatureEpisode, EpisodeDriver},
    evolution::EvolutionError,
    training_workers::EpisodePool,
};
use engine_common::{
    ClockDuckCoursePattern, ClockDuckOutcome, CoursePattern, CreatureTask,
    brain_controls::{
        BubbleBobbleControls, ContraControls, CrowControls, LifeForceControls, ShipControls,
        Smb2Controls, Smb3Controls, SpacelingControls, TankControls,
    },
};
pub use scenario_clock::duck_training::{DuckCase, DuckControls};
use scenario_clock::{
    duck_training::{DuckDriver, DuckProgress, VISIT_TICKS},
    tank_training::TankOpponentDriver,
};
use scenario_spacewars::surface_sortie::ship_training::ShipOpponentDriver;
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
/// Version 19 emits the active 2D waypoint beacon in `observation.objects` as
/// an `ObjectKind::Planet` (`Item`) landmark with landmark radius `1.5r`,
/// while keeping the locked exit portal omitted until all waypoints are claimed.
/// Version 20 adds Tier 5 `Tanks` (`ClockDuckCoursePattern::Tanks`), stepping
/// a live Clock `Tanks` duel (plotted Scorched Earth CPU bots on raised hills
/// or Duck platform shelves) alongside the Duck with `blast_knocks` telemetry.
pub const RECIPE: &str = "clock_duck_arrival_v20";
pub const SCORE: &str = "exits_crossings_gaps_gap_reached_progress_ticks_v5";
pub const PATTERNS: [ClockDuckCoursePattern; 11] = ClockDuckCoursePattern::ALL;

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
        match case {
            CreatureCase::NesFalling(_) => {
                // Falling ranks full-duration survival first, then 5s survival
                // stages, then coins collected, then lives preserved, then
                // stage progress and ticks alive—preserving coins & lives on survival.
                let survived = progress.outcome == Some(ClockDuckOutcome::Exited);
                Self {
                    exits: u32::from(survived),
                    crossings: progress.crossings,
                    gaps: progress.crossing_cleared,
                    gap_reached: progress.landings,
                    progress: progress.crossing_milli,
                    ticks: progress.tick,
                }
            }
            _ => Self::of_with_visit_ticks(progress, case.max_visit_ticks()),
        }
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

    /// Partial milestones achieved before a full clear.
    fn sub_milestones(self) -> [u32; 3] {
        [self.crossings, self.gaps, self.gap_reached]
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

/// Worse-door and better-door totals on a subset of paired courses
/// (used to carry earlier-tier review retention alongside primary-tier
/// curriculum fitness).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScorePair {
    pub worse: Score,
    pub better: Score,
}

/// A genome's fitness on courses that it visits from both doors, from each
/// door's total. The worse door's milestones decide, as DirtSim keeps the
/// worse of a duck's two sides. The better door's milestones come next, and
/// then each door's measures. The two doors meet their gaps from opposite
/// sides, and a duck learns to clear them from one door first. If the worse
/// door's progress came before the better door's milestones, a duck that
/// clears a gap from one door would lose to one that clears none and walks a
/// little further from the other, and a jump would survive only by chance.
///
/// Under auto-curriculum on tier > 0, `worse` and `better` hold only the active
/// primary tier's paired visits while `review` carries earlier-tier retention
/// visits. `review` ranks strictly after primary-tier progress (so easy review
/// exits can never veto primary-tier learning) and strictly before primary
/// speed/survival ticks (so once primary clears tie, climbing toward or
/// retaining earlier-tier exits beats faster primary ticks). Within `review`,
/// full clears across both sides `(worse.exits, better.exits)` outrank partial
/// sub-milestones so a genome that clears one review side/parity is not buried
/// behind non-clearing walkers that die slightly further along.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fitness {
    /// The door whose total ranks lower, term by term.
    pub worse: Score,
    pub better: Score,
    /// Optional earlier-tier review retention (auto-curriculum tier > 0 only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<ScorePair>,
}

impl Ord for Fitness {
    fn cmp(&self, other: &Self) -> Ordering {
        let key = |f: &Self| {
            (
                f.worse.milestones(),
                f.better.milestones(),
                f.worse.progress,
                f.better.progress,
                f.review.map(|r| {
                    (
                        r.worse.exits,
                        r.better.exits,
                        r.worse.sub_milestones(),
                        r.better.sub_milestones(),
                        r.worse.progress,
                        r.better.progress,
                    )
                }),
                f.worse.ticks,
                f.better.ticks,
                f.review.map(|r| (r.worse.ticks, r.better.ticks)),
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

/// Context-aware strict total ordering over [`Fitness`] used during selection,
/// robust validation, stagnation tracking, and Rank-NES updates.
///
/// With `review_needed == 0` (non-curriculum runs or Tier 0 with no review
/// slots), this reduces identically to [`Fitness::cmp`].
///
/// On curriculum tiers with earlier-tier review slots (`review_needed > 0`),
/// once a genome meets the primary graduation bar (`worse.exits >= primary_needed`),
/// it enters a graduation-aligned band:
/// - Band `0` (`worse.exits < primary_needed`): plain [`Fitness::cmp`], so
///   easier review exits never interfere with learning the active primary tier.
/// - Band `1` (`worse.exits >= primary_needed`, review worse exits `< review_needed`):
///   ranks by earlier-tier review recovery ahead of extra primary clears above
///   `primary_needed`, so a genome that already clears the primary bar can
///   recover forgotten review drills instead of losing to a pure-primary overfitter.
/// - Band `2` (`worse.exits >= primary_needed`, review worse exits `>= review_needed`):
///   strictly outranks Band `1` (so a graduating `4/5 + 1/1` genome always beats
///   a stuck `5/5 + 0/1` genome) and resumes plain [`Fitness::cmp`] within Band `2`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FitnessOrder {
    primary_needed: u32,
    review_needed: u32,
}

impl FitnessOrder {
    /// Default lexicographic ordering matching [`Fitness::cmp`].
    pub const fn plain() -> Self {
        Self {
            primary_needed: 0,
            review_needed: 0,
        }
    }

    /// Graduation-aligned ordering for curriculum tiers with review slots.
    pub const fn curriculum(primary_needed: u32, review_needed: u32) -> Self {
        Self {
            primary_needed,
            review_needed,
        }
    }

    pub fn cmp(self, a: &Fitness, b: &Fitness) -> Ordering {
        if self.review_needed == 0 {
            return a.cmp(b);
        }
        self.key(a).cmp(&self.key(b))
    }

    pub fn gt(self, a: &Fitness, b: &Fitness) -> bool {
        self.cmp(a, b) == Ordering::Greater
    }

    pub fn le(self, a: &Fitness, b: &Fitness) -> bool {
        self.cmp(a, b) != Ordering::Greater
    }

    fn key(
        self,
        f: &Fitness,
    ) -> (
        u8,
        Option<(u32, u32, [u32; 3], [u32; 3], u32, u32)>,
        Fitness,
    ) {
        if f.worse.exits < self.primary_needed {
            return (0, None, *f);
        }
        if f.review
            .is_some_and(|r| r.worse.exits >= self.review_needed)
        {
            (2, None, *f)
        } else {
            let review_progress = f.review.map(|r| {
                (
                    r.worse.exits,
                    r.better.exits,
                    r.worse.sub_milestones(),
                    r.better.sub_milestones(),
                    r.worse.progress,
                    r.better.progress,
                )
            });
            (1, review_progress, *f)
        }
    }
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
        review: None,
    }
}

/// Merges primary-tier pairs and earlier-tier review pairs into one [`Fitness`]
/// whose primary fields reflect only the active tier while `review` preserves
/// earlier-tier retention as a secondary tiebreaker and graduation check.
pub fn merged_with_review(
    primary_pairs: impl IntoIterator<Item = [Score; 2]>,
    review_pairs: impl IntoIterator<Item = [Score; 2]>,
) -> Fitness {
    let primary = merged(primary_pairs);
    let review = merged(review_pairs);
    Fitness {
        worse: primary.worse,
        better: primary.better,
        review: Some(ScorePair {
            worse: review.worse,
            better: review.better,
        }),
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

/// Curriculum training courses at tier `tier` (0..=5: T0–T4 2D portal courses
/// followed by T5 live Tanks coexistence). For `tier > 0` and `count >= 2`,
/// mixes ~75% courses at `tier` with ~25% deterministic review courses drawn
/// from earlier tiers `0..tier` so foundational skills stay sharp.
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
    let tier = tier.min((ClockDuckCoursePattern::CURRICULUM.len() - 1) as u8);
    let pattern = ClockDuckCoursePattern::from_tier(tier).expect("clamped curriculum tier");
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
    let tier = tier.min((ClockDuckCoursePattern::CURRICULUM.len() - 1) as u8);
    Ok((0..count)
        .map(|slot| {
            let mut case = DuckCase::seeded(case_seed(seed, generation, first + slot, set));
            let chosen_tier = creature_task::curriculum_slot_tier(tier, count, slot, case.seed);
            case.pattern =
                ClockDuckCoursePattern::from_tier(chosen_tier).expect("clamped curriculum tier");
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
    if patterns
        .iter()
        .all(|p| ClockDuckCoursePattern::LEGACY.contains(p))
    {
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
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VisitBehavior {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tank: Option<scenario_clock::tank_training::TankVisitStats>,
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
    pub blast_knocks: u32,
    #[serde(default)]
    pub left_move_ticks: u32,
}

impl VisitBehavior {
    pub(crate) fn finish(mut self, episode: &CreatureEpisode) -> Option<Self> {
        if let CreatureEpisode::ClockTank(tank) = episode {
            self.tank = Some(tank.stats());
        }
        self.wall_jumps = self.wall_jumps.max(episode.wall_jumps());
        self.wall_slide_ticks = self.wall_slide_ticks.max(episode.wall_slide_ticks());
        self.blast_knocks = self.blast_knocks.max(episode.blast_knocks());
        (self.active_ticks > 0 || self.tank.is_some()).then_some(self)
    }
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
    /// Entry n applies before stepping tick n * decision_ticks (for Duck/Spaceling).
    pub controls: Vec<DuckControls>,
    /// Entry n applies before stepping tick n * decision_ticks (for Clock Crow).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub crow_controls: Vec<CrowControls>,
    /// Entry n applies before stepping tick n * decision_ticks (for Clock Tank).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tank_controls: Vec<TankControls>,
    /// Entry n applies to the opposing neural tank before stepping tick
    /// n * decision_ticks during head-to-head self-play duels (empty for CPU /
    /// scripted / single-seat visits).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub enemy_tank_controls: Vec<TankControls>,
    /// Entry n applies before stepping tick n * decision_ticks (for unified Spaceling).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spaceling_controls: Vec<SpacelingControls>,
    /// Entry n applies before stepping tick n * decision_ticks (for Spacewars Ship).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ship_controls: Vec<ShipControls>,
    /// Entry n applies to the opposing neural ship before stepping tick
    /// n * decision_ticks during head-to-head self-play dogfights (empty for
    /// scripted / single-seat visits).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub enemy_ship_controls: Vec<ShipControls>,
    /// Entry n applies before stepping tick n * decision_ticks (for NES Contra).
    /// Stored in a compact lossless 5-byte-per-tick base64 representation so
    /// 54,000-tick Full-Game replays stay comfortably below the checkpoint and
    /// remote wire size limits.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        with = "compact_contra_controls"
    )]
    pub contra_controls: Vec<ContraControls>,
    /// Entry n applies before stepping tick n * decision_ticks (for NES SMB2).
    /// Stored in the same compact lossless 5-byte-per-tick base64 representation
    /// so 54,000-tick Full-Game replays stay comfortably below the checkpoint
    /// and remote wire size limits.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        with = "compact_smb2_controls"
    )]
    pub smb2_controls: Vec<Smb2Controls>,
    /// Packed 3-byte/tick base64 control trace for NES Bubble Bobble P1 (Bub).
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        with = "compact_bb_controls"
    )]
    pub bb_controls: Vec<BubbleBobbleControls>,
    /// Packed 3-byte/tick base64 control trace for NES Bubble Bobble P2 (Bob)
    /// during 2-player co-op visits (empty on 1-player solo visits).
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        with = "compact_bb_controls"
    )]
    pub bb_p2_controls: Vec<BubbleBobbleControls>,
    /// Packed 5-byte/tick base64 control trace for NES Super Mario Bros. 3.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        with = "compact_smb3_controls"
    )]
    pub smb3_controls: Vec<Smb3Controls>,
    /// Packed 5-byte/tick base64 control trace for NES Life Force P1 (Vic Viper).
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        with = "compact_lf_controls"
    )]
    pub lf_controls: Vec<LifeForceControls>,
    /// Packed 5-byte/tick base64 control trace for NES Life Force P2 (Lord British)
    /// during 2-player co-op visits (empty on 1-player solo visits).
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        with = "compact_lf_controls"
    )]
    pub lf_p2_controls: Vec<LifeForceControls>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behavior: Option<VisitBehavior>,
}
mod compact_contra_controls {
    use engine_common::brain_controls::ContraControls;
    use serde::{
        Deserializer, Serializer,
        de::{self, SeqAccess, Visitor},
    };
    use std::fmt;

    const B64_ENCODE: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    pub(super) fn encode_b64(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
        let mut i = 0;
        while i + 3 <= bytes.len() {
            let n = (u32::from(bytes[i]) << 16)
                | (u32::from(bytes[i + 1]) << 8)
                | u32::from(bytes[i + 2]);
            out.push(B64_ENCODE[((n >> 18) & 0x3f) as usize] as char);
            out.push(B64_ENCODE[((n >> 12) & 0x3f) as usize] as char);
            out.push(B64_ENCODE[((n >> 6) & 0x3f) as usize] as char);
            out.push(B64_ENCODE[(n & 0x3f) as usize] as char);
            i += 3;
        }
        let rem = bytes.len() - i;
        if rem == 1 {
            let n = u32::from(bytes[i]) << 16;
            out.push(B64_ENCODE[((n >> 18) & 0x3f) as usize] as char);
            out.push(B64_ENCODE[((n >> 12) & 0x3f) as usize] as char);
            out.push('=');
            out.push('=');
        } else if rem == 2 {
            let n = (u32::from(bytes[i]) << 16) | (u32::from(bytes[i + 1]) << 8);
            out.push(B64_ENCODE[((n >> 18) & 0x3f) as usize] as char);
            out.push(B64_ENCODE[((n >> 12) & 0x3f) as usize] as char);
            out.push(B64_ENCODE[((n >> 6) & 0x3f) as usize] as char);
            out.push('=');
        }
        out
    }

    #[inline]
    fn decode_b64_val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }

    pub(super) fn decode_b64(s: &str) -> Result<Vec<u8>, &'static str> {
        let raw = s.as_bytes();
        if !raw.len().is_multiple_of(4) {
            return Err("invalid base64 length for contra_controls");
        }
        if raw.is_empty() {
            return Ok(Vec::new());
        }
        let mut out = Vec::with_capacity((raw.len() / 4) * 3);
        let chunks = raw.len() / 4;
        for (idx, chunk) in raw.chunks_exact(4).enumerate() {
            let is_last = idx + 1 == chunks;
            let a = decode_b64_val(chunk[0]).ok_or("invalid base64 char in contra_controls")?;
            let b = decode_b64_val(chunk[1]).ok_or("invalid base64 char in contra_controls")?;
            if chunk[2] == b'=' {
                if !is_last || chunk[3] != b'=' {
                    return Err("invalid base64 padding in contra_controls");
                }
                out.push((a << 2) | (b >> 4));
            } else {
                let c = decode_b64_val(chunk[2]).ok_or("invalid base64 char in contra_controls")?;
                out.push((a << 2) | (b >> 4));
                if chunk[3] == b'=' {
                    if !is_last {
                        return Err("invalid base64 padding in contra_controls");
                    }
                    out.push((b << 4) | (c >> 2));
                } else {
                    let d =
                        decode_b64_val(chunk[3]).ok_or("invalid base64 char in contra_controls")?;
                    out.push((b << 4) | (c >> 2));
                    out.push((c << 6) | d);
                }
            }
        }
        Ok(out)
    }

    pub fn serialize<S>(controls: &[ContraControls], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut packed = Vec::with_capacity(controls.len() * 5);
        for c in controls {
            packed.extend_from_slice(&c.move_x_milli.to_le_bytes());
            packed.extend_from_slice(&c.aim_y_milli.to_le_bytes());
            let flags = u8::from(c.jump) | (u8::from(c.fire) << 1);
            packed.push(flags);
        }
        serializer.serialize_str(&encode_b64(&packed))
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Vec<ContraControls>, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct ContraControlsVisitor;

        impl<'de> Visitor<'de> for ContraControlsVisitor {
            type Value = Vec<ContraControls>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a packed base64 string or sequence of ContraControls")
            }

            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                let bytes = decode_b64(v).map_err(E::custom)?;
                if !bytes.len().is_multiple_of(5) {
                    return Err(E::custom(
                        "packed contra_controls length must be a multiple of 5",
                    ));
                }
                let mut out = Vec::with_capacity(bytes.len() / 5);
                for rec in bytes.as_chunks::<5>().0 {
                    let flags = rec[4];
                    if (flags & !0x03) != 0 {
                        return Err(E::custom("invalid flags byte in packed contra_controls"));
                    }
                    out.push(ContraControls {
                        move_x_milli: i16::from_le_bytes([rec[0], rec[1]]),
                        aim_y_milli: i16::from_le_bytes([rec[2], rec[3]]),
                        jump: (flags & 0x01) != 0,
                        fire: (flags & 0x02) != 0,
                    });
                }
                Ok(out)
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(0));
                while let Some(item) = seq.next_element()? {
                    out.push(item);
                }
                Ok(out)
            }
        }

        deserializer.deserialize_any(ContraControlsVisitor)
    }
}

mod compact_smb2_controls {
    use super::compact_contra_controls::{decode_b64, encode_b64};
    use engine_common::brain_controls::Smb2Controls;
    use serde::{
        Deserializer, Serializer,
        de::{self, SeqAccess, Visitor},
    };
    use std::fmt;

    pub fn serialize<S>(controls: &[Smb2Controls], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut packed = Vec::with_capacity(controls.len() * 5);
        for c in controls {
            packed.extend_from_slice(&c.move_x_milli.to_le_bytes());
            packed.extend_from_slice(&c.move_y_milli.to_le_bytes());
            let flags = u8::from(c.jump) | (u8::from(c.action) << 1);
            packed.push(flags);
        }
        serializer.serialize_str(&encode_b64(&packed))
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Vec<Smb2Controls>, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct Smb2ControlsVisitor;

        impl<'de> Visitor<'de> for Smb2ControlsVisitor {
            type Value = Vec<Smb2Controls>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a packed base64 string or sequence of Smb2Controls")
            }

            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                let bytes = decode_b64(v).map_err(E::custom)?;
                if !bytes.len().is_multiple_of(5) {
                    return Err(E::custom(
                        "packed smb2_controls length must be a multiple of 5",
                    ));
                }
                let mut out = Vec::with_capacity(bytes.len() / 5);
                for rec in bytes.as_chunks::<5>().0 {
                    let flags = rec[4];
                    if (flags & !0x03) != 0 {
                        return Err(E::custom("invalid flags byte in packed smb2_controls"));
                    }
                    out.push(Smb2Controls {
                        move_x_milli: i16::from_le_bytes([rec[0], rec[1]]),
                        move_y_milli: i16::from_le_bytes([rec[2], rec[3]]),
                        jump: (flags & 0x01) != 0,
                        action: (flags & 0x02) != 0,
                    });
                }
                Ok(out)
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(0));
                while let Some(item) = seq.next_element()? {
                    out.push(item);
                }
                Ok(out)
            }
        }

        deserializer.deserialize_any(Smb2ControlsVisitor)
    }
}

mod compact_bb_controls {
    use super::compact_contra_controls::{decode_b64, encode_b64};
    use engine_common::brain_controls::BubbleBobbleControls;
    use serde::{
        Deserializer, Serializer,
        de::{self, SeqAccess, Visitor},
    };
    use std::fmt;

    pub fn serialize<S>(controls: &[BubbleBobbleControls], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut packed = Vec::with_capacity(controls.len() * 3);
        for c in controls {
            packed.extend_from_slice(&c.move_x_milli.to_le_bytes());
            let flags = u8::from(c.jump) | (u8::from(c.bubble) << 1);
            packed.push(flags);
        }
        serializer.serialize_str(&encode_b64(&packed))
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Vec<BubbleBobbleControls>, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct BbControlsVisitor;

        impl<'de> Visitor<'de> for BbControlsVisitor {
            type Value = Vec<BubbleBobbleControls>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a packed base64 string or sequence of BubbleBobbleControls")
            }

            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                let bytes = decode_b64(v).map_err(E::custom)?;
                if !bytes.len().is_multiple_of(3) {
                    return Err(E::custom(
                        "packed bb_controls length must be a multiple of 3",
                    ));
                }
                let mut out = Vec::with_capacity(bytes.len() / 3);
                for rec in bytes.chunks_exact(3) {
                    let flags = rec[2];
                    if (flags & !0x03) != 0 {
                        return Err(E::custom("invalid flags byte in packed bb_controls"));
                    }
                    out.push(BubbleBobbleControls {
                        move_x_milli: i16::from_le_bytes([rec[0], rec[1]]),
                        jump: (flags & 0x01) != 0,
                        bubble: (flags & 0x02) != 0,
                    });
                }
                Ok(out)
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(0));
                while let Some(item) = seq.next_element()? {
                    out.push(item);
                }
                Ok(out)
            }
        }

        deserializer.deserialize_any(BbControlsVisitor)
    }
}

mod compact_smb3_controls {
    use super::compact_contra_controls::{decode_b64, encode_b64};
    use engine_common::brain_controls::Smb3Controls;
    use serde::{
        Deserializer, Serializer,
        de::{self, SeqAccess, Visitor},
    };
    use std::fmt;

    pub fn serialize<S>(controls: &[Smb3Controls], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut packed = Vec::with_capacity(controls.len() * 5);
        for c in controls {
            packed.extend_from_slice(&c.move_x_milli.to_le_bytes());
            packed.extend_from_slice(&c.move_y_milli.to_le_bytes());
            let flags = u8::from(c.jump) | (u8::from(c.action) << 1);
            packed.push(flags);
        }
        serializer.serialize_str(&encode_b64(&packed))
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Vec<Smb3Controls>, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct Smb3ControlsVisitor;

        impl<'de> Visitor<'de> for Smb3ControlsVisitor {
            type Value = Vec<Smb3Controls>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a packed base64 string or sequence of Smb3Controls")
            }

            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                let bytes = decode_b64(v).map_err(E::custom)?;
                if !bytes.len().is_multiple_of(5) {
                    return Err(E::custom(
                        "packed smb3_controls length must be a multiple of 5",
                    ));
                }
                let mut out = Vec::with_capacity(bytes.len() / 5);
                for rec in bytes.as_chunks::<5>().0 {
                    let flags = rec[4];
                    if (flags & !0x03) != 0 {
                        return Err(E::custom("invalid flags byte in packed smb3_controls"));
                    }
                    out.push(Smb3Controls {
                        move_x_milli: i16::from_le_bytes([rec[0], rec[1]]),
                        move_y_milli: i16::from_le_bytes([rec[2], rec[3]]),
                        jump: (flags & 0x01) != 0,
                        action: (flags & 0x02) != 0,
                    });
                }
                Ok(out)
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(0));
                while let Some(item) = seq.next_element()? {
                    out.push(item);
                }
                Ok(out)
            }
        }

        deserializer.deserialize_any(Smb3ControlsVisitor)
    }
}

mod compact_lf_controls {
    use super::compact_contra_controls::{decode_b64, encode_b64};
    use engine_common::brain_controls::LifeForceControls;
    use serde::{
        Deserializer, Serializer,
        de::{self, SeqAccess, Visitor},
    };
    use std::fmt;

    pub fn serialize<S>(controls: &[LifeForceControls], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut packed = Vec::with_capacity(controls.len() * 5);
        for c in controls {
            packed.extend_from_slice(&c.move_x_milli.to_le_bytes());
            packed.extend_from_slice(&c.move_y_milli.to_le_bytes());
            let flags = u8::from(c.fire) | (u8::from(c.power_up) << 1);
            packed.push(flags);
        }
        serializer.serialize_str(&encode_b64(&packed))
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Vec<LifeForceControls>, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct LfControlsVisitor;

        impl<'de> Visitor<'de> for LfControlsVisitor {
            type Value = Vec<LifeForceControls>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a packed base64 string or sequence of LifeForceControls")
            }

            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                let bytes = decode_b64(v).map_err(E::custom)?;
                if !bytes.len().is_multiple_of(5) {
                    return Err(E::custom(
                        "packed lf_controls length must be a multiple of 5",
                    ));
                }
                let mut out = Vec::with_capacity(bytes.len() / 5);
                for rec in bytes.as_chunks::<5>().0 {
                    let flags = rec[4];
                    if (flags & !0x03) != 0 {
                        return Err(E::custom("invalid flags byte in packed lf_controls"));
                    }
                    out.push(LifeForceControls {
                        move_x_milli: i16::from_le_bytes([rec[0], rec[1]]),
                        move_y_milli: i16::from_le_bytes([rec[2], rec[3]]),
                        fire: (flags & 0x01) != 0,
                        power_up: (flags & 0x02) != 0,
                    });
                }
                Ok(out)
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(0));
                while let Some(item) = seq.next_element()? {
                    out.push(item);
                }
                Ok(out)
            }
        }

        deserializer.deserialize_any(LfControlsVisitor)
    }
}

impl Visit {
    pub fn is_tank_dual_seat(&self) -> bool {
        self.case.task() == CreatureTask::ClockTank && !self.enemy_tank_controls.is_empty()
    }
    pub fn is_ship_dual_seat(&self) -> bool {
        self.case.task() == CreatureTask::SpacewarsShip && !self.enemy_ship_controls.is_empty()
    }
    pub fn is_bubble_bobble_dual_seat(&self) -> bool {
        self.case.task() == CreatureTask::NesBubbleBobble && !self.bb_p2_controls.is_empty()
    }
    pub fn is_life_force_dual_seat(&self) -> bool {
        self.case.task() == CreatureTask::NesLifeForce && !self.lf_p2_controls.is_empty()
    }
    pub fn enemy_tank_control_at(&self, tick: u64) -> TankControls {
        self.enemy_tank_controls
            .get((tick / u64::from(self.decision_ticks)) as usize)
            .copied()
            .unwrap_or_default()
    }
    pub fn enemy_ship_control_at(&self, tick: u64) -> ShipControls {
        self.enemy_ship_controls
            .get((tick / u64::from(self.decision_ticks)) as usize)
            .copied()
            .unwrap_or_default()
    }
    pub fn partner_bb_control_at(&self, tick: u64) -> BubbleBobbleControls {
        self.bb_p2_controls
            .get((tick / u64::from(self.decision_ticks)) as usize)
            .copied()
            .unwrap_or_default()
    }
    pub fn partner_lf_control_at(&self, tick: u64) -> LifeForceControls {
        self.lf_p2_controls
            .get((tick / u64::from(self.decision_ticks)) as usize)
            .copied()
            .unwrap_or_default()
    }
    pub fn control_at(&self, tick: u64) -> DuckControls {
        self.controls
            .get((tick / u64::from(self.decision_ticks)) as usize)
            .copied()
            .unwrap_or_default()
    }
    pub fn action_at(&self, tick: u64) -> CreatureAction {
        let index = (tick / u64::from(self.decision_ticks)) as usize;
        match self.case.task() {
            CreatureTask::ClockCrow => {
                CreatureAction::Crow(self.crow_controls.get(index).copied().unwrap_or_default())
            }
            CreatureTask::ClockTank => {
                CreatureAction::Tank(self.tank_controls.get(index).copied().unwrap_or_default())
            }
            CreatureTask::Spaceling => CreatureAction::Spaceling(
                self.spaceling_controls
                    .get(index)
                    .copied()
                    .unwrap_or_default(),
            ),
            CreatureTask::SpacewarsShip => {
                CreatureAction::Ship(self.ship_controls.get(index).copied().unwrap_or_default())
            }
            CreatureTask::NesContra => {
                CreatureAction::Contra(self.contra_controls.get(index).copied().unwrap_or_default())
            }
            CreatureTask::NesSmb2 => {
                CreatureAction::Smb2(self.smb2_controls.get(index).copied().unwrap_or_default())
            }
            CreatureTask::NesBubbleBobble => CreatureAction::BubbleBobble(
                self.bb_controls.get(index).copied().unwrap_or_default(),
            ),
            CreatureTask::NesSmb3 => {
                CreatureAction::Smb3(self.smb3_controls.get(index).copied().unwrap_or_default())
            }
            CreatureTask::NesLifeForce => {
                CreatureAction::LifeForce(self.lf_controls.get(index).copied().unwrap_or_default())
            }
            CreatureTask::ClockDuck
            | CreatureTask::NesFalling
            | CreatureTask::NesSmb
            | CreatureTask::NesSmbGym => {
                CreatureAction::Creature(self.controls.get(index).copied().unwrap_or_default())
            }
        }
    }
    pub fn validate_replay(&self) -> Result<(), EvolutionError> {
        let terminal = self.progress.outcome.is_some()
            && (1..=self.case.max_total_ticks()).contains(&self.progress.tick);
        let expected = if self.reference == Some(Reference::Scripted) {
            0
        } else {
            self.progress.tick.div_ceil(u64::from(DECISION_TICKS)) as usize
        };
        let lf_empty = self.lf_controls.is_empty() && self.lf_p2_controls.is_empty();
        let controls_ok = match self.case.task() {
            CreatureTask::ClockCrow => {
                self.crow_controls.len() == expected
                    && self.controls.is_empty()
                    && self.tank_controls.is_empty()
                    && self.enemy_tank_controls.is_empty()
                    && self.spaceling_controls.is_empty()
                    && self.ship_controls.is_empty()
                    && self.enemy_ship_controls.is_empty()
                    && self.contra_controls.is_empty()
                    && self.smb2_controls.is_empty()
                    && self.bb_controls.is_empty()
                    && self.bb_p2_controls.is_empty()
                    && self.smb3_controls.is_empty()
                    && lf_empty
                    && self.crow_controls.iter().all(|c| {
                        (-1000..=1000).contains(&c.move_x_milli)
                            && (-1000..=1000).contains(&c.flap_y_milli)
                    })
            }
            CreatureTask::ClockTank => {
                let enemy_ok = self.enemy_tank_controls.is_empty()
                    || (self.enemy_tank_controls.len() == expected
                        && self.enemy_tank_controls.iter().all(|c| {
                            (-1000..=1000).contains(&c.drive_milli)
                                && (-1000..=1000).contains(&c.aim_milli)
                                && (-1000..=1000).contains(&c.power_milli)
                        }));
                self.tank_controls.len() == expected
                    && self.controls.is_empty()
                    && self.crow_controls.is_empty()
                    && self.spaceling_controls.is_empty()
                    && self.ship_controls.is_empty()
                    && self.enemy_ship_controls.is_empty()
                    && self.contra_controls.is_empty()
                    && self.smb2_controls.is_empty()
                    && self.bb_controls.is_empty()
                    && self.bb_p2_controls.is_empty()
                    && self.smb3_controls.is_empty()
                    && lf_empty
                    && enemy_ok
                    && self.tank_controls.iter().all(|c| {
                        (-1000..=1000).contains(&c.drive_milli)
                            && (-1000..=1000).contains(&c.aim_milli)
                            && (-1000..=1000).contains(&c.power_milli)
                    })
            }
            CreatureTask::Spaceling => {
                self.spaceling_controls.len() == expected
                    && self.controls.is_empty()
                    && self.crow_controls.is_empty()
                    && self.tank_controls.is_empty()
                    && self.enemy_tank_controls.is_empty()
                    && self.ship_controls.is_empty()
                    && self.enemy_ship_controls.is_empty()
                    && self.contra_controls.is_empty()
                    && self.smb2_controls.is_empty()
                    && self.bb_controls.is_empty()
                    && self.bb_p2_controls.is_empty()
                    && self.smb3_controls.is_empty()
                    && lf_empty
                    && self
                        .spaceling_controls
                        .iter()
                        .all(|c| (-1000..=1000).contains(&c.move_milli))
            }
            CreatureTask::SpacewarsShip => {
                let valid_ship = |c: &ShipControls| {
                    (-1000..=1000).contains(&c.turn_milli)
                        && c.thrust_milli <= 1000
                        && c.brake_milli <= 1000
                };
                let enemy_ok = self.enemy_ship_controls.is_empty()
                    || (self.enemy_ship_controls.len() == expected
                        && self.enemy_ship_controls.iter().all(valid_ship));
                self.ship_controls.len() == expected
                    && self.controls.is_empty()
                    && self.crow_controls.is_empty()
                    && self.tank_controls.is_empty()
                    && self.enemy_tank_controls.is_empty()
                    && self.spaceling_controls.is_empty()
                    && self.contra_controls.is_empty()
                    && self.smb2_controls.is_empty()
                    && self.bb_controls.is_empty()
                    && self.bb_p2_controls.is_empty()
                    && self.smb3_controls.is_empty()
                    && lf_empty
                    && enemy_ok
                    && self.ship_controls.iter().all(valid_ship)
            }
            CreatureTask::NesContra => {
                self.contra_controls.len() == expected
                    && self.controls.is_empty()
                    && self.crow_controls.is_empty()
                    && self.tank_controls.is_empty()
                    && self.enemy_tank_controls.is_empty()
                    && self.spaceling_controls.is_empty()
                    && self.ship_controls.is_empty()
                    && self.enemy_ship_controls.is_empty()
                    && self.smb2_controls.is_empty()
                    && self.bb_controls.is_empty()
                    && self.bb_p2_controls.is_empty()
                    && self.smb3_controls.is_empty()
                    && lf_empty
                    && self.contra_controls.iter().all(|c| {
                        (-1000..=1000).contains(&c.move_x_milli)
                            && (-1000..=1000).contains(&c.aim_y_milli)
                    })
            }
            CreatureTask::NesSmb2 => {
                self.smb2_controls.len() == expected
                    && self.controls.is_empty()
                    && self.crow_controls.is_empty()
                    && self.tank_controls.is_empty()
                    && self.enemy_tank_controls.is_empty()
                    && self.spaceling_controls.is_empty()
                    && self.ship_controls.is_empty()
                    && self.enemy_ship_controls.is_empty()
                    && self.contra_controls.is_empty()
                    && self.bb_controls.is_empty()
                    && self.bb_p2_controls.is_empty()
                    && self.smb3_controls.is_empty()
                    && lf_empty
                    && self.smb2_controls.iter().all(|c| {
                        (-1000..=1000).contains(&c.move_x_milli)
                            && (-1000..=1000).contains(&c.move_y_milli)
                    })
            }
            CreatureTask::NesBubbleBobble => {
                let valid_bb = |c: &BubbleBobbleControls| (-1000..=1000).contains(&c.move_x_milli);
                let expected_p2 = match self.case {
                    CreatureCase::NesBubbleBobble(c)
                        if c.two_player() && self.reference != Some(Reference::Scripted) =>
                    {
                        expected
                    }
                    _ => 0,
                };
                let p2_ok = self.bb_p2_controls.len() == expected_p2
                    && self.bb_p2_controls.iter().all(valid_bb);
                self.bb_controls.len() == expected
                    && self.controls.is_empty()
                    && self.crow_controls.is_empty()
                    && self.tank_controls.is_empty()
                    && self.enemy_tank_controls.is_empty()
                    && self.spaceling_controls.is_empty()
                    && self.ship_controls.is_empty()
                    && self.enemy_ship_controls.is_empty()
                    && self.contra_controls.is_empty()
                    && self.smb2_controls.is_empty()
                    && self.smb3_controls.is_empty()
                    && lf_empty
                    && p2_ok
                    && self.bb_controls.iter().all(valid_bb)
            }
            CreatureTask::NesSmb3 => {
                self.smb3_controls.len() == expected
                    && self.controls.is_empty()
                    && self.crow_controls.is_empty()
                    && self.tank_controls.is_empty()
                    && self.enemy_tank_controls.is_empty()
                    && self.spaceling_controls.is_empty()
                    && self.ship_controls.is_empty()
                    && self.enemy_ship_controls.is_empty()
                    && self.contra_controls.is_empty()
                    && self.smb2_controls.is_empty()
                    && self.bb_controls.is_empty()
                    && self.bb_p2_controls.is_empty()
                    && lf_empty
                    && self.smb3_controls.iter().all(|c| {
                        (-1000..=1000).contains(&c.move_x_milli)
                            && (-1000..=1000).contains(&c.move_y_milli)
                    })
            }
            CreatureTask::NesLifeForce => {
                let valid_lf = |c: &LifeForceControls| {
                    (-1000..=1000).contains(&c.move_x_milli)
                        && (-1000..=1000).contains(&c.move_y_milli)
                };
                let expected_p2 = match self.case {
                    CreatureCase::NesLifeForce(c)
                        if c.two_player() && self.reference != Some(Reference::Scripted) =>
                    {
                        expected
                    }
                    _ => 0,
                };
                let p2_ok = self.lf_p2_controls.len() == expected_p2
                    && self.lf_p2_controls.iter().all(valid_lf);
                self.lf_controls.len() == expected
                    && self.controls.is_empty()
                    && self.crow_controls.is_empty()
                    && self.tank_controls.is_empty()
                    && self.enemy_tank_controls.is_empty()
                    && self.spaceling_controls.is_empty()
                    && self.ship_controls.is_empty()
                    && self.enemy_ship_controls.is_empty()
                    && self.contra_controls.is_empty()
                    && self.smb2_controls.is_empty()
                    && self.bb_controls.is_empty()
                    && self.bb_p2_controls.is_empty()
                    && self.smb3_controls.is_empty()
                    && p2_ok
                    && self.lf_controls.iter().all(valid_lf)
            }
            CreatureTask::ClockDuck
            | CreatureTask::NesFalling
            | CreatureTask::NesSmb
            | CreatureTask::NesSmbGym => {
                self.controls.len() == expected
                    && self.crow_controls.is_empty()
                    && self.tank_controls.is_empty()
                    && self.enemy_tank_controls.is_empty()
                    && self.spaceling_controls.is_empty()
                    && self.ship_controls.is_empty()
                    && self.enemy_ship_controls.is_empty()
                    && self.contra_controls.is_empty()
                    && self.smb2_controls.is_empty()
                    && self.bb_controls.is_empty()
                    && self.bb_p2_controls.is_empty()
                    && self.smb3_controls.is_empty()
                    && lf_empty
                    && self
                        .controls
                        .iter()
                        .all(|c| (-1000..=1000).contains(&c.move_milli))
            }
        };
        if !terminal
            || self.decision_ticks != DECISION_TICKS
            || !controls_ok
            || self.score != Score::of_for_case(self.progress, self.case)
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

#[allow(clippy::too_many_arguments)]
pub(crate) fn record_visit_behavior(
    task: CreatureTask,
    behavior: &mut VisitBehavior,
    observation: &spacewars_ai::c3::CreatureObservation,
    secondary_posture: bool,
    has_physical_ledge: bool,
    wall_slide_ticks: u32,
    wall_jumps: u32,
    controls: DuckControls,
    prev_jump: &mut bool,
) {
    let grounded = observation.self_goal[18] > 0.5;
    behavior.active_ticks = behavior.active_ticks.saturating_add(1);
    behavior.run_ticks += u32::from(controls.run);
    behavior.jump_ticks += u32::from(controls.jump);
    behavior.dive_ticks += u32::from(controls.dive);
    behavior.left_move_ticks += u32::from(creature_task::is_left_move_active(
        task,
        controls.move_milli,
    ));
    behavior.ledge_ticks += u32::from(secondary_posture);
    behavior.wall_slide_ticks = behavior.wall_slide_ticks.max(wall_slide_ticks);
    behavior.wall_jumps = behavior.wall_jumps.max(wall_jumps);
    behavior.airborne_ticks += u32::from(!grounded);
    if controls.jump && !*prev_jump {
        behavior.jump_presses += 1;
        behavior.grounded_jump_presses +=
            u32::from(grounded || (has_physical_ledge && secondary_posture));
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
    run_model_with_rom(case, model, capture, None)
}

pub fn run_model_with_rom(
    case: impl Into<CreatureCase>,
    model: &C3Genome,
    capture: bool,
    smb_rom: Option<std::sync::Arc<engine_nes::CartridgeImage>>,
) -> Result<Visit, EvolutionError> {
    run_model_with_rom_and_smb_sim(case, model, capture, smb_rom, false)
}

/// Runs `model` on `case`, optionally using Cadence's fast `Sketch` backend
/// for verified 1-screen Small-Mario `NesSmbGym` rooms when `use_sketch` is
/// true. Callers MUST pass `capture = false` when `use_sketch` is true; replay
/// traces for playback and archival must always come from real NES episodes.
pub fn run_model_with_rom_and_smb_sim(
    case: impl Into<CreatureCase>,
    model: &C3Genome,
    capture: bool,
    smb_rom: Option<std::sync::Arc<engine_nes::CartridgeImage>>,
    use_sketch: bool,
) -> Result<Visit, EvolutionError> {
    let case = case.into();
    let capture = capture && !use_sketch;
    let body = case.body_profile();
    let has_physical_ledge = case.task() == CreatureTask::ClockDuck;
    model.binding().bind(&body).map_err(EvolutionError)?;
    let mut episode = CreatureEpisode::new_with_rom_and_smb_sim(
        case,
        EpisodeDriver::External,
        smb_rom,
        use_sketch,
    )
    .map_err(EvolutionError)?;
    let sensor = episode
        .shared_sensor()
        .map_err(|e| EvolutionError(e.into()))?;
    if episode.supports_second_seat() {
        // 2-Player Co-Op NES (Bubble Bobble or Life Force): two instances of
        // the same genome with independent recurrent states piloting P1 & P2.
        let mut p1_obs = Default::default();
        let mut p2_obs = Default::default();
        let mut p1_state = C3State::default();
        let mut p2_state = C3State::default();
        let mut behavior = VisitBehavior::default();
        let mut prev_jump = false;
        let mut p1_action = CreatureAction::neutral_for(case.task());
        let mut p2_action = CreatureAction::neutral_for(case.task());
        let mut bb_p1_trace = Vec::new();
        let mut bb_p2_trace = Vec::new();
        let mut lf_p1_trace = Vec::new();
        let mut lf_p2_trace = Vec::new();
        let mut invalid_decisions = 0_u32;
        let progress = loop {
            if episode
                .progress()
                .tick
                .is_multiple_of(u64::from(DECISION_TICKS))
            {
                if episode.controls_active() {
                    episode
                        .observation_into(&sensor, &mut p1_obs)
                        .map_err(|e| EvolutionError(e.into()))?;
                    let (p1_raw, p1_len) = model
                        .infer_actions(&p1_obs, &mut p1_state)
                        .map_err(|e| EvolutionError(e.to_string()))?;
                    let (next_p1, inv_p1) = CreatureAction::decode(&p1_raw[..p1_len], &body);
                    p1_action = next_p1;
                    invalid_decisions += u32::from(inv_p1);
                    record_visit_behavior(
                        case.task(),
                        &mut behavior,
                        &p1_obs,
                        episode.secondary_posture(),
                        false,
                        0,
                        0,
                        p1_action.as_telemetry_controls(),
                        &mut prev_jump,
                    );

                    episode
                        .enemy_observation_into(&sensor, &mut p2_obs)
                        .map_err(|e| EvolutionError(e.into()))?;
                    let (p2_raw, p2_len) = model
                        .infer_actions(&p2_obs, &mut p2_state)
                        .map_err(|e| EvolutionError(e.to_string()))?;
                    let (next_p2, inv_p2) = CreatureAction::decode(&p2_raw[..p2_len], &body);
                    p2_action = next_p2;
                    invalid_decisions += u32::from(inv_p2);
                }
                if capture {
                    match (p1_action, p2_action) {
                        (CreatureAction::BubbleBobble(c1), CreatureAction::BubbleBobble(c2)) => {
                            bb_p1_trace.push(c1);
                            bb_p2_trace.push(c2);
                        }
                        (CreatureAction::LifeForce(c1), CreatureAction::LifeForce(c2)) => {
                            lf_p1_trace.push(c1);
                            lf_p2_trace.push(c2);
                        }
                        _ => {}
                    }
                }
            }
            let progress = episode
                .step_headless_action_pair(p1_action, p2_action)
                .map_err(|e| EvolutionError(e.into()))?;
            if progress.outcome.is_some() {
                break progress;
            }
        };
        return Ok(Visit {
            case,
            reference: None,
            progress,
            score: Score::of_for_case(progress, case),
            invalid_decisions,
            decision_ticks: DECISION_TICKS,
            controls: Vec::new(),
            crow_controls: Vec::new(),
            tank_controls: Vec::new(),
            enemy_tank_controls: Vec::new(),
            spaceling_controls: Vec::new(),
            ship_controls: Vec::new(),
            enemy_ship_controls: Vec::new(),
            contra_controls: Vec::new(),
            smb2_controls: Vec::new(),
            bb_controls: bb_p1_trace,
            bb_p2_controls: bb_p2_trace,
            smb3_controls: Vec::new(),
            lf_controls: lf_p1_trace,
            lf_p2_controls: lf_p2_trace,
            behavior: (behavior.active_ticks > 0).then_some(behavior),
        });
    }
    let mut observation = Default::default();
    let mut state = C3State::default();
    let mut prev_jump = false;
    run(episode, case, None, capture, |episode, behavior| {
        episode
            .observation_into(&sensor, &mut observation)
            .map_err(|e| EvolutionError(e.into()))?;
        let (output, action_count) = model
            .infer_actions(&observation, &mut state)
            .map_err(|e| EvolutionError(e.to_string()))?;
        let (action, invalid) = CreatureAction::decode(&output[..action_count], &body);
        record_visit_behavior(
            case.task(),
            behavior,
            &observation,
            episode.secondary_posture(),
            has_physical_ledge,
            episode.wall_slide_ticks(),
            episode.wall_jumps(),
            action.as_telemetry_controls(),
            &mut prev_jump,
        );
        behavior.blast_knocks = behavior.blast_knocks.max(episode.blast_knocks());
        Ok((action, invalid))
    })
}

/// Runs a head-to-head Clock Tank duel where `model` pilots `own_slot` and
/// `opponent` pilots `enemy_slot` synchronously inside the same `HostedDuel`.
/// When `capture` is true, both `tank_controls` and `enemy_tank_controls` are
/// recorded for deterministic dual-seat replay.
pub fn run_model_against_tank(
    case: impl Into<CreatureCase>,
    model: &C3Genome,
    opponent: &C3Genome,
    capture: bool,
) -> Result<Visit, EvolutionError> {
    let case = case.into();
    let CreatureCase::ClockTank(tank_case) = case else {
        return Err(EvolutionError(
            "Head-to-head tank duel requires a ClockTank case".into(),
        ));
    };
    let body = case.body_profile();
    model.binding().bind(&body).map_err(EvolutionError)?;
    opponent.binding().bind(&body).map_err(EvolutionError)?;
    let mut episode = CreatureEpisode::new_tank_with_opponent(
        tank_case,
        EpisodeDriver::External,
        TankOpponentDriver::External,
    )
    .map_err(|e| EvolutionError(e.into()))?;
    let sensor = episode
        .shared_sensor()
        .map_err(|e| EvolutionError(e.into()))?;
    let mut own_obs = Default::default();
    let mut enemy_obs = Default::default();
    let mut own_state = C3State::default();
    let mut enemy_state = C3State::default();
    let mut behavior = VisitBehavior::default();
    let mut prev_jump = false;
    let mut own_ctrl = TankControls::default();
    let mut enemy_ctrl = TankControls::default();
    let mut tank_trace = Vec::new();
    let mut enemy_tank_trace = Vec::new();
    let mut invalid_decisions = 0u32;

    let progress = loop {
        if episode
            .progress()
            .tick
            .is_multiple_of(u64::from(DECISION_TICKS))
        {
            if episode.controls_active() {
                episode
                    .observation_into(&sensor, &mut own_obs)
                    .map_err(|e| EvolutionError(e.into()))?;
                let own_out = model
                    .infer(&own_obs, &mut own_state)
                    .map_err(|e| EvolutionError(e.to_string()))?;
                let own_decision = TankControls::decode(&own_out, &body);
                own_ctrl = own_decision.controls;
                invalid_decisions += u32::from(own_decision.invalid);
                record_visit_behavior(
                    case.task(),
                    &mut behavior,
                    &own_obs,
                    episode.secondary_posture(),
                    false,
                    0,
                    0,
                    CreatureAction::Tank(own_ctrl).as_telemetry_controls(),
                    &mut prev_jump,
                );

                episode
                    .enemy_observation_into(&sensor, &mut enemy_obs)
                    .map_err(|e| EvolutionError(e.into()))?;
                let enemy_out = opponent
                    .infer(&enemy_obs, &mut enemy_state)
                    .map_err(|e| EvolutionError(e.to_string()))?;
                enemy_ctrl = TankControls::decode(&enemy_out, &body).controls;
            }
            if capture {
                tank_trace.push(own_ctrl);
                enemy_tank_trace.push(enemy_ctrl);
            }
        }
        let progress = episode
            .step_tank_pair(own_ctrl, enemy_ctrl)
            .map_err(|e| EvolutionError(e.into()))?;
        if progress.outcome.is_some() {
            break progress;
        }
    };

    Ok(Visit {
        case,
        reference: None,
        progress,
        score: Score::of_for_case(progress, case),
        invalid_decisions,
        decision_ticks: DECISION_TICKS,
        controls: Vec::new(),
        crow_controls: Vec::new(),
        tank_controls: tank_trace,
        enemy_tank_controls: enemy_tank_trace,
        spaceling_controls: Vec::new(),
        ship_controls: Vec::new(),
        enemy_ship_controls: Vec::new(),
        contra_controls: Vec::new(),
        smb2_controls: Vec::new(),
        bb_controls: Vec::new(),
        bb_p2_controls: Vec::new(),
        smb3_controls: Vec::new(),
        lf_controls: Vec::new(),
        lf_p2_controls: Vec::new(),
        behavior: behavior.finish(&episode),
    })
}

/// Runs a head-to-head Spacewars Ship dogfight where `model` pilots seat 0 and
/// `opponent` pilots seat 1 synchronously inside the same `ShipTrainingEpisode`.
/// When `capture` is true, both `ship_controls` and `enemy_ship_controls` are
/// recorded for deterministic dual-seat replay.
pub fn run_model_against_ship(
    case: impl Into<CreatureCase>,
    model: &C3Genome,
    opponent: &C3Genome,
    capture: bool,
) -> Result<Visit, EvolutionError> {
    let case = case.into();
    let CreatureCase::SpacewarsShip(ship_case) = case else {
        return Err(EvolutionError(
            "Head-to-head ship duel requires a SpacewarsShip case".into(),
        ));
    };
    let body = case.body_profile();
    model.binding().bind(&body).map_err(EvolutionError)?;
    opponent.binding().bind(&body).map_err(EvolutionError)?;
    let mut episode = CreatureEpisode::new_ship_with_opponent(
        ship_case,
        EpisodeDriver::External,
        ShipOpponentDriver::External,
    )
    .map_err(|e| EvolutionError(e.into()))?;
    let sensor = episode
        .shared_sensor()
        .map_err(|e| EvolutionError(e.into()))?;
    let mut own_obs = Default::default();
    let mut enemy_obs = Default::default();
    let mut own_state = C3State::default();
    let mut enemy_state = C3State::default();
    let mut behavior = VisitBehavior::default();
    let mut prev_jump = false;
    let mut own_ctrl = ShipControls::default();
    let mut enemy_ctrl = ShipControls::default();
    let mut ship_trace = Vec::new();
    let mut enemy_ship_trace = Vec::new();
    let mut invalid_decisions = 0u32;

    let progress = loop {
        if episode
            .progress()
            .tick
            .is_multiple_of(u64::from(DECISION_TICKS))
        {
            if episode.controls_active() {
                episode
                    .observation_into(&sensor, &mut own_obs)
                    .map_err(|e| EvolutionError(e.into()))?;
                let own_out = model
                    .infer_ship(&own_obs, &mut own_state)
                    .map_err(|e| EvolutionError(e.to_string()))?;
                let own_decision = ShipControls::decode(&own_out, &body);
                own_ctrl = own_decision.controls;
                invalid_decisions += u32::from(own_decision.invalid);
                record_visit_behavior(
                    case.task(),
                    &mut behavior,
                    &own_obs,
                    episode.secondary_posture(),
                    false,
                    0,
                    0,
                    CreatureAction::Ship(own_ctrl).as_telemetry_controls(),
                    &mut prev_jump,
                );

                if episode
                    .enemy_observation_into(&sensor, &mut enemy_obs)
                    .is_ok()
                {
                    let enemy_out = opponent
                        .infer_ship(&enemy_obs, &mut enemy_state)
                        .map_err(|e| EvolutionError(e.to_string()))?;
                    enemy_ctrl = ShipControls::decode(&enemy_out, &body).controls;
                } else {
                    enemy_ctrl = ShipControls::default();
                }
            }
            if capture {
                ship_trace.push(own_ctrl);
                enemy_ship_trace.push(enemy_ctrl);
            }
        }
        let progress = episode
            .step_ship_pair(own_ctrl, enemy_ctrl)
            .map_err(|e| EvolutionError(e.into()))?;
        if progress.outcome.is_some() {
            break progress;
        }
    };

    Ok(Visit {
        case,
        reference: None,
        progress,
        score: Score::of_for_case(progress, case),
        invalid_decisions,
        decision_ticks: DECISION_TICKS,
        controls: Vec::new(),
        crow_controls: Vec::new(),
        tank_controls: Vec::new(),
        enemy_tank_controls: Vec::new(),
        spaceling_controls: Vec::new(),
        ship_controls: ship_trace,
        enemy_ship_controls: enemy_ship_trace,
        contra_controls: Vec::new(),
        smb2_controls: Vec::new(),
        bb_controls: Vec::new(),
        bb_p2_controls: Vec::new(),
        smb3_controls: Vec::new(),
        lf_controls: Vec::new(),
        lf_p2_controls: Vec::new(),
        behavior: (behavior.active_ticks > 0).then_some(behavior),
    })
}

pub fn run_reference(
    case: impl Into<CreatureCase>,
    policy: Reference,
    capture: bool,
) -> Result<Visit, EvolutionError> {
    run_reference_with_rom(case, policy, capture, None)
}

pub fn run_reference_with_rom(
    case: impl Into<CreatureCase>,
    policy: Reference,
    capture: bool,
    nes_rom: Option<std::sync::Arc<engine_nes::CartridgeImage>>,
) -> Result<Visit, EvolutionError> {
    let case = case.into();
    let body = case.body_profile();
    let driver = match policy {
        Reference::Scripted => EpisodeDriver::Scripted,
        Reference::Random => EpisodeDriver::External,
    };
    let mut episode =
        CreatureEpisode::new_with_rom(case, driver, nes_rom).map_err(EvolutionError)?;
    let mut draws = EvolutionDraws::new(
        case.seed(),
        0,
        usize::from(case.entrance_right()),
        b"clock_duck_random_controls_v1",
    );
    if episode.supports_second_seat() && policy == Reference::Random {
        let mut p1_action = CreatureAction::neutral_for(case.task());
        let mut p2_action = CreatureAction::neutral_for(case.task());
        let mut bb_p1_trace = Vec::new();
        let mut bb_p2_trace = Vec::new();
        let mut lf_p1_trace = Vec::new();
        let mut lf_p2_trace = Vec::new();
        let mut invalid_decisions = 0_u32;
        let n = body.action_width();
        let progress = loop {
            if episode
                .progress()
                .tick
                .is_multiple_of(u64::from(DECISION_TICKS))
            {
                if episode.controls_active() {
                    let mut p1_raw = [0.0_f32; spacewars_ai::c3::MAX_ACTIONS];
                    for slot in &mut p1_raw[..n] {
                        *slot = draws.signed();
                    }
                    let (next_p1, inv_p1) = CreatureAction::decode(&p1_raw[..n], &body);
                    p1_action = next_p1;
                    invalid_decisions += u32::from(inv_p1);

                    let mut p2_raw = [0.0_f32; spacewars_ai::c3::MAX_ACTIONS];
                    for slot in &mut p2_raw[..n] {
                        *slot = draws.signed();
                    }
                    let (next_p2, inv_p2) = CreatureAction::decode(&p2_raw[..n], &body);
                    p2_action = next_p2;
                    invalid_decisions += u32::from(inv_p2);
                }
                if capture {
                    match (p1_action, p2_action) {
                        (CreatureAction::BubbleBobble(c1), CreatureAction::BubbleBobble(c2)) => {
                            bb_p1_trace.push(c1);
                            bb_p2_trace.push(c2);
                        }
                        (CreatureAction::LifeForce(c1), CreatureAction::LifeForce(c2)) => {
                            lf_p1_trace.push(c1);
                            lf_p2_trace.push(c2);
                        }
                        _ => {}
                    }
                }
            }
            let progress = episode
                .step_headless_action_pair(p1_action, p2_action)
                .map_err(|e| EvolutionError(e.into()))?;
            if progress.outcome.is_some() {
                break progress;
            }
        };
        return Ok(Visit {
            case,
            reference: Some(policy),
            progress,
            score: Score::of_for_case(progress, case),
            invalid_decisions,
            decision_ticks: DECISION_TICKS,
            controls: Vec::new(),
            crow_controls: Vec::new(),
            tank_controls: Vec::new(),
            enemy_tank_controls: Vec::new(),
            spaceling_controls: Vec::new(),
            ship_controls: Vec::new(),
            enemy_ship_controls: Vec::new(),
            contra_controls: Vec::new(),
            smb2_controls: Vec::new(),
            bb_controls: bb_p1_trace,
            bb_p2_controls: bb_p2_trace,
            smb3_controls: Vec::new(),
            lf_controls: lf_p1_trace,
            lf_p2_controls: lf_p2_trace,
            behavior: None,
        });
    }
    run(episode, case, Some(policy), capture, |_, _| {
        let mut output = [0.0_f32; spacewars_ai::c3::MAX_ACTIONS];
        let n = body.action_width();
        for slot in &mut output[..n] {
            *slot = draws.signed();
        }
        Ok(CreatureAction::decode(&output[..n], &body))
    })
}

fn run(
    mut episode: CreatureEpisode,
    case: CreatureCase,
    reference: Option<Reference>,
    capture: bool,
    mut decide: impl FnMut(
        &CreatureEpisode,
        &mut VisitBehavior,
    ) -> Result<(CreatureAction, bool), EvolutionError>,
) -> Result<Visit, EvolutionError> {
    let mut behavior = VisitBehavior::default();
    let mut action = CreatureAction::neutral_for(case.task());
    let mut trace = Vec::new();
    let mut crow_trace = Vec::new();
    let mut tank_trace = Vec::new();
    let mut spaceling_trace = Vec::new();
    let mut ship_trace = Vec::new();
    let mut contra_trace = Vec::new();
    let mut smb2_trace = Vec::new();
    let mut bb_trace = Vec::new();
    let mut smb3_trace = Vec::new();
    let mut lf_trace = Vec::new();
    let mut invalid_decisions = 0;
    let progress = loop {
        if episode
            .progress()
            .tick
            .is_multiple_of(u64::from(DECISION_TICKS))
            && reference != Some(Reference::Scripted)
        {
            if episode.controls_active() {
                let (next, invalid) = decide(&episode, &mut behavior)?;
                action = next;
                invalid_decisions += u32::from(invalid);
            }
            if capture {
                match action {
                    CreatureAction::Creature(c) => trace.push(c),
                    CreatureAction::Crow(c) => crow_trace.push(c),
                    CreatureAction::Tank(c) => tank_trace.push(c),
                    CreatureAction::Spaceling(c) => spaceling_trace.push(c),
                    CreatureAction::Ship(c) => ship_trace.push(c),
                    CreatureAction::Contra(c) => contra_trace.push(c),
                    CreatureAction::Smb2(c) => smb2_trace.push(c),
                    CreatureAction::BubbleBobble(c) => bb_trace.push(c),
                    CreatureAction::Smb3(c) => smb3_trace.push(c),
                    CreatureAction::LifeForce(c) => lf_trace.push(c),
                }
            }
        }
        let progress = episode.step_headless_action(action);
        if progress.outcome.is_some() {
            break progress;
        }
    };
    Ok(Visit {
        case,
        reference,
        progress,
        score: Score::of_for_case(progress, case),
        invalid_decisions,
        decision_ticks: DECISION_TICKS,
        controls: trace,
        crow_controls: crow_trace,
        tank_controls: tank_trace,
        enemy_tank_controls: Vec::new(),
        spaceling_controls: spaceling_trace,
        ship_controls: ship_trace,
        enemy_ship_controls: Vec::new(),
        contra_controls: contra_trace,
        smb2_controls: smb2_trace,
        bb_controls: bb_trace,
        bb_p2_controls: Vec::new(),
        smb3_controls: smb3_trace,
        lf_controls: lf_trace,
        lf_p2_controls: Vec::new(),
        behavior: behavior.finish(&episode),
    })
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
    evaluate_held_out_for_task_with_rom(task, model, seed, count, pattern, pool, None)
}

/// Scores a genome, the scripted reference and random play on qualification courses
/// using an explicitly validated external NES ROM when supplied.
pub fn evaluate_held_out_for_task_with_rom(
    task: CreatureTask,
    model: &C3Genome,
    seed: u64,
    count: usize,
    pattern: Option<CoursePattern>,
    pool: Option<&EpisodePool>,
    nes_rom: Option<std::sync::Arc<engine_nes::CartridgeImage>>,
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
            CreatureTask::ClockCrow
            | CreatureTask::ClockTank
            | CreatureTask::Spaceling
            | CreatureTask::SpacewarsShip
            | CreatureTask::NesFalling
            | CreatureTask::NesSmb
            | CreatureTask::NesSmbGym
            | CreatureTask::NesContra
            | CreatureTask::NesSmb2
            | CreatureTask::NesBubbleBobble
            | CreatureTask::NesSmb3
            | CreatureTask::NesLifeForce => task.curriculum_tiers(),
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
        candidate: suite(&cases, pool, |case| {
            run_model_with_rom(case, model, false, nes_rom.clone())
        })?,
        scripted: suite(&cases, pool, |case| {
            run_reference_with_rom(case, Reference::Scripted, false, nes_rom.clone())
        })?,
        random: suite(&cases, pool, |case| {
            run_reference_with_rom(case, Reference::Random, false, nes_rom.clone())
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
