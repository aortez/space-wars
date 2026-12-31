//! The spider's visit: one autonomous spider that comes in on a line from the
//! beam above the hatch, climbs and swings on the digits for a while, and
//! leaves the way it came, up through the hatch. The visit is a seeded,
//! bounded state machine over the mechanic's intents. It reads the spider
//! back each tick and never moves it by hand: a digit that goes, a line that
//! is cut or a fall is recovered from, or ends the visit early.
//!
//! Where it ties its line is planned from the published surfaces: a shot is
//! taken only when a straight line from the spider to its mark passes no
//! other cell, by the cells' drawn boxes. The arena's own ray has the last
//! word, and a shot that still fails is tried again elsewhere.
//!
//! The spider shares the arena with ducks, crows, Tanks, Digit Slide, and
//! Color Cycle; events that reshape or replace the face or bring incompatible
//! actors wait for it, and it waits for them. A kind this module has not been
//! told about does not compile, so a new event declares its compatibility here.

use engine_common::{
    ClockEventKind, ClockSpiderFramePart, ClockSpiderHold, ClockSpiderMode, ClockSpiderPhase,
    ClockSpiderState,
};
use engine_core::Vec2;
use engine_rapier::spider::{SpiderIntent, SpiderLine, SpiderMode};
use rand::{Rng, SeedableRng, rngs::StdRng};

use super::{FramePart, HATCH_WIDTH_PITCH, Hold, SpiderFixture, SpiderFixtureState};
use crate::{
    digit_surfaces::{DigitSurface, Footprint, SurfaceId},
    events::FIXED_HZ,
    layout::Layout,
};

// The visit's times are those it keeps on the cabinet. Elsewhere each goes as
// one over the room's pace, `Layout::room_ticks`, as the spider's speeds go
// as it, so that a visit keeps its shape on every display.

/// The whole visit, entrance and exit included.
pub const SPIDER_TICKS: u64 = 65 * 60;
/// Kept for the way out: the visit starts leaving with this much left past
/// what the way out is reckoned to take.
pub const EXIT_RESERVE_TICKS: u64 = 11 * 60;
/// How long past its budget a visit may still be on its way out before it is
/// retired where it stands and reported as a failed exit.
pub const EXIT_GRACE_TICKS: u64 = 22 * 60;
/// How long the spider hangs on its line after letting go of a digit.
const SWING_TICKS: u64 = 195;
/// Line let out before a swing, so there is room to swing on it.
const SLACK_TICKS: u64 = 52;
/// The least a swing drops, in radii, and how far past the line's length
/// the drop's bounce and the body reach, in radii, which keeps a swing off
/// the floor.
const SWING_DROP: f32 = 1.5;
const SWING_BOUNCE: f32 = 3.0;
/// The most line a swing lets out, in pitches.
const SWING_REACH_PITCH: f32 = 3.0;
/// How long a climb, a crossing or a walk may take before it is given up.
const STEP_LIMIT_TICKS: u64 = 13 * 60;
/// How long the way out crawls on after a shot up that came to nothing
/// before another is tried.
const SKY_SEARCH_TICKS: u64 = 390;
/// How long a crawl goes on before the spider decides what next.
const CRAWL_TICKS: [u64; 2] = [195, 520];
/// How far under the digits the spider comes in, in pitches: below their
/// bottom row, where every cell above has a clear underside to tie to.
const DROP_BELOW_PITCH: [f32; 2] = [0.5, 1.5];
/// How far from a cell a planned line keeps, in radii.
const LINE_MARGIN: f32 = 0.4;
/// The most swings a visit takes.
const MAX_SWINGS: u32 = 2;
/// The most marks a shot is tried at before the plan changes.
const MAX_RETRIES: u32 = 4;

/// Whether `kind` may run beside a spider's visit. Digit Slide and Color Cycle
/// keep the room's layout compatible, and ducks, crows, and Tanks share the
/// arena with the spider; everything else moves the face incompatibly or claims
/// the room.
pub(crate) fn compatible_event(kind: ClockEventKind) -> bool {
    use ClockEventKind::*;
    match kind {
        DigitSlide | ColorCycle | Duck | Crow | Tanks => true,
        Falling | Meltdown | Marquee | Rain | Explosion | Aquarium | CellSwap | Grass
        | SlotMachine | Spider | Coins | Chess | Snow | Evergreen | Cocoa | Life | Santa
        | NewYear | CountingSheep | Calendar | NightSky => false,
    }
}

/// Physical director command for an active Clock spider visit, executed
/// strictly through [`SpiderIntent`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DirectedSpiderGoal {
    /// Hold the current surface grip or silk length and pause departure timing.
    Hold,
    /// Move physically toward `target` (optionally aiming for a specific digit
    /// `slot`, respecting `arrival_radius`, requiring physical support when
    /// `require_support` is set for `perch`, and explicitly marking ground/hill
    /// floor targets with `floor_goal` so high Tanks hills and loose digit
    /// blocks never confuse floor intent with mid-air dangling).
    MoveTo {
        target: Vec2,
        slot: Option<u8>,
        arrival_radius: f32,
        require_support: bool,
        floor_goal: bool,
    },
    /// Expressive physical beat: `dive = true` drops and swings on silk from an
    /// underside; `dive = false` recoils back up onto its anchor or climbs up.
    Emote { dive: bool },
    /// Immediately begin a physical departure up through the ceiling hatch.
    /// Clearing `Exit` before departure restores autonomous planning when the
    /// visit still has time remaining.
    Exit,
}

/// Live body centers of companion actors (duck, crows, and tanks) sharing the
/// arena with the spider, plus whether uneven floor obstacles (a duck course or
/// Tanks hills) are present so obstacle recovery only engages alongside them
/// and solo spider visits stay bit-for-bit untouched.
#[derive(Clone, Copy, Default)]
pub(crate) struct Surroundings {
    pub actors: [Option<Vec2>; 1 + crate::crow::MAX_CROWS + 2],
    pub duck_course: bool,
}

impl Surroundings {
    fn nearest(&self, from: Vec2, within: f32) -> Option<Vec2> {
        let limit_sq = within * within;
        self.actors
            .into_iter()
            .flatten()
            .filter_map(|at| {
                let d2 = (from - at).length_squared();
                (d2 <= limit_sq).then_some((d2, at))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, at)| at)
    }
}

/// What the spider is doing on the way out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Exit {
    /// Round the digit it is on to somewhere with clear sky, and a line up.
    ToTop,
    /// Up the line to the ceiling.
    ToCeiling,
    /// Along the ceiling to the hatch and up through it.
    ToHatch,
    /// A line to the beam, and out of the view.
    Out,
}

/// Where a shot is aimed.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Target {
    slot: u8,
    point: Vec2,
}

/// The drawn part of a published cell, as a world box.
#[derive(Debug, Clone, Copy, PartialEq)]
struct CellBox {
    id: SurfaceId,
    slot: u8,
    lo: Vec2,
    hi: Vec2,
}

impl CellBox {
    fn of(cell: &DigitSurface) -> Option<Self> {
        if !cell.eligible() {
            return None;
        }
        let Footprint { min, max } = cell.visible()?;
        let corners =
            [min, Vec2::new(max.x, min.y), max, Vec2::new(min.x, max.y)].map(|p| cell.world(p));
        let lo = corners
            .iter()
            .fold(corners[0], |a, c| Vec2::new(a.x.min(c.x), a.y.min(c.y)));
        let hi = corners
            .iter()
            .fold(corners[0], |a, c| Vec2::new(a.x.max(c.x), a.y.max(c.y)));
        Some(Self {
            id: cell.id,
            slot: cell.slot,
            lo,
            hi,
        })
    }

    fn center(&self) -> Vec2 {
        (self.lo + self.hi) * 0.5
    }

    fn spans_x(&self, x: f32) -> bool {
        (self.lo.x..=self.hi.x).contains(&x)
    }

    fn overlaps_y(&self, other: &Self) -> bool {
        self.lo.y < other.hi.y && other.lo.y < self.hi.y
    }

    /// How far along a ray from `from` along the unit `dir` this box, grown
    /// by `margin`, is entered, if it is within `limit`.
    fn entered(&self, from: Vec2, dir: Vec2, limit: f32, margin: f32) -> Option<f32> {
        let lo = self.lo - Vec2::new(margin, margin);
        let hi = self.hi + Vec2::new(margin, margin);
        let mut nearest = 0.0_f32;
        let mut farthest = limit;
        for (o, d, l, h) in [(from.x, dir.x, lo.x, hi.x), (from.y, dir.y, lo.y, hi.y)] {
            if d.abs() < 1e-6 {
                if o < l || o > h {
                    return None;
                }
                continue;
            }
            let (a, b) = ((l - o) / d, (h - o) / d);
            nearest = nearest.max(a.min(b));
            farthest = farthest.min(a.max(b));
            if nearest > farthest {
                return None;
            }
        }
        Some(nearest)
    }
}

/// Whether a line from `from` to `to` passes no cell but `except`, keeping
/// `margin` from each.
fn line_clear(
    boxes: &[CellBox],
    from: Vec2,
    to: Vec2,
    except: Option<SurfaceId>,
    margin: f32,
) -> bool {
    line_clear_except(boxes, from, to, except, None, margin)
}

fn line_clear_except(
    boxes: &[CellBox],
    from: Vec2,
    to: Vec2,
    except_a: Option<SurfaceId>,
    except_b: Option<SurfaceId>,
    margin: f32,
) -> bool {
    let span = to - from;
    let distance = span.length();
    if distance <= margin {
        return true;
    }
    let dir = span / distance;
    boxes
        .iter()
        .filter(|b| Some(b.id) != except_a && Some(b.id) != except_b)
        .all(|b| b.entered(from, dir, distance - margin, margin).is_none())
}

pub(crate) struct SpiderVisit {
    visit_id: u64,
    seed: u64,
    rng: StdRng,
    layout: Layout,
    age: u64,
    phase: ClockSpiderPhase,
    phase_tick: u64,
    /// How far down the beam's line the spider comes in.
    drop_to: f32,
    /// The slot it crosses to first, and the one it prefers after that.
    slot: u8,
    exit: Exit,
    /// A shot's mark, while one is aimed for.
    target: Option<Target>,
    /// The cell last climbed to as a step on the way out, whether such a
    /// step is under way, and whether the way along the next top or
    /// underside is still to be chosen.
    last_step: Option<SurfaceId>,
    stepping: bool,
    pick_direction: bool,
    /// Where the climb under way started, and whether its legs are out for
    /// anything it passes.
    climb_from: Vec2,
    catch_all: bool,
    /// Whether a crossing has tried the other digit by the hatch, and how
    /// many crossings have been shot from a rail.
    flipped: bool,
    rail_crossings: u32,
    retries: u32,
    /// The crawl's direction and how long it goes on.
    direction: f32,
    crawl_until: u64,
    /// Age tick before which a digit-crawl skitter reversal won't re-trigger.
    evade_until: u64,
    /// Consecutive ticks spent reeling up a line anchored to a higher Duck
    /// course platform (`Hold::Floor`), starting height, and stall cooldown.
    platform_climb_ticks: u64,
    platform_climb_start_y: f32,
    platform_climb_cooldown_until: u64,
    /// Brief commitment onto a platform/hurdle top after rounding its side.
    floor_round_until: u64,
    floor_round_dir: f32,
    /// Bounded horizontal floor evasion state so a stationary duck cannot trap
    /// the spider in an oscillation loop.
    floor_evade_until: u64,
    floor_evade_cooldown_until: u64,
    floor_evade_dir: f32,
    /// Anchor position and age for detecting a stalled floor/platform crawl,
    /// plus retry index for alternate ascent shots.
    floor_stall_pos: Vec2,
    floor_stall_since: u64,
    floor_shot_retries: u32,
    /// Stall tracker for reeling on a digit line (e.g. wedged under a Duck
    /// overhang or stuck at `min_line` beside a Duck platform), for crawling a
    /// digit blocked by a Duck platform, and for resting on a foreign body.
    line_stall_ticks: u64,
    digit_stall_pos: Vec2,
    digit_stall_since: u64,
    digit_stalls: u8,
    exit_drop_until: u64,
    avoid_slot: Option<u8>,
    free_stall_pos: Vec2,
    free_stall_since: u64,
    /// Latched once a duck visit shares the arena during this visit so
    /// course-obstacle recovery/exit fallbacks only activate alongside duck
    /// terrain and leave solo spider visits bit-for-bit unchanged.
    duck_course: bool,
    /// Active director override, pause ticks accumulated while held/directed,
    /// and crawl hysteresis state for smooth physical target tracking.
    director_goal: Option<DirectedSpiderGoal>,
    exit_pause_ticks: u64,
    direct_crawl_dir: f32,
    direct_commit_until: u64,
    direct_shot_cooldown_until: u64,
    direct_stall_pos: Vec2,
    direct_stall_since: u64,
    direct_stall_count: u8,
    direct_best_dist: f32,
    direct_progress_since: u64,
    direct_dive_needs_digit: bool,
    /// Set while a recovery began with the spider all but on what it was
    /// climbing to, and while it has landed on the floor in this one.
    catching: bool,
    landed: bool,
    climbs: u32,
    swings: u32,
    falls: u32,
    recoveries: u32,
    failed_exit: bool,
    done: bool,
}

impl SpiderVisit {
    /// A visit that starts under the beam, planned from `seed`.
    pub fn new(layout: Layout, seed: u64, visit_id: u64) -> Self {
        let mut rng = StdRng::seed_from_u64(seed);
        let [low, _] = layout.digit_band();
        let [near, far] = DROP_BELOW_PITCH;
        let radius = SpiderFixture::radius(layout);
        let drop_to =
            (low - layout.pitch * rng.random_range(near..far)).max(layout.floor_y + 3.0 * radius);
        let slot = if rng.random_bool(0.5) { 1 } else { 2 };
        Self {
            visit_id,
            seed,
            rng,
            layout,
            age: 0,
            phase: ClockSpiderPhase::Descending,
            phase_tick: 0,
            drop_to,
            slot,
            exit: Exit::ToTop,
            target: None,
            last_step: None,
            stepping: false,
            pick_direction: false,
            climb_from: Vec2::ZERO,
            catch_all: false,
            flipped: false,
            rail_crossings: 0,
            retries: 0,
            direction: 1.0,
            crawl_until: 0,
            evade_until: 0,
            platform_climb_ticks: 0,
            platform_climb_start_y: 0.0,
            platform_climb_cooldown_until: 0,
            floor_round_until: 0,
            floor_round_dir: 1.0,
            floor_evade_until: 0,
            floor_evade_cooldown_until: 0,
            floor_evade_dir: 1.0,
            floor_stall_pos: Vec2::ZERO,
            floor_stall_since: 0,
            floor_shot_retries: 0,
            line_stall_ticks: 0,
            digit_stall_pos: Vec2::ZERO,
            digit_stall_since: 0,
            digit_stalls: 0,
            exit_drop_until: 0,
            avoid_slot: None,
            free_stall_pos: Vec2::ZERO,
            free_stall_since: 0,
            duck_course: false,
            director_goal: None,
            exit_pause_ticks: 0,
            direct_crawl_dir: 1.0,
            direct_commit_until: 0,
            direct_shot_cooldown_until: 0,
            direct_stall_pos: Vec2::ZERO,
            direct_stall_since: 0,
            direct_stall_count: 0,
            direct_best_dist: f32::INFINITY,
            direct_progress_since: 0,
            direct_dive_needs_digit: false,
            catching: false,
            landed: false,
            climbs: 0,
            swings: 0,
            falls: 0,
            recoveries: 0,
            failed_exit: false,
            done: false,
        }
    }

    /// The visit has ended, departed or failed, and the spider is to be
    /// taken out of the arena.
    pub fn done(&self) -> bool {
        self.done
    }

    pub fn failed_exit(&self) -> bool {
        self.failed_exit
    }

    pub fn visit_id(&self) -> u64 {
        self.visit_id
    }

