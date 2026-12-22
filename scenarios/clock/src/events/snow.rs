//! One snowfall in the run's arena. A parcel is either one moving body, a
//! single injection into WaterWorld, a packed unit in a deep snowdrift, an
//! exit, or an explicit recovery.
use super::{
    EventPhase, aquarium,
    duck::{self, ArenaTerrain, DuckEvent, arena::CourseGeometry},
};
use crate::{
    DisplaySnapshot, SegmentState,
    arena::{ClockArena, Owner, Population, ids::canonical::*},
    digits,
    evergreen::GrowIn,
    floor::responsive::{FloorShape, ResponsiveFloor, water_config},
    layout::Layout,
};
use engine_common::{ClockEventKind, ClockSnowAmount, ClockSnowState};
use engine_core::Vec2;
use engine_rapier::world::*;
use engine_water::{Parcel, PoolSpec, WaterError, WaterWorld};
use rand::{Rng, SeedableRng, rngs::StdRng};
use std::cell::Cell;

pub(crate) mod snowman;
pub(crate) use snowman::{SNOWMAN_TIERS, Snowman};

pub(crate) const LIMIT: usize = 256;
pub(crate) const PACK_COLUMNS: usize = 48;
pub(crate) const DUCK_RADIUS: f32 = 1.5;
const CONTACT_WORK: usize = LIMIT * 40;
const WATER_LIMIT: usize = 384;
pub(crate) const BUDGET: Population = Population::new(
    LIMIT + 1 + 1 + SNOWMAN_TIERS,
    LIMIT + aquarium::MAX_DIGIT_SOLIDS + PACK_COLUMNS + SNOWMAN_TIERS,
);
const FALL: u64 = 15 * 60;
const MELT: u64 = FALL + 3 * 60;
const DRAIN: u64 = MELT + 10 * 60;
const CLEAR: u64 = DRAIN + 10 * 60;
pub const TICKS: u64 = CLEAR + 2 * 60;

// A deep winter snowfall piles real falling clumps into a granular snowpack
// that grows strictly where snow lands, lets Duck & Crow carve real snow from
// the drift to build a solid pixel-art snowman, and then thaws everything back
// into meltwater.
const DEEP_FALL: u64 = 26 * 60;
const DEEP_MELT: u64 = DEEP_FALL + snowman::BUILD_WINDOW_TICKS;
const DEEP_DRAIN: u64 = DEEP_MELT + 12 * 60;
const DEEP_CLEAR: u64 = DEEP_DRAIN + 12 * 60;
pub const DEEP_TICKS: u64 = DEEP_CLEAR + 2 * 60;

const DT: f64 = 1.0 / 60.0;

// Keep the visible pile size and give each clump the density of loose
// snow. With one meter of depth the water-equivalent area determines both
// the mass that loads a branch and the volume that reaches the floor.
pub(crate) const HALF: Vec2 = Vec2::new(0.8, 0.4);
pub(crate) const UNIT: u64 = 160_000;
const VOLUME: f64 = UNIT as f64 / 1e6;
const DENSITY: f32 = VOLUME as f32 / (4.0 * HALF.x * HALF.y);
// Dry cold-storm powder packs around a 14:1 snow-to-water ratio (~71 kg/m^3):
// 0.16 m^2 water equivalent per clump -> 2.25 m^2 of granular snowpack cross-section.
pub(crate) const PACK_AREA: f32 = 2.25;
// Natural angle of repose (~32 deg) for dry settled snow and gentler (~25 deg)
// while wet and thawing.
const REPOSE_SLOPE: f32 = 0.62;
const MELT_REPOSE_SLOPE: f32 = 0.46;
const DIGITS: PhysicsId = PhysicsId::new(SNOW_DIGITS.start);
const FACE: BodyId = BodyId::new(DIGITS, BodyRole::PRIMARY);
const DRIFT_ID: PhysicsId = PhysicsId::new(SNOW_DRIFT.start);
const DRIFT_BODY: BodyId = BodyId::new(DRIFT_ID, BodyRole::PRIMARY);

