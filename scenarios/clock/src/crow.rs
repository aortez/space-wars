//! Cheap resident visitors: a crow alone or, now and then, a flock of up to
//! [`MAX_CROWS`], each with a body in the run's arena. No wall-clock
//! sampling. Perch feet use the same lit-cell geometry as rendering, and a
//! visit brings a perch body for each column its crows may land on. A
//! tree offers its own living leader, with no extra body under the crow.
pub(crate) mod body;
mod environment;
pub mod episode;
pub(crate) mod flight;
pub(crate) mod joust;
mod polar;
mod water_tolerance;
pub(crate) use engine_common::ClockCrowPhase as Phase;
use engine_common::{ClockCrowState, ClockCrowWaterTolerance, ClockEventKind};
use engine_core::Vec2;
use engine_rapier::world::PhysicsWorld;
pub(crate) use environment::Environment;
pub(crate) use joust::PlayerCrow;
pub(crate) use water_tolerance::WaterTolerance;
#[cfg(test)]
mod behavior_tests;
pub(crate) use flight::Flight;
use rand::{Rng, SeedableRng, rngs::StdRng};

use crate::{
    DIGIT_SLOT_COUNT, SegmentRepresentation, SegmentState, evergreen::Treetop, layout::Layout,
};

/// A visit's times are the crow's own, at its pace: a visit lasts 22 s at the
/// old pull. Ordinarily a flight gets 8 s and the way out 5. A trip to a
/// treetop can use the remaining visit for the descent and climb out.
pub const CROW_TICKS: u64 = flight::ticks(22 * 60);
/// The most crows one visit holds.
pub const MAX_CROWS: usize = engine_common::CLOCK_MAX_CROWS;
const MAX_FLIGHT_TICKS: u64 = flight::ticks(8 * 60);
const EXIT_TICKS: u64 = flight::ticks(5 * 60);
/// By this age every crow of a visit has started for home.
pub(crate) const DEADLINE: u64 = CROW_TICKS - EXIT_TICKS;
/// A peck, 28 ticks at the old pull, and the part of it the head is down
/// for, 12 to 20 ticks in, as the crow is drawn. A crow on the ground pecks
/// twice.
pub(crate) const PECK_PERIOD: u64 = flight::ticks(28);
pub(crate) const HEAD_DOWN: std::ops::Range<u64> = flight::ticks(12)..flight::ticks(20);
const PECK_TICKS: u64 = 2 * PECK_PERIOD;
const GROUND_VISIT_CHANCE: f64 = 0.2;
const HOP_TICKS: u64 = flight::ticks(28);
/// How long a crow that has come down looks around before it moves on, 50 to
/// 120 ticks at the old pull, and the least it has looked before it
/// considers a trip down from the face, 30.
const LOOK_TICKS: std::ops::RangeInclusive<u64> = flight::ticks(50)..=flight::ticks(120);
const EXCURSION_LOOK_TICKS: u64 = flight::ticks(30);
/// The columns a crow may perch on: six in each digit's grid.
pub(crate) const PERCH_COLUMNS: usize = DIGIT_SLOT_COUNT * 6;
/// How far the feet may be from the spot they come down to, across and up
/// or down, in pitches, for the crow to stand there.
const SPOT_REACH: f32 = 0.35;
const SPOT_DEPTH: f32 = 0.25;
/// How far a standing crow may be pushed across, in pitches, before it has
/// been knocked off its spot.
const KNOCKED_OFF: f32 = 0.5;
/// How often an admission brings a flock instead of a crow alone.
const FLOCK_CHANCE: f64 = 0.25;
/// The salt of the stream that decides how many crows a visit brings,
/// "flocksiz".
const FLOCK_SALT: u64 = 0x666c_6f63_6b73_697a;
/// The room a crow takes up, in pitches: across, its silhouette's 1.47 and a
/// sliver more, and up and down, its height of 1.16 and a sliver more. No
/// crow of a visit chooses a spot within its room across of another, at any
/// height, so each reads on its own, and a crow in flight follows only one
/// within its room up or down, in its lane.
const ROOM_ACROSS: f32 = 1.6;
const ROOM_UP: f32 = 1.2;
/// How far behind the crow before it each crow of a flock comes in, in
/// pitches.
const ENTRY_GAP: f32 = 2.4;
/// How far ahead, in pitches, a crow in flight looks for another flying
/// the same way in its lane.
const FOLLOW_RANGE: f32 = 3.0;
/// The gap, in pitches, a crow keeps behind another it follows: more than its
/// room across, since it is slow to brake and comes in closer than it aims.
const FOLLOW_GAP: f32 = 2.0;
/// How fast across, in pitches a second, a crow ahead flies while it cruises,
/// 4 at the old pull. One slower is slowing to come down or climbing out, and
/// a crow behind passes it rather than wait at its back.
const FOLLOW_SPEED: f32 = 4.0 * flight::PACE;
/// How quickly a crow closes on the gap it keeps behind another, per second
/// of the distance it has still to close, 4 at the old pull.
const CLOSING_RATE: f32 = 4.0 * flight::PACE;
/// How fast across, in pitches a second, a crow flies for it to face the way
/// it goes and to follow another, 0.2 at the old pull.
const TURNING: f32 = 0.2 * flight::PACE;
/// The most a flock's entry lanes rise above the cruising height, in
/// pitches, where the canopy leaves room.
const LANE_RISE: f32 = 0.9;
/// The share of that rise each crow of a flock comes in at, by its place in
/// the flock's line.
const LANES: [f32; MAX_CROWS] = [0.0, 0.6, 0.25, 1.0];

#[derive(Debug, Clone, Copy)]
pub(crate) struct Perch {
    pub(crate) key: [u8; 3],
    pub(crate) feet: Vec2,
}

#[derive(Debug, Clone, Copy)]
enum Target {
    Digit(Perch),
    Tree(Treetop),
    Ground(Vec2),
}

impl Target {
    fn feet(self) -> Vec2 {
        match self {
            Self::Digit(p) => p.feet,
            Self::Tree(p) => p.feet,
            Self::Ground(p) => p,
        }
    }
    fn key(self) -> Option<[u8; 3]> {
        match self {
            Self::Digit(p) => Some(p.key),
            Self::Ground(_) | Self::Tree(_) => None,
        }
    }
}

/// The room a visit's other crows take up: the columns of the spots they are
/// going to and of where they are, until each has gone. A crow chooses no
/// perch or spot on the ground there, so no two crows of a visit come down on
/// or beside each other, or into a column another is climbing out of or
/// coming down through. How they move tells a crow in flight which to follow.
#[derive(Clone, Copy, Default)]
pub(crate) struct Claimed {
    /// Where each other crow is going, by member.
    targets: [Option<Vec2>; MAX_CROWS],
    /// Where each other crow is, by member.
    positions: [Option<Vec2>; MAX_CROWS],
    /// How each other crow is moving, by member.
    velocities: [Option<Vec2>; MAX_CROWS],
}

impl Claimed {
    /// What the crows of `crows` other than `member` have claimed.
    fn by_others(crows: &[Option<Crow>; MAX_CROWS], member: usize) -> Self {
        let other = |index: usize| crows[index].as_ref().filter(|_| index != member);
        Self {
            targets: std::array::from_fn(|index| other(index).and_then(Crow::destination)),
            positions: std::array::from_fn(|index| other(index).map(|crow| crow.position)),
            velocities: std::array::from_fn(|index| other(index).map(|crow| crow.flight.velocity)),
        }
    }

    /// The most speed across that a crow at `position`, flying with
    /// `velocity`, may ask for so that it keeps [`FOLLOW_GAP`] behind each
    /// other crow cruising ahead of it in its lane, the same way: that crow's
    /// speed, and a closing speed that falls to nothing as the gap does, or
    /// less once it is too close. A crow coming the other way, standing, or
    /// slowing to come down or climbing out, or out of its lane, it passes.
    fn following(self, position: Vec2, velocity: Vec2, layout: Layout) -> f32 {
        let mut limit = f32::INFINITY;
        if velocity.x.abs() < layout.pitch * TURNING {
            return limit;
        }
        for (at, moving) in self.positions.iter().zip(self.velocities) {
            let (Some(at), Some(moving)) = (at, moving) else {
                continue;
            };
            let gap = (at.x - position.x) * velocity.x.signum();
            if moving.x * velocity.x <= 0.0
                || moving.x.abs() < layout.pitch * FOLLOW_SPEED
                || gap <= 0.0
                || gap > layout.pitch * FOLLOW_RANGE
                || (at.y - position.y).abs() >= layout.pitch * ROOM_UP
            {
                continue;
            }
            let closing = (gap - layout.pitch * FOLLOW_GAP) * CLOSING_RATE;
            limit = limit.min((moving.x.abs() + closing).max(0.0));
        }
        limit
    }

    /// Whether a crow standing with its feet at `feet` would crowd another
    /// crow of the visit: be within [`ROOM_ACROSS`] of the spot that crow is
    /// going to, or of where it is, at any height, since each climbs out of
    /// its spot and comes down to it through the column above it.
    fn crowds(self, feet: Vec2, layout: Layout) -> bool {
        self.targets
            .iter()
            .chain(&self.positions)
            .flatten()
            .any(|at| (at.x - feet.x).abs() < layout.pitch * ROOM_ACROSS)
    }
}

/// Only the upper silhouette in each of the 24 digit columns is landable.
/// This excludes hidden lower bars and keeps flight descents clear of digits.
fn perches(
    layout: Layout,
    segments: &[SegmentState],
    event: Option<ClockEventKind>,
) -> [Option<Perch>; PERCH_COLUMNS] {
    perches_with_standing(layout, segments, event, None)
}