    pub fn set_director_goal(&mut self, goal: Option<DirectedSpiderGoal>) {
        if self.director_goal != goal {
            let was_goal = self.director_goal;
            let same_move_track = matches!(
                (was_goal, goal),
                (
                    Some(DirectedSpiderGoal::MoveTo {
                        target: old_t,
                        slot: old_s,
                        require_support: old_req,
                        floor_goal: old_floor,
                        ..
                    }),
                    Some(DirectedSpiderGoal::MoveTo {
                        target: new_t,
                        slot: new_s,
                        require_support: new_req,
                        floor_goal: new_floor,
                        ..
                    }),
                ) if old_s == new_s
                    && old_req == new_req
                    && old_floor == new_floor
                    && old_t.distance_to(new_t) <= 2.0 * SpiderFixture::radius(self.layout)
            );
            if !same_move_track {
                self.direct_crawl_dir = 1.0;
                self.direct_stall_since = self.age;
                self.direct_stall_count = 0;
                self.direct_commit_until = 0;
                self.direct_shot_cooldown_until = 0;
                self.direct_best_dist = f32::INFINITY;
                self.direct_progress_since = self.age;
                self.direct_dive_needs_digit = false;
            }
            match goal {
                Some(
                    DirectedSpiderGoal::Hold
                    | DirectedSpiderGoal::MoveTo { .. }
                    | DirectedSpiderGoal::Emote { .. },
                ) => {
                    if self.phase == ClockSpiderPhase::Leaving {
                        self.enter(ClockSpiderPhase::Recovering);
                    }
                }
                None => {
                    // Reset autonomous phase deadline on release so directed
                    // time never immediately triggers autonomous step timeouts.
                    // If an early Exit was cleared before departure while visit
                    // time remains, revoke Leaving back into autonomous recovery.
                    if was_goal == Some(DirectedSpiderGoal::Exit)
                        && self.phase == ClockSpiderPhase::Leaving
                        && !self.done
                        && !self.failed_exit
                        && self.remaining() > 0
                    {
                        self.enter(ClockSpiderPhase::Recovering);
                    } else if was_goal.is_some() {
                        self.phase_tick = 0;
                    }
                }
                Some(DirectedSpiderGoal::Exit) => {}
            }
            self.director_goal = goal;
        }
    }

    fn enter(&mut self, phase: ClockSpiderPhase) {
        self.phase = phase;
        self.phase_tick = 0;
        self.retries = 0;
        self.target = None;
        self.catching = false;
        self.landed = false;
        self.catch_all = false;
        self.flipped = false;
        self.platform_climb_ticks = 0;
        self.floor_round_until = 0;
        self.floor_evade_until = 0;
        self.floor_stall_since = self.age;
        self.floor_shot_retries = 0;
        self.line_stall_ticks = 0;
        self.digit_stall_since = self.age;
        self.digit_stalls = 0;
        self.exit_drop_until = 0;
        if phase != ClockSpiderPhase::Leaving {
            self.avoid_slot = None;
        }
        self.free_stall_since = self.age;
    }

    /// The ticks at this display's pace of what takes `ticks` on the cabinet.
    fn ticks(&self, ticks: u64) -> u64 {
        self.layout.room_ticks(ticks)
    }

    /// Effective age used for departure scheduling (pauses while directed on
    /// stage so long leases do not trigger premature exits).
    fn effective_age(&self) -> u64 {
        self.age.saturating_sub(self.exit_pause_ticks)
    }

    /// Ticks left before the visit must be on its way out.
    fn remaining(&self) -> u64 {
        self.ticks(SPIDER_TICKS)
            .saturating_sub(self.ticks(EXIT_RESERVE_TICKS))
            .saturating_sub(self.effective_age())
    }

    /// A guess at how long the way out takes from `position`: the way round
    /// the digit to clear sky, the climb to the ceiling at the reel's pace,
    /// the crawl along it to the hatch, and the way out above.
    fn exit_estimate(&self, position: Vec2, radius: f32) -> u64 {
        let spec = SpiderFixture::spec(self.layout);
        let along = position.x.abs() / (spec.crawl_speed * radius);
        let up = (self.layout.canopy_y - position.y).max(0.0) / (spec.reel_speed * radius);
        self.ticks(u64::from(FIXED_HZ) * 11) + ((along + up) * FIXED_HZ as f32) as u64
    }

    fn time_to_leave(&self, state: &SpiderFixtureState) -> bool {
        self.remaining() <= self.exit_estimate(state.spider.position, state.spider.radius)
    }

    fn boxes(published: &[DigitSurface]) -> Vec<CellBox> {
        published.iter().filter_map(CellBox::of).collect()
    }

    fn held_id(state: &SpiderFixtureState) -> Option<SurfaceId> {
        match state.support {
            Some(Hold::Surface { id, .. } | Hold::Retired(id)) => Some(id),
            _ => None,
        }
    }

    fn holds_digit(state: &SpiderFixtureState) -> bool {
        matches!(
            state.support,
            Some(Hold::Surface { .. } | Hold::Rigid(_) | Hold::Retired(_))
        )
    }

    fn tied_to_digit(state: &SpiderFixtureState) -> bool {
        state.spider.line.is_some()
            && matches!(
                state.anchor,
                Some(Hold::Surface { .. } | Hold::Rigid(_) | Hold::Retired(_))
            )
    }

    fn tied_to(state: &SpiderFixtureState, parts: &[FramePart]) -> bool {
        state.spider.line.is_some()
            && matches!(state.anchor, Some(Hold::Frame(part)) if parts.contains(&part))
    }

    /// Holding on under a cell, its back to the floor.
    fn under_cell(state: &SpiderFixtureState) -> bool {
        Self::holds_digit(state) && state.spider.up.y < -0.7
    }

    /// How long a line to swing on from an anchor at `anchor_y` is: as much
    /// as the slack ticks let out, at most a few pitches so a drop looks the
    /// same in a tall view as in a wide one, and never so much that the
    /// drop, with the bounce at the end of it, reaches the floor.
    fn swing_line(&self, anchor_y: f32, radius: f32) -> f32 {
        let spec = SpiderFixture::spec(self.layout);
        let let_out =
            (self.ticks(SLACK_TICKS) as f32 / FIXED_HZ as f32 * spec.pay_out_speed * radius)
                .min(SWING_REACH_PITCH * self.layout.pitch);
        let room = anchor_y - self.layout.floor_y - SWING_BOUNCE * radius;
        (spec.min_line * radius + let_out).min(room)
    }

    /// Whether a swing from where the spider holds on has room to drop:
    /// under a cell, within its span, with room above the floor.
    fn can_swing(&self, state: &SpiderFixtureState, boxes: &[CellBox]) -> bool {
        let radius = state.spider.radius;
        let x = state.spider.position.x;
        Self::under_cell(state)
            && Self::held_box(boxes, state).is_some_and(|held| held.lo.x <= x && x <= held.hi.x)
            && self.swing_line(state.spider.position.y + radius, radius)
                >= (SpiderFixture::spec(self.layout).min_line + SWING_DROP) * radius
    }