// Contact-only ledges on the face, foliage and consolidated snowpack must not
// suddenly push a branch or a visiting duck out of the dial. Only snow parcels
// stand on CATCH / DIGIT_CATCH / PACK_CATCH ledges. Deep blizzards send most
// flakes in the foreground plane (FLAKE_FORE, outside arena::BIRDS so side
// walls hold them inside the room), which lands on the floor and growing
// snowpack (PACK_CATCH) while sweeping cleanly past background digits and
// evergreen branches so digits cap cleanly and resident evergreens keep their
// foliage intact under realistic dial-plane snow load.
const ORDINARY: CollisionGroups = CollisionGroups::new(1, 1 | 2 | 32 | 512);
// Evergreen wood collides with dial-plane snow (FLAKE), ordinary actors, and
// solid snowman tiers, while foreground blizzard flakes (FLAKE_FORE) sweep
// cleanly past it to the ground and snowpack.
const ORDINARY_NO_FORE: CollisionGroups = CollisionGroups::new(1, 1 | 2 | 512);
// Background digit-perch proxies (Crow perches, evergreen wood ledges, and
// stranded perches) collide with ordinary actors and dial-plane snow, while
// excluding both foreground blizzard flakes (FLAKE_FORE) and the solid
// foreground snowman (SNOWMAN_GROUP) so visiting Crow perches never split it.
const DIAL_PERCH: CollisionGroups = CollisionGroups::new(1, 1 | 2);
const FLAKE: CollisionGroups = CollisionGroups::new(2, 1 | 2 | 64 | 128 | 256);
const FLAKE_FORE: CollisionGroups = CollisionGroups::new(32, 1 | 32 | 256);
pub(crate) const CATCH: CollisionGroups = CollisionGroups::new(128, 2);
const DIGIT_CATCH: CollisionGroups = CollisionGroups::new(64, 2);
const PACK_CATCH: CollisionGroups = CollisionGroups::new(256, 2 | 32 | 512);
// Solid pixel-art snowman tiers stand on the snowpack & floor, stack on each
// other, and can be bumped/toppled by a playable duck, while never snagging on
// background digit ledges, evergreen foliage catchers, or loose powder pills.
pub(crate) const SNOWMAN_GROUP: CollisionGroups = CollisionGroups::new(512, 1 | 256 | 512);
pub(crate) fn prepare_contacts(world: &mut PhysicsWorld) {
    world.replace_solver_groups(CollisionGroups::ALL, ORDINARY);
    let mut wood = Vec::new();
    let mut perches = Vec::new();
    for id in world.entity_ids() {
        let v = id.value();
        if EVERGREEN.contains(&v) {
            wood.push(id);
        } else if CROW_PERCHES.contains(&v)
            || WOOD_LEDGES.contains(&v)
            || STRANDED_PERCHES.contains(&v)
        {
            perches.push(id);
        }
    }
    for entity in wood {
        world.replace_entity_solver_groups(entity, ORDINARY, ORDINARY_NO_FORE);
    }
    for entity in perches {
        world.replace_entity_solver_groups(entity, ORDINARY, DIAL_PERCH);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Support {
    Air,
    Digit,
    Floor,
    Tree,
    Actor,
}

enum TreeContact {
    Never,
    SupportedAt(f32),
    Shed,
}

pub(crate) struct Flake {
    body: BodyId,
    slot: usize,
    pub position: Vec2,
    pub angle: f32,
    pub support: Support,
    pub drifting: bool,
    #[cfg(test)]
    pub foreground: bool,
    pub variant: usize,
    thaw: u64,
    settled_ticks: u16,
    overburden: bool,
    stacked_on_snow: bool,
    tree_contact: TreeContact,
}

#[derive(Clone, Copy, Debug)]
struct Timings {
    fall: u64,
    melt: u64,
    drain: u64,
    clear: u64,
    total: u64,
    emit_cap: usize,
}

impl Timings {
    const FLURRY: Self = Self {
        fall: FALL,
        melt: MELT,
        drain: DRAIN,
        clear: CLEAR,
        total: TICKS,
        emit_cap: LIMIT,
    };

    fn deep(layout: Layout) -> Self {
        let span = (layout.bounds_max.x - layout.bounds_min.x - 2.0 * layout.frame_width).max(1.0);
        let digit_mid = layout.face_origin.y + 4.5 * layout.pitch;
        let target_avg_h = ((digit_mid - layout.floor_y) * 0.60).clamp(11.0, 26.0);
        let emit_cap = ((span * target_avg_h / PACK_AREA).round() as usize + 100).clamp(900, 1650);
        Self {
            fall: DEEP_FALL,
            melt: DEEP_MELT,
            drain: DEEP_DRAIN,
            clear: DEEP_CLEAR,
            total: DEEP_TICKS,
            emit_cap,
        }
    }
}

/// Bottom-up granular snowpack that accumulates strictly from landed clumps,
/// relaxes under an angle of repose with exact area conservation, and builds
/// matching `CATCH` colliders so incoming snow settles on the growing drifts.
pub(crate) struct Snowpack {
    pub left: f32,
    pub right: f32,
    pub floor_y: f32,
    pub dx: f32,
    pub max_height_cap: f32,
    pub wind_dir: f32,
    pub supported: [bool; PACK_COLUMNS],
    pub area: [f32; PACK_COLUMNS],
    pub heights: [f32; PACK_COLUMNS],
    pub packed_units: usize,
    thaw_start_packed: usize,
    pub peak_height: f32,
    synced_solid: [f32; PACK_COLUMNS],
    collider_inserted: bool,
    dirty_collider: bool,
    last_sync_tick: u64,
}

fn floor_support_intervals(pools: &[PoolSpec], floor_y: f32) -> Vec<(f64, f64)> {
    let mut spans = Vec::new();
    for pool in pools {
        if pool.bed.is_empty() || pool.column_width <= 0.0 {
            continue;
        }
        for (idx, &bed_y) in pool.bed.iter().enumerate() {
            if (bed_y as f32 - floor_y).abs() < 0.25 {
                let a = pool.left + idx as f64 * pool.column_width;
                let b = a + pool.column_width;
                spans.push((a, b));
            }
        }
    }
    spans.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut merged: Vec<(f64, f64)> = Vec::with_capacity(spans.len());
    for (a, b) in spans {
        if let Some(last) = merged.last_mut()
            && a <= last.1 + 1e-3
        {
            last.1 = last.1.max(b);
        } else {
            merged.push((a, b));
        }
    }
    merged
}

impl Snowpack {
    fn new(layout: Layout, seed: u64, pools: &[PoolSpec]) -> Self {
        let left = layout.bounds_min.x + layout.frame_width;
        let right = layout.bounds_max.x - layout.frame_width;
        let floor_y = layout.floor_y;
        let dx = ((right - left) / PACK_COLUMNS as f32).max(1e-3);
        let max_height_cap = (layout.canopy_y - 12.0 - floor_y).max(6.0);
        let wind_dir = if (seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 63) == 0 {
            1.0
        } else {
            -1.0
        };
        let spans = floor_support_intervals(pools, floor_y);
        let mut supported = [false; PACK_COLUMNS];
        for (i, slot) in supported.iter_mut().enumerate() {
            let col_left = f64::from(left + i as f32 * dx);
            let col_right = f64::from(left + (i + 1) as f32 * dx);
            *slot = spans
                .iter()
                .any(|&(a, b)| a <= col_left + 1e-4 && b >= col_right - 1e-4);
        }
        Self {
            left,
            right,
            floor_y,
            dx,
            max_height_cap,
            wind_dir,
            supported,
            area: [0.0; PACK_COLUMNS],
            heights: [0.0; PACK_COLUMNS],
            packed_units: 0,
            thaw_start_packed: 0,
            peak_height: 0.0,
            synced_solid: [0.0; PACK_COLUMNS],
            collider_inserted: false,
            dirty_collider: false,
            last_sync_tick: 0,
        }
    }

    pub fn is_supported_x(&self, x: f32) -> bool {
        self.supported[self.column_for_x(x)]
    }

    pub fn column_center_x(&self, index: usize) -> f32 {
        self.left + (index as f32 + 0.5) * self.dx
    }

    pub fn column_for_x(&self, x: f32) -> usize {
        let u = ((x - self.left) / (self.right - self.left).max(1e-3)).clamp(0.0, 0.9999);
        (u * PACK_COLUMNS as f32) as usize
    }

    /// Top of the solid `PACK_CATCH` collider column at world `x`.
    pub fn solid_top_y(&self, x: f32) -> f32 {
        let col = self.column_for_x(x);
        let solid_h = self.heights[col] - 0.22;
        if solid_h < 0.14 {
            self.floor_y
        } else {
            self.floor_y + solid_h
        }
    }

    /// Carve one packed clump (`PACK_AREA`) out of the snowpack around `x` to
    /// build a snowman snowball, avoiding `avoid` columns (the snowman's
    /// compacted foundation pad) whenever snow exists elsewhere in the room.
    pub fn scoop_unit(&mut self, x: f32, avoid: Option<(usize, usize)>) -> bool {
        if self.packed_units == 0 {
            return false;
        }
        let mut col = self.column_for_x(x);
        if let Some((lo, hi)) = avoid
            && col >= lo
            && col <= hi
        {
            let mid_x = 0.5 * (self.column_center_x(lo) + self.column_center_x(hi));
            col = if x <= mid_x && lo > 0 {
                lo - 1
            } else if hi + 1 < PACK_COLUMNS {
                hi + 1
            } else {
                lo.saturating_sub(1)
            };
        }
        self.thaw_units_avoiding(col, 1, avoid);
        for i in 0..PACK_COLUMNS {
            self.heights[i] = (self.area[i] / self.dx).max(0.0);
        }
        true
    }

    /// Inclusive column range `(lo, hi)` wide enough to hold the solid flat
    /// pixel snowman base (`>= 4.8 m`) around `center`.
    pub fn pad_range(&self, center: usize) -> (usize, usize) {
        let half_span = if self.dx * 3.0 < 4.8 { 2 } else { 1 };
        let c = center.clamp(half_span, PACK_COLUMNS - 1 - half_span);
        (c - half_span, c + half_span)
    }

    /// Conservatively level a flat pad wide enough for the solid pixel snowman
    /// base around `center`, with zero area created or lost.
    pub fn flatten_pad(&mut self, center: usize) -> (usize, usize) {
        let (lo, hi) = self.pad_range(center);
        let count = (hi - lo + 1) as f32;
        let avg: f32 = self.area[lo..=hi].iter().sum::<f32>() / count;
        for col in lo..=hi {
            self.area[col] = avg;
            self.heights[col] = (avg / self.dx).max(0.0);
        }
        self.dirty_collider = true;
        (lo, hi)
    }

    /// Pick a broad, snow-rich interior column and matching entry/rolling flank
    /// `(col, duck_side)` together so the builder duck has a continuous
    /// supported bank, clear headroom under the canopy, standing clearance past
    /// the Base cuboid, and real rolling distance inside the doorway ramp.
    pub fn choose_snowman_site(
        &self,
        layout: Layout,
        world: &PhysicsWorld,
        stand_offset: f32,
        safe_left: f32,
        safe_right: f32,
        door_clear_abs: f32,
    ) -> Option<(usize, f32)> {
        let tree_pts: Vec<Vec2> = world
            .entity_ids()
            .filter(|id| EVERGREEN.contains(&id.value()))
            .filter_map(|id| world.motion(BodyId::new(id, BodyRole::PRIMARY)))
            .map(|m| m.position)
            .collect();
        let min_col = 5usize;
        let max_col = PACK_COLUMNS.saturating_sub(6);
        let min_roll_run = 3.0_f32;
        let require_full_flank = safe_right - safe_left >= stand_offset + min_roll_run;
        let preferred_side = -self.wind_dir;
        let mut best: Option<(usize, f32, f32)> = None;
        for col in min_col..=max_col {
            let (lo, hi) = self.pad_range(col);
            if !(lo..=hi).all(|c| self.supported[c]) {
                continue;
            }
            let h = self.heights[col];
            let top = self.floor_y + h;
            // Need real snow depth and headroom for the ~10.2m snowman + perched crow.
            if h < 3.0 || top + 12.5 > layout.canopy_y {
                continue;
            }
            let x = self.column_center_x(col);
            let slope = (self.heights[col - 1] - self.heights[col + 1]).abs();
            // Favor gentle, prominent snow crests nicely framed near the middle
            // and clear of resident evergreen wood poking near the snowpack top.
            let center_bonus = 1.0 - (x.abs() / ((self.right - self.left) * 0.5)).min(1.0);
            let tree_penalty = tree_pts
                .iter()
                .map(|&tp| {
                    let dx = (x - tp.x).abs();
                    if dx < 5.0 && tp.y > top - 4.0 {
                        28.0
                    } else {
                        (1.0 - (dx / 12.0).min(1.0)) * 6.0
                    }
                })
                .fold(0.0_f32, f32::max);
            let base_score = h * 0.45 + center_bonus * 8.0 - slope * 2.2 - tree_penalty;
            for side in [-1.0_f32, 1.0_f32] {
                let bank_ok = if side < 0.0 {
                    (0..lo).all(|c| self.supported[c])
                } else {
                    (hi + 1..PACK_COLUMNS).all(|c| self.supported[c])
                };
                if !bank_ok {
                    continue;
                }
                let stand_x = x + side * stand_offset;
                let avail_roll = if side < 0.0 {
                    stand_x - safe_left
                } else {
                    safe_right - stand_x
                };
                if require_full_flank && avail_roll < min_roll_run {
                    continue;
                }
                let crest_bonus = if avail_roll >= 7.8 {
                    4.0
                } else if stand_x.abs() <= (door_clear_abs - 4.8).max(0.0) {
                    2.0
                } else {
                    0.0
                };
                let roll_bonus = avail_roll.clamp(-4.0, 12.0) * 0.25;
                let wind_bonus = if (side - preferred_side).abs() < 0.1 {
                    1.5
                } else {
                    0.0
                };
                let score = base_score + crest_bonus + roll_bonus + wind_bonus;
                if best.is_none_or(|(_, _, s)| score > s) {
                    best = Some((col, side, score));
                }
            }
        }
        best.map(|(col, side, _)| (col, side))
    }

    /// Interpolated snowpack surface y coordinate at world `x`.
    pub fn surface_y(&self, x: f32) -> f32 {
        let span = (self.right - self.left).max(1e-3);
        let scaled = ((x - self.left) / span).clamp(0.0, 1.0) * PACK_COLUMNS as f32 - 0.5;
        let i0 = scaled.floor().clamp(0.0, (PACK_COLUMNS - 1) as f32) as usize;
        let i1 = (i0 + 1).min(PACK_COLUMNS - 1);
        let t = (scaled - i0 as f32).clamp(0.0, 1.0);
        let h = self.heights[i0] * (1.0 - t) + self.heights[i1] * t;
        self.floor_y + h
    }

    pub fn max_height(&self) -> f32 {
        self.heights.iter().copied().fold(0.0_f32, f32::max)
    }

    pub fn total_area(&self) -> f32 {
        self.area.iter().sum()
    }

    /// Deposit one packed clump's cross-sectional area across the supported
    /// columns overlapped by its horizontal footprint `[x - HALF.x, x + HALF.x]`.
    #[cfg(test)]
    fn deposit(&mut self, x: f32, amount: f32) {
        self.deposit_avoiding(x, amount, None);
    }

    /// Deposit one packed clump's area while avoiding any locked snowman
    /// foundation pad columns `avoid` whenever supported columns exist outside it.
    pub fn deposit_avoiding(&mut self, x: f32, amount: f32, avoid: Option<(usize, usize)>) {
        self.packed_units += 1;
        let is_avoided = |col: usize| avoid.is_some_and(|(lo, hi)| col >= lo && col <= hi);
        let x0 = (x - HALF.x).clamp(self.left, self.right);
        let x1 = (x + HALF.x).clamp(self.left, self.right);
        let c0 = (((x0 - self.left) / self.dx).floor() as isize)
            .clamp(0, (PACK_COLUMNS - 1) as isize) as usize;
        let c1 = (((x1 - self.left) / self.dx).floor() as isize)
            .clamp(0, (PACK_COLUMNS - 1) as isize) as usize;
        let mut supported_width = 0.0_f32;
        let mut first_supported = None;
        for col in c0..=c1 {
            if !self.supported[col] || is_avoided(col) {
                continue;
            }
            first_supported.get_or_insert(col);
            let col_left = self.left + col as f32 * self.dx;
            let col_right = col_left + self.dx;
            supported_width += (x1.min(col_right) - x0.max(col_left)).max(0.0);
        }
        if let Some(fallback) = first_supported {
            if supported_width <= 1e-4 {
                self.area[fallback] += amount;
            } else {
                let mut allocated = 0.0_f32;
                for col in c0..=c1 {
                    if !self.supported[col] || is_avoided(col) {
                        continue;
                    }
                    let col_left = self.left + col as f32 * self.dx;
                    let col_right = col_left + self.dx;
                    let overlap = (x1.min(col_right) - x0.max(col_left)).max(0.0);
                    let share = amount * (overlap / supported_width);
                    self.area[col] += share;
                    allocated += share;
                }
                let residual = amount - allocated;
                if residual.abs() > 1e-6 {
                    self.area[fallback] += residual;
                }
            }
        } else {
            let center = self.column_for_x(x);
            let nearest = (0..PACK_COLUMNS)
                .filter(|&c| self.supported[c] && !is_avoided(c))
                .min_by_key(|&c| c.abs_diff(center))
                .or_else(|| {
                    (0..PACK_COLUMNS)
                        .filter(|&c| self.supported[c])
                        .min_by_key(|&c| c.abs_diff(center))
                });
            if let Some(col) = nearest {
                self.area[col] += amount;
            }
        }
        for i in 0..PACK_COLUMNS {
            self.heights[i] = (self.area[i] / self.dx).max(0.0);
        }
        self.dirty_collider = true;
    }

    /// Pick a non-empty column weighted by stored snow area so deeper drifts
    /// shed proportionally more meltwater while thin patches clear smoothly.
    fn pick_thaw_column(&self, rng: &mut StdRng) -> Option<usize> {
        let total = self.total_area();
        if total <= 1e-6 {
            return None;
        }
        let mut target = rng.random_range(0.0..total);
        let mut fallback = None;
        for (i, &a) in self.area.iter().enumerate() {
            if a <= 0.0 {
                continue;
            }
            fallback = Some(i);
            if target <= a {
                return Some(i);
            }
            target -= a;
        }
        fallback
    }

    /// Remove `units` packed clumps (`units * PACK_AREA`) starting at `col`,
    /// spilling outward to the nearest non-empty column if `col` runs dry.
    fn thaw_units(&mut self, col: usize, units: usize) {
        self.thaw_units_avoiding(col, units, None);
    }

    fn thaw_units_avoiding(&mut self, col: usize, units: usize, avoid: Option<(usize, usize)>) {
        self.packed_units = self.packed_units.saturating_sub(units);
        if self.packed_units == 0 {
            self.area = [0.0; PACK_COLUMNS];
            self.heights = [0.0; PACK_COLUMNS];
            self.dirty_collider = true;
            return;
        }
        let mut need = units as f32 * PACK_AREA;
        let is_avoided = |idx: usize| avoid.is_some_and(|(lo, hi)| idx >= lo && idx <= hi);
        for allow_avoided in [false, true] {
            if need <= 1e-6 {
                break;
            }
            if allow_avoided && avoid.is_none() {
                break;
            }
            for dist in 0..PACK_COLUMNS {
                let candidates = if dist == 0 {
                    [Some(col), None]
                } else {
                    [
                        col.checked_sub(dist),
                        (col + dist < PACK_COLUMNS).then_some(col + dist),
                    ]
                };
                for idx in candidates.into_iter().flatten() {
                    if need <= 1e-6 {
                        break;
                    }
                    if !allow_avoided && is_avoided(idx) {
                        continue;
                    }
                    let take = self.area[idx].min(need);
                    self.area[idx] -= take;
                    need -= take;
                }
                if need <= 1e-6 {
                    break;
                }
            }
        }
        self.dirty_collider = true;
    }

    /// Strictly area-conserving granular relaxation:
    /// 1) Angle-of-repose avalanching between adjacent columns,
    /// 2) Soft canopy clearance redistribution if any peak gets near the canopy,
    /// 3) Local spike creep so single-column peaks round into natural mounds,
    /// 4) Gentle downwind surface saltation while the blizzard blows.
    ///
    /// When `locked_pad` is set (during Act 2 snowman build & showcase), columns
    /// in the compacted foundation pad keep their flat terrace level so carving
    /// snowballs on the flanks never undermines the solid stacked tiers.
    fn relax(
        &mut self,
        wind_active: bool,
        melting: bool,
        seconds: f32,
        locked_pad: Option<(usize, usize)>,
    ) {
        let slope = if melting {
            MELT_REPOSE_SLOPE
        } else {
            REPOSE_SLOPE
        };
        let max_dh = self.dx * slope;
        let in_pad = |col: usize| locked_pad.is_some_and(|(lo, hi)| col >= lo && col <= hi);

        // 1. Angle-of-repose avalanche sweeps (alternating direction avoids bias).
        // When `locked_pad` is active, never avalanche snow *into* the snowman's
        // foundation pad (preventing sudden upward collider spikes under resting
        // tiers), while capping gentle outward relaxation off carved cliff edges.
        for pass in 0..3 {
            let forward = pass % 2 == 0;
            for step in 0..(PACK_COLUMNS - 1) {
                let i = if forward {
                    step
                } else {
                    PACK_COLUMNS - 2 - step
                };
                if !self.supported[i] || !self.supported[i + 1] {
                    continue;
                }
                let h0 = self.area[i] / self.dx;
                let h1 = self.area[i + 1] / self.dx;
                let diff = h0 - h1;
                if diff > max_dh {
                    let mut move_area = ((diff - max_dh) * 0.30 * self.dx).min(self.area[i] * 0.45);
                    if in_pad(i + 1) && !in_pad(i) {
                        // Redirect snow piled higher than the pad to whichever
                        // non-pad neighbor (outer flank or opposite pad edge) is
                        // lower, conserving area without raising the foundation pad.
                        let outer = i
                            .checked_sub(1)
                            .filter(|&c| self.supported[c] && !in_pad(c));
                        let opposite = locked_pad
                            .map(|(_, hi)| hi + 1)
                            .filter(|&c| c < PACK_COLUMNS && self.supported[c]);
                        let dst = match (outer, opposite) {
                            (Some(a), Some(b)) => {
                                Some(if self.area[a] <= self.area[b] { a } else { b })
                            }
                            (a, b) => a.or(b),
                        };
                        if let Some(dst) = dst {
                            self.area[i] -= move_area;
                            self.area[dst] += move_area;
                            self.dirty_collider = true;
                        }
                        continue;
                    }
                    if in_pad(i) && !in_pad(i + 1) {
                        move_area = move_area.min(0.03 * self.dx);
                    }
                    self.area[i] -= move_area;
                    self.area[i + 1] += move_area;
                    self.dirty_collider = true;
                } else if -diff > max_dh {
                    let mut move_area =
                        (((-diff) - max_dh) * 0.30 * self.dx).min(self.area[i + 1] * 0.45);
                    if in_pad(i) && !in_pad(i + 1) {
                        let outer =
                            (i + 2 < PACK_COLUMNS && self.supported[i + 2] && !in_pad(i + 2))
                                .then_some(i + 2);
                        let opposite = locked_pad
                            .and_then(|(lo, _)| lo.checked_sub(1))
                            .filter(|&c| self.supported[c]);
                        let dst = match (outer, opposite) {
                            (Some(a), Some(b)) => {
                                Some(if self.area[a] <= self.area[b] { a } else { b })
                            }
                            (a, b) => a.or(b),
                        };
                        if let Some(dst) = dst {
                            self.area[i + 1] -= move_area;
                            self.area[dst] += move_area;
                            self.dirty_collider = true;
                        }
                        continue;
                    }
                    if in_pad(i + 1) && !in_pad(i) {
                        move_area = move_area.min(0.03 * self.dx);
                    }
                    self.area[i + 1] -= move_area;
                    self.area[i] += move_area;
                    self.dirty_collider = true;
                }
            }
        }

        // 2. Keep clear air space under the emission canopy even on extreme aspects.
        let cap_area = self.max_height_cap * self.dx;
        for i in 0..PACK_COLUMNS {
            if !in_pad(i) && self.area[i] > cap_area {
                let excess = self.area[i] - cap_area;
                let left_ok = i > 0 && self.supported[i - 1] && !in_pad(i - 1);
                let right_ok = i + 1 < PACK_COLUMNS && self.supported[i + 1] && !in_pad(i + 1);
                match (left_ok, right_ok) {
                    (true, true) => {
                        self.area[i] -= excess;
                        self.area[i - 1] += 0.5 * excess;
                        self.area[i + 1] += 0.5 * excess;
                        self.dirty_collider = true;
                    }
                    (true, false) => {
                        self.area[i] -= excess;
                        self.area[i - 1] += excess;
                        self.dirty_collider = true;
                    }
                    (false, true) => {
                        self.area[i] -= excess;
                        self.area[i + 1] += excess;
                        self.dirty_collider = true;
                    }
                    (false, false) => {}
                }
            }
        }

        // 3. Gentle local creep on sharp single-column spikes (preserves broad
        //    dunes, valleys and digit-shadow troughs while staying area-exact).
        let spike_thresh = 0.35 * self.dx;
        for i in 1..(PACK_COLUMNS - 1) {
            if !self.supported[i - 1]
                || !self.supported[i]
                || !self.supported[i + 1]
                || in_pad(i - 1)
                || in_pad(i)
                || in_pad(i + 1)
            {
                continue;
            }
            let avg = 0.5 * (self.area[i - 1] + self.area[i + 1]);
            if self.area[i] > avg + spike_thresh {
                let give = ((self.area[i] - avg - spike_thresh) * 0.08).min(self.area[i] * 0.15);
                self.area[i] -= give;
                self.area[i - 1] += 0.5 * give;
                self.area[i + 1] += 0.5 * give;
                self.dirty_collider = true;
            }
        }

        // 4. Active storm wind saltation: exposed surface powder slowly creeps
        //    downwind to bank naturally against the leeward wooden rail.
        if wind_active {
            let downwind_pos = self.wind_dir > 0.0;
            let min_creep = 0.8 * self.dx;
            let cap_room = (self.max_height_cap - 1.5) * self.dx;
            let range: Vec<usize> = if downwind_pos {
                (0..(PACK_COLUMNS - 1)).rev().collect()
            } else {
                (1..PACK_COLUMNS).collect()
            };
            for i in range {
                let dst = if downwind_pos { i + 1 } else { i - 1 };
                if !self.supported[i] || !self.supported[dst] || in_pad(i) || in_pad(dst) {
                    continue;
                }
                let upwind = if downwind_pos {
                    i.checked_sub(1)
                } else {
                    (i + 1 < PACK_COLUMNS).then_some(i + 1)
                };
                let exposed = upwind.is_none_or(|u| self.area[i] + 0.3 * self.dx >= self.area[u]);
                if self.area[i] > min_creep && exposed && self.area[dst] < cap_room {
                    let gust = 0.65 + 0.35 * libm::sinf(seconds * 1.1 + i as f32 * 0.25);
                    let blow = (self.area[i] * 0.0022 * gust)
                        .min(0.055 * self.dx)
                        .min(cap_room - self.area[dst]);
                    if blow > 0.0 {
                        self.area[i] -= blow;
                        self.area[dst] += blow;
                        self.dirty_collider = true;
                    }
                }
            }
        }

        // Keep the snowman's compacted foundation terrace conservatively level
        // while Act 2 stands, while letting its outer shoulders relax smoothly.
        if let Some((lo, hi)) = locked_pad {
            let count = (hi - lo + 1) as f32;
            let avg: f32 = self.area[lo..=hi].iter().sum::<f32>() / count;
            for col in lo..=hi {
                if (self.area[col] - avg).abs() > 1e-6 {
                    self.area[col] = avg;
                    self.dirty_collider = true;
                }
            }
        }

        for i in 0..PACK_COLUMNS {
            self.heights[i] = (self.area[i] / self.dx).max(0.0);
        }
        self.peak_height = self.peak_height.max(self.max_height());
    }

    fn sync_collider(&mut self, world: &mut PhysicsWorld, tick: u64, force: bool) {
        if !force && (!self.dirty_collider || tick.saturating_sub(self.last_sync_tick) < 4) {
            return;
        }
        // Compute effective collider top heights and skip rebuilding identical
        // geometry (avoiding thousands of redundant Rapier collider replacements).
        let mut next_solid = [0.0_f32; PACK_COLUMNS];
        let mut changed = force;
        for i in 0..PACK_COLUMNS {
            let effective = if !self.supported[i] {
                0.0
            } else {
                let solid_h = self.heights[i] - 0.22;
                if solid_h < 0.14 { 0.0 } else { solid_h }
            };
            next_solid[i] = effective;
            let prev = self.synced_solid[i];
            if (effective > 0.0) != (prev > 0.0) || (effective - prev).abs() >= 0.08 {
                changed = true;
            }
        }
        self.dirty_collider = false;
        if !changed {
            return;
        }
        self.last_sync_tick = tick;
        self.synced_solid = next_solid;
        let half_w = self.dx * 0.50;
        let specs: Vec<_> = next_solid
            .iter()
            .enumerate()
            .filter_map(|(i, &solid_h)| {
                if solid_h <= 0.0 {
                    return None;
                }
                let half_h = solid_h * 0.5;
                Some(ColliderSpec {
                    local_position: Vec2::new(self.column_center_x(i), self.floor_y + half_h),
                    collision_groups: crate::arena::SNOW_CATCH_COLLISION,
                    solver_groups: PACK_CATCH,
                    friction: 0.78,
                    restitution: 0.0,
                    ..ColliderSpec::cuboid(
                        ColliderId::new(DRIFT_ID, ColliderRole::PRIMARY, i as u16),
                        half_w,
                        half_h,
                    )
                })
            })
            .collect();
        if specs.is_empty() {
            self.remove_collider(world);
        } else if !self.collider_inserted {
            assert!(world.insert_body(
                DRIFT_BODY,
                BodySpec {
                    kind: BodyKind::Fixed,
                    ..Default::default()
                },
                &specs,
            ));
            self.collider_inserted = true;
        } else {
            assert!(world.replace_colliders(DRIFT_BODY, ColliderRole::PRIMARY, &specs));
        }
    }

    fn remove_collider(&mut self, world: &mut PhysicsWorld) {
        if self.collider_inserted {
            let _ = world.remove_entity(DRIFT_ID);
            self.collider_inserted = false;
        }
        self.synced_solid = [0.0; PACK_COLUMNS];
    }
}

fn choose_deep(start: &Start, amount: ClockSnowAmount, seed: u64, december: bool) -> bool {
    if !matches!(start, Start::Snow) {
        return false;
    }
    match amount {
        ClockSnowAmount::Flurry => false,
        ClockSnowAmount::Deep => true,
        ClockSnowAmount::Varied => {
            let mut x = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
            x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            x ^= x >> 31;
            let threshold = if december { 55 } else { 30 };
            (x % 100) < threshold
        }
    }
}

pub(crate) enum Start {
    Snow,
    Seed(GrowIn),
    Resident,
}

pub(crate) struct Snow {
    pub kind: ClockEventKind,
    pub growth: Option<GrowIn>,
    layout: Layout,
    pub tick: u64,
    timings: Timings,
    rng: StdRng,
    free_slots: Vec<usize>,
    pub flakes: Vec<Flake>,
    pub snowpack: Option<Snowpack>,
    pub snowman: Option<Snowman>,
    cells: Vec<aquarium::Obstacle>,
    pub water: WaterWorld,
    stats: ClockSnowState,
}

impl Snow {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        start: Start,
        amount: ClockSnowAmount,
        december: bool,
        arena: &mut ClockArena,
        mut duck: Option<&mut DuckEvent>,
        layout: Layout,
        seed: u64,
        display: DisplaySnapshot,
        segments: &mut [SegmentState],
    ) -> Self {
        let deep = choose_deep(&start, amount, seed, december);
        let timings = if deep {
            Timings::deep(layout)
        } else {
            Timings::FLURRY
        };
        let kind = match start {
            Start::Snow => ClockEventKind::Snow,
            Start::Seed(_) | Start::Resident => ClockEventKind::Evergreen,
        };
        if let Some(actor) = duck.as_deref_mut() {
            actor.claim_arena(arena, kind);
        } else {
            ArenaTerrain::lease_panels(
                arena,
                layout,
                seed,
                ResponsiveFloor::new(
                    FloorShape {
                        max_gap: if deep { 2.6 } else { 1.8 },
                        max_drop: 8.,
                        ..FloorShape::clock(layout)
                    },
                    0.0,
                ),
            );
            arena.claim(Owner::Event(kind));
        }
        let terrain = duck::leased_terrain(duck, &mut arena.vacant);
        let panels = terrain.responsive_floor();
        let pools = if let Some(floor) = panels {
            floor.shape.pools_at(floor.opening).to_vec()
        } else {
            CourseGeometry::from_terrain(terrain).water_pools()
        };
        let mut config = water_config(layout);
        config.max_parcels = WATER_LIMIT;
        if let Some(floor) = panels {
            config.exit_y -= floor.shape.max_drop;
        }
        config.retain_spill_shapes = true;
        let snowpack = deep.then(|| Snowpack::new(layout, seed, &pools));
        let mut water = WaterWorld::new(config, pools).expect("snow on the visit's terrain");
        if let Some(floor) = panels {
            floor.shape.configure_at(&mut water, floor.opening);
        }
        let stats = ClockSnowState {
            deep_drift: deep,
            ..Default::default()
        };
        let mut snow = Self {
            kind,
            growth: match start {
                Start::Seed(growth) => Some(growth),
                _ => None,
            },
            layout,
            tick: 0,
            timings,
            rng: StdRng::seed_from_u64(seed),
            free_slots: (0..LIMIT).rev().collect(),
            flakes: Vec::with_capacity(LIMIT),
            snowpack,
            snowman: None,
            cells: Vec::new(),
            water,
            stats,
        };
        snow.synchronize(display, segments, arena);
        snow
    }

    pub fn door(&self) -> Option<crate::events::duck::flaps::DoorPanel> {
        self.snowman.as_ref().and_then(Snowman::door)
    }

    pub fn synchronize(
        &mut self,
        display: DisplaySnapshot,
        segments: &mut [SegmentState],
        arena: &mut ClockArena,
    ) {
        digits::apply_snapshot(segments, display);
        let mut cells = Vec::new();
        aquarium::append_face_cells(&mut cells, self.layout, display, segments);
        if cells == self.cells {
            return;
        }
        let specs: Vec<_> = cells
            .iter()
            .enumerate()
            .map(|(i, cell)| {
                let half = (cell.max - cell.min) * 0.5;
                ColliderSpec {
                    local_position: (cell.min + cell.max) * 0.5,
                    collision_groups: crate::arena::SNOW_CATCH_COLLISION,
                    solver_groups: DIGIT_CATCH,
                    friction: 0.95,
                    restitution: 0.,
                    ..ColliderSpec::cuboid(
                        ColliderId::new(DIGITS, ColliderRole::PRIMARY, i as u16),
                        half.x,
                        half.y,
                    )
                }
            })
            .collect();
        let world = arena.world_mut().unwrap();
        if self.cells.is_empty() {
            assert!(world.insert_body(
                FACE,
                BodySpec {
                    kind: BodyKind::Fixed,
                    ..Default::default()
                },
                &specs
            ));
        } else {
            assert!(world.replace_colliders(FACE, ColliderRole::PRIMARY, &specs));
        }
        self.cells = cells;
    }

    pub fn total_ticks(&self) -> u64 {
        self.timings.total
    }

    pub fn phase(&self) -> (EventPhase, u64) {
        if let Some(growth) = &self.growth {
            return (EventPhase::Growing, growth.elapsed);
        }
        let t = self.tick;
        let tm = self.timings;
        if t < tm.fall {
            (EventPhase::Snowing, t)
        } else if t < tm.melt {
            (EventPhase::Settling, t - tm.fall)
        } else if t < tm.drain {
            (EventPhase::Melting, t - tm.melt)
        } else if t < tm.clear {
            (EventPhase::Draining, t - tm.drain)
        } else {
            (EventPhase::Clearing, t - tm.clear)
        }
    }

    fn emit(&mut self, world: &mut PhysicsWorld) {
        let cap = self.timings.emit_cap;
        let fall = self.timings.fall;
        // Stratify the showers over time. A missed slot is never owed.
        let due =
            ((self.tick + 1) * cap as u64 / fall).saturating_sub(self.tick * cap as u64 / fall);
        if due == 0 {
            return;
        }
        let edge = self.layout.bounds_max.x - self.layout.frame_width - HALF.x;
        let deep = self.snowpack.is_some();
        let spawn_edge = if deep { (edge - 2.0).max(1.0) } else { edge };
        for iter in 0..due {
            if self.stats.emitted >= cap || self.free_slots.is_empty() {
                self.stats.throttled += due - iter;
                return;
            }
            let mut spawned = false;
            for _ in 0..6 {
                let x = self.rng.random_range(-spawn_edge..spawn_edge);
                let position = Vec2::new(x, self.layout.canopy_y - HALF.y);
                if let Some(pack) = &self.snowpack {
                    if pack.surface_y(x) + 3.0 >= position.y
                        || !world.current_cuboid_is_clear(
                            position,
                            0.,
                            HALF,
                            CollisionGroups::ALL,
                            &[],
                        )
                    {
                        continue;
                    }
                    self.insert(world, position);
                    spawned = true;
                    break;
                }
                // Don't aim at already deep live stacks in a flurry. Incoming
                // and displaced parcels still collide normally.
                let mut layers = 0;
                let mut digit = self.cells.iter().any(|c| x >= c.min.x && x <= c.max.x);
                for f in &self.flakes {
                    if (f.position.x - x).abs() >= HALF.x {
                        continue;
                    }
                    if f.support != Support::Air || f.drifting {
                        layers += 1;
                        digit |= f.support == Support::Digit;
                    }
                }
                let target = if digit {
                    0.5 * self.layout.pitch
                } else {
                    1.5 * self.layout.pitch
                };
                if (layers + 1) as f32 * HALF.y * 2.0 > target
                    || !world.current_cuboid_is_clear(position, 0., HALF, CollisionGroups::ALL, &[])
                {
                    continue;
                }
                self.insert(world, position);
                spawned = true;
                break;
            }
            if !spawned {
                self.stats.throttled += 1;
            }
        }
    }

    fn insert(&mut self, world: &mut PhysicsWorld, position: Vec2) {
        let Some(slot) = self.free_slots.pop() else {
            return;
        };
        let entity = PhysicsId::new(SNOW.start + slot as u64);
        let body = BodyId::new(entity, BodyRole::PRIMARY);
        let solver_groups = if self.snowpack.is_some() {
            let on_digits = self
                .flakes
                .iter()
                .filter(|f| f.support == Support::Digit)
                .count();
            // Send dial-plane flakes until the digits hold a natural snow cap
            // (~50-65 clumps), then route the blizzard through the foreground
            // plane so snow keeps sweeping past the face onto the growing drifts.
            // If a minute tick drops digit snow, on_digits dips and re-caps it.
            let dial_plane = on_digits < 50 && self.stats.emitted.is_multiple_of(3);
            if dial_plane { FLAKE } else { FLAKE_FORE }
        } else {
            FLAKE
        };
        let collider = ColliderSpec {
            density: DENSITY,
            friction: if self.snowpack.is_some() { 0.80 } else { 1.0 },
            restitution: 0.0,
            solver_groups,
            ..ColliderSpec::cuboid(
                ColliderId::new(entity, ColliderRole::PRIMARY, 0),
                HALF.x,
                HALF.y,
            )
        };
        let (init_vx, init_vy, damping) = if let Some(pack) = &self.snowpack {
            (
                self.rng.random_range(-4.0..4.0) + pack.wind_dir * 2.5,
                -4.5,
                0.65,
            )
        } else {
            (self.rng.random_range(-4.0..4.0), -1.5, 0.86)
        };
        let spec = BodySpec {
            position,
            linear_velocity: Vec2::new(init_vx, init_vy),
            angular_velocity: self.rng.random_range(-0.8..0.8),
            linear_damping: damping,
            angular_damping: 2.5,
            soft_ccd_prediction: 0.35,
            ..Default::default()
        };
        assert!(world.insert_body(body, spec, &[collider]));
        let thaw_end = if self.snowpack.is_some() {
            self.timings
                .drain
                .saturating_sub(60)
                .max(self.timings.melt + 1)
        } else {
            self.timings.drain
        };
        let thaw = self.rng.random_range(self.timings.melt..thaw_end);
        self.flakes.push(Flake {
            body,
            slot,
            position,
            angle: 0.,
            support: Support::Air,
            drifting: true,
            #[cfg(test)]
            foreground: solver_groups == FLAKE_FORE,
            variant: self.stats.emitted,
            settled_ticks: 0,
            overburden: false,
            stacked_on_snow: false,
            tree_contact: TreeContact::Never,
            thaw,
        });
        self.stats.emitted += 1;
        self.stats.peak_live = self.stats.peak_live.max(self.flakes.len());
    }

    /// Pack settled or overburdened floor clumps directly into the snowpack
    /// column(s) where they actually sit. Leaves a crisp top layer of live
    /// clumps resting on the crust once snowfall stops, and defers direct
    /// consolidation onto a standing snowman's foundation pad so its fixed
    /// supporting collider never jumps underneath resting tiers.
    fn pack_into_snowpack(&mut self, world: &mut PhysicsWorld) {
        let locked_pad = self.snowman.as_ref().map(Snowman::pad_cols);
        let Some(pack) = self.snowpack.as_mut() else {
            return;
        };
        let snowing = self.tick < self.timings.fall;
        let mut live = self.flakes.len();
        let mut packed_this_tick = 0usize;
        self.flakes.retain(|f| {
            if packed_this_tick >= 8 {
                return true;
            }
            if !pack.is_supported_x(f.position.x) {
                return true;
            }
            if let Some((lo, hi)) = locked_pad {
                let c0 = pack.column_for_x(f.position.x - HALF.x);
                let c1 = pack.column_for_x(f.position.x + HALF.x);
                if c1 >= lo && c0 <= hi {
                    return true;
                }
            }
            let surface = pack.surface_y(f.position.x);
            // Never swallow flakes falling freely through an open pit or resting
            // on elevated digits/perches/branches far above the snowpack crest.
            let near_pack = f.position.y >= pack.floor_y - 0.5 && f.position.y <= surface + 1.6;
            if !near_pack {
                return true;
            }
            let buried = !f.drifting && f.position.y < surface - 0.35;
            let on_ground = (f.support == Support::Floor
                || (f.support == Support::Air && f.position.y <= surface + 1.25))
                && !f.drifting;
            let overburdened = on_ground && f.overburden;
            // Clumps tipped on end against a sloped drift step slump directly
            // into the snowpack instead of standing vertically on a slope.
            let tipped_on_slope = on_ground && f.angle.abs() > 0.55 && f.settled_ticks >= 4;
            let consolidated = snowing
                && on_ground
                && (f.settled_ticks >= 24 || (live > 175 && f.settled_ticks >= 5));
            if !(buried || overburdened || tipped_on_slope || consolidated) {
                return true;
            }
            assert!(world.remove_entity(f.body.entity));
            self.free_slots.push(f.slot);
            pack.deposit_avoiding(f.position.x, PACK_AREA, locked_pad);
            live -= 1;
            packed_this_tick += 1;
            false
        });
    }

    fn melt(&mut self, world: &mut PhysicsWorld) {
        self.flakes.retain(|f| {
            if f.thaw > self.tick {
                return true;
            }
            let motion = world.motion(f.body).unwrap();
            // A newly lit cell may have kicked a parcel above the water
            // solver's speed limit. Keep its mass in the arena until safe.
            if f64::from(motion.linear_velocity.length()) > water_config(self.layout).max_speed {
                self.stats.deferred += 1;
                return true;
            }
            match self.water.add_falling(Parcel {
                position: motion.position,
                velocity: motion.linear_velocity,
                volume: VOLUME,
                duration: 0.09,
                horizontal_bounds: None,
            }) {
                Ok(()) => {
                    assert!(world.remove_entity(f.body.entity));
                    self.free_slots.push(f.slot);
                    false
                }
                Err(WaterError::Capacity) => {
                    self.stats.deferred += 1;
                    true
                }
                Err(e) => panic!("snow melt: {e}"),
            }
        });

        // Melt snowman tiers top-down, shrinking Rapier colliders and pixel
        // rows in lockstep while conserving exact carved snow mass.
        if let Some(snowman) = self.snowman.as_mut() {
            let melt_end = self
                .timings
                .drain
                .saturating_sub(60)
                .max(self.timings.melt + 1);
            snowman.step_melt(
                self.tick,
                self.timings.melt,
                melt_end,
                world,
                &mut self.water,
                &mut self.rng,
                &mut self.stats.deferred,
            );
        }

        // Thaw packed snowpack columns smoothly across [melt..drain - 30) using
        // a cumulative target so both small and deep snowpacks thaw steadily
        // across the full melt interval rather than exhausting early.
        if let Some(pack) = self.snowpack.as_mut()
            && pack.packed_units > 0
        {
            if pack.thaw_start_packed == 0 {
                pack.thaw_start_packed = pack.packed_units;
            }
            let target_done = self
                .timings
                .drain
                .saturating_sub(30)
                .max(self.timings.melt + 1);
            let thaw_span = target_done.saturating_sub(self.timings.melt).max(1) as f64;
            let progress = ((self.tick + 1).saturating_sub(self.timings.melt) as f64 / thaw_span)
                .clamp(0.0, 1.0);
            let want_remaining =
                ((1.0 - progress) * pack.thaw_start_packed as f64).floor() as usize;
            let mut quota = if self.tick + 1 >= target_done {
                pack.packed_units
            } else {
                pack.packed_units.saturating_sub(want_remaining)
            };
            while quota > 0 && pack.packed_units > 0 {
                let Some(col) = pack.pick_thaw_column(&mut self.rng) else {
                    break;
                };
                // Bundle 2..=3 melt units into one parcel when in-flight water
                // load is high so large snowdrifts stay comfortably inside
                // WATER_LIMIT while preserving exact mass accounting.
                let bundle_cap = if self.water.parcels().len() > WATER_LIMIT / 2 || quota > 4 {
                    3
                } else if quota > 2 {
                    2
                } else {
                    1
                };
                let bundle = bundle_cap.min(quota).min(pack.packed_units);
                let x = (pack.column_center_x(col) + self.rng.random_range(-0.42..0.42) * pack.dx)
                    .clamp(pack.left + 0.5, pack.right - 0.5);
                let y = pack.surface_y(x).max(pack.floor_y + 0.5);
                match self.water.add_falling(Parcel {
                    position: Vec2::new(x, y),
                    velocity: Vec2::new(self.rng.random_range(-0.9..0.9), -1.5),
                    volume: bundle as f64 * VOLUME,
                    duration: 0.09,
                    horizontal_bounds: None,
                }) {
                    Ok(()) => {
                        pack.thaw_units(col, bundle);
                        quota -= bundle;
                    }
                    Err(WaterError::Capacity) => {
                        self.stats.deferred += 1;
                        break;
                    }
                    Err(e) => panic!("snowpack melt: {e}"),
                }
            }
        }
    }

    pub fn step(&mut self, player: Option<&mut DuckEvent>, arena: &mut ClockArena) -> bool {
        if self.growth.is_some() {
            return false;
        }
        let world = arena.world_mut().unwrap();
        let tm = self.timings;
        let seconds = self.tick as f32 / 60.0;
        if self.tick < tm.fall {
            self.emit(world);
        }
        if self.tick < tm.melt {
            self.pack_into_snowpack(world);
        }
        if self.tick == tm.melt
            && let (Some(pack), Some(snowman)) = (self.snowpack.as_mut(), self.snowman.as_mut())
        {
            snowman.finish_build(pack);
        }
        if self.tick >= tm.melt {
            self.melt(world);
        }
        if let Some(pack) = self.snowpack.as_mut() {
            if self.tick == tm.fall && self.snowman.is_none() {
                let has_crow = world.entity_ids().any(|id| CROW.contains(&id.value()));
                self.snowman = Snowman::try_new(
                    self.layout,
                    pack,
                    tm.fall,
                    world,
                    player.is_some(),
                    has_crow,
                );
            }
            if let Some(snowman) = self.snowman.as_mut()
                && self.tick >= tm.fall
                && self.tick < tm.melt
            {
                snowman.step_build(self.tick, tm.melt, pack, world, player.is_some());
            }
            let wind_active = self.tick < tm.fall;
            let melting = self.tick >= tm.melt;
            // Keep foundation-pad inflow protection active into thaw for as
            // long as the solid Base tier still occupies its footprint so steep
            // neighboring banks cannot avalanche upward underneath it.
            let locked_pad = self
                .snowman
                .as_ref()
                .filter(|sm| !melting || sm.tiers[0].is_some())
                .map(Snowman::pad_cols);
            pack.relax(wind_active, melting, seconds, locked_pad);
            let force = self.tick == tm.fall || self.tick == tm.melt || self.tick == tm.drain;
            pack.sync_collider(world, self.tick, force);
        }
        // A crosswind works against air drag on moving flakes. Deep storms add
        // a seeded prevailing blizzard wind so flakes naturally drift into
        // asymmetric windblown banks against obstacles and the downwind rail,
        // and scour excess upper-layer snow off already-capped digit ledges.
        if let Some(pack) = &self.snowpack {
            let prevail = pack.wind_dir * (0.054 + 0.032 * libm::sinf(seconds * 0.65));
            let wind_active = self.tick < tm.fall;
            for f in &self.flakes {
                if f.drifting {
                    let gust = libm::sinf(seconds * 1.8 + f.position.y * 0.055)
                        + 0.5 * libm::sinf(seconds * 3. + f.variant as f32);
                    world.apply_velocity_delta(f.body, Vec2::X * (prevail + gust * 0.068), false);
                } else if wind_active && f.support == Support::Digit && f.stacked_on_snow {
                    // Upper snow stacked above a digit's base snow cap catches
                    // the gale and tumbles off the ledge onto the snowpack below.
                    let shove = Vec2::new(pack.wind_dir * 1.45, 0.25);
                    world.apply_velocity_delta(f.body, shove, true);
                }
            }
        } else {
            for f in self.flakes.iter().filter(|f| f.drifting) {
                let gust = libm::sinf(seconds * 1.8 + f.position.y * 0.055)
                    + 0.5 * libm::sinf(seconds * 3. + f.variant as f32);
                world.apply_velocity_delta(f.body, Vec2::X * (gust * 0.065), false);
            }
        }
        let hull = player
            .as_deref()
            .and_then(|duck| duck.clearance_hull(world));
        if self.tick >= tm.clear {
            // Ease the load to zero before moving the panels. With n steps
            // left, retain (n - 1)²/n² of the remaining water. The last
            // drops then move the floor very little before lease release.
            let n = (tm.total - self.tick) as f64;
            self.water
                .reclaim_fraction((2.0 * n - 1.0) / (n * n))
                .unwrap();
        }
        if self.tick >= tm.drain {
            let terrain = duck::leased_terrain(player, &mut arena.vacant);
            if let Some(floor) = terrain.panels_mut() {
                floor.step_retained(&mut self.water, DT, 0.45, 0.025, hull, 1.0);
            }
        }
        if self.tick >= tm.melt {
            self.water.step(DT).expect("fixed meltwater step");
            self.stats.peak_water_parcels = self
                .stats
                .peak_water_parcels
                .max(self.water.parcels().len());
        }
        self.tick += 1;
        self.tick == tm.total
    }

    pub fn observe(&mut self, arena: &mut ClockArena) -> bool {
        let world = arena.world_mut().unwrap();
        let work = Cell::new(CONTACT_WORK);
        let mut below = [None; LIMIT];
        let mut has_above = [false; LIMIT];
        let mut supports = [Support::Air; LIMIT];
        let mut freed = Vec::new();
        self.flakes.retain_mut(|f| {
            let motion = world.motion(f.body).unwrap();
            f.position = motion.position;
            f.angle = motion.angle;
            f.drifting = motion.linear_velocity.y < -2.0;
            if f.position.y < self.layout.bounds_min.y - 1.0
                || f.position.x.abs() > self.layout.bounds_max.x + 1.0
            {
                assert!(world.remove_entity(f.body.entity));
                freed.push(f.slot);
                self.stats.exited += UNIT;
                return false;
            }
            let id = ColliderId::new(f.body.entity, ColliderRole::PRIMARY, 0);
            let slot = f.slot;
            let mut best = 0.2;
            for c in world.surface_contacts_bounded(id, &work) {
                if !c.impulses_enabled || c.normal.y <= best || c.separation > 0.055 {
                    continue;
                }
                let other = c.collider.entity.value();
                best = c.normal.y;
                below[slot] = None;
                supports[slot] = if SNOW.contains(&other) {
                    below[slot] = Some((other - SNOW.start) as usize);
                    Support::Air
                } else if EVERGREEN.contains(&other) {
                    Support::Tree
                } else if SNOW_DIGITS.contains(&other)
                    || CROW_PERCHES.contains(&other)
                    || WOOD_LEDGES.contains(&other)
                    || STRANDED_PERCHES.contains(&other)
                {
                    Support::Digit
                } else if DUCK.contains(&other) || CROW.contains(&other) {
                    Support::Actor
                } else {
                    // Includes the floor and the consolidated SNOW_DRIFT snowpack.
                    Support::Floor
                };
            }
            true
        });
        self.free_slots.extend(freed);
        for lower in below.into_iter().flatten() {
            has_above[lower] = true;
        }
        // Resolve each stack to its supporting material, counting a parcel
        // only once even when the solver has several points under it.
        let live = self.flakes.len();
        for f in &mut self.flakes {
            let mut i = f.slot;
            for _ in 0..live {
                let Some(next) = below[i] else { break };
                i = next;
            }
            // Count distinct clumps that have dropped clear of a branch.
            // Ignore flickering contacts and later bounces through the tree.
            match f.tree_contact {
                TreeContact::Shed => {}
                _ if supports[i] == Support::Tree => {
                    f.tree_contact = TreeContact::SupportedAt(f.position.y);
                }
                TreeContact::SupportedAt(y) if y - f.position.y > 2.0 * HALF.y => {
                    self.stats.shed += 1;
                    f.tree_contact = TreeContact::Shed;
                }
                _ => {}
            }
            f.support = supports[i];
            f.overburden = has_above[f.slot];
            f.stacked_on_snow = below[f.slot].is_some();
            if f.support == Support::Floor && !f.drifting {
                f.settled_ticks = f.settled_ticks.saturating_add(1);
            } else {
                f.settled_ticks = 0;
            }
        }
        if let Some(snowman) = self.snowman.as_mut() {
            let exited_micro = snowman.observe(world);
            self.stats.exited += exited_micro;
        }
        self.stats.peak_contacts = self.stats.peak_contacts.max(CONTACT_WORK - work.get());
        self.stats.peak_tree_load_kg = self
            .stats
            .peak_tree_load_kg
            .max(self.diagnostics().tree_load_kg);
        self.tick >= self.timings.total
    }

    pub fn diagnostics(&self) -> ClockSnowState {
        let mut s = self.stats;
        s.ticks = self.tick;
        let packed = self.snowpack.as_ref().map_or(0, |p| p.packed_units);
        let snowman_micro = self.snowman.as_ref().map_or(0, Snowman::total_micro_units);
        s.admitted = s.emitted as u64 * UNIT;
        s.frozen = (self.flakes.len() + packed) as u64 * UNIT + snowman_micro;
        s.on_floor = packed + snowman_micro.div_ceil(UNIT) as usize;
        for f in &self.flakes {
            match f.support {
                Support::Digit => s.on_digits += 1,
                Support::Tree => s.on_tree += 1,
                Support::Floor => s.on_floor += 1,
                Support::Actor => s.on_actor += 1,
                Support::Air => s.airborne += 1,
            }
        }
        s.tree_load_kg = s.on_tree as u64 * (UNIT / 1000);
        s.deep_drift = self.snowpack.is_some();
        s.peak_drift_milli = self
            .snowpack
            .as_ref()
            .map_or(0, |p| (p.peak_height * 1000.0).round().max(0.0) as u32);
        let water = self.water.stats();
        let units = |v: f64| (v * 1e6).round() as u64;
        s.melted = units(water.injected);
        s.pooled = units(water.pooled);
        s.in_flight = units(water.in_flight);
        s.drained = units(water.drained);
        s.reclaimed_water = units(water.reclaimed);
        s
    }

    pub fn release(&mut self, player: Option<&mut DuckEvent>, arena: &mut ClockArena) {
        let packed = self.snowpack.as_ref().map_or(0, |p| p.packed_units);
        let snowman_micro = self.snowman.as_ref().map_or(0, Snowman::total_micro_units);
        self.stats.finished = true;
        self.stats.interrupted = self.tick < self.timings.total;
        self.stats.reclaimed_snow = (self.flakes.len() + packed) as u64 * UNIT + snowman_micro;
        self.flakes.clear();
        if let Some(snowman) = self.snowman.as_mut() {
            snowman.release(arena.world_mut());
        }
        if let Some(pack) = self.snowpack.as_mut() {
            pack.packed_units = 0;
            pack.area = [0.0; PACK_COLUMNS];
            pack.heights = [0.0; PACK_COLUMNS];
            if let Some(world) = arena.world_mut() {
                pack.remove_collider(world);
            }
        }
        if let Some(world) = arena.world_mut() {
            world.replace_solver_groups(ORDINARY, CollisionGroups::ALL);
            world.replace_solver_groups(ORDINARY_NO_FORE, CollisionGroups::ALL);
            world.replace_solver_groups(DIAL_PERCH, CollisionGroups::ALL);
        }
        self.water.reclaim();
        duck::end_lease(player, arena, self.kind);
    }
}

#[cfg(test)]
mod tests;