/// Standing-cell-aware version of [`perches`]: when `standing` supplies a
/// damaged digit's remaining standing cell mask (during Tanks), unaffected
/// columns on that digit stay perchable while knocked-loose cells drop out.
pub(crate) fn perches_with_standing(
    layout: Layout,
    segments: &[SegmentState],
    event: Option<ClockEventKind>,
    standing: Option<[Option<crate::fonts::CellMask>; DIGIT_SLOT_COUNT]>,
) -> [Option<Perch>; PERCH_COLUMNS] {
    let mut result: [Option<Perch>; PERCH_COLUMNS] = [None; PERCH_COLUMNS];
    if matches!(
        event,
        Some(
            ClockEventKind::Falling
                | ClockEventKind::Meltdown
                | ClockEventKind::DigitSlide
                | ClockEventKind::CellSwap
                | ClockEventKind::Marquee
                | ClockEventKind::Explosion
                | ClockEventKind::Coins
                | ClockEventKind::NewYear
        )
    ) {
        return result;
    }
    for segment in segments
        .iter()
        .filter(|s| s.lit && s.representation == SegmentRepresentation::Anchored)
    {
        if standing
            .and_then(|s| s[usize::from(segment.id.digit_slot)])
            .is_some()
        {
            continue;
        }
        for cell in segment.cells() {
            let index = usize::from(segment.id.digit_slot) * 6 + cell.x as usize;
            let feet = layout.cell_center(segment.id, cell)
                + Vec2::new(0.0, layout.pitch * body::CELL_HALF_PITCH);
            if result[index].is_none_or(|old| feet.y > old.feet.y) {
                result[index] = Some(Perch {
                    key: [segment.id.digit_slot, cell.x as u8, cell.y as u8],
                    feet,
                });
            }
        }
    }
    if let Some(standing) = standing {
        for (slot, mask) in standing.into_iter().enumerate() {
            let Some(mask) = mask else {
                continue;
            };
            for cell in mask.cells() {
                let index = slot * 6 + cell.x as usize;
                let feet = layout.slot_cell_center(slot, cell)
                    + Vec2::new(0.0, layout.pitch * body::CELL_HALF_PITCH);
                if result[index].is_none_or(|old| feet.y > old.feet.y) {
                    result[index] = Some(Perch {
                        key: [slot as u8, cell.x as u8, cell.y as u8],
                        feet,
                    });
                }
            }
        }
    }
    result
}

/// Top lit anchored (or Tanks-standing) perch foot positions for digit `slot`,
/// ordered left to right.
pub(crate) fn digit_perches(
    layout: Layout,
    segments: &[SegmentState],
    event: Option<ClockEventKind>,
    standing: Option<[Option<crate::fonts::CellMask>; DIGIT_SLOT_COUNT]>,
    slot: usize,
) -> Vec<Vec2> {
    if slot >= DIGIT_SLOT_COUNT {
        return Vec::new();
    }
    let all = perches_with_standing(layout, segments, event, standing);
    let start = slot * 6;
    all[start..start + 6]
        .iter()
        .flatten()
        .map(|perch| perch.feet)
        .collect()
}

/// Minimum post-step velocity jump and resulting speed (in pitches/s) that
/// latches a brief startled tumble after a hard physical knock (such as a tank
/// shell direct hit, close blast gust, or flying debris strike).
const KNOCK_DELTA_PITCH: f32 = 1.8;
const KNOCK_SPEED_PITCH: f32 = 2.2;
/// How many 60 Hz ticks a knocked crow tumbles before its wings catch air and
/// steer cleanly back to a perch or off-stage.
const KNOCK_TICKS: u8 = 22;