    /// The box of the cell the spider holds, where it holds a published one.
    fn held_box<'a>(boxes: &'a [CellBox], state: &SpiderFixtureState) -> Option<&'a CellBox> {
        boxes.iter().find(|b| Some(b.id) == Self::held_id(state))
    }

    fn on_ceiling(state: &SpiderFixtureState) -> bool {
        matches!(
            state.support,
            Some(Hold::Frame(
                FramePart::CeilingLeft | FramePart::CeilingRight
            ))
        )
    }

    /// The underside marks of `slot`'s cells above `from`: the middle of the
    /// bottom of a cell with no cell under it, that a line from `from`
    /// reaches past no other cell. Nearest first.
    fn underside_marks(&self, boxes: &[CellBox], slot: u8, from: Vec2, radius: f32) -> Vec<Target> {
        let pitch = self.layout.pitch;
        let mut marks: Vec<Target> = boxes
            .iter()
            .filter(|b| b.slot == slot)
            .filter_map(|b| {
                let mark = Vec2::new(b.center().x, b.lo.y);
                if mark.y < from.y + radius {
                    return None;
                }
                let covered = boxes.iter().any(|o| {
                    o.id != b.id
                        && o.spans_x(mark.x)
                        && o.hi.y <= b.lo.y + 0.01 * pitch
                        && o.hi.y > b.lo.y - 0.75 * pitch
                });
                (!covered && line_clear(boxes, from, mark, Some(b.id), LINE_MARGIN * radius))
                    .then_some(Target { slot, point: mark })
            })
            .collect();
        marks.sort_by(|a, b| {
            a.point
                .distance_to(from)
                .total_cmp(&b.point.distance_to(from))
        });
        marks
    }

    /// The side marks of `slot`'s cells for a crossing from `from`: the
    /// middle of the face toward `from` of a cell with nothing beside it that
    /// way, no higher than `from`, that a line reaches past no other cell.
    /// Nearest first.
    fn side_marks(&self, boxes: &[CellBox], slot: u8, from: Vec2, radius: f32) -> Vec<Target> {
        let pitch = self.layout.pitch;
        let mut marks: Vec<Target> = boxes
            .iter()
            .filter(|b| b.slot == slot)
            .filter_map(|b| {
                let right = from.x > b.center().x;
                let mark = Vec2::new(if right { b.hi.x } else { b.lo.x }, b.center().y);
                if mark.y > from.y + radius {
                    return None;
                }
                let covered = boxes.iter().any(|o| {
                    o.id != b.id
                        && o.overlaps_y(b)
                        && if right {
                            o.lo.x >= b.hi.x - 0.01 * pitch && o.lo.x < b.hi.x + 0.75 * pitch
                        } else {
                            o.hi.x <= b.lo.x + 0.01 * pitch && o.hi.x > b.lo.x - 0.75 * pitch
                        }
                });
                (!covered && line_clear(boxes, from, mark, Some(b.id), LINE_MARGIN * radius))
                    .then_some(Target { slot, point: mark })
            })
            .collect();
        marks.sort_by(|a, b| {
            a.point
                .distance_to(from)
                .total_cmp(&b.point.distance_to(from))
        });
        marks
    }

    /// The mark to climb a digit by from the floor or an elevated course
    /// surface: the middle of the bottom of the lowest cell strictly above
    /// `from` in the nearest slot, preferring the two hatch slots and avoiding
    /// slots crowded by a nearby actor or previously pinched by a course slab.
    fn ascent_mark(
        boxes: &[CellBox],
        from: Vec2,
        pitch: f32,
        radius: f32,
        surroundings: Surroundings,
        avoid_slot: Option<u8>,
    ) -> Option<Target> {
        let pick = |avoid_actors: bool, only_above: bool, skip_pinched: bool| {
            (0..4u8)
                .filter(|&slot| !skip_pinched || Some(slot) != avoid_slot)
                .filter_map(|slot| {
                    let lowest = boxes
                        .iter()
                        .filter(|b| b.slot == slot && (!only_above || b.lo.y > from.y + radius))
                        .min_by(|a, b| a.lo.y.total_cmp(&b.lo.y))?;
                    let point = Vec2::new(lowest.center().x, lowest.lo.y);
                    if avoid_actors
                        && surroundings.actors.into_iter().flatten().any(|actor| {
                            (point.x - actor.x).abs() < 4.8 * radius
                                && (from.y - actor.y).abs() < 4.5 * radius
                        })
                    {
                        return None;
                    }
                    let detour = if slot == 1 || slot == 2 {
                        0.0
                    } else {
                        4.0 * pitch
                    };
                    Some(((point.x - from.x).abs() + detour, Target { slot, point }))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, target)| target)
        };
        pick(true, true, true)
            .or_else(|| pick(false, true, true))
            .or_else(|| pick(true, false, true))
            .or_else(|| pick(true, true, false))
            .or_else(|| pick(false, true, false))
            .or_else(|| pick(true, false, false))
    }

    /// Clear diagonal silk targets from an elevated or stalled floor/course
    /// position across all four digit slots, nearest first (deprioritizing any
    /// slot pinched by an intersecting course slab).
    fn course_digit_marks(
        &self,
        boxes: &[CellBox],
        from: Vec2,
        radius: f32,
        avoid_slot: Option<u8>,
    ) -> Vec<Target> {
        let mut marks = Vec::new();
        for slot in [1u8, 2, 0, 3] {
            marks.extend(self.underside_marks(boxes, slot, from, radius));
            marks.extend(self.side_marks(boxes, slot, from, radius));
        }
        marks.sort_by(|a, b| {
            let a_avoid = Some(a.slot) == avoid_slot;
            let b_avoid = Some(b.slot) == avoid_slot;
            a_avoid.cmp(&b_avoid).then_with(|| {
                a.point
                    .distance_to(from)
                    .total_cmp(&b.point.distance_to(from))
            })
        });
        marks
    }

    /// Continues reeling up a silk line tied to a higher Duck course platform
    /// (`Hold::Floor`) across loss of foot support until the spider reaches the
    /// platform or stalls and cuts free.
    fn climbing_platform(&mut self, state: &SpiderFixtureState) -> Option<SpiderIntent> {
        let line = state.spider.line?;
        let r = state.spider.radius;
        let pos = state.spider.position;
        if !matches!(state.anchor, Some(Hold::Floor))
            || line.anchor.y <= pos.y + 2.0 * r
            || self.age < self.platform_climb_cooldown_until
        {
            self.platform_climb_ticks = 0;
            return None;
        }
        if self.platform_climb_ticks == 0 {
            self.platform_climb_start_y = pos.y;
            self.climb_from = pos;
        }
        self.platform_climb_ticks += 1;
        if self.platform_climb_ticks > self.ticks(150)
            && pos.y < self.platform_climb_start_y + 1.5 * r
        {
            self.platform_climb_ticks = 0;
            self.platform_climb_cooldown_until = self.age + self.ticks(90);
            return Some(SpiderIntent {
                cut: true,
                grip: true,
                ..SpiderIntent::default()
            });
        }
        Some(self.climbing(line, pos, r))
    }

    /// Escapes when the spider is stalled with `support == None` and
    /// `line == None` (for instance, resting atop a stationary duck or wedged
    /// between a foreign obstacle and a course surface) by shooting silk up to
    /// a digit or clear ceiling.
    fn escape_stalled_free(
        &mut self,
        state: &SpiderFixtureState,
        published: &[DigitSurface],
        leaving: bool,
    ) -> Option<SpiderIntent> {
        let pos = state.spider.position;
        let r = state.spider.radius;
        if state.support.is_some() || state.spider.line.is_some() || state.spider.shot.is_some() {
            self.free_stall_pos = pos;
            self.free_stall_since = self.age;
            return None;
        }
        // Catch a silk lifeline before falling through a pit in a Duck course.
        if pos.y < self.layout.floor_y + 3.0 * r && state.spider.velocity.y < -2.0 {
            return Some(SpiderIntent {
                shoot: Some(Vec2::Y),
                grip: true,
                ..SpiderIntent::default()
            });
        }
        if pos.distance_to(self.free_stall_pos) > 1.5 * r {
            self.free_stall_pos = pos;
            self.free_stall_since = self.age;
            return None;
        }
        if self.age < self.free_stall_since + self.ticks(45) {
            return None;
        }
        self.free_stall_since = self.age;
        let boxes = Self::boxes(published);
        let limit = self.layout.canopy_y - pos.y;
        let overhead_digit = Self::above(&boxes, pos, None, limit, r);
        let avoid = leaving.then_some(self.avoid_slot).flatten();
        let overhead_usable = overhead_digit.is_some_and(|b| Some(b.slot) != avoid);
        let aim = if overhead_usable
            || (leaving && overhead_digit.is_none() && self.climb_leads_up(&boxes, state))
        {
            Vec2::Y
        } else {
            let marks = self.course_digit_marks(&boxes, pos, r, avoid);
            if let Some(mark) = marks.get(self.floor_shot_retries as usize).copied() {
                self.slot = mark.slot;
                self.floor_shot_retries += 1;
                mark.point - pos
            } else {
                self.floor_shot_retries = 0;
                Vec2::Y
            }
        };
        Some(SpiderIntent {
            shoot: Some(aim),
            grip: true,
            ..SpiderIntent::default()
        })
    }

    /// The shot up from where the spider holds on: straight up from a top
    /// or a side, and none from an underside. It reaches the ceiling, the
    /// beam through the hatch, or a cell higher up, which is a step on the
    /// way. A shot leaning away from a side would reach the ceiling more
    /// often, but the swing up its line then crosses the next digit over.
    fn aim_up(state: &SpiderFixtureState) -> Option<Vec2> {
        (state.spider.up.y > -0.2).then_some(Vec2::Y)
    }

    /// The ends of `cell`'s row of cells, left and right: how far each is,
    /// and whether the spider can get round it from the row's underside or,
    /// with `underside` false, from its top. A cell just below the end
    /// keeps it from getting round from below, and one just above from the
    /// top.
    fn row_ends(boxes: &[CellBox], cell: &CellBox, underside: bool) -> [(f32, bool); 2] {
        let pitch = cell.hi.x - cell.lo.x;
        let row = |b: &&CellBox| b.slot == cell.slot && b.overlaps_y(cell);
        [-1.0_f32, 1.0].map(|step| {
            let mut edge = if step < 0.0 { cell.lo.x } else { cell.hi.x };
            loop {
                let next = boxes.iter().filter(row).find(|b| {
                    if step < 0.0 {
                        b.hi.x <= edge + 0.01 * pitch && b.hi.x > edge - 0.75 * pitch
                    } else {
                        b.lo.x >= edge - 0.01 * pitch && b.lo.x < edge + 0.75 * pitch
                    }
                });
                match next {
                    Some(b) => edge = if step < 0.0 { b.lo.x } else { b.hi.x },
                    None => break,
                }
            }
            let free = !boxes.iter().filter(|b| b.slot == cell.slot).any(|b| {
                let beyond = if underside {
                    b.hi.y <= cell.lo.y + 0.01 * pitch && b.hi.y > cell.lo.y - pitch
                } else {
                    b.lo.y >= cell.hi.y - 0.01 * pitch && b.lo.y < cell.hi.y + pitch
                };
                beyond
                    && if step < 0.0 {
                        b.lo.x < edge + 0.2 * pitch && b.hi.x > edge - pitch
                    } else {
                        b.hi.x > edge - 0.2 * pitch && b.lo.x < edge + pitch
                    }
            });
            (edge, free)
        })
    }

    /// The crawl along the top or the underside the spider holds that
    /// reaches an end of the cell's row it can get round, the one toward
    /// the digit's outside where both can be, since the inner one is as
    /// likely to lead into a pocket as out of one: a positive crawl goes
    /// right along a top and left along an underside. None from a side,
    /// and where neither end can be got round, which is a pocket.
    fn to_row_end(boxes: &[CellBox], state: &SpiderFixtureState) -> Option<f32> {
        if state.spider.up.y.abs() < 0.7 {
            return None;
        }
        let held = Self::held_box(boxes, state)?;
        let underside = state.spider.up.y < 0.0;
        let [(left, left_free), (right, right_free)] = Self::row_ends(boxes, held, underside);
        let digit = boxes
            .iter()
            .filter(|b| b.slot == held.slot)
            .fold((held.lo.x, held.hi.x), |(lo, hi), b| {
                (lo.min(b.lo.x), hi.max(b.hi.x))
            });
        let middle = (digit.0 + digit.1) * 0.5;
        let go_left = match (left_free, right_free) {
            (true, true) => middle - left > right - middle,
            (true, false) => true,
            (false, true) => false,
            (false, false) => return None,
        };
        Some(if go_left == underside { 1.0 } else { -1.0 })
    }

    /// The cell a climb straight up from `from` would come to, under
    /// `limit` away: the first a body of `radius` on its way up meets, the
    /// held cell aside. A line through a gap between cells narrower than
    /// the body is no way up.
    fn above<'a>(
        boxes: &'a [CellBox],
        from: Vec2,
        except: Option<SurfaceId>,
        limit: f32,
        radius: f32,
    ) -> Option<&'a CellBox> {
        boxes
            .iter()
            .filter(|b| Some(b.id) != except)
            .filter_map(|b| b.entered(from, Vec2::Y, limit, radius).map(|t| (t, b)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, b)| b)
    }

    /// Whether a shot up from where the spider is leads somewhere: the
    /// cell its line would tie to is the first the body meets on the way,
    /// so the climb arrives, and it is not a pocket, a cell whose row the
    /// spider could get round neither end of. The ceiling and the beam are
    /// always somewhere.
    fn climb_leads_up(&self, boxes: &[CellBox], state: &SpiderFixtureState) -> bool {
        let position = state.spider.position;
        let limit = self.layout.canopy_y - position.y;
        let held = Self::held_id(state);
        let tie = Self::above(boxes, position, held, limit, 0.0);
        let met = Self::above(boxes, position, held, limit, state.spider.radius);
        tie.map(|b| b.id) == met.map(|b| b.id)
            && tie.is_none_or(|cell| {
                Self::row_ends(boxes, cell, true)
                    .iter()
                    .any(|(_, free)| *free)
            })
    }

    /// The way along the held surface that goes up, where either does: along
    /// a side it is the one way, and from a top or an underside the row's
    /// nearer end leads round to a side.
    fn climb_direction(&mut self, state: &SpiderFixtureState, boxes: &[CellBox]) -> f32 {
        let up = state.spider.up;
        if up.x.abs() > 0.7 {
            -up.x.signum()
        } else if let Some(direction) = Self::to_row_end(boxes, state) {
            direction
        } else if self.rng.random_bool(0.5) {
            1.0
        } else {
            -1.0
        }
    }

    /// What the spider does this tick, from what it is and where the face
    /// is. Called once per moving tick, before the spider is driven.
    pub fn decide(
        &mut self,
        state: &SpiderFixtureState,
        published: &[DigitSurface],
        surroundings: Surroundings,
    ) -> SpiderIntent {
        self.age += 1;
        self.duck_course |= surroundings.duck_course;
        if self.failed_exit {
            // Reported for one tick where it stands, and then taken away.
            self.done = true;
            return SpiderIntent::default();
        }
        if let Some(goal) = self.director_goal {
            match goal {
                DirectedSpiderGoal::Exit => {
                    self.phase_tick += 1;
                    if self.effective_age() > self.ticks(SPIDER_TICKS + EXIT_GRACE_TICKS) {
                        self.failed_exit = true;
                        return SpiderIntent::default();
                    }
                    if self.phase != ClockSpiderPhase::Leaving {
                        self.leave(state);
                    }
                    return self.exit_step(state, published, surroundings);
                }
                DirectedSpiderGoal::Hold
                | DirectedSpiderGoal::MoveTo { .. }
                | DirectedSpiderGoal::Emote { .. } => {
                    // Pause both departure budget and autonomous phase_tick
                    // while executing a non-Exit director lease.
                    self.exit_pause_ticks += 1;
                    return self.decide_directed(goal, state, published, surroundings);
                }
            }
        }
        self.phase_tick += 1;
        if self.effective_age() > self.ticks(SPIDER_TICKS + EXIT_GRACE_TICKS) {
            self.failed_exit = true;
            return SpiderIntent::default();
        }
        if self.phase != ClockSpiderPhase::Leaving && self.time_to_leave(state) {
            self.leave(state);
        }
        match self.phase {
            ClockSpiderPhase::Descending => self.descend(state, surroundings),
            ClockSpiderPhase::Crossing => self.cross(state, published),
            ClockSpiderPhase::Climbing => self.climb(state),
            ClockSpiderPhase::Crawling => self.crawl(state, published, surroundings),
            ClockSpiderPhase::Swinging => self.swing(state, surroundings),
            ClockSpiderPhase::Recovering => self.recover(state, published, surroundings),
            ClockSpiderPhase::Leaving => self.exit_step(state, published, surroundings),
        }
    }

    /// Crawls smoothly down off a ceiling top or vertical hatch wall onto the
    /// ceiling underside, then ties a silk line and drops cleanly into view.
    fn descend_from_ceiling_or_beam(
        &mut self,
        state: &SpiderFixtureState,
        pos: Vec2,
        r: f32,
    ) -> SpiderIntent {
        let idle = SpiderIntent::default();
        let grip = SpiderIntent { grip: true, ..idle };
        if let Some(Hold::Frame(part @ (FramePart::CeilingLeft | FramePart::CeilingRight))) =
            state.support
            && (pos.y > self.layout.canopy_y || state.spider.up.y > -0.5)
        {
            // On CeilingLeft (x < 0), +1 crawls right across the top, down the
            // inner vertical hatch wall, and round onto the underside. On
            // CeilingRight (x > 0), -1 does the mirror path with no sign flip.
            let crawl = match part {
                FramePart::CeilingLeft => 1.0,
                FramePart::CeilingRight => -1.0,
                _ => unreachable!(),
            };
            return SpiderIntent {
                crawl,
                cut: state.spider.line.is_some(),
                ..grip
            };
        }
        if let Some(line) = state.spider.line
            && Self::tied_to(
                state,
                &[
                    FramePart::Beam,
                    FramePart::CeilingLeft,
                    FramePart::CeilingRight,
                ],
            )
        {
            let drop_slack = (SpiderFixture::spec(self.layout).min_line + 0.8) * r;
            if line.length < drop_slack {
                return SpiderIntent { reel: -1.0, ..grip };
            }
            self.phase = ClockSpiderPhase::Descending;
            return SpiderIntent { reel: -1.0, ..idle };
        }
        let aim = state
            .spider
            .support
            .map_or(-state.spider.up, |s| s.point - pos);
        SpiderIntent {
            shoot: Some(aim),
            cut: state.spider.line.is_some(),
            ..grip
        }
    }

    /// Physical execution of non-exit [`DirectedSpiderGoal`] commands using
    /// ordinary [`SpiderIntent`] outputs.
    fn decide_directed(
        &mut self,
        goal: DirectedSpiderGoal,
        state: &SpiderFixtureState,
        published: &[DigitSurface],
        surroundings: Surroundings,
    ) -> SpiderIntent {
        let idle = SpiderIntent::default();
        let grip = SpiderIntent { grip: true, ..idle };
        let pos = state.spider.position;
        let r = state.spider.radius;
        // Room solids enter physics queries after tick 1; let tick 1 settle
        // before firing any silk line from under the beam.
        if self.age <= 1 {
            return idle;
        }
        match goal {
            DirectedSpiderGoal::Hold => {
                // If Hold is issued while the spider is still above/in the
                // ceiling hatch (e.g. immediately after trigger or interrupting
                // Exit), descend visibly into the top of the room before holding.
                let visible_hold_y = self.layout.canopy_y - 4.0 * r;
                if pos.y > visible_hold_y {
                    if state.spider.shot.is_some() {
                        return SpiderIntent {
                            grip: state.support.is_some(),
                            ..idle
                        };
                    }
                    if state.support.is_none() {
                        self.phase = ClockSpiderPhase::Descending;
                        if state.spider.line.is_some() {
                            return SpiderIntent { reel: -1.0, ..idle };
                        }
                        return SpiderIntent {
                            shoot: Some(Vec2::Y),
                            ..idle
                        };
                    }
                    if matches!(
                        state.support,
                        Some(Hold::Frame(
                            FramePart::Beam | FramePart::CeilingLeft | FramePart::CeilingRight
                        ))
                    ) {
                        return self.descend_from_ceiling_or_beam(state, pos, r);
                    }
                }
                if state.support.is_some() {
                    if Self::holds_digit(state) {
                        self.phase = ClockSpiderPhase::Crawling;
                    }
                    return grip;
                }
                if state.spider.line.is_some() {
                    if self.phase != ClockSpiderPhase::Descending {
                        self.phase = ClockSpiderPhase::Swinging;
                    }
                    return SpiderIntent { reel: 0.0, ..idle };
                }
                if state.spider.shot.is_some() {
                    return grip;
                }
                SpiderIntent {
                    shoot: Some(Vec2::Y),
                    ..grip
                }
            }
            DirectedSpiderGoal::Emote { dive: true } => {
                // A floor/course-origin Dive must genuinely acquire digit (or
                // beam/ceiling) support first before releasing into Swinging,
                // reusing course-aware recovery around Duck platforms and walls.
                if Self::holds_digit(state)
                    || matches!(
                        state.support,
                        Some(Hold::Frame(
                            FramePart::Beam | FramePart::CeilingLeft | FramePart::CeilingRight
                        ))
                    )
                {
                    self.direct_dive_needs_digit = false;
                } else if matches!(state.support, Some(Hold::Floor))
                    || (state.support.is_none()
                        && pos.y <= self.layout.floor_y + 4.5 * r
                        && !Self::tied_to_digit(state))
                {
                    self.direct_dive_needs_digit = true;
                }
                if self.direct_dive_needs_digit {
                    if let Some(line) = state.spider.line
                        && Self::tied_to_digit(state)
                    {
                        self.phase = ClockSpiderPhase::Climbing;
                        if state.support.is_some() {
                            self.climb_from = pos;
                        }
                        return self.climbing(line, pos, r);
                    }
                    return self.recover_with_mode(state, published, surroundings, false, false);
                }
                if state.support.is_none() {
                    if let Some(line) = state.spider.line {
                        self.phase = ClockSpiderPhase::Swinging;
                        let desired = self.swing_line(line.anchor.y, r);
                        let reel = if line.length < desired - 0.5 * r {
                            -1.0
                        } else {
                            0.0
                        };
                        return SpiderIntent { reel, ..idle };
                    }
                    if state.spider.shot.is_some() {
                        return grip;
                    }
                    return SpiderIntent {
                        shoot: Some(Vec2::Y),
                        ..grip
                    };
                }
                let boxes = Self::boxes(published);
                if Self::holds_digit(state) {
                    if self.can_swing(state, &boxes) {
                        if state.spider.shot.is_some() {
                            return grip;
                        }
                        if let Some(line) = state.spider.line {
                            let tied_here = matches!(
                                (state.anchor, state.support),
                                (
                                    Some(Hold::Surface { id: anchor, .. }),
                                    Some(Hold::Surface { id: held, .. }),
                                ) if anchor == held
                            );
                            if !tied_here {
                                return SpiderIntent { cut: true, ..grip };
                            }
                            let drop_slack =
                                (SpiderFixture::spec(self.layout).min_line + SWING_DROP) * r;
                            if line.length < drop_slack {
                                return SpiderIntent { reel: -1.0, ..grip };
                            }
                            self.phase = ClockSpiderPhase::Swinging;
                            return SpiderIntent { reel: -0.5, ..idle };
                        }
                        let aim = state
                            .spider
                            .support
                            .map_or(-state.spider.up, |s| s.point - pos);
                        return SpiderIntent {
                            shoot: Some(aim),
                            ..grip
                        };
                    }
                    self.phase = ClockSpiderPhase::Crawling;
                    return SpiderIntent {
                        crawl: self.direct_crawl_dir,
                        cut: state.spider.line.is_some(),
                        ..grip
                    };
                }
                if matches!(
                    state.support,
                    Some(Hold::Frame(
                        FramePart::CeilingLeft | FramePart::CeilingRight | FramePart::Beam
                    ))
                ) {
                    if state.spider.shot.is_some() {
                        return grip;
                    }
                    if let Some(line) = state.spider.line {
                        if line.length < 3.5 * r {
                            return SpiderIntent { reel: -1.0, ..grip };
                        }
                        self.phase = ClockSpiderPhase::Swinging;
                        return SpiderIntent { reel: -0.5, ..idle };
                    }
                    return SpiderIntent {
                        shoot: Some(-state.spider.up),
                        ..grip
                    };
                }
                self.recover_with_mode(state, published, surroundings, false, false)
            }
            DirectedSpiderGoal::Emote { dive: false } => {
                if state.support.is_none() {
                    if let Some(line) = state.spider.line {
                        self.phase = ClockSpiderPhase::Climbing;
                        return self.climbing(line, pos, r);
                    }
                    if state.spider.shot.is_some() {
                        return grip;
                    }
                    return SpiderIntent {
                        shoot: Some(Vec2::Y),
                        ..grip
                    };
                }
                let boxes = Self::boxes(published);
                if Self::holds_digit(state) {
                    if let Some(line) = state.spider.line
                        && Self::tied_to_digit(state)
                    {
                        if line.anchor.y > pos.y + 1.6 * r {
                            self.phase = ClockSpiderPhase::Climbing;
                            return self.climbing(line, pos, r);
                        }
                        self.direct_shot_cooldown_until = self.age + self.ticks(60);
                    }
                    self.phase = ClockSpiderPhase::Crawling;
                    if self.age >= self.direct_shot_cooldown_until
                        && let Some(aim) = Self::aim_up(state)
                        && self.climb_leads_up(&boxes, state)
                        && Self::above(
                            &boxes,
                            pos,
                            Self::held_id(state),
                            self.layout.canopy_y - pos.y,
                            r,
                        )
                        .is_some_and(|cell| cell.lo.y > pos.y + 2.2 * r)
                    {
                        return SpiderIntent {
                            shoot: Some(aim),
                            cut: state.spider.line.is_some(),
                            ..grip
                        };
                    }
                    let dir = self.directed_climb_direction(state, &boxes);
                    return SpiderIntent {
                        crawl: dir,
                        cut: state.spider.line.is_some(),
                        ..grip
                    };
                }
                if matches!(state.support, Some(Hold::Floor)) {
                    if let Some(line) = state.spider.line
                        && Self::tied_to_digit(state)
                    {
                        self.phase = ClockSpiderPhase::Climbing;
                        self.climb_from = pos;
                        return self.climbing(line, pos, r);
                    }
                    return self.recover_with_mode(state, published, surroundings, false, false);
                }
                grip
            }
            DirectedSpiderGoal::MoveTo {
                target,
                slot,
                arrival_radius,
                require_support,
                floor_goal,
            } => self.decide_directed_move(
                target,
                slot,
                arrival_radius,
                require_support,
                floor_goal,
                state,
                published,
                surroundings,
            ),
            DirectedSpiderGoal::Exit => unreachable!("Exit handled before decide_directed"),
        }
    }

    fn nearest_slot_for_x(&self, boxes: &[CellBox], x: f32) -> u8 {
        (0..4u8)
            .filter_map(|slot| {
                let mut count = 0usize;
                let mut sum_x = 0.0f32;
                for b in boxes.iter().filter(|b| b.slot == slot) {
                    sum_x += b.center().x;
                    count += 1;
                }
                (count > 0).then(|| ((sum_x / count as f32 - x).abs(), slot))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(self.slot, |(_, slot)| slot)
    }

    /// Deterministic climb direction for directed ticks: climbs vertical walls
    /// upward and moves toward the open end of horizontal rows, keeping the
    /// current crawl direction while rounding corners instead of flipping a
    /// coin every tick.
    fn directed_climb_direction(&mut self, state: &SpiderFixtureState, boxes: &[CellBox]) -> f32 {
        let up = state.spider.up;
        if up.x.abs() > 0.7 {
            self.direct_crawl_dir = -up.x.signum();
        } else if let Some(direction) = Self::to_row_end(boxes, state) {
            self.direct_crawl_dir = direction;
        }
        self.direct_crawl_dir
    }

    fn directed_cross_marks(
        &self,
        boxes: &[CellBox],
        slot: u8,
        from: Vec2,
        held_id: Option<SurfaceId>,
        up: Option<Vec2>,
        radius: f32,
    ) -> Vec<Target> {
        let pitch = self.layout.pitch;
        let mut marks = Vec::new();
        for b in boxes.iter().filter(|b| b.slot == slot) {
            let right = from.x > b.center().x;
            let side_mark = Vec2::new(if right { b.hi.x } else { b.lo.x }, b.center().y);
            let side_covered = boxes.iter().any(|o| {
                o.id != b.id
                    && o.overlaps_y(b)
                    && if right {
                        o.lo.x >= b.hi.x - 0.01 * pitch && o.lo.x < b.hi.x + 0.75 * pitch
                    } else {
                        o.hi.x <= b.lo.x + 0.01 * pitch && o.hi.x > b.lo.x - 0.75 * pitch
                    }
            });
            if !side_covered {
                let span = side_mark - from;
                let dist = span.length();
                if dist > 2.2 * radius
                    && up.is_none_or(|u| (span / dist).dot(u) > -0.15)
                    && line_clear_except(
                        boxes,
                        from,
                        side_mark,
                        Some(b.id),
                        held_id,
                        LINE_MARGIN * radius,
                    )
                {
                    marks.push(Target {
                        slot,
                        point: side_mark,
                    });
                }
            }
            let under_mark = Vec2::new(b.center().x, b.lo.y);
            if under_mark.y >= from.y + 0.5 * radius {
                let under_covered = boxes.iter().any(|o| {
                    o.id != b.id
                        && o.spans_x(under_mark.x)
                        && o.hi.y <= b.lo.y + 0.01 * pitch
                        && o.hi.y > b.lo.y - 0.75 * pitch
                });
                if !under_covered {
                    let span = under_mark - from;
                    let dist = span.length();
                    if dist > 2.2 * radius
                        && up.is_none_or(|u| (span / dist).dot(u) > -0.15)
                        && line_clear_except(
                            boxes,
                            from,
                            under_mark,
                            Some(b.id),
                            held_id,
                            LINE_MARGIN * radius,
                        )
                    {
                        marks.push(Target {
                            slot,
                            point: under_mark,
                        });
                    }
                }
            }
        }
        marks.sort_by(|a, b| {
            a.point
                .distance_to(from)
                .total_cmp(&b.point.distance_to(from))
        });
        marks
    }

    /// Clear silk anchor on another disconnected bar/component of the same
    /// digit slot that moves strictly closer to `target` with enough corridor
    /// clearance for the spider's body (needed when classic 7-segment bars or
    /// diagonal glyph cells are separated by corner gaps).
    fn directed_same_slot_mark(
        &self,
        boxes: &[CellBox],
        slot: u8,
        from: Vec2,
        target: Vec2,
        held_id: Option<SurfaceId>,
        up: Vec2,
        radius: f32,
    ) -> Option<Vec2> {
        let slot_boxes: Vec<&CellBox> = boxes.iter().filter(|b| b.slot == slot).collect();
        // Exclude cells on the same orthogonally connected bar as `held_id` so
        // normal perimeter crawling handles corners along a single bar.
        let mut same_bar = vec![false; slot_boxes.len()];
        if let Some(hid) = held_id
            && let Some(start) = slot_boxes.iter().position(|b| b.id == hid)
        {
            let gap_eps = 0.35 * self.layout.pitch;
            let overlap_eps = 0.3 * self.layout.pitch;
            same_bar[start] = true;
            let mut stack = vec![start];
            while let Some(idx) = stack.pop() {
                let a = slot_boxes[idx];
                for (j, b) in slot_boxes.iter().enumerate() {
                    if same_bar[j] {
                        continue;
                    }
                    let touch_x = a.lo.x <= b.hi.x + gap_eps && b.lo.x <= a.hi.x + gap_eps;
                    let touch_y = a.lo.y <= b.hi.y + gap_eps && b.lo.y <= a.hi.y + gap_eps;
                    let overlap_x = a.hi.x.min(b.hi.x) - a.lo.x.max(b.lo.x) > overlap_eps;
                    let overlap_y = a.hi.y.min(b.hi.y) - a.lo.y.max(b.lo.y) > overlap_eps;
                    if (touch_x && overlap_y) || (touch_y && overlap_x) {
                        same_bar[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
        let cur_dist = from.distance_to(target);
        let best_ref = cur_dist.min(self.direct_best_dist);
        let mut best: Option<(f32, Vec2)> = None;
        for (idx, b) in slot_boxes.iter().enumerate() {
            if same_bar[idx] {
                continue;
            }
            let faces = [
                (Vec2::new(b.center().x, b.hi.y), Vec2::Y),
                (Vec2::new(b.center().x, b.lo.y), -Vec2::Y),
                (Vec2::new(b.lo.x, b.center().y), -Vec2::X),
                (Vec2::new(b.hi.x, b.center().y), Vec2::X),
            ];
            for (mark, normal) in faces {
                // Measure the spider's resting body-center landing distance
                // against the best distance achieved so far so silk bridges
                // strictly advance toward `target` and can never form cycles.
                let landing = mark + normal * radius;
                let target_dist = landing.distance_to(target);
                if target_dist + 2.0 * radius >= best_ref {
                    continue;
                }
                let span = mark - from;
                let shot_dist = span.length();
                if shot_dist <= 2.4 * radius {
                    continue;
                }
                let dir = span / shot_dist;
                // Must point outward from held surface and hit a front-facing
                // face of the target cell. Also avoid nearly horizontal bridges
                // while standing on a flat top (`up.y > 0.5`), where gravity
                // drags the spider back onto the same top instead of swinging.
                if dir.dot(up) <= -0.15
                    || (-dir).dot(normal) <= 0.15
                    || (up.y > 0.5 && mark.y <= from.y + 2.0 * radius)
                {
                    continue;
                }
                // Require body-scale corridor clearance (0.85 * r) so silk does
                // not thread through a narrow diagonal 7-segment corner pinch
                // that the spider's body cannot physically squeeze through.
                if !line_clear_except(boxes, from, mark, Some(b.id), held_id, 0.85 * radius) {
                    continue;
                }
                if best.is_none_or(|(best_dist, _)| target_dist < best_dist) {
                    best = Some((target_dist, mark));
                }
            }
        }
        best.map(|(_, pt)| pt)
    }

    fn directed_crawl_toward(&mut self, state: &SpiderFixtureState, target: Vec2) -> f32 {
        let pos = state.spider.position;
        let r = state.spider.radius;
        let dist = pos.distance_to(target);
        if dist + 0.5 * r < self.direct_best_dist {
            self.direct_best_dist = dist;
            self.direct_progress_since = self.age;
        }
        if pos.distance_to(self.direct_stall_pos) > 1.5 * r {
            self.direct_stall_pos = pos;
            self.direct_stall_since = self.age;
            self.direct_stall_count = 0;
        }
        if self.age >= self.direct_stall_since + self.ticks(75) {
            self.direct_crawl_dir = -self.direct_crawl_dir;
            self.direct_stall_pos = pos;
            self.direct_stall_since = self.age;
            self.direct_stall_count = self.direct_stall_count.saturating_add(1);
            self.direct_commit_until = self.age + self.ticks(240);
            return self.direct_crawl_dir;
        }
        if self.age >= self.direct_commit_until
            && self.age >= self.direct_progress_since + self.ticks(90)
        {
            // Escaping a local minimum on the far side of a digit bar: commit
            // to continuous perimeter traversal around the glyph instead of
            // reversing greedily across `target.y`.
            self.direct_crawl_dir = -self.direct_crawl_dir;
            self.direct_commit_until = self.age + self.ticks(360);
            return self.direct_crawl_dir;
        }
        if self.age < self.direct_commit_until {
            return self.direct_crawl_dir;
        }
        let up = state.spider.up;
        let tangent = Vec2::new(up.y, -up.x);
        let delta = target - pos;
        let len = delta.length();
        if len > 1e-3 {
            let dot = delta.dot(tangent);
            if dot.abs() > 0.25 * len {
                self.direct_crawl_dir = dot.signum();
            }
        }
        self.direct_crawl_dir
    }

    fn drop_clear(boxes: &[CellBox], pos: Vec2, radius: f32) -> bool {
        !boxes.iter().any(|b| {
            b.hi.y < pos.y - 0.2 * radius && b.lo.x - radius <= pos.x && pos.x <= b.hi.x + radius
        })
    }

    fn nearest_clear_underside_x(boxes: &[CellBox], slot: u8, target_x: f32, radius: f32) -> f32 {
        boxes
            .iter()
            .filter(|b| {
                b.slot == slot
                    && Self::drop_clear(boxes, Vec2::new(b.center().x, b.lo.y - radius), radius)
            })
            .map(|b| b.center().x)
            .min_by(|a, b| (a - target_x).abs().total_cmp(&(b - target_x).abs()))
            .unwrap_or(target_x)
    }

    /// Best clear silk mark from `pos` toward `desired_slot`, trying
    /// `desired_slot` first and then stepping outward to neighboring slots by
    /// slot distance (so directed hill/airborne recovery always climbs toward
    /// the directed target instead of shooting backward across the clock).
    /// When `advance_dir` is `Some(dir)` (`±1.0`), prefers standing marks that
    /// make horizontal progress along `dir` (`> 1.5 * r`) so a Spider pinched
    /// beneath a digit overhang pulls forward out of the pinch instead of
    /// re-grabbing the cell directly pinning it.
    fn directed_recovery_mark(
        &self,
        boxes: &[CellBox],
        desired_slot: u8,
        pos: Vec2,
        r: f32,
        min_y: Option<f32>,
        advance_dir: Option<f32>,
    ) -> Option<Target> {
        let face_band_low = self.layout.digit_band()[0] - 0.5 * r;
        let standing: Vec<CellBox> = boxes
            .iter()
            .copied()
            .filter(|b| b.lo.y >= face_band_low)
            .collect();
        let mut slots = [0u8, 1, 2, 3];
        slots.sort_by_key(|&s| s.abs_diff(desired_slot));
        let search = |require_advance: bool| -> Option<Target> {
            for try_slot in slots {
                let mut marks = self.underside_marks(&standing, try_slot, pos, r);
                marks.extend(self.side_marks(&standing, try_slot, pos, r));
                if let Some(floor_y) = min_y {
                    marks.retain(|m| m.point.y >= floor_y);
                }
                if require_advance && let Some(dir) = advance_dir {
                    marks.retain(|m| (m.point.x - pos.x) * dir > 1.5 * r);
                }
                marks.sort_by(|a, b| {
                    a.point
                        .distance_to(pos)
                        .total_cmp(&b.point.distance_to(pos))
                });
                if let Some(mark) = marks.first().copied() {
                    return Some(mark);
                }
            }
            None
        };
        if advance_dir.is_some() {
            search(true).or_else(|| search(false))
        } else {
            search(false)
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn decide_directed_move(
        &mut self,
        target: Vec2,
        slot: Option<u8>,
        arrival_radius: f32,
        require_support: bool,
        floor_goal: bool,
        state: &SpiderFixtureState,
        published: &[DigitSurface],
        surroundings: Surroundings,
    ) -> SpiderIntent {
        let idle = SpiderIntent::default();
        let grip = SpiderIntent { grip: true, ..idle };
        let pos = state.spider.position;
        let r = state.spider.radius;
        let stop_tol = (arrival_radius * 0.5).clamp(0.35 * r, 1.5 * r);
        let boxes = Self::boxes(published);
        let desired_slot = slot
            .map(|s| s.min(3))
            .unwrap_or_else(|| self.nearest_slot_for_x(&boxes, target.x));
        self.slot = desired_slot;
        // Use standing (non-rigid) digit cells for the face underside so loose
        // Tanks digit blocks resting on the hills never pull `digit_low_y` down.
        let face_band_low = self.layout.digit_band()[0];
        let digit_low_y = boxes
            .iter()
            .filter(|b| b.slot == desired_slot && b.lo.y >= face_band_low - 0.5 * r)
            .map(|b| b.lo.y)
            .min_by(f32::total_cmp)
            .unwrap_or(face_band_low);
        let wants_floor =
            floor_goal || (slot.is_none() && target.y <= self.layout.floor_y + 3.0 * r);
        let wants_dangle =
            !require_support && !wants_floor && slot.is_none() && target.y < digit_low_y - 1.5 * r;

        if state.spider.shot.is_some() {
            return SpiderIntent {
                grip: state.support.is_some(),
                ..idle
            };
        }

        let slot_far_from_target = |slot_id: u8| {
            slot_id != desired_slot
                && (Self::nearest_clear_underside_x(&boxes, slot_id, target.x, r) - target.x).abs()
                    > (Self::nearest_clear_underside_x(&boxes, desired_slot, target.x, r)
                        - target.x)
                        .abs()
                        + 4.0 * r
        };

        // Case A: Hanging on a silk line.
        if state.support.is_none()
            && let Some(line) = state.spider.line
        {
            let anchor_slot = match state.anchor {
                Some(Hold::Surface { id, .. }) => boxes.iter().find(|b| b.id == id).map(|b| b.slot),
                _ => None,
            };
            let anchor_is_ceiling = Self::tied_to(
                state,
                &[
                    FramePart::Beam,
                    FramePart::CeilingLeft,
                    FramePart::CeilingRight,
                ],
            );
            let min_len = SpiderFixture::spec(self.layout).min_line * r;

            // Subcase A1: Descending to the floor from beam/ceiling or any
            // unobstructed digit underside, then crawling to `target.x`.
            // Skip when actively climbing up off a floor/hill obstacle, or when
            // hanging from a digit slot significantly farther from `target.x`
            // than `desired_slot` over uneven Tanks hills / Duck courses (reel
            // up and cross on digits first).
            let reel_to_cross_first = self.duck_course
                && Self::tied_to_digit(state)
                && anchor_slot.is_some_and(slot_far_from_target);
            if wants_floor
                && self.phase != ClockSpiderPhase::Climbing
                && !reel_to_cross_first
                && (anchor_is_ceiling
                    || (Self::tied_to_digit(state)
                        && (Self::drop_clear(&boxes, pos, r) || pos.y < digit_low_y)))
            {
                self.phase = if anchor_is_ceiling {
                    ClockSpiderPhase::Descending
                } else {
                    ClockSpiderPhase::Swinging
                };
                if state.spider.velocity.length() < 0.4 * r
                    && pos.y > self.layout.floor_y + 3.5 * r
                    && line.length > (line.anchor.y - pos.y).max(0.0) + 2.5 * r
                {
                    return SpiderIntent { cut: true, ..grip };
                }
                // Pay silk all the way toward `floor_y` (not `target.y`) so an
                // off-center higher hill never leaves the Spider dangling above
                // lower local terrain beneath its current x. Engage grip once
                // clearly below the digits so any raised Tanks hill catches it.
                let desired_len = (line.anchor.y - self.layout.floor_y).max(min_len);
                let near_floor = pos.y <= self.layout.floor_y + 3.0 * r
                    || (floor_goal && pos.y < digit_low_y - 1.5 * r);
                if line.length < desired_len {
                    return SpiderIntent {
                        reel: -1.0,
                        grip: near_floor,
                        ..idle
                    };
                }
                return SpiderIntent {
                    reel: 0.0,
                    grip: true,
                    ..idle
                };
            }

            // Subcase A2: Dangling mid-air below the digits.
            // Check anchor X as well as instantaneous body X so lateral pendulum
            // swings under a well-placed anchor stay hovering instead of reeling
            // back up onto the digit. Keep `2.0 * r` floor clearance here so low
            // explicit `go_to point(...)` targets remain reachable (Follow's
            // higher overhead clamp lives in the Follow target resolver).
            let drop_x = Self::nearest_clear_underside_x(&boxes, desired_slot, target.x, r);
            let over_target_x = (pos.x - target.x).abs() <= 4.5 * r
                || (pos.x - drop_x).abs() <= 2.5 * r
                || (line.anchor.x - target.x).abs() <= 4.5 * r
                || (line.anchor.x - drop_x).abs() <= 2.5 * r;
            let hanging_over_dangle = wants_dangle
                && over_target_x
                && (anchor_slot == Some(desired_slot) || anchor_is_ceiling);
            if hanging_over_dangle {
                self.phase = ClockSpiderPhase::Swinging;
                let clamped_y = target.y.max(self.layout.floor_y + 2.0 * r);
                let desired_len = (line.anchor.y - clamped_y).max(min_len);
                if state.spider.velocity.length() < 0.4 * r
                    && pos.y > clamped_y + 1.5 * r
                    && line.length > (line.anchor.y - pos.y).max(0.0) + 2.5 * r
                {
                    return SpiderIntent { cut: true, ..grip };
                }
                if line.length < desired_len - 0.3 * r {
                    return SpiderIntent { reel: -1.0, ..idle };
                }
                if line.length > desired_len + 0.5 * r {
                    return SpiderIntent { reel: 1.0, ..idle };
                }
                return SpiderIntent { reel: 0.0, ..idle };
            }

            // Subcase A3: Climbing a digit line or descending from beam/ceiling to a digit.
            if Self::tied_to_digit(state) {
                self.phase = ClockSpiderPhase::Climbing;
                return self.climbing(line, pos, r);
            }
            if anchor_is_ceiling {
                if pos.y <= self.drop_to {
                    let mut marks = self.underside_marks(&boxes, desired_slot, pos, r);
                    marks.extend(self.side_marks(&boxes, desired_slot, pos, r));
                    marks.sort_by(|a, b| {
                        a.point
                            .distance_to(pos)
                            .total_cmp(&b.point.distance_to(pos))
                    });
                    if let Some(mark) = marks.first().copied() {
                        self.phase = ClockSpiderPhase::Crossing;
                        self.climb_from = pos;
                        self.catch_all = true;
                        return SpiderIntent {
                            shoot: Some(mark.point - pos),
                            ..idle
                        };
                    }
                    let relay = if desired_slot <= 1 { 1 } else { 2 };
                    if relay != desired_slot
                        && let Some(mark) = self.underside_marks(&boxes, relay, pos, r).first()
                    {
                        self.phase = ClockSpiderPhase::Crossing;
                        self.climb_from = pos;
                        self.catch_all = true;
                        return SpiderIntent {
                            shoot: Some(mark.point - pos),
                            ..idle
                        };
                    }
                }
                self.phase = ClockSpiderPhase::Descending;
                return SpiderIntent { reel: -1.0, ..idle };
            }
            if let Some(intent) = self.climbing_platform(state) {
                return intent;
            }
            return SpiderIntent { reel: -1.0, ..grip };
        }

        // Case B: Free / airborne with no line.
        if state.support.is_none() {
            // Near the beam/ceiling (e.g. spawn tick 2): tie to the beam first
            // so descent to either digits or floor starts controlled on silk.
            if pos.y >= self.layout.canopy_y - 2.0 * r {
                self.phase = ClockSpiderPhase::Descending;
                return SpiderIntent {
                    shoot: Some(Vec2::Y),
                    ..idle
                };
            }
            if wants_floor
                && (pos.y <= self.layout.floor_y + 4.0 * r
                    || (floor_goal && pos.y < digit_low_y - 1.5 * r))
            {
                return grip;
            }
            let aim = self
                .directed_recovery_mark(&boxes, desired_slot, pos, r, None, None)
                .or_else(|| {
                    self.course_digit_marks(&boxes, pos, r, None)
                        .first()
                        .copied()
                })
                .map_or(Vec2::Y, |mark| mark.point - pos);
            return SpiderIntent {
                shoot: Some(aim),
                ..grip
            };
        }

        // Case C: Holding a digit cell.
        if Self::holds_digit(state) {
            let cur_slot = Self::held_box(&boxes, state).map(|b| b.slot);
            // Going to the floor from a digit: on flat stages drop immediately
            // and walk across; on uneven Tanks hills / Duck courses cross over
            // to a closer digit slot first so Spider climbs over tanks and
            // hill-vs-digit pinches before dropping down. Compare by slot
            // underside rather than instantaneous `pos.x` so crawling around a
            // slot near `target.x` never flip-flops across a distance threshold.
            let cross_before_drop = self.duck_course && cur_slot.is_some_and(slot_far_from_target);
            let drop_slot = cur_slot.unwrap_or(desired_slot);
            let drop_x = Self::nearest_clear_underside_x(&boxes, drop_slot, target.x, r);
            if let Some(line) = state.spider.line
                && let Some(Hold::Surface { id: anchor_id, .. }) = state.anchor
            {
                let anchor_slot = boxes.iter().find(|b| b.id == anchor_id).map(|b| b.slot);
                let climbing_to_other_slot = cur_slot.is_some()
                    && anchor_slot.is_some()
                    && anchor_slot != cur_slot
                    && (anchor_slot == Some(desired_slot)
                        || cur_slot.is_some_and(|cs| {
                            anchor_slot.is_some_and(|a| {
                                a.abs_diff(desired_slot) < cs.abs_diff(desired_slot)
                            })
                        }));
                let climbing_higher = !wants_dangle
                    && !wants_floor
                    && target.y > pos.y + 2.5 * r
                    && line.anchor.y > pos.y + 1.6 * r;
                let floor_drop_pt = Vec2::new(drop_x, digit_low_y);
                let crossing_same_slot_closer = line.distance > 1.8 * r
                    && ((!wants_floor
                        && anchor_slot == Some(desired_slot)
                        && ((!wants_dangle
                            && line.anchor.distance_to(target) + 1.2 * r
                                < pos.distance_to(target))
                            || (wants_dangle && line.anchor.y + 1.5 * r < pos.y)))
                        || (wants_floor
                            && !cross_before_drop
                            && self.duck_course
                            && anchor_slot == Some(drop_slot)
                            && line.anchor.distance_to(floor_drop_pt) + 1.2 * r
                                < pos.distance_to(floor_drop_pt)));
                let bridging_cur_slot = (!wants_floor || cross_before_drop)
                    && cur_slot.is_some()
                    && cur_slot != Some(desired_slot)
                    && anchor_slot == cur_slot
                    && line.distance > 1.8 * r
                    && Some(anchor_id) != Self::held_id(state)
                    && line.anchor.y > pos.y + 1.5 * r;
                if climbing_to_other_slot
                    || climbing_higher
                    || crossing_same_slot_closer
                    || bridging_cur_slot
                {
                    self.phase = ClockSpiderPhase::Climbing;
                    return self.climbing(line, pos, r);
                }
                if !wants_dangle && !wants_floor {
                    // Rejecting a short or unhelpful line: cool down shots and
                    // commit to crawling round the corner before retrying.
                    self.direct_shot_cooldown_until = self.age + self.ticks(60);
                    self.direct_crawl_dir = self.directed_climb_direction(state, &boxes);
                    self.direct_commit_until = self.age + self.ticks(45);
                }
            }

            if wants_floor && !cross_before_drop {
                let clear_below = Self::drop_clear(&boxes, pos, r);
                let near_drop_x = !self.duck_course || (pos.x - drop_x).abs() <= 3.0 * r;
                let floor_drop_pt = Vec2::new(drop_x, digit_low_y);
                if Self::under_cell(state)
                    && near_drop_x
                    && clear_below
                    && self.can_swing(state, &boxes)
                {
                    if let Some(line) = state.spider.line {
                        let tied_here = matches!(
                            (state.anchor, state.support),
                            (
                                Some(Hold::Surface { id: anchor, .. }),
                                Some(Hold::Surface { id: held, .. }),
                            ) if anchor == held
                        );
                        if !tied_here {
                            return SpiderIntent { cut: true, ..grip };
                        }
                        let drop_slack = (SpiderFixture::spec(self.layout).min_line + 0.6) * r;
                        if line.length < drop_slack {
                            return SpiderIntent { reel: -1.0, ..grip };
                        }
                        self.phase = ClockSpiderPhase::Swinging;
                        return SpiderIntent { reel: -1.0, ..idle };
                    }
                    let aim = state
                        .spider
                        .support
                        .map_or(-state.spider.up, |s| s.point - pos);
                    return SpiderIntent {
                        shoot: Some(aim),
                        ..grip
                    };
                }
                let drop_dist = pos.distance_to(floor_drop_pt);
                if drop_dist + 0.5 * r < self.direct_best_dist {
                    self.direct_best_dist = drop_dist;
                    self.direct_progress_since = self.age;
                }
                if self.duck_course
                    && (!near_drop_x || !clear_below || pos.y > digit_low_y + 2.5 * r)
                    && self.age >= self.direct_shot_cooldown_until
                    && let Some(mark) = self.directed_same_slot_mark(
                        &boxes,
                        drop_slot,
                        pos,
                        floor_drop_pt,
                        Self::held_id(state),
                        state.spider.up,
                        r,
                    )
                {
                    self.phase = ClockSpiderPhase::Crossing;
                    self.climb_from = pos;
                    self.catch_all = false;
                    self.direct_shot_cooldown_until = self.age + self.ticks(75);
                    return SpiderIntent {
                        shoot: Some(mark - pos),
                        cut: state.spider.line.is_some(),
                        ..grip
                    };
                }
                self.phase = ClockSpiderPhase::Crawling;
                let crawl = if clear_below && Self::under_cell(state) {
                    self.directed_crawl_toward(state, floor_drop_pt)
                } else {
                    if pos.distance_to(self.direct_stall_pos) > 1.5 * r {
                        self.direct_stall_pos = pos;
                        self.direct_stall_since = self.age;
                    }
                    if self.age >= self.direct_stall_since + self.ticks(75) {
                        self.direct_crawl_dir = -self.direct_crawl_dir;
                        self.direct_stall_pos = pos;
                        self.direct_stall_since = self.age;
                    }
                    self.direct_crawl_dir
                };
                return SpiderIntent {
                    crawl,
                    cut: state.spider.line.is_some(),
                    ..grip
                };
            }

            if let Some(cs) = cur_slot
                && cs != desired_slot
            {
                let step_slot = if cs < desired_slot { cs + 1 } else { cs - 1 };
                if self.age >= self.direct_shot_cooldown_until {
                    let held_id = Self::held_id(state);
                    for try_slot in [desired_slot, step_slot] {
                        let marks = self.directed_cross_marks(
                            &boxes,
                            try_slot,
                            pos,
                            held_id,
                            Some(state.spider.up),
                            r,
                        );
                        if let Some(mark) = marks.first().copied() {
                            self.phase = ClockSpiderPhase::Crossing;
                            self.climb_from = pos;
                            self.catch_all = true;
                            return SpiderIntent {
                                shoot: Some(mark.point - pos),
                                ..grip
                            };
                        }
                    }
                    // When circling a disconnected bar of `cs` whose view of
                    // `step_slot` is occluded by another bar of `cs` (e.g. the
                    // bottom bar of Classic `2` blocked by its left vertical
                    // bar), bridge onto a disconnected bar of `cs` closer to
                    // `target` so the outer face toward `step_slot` opens up.
                    let step_aim = Vec2::new(
                        target.x,
                        0.5 * (self.layout.digit_band()[0] + self.layout.digit_band()[1]),
                    );
                    if let Some(mark) = self.directed_same_slot_mark(
                        &boxes,
                        cs,
                        pos,
                        step_aim,
                        held_id,
                        state.spider.up,
                        r,
                    ) {
                        self.phase = ClockSpiderPhase::Crossing;
                        self.climb_from = pos;
                        self.catch_all = false;
                        self.direct_shot_cooldown_until = self.age + self.ticks(75);
                        return SpiderIntent {
                            shoot: Some(mark - pos),
                            cut: state.spider.line.is_some(),
                            ..grip
                        };
                    }
                }
                // Walk continuously around the current digit's perimeter until
                // a face with a clear crossing line toward `step_slot` opens.
                self.phase = ClockSpiderPhase::Crawling;
                if pos.distance_to(self.direct_stall_pos) > 1.5 * r {
                    self.direct_stall_pos = pos;
                    self.direct_stall_since = self.age;
                }
                if self.age >= self.direct_stall_since + self.ticks(75) {
                    self.direct_crawl_dir = -self.direct_crawl_dir;
                    self.direct_stall_pos = pos;
                    self.direct_stall_since = self.age;
                }
                return SpiderIntent {
                    crawl: self.direct_crawl_dir,
                    cut: state.spider.line.is_some(),
                    ..grip
                };
            }

            // Already on the desired digit slot.
            if wants_dangle {
                let clear_below = Self::drop_clear(&boxes, pos, r);
                let drop_x = Self::nearest_clear_underside_x(&boxes, desired_slot, target.x, r);
                if Self::under_cell(state)
                    && (pos.x - drop_x).abs() <= 2.5 * r
                    && self.can_swing(state, &boxes)
                    && clear_below
                {
                    if let Some(line) = state.spider.line {
                        let tied_here = matches!(
                            (state.anchor, state.support),
                            (
                                Some(Hold::Surface { id: anchor, .. }),
                                Some(Hold::Surface { id: held, .. }),
                            ) if anchor == held
                        );
                        if !tied_here {
                            return SpiderIntent { cut: true, ..grip };
                        }
                        let drop_slack = (SpiderFixture::spec(self.layout).min_line + 0.6) * r;
                        if line.length < drop_slack {
                            return SpiderIntent { reel: -1.0, ..grip };
                        }
                        self.phase = ClockSpiderPhase::Swinging;
                        return SpiderIntent { reel: -1.0, ..idle };
                    }
                    let aim = state
                        .spider
                        .support
                        .map_or(-state.spider.up, |s| s.point - pos);
                    return SpiderIntent {
                        shoot: Some(aim),
                        ..grip
                    };
                }
                // If perched on an upper bar of `desired_slot` while wanting to
                // dangle beneath the bottom bar, bridge downward onto a lower bar
                // whenever a clear body-wide shot opens.
                if (!clear_below || pos.y > digit_low_y + 2.5 * r)
                    && self.age >= self.direct_shot_cooldown_until
                    && let Some(mark) = self.directed_same_slot_mark(
                        &boxes,
                        desired_slot,
                        pos,
                        Vec2::new(drop_x, digit_low_y),
                        Self::held_id(state),
                        state.spider.up,
                        r,
                    )
                    && mark.y + 1.5 * r < pos.y
                {
                    self.phase = ClockSpiderPhase::Crossing;
                    self.climb_from = pos;
                    self.catch_all = false;
                    self.direct_shot_cooldown_until = self.age + self.ticks(75);
                    return SpiderIntent {
                        shoot: Some(mark - pos),
                        cut: state.spider.line.is_some(),
                        ..grip
                    };
                }
                self.phase = ClockSpiderPhase::Crawling;
                let crawl = if clear_below && Self::under_cell(state) {
                    self.directed_crawl_toward(state, Vec2::new(drop_x, digit_low_y))
                } else {
                    if pos.distance_to(self.direct_stall_pos) > 1.5 * r {
                        self.direct_stall_pos = pos;
                        self.direct_stall_since = self.age;
                    }
                    if self.age >= self.direct_stall_since + self.ticks(75) {
                        self.direct_crawl_dir = -self.direct_crawl_dir;
                        self.direct_stall_pos = pos;
                        self.direct_stall_since = self.age;
                    }
                    self.direct_crawl_dir
                };
                return SpiderIntent {
                    crawl,
                    cut: state.spider.line.is_some(),
                    ..grip
                };
            }

            self.phase = ClockSpiderPhase::Crawling;
            let cur_dist = (target - pos).length();
            if cur_dist <= stop_tol {
                return SpiderIntent {
                    cut: state.spider.line.is_some(),
                    ..grip
                };
            }
            if cur_dist + 0.5 * r < self.direct_best_dist {
                self.direct_best_dist = cur_dist;
                self.direct_progress_since = self.age;
            }
            // Bridge immediately whenever a clear body-wide silk shot opens
            // to a *disconnected* bar of the same digit slot that lands
            // strictly closer to `target` (`directed_same_slot_mark` already
            // excludes the current connected bar).
            if self.age >= self.direct_shot_cooldown_until
                && let Some(mark) = self.directed_same_slot_mark(
                    &boxes,
                    desired_slot,
                    pos,
                    target,
                    Self::held_id(state),
                    state.spider.up,
                    r,
                )
            {
                self.phase = ClockSpiderPhase::Crossing;
                self.climb_from = pos;
                self.catch_all = false;
                self.direct_shot_cooldown_until = self.age + self.ticks(75);
                return SpiderIntent {
                    shoot: Some(mark - pos),
                    cut: state.spider.line.is_some(),
                    ..grip
                };
            }
            // Physically boxed into a pinched pocket or corner loop (either
            // stalled in both crawl directions or 8 s with zero net approach):
            // release grip and fire silk outward-upward to swing clear and
            // re-approach from an open face.
            if (self.direct_stall_count >= 2
                || self.age >= self.direct_progress_since + self.ticks(480))
                && self.age >= self.direct_shot_cooldown_until
            {
                self.direct_stall_count = 0;
                self.direct_stall_since = self.age;
                self.direct_progress_since = self.age;
                self.direct_best_dist = f32::INFINITY;
                self.direct_shot_cooldown_until = self.age + self.ticks(260);
                let out_x = if state.spider.up.x.abs() > 0.3 {
                    state.spider.up.x.signum() * 0.7
                } else {
                    (target.x - pos.x).signum() * 0.4
                };
                // Commit to crawling *outward* around the overhead bar once we
                // catch it so greedy crawling doesn't immediately walk back
                // into the same pinched pocket.
                self.direct_crawl_dir = -out_x.signum();
                self.direct_commit_until = self.age + self.ticks(300);
                let aim = Vec2::new(out_x, 1.0);
                self.phase = ClockSpiderPhase::Swinging;
                return SpiderIntent {
                    shoot: Some(aim),
                    cut: state.spider.line.is_some(),
                    ..idle
                };
            }
            // Only switch into bar-climbing mode when the target is genuinely
            // on a higher bar (> 4.5 * r above us; standing on the underside of
            // the target bar itself is ~3.7 * r below its top perch).
            if target.y > pos.y + 4.5 * r {
                let held_id = Self::held_id(state);
                let limit = (target.y - pos.y + 3.0 * r).max(0.0);
                if self.age >= self.direct_shot_cooldown_until
                    && Self::aim_up(state).is_some()
                    && self.climb_leads_up(&boxes, state)
                    && Self::above(&boxes, pos, held_id, limit, r).is_some_and(|cell| {
                        cell.slot == desired_slot && cell.lo.y > pos.y + 2.2 * r
                    })
                {
                    self.phase = ClockSpiderPhase::Climbing;
                    self.climb_from = pos;
                    self.catch_all = false;
                    return SpiderIntent {
                        shoot: Some(Vec2::Y),
                        cut: state.spider.line.is_some(),
                        ..grip
                    };
                }
                if pos.distance_to(self.direct_stall_pos) > 1.5 * r {
                    self.direct_stall_pos = pos;
                    self.direct_stall_since = self.age;
                }
                if self.age >= self.direct_stall_since + self.ticks(75) {
                    self.direct_crawl_dir = -self.direct_crawl_dir;
                    self.direct_stall_pos = pos;
                    self.direct_stall_since = self.age;
                    self.direct_commit_until = self.age + self.ticks(120);
                } else if self.age >= self.direct_commit_until {
                    self.direct_crawl_dir = self.directed_climb_direction(state, &boxes);
                }
                return SpiderIntent {
                    crawl: self.direct_crawl_dir,
                    cut: state.spider.line.is_some(),
                    ..grip
                };
            }
            let crawl = self.directed_crawl_toward(state, target);
            return SpiderIntent {
                crawl,
                cut: state.spider.line.is_some(),
                ..grip
            };
        }

        // Case D: On the floor / course platform or frame.
        // Consume any newly attached higher digit line before taking another
        // floor or rail action (prevents cutting our own upward floor shot,
        // including obstacle-escape climbs during `wants_floor`). Never climb
        // back up a rappel line (`Swinging`/`Descending`) after touching down
        // on the floor during `wants_floor`.
        if let Some(line) = state.spider.line
            && Self::tied_to_digit(state)
            && (!wants_floor
                || (self.duck_course
                    && matches!(
                        self.phase,
                        ClockSpiderPhase::Crossing | ClockSpiderPhase::Climbing
                    )
                    && line.anchor.y > pos.y + 1.5 * r
                    && (pos.x - target.x).abs() > arrival_radius))
        {
            self.phase = ClockSpiderPhase::Climbing;
            self.climb_from = pos;
            return self.climbing(line, pos, r);
        }

        // Beam or ceiling support: explicitly tie and descend back into view
        // rather than letting recovery trigger autonomous departure.
        if matches!(
            state.support,
            Some(Hold::Frame(
                FramePart::Beam | FramePart::CeilingLeft | FramePart::CeilingRight
            ))
        ) {
            return self.descend_from_ceiling_or_beam(state, pos, r);
        }

        if matches!(
            state.support,
            Some(Hold::Frame(FramePart::LeftRail | FramePart::RightRail))
        ) {
            if wants_floor {
                self.phase = ClockSpiderPhase::Crawling;
                return SpiderIntent {
                    crawl: state.spider.up.x.signum(),
                    cut: state.spider.line.is_some(),
                    ..grip
                };
            }
            let mut marks = self.side_marks(&boxes, desired_slot, pos, r);
            marks.extend(self.underside_marks(&boxes, desired_slot, pos, r));
            if marks.is_empty() {
                let near_slot = if state.spider.up.x > 0.0 { 0 } else { 3 };
                marks.extend(self.side_marks(&boxes, near_slot, pos, r));
                marks.extend(self.underside_marks(&boxes, near_slot, pos, r));
            }
            if let Some(mark) = marks.first().copied() {
                self.phase = ClockSpiderPhase::Crossing;
                self.climb_from = pos;
                self.catch_all = true;
                return SpiderIntent {
                    shoot: Some(mark.point - pos),
                    ..grip
                };
            }
            return SpiderIntent {
                crawl: state.spider.up.x.signum(),
                cut: state.spider.line.is_some(),
                ..grip
            };
        }

        if matches!(state.support, Some(Hold::Floor))
            && (state.spider.up.y > 0.5 || (wants_floor && state.spider.up.y > 0.25))
        {
            if wants_floor {
                let (low, high) = SpiderFixture::room(self.layout);
                let floor_x = target.x.clamp(low.x + 1.5 * r, high.x - 1.5 * r);
                let dx = floor_x - pos.x;
                if dx.abs() <= stop_tol {
                    return SpiderIntent {
                        cut: state.spider.line.is_some(),
                        ..grip
                    };
                }
                if self.age < self.floor_evade_until {
                    // Backing out of a hill-vs-digit pinch into clear sky so
                    // an upward digit-climb shot can open.
                    if let Some(mark) = self.directed_recovery_mark(
                        &boxes,
                        desired_slot,
                        pos,
                        r,
                        Some(pos.y + 0.5 * r),
                        Some(dx.signum()),
                    ) {
                        self.floor_evade_until = 0;
                        self.phase = ClockSpiderPhase::Crossing;
                        self.climb_from = pos;
                        self.catch_all = true;
                        return SpiderIntent {
                            shoot: Some(mark.point - pos),
                            cut: state.spider.line.is_some(),
                            ..grip
                        };
                    }
                    return SpiderIntent {
                        crawl: self.floor_evade_dir,
                        cut: state.spider.line.is_some(),
                        ..grip
                    };
                }
                if pos.distance_to(self.direct_stall_pos) > 1.5 * r {
                    self.direct_stall_pos = pos;
                    self.direct_stall_since = self.age;
                }
                if self.duck_course
                    && dx.abs() > arrival_radius
                    && self.age >= self.direct_stall_since + self.ticks(90)
                {
                    self.direct_stall_pos = pos;
                    self.direct_stall_since = self.age;
                    if let Some(mark) = self.directed_recovery_mark(
                        &boxes,
                        desired_slot,
                        pos,
                        r,
                        Some(pos.y + 0.5 * r),
                        Some(dx.signum()),
                    ) {
                        self.phase = ClockSpiderPhase::Crossing;
                        self.climb_from = pos;
                        self.catch_all = true;
                        return SpiderIntent {
                            shoot: Some(mark.point - pos),
                            cut: state.spider.line.is_some(),
                            ..grip
                        };
                    }
                    // No clear overhead shot (e.g. wedged directly beneath a
                    // digit bar on a hill crest): back away from the pinch so
                    // an upward climb shot opens cleanly.
                    self.floor_evade_dir = -dx.signum();
                    self.floor_evade_until = self.age + self.ticks(90);
                    return SpiderIntent {
                        crawl: self.floor_evade_dir,
                        cut: state.spider.line.is_some(),
                        ..grip
                    };
                }
                return SpiderIntent {
                    crawl: dx.signum(),
                    cut: state.spider.line.is_some(),
                    ..grip
                };
            }
            if let Some(lowest) = boxes
                .iter()
                .filter(|b| b.slot == desired_slot && b.lo.y > pos.y + r)
                .min_by(|a, b| a.lo.y.total_cmp(&b.lo.y))
            {
                let dx = lowest.center().x - pos.x;
                if pos.distance_to(self.direct_stall_pos) > 1.5 * r {
                    self.direct_stall_pos = pos;
                    self.direct_stall_since = self.age;
                }
                let stalled = self.age >= self.direct_stall_since + self.ticks(60);
                let distant_over_obstacles = self.duck_course && dx.abs() > 6.0 * r;
                if !stalled && !distant_over_obstacles {
                    if dx.abs() > 0.5 * r {
                        return SpiderIntent {
                            crawl: dx.signum(),
                            cut: state.spider.line.is_some(),
                            ..grip
                        };
                    }
                    return SpiderIntent {
                        shoot: Some(Vec2::Y),
                        cut: state.spider.line.is_some(),
                        ..grip
                    };
                }
                if let Some(mark) = self.directed_recovery_mark(
                    &boxes,
                    desired_slot,
                    pos,
                    r,
                    Some(pos.y + 0.5 * r),
                    None,
                ) {
                    self.phase = ClockSpiderPhase::Crossing;
                    self.climb_from = pos;
                    self.catch_all = true;
                    return SpiderIntent {
                        shoot: Some(mark.point - pos),
                        cut: state.spider.line.is_some(),
                        ..grip
                    };
                }
            }
        }
        if !wants_floor
            && matches!(state.support, Some(Hold::Floor))
            && let Some(mark) = self.directed_recovery_mark(
                &boxes,
                desired_slot,
                pos,
                r,
                Some(pos.y + 0.5 * r),
                None,
            )
        {
            self.phase = ClockSpiderPhase::Crossing;
            self.climb_from = pos;
            self.catch_all = true;
            return SpiderIntent {
                shoot: Some(mark.point - pos),
                cut: state.spider.line.is_some(),
                ..grip
            };
        }
        self.recover_with_mode(state, published, surroundings, false, false)
    }

    /// Down from the beam on a line, to under the digits.
    fn descend(&mut self, state: &SpiderFixtureState, surroundings: Surroundings) -> SpiderIntent {
        let idle = SpiderIntent::default();
        match self.phase_tick {
            // The room's solids reach the queries at the next step.
            1 => idle,
            2 => SpiderIntent {
                shoot: Some(Vec2::Y),
                ..idle
            },
            _ => {
                if state.spider.line.is_none() {
                    if state.spider.shot.is_some() {
                        return idle;
                    }
                    // The beam is always there to tie to; try again, and
                    // give up only when something is badly wrong.
                    self.retries += 1;
                    if self.retries > MAX_RETRIES {
                        self.enter(ClockSpiderPhase::Recovering);
                        return SpiderIntent { grip: true, ..idle };
                    }
                    return SpiderIntent {
                        shoot: Some(Vec2::Y),
                        ..idle
                    };
                }
                let radius = state.spider.radius;
                let [digit_low, _] = self.layout.digit_band();
                let startled = state.spider.position.y < self.layout.canopy_y - 3.0 * radius
                    && surroundings
                        .nearest(state.spider.position, 3.5 * radius)
                        .is_some();
                let caught_on_terrain = self.duck_course
                    && state.spider.position.y < digit_low
                    && state.spider.velocity.y > -0.5 * radius
                    && state
                        .spider
                        .line
                        .is_some_and(|line| line.slack > 2.0 * radius);
                if startled
                    || caught_on_terrain
                    || state.spider.position.y <= self.drop_to
                    || self.phase_tick > self.ticks(STEP_LIMIT_TICKS)
                {
                    self.enter(ClockSpiderPhase::Crossing);
                    return idle;
                }
                SpiderIntent { reel: -1.0, ..idle }
            }
        }
    }

    /// A line to a digit: from under them, to the underside of a cell of the
    /// chosen slot; from a digit, across to the near side of the other.
    fn cross(&mut self, state: &SpiderFixtureState, published: &[DigitSurface]) -> SpiderIntent {
        let idle = SpiderIntent::default();
        let from_digit = Self::holds_digit(state);
        let hold = SpiderIntent {
            grip: state.support.is_some(),
            ..idle
        };
        if state.spider.shot.is_some() {
            return hold;
        }
        if self.target.is_some() {
            if Self::tied_to_digit(state) {
                self.enter(ClockSpiderPhase::Climbing);
                self.climb_from = state.spider.position;
                self.catch_all = true;
                return SpiderIntent { reel: 1.0, ..idle };
            }
            // The shot did not tie: the next mark.
            self.retries += 1;
            self.target = None;
        }
        if !from_digit && state.support.is_none() && state.spider.line.is_none() {
            // The line it hung from is gone.
            self.enter(ClockSpiderPhase::Recovering);
            return SpiderIntent { grip: true, ..idle };
        }
        if self.phase_tick > self.ticks(STEP_LIMIT_TICKS) {
            self.give_up_crossing(state);
            return hold;
        }
        let from = state.spider.position;
        let radius = state.spider.radius;
        let boxes = Self::boxes(published);
        let marks = if from_digit {
            self.side_marks(&boxes, self.slot, from, radius)
        } else {
            self.underside_marks(&boxes, self.slot, from, radius)
        };
        let Some(target) = marks.get(self.retries as usize).copied() else {
            // Nothing on this side to tie to: the other side once, from its
            // nearest mark.
            if !self.flipped && (self.slot == 1 || self.slot == 2) {
                self.slot = 3 - self.slot;
                self.retries = 0;
                self.flipped = true;
                return hold;
            }
            self.give_up_crossing(state);
            return hold;
        };
        self.target = Some(target);
        SpiderIntent {
            shoot: Some(target.point - from),
            ..hold
        }
    }

    /// No crossing to be had: carry on where it is, or let itself down to
    /// the floor and climb from there.
    fn give_up_crossing(&mut self, state: &SpiderFixtureState) {
        if Self::holds_digit(state) {
            self.enter(ClockSpiderPhase::Crawling);
        } else {
            self.enter(ClockSpiderPhase::Recovering);
        }
    }

    /// Up the line, with the grip off so the legs do not hold the spider
    /// where it is, and on near the anchor to catch it.
    fn climb(&mut self, state: &SpiderFixtureState) -> SpiderIntent {
        let idle = SpiderIntent::default();
        if Self::holds_digit(state) {
            self.climbs += 1;
            self.enter(ClockSpiderPhase::Crawling);
            return SpiderIntent { grip: true, ..idle };
        }
        let Some(line) = state.spider.line else {
            // Gone as the spider arrived, as often as not: its own momentum
            // pushes it into the anchor's cell, and a line from inside is
            // no line. The legs catch the cell on the next tick.
            self.enter(ClockSpiderPhase::Recovering);
            self.catching = true;
            return SpiderIntent { grip: true, ..idle };
        };
        if Self::on_ceiling(state) {
            self.leave(state);
            return SpiderIntent { grip: true, ..idle };
        }
        if matches!(state.support, Some(Hold::Floor | Hold::Frame(_))) {
            // Set down on the floor or a rail by the swing, where the legs
            // would hold it against the reel: the recovery's way up is
            // quicker than this line's.
            self.enter(ClockSpiderPhase::Recovering);
            return SpiderIntent {
                cut: true,
                grip: true,
                ..idle
            };
        }
        if self.phase_tick > self.ticks(STEP_LIMIT_TICKS) {
            // Hanging under something it cannot catch: let the line go.
            self.enter(ClockSpiderPhase::Recovering);
            return SpiderIntent {
                cut: true,
                grip: true,
                ..idle
            };
        }
        self.climbing(line, state.spider.position, state.spider.radius)
    }

    /// Up the line, slowing as the anchor nears so it is not slammed into,
    /// and the legs out to catch what it is tied to. After a crossing they
    /// are out for whatever else the swing passes once it is well away from
    /// where it started, so a swing that overshoots its anchor ends on the
    /// digit beside it rather than on the far side with its line cut.
    fn climbing(&self, line: SpiderLine, position: Vec2, radius: f32) -> SpiderIntent {
        let away = position.distance_to(self.climb_from) > 2.5 * radius;
        SpiderIntent {
            reel: (line.distance / (4.0 * radius)).clamp(0.25, 1.0),
            grip: line.distance <= 1.6 * radius
                || (self.catch_all && self.phase_tick > self.ticks(22) && away),
            ..SpiderIntent::default()
        }
    }

    /// Along the digit for a while, upward where the way is clear, and then
    /// a swing, another crawl or a crossing.
    fn crawl(
        &mut self,
        state: &SpiderFixtureState,
        published: &[DigitSurface],
        surroundings: Surroundings,
    ) -> SpiderIntent {
        let grip = SpiderIntent {
            grip: true,
            ..SpiderIntent::default()
        };
        if self.phase_tick == 1 {
            let boxes = Self::boxes(published);
            if let Some(held) = Self::held_box(&boxes, state) {
                self.slot = held.slot;
            }
            self.direction = self.climb_direction(state, &boxes);
            let [least, most] = CRAWL_TICKS.map(|ticks| self.ticks(ticks));
            self.crawl_until = if self.can_swing(state, &boxes) && self.swings < MAX_SWINGS {
                // A little way along the underside, and a swing from there.
                self.rng.random_range(least / 4..=least / 2)
            } else {
                self.rng.random_range(least..=most)
            };
        }
        if !Self::holds_digit(state) {
            if matches!(state.support, Some(Hold::Frame(_))) {
                // The frame is a place to leave from.
                self.leave(state);
                return grip;
            }
            self.enter(ClockSpiderPhase::Recovering);
            return grip;
        }
        if self.age >= self.evade_until
            && let Some(actor) =
                surroundings.nearest(state.spider.position, 3.2 * state.spider.radius)
        {
            let up = state.spider.up;
            let tangent = Vec2::new(up.y, -up.x) * self.direction;
            if (actor - state.spider.position).dot(tangent) > 0.0 {
                self.direction = -self.direction;
                self.evade_until = self.age + self.ticks(60);
                self.crawl_until = self.crawl_until.max(self.phase_tick + self.ticks(45));
            }
        }
        // A line from the climb that brought it here is in the way of a
        // crawl round a corner.
        let crawling = SpiderIntent {
            crawl: self.direction,
            cut: state.spider.line.is_some(),
            ..grip
        };
        if self.phase_tick < self.crawl_until {
            // The first underside it comes to is the first swing's.
            if self.swings == 0
                && self.phase_tick >= self.ticks(SLACK_TICKS)
                && self.can_swing(state, &Self::boxes(published))
            {
                self.enter(ClockSpiderPhase::Swinging);
                return grip;
            }
            return crawling;
        }
        // What next. A swing wants an underside to drop from, where the
        // line it hangs by cannot cross the cell it is tied to.
        let boxes = Self::boxes(published);
        let roll: f32 = self.rng.random_range(0.0..1.0);
        if self.can_swing(state, &boxes)
            && self.swings < MAX_SWINGS
            && (self.swings == 0 || roll < 0.3)
        {
            self.enter(ClockSpiderPhase::Swinging);
            return grip;
        }
        if roll < 0.7 {
            self.enter(ClockSpiderPhase::Crawling);
            return crawling;
        }
        // Across to the digit next door, if a line reaches it.
        let other = if self.slot <= 1 {
            self.slot + 1
        } else {
            self.slot - 1
        };
        if self
            .side_marks(&boxes, other, state.spider.position, state.spider.radius)
            .is_empty()
        {
            self.enter(ClockSpiderPhase::Crawling);
            return crawling;
        }
        self.slot = other;
        self.enter(ClockSpiderPhase::Crossing);
        self.cross(state, published)
    }

    /// A line tied at its feet, some of it let out, and a drop to hang and
    /// swing on it below the digit.
    fn swing(&mut self, state: &SpiderFixtureState, surroundings: Surroundings) -> SpiderIntent {
        let idle = SpiderIntent::default();
        let grip = SpiderIntent { grip: true, ..idle };
        let letting_out = self.ticks(SLACK_TICKS) + 2;
        if self.phase_tick <= letting_out {
            if !Self::holds_digit(state) {
                self.enter(ClockSpiderPhase::Recovering);
                return grip;
            }
            if state.spider.shot.is_some() {
                return grip;
            }
            if state.spider.line.is_none() {
                if self.phase_tick > 2 {
                    // The line at its feet did not tie: crawl on instead.
                    self.enter(ClockSpiderPhase::Crawling);
                    return grip;
                }
                // At the legs' hold on the cell, which a shot along the
                // cell's normal from a body on its corner would miss.
                let aim = state
                    .spider
                    .support
                    .map_or(-state.spider.up, |s| s.point - state.spider.position);
                return SpiderIntent {
                    shoot: Some(aim),
                    ..grip
                };
            }
            let line = state.spider.line.expect("a line");
            let tied_here = matches!(
                (state.anchor, state.support),
                (Some(Hold::Surface { id: anchor, .. }), Some(Hold::Surface { id: held, .. }))
                    if anchor == held
            );
            if !tied_here {
                // Tied to something else: no swing from here.
                self.enter(ClockSpiderPhase::Crawling);
                return SpiderIntent { cut: true, ..grip };
            }
            if line.length < self.swing_line(line.anchor.y, state.spider.radius) {
                return SpiderIntent { reel: -1.0, ..grip };
            }
            // Enough let out: drop.
            self.phase_tick = letting_out;
            return grip;
        }
        if state.spider.line.is_none() {
            // Nothing tied, or a shot still on its way: the crawl goes on,
            // or a fall is recovered from.
            self.enter(ClockSpiderPhase::Crawling);
            return SpiderIntent { cut: true, ..grip };
        }
        if self.phase_tick == letting_out + 1 {
            self.swings += 1;
        }
        let startled = surroundings
            .nearest(state.spider.position, 3.5 * state.spider.radius)
            .is_some();
        if startled || self.phase_tick >= letting_out + self.ticks(SWING_TICKS) {
            self.enter(ClockSpiderPhase::Climbing);
            self.climb_from = state.spider.position;
            return SpiderIntent { reel: 1.0, ..idle };
        }
        idle
    }

    /// After a fall or a lost line: catch what is there, and from the floor
    /// walk under the nearest digit and climb it on a line.
    fn recover(
        &mut self,
        state: &SpiderFixtureState,
        published: &[DigitSurface],
        surroundings: Surroundings,
    ) -> SpiderIntent {
        self.recover_with_mode(state, published, surroundings, false, true)
    }

    fn recover_with_mode(
        &mut self,
        state: &SpiderFixtureState,
        published: &[DigitSurface],
        surroundings: Surroundings,
        leaving: bool,
        allow_leave: bool,
    ) -> SpiderIntent {
        let idle = SpiderIntent::default();
        let grip = SpiderIntent { grip: true, ..idle };
        if allow_leave && !leaving && self.phase_tick == 1 {
            self.recoveries += 1;
            self.floor_stall_pos = state.spider.position;
            self.floor_stall_since = self.age;
        }
        if Self::holds_digit(state) {
            if self.catching {
                self.climbs += 1;
            }
            self.enter(ClockSpiderPhase::Crawling);
            return grip;
        }
        if matches!(state.support, Some(Hold::Floor)) && !self.landed {
            self.landed = true;
            if allow_leave {
                self.falls += 1;
            }
            self.floor_stall_pos = state.spider.position;
            self.floor_stall_since = self.age;
            self.floor_shot_retries = 0;
        }
        if state.spider.shot.is_some() {
            return grip;
        }
        if allow_leave && !leaving && self.phase_tick > 3 * self.ticks(STEP_LIMIT_TICKS) {
            self.leave(state);
            return grip;
        }
        if let Some(line) = state.spider.line
            && Self::tied_to_digit(state)
        {
            self.platform_climb_ticks = 0;
            let r = state.spider.radius;
            if self.duck_course {
                let slow = state.spider.velocity.length() < 0.25 * r * self.layout.room_pace();
                if slow {
                    self.line_stall_ticks += 1;
                } else {
                    self.line_stall_ticks = 0;
                }
                if self.line_stall_ticks > self.ticks(90) {
                    self.line_stall_ticks = 0;
                    self.floor_shot_retries += 1;
                    return SpiderIntent { cut: true, ..grip };
                }
                if leaving {
                    return self.climbing(line, state.spider.position, r);
                }
            }
            self.enter(ClockSpiderPhase::Climbing);
            self.climb_from = state.spider.position;
            return SpiderIntent { reel: 1.0, ..idle };
        }
        self.line_stall_ticks = 0;
        let ceiling_or_beam = [
            FramePart::CeilingLeft,
            FramePart::CeilingRight,
            FramePart::Beam,
        ];
        if allow_leave
            && self.duck_course
            && !leaving
            && self.phase_tick > self.ticks(150)
            && Self::tied_to(state, &ceiling_or_beam)
        {
            // A recovery shot that reached the ceiling or beam after stalling
            // on a course is already on the exit line: climb it instead of
            // dropping back to the floor.
            self.leave(state);
            return self.climbing(
                state.spider.line.expect("a line"),
                state.spider.position,
                state.spider.radius,
            );
        }
        // Keep reeling up a line anchored to an overhead Duck course platform
        // even after releasing foot support on the floor below.
        if self.duck_course
            && let Some(intent) = self.climbing_platform(state)
        {
            return intent;
        }
        match state.support {
            Some(Hold::Floor) => {
                let r = state.spider.radius;
                let pos = state.spider.position;
                let boxes = Self::boxes(published);
                let limit = self.layout.canopy_y - pos.y;
                let avoid = (self.duck_course && leaving)
                    .then_some(self.avoid_slot)
                    .flatten();
                if self.duck_course {
                    // Track stalled progress on the floor or an elevated platform.
                    if pos.distance_to(self.floor_stall_pos) > 2.5 * r {
                        self.floor_stall_pos = pos;
                        self.floor_stall_since = self.age;
                        self.floor_shot_retries = 0;
                    }
                    let stalled = self.age >= self.floor_stall_since + self.ticks(110);
                    // Commit briefly past a just-rounded corner or stall-escape
                    // reversal before reconsidering vertical/horizontal direction.
                    if self.age < self.floor_round_until {
                        return SpiderIntent {
                            crawl: self.floor_round_dir,
                            cut: state.spider.line.is_some(),
                            ..grip
                        };
                    }
                    // On the side or underside of a duck course obstacle/platform:
                    // normally climb up onto its top and commit past the corner;
                    // if leaving after already stalling on a pinched digit, drop
                    // cleanly away from the obstacle onto a lower surface so we
                    // can climb a clear digit instead; otherwise if stalled, fire
                    // silk outward-and-upward away from the wall to break free.
                    if state.spider.up.y <= 0.5 {
                        if leaving
                            && self.digit_stalls >= 1
                            && pos.y > self.layout.floor_y + 4.0 * r
                        {
                            self.avoid_slot = Some(self.slot);
                            self.digit_stalls = 0;
                            self.floor_round_until = 0;
                            self.exit_drop_until = self.age + self.ticks(40);
                            self.floor_shot_retries = 0;
                            return SpiderIntent {
                                cut: state.spider.line.is_some(),
                                ..idle
                            };
                        }
                        let up_crawl = if state.spider.up.x.abs() > 0.3 {
                            -state.spider.up.x.signum()
                        } else {
                            self.direction
                        };
                        if stalled {
                            let out_x = if state.spider.up.x.abs() > 0.2 {
                                state.spider.up.x.signum()
                            } else if self.floor_shot_retries.is_multiple_of(2) {
                                1.0
                            } else {
                                -1.0
                            };
                            let angle_x = match self.floor_shot_retries % 3 {
                                0 => out_x * 0.65,
                                1 => out_x * 1.15,
                                _ => out_x * 0.25,
                            };
                            self.floor_shot_retries += 1;
                            self.floor_stall_since = self.age.saturating_sub(self.ticks(80));
                            return SpiderIntent {
                                shoot: Some(Vec2::new(angle_x, 1.0)),
                                cut: state.spider.line.is_some(),
                                ..grip
                            };
                        }
                        self.floor_round_dir = up_crawl;
                        self.floor_round_until = self.age + self.ticks(20);
                        return SpiderIntent {
                            crawl: up_crawl,
                            cut: state.spider.line.is_some(),
                            ..grip
                        };
                    }
                    let overhead_digit = Self::above(&boxes, pos, None, limit, r);
                    let overhead_usable = overhead_digit.is_some_and(|b| Some(b.slot) != avoid);
                    // While leaving from a floor/platform top, if clear sky reaches
                    // the ceiling or beam, shoot straight up to exit immediately.
                    if leaving && overhead_digit.is_none() && self.climb_leads_up(&boxes, state) {
                        return SpiderIntent {
                            shoot: Some(Vec2::Y),
                            cut: state.spider.line.is_some(),
                            ..grip
                        };
                    }
                    // On an elevated platform (above the ordinary room floor) or
                    // when horizontal movement has stalled on a course obstacle,
                    // take a direct silk shot to an overhead or nearby digit mark
                    // rather than walking off the platform edge.
                    let elevated = pos.y > self.layout.floor_y + 2.5 * r;
                    if elevated || stalled {
                        if overhead_usable && self.floor_shot_retries == 0 {
                            self.floor_shot_retries += 1;
                            return SpiderIntent {
                                shoot: Some(Vec2::Y),
                                cut: state.spider.line.is_some(),
                                ..grip
                            };
                        }
                        let marks = self.course_digit_marks(&boxes, pos, r, avoid);
                        let idx = self
                            .floor_shot_retries
                            .saturating_sub(usize::from(overhead_usable) as u32)
                            as usize;
                        if let Some(mark) = marks.get(idx).copied() {
                            self.slot = mark.slot;
                            self.floor_shot_retries += 1;
                            return SpiderIntent {
                                shoot: Some(mark.point - pos),
                                cut: state.spider.line.is_some(),
                                ..grip
                            };
                        }
                        if stalled && self.climb_leads_up(&boxes, state) {
                            self.floor_stall_since = self.age;
                            self.floor_shot_retries = 0;
                            return SpiderIntent {
                                shoot: Some(Vec2::Y),
                                cut: state.spider.line.is_some(),
                                ..grip
                            };
                        }
                    }
                }
                // Bounded evasion when a duck or crow approaches on the floor:
                // zip straight up if a digit hangs overhead, or skitter away
                // for a bounded burst without oscillating against a stationary actor.
                if let Some(actor) = surroundings.nearest(pos, 4.5 * r) {
                    if Self::above(&boxes, pos, None, limit, 0.0)
                        .is_some_and(|b| Some(b.slot) != avoid)
                        && self.floor_shot_retries < 2
                    {
                        self.floor_shot_retries += 1;
                        return SpiderIntent {
                            shoot: Some(Vec2::Y),
                            cut: state.spider.line.is_some(),
                            ..grip
                        };
                    }
                    if self.age >= self.floor_evade_cooldown_until {
                        self.floor_evade_dir = if pos.x >= actor.x { 1.0 } else { -1.0 };
                        self.floor_evade_until = self.age + self.ticks(40);
                        self.floor_evade_cooldown_until = self.age + self.ticks(200);
                    }
                }
                if self.age < self.floor_evade_until {
                    let (low, high) = SpiderFixture::room(self.layout);
                    let away = self.floor_evade_dir;
                    let has_room = (away > 0.0 && high.x - pos.x > 2.5 * r)
                        || (away < 0.0 && pos.x - low.x > 2.5 * r);
                    if has_room {
                        return SpiderIntent {
                            crawl: away,
                            cut: state.spider.line.is_some(),
                            ..grip
                        };
                    }
                    self.floor_evade_until = 0;
                }
                // Under the nearest clear digit above us by its lowest cell, then straight up.
                let Some(target) =
                    Self::ascent_mark(&boxes, pos, self.layout.pitch, r, surroundings, avoid)
                else {
                    // Already at or above the lowest cells: shoot straight up.
                    return SpiderIntent {
                        shoot: Some(Vec2::Y),
                        cut: state.spider.line.is_some(),
                        ..grip
                    };
                };
                self.slot = target.slot;
                let dx = target.point.x - pos.x;
                if dx.abs() > 0.3 * r {
                    return SpiderIntent {
                        crawl: dx.signum(),
                        cut: state.spider.line.is_some(),
                        ..grip
                    };
                }
                SpiderIntent {
                    shoot: Some(Vec2::Y),
                    cut: state.spider.line.is_some(),
                    ..grip
                }
            }
            Some(Hold::Frame(FramePart::LeftRail | FramePart::RightRail)) => {
                // On a rail: a line to the digit beside it, once, and after
                // that the way out from here.
                if allow_leave && (self.rail_crossings > 0 || self.time_to_leave(state)) {
                    self.leave(state);
                    return grip;
                }
                self.rail_crossings += 1;
                self.slot = if state.spider.up.x > 0.0 { 0 } else { 3 };
                self.enter(ClockSpiderPhase::Crossing);
                self.cross(state, published)
            }
            Some(Hold::Frame(_)) => {
                // The ceiling: a fine place to leave from when autonomous.
                if allow_leave {
                    self.leave(state);
                }
                grip
            }
            Some(Hold::Surface { .. } | Hold::Rigid(_) | Hold::Retired(_)) => grip,
            None => {
                if self.duck_course
                    && let Some(intent) = self.escape_stalled_free(state, published, leaving)
                {
                    return intent;
                }
                // Falling, or hanging on a line to the beam or the ceiling:
                // let it down to the floor.
                SpiderIntent {
                    reel: if state.spider.line.is_some() {
                        -1.0
                    } else {
                        0.0
                    },
                    ..grip
                }
            }
        }
    }

    fn leave(&mut self, state: &SpiderFixtureState) {
        self.enter(ClockSpiderPhase::Leaving);
        self.direction = self.climb_direction(state, &[]);
        self.crawl_until = 0;
        self.pick_direction = true;
        self.stepping = false;
        self.exit = match state.support {
            Some(Hold::Frame(FramePart::CeilingLeft | FramePart::CeilingRight)) => Exit::ToHatch,
            Some(Hold::Frame(FramePart::Beam)) => Exit::Out,
            _ => Exit::ToTop,
        };
    }

    /// The next step of the way out, started afresh.
    fn step_exit(&mut self, exit: Exit, position: Vec2) {
        self.exit = exit;
        self.phase_tick = 0;
        self.retries = 0;
        self.target = None;
        self.crawl_until = 0;
        self.climb_from = position;
        self.pick_direction = true;
        self.stepping = false;
        self.platform_climb_ticks = 0;
        self.floor_round_until = 0;
        self.floor_evade_until = 0;
        self.floor_stall_pos = position;
        self.floor_stall_since = self.age;
        self.floor_shot_retries = 0;
        self.line_stall_ticks = 0;
        self.digit_stall_pos = position;
        self.digit_stall_since = self.age;
        self.digit_stalls = 0;
        self.exit_drop_until = 0;
        if exit != Exit::ToTop {
            self.avoid_slot = None;
        }
        self.free_stall_pos = position;
        self.free_stall_since = self.age;
    }

    /// The way out, step by step.
    fn exit_step(
        &mut self,
        state: &SpiderFixtureState,
        published: &[DigitSurface],
        surroundings: Surroundings,
    ) -> SpiderIntent {
        let idle = SpiderIntent::default();
        let grip = SpiderIntent { grip: true, ..idle };
        let layout = self.layout;
        let r = state.spider.radius;
        let position = state.spider.position;
        let out_of_view = position.y > layout.bounds_max.y;
        let ceiling = [FramePart::CeilingLeft, FramePart::CeilingRight];
        let climbing = |visit: &Self, line: SpiderLine| visit.climbing(line, position, r);
        match self.exit {
            Exit::ToTop => {
                if Self::on_ceiling(state) {
                    self.step_exit(Exit::ToHatch, position);
                    return grip;
                }
                if out_of_view {
                    self.step_exit(Exit::Out, position);
                    return grip;
                }
                if Self::tied_to(state, &ceiling) {
                    self.step_exit(Exit::ToCeiling, position);
                    return climbing(self, state.spider.line.expect("a line"));
                }
                if Self::tied_to(state, &[FramePart::Beam]) {
                    self.step_exit(Exit::Out, position);
                    return climbing(self, state.spider.line.expect("a line"));
                }
                if state.spider.shot.is_some() {
                    return grip;
                }
                if self.duck_course && self.age < self.exit_drop_until {
                    let landed_top =
                        matches!(state.support, Some(Hold::Floor)) && state.spider.up.y > 0.5;
                    if position.y <= layout.floor_y + 4.0 * r
                        || landed_top
                        || matches!(state.support, Some(Hold::Frame(_)))
                    {
                        self.exit_drop_until = 0;
                    } else {
                        return SpiderIntent {
                            cut: state.spider.line.is_some(),
                            ..idle
                        };
                    }
                }
                match state.support {
                    Some(Hold::Floor) => {
                        return self.recover_for_exit(state, published, surroundings);
                    }
                    Some(Hold::Frame(FramePart::LeftRail | FramePart::RightRail)) => {
                        // Into the ceiling from the top of the rail, and
                        // from lower down a line straight up to it, which a
                        // crawl up a tall view's rail would take too long
                        // to reach.
                        if position.y >= layout.canopy_y - 3.0 * r {
                            return SpiderIntent {
                                crawl: -state.spider.up.x.signum(),
                                cut: state.spider.line.is_some(),
                                ..grip
                            };
                        }
                        if self.phase_tick % 20 == 1 {
                            return SpiderIntent {
                                shoot: Some(Vec2::Y),
                                cut: state.spider.line.is_some(),
                                ..grip
                            };
                        }
                        return grip;
                    }
                    Some(Hold::Frame(_)) => return grip,
                    Some(Hold::Surface { .. } | Hold::Rigid(_) | Hold::Retired(_)) => {}
                    None => {
                        if let Some(line) = state.spider.line
                            && Self::tied_to_digit(state)
                        {
                            // Hanging under a digit: back onto it, cutting free
                            // if wedged beneath a duck platform/overhang or
                            // stuck at `min_line` unable to grip the digit.
                            if self.duck_course {
                                self.platform_climb_ticks = 0;
                                let slow = state.spider.velocity.length()
                                    < 0.25 * r * self.layout.room_pace();
                                if slow {
                                    self.line_stall_ticks += 1;
                                } else {
                                    self.line_stall_ticks = 0;
                                }
                                if self.line_stall_ticks > self.ticks(90) {
                                    self.line_stall_ticks = 0;
                                    self.floor_shot_retries += 1;
                                    return SpiderIntent { cut: true, ..grip };
                                }
                            }
                            return climbing(self, line);
                        }
                        self.line_stall_ticks = 0;
                        if self.duck_course
                            && let Some(intent) = self.climbing_platform(state)
                        {
                            return intent;
                        }
                        if self.duck_course
                            && let Some(intent) = self.escape_stalled_free(state, published, true)
                        {
                            return intent;
                        }
                        // Falling, or hanging on a line to nothing useful:
                        // down to the floor and up from there.
                        return SpiderIntent {
                            reel: if state.spider.line.is_some() {
                                -1.0
                            } else {
                                0.0
                            },
                            ..grip
                        };
                    }
                }
                // On a digit.
                if let Some(line) = state.spider.line
                    && let Some(Hold::Surface { id, .. }) = state.anchor
                    && line.anchor.y > position.y + 2.0 * r
                {
                    // A shot up that tied to a cell higher up: a step on the
                    // way, climbed once; a line back to the last step is
                    // going round in circles, so the crawl goes on instead.
                    if self.last_step == Some(id) {
                        self.target = None;
                        self.crawl_until = self.phase_tick + self.ticks(SKY_SEARCH_TICKS);
                    } else {
                        self.last_step = Some(id);
                        self.stepping = true;
                        return climbing(self, line);
                    }
                }
                if self.stepping {
                    // The step is climbed: the way on from here is chosen
                    // afresh.
                    self.stepping = false;
                    self.pick_direction = true;
                    self.target = None;
                }
                if self.target.take().is_some() {
                    // The shot did not tie: crawl on a while before another.
                    self.retries += 1;
                    self.crawl_until = self.phase_tick + self.ticks(SKY_SEARCH_TICKS) / 4;
                }
                let boxes = Self::boxes(published);
                let held_box = Self::held_box(&boxes, state);
                if let Some(held) = held_box
                    && Some(held.slot) != self.avoid_slot
                    && held.slot != self.slot
                {
                    self.slot = held.slot;
                    self.digit_stalls = 0;
                }
                // Once a Duck platform has already blocked this digit, skip
                // upward steps back into the same digit slot so the spider
                // crawls cleanly out to clear sky or drops to a clear digit
                // rather than yo-yoing back into the blocked overhang.
                let same_slot_after_stall = self.digit_stalls > 0
                    && held_box.is_some_and(|held| {
                        Self::above(
                            &boxes,
                            position,
                            Some(held.id),
                            layout.canopy_y - position.y,
                            0.0,
                        )
                        .is_some_and(|target| target.slot == held.slot)
                    });
                if !same_slot_after_stall
                    && self.phase_tick >= self.crawl_until
                    && let Some(aim) = Self::aim_up(state)
                    && self.climb_leads_up(&boxes, state)
                {
                    self.target = Some(Target {
                        slot: self.slot,
                        point: position + aim,
                    });
                    return SpiderIntent {
                        shoot: Some(aim),
                        cut: state.spider.line.is_some(),
                        ..grip
                    };
                }
                // Arriving on a top or under a cell: round to its side by an
                // end of its row it can get round. Then on the way it is
                // going, which keeps the digit on the same side and so,
                // round every corner and out of any pocket, goes the whole
                // way round the digit. If a duck platform blocks that side,
                // reverse once stalled; if both sides of the digit are pinched
                // by intersecting platforms, drop cleanly to a lower surface
                // and climb a clear digit instead.
                if self.duck_course && position.distance_to(self.digit_stall_pos) > 2.0 * r {
                    self.digit_stall_pos = position;
                    self.digit_stall_since = self.age;
                }
                if self.duck_course && self.age >= self.digit_stall_since + self.ticks(100) {
                    self.digit_stalls = self.digit_stalls.saturating_add(1);
                    self.digit_stall_pos = position;
                    self.digit_stall_since = self.age;
                    if self.digit_stalls >= 2 && position.y > layout.floor_y + 4.0 * r {
                        self.avoid_slot = held_box.map(|b| b.slot);
                        self.digit_stalls = 0;
                        self.floor_round_until = 0;
                        self.exit_drop_until = self.age + self.ticks(40);
                        self.floor_shot_retries = 0;
                        return SpiderIntent {
                            cut: state.spider.line.is_some(),
                            ..idle
                        };
                    }
                    self.direction = -self.direction;
                    self.pick_direction = false;
                } else if self.pick_direction
                    && let Some(direction) = Self::to_row_end(&boxes, state)
                {
                    self.direction = direction;
                    self.pick_direction = false;
                }
                SpiderIntent {
                    crawl: self.direction,
                    cut: state.spider.line.is_some(),
                    ..grip
                }
            }
            Exit::ToCeiling => {
                if Self::on_ceiling(state) {
                    self.step_exit(Exit::ToHatch, position);
                    return grip;
                }
                if Self::tied_to(state, &[FramePart::Beam]) {
                    self.step_exit(Exit::Out, position);
                    return climbing(self, state.spider.line.expect("a line"));
                }
                match state.spider.line {
                    Some(line) if Self::tied_to(state, &ceiling) => {
                        let stalled = self.phase_tick > self.ticks(130)
                            && state.spider.velocity.length() < 0.23 * r * self.layout.room_pace()
                            && line.distance > 2.0 * r;
                        if stalled || self.phase_tick > self.ticks(STEP_LIMIT_TICKS) {
                            // Wedged under a digit the line runs past, or
                            // hanging under a ceiling it cannot catch.
                            self.step_exit(Exit::ToTop, position);
                            return SpiderIntent { cut: true, ..grip };
                        }
                        if matches!(state.support, Some(Hold::Frame(_)))
                            && position.y >= layout.canopy_y - 3.0 * r
                        {
                            // Held to the top of a rail: into the ceiling.
                            return SpiderIntent {
                                crawl: -state.spider.up.x.signum(),
                                ..grip
                            };
                        }
                        climbing(self, line)
                    }
                    _ => {
                        // The line is gone: from wherever it is now.
                        self.step_exit(Exit::ToTop, position);
                        grip
                    }
                }
            }
            Exit::ToHatch => {
                if out_of_view {
                    self.step_exit(Exit::Out, position);
                    return grip;
                }
                if !Self::on_ceiling(state) {
                    // Off the ceiling: hanging on a line to it, or fallen.
                    self.step_exit(
                        if Self::tied_to(state, &ceiling) {
                            Exit::ToCeiling
                        } else {
                            Exit::ToTop
                        },
                        position,
                    );
                    return grip;
                }
                // Toward the hatch along the ceiling, and up its side: a
                // positive crawl goes leftward along a ceiling.
                let crawl = if position.x < 0.0 { -1.0 } else { 1.0 };
                SpiderIntent {
                    crawl,
                    cut: state.spider.line.is_some(),
                    ..grip
                }
            }
            Exit::Out => {
                let (beam, _) = FramePart::Beam.rect(layout);
                let gone = position.y - r >= layout.bounds_max.y
                    && ((Self::tied_to(state, &[FramePart::Beam])
                        && position.y >= beam.y - 2.0 * r)
                        || self.phase_tick > self.ticks(260));
                if gone {
                    self.done = true;
                    return idle;
                }
                if state.spider.shot.is_some() {
                    return idle;
                }
                if self.duck_course && Self::on_ceiling(state) && !out_of_view {
                    // Caught the ceiling underside beside the hatch while
                    // reeling toward the beam: crawl into the hatch from here
                    // instead of bouncing off the lip.
                    self.step_exit(Exit::ToHatch, position);
                    return grip;
                }
                if let Some(line) = state.spider.line
                    && Self::tied_to(state, &[FramePart::Beam])
                {
                    let half_hatch = HATCH_WIDTH_PITCH * layout.pitch * 0.5;
                    let near_ceiling_lip = self.duck_course
                        && !out_of_view
                        && position.y >= layout.canopy_y - 3.0 * r
                        && position.x.abs() > half_hatch - r;
                    return SpiderIntent {
                        reel: 1.0,
                        grip: line.distance <= r || near_ceiling_lip,
                        ..idle
                    };
                }
                if !Self::on_ceiling(state) {
                    if !out_of_view {
                        // Fallen back in: the way out from the start.
                        self.step_exit(Exit::ToTop, position);
                    }
                    return grip;
                }
                let half_hatch = HATCH_WIDTH_PITCH * layout.pitch * 0.5;
                if position.x.abs() > half_hatch + layout.pitch - r {
                    // Past the end of the beam: back toward the hatch along
                    // the top of the ceiling.
                    return SpiderIntent {
                        crawl: -position.x.signum(),
                        ..grip
                    };
                }
                if self.phase_tick % 20 == 1 {
                    return SpiderIntent {
                        shoot: Some(Vec2::Y),
                        cut: state.spider.line.is_some(),
                        ..grip
                    };
                }
                grip
            }
        }
    }

    /// From the floor during the exit: the same walk and climb a recovery
    /// makes, after which clear sky is sought again.
    fn recover_for_exit(
        &mut self,
        state: &SpiderFixtureState,
        published: &[DigitSurface],
        surroundings: Surroundings,
    ) -> SpiderIntent {
        let phase_tick = self.phase_tick;
        self.phase = ClockSpiderPhase::Recovering;
        let intent = self.recover_with_mode(state, published, surroundings, true, true);
        if self.phase == ClockSpiderPhase::Recovering {
            self.phase = ClockSpiderPhase::Leaving;
            self.phase_tick = phase_tick;
        } else if self.phase != ClockSpiderPhase::Leaving {
            // A climb or a crawl: back to the exit once it is on the digit.
            self.phase = ClockSpiderPhase::Leaving;
            self.exit = Exit::ToTop;
            self.phase_tick = phase_tick;
        }
        intent
    }

    pub fn diagnostics(&self, state: &SpiderFixtureState) -> ClockSpiderState {
        let milli = |value: f32| (value * 1000.0).round() as i32;
        let hold = |hold: Hold| match hold {
            Hold::Surface { id, departing, .. } => ClockSpiderHold::Surface {
                id: id.get(),
                departing,
            },
            Hold::Retired(id) => ClockSpiderHold::Surface {
                id: id.get(),
                departing: true,
            },
            Hold::Rigid(body) => ClockSpiderHold::Rigid {
                entity: body.entity.value(),
            },
            Hold::Frame(part) => ClockSpiderHold::Frame {
                part: match part {
                    FramePart::LeftRail => ClockSpiderFramePart::LeftRail,
                    FramePart::RightRail => ClockSpiderFramePart::RightRail,
                    FramePart::CeilingLeft => ClockSpiderFramePart::CeilingLeft,
                    FramePart::CeilingRight => ClockSpiderFramePart::CeilingRight,
                    FramePart::Beam => ClockSpiderFramePart::Beam,
                },
            },
            Hold::Floor => ClockSpiderHold::Floor,
        };
        ClockSpiderState {
            visit_id: self.visit_id,
            seed: self.seed,
            phase: self.phase,
            phase_tick: self.phase_tick,
            age_ticks: self.age,
            remaining_ticks: self.remaining(),
            position_milli: [
                milli(state.spider.position.x),
                milli(state.spider.position.y),
            ],
            velocity_milli: [
                milli(state.spider.velocity.x),
                milli(state.spider.velocity.y),
            ],
            up_milli: [milli(state.spider.up.x), milli(state.spider.up.y)],
            mode: match state.spider.mode {
                SpiderMode::Free => ClockSpiderMode::Free,
                SpiderMode::Crawling => ClockSpiderMode::Crawling,
                SpiderMode::Hanging => ClockSpiderMode::Hanging,
            },
            support: state.support.map(hold),
            anchor: state.anchor.map(hold),
            shooting: state.spider.shot.is_some(),
            line_length_milli: state
                .spider
                .line
                .map(|line| (line.length * 1000.0).round().max(0.0) as u32),
            climbs: self.climbs,
            swings: self.swings,
            falls: self.falls,
            recoveries: self.recoveries,
            failed_exit: self.failed_exit,
            proxies: state.proxies,
        }
    }
}

impl SpiderFixture {
    /// Where a visit starts: under the beam, above the hatch.
    pub(crate) fn visit_start(layout: Layout) -> Vec2 {
        Self::under_beam(layout)
    }
}