/// One crow of a visit: where it is, what it is doing, and its own random
/// stream, temperament and wetness.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DirectedCrowMode {
    Perch,
    Peck,
    Exit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectedCrowEmote {
    Hop,
    Flap,
    Look,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CrowStepOutcome {
    Active,
    DepartedPhysically,
    TimedOut,
}

pub(crate) struct Crow {
    layout: Layout,
    visit_id: u64,
    /// The crow's identity in its visit, which it keeps when others leave.
    member: u8,
    body: body::Bird,
    /// Ticks since the visit was admitted. Strictly monotonic for the life of
    /// the crow.
    age: u64,
    /// Automatic departure deadline (normally [`DEADLINE`]), extended when a
    /// director releases a long-held crow without rewinding [`Self::age`].
    leave_deadline: u64,
    /// Hard visit envelope (normally [`CROW_TICKS`]), extended when a director
    /// commands an exit or releases a long-held crow.
    hard_deadline: u64,
    pub phase: Phase,
    pub phase_tick: u64,
    pub position: Vec2,
    pub facing_right: bool,
    target: Option<Target>,
    from: Vec2,
    to: Vec2,
    duration: u64,
    /// How far above the cruising height the crow comes in: its lane in its
    /// flock's line, and none for a crow alone.
    lane: f32,
    rng: StdRng,
    hops: u32,
    escapes: u32,
    pub flight: Flight,
    excursion_attempted: bool,
    ground_visits: u32,
    pecks: u32,
    wetness: f32,
    water_tolerance: WaterTolerance,
    wet_departures: u32,
    on_snow: bool,
    /// Active executive director override for this scripted crow, if any.
    directed_mode: Option<DirectedCrowMode>,
    /// Lease identity of the currently tracked executive directive, if any.
    directed_lease_id: Option<u64>,
    /// Optional facing override while landed under a director lease.
    directed_face: Option<bool>,
    /// One-shot expressive beat requested by an active director lease.
    directed_emote: Option<DirectedCrowEmote>,
    /// Remaining ticks of an expressive perched wing-flare display.
    directed_flap_ticks: u32,
    /// Remaining ticks of an expressive perched forward look-lean display.
    directed_look_ticks: u32,
    /// Velocity driven into the previous physics step, used to detect external
    /// physical knocks (e.g. tank shells or blast shockwaves).
    last_driven_velocity: Option<Vec2>,
    /// Remaining ticks of a startled tumble after a hard physical knock.
    knocked_ticks: u8,
}

impl Crow {
    /// Crow `member` of a visit, setting out for one of `candidates` that
    /// `environment` leaves it. It comes in from the left if `from_left`
    /// says so, as a flock's later crows come in from the side the first
    /// drew; a crow without it draws its side.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        layout: Layout,
        seed: u64,
        visit_id: u64,
        member: usize,
        water_tolerance: ClockCrowWaterTolerance,
        candidates: &[Option<Perch>; PERCH_COLUMNS],
        environment: Environment<'_>,
        from_left: Option<bool>,
    ) -> Self {
        let mut rng = StdRng::seed_from_u64(seed);
        let facing_right = from_left.unwrap_or_else(|| rng.random_bool(0.5));
        let position = Vec2::new(
            if facing_right {
                layout.bounds_min.x - layout.pitch * 2.0
            } else {
                layout.bounds_max.x + layout.pitch * 2.0
            },
            Self::cruise_height(layout),
        );
        let mut visit = Self {
            layout,
            visit_id,
            member: u8::try_from(member).expect("a visit's crow"),
            body: body::crow(member),
            age: 0,
            leave_deadline: DEADLINE,
            hard_deadline: CROW_TICKS,
            phase: Phase::Entering,
            phase_tick: 0,
            position,
            facing_right,
            target: None,
            from: position,
            to: position,
            duration: MAX_FLIGHT_TICKS,
            lane: 0.0,
            rng,
            hops: 0,
            escapes: 0,
            flight: Flight::default(),
            excursion_attempted: false,
            ground_visits: 0,
            pecks: 0,
            wetness: 0.0,
            water_tolerance: WaterTolerance::new(water_tolerance, seed),
            wet_departures: 0,
            on_snow: false,
            directed_mode: None,
            directed_lease_id: None,
            directed_face: None,
            directed_emote: None,
            directed_flap_ticks: 0,
            directed_look_ticks: 0,
            last_driven_velocity: None,
            knocked_ticks: 0,
        };
        let target = visit.choose(candidates, false, environment);
        if let Some(target) = target {
            visit.travel(Target::Digit(target), Phase::Entering);
        } else {
            visit.leave();
        }
        visit
    }

    fn cruise_height(layout: Layout) -> f32 {
        // Fly above the tallest possible digit, with room for raised wings.
        // Keeping this relative to the face avoids enormous portrait detours.
        (layout.pitch * 5.2).min(Self::ceiling(layout))
    }

    /// The highest a crow's feet go while it crosses the face, which leaves
    /// room under the canopy for its raised wings.
    fn ceiling(layout: Layout) -> f32 {
        layout.canopy_y - layout.pitch * 1.6 - 1.7
    }

    /// How far a flock's entry lanes may rise above the cruising height: as
    /// far as the ceiling leaves room, up to [`LANE_RISE`] pitches.
    fn lane_rise(layout: Layout) -> f32 {
        (Self::ceiling(layout) - Self::cruise_height(layout)).clamp(0.0, layout.pitch * LANE_RISE)
    }

    /// The height the crow crosses the face at: its lane on the way in, and
    /// the cruising height every crow keeps after that.
    fn cruise(&self) -> f32 {
        Self::cruise_height(self.layout)
            + if self.phase == Phase::Entering {
                self.lane
            } else {
                0.0
            }
    }

    /// Moves the crow back to `place` in its flock's line on the way in, that
    /// many gaps further out than the first, and up into a lane `lane` above
    /// the cruising height. It sets out from there as it would have from the
    /// first place.
    fn line_up(&mut self, place: usize, lane: f32) {
        let outward = self.position.x.signum();
        self.position += Vec2::new(outward * place as f32 * ENTRY_GAP * self.layout.pitch, lane);
        self.lane = lane;
        self.from = self.position;
        self.flight.retarget(self.position, false, self.layout);
    }

    fn choose(
        &mut self,
        candidates: &[Option<Perch>; PERCH_COLUMNS],
        nearby: bool,
        environment: Environment<'_>,
    ) -> Option<Perch> {
        self.choose_filtered(candidates, nearby, environment, true)
            .or_else(|| {
                environment
                    .spider
                    .is_some()
                    .then(|| self.choose_filtered(candidates, nearby, environment, false))
                    .flatten()
            })
    }

    fn choose_filtered(
        &mut self,
        candidates: &[Option<Perch>; PERCH_COLUMNS],
        nearby: bool,
        environment: Environment<'_>,
        avoid_spider: bool,
    ) -> Option<Perch> {
        let mut count = 0;
        let mut selected = None;
        for candidate in candidates.iter().flatten().copied() {
            if self.target.and_then(Target::key) == Some(candidate.key)
                || environment.claimed.crowds(candidate.feet, self.layout)
                || environment.wet_feet(candidate.feet, self.layout, self.water_tolerance)
                || (avoid_spider && environment.spider_crowds(candidate.feet, self.layout))
            {
                continue;
            }
            // Same-level adjacent blocks make readable, short two-footed hops,
            // measured from the perch the crow stands on.
            let delta = candidate.feet - self.to;
            if nearby && (delta.y.abs() > 0.01 || delta.x.abs() > self.layout.pitch * 2.1) {
                continue;
            }
            count += 1;
            if self.rng.random_range(0..count) == 0 {
                selected = Some(candidate);
            }
        }
        selected
    }

    /// Whether a crow that has found nowhere to go has somewhere all the
    /// same, but for the room the visit's other crows take up: a perch other
    /// than its own that is dry enough for it.
    fn crowded_out(
        &self,
        candidates: &[Option<Perch>; PERCH_COLUMNS],
        environment: Environment<'_>,
    ) -> bool {
        candidates.iter().flatten().any(|candidate| {
            self.target.and_then(Target::key) != Some(candidate.key)
                && !environment.wet_feet(candidate.feet, self.layout, self.water_tolerance)
        })
    }

    fn travel(&mut self, target: Target, phase: Phase) {
        let grounded = matches!(self.phase, Phase::Perched | Phase::Pecking);
        self.target = Some(target);
        self.from = self.position;
        self.to = target.feet();
        self.facing_right = self.to.x >= self.from.x;
        self.phase = phase;
        self.phase_tick = 0;
        self.duration = if phase == Phase::Hopping {
            HOP_TICKS
        } else {
            MAX_FLIGHT_TICKS
        };
        if phase != Phase::Hopping {
            self.flight.retarget(self.position, grounded, self.layout);
        }
    }

    fn treetop(&self) -> Option<Treetop> {
        match self.target {
            Some(Target::Tree(top)) => Some(top),
            _ => None,
        }
    }

    /// Wing pose while airborne or during an active perched wing-flare emote.
    pub fn wing_pose(&self) -> Option<f32> {
        (matches!(self.phase, Phase::Entering | Phase::Flying | Phase::Leaving)
            || self.directed_flap_ticks > 0)
            .then_some(self.flight.wing)
    }

    /// From a treetop (or during a directed perched `look` beat) the crow leans
    /// curiously forward.
    pub fn lean(&self) -> f32 {
        if self.directed_look_ticks > 0 && matches!(self.phase, Phase::Perched | Phase::Pecking) {
            let t = (45 - self.directed_look_ticks) as f32 / 45.0;
            return libm::sinf(std::f32::consts::PI * t).powi(2);
        }
        if self.phase == Phase::Perched && self.treetop().is_some() {
            let t = self.phase_tick as f32 / self.duration as f32;
            libm::sinf(std::f32::consts::PI * t).powi(2)
        } else {
            0.0
        }
    }

    /// Steers a scripted crow toward an arbitrary world-space point `point`
    /// without respawning or disturbing sibling birds. `peck` distinguishes
    /// `Perch` (`Phase::Perched`) from `Peck` (`Phase::Pecking`).
    ///
    /// Chase hysteresis applies only to updates of the same moving-actor `Peck`
    /// lease so a pecking crow completes its active strike cycle while a target
    /// actor drifts a meter or two, whereas static targets and replacement
    /// leases outside `arrival_radius` reposition promptly.
    pub(crate) fn direct_to_point(
        &mut self,
        point: Vec2,
        peck: bool,
        lease_id: Option<u64>,
        moving_target: bool,
        arrival_radius: f32,
    ) {
        let mode = if peck {
            DirectedCrowMode::Peck
        } else {
            DirectedCrowMode::Perch
        };
        let same_lease = lease_id.is_some() && self.directed_lease_id == lease_id;
        self.directed_mode = Some(mode);
        self.directed_lease_id = lease_id;
        let desired_landed_phase = if peck { Phase::Pecking } else { Phase::Perched };
        let tol = arrival_radius.clamp(0.25, 2.0);
        let same_target = (self.to - point).length_squared() <= tol.min(1.0).powi(2);
        let already_landed = matches!(self.phase, Phase::Perched | Phase::Pecking)
            && (self.position - point).length_squared() <= tol * tol;
        let dist_sq = (self.position - point).length_squared();
        let chase_r = arrival_radius.max(1.0);
        let pecking_in_chase_band = peck
            && moving_target
            && same_lease
            && self.phase == Phase::Pecking
            && (dist_sq <= chase_r * chase_r
                || (self.phase_tick < PECK_PERIOD && dist_sq <= (chase_r + 2.0).powi(2)));
        let hopping_in_place =
            self.phase == Phase::Hopping && (self.to - point).length_squared() <= 4.0;
        if same_target && hopping_in_place {
            return;
        }
        if pecking_in_chase_band {
            return;
        }
        if same_target && already_landed {
            if self.phase != desired_landed_phase {
                self.phase = desired_landed_phase;
                self.phase_tick = 0;
                self.duration = if peck { PECK_TICKS } else { *LOOK_TICKS.end() };
            }
            return;
        }
        let grounded = matches!(self.phase, Phase::Perched | Phase::Pecking);
        // Only restart a full Climb->Cross->Land arc when taking off from a
        // perch, leaving another phase, or climbing up to a substantially
        // higher target. While already flying toward a moving or lower target,
        // update `self.to` smoothly so the bird never climbs back to the
        // ceiling mid-descent.
        let need_retarget = grounded
            || self.phase != Phase::Flying
            || point.y > self.position.y + self.layout.pitch * 1.5;
        self.target = Some(Target::Ground(point));
        self.to = point;
        if self.knocked_ticks > 0 {
            return;
        }
        let short_level_hop = grounded
            && (point.y - self.position.y).abs() <= self.layout.pitch * 0.35
            && (point.x - self.position.x).abs() <= self.layout.pitch * 2.1;
        if need_retarget {
            self.from = self.position;
            self.facing_right = point.x >= self.position.x;
            self.phase_tick = 0;
            if short_level_hop {
                self.phase = Phase::Hopping;
                self.duration = HOP_TICKS;
            } else {
                self.phase = Phase::Flying;
                self.duration = self.hard_deadline.saturating_sub(self.age).max(180);
                self.flight.retarget(self.position, grounded, self.layout);
            }
        }
    }

    pub(crate) fn direct_face(&mut self, right: Option<bool>) {
        self.directed_face = right;
        if let Some(facing_right) = right
            && matches!(self.phase, Phase::Perched | Phase::Pecking)
        {
            self.facing_right = facing_right;
        }
    }

    pub(crate) fn direct_emote(&mut self, emote: DirectedCrowEmote) {
        self.directed_emote = Some(emote);
    }

    pub(crate) fn direct_exit(&mut self, right: bool) {
        self.directed_mode = Some(DirectedCrowMode::Exit);
        self.directed_lease_id = None;
        self.directed_face = None;
        self.directed_emote = None;
        self.directed_flap_ticks = 0;
        self.directed_look_ticks = 0;
        // Give a directed exit full physical time to climb off any perch or
        // floor spot and fly cleanly past the frame without rewinding `age`.
        let exit_window = EXIT_TICKS.saturating_mul(2);
        self.hard_deadline = self.hard_deadline.max(self.age.saturating_add(exit_window));
        if self.phase != Phase::Leaving || self.facing_right != right {
            self.facing_right = right;
            self.leave();
            self.duration = self.duration.max(exit_window);
        } else {
            self.duration = self
                .duration
                .max(self.phase_tick.saturating_add(exit_window));
        }
    }

    /// Releases an external director override and clears its synthetic target
    /// so the next `synchronize` immediately replans an autonomous perch.
    pub(crate) fn clear_directed(&mut self) {
        if self.directed_mode.take().is_some() {
            self.directed_lease_id = None;
            self.directed_face = None;
            self.directed_emote = None;
            self.directed_flap_ticks = 0;
            self.directed_look_ticks = 0;
            // Keep `self.age` strictly monotonic and extend the separate
            // automatic deadlines so a released crow gets a graceful autonomous
            // transition instead of expiring on the next tick.
            self.leave_deadline = self
                .leave_deadline
                .max(self.age.saturating_add(flight::ticks(5 * 60)));
            self.hard_deadline = self
                .hard_deadline
                .max(self.leave_deadline.saturating_add(EXIT_TICKS));
            let grounded = matches!(self.phase, Phase::Perched | Phase::Pecking);
            self.target = None;
            self.phase = Phase::Flying;
            self.phase_tick = 0;
            self.to = self.position;
            self.from = self.position;
            self.flight.retarget(self.position, grounded, self.layout);
        }
    }

    fn leave(&mut self) {
        let grounded = matches!(self.phase, Phase::Perched | Phase::Pecking);
        let from_tree = self.treetop().is_some();
        if from_tree {
            self.facing_right = self.position.x > 0.0;
        }
        self.target = None;
        self.from = self.position;
        self.to = Vec2::new(
            if self.facing_right {
                self.layout.bounds_max.x + self.layout.pitch * 2.0
            } else {
                self.layout.bounds_min.x - self.layout.pitch * 2.0
            },
            Self::cruise_height(self.layout),
        );
        self.phase = Phase::Leaving;
        self.phase_tick = 0;
        self.duration = if from_tree {
            self.hard_deadline.saturating_sub(self.age).max(EXIT_TICKS)
        } else {
            EXIT_TICKS
        };
        self.flight.retarget(self.position, grounded, self.layout);
    }

    /// React to support changes even in a zero-dt control/read synchronization.
    /// Position and age remain frozen until an actual simulation tick.
    #[cfg(test)]
    pub fn synchronize(
        &mut self,
        segments: &[SegmentState],
        event: Option<ClockEventKind>,
        environment: Environment<'_>,
    ) {
        self.synchronize_with_standing(segments, event, None, environment);
    }

    pub(crate) fn synchronize_with_standing(
        &mut self,
        segments: &[SegmentState],
        event: Option<ClockEventKind>,
        standing: Option<[Option<crate::fonts::CellMask>; DIGIT_SLOT_COUNT]>,
        environment: Environment<'_>,
    ) {
        if self.phase == Phase::Leaving || self.directed_mode.is_some() {
            return;
        }
        let candidates = perches_with_standing(self.layout, segments, event, standing);
        let valid = self.target.is_some_and(|target| match target {
            Target::Digit(p) => {
                candidates.iter().flatten().any(|c| c.key == p.key)
                    && (self.phase == Phase::Perched
                        || !environment.wet_feet(p.feet, self.layout, self.water_tolerance))
            }
            Target::Tree(old) => {
                let Some(top) = environment
                    .treetops
                    .into_iter()
                    .flatten()
                    .find(|t| t.body == old.body && self.clear_above(t.feet, &candidates))
                else {
                    return false;
                };
                self.to = top.feet;
                self.target = Some(Target::Tree(top));
                self.phase == Phase::Perched
                    || !environment.wet_feet(top.feet, self.layout, self.water_tolerance)
            }
            Target::Ground(p) => {
                candidates.iter().any(Option::is_some)
                    && environment.ground_available
                    && (self.phase == Phase::Pecking
                        || (!environment.wet_feet(p, self.layout, self.water_tolerance)
                            && (!self.water_tolerance.avoids_spray
                                || environment.spray(p, self.layout) == 0.0)))
            }
        });
        if !valid {
            self.escape(&candidates, environment);
        }
    }

    /// Pecking and a visit to the treetop are the last stop. Otherwise
    /// try another digit when a support gives way.
    fn escape(
        &mut self,
        candidates: &[Option<Perch>; PERCH_COLUMNS],
        environment: Environment<'_>,
    ) {
        self.escapes += 1;
        if self.phase == Phase::Pecking || self.treetop().is_some() {
            self.leave();
            return;
        }
        let nearby = matches!(self.target, Some(Target::Ground(_)))
            .then(|| {
                let pick = |avoid_spider: bool| {
                    candidates
                        .iter()
                        .flatten()
                        .copied()
                        .filter(|p| {
                            !environment.claimed.crowds(p.feet, self.layout)
                                && !environment.wet_feet(p.feet, self.layout, self.water_tolerance)
                                && (!avoid_spider
                                    || !environment.spider_crowds(p.feet, self.layout))
                        })
                        .min_by(|a, b| {
                            let cost = |p: Perch| {
                                (p.feet.x - self.position.x).abs()
                                    + (Self::cruise_height(self.layout) - p.feet.y).abs() * 2.0
                            };
                            cost(*a).total_cmp(&cost(*b))
                        })
                };
                pick(true).or_else(|| environment.spider.is_some().then(|| pick(false)).flatten())
            })
            .flatten();
        if let Some(target) = nearby.or_else(|| self.choose(candidates, false, environment)) {
            self.travel(Target::Digit(target), Phase::Flying);
        } else {
            self.leave();
        }
    }

    fn clear_above(&self, feet: Vec2, candidates: &[Option<Perch>; PERCH_COLUMNS]) -> bool {
        // The disc and a lit cell each reach 0.4 pitches to either side.
        // Leave a little room for the leading shoot to sway.
        let clearance = self.layout.pitch * (body::RADIUS_PITCH + body::CELL_HALF_PITCH + 0.05);
        candidates.iter().any(Option::is_some)
            && candidates
                .iter()
                .flatten()
                .all(|p| (feet.x - p.feet.x).abs() > clearance)
    }

    /// Only the first crow of a visit heads for a tree. A clear column
    /// serves for both the landing and the climb out.
    fn try_tree(
        &mut self,
        segments: &[SegmentState],
        event: Option<ClockEventKind>,
        standing: Option<[Option<crate::fonts::CellMask>; DIGIT_SLOT_COUNT]>,
        environment: Environment<'_>,
    ) -> bool {
        if self.member != 0
            || environment.treetops.iter().all(Option::is_none)
            || self.age + MAX_FLIGHT_TICKS + *LOOK_TICKS.end() > self.leave_deadline
        {
            return false;
        }
        let candidates = perches_with_standing(self.layout, segments, event, standing);
        let top = environment
            .treetops
            .into_iter()
            .flatten()
            .filter(|t| {
                self.clear_above(t.feet, &candidates)
                    && !environment.claimed.crowds(t.feet, self.layout)
                    && !environment.wet_feet(t.feet, self.layout, self.water_tolerance)
            })
            .min_by(|a, b| {
                (a.feet.x - self.position.x)
                    .abs()
                    .total_cmp(&(b.feet.x - self.position.x).abs())
            });
        let Some(top) = top else {
            return false;
        };
        self.travel(Target::Tree(top), Phase::Flying);
        // Portrait banks lie well below the face. Spend spare visit time
        // on the descent, leaving a look around and the flight home.
        self.duration = self
            .leave_deadline
            .saturating_sub(self.age)
            .saturating_sub(*LOOK_TICKS.end());
        true
    }

    fn try_excursion(
        &mut self,
        segments: &[SegmentState],
        event: Option<ClockEventKind>,
        standing: Option<[Option<crate::fonts::CellMask>; DIGIT_SLOT_COUNT]>,
        environment: Environment<'_>,
    ) -> bool {
        if self.excursion_attempted {
            return false;
        }
        self.excursion_attempted = true;
        if self.try_tree(segments, event, standing, environment) {
            return true;
        }
        // Allow the full approach timeout and two pecks before the ordinary
        // departure deadline, which already reserves the exit's time.
        let available = self.leave_deadline.saturating_sub(self.age);
        // A tall layout must still allow a climb from the floor, at 5 pitches
        // a second at the old pull, and a short crossing offscreen, 1.5 s,
        // within that exit window.
        let exit_seconds = (Self::cruise_height(self.layout) - self.layout.floor_y)
            / (self.layout.pitch * 5.0 * flight::PACE)
            + 1.5 / flight::PACE;
        if exit_seconds > EXIT_TICKS as f32 / 60.0
            || MAX_FLIGHT_TICKS + PECK_TICKS > available
            || !self.rng.random_bool(GROUND_VISIT_CHANCE)
        {
            return false;
        }
        let spots = environment.ground_spots(self.layout, self.water_tolerance);
        if let Some(target) = spots
            .into_iter()
            .flatten()
            .filter(|spot| {
                !environment.claimed.crowds(*spot, self.layout)
                    && !environment.spider_crowds(*spot, self.layout)
            })
            .min_by(|a, b| {
                (a.x - self.position.x)
                    .abs()
                    .total_cmp(&(b.x - self.position.x).abs())
            })
        {
            self.travel(Target::Ground(target), Phase::Flying);
            return true;
        }
        false
    }

    /// Where the crow is going: the feet of the perch or the spot on the
    /// ground it has chosen, if it has one.
    pub fn destination(&self) -> Option<Vec2> {
        self.target.map(Target::feet)
    }

    /// Puts the crow's body in the arena where the visit starts.
    pub fn enter(&self, world: &mut PhysicsWorld) {
        self.body
            .insert(world, self.position, self.flight.velocity, self.layout);
    }

    /// Takes the crow's body out of the arena, when it has left before the
    /// rest of its visit.
    fn exit(&self, world: &mut PhysicsWorld) {
        self.body.remove(world);
    }

    /// The crow's part of the tick before the arena's step: its body takes
    /// the velocity the crow chose.
    pub fn drive(&mut self, world: &mut PhysicsWorld) {
        self.last_driven_velocity = Some(self.flight.velocity);
        self.body.drive(world, self.flight.velocity);
    }

    /// The crow's tick after the arena's step. It reads its body back, reacts
    /// to what holds its feet and to what the face and the water do, and
    /// chooses the velocity its body takes into the next step. Returns true
    /// when the visit is over.
    #[cfg(test)]
    pub fn step(
        &mut self,
        segments: &[SegmentState],
        event: Option<ClockEventKind>,
        environment: Environment<'_>,
        world: &PhysicsWorld,
    ) -> bool {
        self.step_outcome(segments, event, environment, world) != CrowStepOutcome::Active
    }

    #[cfg(test)]
    pub(crate) fn step_outcome(
        &mut self,
        segments: &[SegmentState],
        event: Option<ClockEventKind>,
        environment: Environment<'_>,
        world: &PhysicsWorld,
    ) -> CrowStepOutcome {
        self.step_outcome_with_standing(segments, event, None, environment, world)
    }

    pub(crate) fn step_outcome_with_standing(
        &mut self,
        segments: &[SegmentState],
        event: Option<ClockEventKind>,
        standing: Option<[Option<crate::fonts::CellMask>; DIGIT_SLOT_COUNT]>,
        environment: Environment<'_>,
        world: &PhysicsWorld,
    ) -> CrowStepOutcome {
        let prev_driven = self.last_driven_velocity.take();
        if let Some((position, velocity)) = self.body.motion(world) {
            self.position = position;
            self.flight.velocity = velocity;
        }
        let knock_delta = prev_driven
            .map(|driven| (self.flight.velocity - driven).length())
            .unwrap_or(0.0);
        let knock_speed = self.flight.velocity.length();
        if knock_delta >= self.layout.pitch * KNOCK_DELTA_PITCH
            && knock_speed >= self.layout.pitch * KNOCK_SPEED_PITCH
        {
            self.handle_knock(
                &perches_with_standing(self.layout, segments, event, standing),
                environment,
            );
        }
        if self.knocked_ticks > 0 {
            return self.step_knocked();
        }
        let footing = self.body.footing(world, self.flight.gravity(self.layout));
        // A perch stays on its digit. Let the snow carry the crow above it
        // only while the actual disc has a load-bearing contact. No extra
        // perch is inserted under a pile, so a slip or thaw can evict it.
        let storm = matches!(
            event,
            Some(ClockEventKind::Snow | ClockEventKind::Evergreen)
        );
        let was_on_snow = self.on_snow;
        self.on_snow = storm && self.body.on_snow(world);
        if let Some(Target::Digit(p)) = self.target {
            if self.on_snow
                && self.position.y > p.feet.y
                && (self.position.x - p.feet.x).abs() < self.layout.pitch * SPOT_REACH
            {
                self.to.y = self.position.y;
            } else if was_on_snow {
                self.to.y = p.feet.y;
            }
        }
        self.synchronize_with_standing(segments, event, standing, environment);
        let held_on_stage = matches!(
            self.directed_mode,
            Some(DirectedCrowMode::Perch | DirectedCrowMode::Peck)
        );
        self.age += 1;
        if !held_on_stage {
            if self.age >= self.hard_deadline {
                return CrowStepOutcome::TimedOut;
            }
            if self.age >= self.leave_deadline && self.phase != Phase::Leaving {
                self.leave();
            }
        }
        let spray = environment.spray(self.position, self.layout);
        self.wetness = (self.wetness + spray / self.water_tolerance.soak_ticks
            - if spray == 0.0 { 1.0 / 180.0 } else { 0.0 })
        .clamp(0.0, 1.0);
        if self.phase != Phase::Leaving
            && (self.wetness >= 1.0
                || (matches!(self.phase, Phase::Perched | Phase::Pecking)
                    && environment.wet_feet(self.position, self.layout, self.water_tolerance)))
        {
            self.wet_departures += 1;
            self.leave();
        }
        self.phase_tick += 1;
        // A landing on a bare cell while falling bodies or projectiles share
        // the air (snow flakes, Night Sky meteorites, or Tanks shells/debris)
        // needs actual contact at the perch: a passing projectile or block is
        // not a perch, and being bumped off makes the crow startle and escape.
        let falling_bodies = storm
            || matches!(
                event,
                Some(ClockEventKind::NightSky | ClockEventKind::Tanks)
            );
        let supported = if let Some(top) = self.treetop() {
            self.body.on_wood(world, top.body)
        } else if matches!(self.target, Some(Target::Ground(_)))
            && event == Some(ClockEventKind::Tanks)
        {
            // Directed crows landing on sloped Scorched Earth hills rest on
            // curved terrain where the disc sits slightly above centerline y.
            footing || self.body.on_ground_support(world)
        } else {
            !falling_bodies
                || self.on_snow
                || self.target.is_some_and(|p| {
                    (self.position.y - p.feet().y).abs() < self.layout.pitch * 0.01
                })
        };
        let on_spot = self.on_spot_for(event);
        let slipped = (was_on_snow && !self.on_snow && !footing)
            || !supported
            || (falling_bodies && !on_spot);
        if matches!(self.phase, Phase::Perched | Phase::Pecking)
            && (slipped
                || self.knocked_off(footing)
                || (!held_on_stage
                    && self.directed_mode.is_none()
                    && environment.spider_too_close(self.position, self.layout)))
        {
            self.escape(
                &perches_with_standing(self.layout, segments, event, standing),
                environment,
            );
            return CrowStepOutcome::Active;
        }
        if self.phase == Phase::Pecking
            || (self.phase == Phase::Perched && self.treetop().is_some())
        {
            if self.phase == Phase::Pecking && self.phase_tick % PECK_PERIOD == flight::ticks(16) {
                self.pecks += 1;
            }
            if held_on_stage {
                if let Some(facing_right) = self.directed_face {
                    self.facing_right = facing_right;
                } else if let Some(facing_right) =
                    environment.spider_watch_facing(self.position, self.layout)
                {
                    self.facing_right = facing_right;
                }
                if self.apply_directed_landed_emote() {
                    return CrowStepOutcome::Active;
                }
                if self.phase_tick >= self.duration {
                    self.phase_tick = 0;
                }
                self.stand();
                return CrowStepOutcome::Active;
            }
            if let Some(facing_right) = environment.spider_watch_facing(self.position, self.layout)
            {
                self.facing_right = facing_right;
            }
            if self.phase_tick >= self.duration {
                // A ground or treetop excursion ends the visit.
                self.leave();
            } else {
                self.stand();
            }
            return CrowStepOutcome::Active;
        }
        if self.phase == Phase::Perched {
            if held_on_stage {
                if let Some(facing_right) = self.directed_face {
                    self.facing_right = facing_right;
                } else if let Some(facing_right) =
                    environment.spider_watch_facing(self.position, self.layout)
                {
                    self.facing_right = facing_right;
                }
                if self.apply_directed_landed_emote() {
                    return CrowStepOutcome::Active;
                }
                if self.phase_tick >= self.duration {
                    self.phase_tick = 0;
                }
                self.stand();
                return CrowStepOutcome::Active;
            }
            if let Some(facing_right) = environment.spider_watch_facing(self.position, self.layout)
            {
                self.facing_right = facing_right;
            }
            // Consider one excursion from the face after a short look around,
            // before spending the visit's time budget on additional hops.
            if self.phase_tick >= EXCURSION_LOOK_TICKS
                && self.try_excursion(segments, event, standing, environment)
            {
                return CrowStepOutcome::Active;
            }
            if self.phase_tick >= self.duration {
                let candidates = perches_with_standing(self.layout, segments, event, standing);
                if let Some(target) = self.choose_filtered(&candidates, true, environment, true) {
                    self.hops += 1;
                    self.travel(Target::Digit(target), Phase::Hopping);
                    self.hop();
                } else if let Some(target) =
                    self.choose_filtered(&candidates, false, environment, true)
                {
                    self.travel(Target::Digit(target), Phase::Flying);
                } else if environment.spider.is_some()
                    && let Some(target) =
                        self.choose_filtered(&candidates, true, environment, false)
                {
                    self.hops += 1;
                    self.travel(Target::Digit(target), Phase::Hopping);
                    self.hop();
                } else if environment.spider.is_some()
                    && let Some(target) =
                        self.choose_filtered(&candidates, false, environment, false)
                {
                    self.travel(Target::Digit(target), Phase::Flying);
                } else if self.crowded_out(&candidates, environment) {
                    // Every other perch is in the room of another crow of
                    // the visit for now. It looks around again before it
                    // tries once more, until the visit's deadline.
                    self.phase_tick = 0;
                    self.duration = self.rng.random_range(LOOK_TICKS);
                    self.stand();
                } else {
                    self.leave();
                }
            } else {
                self.stand();
            }
            return CrowStepOutcome::Active;
        }
        if self.phase == Phase::Hopping {
            if self.phase_tick < self.duration {
                self.hop();
            } else if on_spot && supported && (!falling_bodies || footing) {
                self.land();
            } else if let Some(target) = self.target {
                // Something stopped the hop short. The wings take it the rest
                // of the way.
                self.travel(target, Phase::Flying);
            }
            return CrowStepOutcome::Active;
        }
        let leaving = self.phase == Phase::Leaving;
        if footing {
            if !leaving && supported && on_spot && self.flight.touchdown(self.layout) {
                self.land();
                return CrowStepOutcome::Active;
            }
            // Retargeting or departure can interrupt a descent, and what the
            // feet came down on holds them: a perch, the floor or whatever
            // else is there. The wings start again from there. On its own
            // spot, a crow still too quick to stand settles first.
            if leaving || !on_spot {
                self.flight.retarget(self.position, true, self.layout);
            }
        }
        let limit = environment
            .claimed
            .following(self.position, self.flight.velocity, self.layout);
        // The controller aims 0.6 pitches below rigid supports. Leave
        // only 0.15 on flexible wood so the bird brakes before it bounces.
        let aim = if self.treetop().is_some() {
            self.to + Vec2::Y * (self.layout.pitch * (flight::LAND_DEPTH - 0.15))
        } else {
            self.to
        };
        self.flight.steer_within(
            self.position,
            aim,
            self.cruise(),
            self.layout,
            leaving,
            limit,
        );
        if self.flight.velocity.x.abs() > self.layout.pitch * TURNING {
            self.facing_right = self.flight.velocity.x > 0.0;
        }
        if leaving {
            if self.position.x < self.layout.bounds_min.x - self.layout.pitch * 1.5
                || self.position.x > self.layout.bounds_max.x + self.layout.pitch * 1.5
            {
                return CrowStepOutcome::DepartedPhysically;
            }
            if self.phase_tick >= self.duration {
                return CrowStepOutcome::TimedOut;
            }
            return CrowStepOutcome::Active;
        }
        if !held_on_stage && self.phase_tick >= self.duration {
            self.leave();
        }
        CrowStepOutcome::Active
    }

    /// Triggers any pending landed director emote (`Hop`, `Flap`, or `Look`)
    /// and animates active perched wing-flare / forward look-lean displays.
    fn apply_directed_landed_emote(&mut self) -> bool {
        if let Some(emote) = self.directed_emote.take() {
            match emote {
                DirectedCrowEmote::Hop => {
                    self.hops += 1;
                    self.from = self.position;
                    self.to = self.position;
                    self.phase = Phase::Hopping;
                    self.phase_tick = 0;
                    self.duration = HOP_TICKS;
                    self.hop();
                    return true;
                }
                DirectedCrowEmote::Flap => {
                    self.directed_flap_ticks = 36;
                }
                DirectedCrowEmote::Look => {
                    if self.directed_face.is_none() {
                        self.facing_right = !self.facing_right;
                    }
                    self.directed_look_ticks = 45;
                }
            }
        }
        if self.directed_flap_ticks > 0 {
            self.directed_flap_ticks -= 1;
            let phase = (36 - self.directed_flap_ticks) as f32 / 36.0;
            self.flight.wing = libm::sinf(phase * std::f32::consts::PI * 4.0);
        } else {
            self.flight.wing = 0.0;
        }
        if self.directed_look_ticks > 0 {
            self.directed_look_ticks -= 1;
        }
        false
    }

    /// Whether the feet are on the spot the crow is coming down to or
    /// standing on.
    fn on_spot(&self) -> bool {
        (self.position.x - self.to.x).abs() <= self.layout.pitch * SPOT_REACH
            && (self.position.y - self.to.y).abs() <= self.layout.pitch * SPOT_DEPTH
    }

    /// Like [`Self::on_spot`], plus curved-hillside tolerance when a directed
    /// crow lands on Scorched Earth terrain below the clock face (leaving digit
    /// perch tolerances unchanged).
    fn on_spot_for(&self, event: Option<ClockEventKind>) -> bool {
        if self.on_spot() {
            return true;
        }
        self.directed_mode.is_some()
            && event == Some(ClockEventKind::Tanks)
            && matches!(self.target, Some(Target::Ground(_)))
            && self.to.y < self.layout.face_origin.y
            && (self.position.x - self.to.x).abs() <= self.layout.pitch * 0.95
            && (self.position.y - self.to.y).abs() <= self.layout.pitch * 0.7
    }

    /// A standing crow that nothing holds up any more, and that has fallen or
    /// been pushed from its spot, was knocked off it.
    fn knocked_off(&self, footing: bool) -> bool {
        !footing
            && ((self.position.x - self.to.x).abs() > self.layout.pitch * KNOCKED_OFF
                || self.position.y < self.to.y - self.layout.pitch * SPOT_DEPTH)
    }

    fn begin_leaving_preserving_momentum(&mut self) {
        self.target = None;
        self.from = self.position;
        self.to = Vec2::new(
            if self.facing_right {
                self.layout.bounds_max.x + self.layout.pitch * 2.0
            } else {
                self.layout.bounds_min.x - self.layout.pitch * 2.0
            },
            Self::cruise_height(self.layout),
        );
        self.phase = Phase::Leaving;
        self.phase_tick = 0;
        self.duration = EXIT_TICKS;
        self.flight.retarget(self.position, false, self.layout);
    }

    /// Transitions a crow struck by a strong external impulse (shell hit,
    /// blast shockwave, or flying debris) into a brief startled tumble without
    /// wiping out its knocked momentum.
    fn handle_knock(
        &mut self,
        candidates: &[Option<Perch>; PERCH_COLUMNS],
        environment: Environment<'_>,
    ) {
        if self.knocked_ticks == 0 {
            self.escapes += 1;
        }
        self.knocked_ticks = KNOCK_TICKS;
        self.directed_emote = None;
        self.directed_flap_ticks = 0;
        self.directed_look_ticks = 0;
        let was_landed = matches!(self.phase, Phase::Perched | Phase::Pecking | Phase::Hopping);
        if self.directed_mode.is_some() {
            if was_landed {
                self.from = self.position;
                self.phase = Phase::Flying;
                self.phase_tick = 0;
                self.duration = self.hard_deadline.saturating_sub(self.age).max(180);
                self.flight.retarget(self.position, false, self.layout);
            }
            return;
        }
        if self.phase == Phase::Leaving {
            return;
        }
        if self.phase == Phase::Pecking || self.treetop().is_some() {
            self.begin_leaving_preserving_momentum();
            return;
        }
        if was_landed {
            if let Some(target) = self.choose(candidates, false, environment) {
                self.target = Some(Target::Digit(target));
                self.from = self.position;
                self.to = target.feet;
                self.phase = Phase::Flying;
                self.phase_tick = 0;
                self.duration = MAX_FLIGHT_TICKS;
                self.flight.retarget(self.position, false, self.layout);
            } else {
                self.begin_leaving_preserving_momentum();
            }
        }
    }

    /// Advances one tick of startled tumble while `knocked_ticks > 0`, letting
    /// the crow carry its knockback momentum under gravity and light air drag
    /// with frantic wing flails before normal flight recovery resumes.
    fn step_knocked(&mut self) -> CrowStepOutcome {
        self.knocked_ticks = self.knocked_ticks.saturating_sub(1);
        let held_on_stage = matches!(
            self.directed_mode,
            Some(DirectedCrowMode::Perch | DirectedCrowMode::Peck)
        );
        self.age += 1;
        if !held_on_stage {
            if self.age >= self.hard_deadline {
                return CrowStepOutcome::TimedOut;
            }
            if self.age >= self.leave_deadline && self.phase != Phase::Leaving {
                self.begin_leaving_preserving_momentum();
            }
        }
        self.phase_tick += 1;
        let gravity = self.flight.gravity(self.layout);
        self.flight.velocity.y -= gravity * flight::DT;
        let drag = (1.0 - 1.2 * flight::DT).max(0.0);
        self.flight.velocity *= drag;
        let headroom = (self.layout.bounds_max.y
            - self.layout.frame_width
            - self.layout.pitch * 1.6
            - self.position.y)
            .max(0.0);
        let safe_speed = (2.0 * gravity * 0.45 * headroom).sqrt();
        self.flight.velocity.y = self.flight.velocity.y.min(safe_speed);
        self.flight.wing = libm::sinf(f32::from(self.knocked_ticks) * 0.9);
        if self.flight.velocity.x.abs() > self.layout.pitch * TURNING {
            self.facing_right = self.flight.velocity.x > 0.0;
        }
        if self.phase == Phase::Leaving
            && (self.position.x < self.layout.bounds_min.x - self.layout.pitch * 1.5
                || self.position.x > self.layout.bounds_max.x + self.layout.pitch * 1.5)
        {
            return CrowStepOutcome::DepartedPhysically;
        }
        CrowStepOutcome::Active
    }

    /// Standing keeps the crow's weight on its feet, and whatever holds them
    /// takes it.
    fn stand(&mut self) {
        self.flight.velocity.y -= flight::gravity(self.layout) * flight::DT;
    }

    /// A hop is a short arc to the next perch: the legs and a flick of the
    /// wings carry the body along it, unless something is in the way.
    fn hop(&mut self) {
        self.flight.velocity = flight::hop(
            self.from,
            self.to,
            self.phase_tick,
            self.duration,
            self.position,
            self.layout,
        );
    }

    /// The feet are down on the spot the crow came to: it stands there,
    /// where the step left it, and looks about or pecks.
    fn land(&mut self) {
        self.flight = Flight::default();
        // Keep the bird's downward weight on its support from the very first
        // landed step so load-bearing footing stays true on sloped Tanks hills.
        self.stand();
        self.phase_tick = 0;
        let should_peck = match self.directed_mode {
            Some(DirectedCrowMode::Peck) => true,
            Some(DirectedCrowMode::Perch) => false,
            Some(DirectedCrowMode::Exit) | None => matches!(self.target, Some(Target::Ground(_))),
        };
        if should_peck {
            self.phase = Phase::Pecking;
            self.ground_visits += 1;
            self.duration = PECK_TICKS;
        } else {
            self.phase = Phase::Perched;
            if self.treetop().is_some() {
                self.facing_right = self.position.x < 0.0;
            }
            self.duration = self.rng.random_range(LOOK_TICKS);
        }
        if let Some(facing_right) = self.directed_face {
            self.facing_right = facing_right;
        }
    }

    pub fn diagnostics(&self) -> ClockCrowState {
        ClockCrowState {
            visit_id: self.visit_id,
            member: self.member,
            water_tolerance: self.water_tolerance.kind,
            phase: self.phase,
            phase_tick: self.phase_tick,
            age_ticks: self.age,
            position_milli: [self.position.x, self.position.y].map(|v| (v * 1000.0).round() as i32),
            facing_right: self.facing_right,
            target: self.target.and_then(Target::key),
            treetop_body: self.treetop().map(|p| p.body.entity.value()),
            ground_target_milli: self.target.and_then(|t| match t {
                Target::Ground(p) => Some([p.x, p.y].map(|v| (v * 1000.0).round() as i32)),
                Target::Digit(_) | Target::Tree(_) => None,
            }),
            ground_visits: self.ground_visits,
            pecks: self.pecks,
            wetness_milli: (self.wetness * 1000.0).round() as u16,
            wet_departures: self.wet_departures,
            hops: self.hops,
            escapes: self.escapes,
        }
    }
}

enum CrowVisitMode {
    Scripted {
        /// The crows by member, which stays a crow's identity when others leave:
        /// a crow that has left leaves its place empty.
        crows: [Option<Crow>; MAX_CROWS],
        perches: body::Perches,
    },
    Neural(Box<polar::NeuralCrowFlock>),
}

/// A visit of crows: one admission of up to [`MAX_CROWS`] birds, and the
/// perches (or solid digits for neural Joust flocks) they share. A flock comes
/// in together from one side, in a loose line, and then each crow goes its own
/// way: it has its own body, flight, target, random stream, temperament and
/// wetness, keeps out of the others' room, and leaves when it is done, and a
/// crow that has left is not replaced. The crows come with the visit and step
/// with it, so all that remain start for home by its deadline and none
/// outlasts it. The visit is over when its last crow has left.
pub(crate) struct CrowVisit {
    layout: Layout,
    seed: u64,
    visit_id: u64,
    water_tolerance: ClockCrowWaterTolerance,
    from_left: bool,
    departed_physically: [bool; MAX_CROWS],
    mode: CrowVisitMode,
}

impl CrowVisit {
    /// A visit of `size` crows. Its first crow takes `seed`, so that a visit
    /// of one is the crow that has always come, and each other crow takes a
    /// seed of its own derived from it. Each chooses where it is going in
    /// turn, out of the room of those before it. A flock then comes in from
    /// the side its first crow drew, led by the crow going furthest, so none
    /// overtakes another on the way in, and each of the rest comes in a gap
    /// further back than the one before it, in a lane of its own.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        layout: Layout,
        seed: u64,
        visit_id: u64,
        size: usize,
        water_tolerance: ClockCrowWaterTolerance,
        segments: &[SegmentState],
        event: Option<ClockEventKind>,
        standing: Option<[Option<crate::fonts::CellMask>; DIGIT_SLOT_COUNT]>,
        spider: Option<Vec2>,
    ) -> Self {
        assert!(
            (1..=MAX_CROWS).contains(&size),
            "a visit of one to {MAX_CROWS} crows, not {size}"
        );
        let candidates = perches_with_standing(layout, segments, event, standing);
        let mut crows = [const { None }; MAX_CROWS];
        let mut from_left = None;
        for member in 0..size {
            let environment = Environment {
                claimed: Claimed::by_others(&crows, member),
                spider,
                ..Environment::default()
            };
            let crow = Crow::new(
                layout,
                member_seed(seed, member),
                visit_id,
                member,
                water_tolerance,
                &candidates,
                environment,
                from_left,
            );
            from_left = Some(crow.position.x < 0.0);
            crows[member] = Some(crow);
        }
        let entered_left = from_left.unwrap_or(true);
        if let Some(from_left) = from_left.filter(|_| size > 1) {
            // How far in from the flock's side a crow is going; a crow with
            // nowhere to go crosses the whole face, so it leads.
            let reach = |member: usize| {
                crows[member]
                    .as_ref()
                    .and_then(Crow::destination)
                    .map_or(f32::INFINITY, |to| if from_left { to.x } else { -to.x })
            };
            let mut line: [usize; MAX_CROWS] = std::array::from_fn(|member| member);
            line[..size].sort_by(|a, b| reach(*b).total_cmp(&reach(*a)).then(a.cmp(b)));
            let rise = Crow::lane_rise(layout);
            for (place, member) in line[..size].iter().enumerate() {
                crows[*member]
                    .as_mut()
                    .expect("a crow of the flock")
                    .line_up(place, LANES[place] * rise);
            }
        }
        Self {
            layout,
            seed,
            visit_id,
            water_tolerance,
            from_left: entered_left,
            departed_physically: [false; MAX_CROWS],
            mode: CrowVisitMode::Scripted {
                crows,
                perches: body::Perches::default(),
            },
        }
    }

    pub fn visit_id(&self) -> u64 {
        self.visit_id
    }

    pub fn departed_physically(&self) -> [bool; MAX_CROWS] {
        self.departed_physically
    }

    pub fn is_brain_controlled(&self) -> bool {
        matches!(self.mode, CrowVisitMode::Neural(_))
    }

    pub fn active_members(&self) -> Vec<usize> {
        match &self.mode {
            CrowVisitMode::Scripted { crows, .. } => crows
                .iter()
                .enumerate()
                .filter_map(|(idx, crow)| crow.as_ref().map(|_| idx))
                .collect(),
            CrowVisitMode::Neural(flock) => flock.active_member_indices(),
        }
    }

    pub fn claim_for_brain(
        &mut self,
        world: &mut PhysicsWorld,
        segments: &[SegmentState],
        event: Option<ClockEventKind>,
        standing: Option<[Option<crate::fonts::CellMask>; DIGIT_SLOT_COUNT]>,
        ground_available: bool,
    ) -> bool {
        let members = match &mut self.mode {
            CrowVisitMode::Neural(_) => return true,
            CrowVisitMode::Scripted { crows, perches } => {
                let mut members = Vec::with_capacity(MAX_CROWS);
                for (idx, slot) in crows.iter_mut().enumerate() {
                    if let Some(crow) = slot.take() {
                        crow.exit(world);
                        members.push(idx);
                    }
                }
                perches.clear(world);
                members
            }
        };
        if members.is_empty() {
            return false;
        }
        let flock = polar::NeuralCrowFlock::new(
            self.layout,
            self.visit_id,
            self.seed,
            &members,
            self.from_left,
            self.water_tolerance,
            segments,
            event,
            standing,
            ground_available,
            world,
        );
        self.mode = CrowVisitMode::Neural(Box::new(flock));
        true
    }

    pub fn observe_member_with_goal_into(
        &self,
        member: usize,
        world: &PhysicsWorld,
        sensor: &engine_rapier::world::polar::PolarSensor,
        prev_controls: engine_common::brain_controls::CrowControls,
        goal_override: Option<(episode::StageKind, Vec2)>,
        out: &mut engine_rapier::world::polar::policy::CreatureObservation,
    ) -> Result<(), &'static str> {
        let CrowVisitMode::Neural(flock) = &self.mode else {
            return Err("crow visit is not brain-controlled");
        };
        flock.observe_member_with_goal_into(
            member,
            world,
            sensor,
            prev_controls,
            goal_override,
            out,
        )
    }

    pub(crate) fn direct_scripted_member(
        &mut self,
        member: usize,
        point: Vec2,
        peck: bool,
        lease_id: Option<u64>,
        moving_target: bool,
        arrival_radius: f32,
    ) -> bool {
        let CrowVisitMode::Scripted { crows, .. } = &mut self.mode else {
            return false;
        };
        let Some(crow) = crows.get_mut(member).and_then(Option::as_mut) else {
            return false;
        };
        crow.direct_to_point(point, peck, lease_id, moving_target, arrival_radius);
        true
    }

    pub(crate) fn set_neural_member_directed_goal(
        &mut self,
        member: usize,
        goal: Option<(episode::StageKind, Vec2)>,
    ) {
        if let CrowVisitMode::Neural(flock) = &mut self.mode
            && let Some(m) = flock.member_mut(member)
        {
            m.set_directed_goal(goal);
        }
    }

    pub(crate) fn direct_scripted_member_exit(&mut self, member: usize, right: bool) -> bool {
        let CrowVisitMode::Scripted { crows, .. } = &mut self.mode else {
            return false;
        };
        let Some(crow) = crows.get_mut(member).and_then(Option::as_mut) else {
            return false;
        };
        crow.direct_exit(right);
        true
    }

    pub(crate) fn direct_scripted_member_face(&mut self, member: usize, right: Option<bool>) {
        if let CrowVisitMode::Scripted { crows, .. } = &mut self.mode
            && let Some(crow) = crows.get_mut(member).and_then(Option::as_mut)
        {
            crow.direct_face(right);
        }
    }

    pub(crate) fn direct_scripted_member_emote(
        &mut self,
        member: usize,
        emote: DirectedCrowEmote,
    ) -> bool {
        let CrowVisitMode::Scripted { crows, .. } = &mut self.mode else {
            return false;
        };
        let Some(crow) = crows.get_mut(member).and_then(Option::as_mut) else {
            return false;
        };
        crow.direct_emote(emote);
        true
    }

    pub(crate) fn clear_scripted_member_direct(&mut self, member: usize) {
        if let CrowVisitMode::Scripted { crows, .. } = &mut self.mode
            && let Some(crow) = crows.get_mut(member).and_then(Option::as_mut)
        {
            crow.clear_directed();
        }
    }

    pub fn set_brain_controls(
        &mut self,
        member: usize,
        controls: engine_common::brain_controls::CrowControls,
    ) -> bool {
        let CrowVisitMode::Neural(flock) = &mut self.mode else {
            return false;
        };
        let Some(m) = flock.member_mut(member) else {
            return false;
        };
        m.crow.set_controls(controls);
        true
    }

    pub(crate) fn neural_crows(&self) -> Option<impl Iterator<Item = &PlayerCrow>> {
        match &self.mode {
            CrowVisitMode::Neural(flock) => Some(flock.members().map(|m| &m.crow)),
            CrowVisitMode::Scripted { .. } => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn has_autonomous_floor_stage(&self, member: usize) -> bool {
        match &self.mode {
            CrowVisitMode::Neural(flock) => flock.has_autonomous_floor_stage(member),
            CrowVisitMode::Scripted { .. } => false,
        }
    }

    #[cfg(test)]
    pub(crate) fn set_test_leave_deadline(&mut self, member: usize, deadline: u64) {
        if let CrowVisitMode::Scripted { crows, .. } = &mut self.mode
            && let Some(crow) = crows.get_mut(member).and_then(Option::as_mut)
        {
            crow.leave_deadline = deadline;
            crow.hard_deadline = crow.hard_deadline.max(deadline.saturating_add(EXIT_TICKS));
        }
    }

    /// Lightweight canonical-meter kinematics and active goal for live crow
    /// `member`: `(pos, vel, energy, optional (goal_kind, goal_pos))`.
    pub(crate) fn member_scene_kinematics(
        &self,
        member: usize,
    ) -> Option<(
        [f32; 2],
        [f32; 2],
        Option<f32>,
        Option<(&'static str, [f32; 2])>,
    )> {
        match &self.mode {
            CrowVisitMode::Scripted { crows, .. } => {
                let crow = crows.get(member)?.as_ref()?;
                let goal = crow.destination().map(|pos| ("perch", [pos.x, pos.y]));
                Some((
                    [crow.position.x, crow.position.y],
                    [crow.flight.velocity.x, crow.flight.velocity.y],
                    None,
                    goal,
                ))
            }
            CrowVisitMode::Neural(flock) => flock.member_scene_kinematics(member),
        }
    }

    /// The scripted crows that have not left, by member.
    pub fn crows(&self) -> impl Iterator<Item = &Crow> {
        let slice: &[Option<Crow>] = match &self.mode {
            CrowVisitMode::Scripted { crows, .. } => crows.as_slice(),
            CrowVisitMode::Neural(_) => &[],
        };
        slice.iter().flatten()
    }

    /// The scripted crow with the lowest member of those that have not left.
    #[cfg(test)]
    pub fn first(&self) -> &Crow {
        self.crows()
            .next()
            .expect("a visit holds a crow until it is over")
    }

    /// The scripted crow with the lowest member of those that have not left, to
    /// change.
    #[cfg(test)]
    pub fn first_mut(&mut self) -> &mut Crow {
        let CrowVisitMode::Scripted { crows, .. } = &mut self.mode else {
            panic!("first_mut is only valid on scripted crow visits");
        };
        crows
            .iter_mut()
            .flatten()
            .next()
            .expect("a visit holds a crow until it is over")
    }

    #[cfg(test)]
    pub fn take_first(&mut self) -> Crow {
        let CrowVisitMode::Scripted { crows, .. } = &mut self.mode else {
            panic!("take_first is only valid on scripted crow visits");
        };
        crows[0].take().expect("a visit holds crow 0")
    }

    /// How many perches the visit has placed in the arena.
    #[cfg(test)]
    pub fn perch_count(&self) -> usize {
        match &self.mode {
            CrowVisitMode::Scripted { perches, .. } => perches.count(),
            CrowVisitMode::Neural(_) => 0,
        }
    }

    /// Sends crow `member` home at once: at its next step it has left, as a
    /// crow does at the end of its departure.
    #[cfg(test)]
    pub fn send_home(&mut self, member: usize) {
        let CrowVisitMode::Scripted { crows, .. } = &mut self.mode else {
            panic!("send_home is only valid on scripted crow visits");
        };
        let crow = crows[member].as_mut().expect("a crow of the visit");
        crow.leave();
        crow.phase_tick = crow.duration;
    }

    /// Puts the crows' bodies in the arena where the visit starts.
    pub fn enter(&self, world: &mut PhysicsWorld) {
        for crow in self.crows() {
            crow.enter(world);
        }
    }

    /// Effective perch-holding foot positions for scripted crows, or `None`
    /// when the visit is in neural Joust mode.
    pub(crate) fn scripted_perch_feet(&self) -> Option<[Option<Vec2>; MAX_CROWS]> {
        let CrowVisitMode::Scripted { crows, .. } = &self.mode else {
            return None;
        };
        Some(crows.each_ref().map(|crow| {
            crow.as_ref().map(|crow| {
                // A directed crow descending to a lower perch or the stage floor
                // should pass cleanly past higher digit perches above its target.
                let effective_y = if crow.directed_mode.is_some()
                    && !matches!(crow.phase, Phase::Perched | Phase::Pecking)
                {
                    crow.position.y.min(crow.to.y)
                } else {
                    crow.position.y
                };
                Vec2::new(crow.position.x, effective_y)
            })
        }))
    }

    /// Each crow reacts to support changes, as [`Crow::synchronize`] does,
    /// in turn, so that each knows what those before it have claimed.
    pub fn synchronize(
        &mut self,
        segments: &[SegmentState],
        event: Option<ClockEventKind>,
        standing: Option<[Option<crate::fonts::CellMask>; DIGIT_SLOT_COUNT]>,
        environment: Environment<'_>,
        world: &mut PhysicsWorld,
    ) {
        match &mut self.mode {
            CrowVisitMode::Scripted { crows, .. } => {
                for member in 0..MAX_CROWS {
                    let env = Environment {
                        claimed: Claimed::by_others(crows, member),
                        ..environment
                    };
                    if let Some(crow) = &mut crows[member] {
                        crow.synchronize_with_standing(segments, event, standing, env);
                    }
                }
            }
            CrowVisitMode::Neural(flock) => flock.synchronize(
                world,
                segments,
                event,
                standing,
                environment.ground_available,
            ),
        }
    }

    /// The visit's part of the tick before the arena's step: its perches (or
    /// solid digits for neural flocks) take the face as it is now, and each
    /// crow's body takes the velocity the crow chose.
    pub fn drive(
        &mut self,
        world: &mut PhysicsWorld,
        segments: &[SegmentState],
        event: Option<ClockEventKind>,
        standing: Option<[Option<crate::fonts::CellMask>; DIGIT_SLOT_COUNT]>,
    ) {
        match &mut self.mode {
            CrowVisitMode::Scripted { crows, perches: p } => {
                let feet = crows.each_ref().map(|crow| {
                    crow.as_ref().map(|crow| {
                        // A directed crow descending to a lower perch or the stage floor
                        // should pass cleanly past higher digit perches above its target.
                        let effective_y = if crow.directed_mode.is_some()
                            && !matches!(crow.phase, Phase::Perched | Phase::Pecking)
                        {
                            crow.position.y.min(crow.to.y)
                        } else {
                            crow.position.y
                        };
                        Vec2::new(crow.position.x, effective_y)
                    })
                });
                p.place(
                    world,
                    &perches_with_standing(self.layout, segments, event, standing),
                    &feet,
                    self.layout,
                );
                for crow in crows.iter_mut().flatten() {
                    crow.drive(world);
                }
            }
            CrowVisitMode::Neural(flock) => flock.drive(world, segments, event),
        }
    }

    /// The visit's tick after the arena's step: each crow's in turn, so that
    /// each knows what those before it have claimed. A crow that leaves
    /// before the others takes its body out of the arena. Returns true when
    /// the visit is over, as its last crows leave; their bodies go with the
    /// visit's claim on the arena.
    pub fn step(
        &mut self,
        segments: &[SegmentState],
        event: Option<ClockEventKind>,
        standing: Option<[Option<crate::fonts::CellMask>; DIGIT_SLOT_COUNT]>,
        environment: Environment<'_>,
        world: &mut PhysicsWorld,
    ) -> bool {
        match &mut self.mode {
            CrowVisitMode::Scripted { crows, .. } => {
                let mut outcomes = [CrowStepOutcome::Active; MAX_CROWS];
                for (member, outcome) in outcomes.iter_mut().enumerate() {
                    let env = Environment {
                        claimed: Claimed::by_others(crows, member),
                        ..environment
                    };
                    if let Some(crow) = &mut crows[member] {
                        *outcome =
                            crow.step_outcome_with_standing(segments, event, standing, env, world);
                        if *outcome == CrowStepOutcome::DepartedPhysically {
                            self.departed_physically[member] = true;
                        }
                    }
                }
                if crows
                    .iter()
                    .zip(outcomes)
                    .all(|(crow, outcome)| crow.is_none() || outcome != CrowStepOutcome::Active)
                {
                    return true;
                }
                for (crow, outcome) in crows.iter_mut().zip(outcomes) {
                    if outcome != CrowStepOutcome::Active
                        && let Some(crow) = crow.take()
                    {
                        crow.exit(world);
                    }
                }
                false
            }
            CrowVisitMode::Neural(flock) => {
                let (finished, physical) = flock.step(
                    segments,
                    event,
                    standing,
                    environment.ground_available,
                    world,
                );
                for (slot, exited) in self.departed_physically.iter_mut().zip(physical) {
                    *slot |= exited;
                }
                finished
            }
        }
    }

    /// Each crow's diagnostics, by member.
    pub fn diagnostics(&self) -> Vec<ClockCrowState> {
        match &self.mode {
            CrowVisitMode::Scripted { crows, .. } => {
                crows.iter().flatten().map(Crow::diagnostics).collect()
            }
            CrowVisitMode::Neural(flock) => flock.diagnostics(),
        }
    }
}

/// How many crows a visit whose seed is `seed` brings: one, as a rule, and
/// one time in four a flock of two, three or four, each as likely. The draw
/// has a stream of its own, so it changes nothing that the visit's crows or
/// the rest of the Clock draw.
pub fn visit_size(seed: u64) -> usize {
    let mut rng = StdRng::seed_from_u64(seed ^ FLOCK_SALT);
    if rng.random_bool(FLOCK_CHANCE) {
        rng.random_range(2..=MAX_CROWS)
    } else {
        1
    }
}

/// The seed of crow `member` of a visit whose seed is `seed`. The first
/// crow's is the visit's, so a visit of one draws as a crow alone always has.
/// Each other crow's is the visit's mixed with a salt of its own, "FLOCK!",
/// and the member, so it draws nothing from the first crow's streams.
fn member_seed(seed: u64, member: usize) -> u64 {
    if member == 0 {
        return seed;
    }
    // SplitMix64's finalizer.
    let mut z =
        (seed ^ 0x464c_4f43_4b21).wrapping_add((member as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}
