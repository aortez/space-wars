//! Procedural SMB1 Gym course generator and real-stage slicer.
//!
//! Builds deterministic 32 KiB NROM PRG-ROM edits inside the authentic NTSC
//! *Super Mario Bros.* engine (preserving exact NES physics, controls, enemy
//! AI, collision, and PPU rendering) for the 5-tier `nes-smb-gym` curriculum:
//!
//! - **T0 (`GymBasics`)**: 100% 1-screen mirrored bidirectional 1-waypoint
//!   rooms (exact L↔R mirror via `entrance_right`) focused on decisive L↔R
//!   movement, running (`B`) for wide 7-tile sprint pits and tall `h=5` pipes,
//!   and clean jump timing without low ceilings or multi-waypoint switchbacks.
//! - **T1 (`GymRooms`)**: 100% 1-screen mirrored bidirectional rooms for
//!   low-ceiling short-hop pit clearance, 2-waypoint switchback climbs, and
//!   3-waypoint Duck-style platform arenas (Zig-Zag Tower & Dual-Wing Bridge),
//!   retaining T0 sprint rooms in review so `Run/B` stays intact.
//! - **T2 (`GymScroll`)**: 4-screen randomized scrolling obstacle runs
//!   (including 2–6 tile pits, pipes, and enemies) ending at a flagpole.
//! - **T3 (`GymCombos`)**: low brick ceilings & underground sideways `$1F`
//!   exit pipes (entering the untouched original `0x25` flagpole exit room),
//!   staircases over pits, elevated islands with moving lifts, and tight
//!   compound obstacles / 2-waypoint overhang switchbacks (~20% Big Mario starts).
//! - **T4 (`GymRealSlices`)**: perturbed 3–4 screen slices drawn from all 19
//!   unique dry non-maze Worlds 2–8 SMB1 stages (overworld, athletic,
//!   underground, and linear castles; holding out World 1 `1-1..1-4` as an
//!   unseen zero-shot transfer suite), mixing ~70% random reachable 2D
//!   waypoints with ~30% authentic stage endings (flagpole, sideways exit pipe,
//!   or castle axe).

use super::{
    SMB_GRID_ROWS, SMB_GRID_TOP_Y, SMB_TILE_PX, format_rom_identity, is_smb_lift_id,
    screen_to_world_y,
};
use engine_common::NesSmbGymCoursePattern;
use engine_nes::{CartridgeIdentity, CartridgeImage};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex, OnceLock},
};

/// Verified NTSC *Super Mario Bros.* cartridge identity (`smb.nes`).
/// PRG table offsets below are specific to this exact revision.
pub(crate) const VERIFIED_SMB1_IDENTITY: CartridgeIdentity = CartridgeIdentity {
    byte_len: 40_976,
    fnv1a64: 0xbf12_0bdc_b897_9836,
};

// PRG-ROM table offsets (`cpu_addr - 0x8000`) inside the 32 KiB NROM image.
const PRG_AREA_ADDR_OFFSETS: usize = 0x1cbc; // $9CBC: World 1-1 area pointer is slot 0
const PRG_ENEMY_ADDR_H_OFFSETS: usize = 0x1ce0; // $9CE0 (4 bytes: water, overworld, underground, castle)
const PRG_ENEMY_DATA_ADDR_LO: usize = 0x1ce4; // $9CE4 (34 bytes)
const PRG_ENEMY_DATA_ADDR_HI: usize = 0x1d06; // $9D06 (34 bytes)
const PRG_AREA_DATA_H_OFFSETS: usize = 0x1d28; // $9D28 (4 bytes)
const PRG_AREA_DATA_ADDR_LO: usize = 0x1d2c; // $9D2C (34 bytes)
const PRG_AREA_DATA_ADDR_HI: usize = 0x1d4e; // $9D4E (34 bytes)

// Scratch regions inside PRG-ROM strictly before `0x25`'s native data
// (`$A68E..$A6F2` terrain, `$9F01..$9F1E` enemies), leaving `0x25` intact so
// underground `$1F` sideways exit pipes still jump into the real flagpole room.
const SCRATCH_TERRAIN_CPU_ADDR: u16 = 0xa1af;
const SCRATCH_TERRAIN_OFFSET: usize = (SCRATCH_TERRAIN_CPU_ADDR - 0x8000) as usize;
const SCRATCH_TERRAIN_MAX_BYTES: usize = 0x268d - SCRATCH_TERRAIN_OFFSET; // 1,246 bytes

const SCRATCH_ENEMY_CPU_ADDR: u16 = 0x9d70;
const SCRATCH_ENEMY_OFFSET: usize = (SCRATCH_ENEMY_CPU_ADDR - 0x8000) as usize;
const SCRATCH_ENEMY_MAX_BYTES: usize = 0x1f00 - SCRATCH_ENEMY_OFFSET; // 400 bytes

// Target area IDs written into `AreaAddrOffsets[0]` (`$9CBC`) by theme:
// none of these touch `0x25`, and none carry castle-maze loop logic.
const GYM_AREA_OVERWORLD: u8 = 0x20;
const GYM_AREA_UNDERGROUND: u8 = 0x40;
const GYM_AREA_CASTLE: u8 = 0x60;

// Scrolling synthetic course flagpole column (`page 4, col 6 -> x = 1120 px`).
const SYNTH_FLAG_PAGE: u8 = 4;
const SYNTH_FLAG_COL: u8 = 6;
const SYNTH_FLAG_X: i32 = (SYNTH_FLAG_PAGE as i32) * 256 + (SYNTH_FLAG_COL as i32) * 16;

// Bounded FIFO cache so a generation's 100-brain population reuses each
// generated `(pattern, seed, entrance_right)` cartridge image & plan.
const GYM_PLAN_CACHE_CAPACITY: usize = 64;

/// All 19 unique dry non-maze Worlds 2–8 stages in NTSC *Super Mario Bros.*,
/// holding out World 1 (`1-1`, `1-2`, `1-3`, `1-4`) for genuinely unseen
/// zero-shot transfer evaluation, excluding underwater stages (`2-2`, `7-2`)
/// and castle loop mazes (`4-4`, `7-4`, `8-4`), and deduplicating identical
/// shared area streams (`5-3=1-3`, `5-4=2-4`, `6-4=1-4`, `7-3=2-3`).
pub(crate) const DRY_REAL_STAGES: &[(&str, u8)] = &[
    ("2-1", 0x28),
    ("2-3", 0x27),
    ("2-4", 0x62),
    ("3-1", 0x24),
    ("3-2", 0x35),
    ("3-3", 0x20),
    ("3-4", 0x63),
    ("4-1", 0x22),
    ("4-2", 0x41),
    ("4-3", 0x2c),
    ("5-1", 0x2a),
    ("5-2", 0x31),
    ("6-1", 0x2e),
    ("6-2", 0x23),
    ("6-3", 0x2d),
    ("7-1", 0x33),
    ("8-1", 0x30),
    ("8-2", 0x32),
    ("8-3", 0x21),
];

/// Single target waypoint inside a [`GymGoal::Waypoints`] sequence.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GymWaypoint {
    pub x: f32,
    pub y: f32,
    /// Optional platform/floor top surface world Y (`screen_to_world_y`).
    /// When set, arrival requires Mario to be grounded on that exact surface
    /// band (`surface_y - 4..=surface_y + 12`), preventing both underside
    /// ceiling bonks and stacked upper-platform false triggers.
    pub require_grounded_y: Option<f32>,
    pub half_width: f32,
}

impl GymWaypoint {
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        require_grounded_y: None,
        half_width: 14.0,
    };

    #[inline]
    pub const fn point(x: f32, y: f32) -> Self {
        Self {
            x,
            y,
            require_grounded_y: None,
            half_width: 14.0,
        }
    }

    #[inline]
    pub const fn ledge(x: f32, y: f32, surface_y: f32, half_width: f32) -> Self {
        Self {
            x,
            y,
            require_grounded_y: Some(surface_y),
            half_width,
        }
    }
}

/// Objective rule for a generated SMB1 Gym episode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GymGoal {
    /// Authentic SMB1 stage exit (flagpole, sideways `$1F` exit pipe -> `0x25`
    /// flagpole room, or castle axe).
    NativeExit {
        flagpole_x: Option<i32>,
        max_valid_x: Option<i32>,
        dead_end_x: Option<i32>,
    },
    /// Sequential 1..=4 2D world-coordinate waypoints (Y-up px, matching
    /// `SmbAdapter`). On leg `k`, both `ObjectKind::ClockExit` and the brain's
    /// `goal` sensor channel point dynamically at `points[k]`, flipping live to
    /// `points[k + 1]` the instant leg `k` is collected.
    Waypoints {
        points: [GymWaypoint; 4],
        len: u8,
        /// True for 1-screen bidirectional / multi-waypoint rooms where each
        /// leg awards monotonic approach progress and `+1` Zone (`512 px`)
        /// upon capture.
        bidirectional: bool,
        /// Maximum center X credited for scrolling slices so running past a
        /// waypoint cannot farm extra progress or reset stall.
        max_valid_x: Option<i32>,
    },
}

impl GymGoal {
    #[inline]
    pub const fn single_waypoint(
        wp: GymWaypoint,
        bidirectional: bool,
        max_valid_x: Option<i32>,
    ) -> Self {
        Self::Waypoints {
            points: [wp, GymWaypoint::ZERO, GymWaypoint::ZERO, GymWaypoint::ZERO],
            len: 1,
            bidirectional,
            max_valid_x,
        }
    }

    #[inline]
    pub fn from_waypoints(
        waypoints: &[GymWaypoint],
        bidirectional: bool,
        max_valid_x: Option<i32>,
    ) -> Self {
        debug_assert!(!waypoints.is_empty() && waypoints.len() <= 4);
        let mut points = [GymWaypoint::ZERO; 4];
        let len = waypoints.len().min(4);
        points[..len].copy_from_slice(&waypoints[..len]);
        Self::Waypoints {
            points,
            len: len as u8,
            bidirectional,
            max_valid_x,
        }
    }

    #[inline]
    pub fn active_waypoint(&self, active_leg: usize) -> Option<GymWaypoint> {
        match *self {
            Self::Waypoints { points, len, .. } if len > 0 => {
                Some(points[active_leg.min(usize::from(len) - 1)])
            }
            _ => None,
        }
    }
}

/// Complete compiled SMB1 Gym episode plan ready to boot on [`NesMachine`].
#[derive(Debug, Clone)]
pub struct GymPlan {
    pub image: Arc<CartridgeImage>,
    pub goal: GymGoal,
    /// Optional Screen-0 spawn X (`$0086`) applied right at gameplay handover
    /// for mirrored right-to-left 1-screen arenas.
    pub spawn_x: Option<u8>,
    pub face_left: bool,
    pub start_big: bool,
    pub target_area_id: u8,
    pub label_detail: String,
}

type PlanCacheKey = (u64, u64, NesSmbGymCoursePattern, u64, bool);

#[derive(Default)]
struct PlanCache {
    entries: HashMap<PlanCacheKey, Arc<GymPlan>>,
    order: VecDeque<PlanCacheKey>,
}

impl PlanCache {
    fn get(&self, key: &PlanCacheKey) -> Option<Arc<GymPlan>> {
        self.entries.get(key).map(Arc::clone)
    }

    fn insert(&mut self, key: PlanCacheKey, plan: Arc<GymPlan>) {
        if let std::collections::hash_map::Entry::Occupied(mut entry) = self.entries.entry(key) {
            entry.insert(plan);
            return;
        }
        while self.entries.len() >= GYM_PLAN_CACHE_CAPACITY {
            let Some(oldest) = self.order.pop_front() else {
                self.entries.clear();
                break;
            };
            self.entries.remove(&oldest);
        }
        self.order.push_back(key);
        self.entries.insert(key, plan);
    }
}

fn plan_cache() -> &'static Mutex<PlanCache> {
    static CACHE: OnceLock<Mutex<PlanCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(PlanCache::default()))
}

/// Unbiased ~30% T3 native-ending selector drawn from SHA-256 layout bytes
/// rather than raw `seed % 10` so multi-tier `seed % 4` pattern selection
/// never correlates with T3's waypoint-vs-ending ratio.
#[inline]
fn t3_include_ending_from_draws(draws: &[u8; 32]) -> bool {
    (u16::from_le_bytes([draws[29], draws[30]]) % 10) < 3
}

/// Result of querying [`RoomGeodesicField`] at Mario's current continuous state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::nes_training) enum RoomGeodesicSample {
    /// Smoothly interpolated shortest-path distance (in pixels) to the active waypoint.
    DistancePx(f32),
    /// Mario fell below the floor surface into an irrecoverable pit abyss
    /// (`feet_screen_y >= 212`, `foot_center_screen_y >= 204`): caller must
    /// freeze earned progress and keep counting stall time (never falling back
    /// to Euclidean distance).
    InPitAbyss,
    /// Temporary non-pit unreachable cell (caller may fall back to Euclidean).
    Unreachable,
}

/// Gravity-aware 1-screen (`15 × 13` tile) geodesic distance field for
/// bidirectional SMB Gym rooms (`T0`, `T1`, and `T3` overhang switchbacks).
///
/// Precomputes exact reverse-BFS shortest path distance over `(col, row, jump_left)`
/// states and queries via 2D bilinear interpolation over tile centers so:
/// - Standing underneath a solid overhang or behind a divider earns no fake
///   Euclidean progress, while detouring around the edge reduces distance smoothly.
/// - Exact L↔R mirrored coordinates (`x` vs `240 - x`) evaluate identically across
///   every tile boundary, including airborne platform-edge crossings.
/// - Vertical and horizontal boundaries remain $C^0$-continuous in both ascending
///   and descending (`jump_left == 0`) states.
/// - Irreversible falls below the floor surface return [`RoomGeodesicSample::InPitAbyss`].
#[derive(Debug, Clone)]
pub(in crate::nes_training) struct RoomGeodesicField {
    dist: [u16; Self::TOTAL_STATES],
    max_climb: u8,
}

impl RoomGeodesicField {
    pub(in crate::nes_training) const COLS: usize = 15;
    pub(in crate::nes_training) const ROWS: usize = SMB_GRID_ROWS;
    const JUMP_SLOTS: usize = 6; // jump_left in 0..=5
    const TOTAL_STATES: usize = Self::COLS * Self::ROWS * Self::JUMP_SLOTS;
    /// Floor surface (`row 11`) sits at screen Y = 208 (`foot_center = 200`).
    /// Dropping 4+ px below the floor lip (`feet >= 212`, `foot_center >= 204`)
    /// only occurs over a bottomless pit and is irrecoverable in SMB1.
    const PIT_ABYSS_FOOT_CENTER_Y: f32 = SMB_GRID_TOP_Y + 10.75 * SMB_TILE_PX; // 204.0

    #[inline]
    const fn state_idx(col: usize, row: usize, jump_left: u8) -> usize {
        (col * Self::ROWS + row) * Self::JUMP_SLOTS + (jump_left as usize)
    }

    pub(in crate::nes_training) fn build(
        solid: &[[bool; Self::ROWS]; Self::COLS],
        wp: GymWaypoint,
        max_climb: u8,
    ) -> Self {
        let max_climb = max_climb.clamp(1, (Self::JUMP_SLOTS - 1) as u8);
        let mut passable = [[false; Self::ROWS]; Self::COLS];
        let mut grounded = [[false; Self::ROWS]; Self::COLS];
        for c in 0..Self::COLS {
            let pit_col = !solid[c][11] && !solid[c][12];
            for r in 0..Self::ROWS {
                if !solid[c][r] && !(pit_col && r >= 11) {
                    passable[c][r] = true;
                    grounded[c][r] = r + 1 < Self::ROWS && solid[c][r + 1];
                }
            }
        }

        // Build reverse adjacency for exact forward-reachability BFS from the waypoint.
        let mut rev: Vec<Vec<u16>> = vec![Vec::new(); Self::TOTAL_STATES];
        for c in 0..Self::COLS {
            for r in 0..Self::ROWS {
                if !passable[c][r] {
                    continue;
                }
                for j in 0..=max_climb {
                    let src = Self::state_idx(c, r, j) as u16;
                    let eff_j = if grounded[c][r] { max_climb } else { j };
                    // 1. Horizontal walk / air drift.
                    for nc in [c.checked_sub(1), (c + 1 < Self::COLS).then_some(c + 1)]
                        .into_iter()
                        .flatten()
                    {
                        if passable[nc][r] {
                            let nj = if grounded[nc][r] { max_climb } else { eff_j };
                            rev[Self::state_idx(nc, r, nj)].push(src);
                        }
                    }
                    // 2. Vertical climb up (bounded by `eff_j` above last solid support).
                    if eff_j > 0 && r > 0 && passable[c][r - 1] {
                        let nj = if grounded[c][r - 1] {
                            max_climb
                        } else {
                            eff_j - 1
                        };
                        rev[Self::state_idx(c, r - 1, nj)].push(src);
                    }
                    // 3. Fall down (clears remaining climb budget until landing on solid floor).
                    if r + 1 < Self::ROWS && passable[c][r + 1] {
                        let nj = if grounded[c][r + 1] { max_climb } else { 0 };
                        rev[Self::state_idx(c, r + 1, nj)].push(src);
                    }
                }
            }
        }

        let target_screen_y = 240.0 - wp.y;
        let tc = (wp.x / SMB_TILE_PX)
            .floor()
            .clamp(0.0, (Self::COLS - 1) as f32) as usize;
        let tr = ((target_screen_y - SMB_GRID_TOP_Y) / SMB_TILE_PX)
            .floor()
            .clamp(0.0, (Self::ROWS - 1) as f32) as usize;

        let mut dist = [u16::MAX; Self::TOTAL_STATES];
        let mut queue = VecDeque::with_capacity(256);
        if passable[tc][tr] {
            if wp.require_grounded_y.is_some() && grounded[tc][tr] {
                let s = Self::state_idx(tc, tr, max_climb);
                dist[s] = 0;
                queue.push_back(s as u16);
            } else {
                for j in 0..=max_climb {
                    let s = Self::state_idx(tc, tr, j);
                    dist[s] = 0;
                    queue.push_back(s as u16);
                }
            }
        }

        while let Some(dst) = queue.pop_front() {
            let next_d = dist[usize::from(dst)].saturating_add(1);
            for &src in &rev[usize::from(dst)] {
                let si = usize::from(src);
                if dist[si] == u16::MAX {
                    dist[si] = next_d;
                    queue.push_back(src);
                }
            }
        }

        Self { dist, max_climb }
    }

    #[inline]
    pub(in crate::nes_training) const fn max_climb(&self) -> u8 {
        self.max_climb
    }

    /// Continuous, mirror-symmetric 2D bilinear geodesic distance query from
    /// Mario's foot-tile center `(pos_x, foot_center_screen_y)` using Mario's
    /// true grounded flag and remaining climb budget `cur_j`.
    pub(in crate::nes_training) fn query(
        &self,
        pos_x: f32,
        foot_center_screen_y: f32,
        mario_grounded: bool,
        cur_j: u8,
    ) -> RoomGeodesicSample {
        if foot_center_screen_y >= Self::PIT_ABYSS_FOOT_CENTER_Y {
            return RoomGeodesicSample::InPitAbyss;
        }
        let j = if mario_grounded {
            self.max_climb
        } else {
            cur_j.min(self.max_climb)
        };
        let ux = (pos_x / SMB_TILE_PX - 0.5).clamp(0.0, (Self::COLS - 1) as f32);
        let uy = ((foot_center_screen_y - SMB_GRID_TOP_Y) / SMB_TILE_PX - 0.5)
            .clamp(0.0, (Self::ROWS - 1) as f32);
        let c0 = ux.floor() as usize;
        let r0 = uy.floor() as usize;
        let c1 = (c0 + 1).min(Self::COLS - 1);
        let r1 = (r0 + 1).min(Self::ROWS - 1);
        let tx = ux - c0 as f32;
        let ty = uy - r0 as f32;

        let corners = [
            (c0, r0, (1.0 - tx) * (1.0 - ty)),
            (c1, r0, tx * (1.0 - ty)),
            (c0, r1, (1.0 - tx) * ty),
            (c1, r1, tx * ty),
        ];
        let mut w_sum = 0.0_f32;
        let mut d_sum = 0.0_f32;
        for (c, r, w) in corners {
            if w <= 0.0 {
                continue;
            }
            let d = self.dist[Self::state_idx(c, r, j)];
            if d != u16::MAX {
                w_sum += w;
                d_sum += w * f32::from(d);
            }
        }
        if w_sum > 0.0 {
            RoomGeodesicSample::DistancePx((d_sum / w_sum) * SMB_TILE_PX)
        } else {
            RoomGeodesicSample::Unreachable
        }
    }
}

#[cfg(test)]
pub fn gym_t4_include_ending(seed: u64) -> bool {
    let draws = layout_draws(NesSmbGymCoursePattern::GymRealSlices, seed, 0);
    t3_include_ending_from_draws(&draws)
}

/// Returns the deterministic subtype bucket for a `(pattern, seed)` pair.
#[cfg(test)]
pub fn gym_subtype_bucket(pattern: NesSmbGymCoursePattern, seed: u64) -> usize {
    match pattern {
        // 0 = Narrow Pit (2-4t), 1 = Wide Sprint Pit (7t), 2 = Pipe (h=2-4), 3 = Tall Sprint Pipe (h=5)
        NesSmbGymCoursePattern::GymBasics => (seed & 3) as usize,
        // 0 = Low-Ceiling Pit, 1 = 2-WP Switchback, 2 = 3-WP Zig-Zag, 3 = 3-WP Dual-Wing
        NesSmbGymCoursePattern::GymRooms => (seed & 3) as usize,
        // Single scrolling obstacle-run generator
        NesSmbGymCoursePattern::GymScroll => 0,
        // 0 = underground ceiling+pipe, 1 = staircases, 2 = islands+lift, 3 = combos/overhang
        NesSmbGymCoursePattern::GymCombos => (seed & 3) as usize,
        // 0 = waypoint mid-slice, 1 = real ending slice
        NesSmbGymCoursePattern::GymRealSlices => usize::from(gym_t4_include_ending(seed)),
    }
}

/// Shared T0 1-screen sprint basics archetype selector (`0` = Narrow Pit,
/// `1` = Wide 7-tile Sprint Pit, `2` = Pipe Vault `h=2..4`, `3` = Tall `h=5`
/// Sprint Pipe) decoded from bits `0..=1`.
pub(crate) const fn gym_t0_basics_archetype(seed: u64) -> u8 {
    (seed & 3) as u8
}

/// Shared T1 1-screen precision room archetype selector (`0` = Low-Ceiling Pit,
/// `1` = 2-Waypoint Switchback, `2` = 3-Waypoint Zig-Zag Arena, `3` = 3-Waypoint
/// Dual-Wing Arena) decoded from bits `0..=1`.
pub(crate) const fn gym_t1_room_archetype(seed: u64) -> u8 {
    (seed & 3) as u8
}

/// Shared T3 motif (`0..=3`) and motif-3 overhang subvariant selector.
pub(crate) const fn gym_t3_motif(seed: u64) -> (u8, bool) {
    ((seed & 3) as u8, ((seed >> 2) & 1) != 0)
}

/// Verifies that `image` matches the exact NTSC *Super Mario Bros.* cartridge
/// revision whose PRG-ROM stream tables SMB Gym edits.
pub(crate) fn verify_gym_rom(image: &CartridgeImage) -> Result<(), String> {
    let id = image.identity();
    if id != VERIFIED_SMB1_IDENTITY {
        return Err(format!(
            "SMB Gym requires the verified NTSC Super Mario Bros. ROM ({}), got {}",
            format_rom_identity(VERIFIED_SMB1_IDENTITY),
            format_rom_identity(id),
        ));
    }
    Ok(())
}

/// Builds or retrieves the cached [`GymPlan`] for `(source, pattern, seed, entrance_right)`.
pub(in crate::nes_training) fn gym_plan(
    source: &CartridgeImage,
    pattern: NesSmbGymCoursePattern,
    seed: u64,
    entrance_right: bool,
) -> Result<Arc<GymPlan>, String> {
    verify_gym_rom(source)?;
    let id = source.identity();
    let key = (
        id.byte_len as u64,
        id.fnv1a64,
        pattern,
        seed,
        entrance_right,
    );
    if let Some(cached) = plan_cache().lock().unwrap().get(&key) {
        return Ok(cached);
    }
    let built = Arc::new(build_gym_plan(source, pattern, seed, entrance_right)?);
    plan_cache().lock().unwrap().insert(key, Arc::clone(&built));
    Ok(built)
}

fn layout_draws(pattern: NesSmbGymCoursePattern, seed: u64, salt: u8) -> [u8; 32] {
    Sha256::new()
        .chain_update(b"spacewars.smb_gym.v3\0")
        .chain_update(pattern.slug())
        .chain_update(seed.to_le_bytes())
        .chain_update([salt])
        .finalize()
        .into()
}

/// Top surface world Y (Y-up px) for a solid tile row `row` (`row 11` = standard ground floor).
#[inline]
fn tile_surface_world_y(row: usize) -> f32 {
    screen_to_world_y(SMB_GRID_TOP_Y + row as f32 * SMB_TILE_PX)
}

/// Converts 0-based grid `(col, row)` (`row 0` = screen Y 32, `row 11` = floor top)
/// to Mario's center world coordinates (Y-up px, matching `SmbAdapter`).
#[inline]
fn tile_center_world(col: i32, row: usize) -> (f32, f32) {
    let x = col as f32 * SMB_TILE_PX + 8.0;
    let screen_mid_y = SMB_GRID_TOP_Y + (row as f32 + 0.5) * SMB_TILE_PX;
    (x, screen_to_world_y(screen_mid_y))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TerrainCmd {
    page: u8,
    x: u8,
    y: u8,
    obj: u8,
    order: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EnemyCmdKind {
    Spawn { id: u8, hard: bool },
    AreaPtr { dest_area: u8, world_page: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct EnemyCmd {
    page: u8,
    x: u8,
    y: u8,
    kind: EnemyCmdKind,
    order: u16,
}

struct StreamBuilder {
    hdr: [u8; 2],
    terrain: Vec<TerrainCmd>,
    enemies: Vec<EnemyCmd>,
    next_order: u16,
}

impl StreamBuilder {
    fn new(hdr0: u8, hdr1: u8) -> Self {
        Self {
            hdr: [hdr0, hdr1],
            terrain: Vec::new(),
            enemies: Vec::new(),
            next_order: 0,
        }
    }

    fn push_terrain(&mut self, page: u8, x: u8, y: u8, obj: u8) {
        let mut x = x & 0x0f;
        let y = y & 0x0f;
        // `0xFD` (`x = 15, y = 13`) is SMB1's terrain stream terminator.
        if x == 15 && y == 13 {
            x = 14;
        }
        let order = self.next_order;
        self.next_order = self.next_order.wrapping_add(1);
        self.terrain.push(TerrainCmd {
            page: page & 0x1f,
            x,
            y,
            obj: obj & 0x7f,
            order,
        });
    }

    fn push_enemy(&mut self, page: u8, x: u8, y: u8, id: u8, hard: bool) {
        let x = x & 0x0f;
        let y = y.min(13); // 14 = AreaPtr, 15 = SetPage
        let order = self.next_order;
        self.next_order = self.next_order.wrapping_add(1);
        self.enemies.push(EnemyCmd {
            page: page & 0x1f,
            x,
            y,
            kind: EnemyCmdKind::Spawn {
                id: id & 0x3f,
                hard,
            },
            order,
        });
    }

    fn push_area_ptr(&mut self, page: u8, x: u8, dest_area: u8, world_page: u8) {
        let order = self.next_order;
        self.next_order = self.next_order.wrapping_add(1);
        self.enemies.push(EnemyCmd {
            page: page & 0x1f,
            x: x & 0x0f,
            y: 0x0e,
            kind: EnemyCmdKind::AreaPtr {
                dest_area,
                world_page,
            },
            order,
        });
    }

    // --- Convenience terrain primitives (SMB1 native object encodings) ---

    fn floor_style(&mut self, page: u8, x: u8, style: u8) {
        self.push_terrain(page, x, 0x0e, style & 0x0f);
    }

    fn pit(&mut self, page: u8, x: u8, width: u8) {
        let w = width.clamp(1, 16);
        self.push_terrain(page, x, 0x0c, w - 1);
    }

    fn pipe(&mut self, page: u8, x: u8, height: u8) {
        let h = height.clamp(2, 6);
        self.push_terrain(page, x, 11 - h, 0x70 | (h - 1));
    }

    fn h_bricks(&mut self, page: u8, x: u8, y: u8, width: u8) {
        let w = width.clamp(1, 16);
        self.push_terrain(page, x, y.min(11), 0x20 | (w - 1));
    }

    fn h_blocks(&mut self, page: u8, x: u8, y: u8, width: u8) {
        let w = width.clamp(1, 16);
        self.push_terrain(page, x, y.min(11), 0x30 | (w - 1));
    }

    fn v_blocks(&mut self, page: u8, x: u8, y: u8, height: u8) {
        let h = height.clamp(1, 12);
        self.push_terrain(page, x, y.min(11), 0x60 | (h - 1));
    }

    fn coins(&mut self, page: u8, x: u8, y: u8, width: u8) {
        let w = width.clamp(1, 16);
        self.push_terrain(page, x, y.min(11), 0x40 | (w - 1));
    }

    fn question_coin(&mut self, page: u8, x: u8, y: u8) {
        self.push_terrain(page, x, y.min(11), 0x01);
    }

    fn island(&mut self, page: u8, x: u8, y: u8, width: u8) {
        let w = width.clamp(2, 16);
        self.push_terrain(page, x, y.min(10), 0x10 | (w - 1));
    }

    fn staircase(&mut self, page: u8, x: u8, width: u8) {
        let w = width.clamp(1, 9);
        self.push_terrain(page, x, 0x0f, 0x30 | (w - 1));
    }

    fn scroll_lock(&mut self, page: u8, x: u8) {
        self.push_terrain(page, x.min(14), 0x0d, 0x45);
    }

    fn flagpole_and_castle(&mut self, page: u8, flag_col: u8) {
        self.push_terrain(page, flag_col, 0x0d, 0x41);
        self.push_terrain(page, (flag_col + 4).min(15), 0x0f, 0x26);
    }

    fn encode(mut self) -> Result<(Vec<u8>, Vec<u8>), String> {
        self.terrain.sort_by_key(|c| (c.page, c.x, c.order));
        self.enemies.sort_by_key(|c| (c.page, c.x, c.order));

        let mut t_bytes = Vec::with_capacity(self.terrain.len() * 2 + 8);
        t_bytes.push(self.hdr[0]);
        t_bytes.push(self.hdr[1]);
        let mut cur_page = 0_u8;
        for cmd in &self.terrain {
            let b0 = (cmd.x << 4) | cmd.y;
            let mut b1 = cmd.obj & 0x7f;
            if cmd.page > cur_page {
                if cmd.page == cur_page + 1 {
                    b1 |= 0x80;
                    cur_page += 1;
                } else {
                    t_bytes.push(0x0d);
                    t_bytes.push(cmd.page & 0x1f);
                    cur_page = cmd.page;
                }
            }
            debug_assert_ne!(
                b0, 0xfd,
                "terrain byte 0xFD collides with stream terminator"
            );
            t_bytes.push(b0);
            t_bytes.push(b1);
        }
        t_bytes.push(0xfd);

        let mut e_bytes = Vec::with_capacity(self.enemies.len() * 3 + 8);
        let mut cur_epage = 0_u8;
        for cmd in &self.enemies {
            match cmd.kind {
                EnemyCmdKind::Spawn { id, hard } => {
                    let b0 = (cmd.x << 4) | cmd.y;
                    let mut b1 = (id & 0x3f) | if hard { 0x40 } else { 0x00 };
                    if cmd.page > cur_epage {
                        if cmd.page == cur_epage + 1 {
                            b1 |= 0x80;
                            cur_epage += 1;
                        } else {
                            e_bytes.push(0x0f);
                            e_bytes.push(cmd.page & 0x1f);
                            cur_epage = cmd.page;
                        }
                    }
                    debug_assert_ne!(b0, 0xff, "enemy byte 0xFF collides with stream terminator");
                    e_bytes.push(b0);
                    e_bytes.push(b1);
                }
                EnemyCmdKind::AreaPtr {
                    dest_area,
                    world_page,
                } => {
                    let mut b1 = dest_area & 0x7f;
                    if cmd.page > cur_epage {
                        if cmd.page == cur_epage + 1 {
                            b1 |= 0x80;
                            cur_epage += 1;
                        } else {
                            e_bytes.push(0x0f);
                            e_bytes.push(cmd.page & 0x1f);
                            cur_epage = cmd.page;
                        }
                    }
                    e_bytes.push((cmd.x << 4) | 0x0e);
                    e_bytes.push(b1);
                    e_bytes.push(world_page);
                }
            }
        }
        e_bytes.push(0xff);

        if t_bytes.len() > SCRATCH_TERRAIN_MAX_BYTES {
            return Err(format!(
                "SMB Gym terrain stream ({} B) exceeds scratch region ({SCRATCH_TERRAIN_MAX_BYTES} B)",
                t_bytes.len()
            ));
        }
        if e_bytes.len() > SCRATCH_ENEMY_MAX_BYTES {
            return Err(format!(
                "SMB Gym enemy stream ({} B) exceeds scratch region ({SCRATCH_ENEMY_MAX_BYTES} B)",
                e_bytes.len()
            ));
        }
        Ok((t_bytes, e_bytes))
    }
}

fn patch_rom_with_streams(
    source: &CartridgeImage,
    target_area_id: u8,
    terrain: &[u8],
    enemies: &[u8],
) -> Result<Arc<CartridgeImage>, String> {
    if terrain.len() > SCRATCH_TERRAIN_MAX_BYTES {
        return Err("SMB Gym terrain stream exceeds PRG scratch budget".into());
    }
    if enemies.len() > SCRATCH_ENEMY_MAX_BYTES {
        return Err("SMB Gym enemy stream exceeds PRG scratch budget".into());
    }
    let area_type = usize::from((target_area_id >> 5) & 0x03);
    let area_idx = usize::from(target_area_id & 0x1f);

    let edited = source.with_prg_edit(|prg| {
        // Point World 1-1 (`AreaAddrOffsets[0]`) to the gym's theme area ID.
        prg[PRG_AREA_ADDR_OFFSETS] = target_area_id;

        // Redirect that theme area's terrain & enemy pointers to the scratch spans
        // (leaving `0x25`'s original tables and streams untouched).
        let area_table_slot = usize::from(prg[PRG_AREA_DATA_H_OFFSETS + area_type]) + area_idx;
        prg[PRG_AREA_DATA_ADDR_LO + area_table_slot] = (SCRATCH_TERRAIN_CPU_ADDR & 0x00ff) as u8;
        prg[PRG_AREA_DATA_ADDR_HI + area_table_slot] = (SCRATCH_TERRAIN_CPU_ADDR >> 8) as u8;

        let enemy_table_slot = usize::from(prg[PRG_ENEMY_ADDR_H_OFFSETS + area_type]) + area_idx;
        prg[PRG_ENEMY_DATA_ADDR_LO + enemy_table_slot] = (SCRATCH_ENEMY_CPU_ADDR & 0x00ff) as u8;
        prg[PRG_ENEMY_DATA_ADDR_HI + enemy_table_slot] = (SCRATCH_ENEMY_CPU_ADDR >> 8) as u8;

        prg[SCRATCH_TERRAIN_OFFSET..SCRATCH_TERRAIN_OFFSET + terrain.len()]
            .copy_from_slice(terrain);
        prg[SCRATCH_ENEMY_OFFSET..SCRATCH_ENEMY_OFFSET + enemies.len()].copy_from_slice(enemies);
    });
    Ok(Arc::new(edited))
}

fn build_gym_plan(
    source: &CartridgeImage,
    pattern: NesSmbGymCoursePattern,
    seed: u64,
    entrance_right: bool,
) -> Result<GymPlan, String> {
    let draws = layout_draws(pattern, seed, 0);
    match pattern {
        NesSmbGymCoursePattern::GymBasics => {
            build_t0_sprint_basics(source, seed, entrance_right, &draws)
        }
        NesSmbGymCoursePattern::GymRooms => {
            build_t1_bidirectional_room(source, seed, entrance_right, &draws)
        }
        NesSmbGymCoursePattern::GymScroll => build_t2_scrolling_run(source, &draws),
        NesSmbGymCoursePattern::GymCombos => build_t3_combo(source, seed, entrance_right, &draws),
        NesSmbGymCoursePattern::GymRealSlices => build_t4_real_slice(source, seed, &draws),
    }
}

/// Mirror a horizontal span `[col, col + width)` within Screen 0's playable
/// interior `cols 0..=14` (col 15 is the right boundary wall).
#[inline]
fn mirror_span(col: u8, width: u8, mirrored: bool) -> u8 {
    if mirrored {
        15_u8.saturating_sub(col + width)
    } else {
        col
    }
}

#[inline]
fn mirror_col(col: u8, mirrored: bool) -> u8 {
    mirror_span(col, 1, mirrored)
}

/// Tier 0 (`GymBasics`): 100% 1-screen mirrored bidirectional 1-waypoint rooms
/// (Screen 0, scroll-locked at col 14 with right wall at col 15, exact L↔R
/// mirror via `entrance_right`) focused cleanly on decisive bidirectional
/// traversal, jump timing, and mandatory `Run/B` sprinting (no low ceilings or
/// multi-waypoint switchbacks):
/// - `0`: Narrow–Medium Pit (`2–4` tiles)
/// - `1`: Wide Sprint Pit (`7` tiles, `cols 4..=10` — strictly impossible walking,
///   comfortably cleared holding `Run/B` from the 4-tile symmetric runway)
/// - `2`: Standard Pipe Vault (`h = 2–4` tiles)
/// - `3`: Tall Sprint Pipe (`h = 5` tiles / `80 px` — strictly impossible walking
///   whose max rise is `71 px`, cleared holding `Run/B` at `83 px` rise)
fn build_t0_sprint_basics(
    source: &CartridgeImage,
    seed: u64,
    entrance_right: bool,
    draws: &[u8; 32],
) -> Result<GymPlan, String> {
    let mut b = StreamBuilder::new(0x50, 0x21);
    b.scroll_lock(0, 14);
    b.v_blocks(0, 15, 1, 10);

    let archetype = gym_t0_basics_archetype(seed);
    // Exact mirror across Screen 0's `cols 0..=14` (`x = 0..240`, center `120`):
    // `x = 16` (center `24`, col 1) <-> `x = 208` (center `216`, col 13),
    // giving 3.0+ tiles (`48 px`) of runway to `col 4` and 4.0+ tiles (`64 px`)
    // to `col 6` so Mario hits SMB1's high-speed jump threshold (`|vx| >= 28`)
    // cleanly in both directions.
    let spawn_x = Some(if entrance_right { 208 } else { 16 });
    let face_left = entrance_right;
    let target_col = mirror_col(13, entrance_right);

    let label = match archetype {
        0 => {
            // Narrow–medium pit (2..=4 tiles), open sky.
            let pit_w = 2 + (draws[1] % 3);
            let pit_col = mirror_span(5 + (draws[2] % 2), pit_w, entrance_right);
            b.pit(0, pit_col, pit_w);
            "T0 Narrow Pit"
        }
        1 => {
            // Symmetric 7-tile sprint pit (`cols 4..=10`, 112 px) with 4-tile
            // runways on both sides (`cols 0..=3` & `cols 11..=14`).
            let pit_col = mirror_span(4, 7, entrance_right);
            b.pit(0, pit_col, 7);
            "T0 Wide Sprint Pit"
        }
        2 => {
            // Standard pipe vault (`h = 2..=4` tiles).
            let height = 2 + (draws[1] % 3);
            let pipe_col = mirror_span(6 + (draws[2] % 2), 2, entrance_right);
            b.pipe(0, pipe_col, height);
            "T0 Pipe Vault"
        }
        _ => {
            // Tall sprint pipe (`h = 5` tiles = 80 px, requires `Run/B` jump rise 83 px).
            let pipe_col = mirror_span(6 + (draws[2] % 2), 2, entrance_right);
            b.pipe(0, pipe_col, 5);
            "T0 Tall Sprint Pipe"
        }
    };

    b.coins(0, target_col, 10, 1);
    let (gx, gy) = tile_center_world(i32::from(target_col), 10);
    let goal = GymGoal::single_waypoint(GymWaypoint::point(gx, gy), true, None);
    let (terrain, enemies) = b.encode()?;
    let image = patch_rom_with_streams(source, GYM_AREA_OVERWORLD, &terrain, &enemies)?;
    Ok(GymPlan {
        image,
        goal,
        spawn_x,
        face_left,
        start_big: false,
        target_area_id: GYM_AREA_OVERWORLD,
        label_detail: format!("{label} ({})", if entrance_right { "R->L" } else { "L->R" }),
    })
}

/// Tier 1 (`GymRooms`): 100% 1-screen mirrored bidirectional rooms for short-hop
/// ceiling clearance, 2-waypoint switchback climbs, and 3-waypoint Duck-style
/// platform arenas (with T0 sprint rooms retained in review so `Run/B` stays live):
/// - `0`: Low-Ceiling Pit (2–3 tile pit under an overhead brick bar at `y = 6`)
/// - `1`: 2-WP Switchback Climb (step ledge coin -> flips to high roof coin)
/// - `2`: 3-WP Platform Arena A (Zig-Zag Tower)
/// - `3`: 3-WP Platform Arena B (Dual-Wing Bridge + Drop)
fn build_t1_bidirectional_room(
    source: &CartridgeImage,
    seed: u64,
    entrance_right: bool,
    draws: &[u8; 32],
) -> Result<GymPlan, String> {
    let mut b = StreamBuilder::new(0x50, 0x21);
    // Lock camera on Screen 0 and seal col 15 so both sides have symmetrical walls.
    b.scroll_lock(0, 14);
    b.v_blocks(0, 15, 1, 10);

    let archetype = gym_t1_room_archetype(seed);
    // Exact mirror across Screen 0's `cols 0..=14` (`x = 0..240`, center `120`):
    // `x = 24` (center `32`) <-> `x = 200` (center `208`).
    let spawn_x = Some(if entrance_right { 200 } else { 24 });
    let face_left = entrance_right;

    let (goal, label) = match archetype {
        0 => {
            // Bidirectional pit under a low overhead brick ceiling bar (`y = 6`),
            // teaching controlled / partial jump clearance without bonking straight
            // down the hole.
            let pit_w = 2 + (draws[1] % 2); // 2..=3 tiles
            let pit_col = mirror_span(6 + (draws[2] % 2), pit_w, entrance_right);
            b.pit(0, pit_col, pit_w);
            let ceil_col = mirror_span(5, 5, entrance_right);
            b.h_bricks(0, ceil_col, 6, 5);
            let target_col = mirror_col(13, entrance_right);
            b.coins(0, target_col, 10, 1);
            let (gx, gy) = tile_center_world(i32::from(target_col), 10);
            (
                GymGoal::single_waypoint(GymWaypoint::point(gx, gy), true, None),
                "T1 Low-Ceiling Pit",
            )
        }
        1 => {
            // 2-Waypoint Switchback Climb:
            // Leg 0: traverse away from spawn onto the wall-flush unbreakable
            // `y = 8` step ledge (`cols 10..=14`), climbing from the front
            // `col 9` shaft (consistent with 3-WP Zig-Zag rather than leaving
            // an open far-wall chimney bypass at `cols 13..=14`).
            // Leg 1: goal flips live to the unbreakable `y = 5` high roof above
            // spawn, forcing Mario to reverse direction and climb across the
            // 1-tile gap.
            let step_col = mirror_span(10, 5, entrance_right);
            b.h_blocks(0, step_col, 8, 5);
            let high_col = mirror_span(3, 6, entrance_right);
            b.h_blocks(0, high_col, 5, 6);

            let wp0_col = mirror_col(11, entrance_right);
            let wp1_col = mirror_col(4 + (draws[1] % 3), entrance_right);
            b.coins(0, wp0_col, 7, 1);
            b.coins(0, wp1_col, 4, 1);

            let (x0, y0) = tile_center_world(i32::from(wp0_col), 7);
            let (x1, y1) = tile_center_world(i32::from(wp1_col), 4);
            (
                GymGoal::from_waypoints(
                    &[
                        GymWaypoint::ledge(x0, y0, tile_surface_world_y(8), 24.0),
                        GymWaypoint::ledge(x1, y1, tile_surface_world_y(5), 18.0),
                    ],
                    true,
                    None,
                ),
                "T1 2-WP Switchback",
            )
        }
        2 => {
            // 3-Waypoint Platform Arena A (Zig-Zag Tower):
            // Optional 2-tile floor pit + wall-flush far mid (`y=8`, cols 10..=14) +
            // near high (`y=5`, cols 4..=8) + wall-flush far upper (`y=3`, cols 10..=14).
            // Wall-flush edges prevent falling through a 1-tile crack at col 0 / col 14.
            // WP0 (far mid) -> WP1 (near high) -> WP2 (far upper).
            if (draws[2] & 1) == 0 {
                let pit_col = mirror_span(5, 2, entrance_right);
                b.pit(0, pit_col, 2);
            }
            b.h_blocks(0, mirror_span(10, 5, entrance_right), 8, 5);
            b.h_blocks(0, mirror_span(4, 5, entrance_right), 5, 5);
            b.h_blocks(0, mirror_span(10, 5, entrance_right), 3, 5);

            // Keep WP0 and WP2 in distinct columns before mirroring so no
            // column exceeds SMB1's 3-slot active area-object limit (two
            // continuing `h_blocks` platforms + at most one coin per col).
            let wp0_base = 11 + (draws[3] % 2);
            let wp2_base = 12 - (draws[3] % 2);
            let wp0_col = mirror_col(wp0_base, entrance_right);
            let wp1_col = mirror_col(5 + (draws[4] % 2), entrance_right);
            let wp2_col = mirror_col(wp2_base, entrance_right);
            b.coins(0, wp0_col, 7, 1);
            b.coins(0, wp1_col, 4, 1);
            b.coins(0, wp2_col, 2, 1);

            let (x0, y0) = tile_center_world(i32::from(wp0_col), 7);
            let (x1, y1) = tile_center_world(i32::from(wp1_col), 4);
            let (x2, y2) = tile_center_world(i32::from(wp2_col), 2);
            (
                GymGoal::from_waypoints(
                    &[
                        GymWaypoint::ledge(x0, y0, tile_surface_world_y(8), 24.0),
                        GymWaypoint::ledge(x1, y1, tile_surface_world_y(5), 24.0),
                        GymWaypoint::ledge(x2, y2, tile_surface_world_y(3), 24.0),
                    ],
                    true,
                    None,
                ),
                "T1 3-WP Arena A",
            )
        }
        _ => {
            // 3-Waypoint Platform Arena B (Dual-Wing Bridge + Drop):
            // Symmetric 5-tile center bridge (`y=8`, cols 5..=9) + optional
            // center divider pillar (`col 7`, rows 9..=10, forcing over-bridge
            // traversal without using `pit` which clears SMB1 rows `8..=12`) +
            // wall-flush near high wing (`y=6`, cols 0..=2) + far high wing (`y=6`, cols 12..=14),
            // leaving 2 full open sky columns (`3..=4` and `10..=11`) on both sides.
            // WP0 (far wing) -> WP1 (near wing, full-room reversal!) -> WP2 (far floor drop!).
            b.h_blocks(0, mirror_span(5, 5, entrance_right), 8, 5);
            if (draws[2] & 1) == 0 {
                b.v_blocks(0, mirror_col(7, entrance_right), 9, 2);
            }
            b.h_blocks(0, mirror_span(0, 3, entrance_right), 6, 3);
            b.h_blocks(0, mirror_span(12, 3, entrance_right), 6, 3);

            let wp0_col = mirror_col(13, entrance_right);
            let wp1_col = mirror_col(1, entrance_right);
            let wp2_col = mirror_col(13, entrance_right);
            b.coins(0, wp0_col, 5, 1);
            b.coins(0, wp1_col, 5, 1);
            b.coins(0, wp2_col, 10, 1);

            let (x0, y0) = tile_center_world(i32::from(wp0_col), 5);
            let (x1, y1) = tile_center_world(i32::from(wp1_col), 5);
            let (x2, y2) = tile_center_world(i32::from(wp2_col), 10);
            (
                GymGoal::from_waypoints(
                    &[
                        GymWaypoint::ledge(x0, y0, tile_surface_world_y(6), 24.0),
                        GymWaypoint::ledge(x1, y1, tile_surface_world_y(6), 24.0),
                        GymWaypoint::ledge(x2, y2, tile_surface_world_y(11), 24.0),
                    ],
                    true,
                    None,
                ),
                "T1 3-WP Arena B",
            )
        }
    };

    let (terrain, enemies) = b.encode()?;
    let image = patch_rom_with_streams(source, GYM_AREA_OVERWORLD, &terrain, &enemies)?;
    Ok(GymPlan {
        image,
        goal,
        spawn_x,
        face_left,
        start_big: false,
        target_area_id: GYM_AREA_OVERWORLD,
        label_detail: format!("{label} ({})", if entrance_right { "R->L" } else { "L->R" }),
    })
}

/// Tier 2 (`GymScroll`): 4-screen randomized scrolling obstacle run with
/// irregular 6–10 tile spacing (pipes `h=2..=5`, pits `w=2..=6`, Goombas,
/// Koopas, 2-Goomba pairs) ending at a real flagpole + castle on page 4.
fn build_t2_scrolling_run(source: &CartridgeImage, draws: &[u8; 32]) -> Result<GymPlan, String> {
    let mut b = StreamBuilder::new(0x50, 0x21);
    let mut cursor: u8 = 11 + (draws[0] % 4); // clear runway on page 0 cols 0..10
    let max_col: u8 = 58; // leave clean approach before page 4 col 6 flagpole (col 70)
    let mut idx = 1_usize;

    while cursor < max_col && idx + 2 < draws.len() {
        let page = cursor / 16;
        let col = cursor % 16;
        // SMB1's `InitializeArea` skips Page-0 enemy records because `ScreenRight_PageLoc`
        // starts at page 1 after initial nametable setup; keep Page-0 obstacles static
        // terrain (Pipe / Pit) and place enemies on pages 1..=3 where they always spawn.
        let kind = if page == 0 {
            draws[idx] % 2
        } else {
            draws[idx] % 5
        };
        let param = draws[idx + 1];
        let step_gap = 6 + (draws[idx + 2] % 5); // 6..=10 tiles center-to-center
        idx += 3;
        let footprint: u8 = match kind {
            0 => {
                // Pipe (height 2..=5, keeping sprint height leaps active).
                let h = 2 + (param % 4);
                b.pipe(page, col, h);
                2
            }
            1 => {
                // Pit (width 2..=6, clamped cleanly before the flagpole approach).
                let max_w = (max_col + 4).saturating_sub(cursor).clamp(2, 6);
                let w = (2 + (param % 5)).min(max_w);
                b.pit(page, col, w);
                w
            }
            2 => {
                // Single Goomba or Green Koopa.
                let enemy_id = if (param & 1) == 0 { 0x06 } else { 0x00 };
                b.push_enemy(page, col, 11, enemy_id, false);
                2
            }
            3 => {
                // 2-Goomba squad or Red Koopa + overhead ? coin block.
                if (param & 1) == 0 {
                    b.push_enemy(page, col, 11, 0x37, false);
                } else {
                    b.push_enemy(page, col, 11, 0x03, false);
                }
                if col <= 13 {
                    b.question_coin(page, col + 1, 7);
                }
                3
            }
            _ => {
                // Low brick hurdle + coin guide + Goomba.
                b.h_bricks(page, col, 7, 3);
                b.coins(page, col, 6, 3);
                b.push_enemy(page, (col + 2).min(15), 11, 0x06, false);
                3
            }
        };
        cursor = cursor.saturating_add(footprint + step_gap);
    }

    b.flagpole_and_castle(SYNTH_FLAG_PAGE, SYNTH_FLAG_COL);
    let (terrain, enemies) = b.encode()?;
    let image = patch_rom_with_streams(source, GYM_AREA_OVERWORLD, &terrain, &enemies)?;
    Ok(GymPlan {
        image,
        goal: GymGoal::NativeExit {
            flagpole_x: Some(SYNTH_FLAG_X),
            max_valid_x: Some(SYNTH_FLAG_X),
            dead_end_x: Some(SYNTH_FLAG_X + 160),
        },
        spawn_x: None,
        face_left: false,
        start_big: false,
        target_area_id: GYM_AREA_OVERWORLD,
        label_detail: "T2 Scrolling Run".into(),
    })
}

/// Tier 3 (`GymCombos`): 4 balanced motifs targeting ceilings/underground pipes,
/// staircases over pits, elevated islands + moving lifts, and tight obstacle
/// combos / 2-waypoint overhang switchbacks (~20% Big Mario starts).
fn build_t3_combo(
    source: &CartridgeImage,
    seed: u64,
    entrance_right: bool,
    draws: &[u8; 32],
) -> Result<GymPlan, String> {
    let (motif, overhang_sub) = gym_t3_motif(seed);
    let start_big = draws[0].is_multiple_of(5);
    match motif {
        0 => build_t3_underground_ceiling(source, start_big, draws),
        1 => build_t3_staircases(source, start_big, draws),
        2 => build_t3_islands_and_lifts(source, start_big, draws),
        _ => {
            if !overhang_sub {
                build_t3_tight_combos(source, start_big, draws)
            } else {
                build_t3_overhang_switchback(source, entrance_right, start_big, draws)
            }
        }
    }
}

/// T3 Motif 0: Underground brick-ceiling corridor (`0x40`) with low brick
/// overhangs, pits, Goombas/Buzzy Beetles, and the authentic `1-2` sideways
/// `$1F` exit pipe jumping into untouched `0x25` page `0x0b` (real flagpole room).
fn build_t3_underground_ceiling(
    source: &CartridgeImage,
    start_big: bool,
    draws: &[u8; 32],
) -> Result<GymPlan, String> {
    // `0x50` = normal ground spawn, `0x02` = 1-row brick ceiling + 2-row floor
    // (SMB1 `TerrainRenderList` `$93DC`: `0x02 = 0x0118`; `0x0f = 0xff1f` is solid wall).
    let mut b = StreamBuilder::new(0x50, 0x02);

    // Page 1: low brick ceiling stretch (`y = 5..=6`) over a Goomba + 2-tile pit.
    let low_y = 5 + (draws[1] % 2);
    b.h_bricks(1, 1, low_y, 10);
    b.pit(1, 4 + (draws[2] % 2), 2);
    b.push_enemy(1, 9 + (draws[3] % 2), 11, 0x06, false);

    // Page 2: pipe + mid brick ceiling + Buzzy Beetle (`0x02`) or Red Koopa (`0x03`).
    let pipe_h = 2 + (draws[4] % 2);
    b.pipe(2, 2 + (draws[5] % 2), pipe_h);
    b.h_bricks(2, 7, 6, 7);
    let enemy_id = if (draws[6] & 1) == 0 { 0x02 } else { 0x03 };
    b.push_enemy(2, 10 + (draws[7] % 2), 11, enemy_id, false);
    b.pit(2, 13, 2);

    // Page 3: authentic `1-2` raised floor (`0x06`) + sideways `$1F` exit pipe (`0x47`)
    // into untouched `0x25` page `0x0b`, sealed behind the pipe with solid wall `0x0f`.
    b.floor_style(3, 0, 0x06);
    b.push_terrain(3, 6, 0x0f, 0x47);
    b.floor_style(3, 9, 0x0f);
    b.push_area_ptr(3, 14, 0x25, 0x0b);

    // Max valid X inside underground `0x40` before the pipe wall (`page 3 col 8 -> 896 px`).
    let pipe_max_x = 3 * 256 + 6 * 16;
    let (terrain, enemies) = b.encode()?;
    let image = patch_rom_with_streams(source, GYM_AREA_UNDERGROUND, &terrain, &enemies)?;
    Ok(GymPlan {
        image,
        goal: GymGoal::NativeExit {
            flagpole_x: None,
            max_valid_x: Some(pipe_max_x),
            dead_end_x: Some(pipe_max_x + 96),
        },
        spawn_x: None,
        face_left: false,
        start_big,
        target_area_id: GYM_AREA_UNDERGROUND,
        label_detail: "T3 Underground Ceiling & Pipe".into(),
    })
}

/// T3 Motif 1: Ascending/descending staircases, staircase-over-pit jumps, and
/// classic end-of-stage staircase into flagpole.
fn build_t3_staircases(
    source: &CartridgeImage,
    start_big: bool,
    draws: &[u8; 32],
) -> Result<GymPlan, String> {
    let mut b = StreamBuilder::new(0x50, 0x21);

    // Page 1: 4-step staircase -> 2..3 tile pit -> landing pillar + Goomba.
    let s1_w = 3 + (draws[1] % 2); // 3..=4
    let gap1 = 2 + (draws[2] % 2); // 2..=3
    b.staircase(1, 2, s1_w);
    b.pit(1, 2 + s1_w, gap1);
    b.v_blocks(1, 2 + s1_w + gap1, 9, 2);
    b.push_enemy(1, 13, 11, 0x06, false);

    // Page 2: 5-step staircase -> 3-tile pit -> Red Koopa patrol.
    let s2_w = 4 + (draws[3] % 2); // 4..=5
    let gap2 = 2 + (draws[4] % 3); // 2..=4
    b.staircase(2, 1, s2_w);
    b.pit(2, 1 + s2_w, gap2);
    b.push_enemy(2, 12 + (draws[5] % 2), 11, 0x03, false);

    // Page 3: classic 6-step approach staircase right before Page 4 flagpole.
    b.staircase(3, 6 + (draws[6] % 2), 6);
    b.flagpole_and_castle(SYNTH_FLAG_PAGE, SYNTH_FLAG_COL);

    let (terrain, enemies) = b.encode()?;
    let image = patch_rom_with_streams(source, GYM_AREA_OVERWORLD, &terrain, &enemies)?;
    Ok(GymPlan {
        image,
        goal: GymGoal::NativeExit {
            flagpole_x: Some(SYNTH_FLAG_X),
            max_valid_x: Some(SYNTH_FLAG_X),
            dead_end_x: Some(SYNTH_FLAG_X + 160),
        },
        spawn_x: None,
        face_left: false,
        start_big,
        target_area_id: GYM_AREA_OVERWORLD,
        label_detail: "T3 Staircases & Pit Gaps".into(),
    })
}

/// T3 Motif 2: Elevated treetop/island platforms over abyssal gaps bridged by a
/// horizontal patrol lift (`0x28`) and Red Koopas, finishing on solid ground.
fn build_t3_islands_and_lifts(
    source: &CartridgeImage,
    start_big: bool,
    draws: &[u8; 32],
) -> Result<GymPlan, String> {
    // Athletic overworld style (`0x11` = tree platforms, clouds, initial floor `0x01`).
    let mut b = StreamBuilder::new(0x50, 0x11);

    // Drop ground floor into abyss after safe runway `cols 0..=8`.
    b.floor_style(0, 9, 0x00);
    b.island(0, 11, 8, 5); // bridge off runway

    // Page 1: staggered elevated islands + Red Koopa.
    let y1 = 6 + (draws[1] % 3); // row 6..=8
    b.island(1, 2, y1, 6);
    b.push_enemy(1, 6, y1.saturating_sub(1), 0x03, false);
    let y2 = 5 + (draws[2] % 3); // row 5..=7
    b.island(1, 10, y2, 6);

    // Page 2: open gap bridged by a horizontal patrol lift (`0x28`) -> high island.
    let lift_y = 6 + (draws[3] % 3);
    b.push_enemy(2, 3, lift_y, 0x28, false);
    b.island(2, 10, 7, 6);
    b.push_enemy(2, 13, 6, 0x06, false);

    // Page 3: final elevated island stepping back onto solid ground before flagpole.
    b.island(3, 2, 8, 5);
    b.floor_style(3, 9, 0x01);
    b.flagpole_and_castle(SYNTH_FLAG_PAGE, SYNTH_FLAG_COL);

    let (terrain, enemies) = b.encode()?;
    let image = patch_rom_with_streams(source, GYM_AREA_OVERWORLD, &terrain, &enemies)?;
    Ok(GymPlan {
        image,
        goal: GymGoal::NativeExit {
            flagpole_x: Some(SYNTH_FLAG_X),
            max_valid_x: Some(SYNTH_FLAG_X),
            dead_end_x: Some(SYNTH_FLAG_X + 160),
        },
        spawn_x: None,
        face_left: false,
        start_big,
        target_area_id: GYM_AREA_OVERWORLD,
        label_detail: "T3 Islands & Patrol Lift".into(),
    })
}

/// T3 Motif 3a: Tight compound scrolling obstacles (pipe directly before pit,
/// enemy behind pipe, brick bridge above walker patrol, enemy near pit lip).
fn build_t3_tight_combos(
    source: &CartridgeImage,
    start_big: bool,
    draws: &[u8; 32],
) -> Result<GymPlan, String> {
    let mut b = StreamBuilder::new(0x50, 0x21);

    // Page 1: pipe 2 tiles before a 2–3 tile pit + Goomba on landing.
    let p1_h = 2 + (draws[1] % 2);
    b.pipe(1, 2, p1_h);
    b.pit(1, 6, 2 + (draws[2] % 2));
    b.push_enemy(1, 11, 11, 0x06, false);

    // Page 2: brick overhang bridge over a 2-Goomba squad + tall pipe with Koopa behind.
    b.h_bricks(2, 1, 7, 6);
    b.coins(2, 2, 6, 4);
    b.push_enemy(2, 4, 11, 0x37, false);
    b.pipe(2, 9, 3 + (draws[3] % 2));
    b.push_enemy(2, 13, 11, 0x00, false);

    // Page 3: pit with Red Koopa at lip + quick 2-tile pipe before final sprint.
    b.push_enemy(3, 2, 11, 0x03, false);
    b.pit(3, 5, 3);
    b.pipe(3, 10, 2 + (draws[4] % 2));

    b.flagpole_and_castle(SYNTH_FLAG_PAGE, SYNTH_FLAG_COL);
    let (terrain, enemies) = b.encode()?;
    let image = patch_rom_with_streams(source, GYM_AREA_OVERWORLD, &terrain, &enemies)?;
    Ok(GymPlan {
        image,
        goal: GymGoal::NativeExit {
            flagpole_x: Some(SYNTH_FLAG_X),
            max_valid_x: Some(SYNTH_FLAG_X),
            dead_end_x: Some(SYNTH_FLAG_X + 160),
        },
        spawn_x: None,
        face_left: false,
        start_big,
        target_area_id: GYM_AREA_OVERWORLD,
        label_detail: "T3 Tight Obstacle Combos".into(),
    })
}

/// T3 Motif 3b: 1-screen bidirectional 2-waypoint ceiling-overhang switchback
/// room (exact L↔R mirror via `entrance_right`): low unbreakable ceiling over a
/// pit forces a controlled low jump onto WP 0 (`y = 8` step ledge), flipping
/// the live goal to WP 1 back on the `y = 6` roof.
fn build_t3_overhang_switchback(
    source: &CartridgeImage,
    entrance_right: bool,
    start_big: bool,
    draws: &[u8; 32],
) -> Result<GymPlan, String> {
    let mut b = StreamBuilder::new(0x50, 0x21);
    b.scroll_lock(0, 14);
    b.v_blocks(0, 15, 1, 10);

    // Central unbreakable overhang (`y = 6`, cols 2..=8 mirrored) above a 2-tile
    // pit so Big Mario cannot break straight upward through the ceiling to bypass
    // the pit and step-up switchback.
    let roof_col = mirror_span(2, 7, entrance_right);
    b.h_blocks(0, roof_col, 6, 7);
    let pit_col = mirror_span(5, 2, entrance_right);
    b.pit(0, pit_col, 2);

    // Step-up ledge on the far side (`y = 8`, cols 11..=13) to climb onto the roof.
    let step_col = mirror_span(11, 3, entrance_right);
    b.h_blocks(0, step_col, 8, 3);
    if (draws[1] & 1) == 0 {
        // Optional raised block on the roof middle for tighter return-jump clearance.
        let bump_col = mirror_col(6, entrance_right);
        b.h_blocks(0, bump_col, 5, 1);
    }

    let wp0_col = mirror_col(12, entrance_right);
    let wp1_col = mirror_col(3 + (draws[2] % 3), entrance_right);
    b.coins(0, wp0_col, 7, 1);
    b.coins(0, wp1_col, 5, 1);
    let (x0, y0) = tile_center_world(i32::from(wp0_col), 7);
    let (x1, y1) = tile_center_world(i32::from(wp1_col), 5);
    let spawn_x = Some(if entrance_right { 200 } else { 24 });

    let (terrain, enemies) = b.encode()?;
    let image = patch_rom_with_streams(source, GYM_AREA_OVERWORLD, &terrain, &enemies)?;
    Ok(GymPlan {
        image,
        goal: GymGoal::from_waypoints(
            &[
                GymWaypoint::ledge(x0, y0, tile_surface_world_y(8), 24.0),
                GymWaypoint::ledge(x1, y1, tile_surface_world_y(6), 18.0),
            ],
            true,
            None,
        ),
        spawn_x,
        face_left: entrance_right,
        start_big,
        target_area_id: GYM_AREA_OVERWORLD,
        label_detail: format!(
            "T3 Overhang Switchback ({})",
            if entrance_right { "R->L" } else { "L->R" }
        ),
    })
}

// ============================================================================
// Tier 3: Generic Real-Level Stream Decoder, Slicer, and Perturbation Engine
// ============================================================================

#[derive(Debug, Clone)]
struct DecodedStage {
    hdr: [u8; 2],
    terrain: Vec<TerrainCmd>,
    enemies: Vec<EnemyCmd>,
    max_page: u8,
    /// Native ending page (flagpole, castle axe, or underground sideways pipe).
    ending_page: u8,
    flagpole_pos: Option<(u8, u8)>,
    axe_pos: Option<(u8, u8)>,
    exit_pipe_pos: Option<(u8, u8)>,
}

fn read_stage_from_prg(prg: &[u8], area_id: u8) -> Result<DecodedStage, String> {
    let area_type = usize::from((area_id >> 5) & 0x03);
    let area_idx = usize::from(area_id & 0x1f);
    let a_slot = usize::from(prg[PRG_AREA_DATA_H_OFFSETS + area_type]) + area_idx;
    let e_slot = usize::from(prg[PRG_ENEMY_ADDR_H_OFFSETS + area_type]) + area_idx;
    let a_addr = u16::from(prg[PRG_AREA_DATA_ADDR_LO + a_slot])
        | (u16::from(prg[PRG_AREA_DATA_ADDR_HI + a_slot]) << 8);
    let e_addr = u16::from(prg[PRG_ENEMY_DATA_ADDR_LO + e_slot])
        | (u16::from(prg[PRG_ENEMY_DATA_ADDR_HI + e_slot]) << 8);
    let mut p = usize::from(a_addr.checked_sub(0x8000).ok_or("bad SMB area ptr")?);
    let hdr = [prg[p], prg[p + 1]];
    p += 2;

    let mut terrain = Vec::new();
    let mut page = 0_u8;
    let mut max_page = 0_u8;
    let mut flagpole_pos = None;
    let mut axe_pos = None;
    let mut exit_pipe_pos = None;
    let mut order = 0_u16;

    while p < prg.len() && prg[p] != 0xfd {
        let b0 = prg[p];
        let b1 = prg[p + 1];
        p += 2;
        if (b1 & 0x80) != 0 {
            page = page.saturating_add(1);
        }
        let x = b0 >> 4;
        let y = b0 & 0x0f;
        let obj = b1 & 0x7f;
        if y == 0x0d && (obj & 0x40) == 0 {
            page = obj & 0x1f;
            max_page = max_page.max(page);
            continue;
        }
        max_page = max_page.max(page);
        if y == 0x0d && obj == 0x41 {
            flagpole_pos = Some((page, x));
        } else if y == 0x0d && obj == 0x42 {
            axe_pos = Some((page, x));
        } else if y == 0x0f && (obj & 0xf0) == 0x40 {
            exit_pipe_pos = Some((page, x));
        }
        terrain.push(TerrainCmd {
            page,
            x,
            y,
            obj,
            order,
        });
        order = order.wrapping_add(1);
    }

    let mut ep = usize::from(e_addr.checked_sub(0x8000).ok_or("bad SMB enemy ptr")?);
    let mut enemies = Vec::new();
    let mut epage = 0_u8;
    let mut eorder = 0_u16;
    while ep < prg.len() && prg[ep] != 0xff {
        let b0 = prg[ep];
        let x = b0 >> 4;
        let y = b0 & 0x0f;
        if y == 0x0e {
            let b1 = prg[ep + 1];
            let world_page = prg[ep + 2];
            ep += 3;
            // SMB1's `$C1BC` enemy parser applies bit 7 as a page-advance flag
            // on 3-byte `AreaPtr` records too (e.g. `1-1` `1E C2 00` advances
            // to page 1 with destination `0x42`).
            if (b1 & 0x80) != 0 {
                epage = epage.saturating_add(1);
            }
            enemies.push(EnemyCmd {
                page: epage,
                x,
                y,
                kind: EnemyCmdKind::AreaPtr {
                    dest_area: b1 & 0x7f,
                    world_page,
                },
                order: eorder,
            });
            eorder = eorder.wrapping_add(1);
        } else if y == 0x0f {
            epage = prg[ep + 1] & 0x1f;
            ep += 2;
        } else {
            let b1 = prg[ep + 1];
            ep += 2;
            if (b1 & 0x80) != 0 {
                epage = epage.saturating_add(1);
            }
            enemies.push(EnemyCmd {
                page: epage,
                x,
                y,
                kind: EnemyCmdKind::Spawn {
                    id: b1 & 0x3f,
                    hard: (b1 & 0x40) != 0,
                },
                order: eorder,
            });
            eorder = eorder.wrapping_add(1);
        }
    }

    let ending_page = flagpole_pos
        .or(axe_pos)
        .or(exit_pipe_pos)
        .map_or(max_page, |(pg, _)| pg);

    Ok(DecodedStage {
        hdr,
        terrain,
        enemies,
        max_page,
        ending_page,
        flagpole_pos,
        axe_pos,
        exit_pipe_pos,
    })
}

/// Exact 13-row solid occupancy mask from SMB1's ROM `TerrainRenderList` (`$93DC`).
/// Bit `r` (`0` = top row, `11..12` = standard ground floor) is solid.
fn floor_style_solid_mask(style: u8) -> u16 {
    const TABLE: [u16; 16] = [
        0x0000, // 0x00: void / abyss
        0x1800, // 0x01: rows 11..12 (standard 2-row ground floor)
        0x1801, // 0x02: row 0 ceiling + rows 11..12 floor (underground corridor)
        0x1807, // 0x03: rows 0..2 ceiling + rows 11..12 floor (castle)
        0x180f, // 0x04: rows 0..3 ceiling + rows 11..12 floor
        0x18ff, // 0x05: rows 0..7 + rows 11..12 (3-tile tunnel)
        0x1f01, // 0x06: row 0 ceiling + rows 8..12 raised floor (1-2 exit landing)
        0x1f07, // 0x07: rows 0..2 ceiling + rows 8..12 raised castle floor
        0x1f0f, // 0x08: rows 0..3 ceiling + rows 8..12
        0x1f81, // 0x09: rows 0, 7 + rows 8..12
        0x0001, // 0x0a: row 0 ceiling only (underground pit)
        0x1f8f, // 0x0b: rows 0..3, 7 + rows 8..12
        0x1ff1, // 0x0c: rows 0, 4..7 + rows 8..12
        0x18f9, // 0x0d: rows 0, 3..7 + rows 11..12
        0x18f1, // 0x0e: rows 0, 4..7 + rows 11..12
        0x1fff, // 0x0f: all 13 rows solid wall
    ];
    TABLE[usize::from(style & 0x0f)]
}

/// Exact 13-row solid + occupied tile grids matching SMB1's `AreaParserCore`
/// timing (`y == 0x0e` floor-style changes take effect on the NEXT column
/// `c_abs + 1`) and full object footprints (including 2-tile jumpsprings `0x0b`,
/// hidden blocks `0x02`/`0x03`, `y == 0x0c` bridges/`?` rows, castles, and coins).
struct SliceOccupancy {
    solid: Vec<u16>,
    occupied: Vec<u16>,
}

fn rasterize_slice_occupancy(
    hdr1: u8,
    terrain: &[TerrainCmd],
    total_pages: usize,
) -> SliceOccupancy {
    let total_cols = total_pages * 16;
    let mut solid = vec![0_u16; total_cols];
    let mut occupied = vec![0_u16; total_cols];
    let mut style = hdr1 & 0x0f;
    let mut sorted: Vec<TerrainCmd> = terrain.to_vec();
    sorted.sort_by_key(|c| (c.page, c.x, c.order));

    // In SMB1 `$C49B`, each column renders with the CURRENT `TerrainControl`,
    // and any `y == 0x0e` style change at `col_abs` updates `TerrainControl`
    // for the FOLLOWING column (`col_abs + 1`).
    let mut cmd_idx = 0_usize;
    for col_abs in 0..total_cols {
        let base_mask = floor_style_solid_mask(style);
        solid[col_abs] = base_mask;
        occupied[col_abs] = base_mask;
        while cmd_idx < sorted.len() {
            let c = sorted[cmd_idx];
            let c_abs = usize::from(c.page) * 16 + usize::from(c.x);
            if c_abs > col_abs {
                break;
            }
            if c.y == 0x0e && (c.obj & 0x40) == 0 {
                style = c.obj & 0x0f;
            }
            cmd_idx += 1;
        }
    }

    let mark_occ = |occ: &mut [u16], c: usize, r: usize| {
        if c < occ.len() && r < SMB_GRID_ROWS {
            occ[c] |= 1_u16 << r;
        }
    };
    let mark_solid = |sol: &mut [u16], occ: &mut [u16], c: usize, r: usize| {
        if c < sol.len() && r < SMB_GRID_ROWS {
            sol[c] |= 1_u16 << r;
            occ[c] |= 1_u16 << r;
        }
    };

    for c in &sorted {
        let base = usize::from(c.page) * 16 + usize::from(c.x);
        match c.y {
            0x0c => {
                let w = usize::from(c.obj & 0x0f) + 1;
                match c.obj & 0x70 {
                    // Pit (`0x00..0x0f`) or lava/water pit (`0x50..0x5f`) clears ground rows 8..12.
                    0x00 | 0x50 => {
                        for dc in 0..w {
                            if let Some(mask) = solid.get_mut(base + dc) {
                                *mask &= !((1 << 8) | (1 << 9) | (1 << 10) | (1 << 11) | (1 << 12));
                            }
                            if let Some(mask) = occupied.get_mut(base + dc) {
                                *mask &= !((1 << 8) | (1 << 9) | (1 << 10) | (1 << 11) | (1 << 12));
                            }
                        }
                    }
                    0x10 => {
                        // Horizontal balance-lift pulley rope at row 0.
                        for dc in 0..w {
                            mark_occ(&mut occupied, base + dc, 0);
                        }
                    }
                    0x20 => {
                        for dc in 0..w {
                            mark_solid(&mut solid, &mut occupied, base + dc, 7);
                        }
                    }
                    0x30 => {
                        for dc in 0..w {
                            mark_solid(&mut solid, &mut occupied, base + dc, 8);
                        }
                    }
                    0x40 => {
                        for dc in 0..w {
                            mark_solid(&mut solid, &mut occupied, base + dc, 10);
                        }
                    }
                    0x60 => {
                        for dc in 0..w {
                            mark_solid(&mut solid, &mut occupied, base + dc, 3);
                        }
                    }
                    0x70 => {
                        for dc in 0..w {
                            mark_solid(&mut solid, &mut occupied, base + dc, 7);
                        }
                    }
                    _ => {}
                }
            }
            0x0d | 0x0e => {}
            0x0f => {
                let n = usize::from(c.obj & 0x0f) + 1;
                match c.obj & 0x70 {
                    0x10 => {
                        // Vertical balance-lift pulley rope.
                        for dr in 0..n {
                            mark_occ(&mut occupied, base, dr);
                        }
                    }
                    0x20 => {
                        // Small/big castle footprint.
                        for dc in 0..5 {
                            for r in 6..11 {
                                mark_occ(&mut occupied, base + dc, r);
                            }
                        }
                    }
                    0x30 if c.obj <= 0x38 => {
                        for dc in 0..n {
                            let h = (dc + 1).min(8);
                            for dr in 0..h {
                                mark_solid(
                                    &mut solid,
                                    &mut occupied,
                                    base + dc,
                                    10_usize.saturating_sub(dr),
                                );
                            }
                        }
                    }
                    0x40 => {
                        // Sideways L-shaped exit pipe (4 cols wide).
                        for dc in 0..4 {
                            for r in 0..11 {
                                mark_solid(&mut solid, &mut occupied, base + dc, r);
                            }
                        }
                    }
                    _ => {}
                }
            }
            y @ 0..=11 => {
                let row = usize::from(y);
                let hi = c.obj & 0x70;
                let n = usize::from(c.obj & 0x0f) + 1;
                match hi {
                    0x00 => match c.obj {
                        // Hidden blocks (`0x02`/`0x03`): non-solid until bumped, but
                        // occupied so waypoints never collide with them.
                        0x02 | 0x03 => mark_occ(&mut occupied, base, row),
                        // Sideways pipe body (2 cols × 2 rows).
                        0x09 => {
                            for dc in 0..2 {
                                for dr in 0..2 {
                                    mark_solid(&mut solid, &mut occupied, base + dc, row + dr);
                                }
                            }
                        }
                        // Jumpspring (`0x0b`): 2 tiles tall (`$67` at `row`, `$68` at `row + 1`).
                        0x0b => {
                            mark_solid(&mut solid, &mut occupied, base, row);
                            mark_solid(&mut solid, &mut occupied, base, row + 1);
                        }
                        // Standard solid blocks / bricks / ? blocks / firebar pivots.
                        0x00..=0x0a => mark_solid(&mut solid, &mut occupied, base, row),
                        _ => mark_occ(&mut occupied, base, row),
                    },
                    0x10 => {
                        // Treetop / mushroom / bridge platform top row (+ support column below).
                        for dc in 0..n {
                            mark_solid(&mut solid, &mut occupied, base + dc, row);
                        }
                    }
                    0x20 | 0x30 => {
                        for dc in 0..n {
                            mark_solid(&mut solid, &mut occupied, base + dc, row);
                        }
                    }
                    0x40 => {
                        // Floating coins: non-solid, marked occupied so we don't duplicate/clobber.
                        for dc in 0..n {
                            mark_occ(&mut occupied, base + dc, row);
                        }
                    }
                    0x50 | 0x60 => {
                        for dr in 0..n {
                            mark_solid(&mut solid, &mut occupied, base, row + dr);
                        }
                    }
                    0x70 => {
                        let h = usize::from(c.obj & 0x07) + 1;
                        for dc in 0..2 {
                            for dr in 0..h {
                                mark_solid(&mut solid, &mut occupied, base + dc, row + dr);
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    SliceOccupancy { solid, occupied }
}

/// Returns the lowest standable floor row (`r in 4..=12` where `r` is solid and
/// `r - 1`, `r - 2` are non-solid) in column `mask`, if any.
fn standable_floor_row(solid_mask: u16) -> Option<usize> {
    (4..=12).rev().find(|&r| {
        (solid_mask & (1 << r)) != 0
            && (solid_mask & (1 << (r - 1))) == 0
            && (solid_mask & (1 << (r - 2))) == 0
    })
}

/// Verifies that the post-spawn opening (`cols 6..=13`) after the `cols 0..=5`
/// spawn guard does not start with an impassable sheer wall (e.g. a 5–6 tile
/// high pipe/barrier in `5-2`/`6-2`/`8-2` whose stepping stones were erased by
/// the spawn runway) or a solid ceiling-to-floor blockage.
///
/// Runs a conservative forward jump-arc reachability DP from the spawn runway
/// (`cols 2..=5`, `row 11`) using SMB1's real 4-tile short-run climb cap so
/// 2–4 tile pipes, stepped staircases, ceilings with >=2-tile headroom, and
/// bridged pits pass while 5+ tile sheer barriers are rejected.
fn opening_clear_of_sheer_barriers(occ: &SliceOccupancy) -> bool {
    let n = occ.solid.len().min(16);
    if n <= 13 {
        return false;
    }
    let can_pass = |c: usize, r: usize| -> bool {
        (2..SMB_GRID_ROWS).contains(&r)
            && (occ.solid[c] & (1 << (r - 1))) == 0
            && (occ.solid[c] & (1 << (r - 2))) == 0
    };
    let can_stand =
        |c: usize, r: usize| -> bool { can_pass(c, r) && (occ.solid[c] & (1 << r)) != 0 };

    // `grounded[c]` bit `r` is set if Mario can stand on `(c, r)` from spawn.
    // `passed[c]` is set if Mario can pass cleanly through or land on column `c`.
    let mut grounded = [0_u16; 16];
    let mut passed = [false; 16];
    for c in 2..=5 {
        if can_stand(c, 11) {
            grounded[c] |= 1 << 11;
            passed[c] = true;
        }
    }

    for c0 in 2..n {
        let mut mask = grounded[c0];
        if mask == 0 {
            continue;
        }
        for r0 in 2..=11_usize {
            if (mask & (1 << r0)) == 0 {
                continue;
            }
            // 1. Walk right onto `c0 + 1` (or step off a ledge and fall onto the
            //    first solid surface directly below).
            if c0 + 1 < n && can_pass(c0 + 1, r0) {
                passed[c0 + 1] = true;
                if can_stand(c0 + 1, r0) {
                    grounded[c0 + 1] |= 1 << r0;
                } else if (occ.solid[c0 + 1] & (1 << r0)) == 0 {
                    for r_land in (r0 + 1)..=11 {
                        if !can_pass(c0 + 1, r_land) {
                            break;
                        }
                        if can_stand(c0 + 1, r_land) {
                            grounded[c0 + 1] |= 1 << r_land;
                            break;
                        }
                    }
                }
            }
            // 2. Running/standing jump right (`dx in 1..=4`) within SMB1's real
            //    short-run jump envelope (<=4 rows at dx=1..2, <=3 at dx=3, <=1 at dx=4).
            for dx in 1..=4_usize {
                let c1 = c0 + dx;
                if c1 >= n {
                    break;
                }
                let max_climb = match dx {
                    1 => 4,
                    2 | 3 => 3,
                    _ => 1,
                };
                let min_r = r0.saturating_sub(max_climb).max(2);
                for r1 in min_r..=11 {
                    if !can_pass(c1, r1) {
                        continue;
                    }
                    let peak_r = r0.min(r1);
                    // Takeoff column must not have a low solid ceiling blocking ascent.
                    if r1 < r0 && !(peak_r..=r0).all(|ry| can_pass(c0, ry)) {
                        continue;
                    }
                    // Every intermediate column must be open at the jump's peak clearance.
                    if !((c0 + 1)..c1).all(|cm| can_pass(cm, peak_r)) {
                        continue;
                    }
                    passed[c1] = true;
                    if can_stand(c1, r1) {
                        grounded[c1] |= 1 << r1;
                    } else if (occ.solid[c1] & (1 << r1)) == 0 {
                        for r_land in (r1 + 1)..=11 {
                            if !can_pass(c1, r_land) {
                                break;
                            }
                            if can_stand(c1, r_land) {
                                grounded[c1] |= 1 << r_land;
                                break;
                            }
                        }
                    }
                }
            }
            // Refresh in case a step-down in the same column wasn't needed; monotonic left->right.
            mask = grounded[c0];
        }
    }

    // Every post-spawn column `6..=13` that contains any solid collision must be
    // reachable (pure abyss columns `solid == 0` on athletic moving-lift stages
    // are not solid barriers).
    (6..=13).all(|c| occ.solid[c] == 0 || passed[c])
}

/// Tier 4 (`GymRealSlices`): slices 3–4 screens from one of the 19 unique dry
/// non-maze Worlds 2–8 SMB1 stages, ensures a safe playable spawn opening
/// (rejecting any window whose immediate post-spawn zone starts with an
/// impassable 5+ tile sheer barrier), applies constraint-checked perturbations,
/// and assigns either a reachable 2D waypoint (~70%) or the stage's real ending (~30%).
fn build_t4_real_slice(
    source: &CartridgeImage,
    seed: u64,
    draws: &[u8; 32],
) -> Result<GymPlan, String> {
    let prg = source.prg_rom();
    // Portable 64-bit arithmetic so 32-bit and 64-bit hosts pick identical stages.
    let base_stage_idx =
        ((seed / 3).wrapping_add(u64::from(draws[0])) % (DRY_REAL_STAGES.len() as u64)) as usize;
    let include_ending = t3_include_ending_from_draws(draws);
    let slice_span = 3 + (draws[1] & 1); // 3 or 4 pages (span 3..=4 -> pages `start..=end`)

    for stage_offset in 0..DRY_REAL_STAGES.len() {
        let stage_idx = (base_stage_idx + stage_offset) % DRY_REAL_STAGES.len();
        let (stage_name, source_area_id) = DRY_REAL_STAGES[stage_idx];
        let stage = read_stage_from_prg(prg, source_area_id)?;
        let area_type = (source_area_id >> 5) & 0x03;

        let mut windows: Vec<(u8, u8)> = Vec::new();
        if include_ending {
            let end = stage.ending_page;
            let tail = if area_type == 2 {
                end // stop right at exit pipe page; drop warp zone on `end + 1`
            } else {
                stage.max_page.min(end.saturating_add(1))
            };
            // Prefer a 4-page ending slice (`end - 3`), falling back to nearby
            // starts (`end - 4`, `end - 2`) if the default start lands right before
            // a sheer barrier.
            for back in [3_u8, 4, 2] {
                let start = end.saturating_sub(back);
                if start < end && !windows.iter().any(|&(s, _)| s == start) {
                    windows.push((start, tail));
                }
            }
        } else {
            // Keep mid-slices strictly before the native ending page so Mario must
            // reach the sampled 2D waypoint instead of triggering an accidental flagpole/axe.
            let max_end = stage.ending_page.saturating_sub(1).max(3);
            let max_start = max_end.saturating_sub(slice_span - 1);
            let start0 = if max_start == 0 {
                0
            } else {
                draws[2] % (max_start + 1)
            };
            for off in 0..=max_start {
                let start = (start0 + off) % (max_start + 1);
                let end = (start + slice_span - 1).min(max_end);
                windows.push((start, end));
            }
        }

        for (start_page, end_page) in windows {
            if let Some(plan) = try_build_t3_slice_window(
                source,
                stage_name,
                source_area_id,
                &stage,
                start_page,
                end_page,
                include_ending,
                draws,
            )? {
                return Ok(plan);
            }
        }
    }

    Err(format!(
        "SMB Gym T4 seed {seed}: no passable opening window found across {} stages",
        DRY_REAL_STAGES.len()
    ))
}

#[allow(clippy::too_many_arguments)]
fn try_build_t3_slice_window(
    source: &CartridgeImage,
    stage_name: &str,
    source_area_id: u8,
    stage: &DecodedStage,
    start_page: u8,
    end_page: u8,
    include_ending: bool,
    draws: &[u8; 32],
) -> Result<Option<GymPlan>, String> {
    let area_type = (source_area_id >> 5) & 0x03;
    let target_area_id = match area_type {
        2 => GYM_AREA_UNDERGROUND,
        3 => GYM_AREA_CASTLE,
        _ => GYM_AREA_OVERWORLD,
    };

    // Determine active floor style in effect right after the protected spawn
    // runway `(start_page, cols 0..=5)` so restoring at `(0, 6)` matches the
    // original stage even if it changed floor style within cols `0..=5`.
    let mut active_floor_style = stage.hdr[1] & 0x0f;
    for c in &stage.terrain {
        if (c.page < start_page || (c.page == start_page && c.x <= 5))
            && c.y == 0x0e
            && (c.obj & 0x40) == 0
        {
            active_floor_style = c.obj & 0x0f;
        }
    }

    // Normalize `hdr0` to ground-level spawn (`bits 5..3 = 0b010`) so mid-stage
    // slices never drop Mario from the top into a ceiling or spawn inside walls,
    // and ensure a solid open runway (`0x01` overworld/castle, `0x02` underground
    // ceiling+floor) on page 0 cols 0..=5 before restoring `active_floor_style`.
    let hdr0 = (stage.hdr[0] & !0x38) | 0x10;
    let safe_spawn_style = match area_type {
        2 => 0x02,
        _ => 0x01,
    };
    if active_floor_style == 0x0f {
        // Never restore a full solid brick wall (`0x0f`) right at col 6.
        active_floor_style = safe_spawn_style;
    }
    let need_floor_restore = active_floor_style != safe_spawn_style;
    let hdr1 = (stage.hdr[1] & 0xf0) | safe_spawn_style;

    let mut b = StreamBuilder::new(hdr0, hdr1);
    if need_floor_restore {
        b.floor_style(0, 6, active_floor_style);
    }

    let mut pert_idx = 4_usize;
    let mut next_draw = || {
        let v = draws[pert_idx % draws.len()];
        pert_idx += 1;
        v
    };

    for c in &stage.terrain {
        if c.page < start_page || c.page > end_page {
            continue;
        }
        let rel_page = c.page - start_page;

        // Protect spawn zone `(page 0, cols 0..=5)` from instant pits, walls, pipes,
        // or floor drops; keep background/scenery overrides (`y == 0x0e && obj >= 0x40`).
        if rel_page == 0 && c.x <= 5 {
            if c.y == 0x0e && (c.obj & 0x40) != 0 {
                b.push_terrain(0, c.x, c.y, c.obj);
            }
            continue;
        }

        // Drop non-ending scroll locks, flagpoles, axes, and bridges on mid-slices.
        if !include_ending
            && ((c.y == 0x0d && matches!(c.obj, 0x41..=0x47))
                || (c.y == 0x0f && (c.obj & 0xf0) == 0x40))
        {
            continue;
        }

        let mut y = c.y;
        let mut obj = c.obj;

        // Strip enterable bonus-pipe flag (`$08`) on vertical pipes so Mario cannot
        // enter an un-rebased bonus room whose return pointer points off-course.
        if y <= 11 && (obj & 0x70) == 0x70 {
            let was_enterable = (obj & 0x08) != 0;
            obj &= !0x08;
            // Perturb non-enterable floor-resting pipes by ±1 tile clamped to [2, 4].
            if !was_enterable {
                let h = (obj & 0x07) + 1;
                if y + h == 11 && (2..=4).contains(&h) {
                    let delta = (next_draw() % 3) as i8 - 1;
                    let new_h = (h as i8 + delta).clamp(2, 4) as u8;
                    y = 11 - new_h;
                    obj = 0x70 | (new_h - 1);
                }
            }
        } else if y == 0x0c && obj <= 0x0f {
            // Perturb dry floor pit width by ±1 tile clamped to 2..=4 tiles (`obj` in `1..=3`).
            let w = obj + 1;
            if (2..=4).contains(&w) {
                let delta = (next_draw() % 3) as i8 - 1;
                let new_w = (w as i8 + delta).clamp(2, 4) as u8;
                obj = new_w - 1;
            }
        }

        b.push_terrain(rel_page, c.x, y, obj);
    }

    // For underground ending slices (`1-2`, `4-2`), seal behind the `$1F` exit pipe
    // and ensure a valid World-1 `AREAPTR` into untouched `0x25` page `0x0b`.
    let mut kept_underground_exit_ptr = false;
    for e in &stage.enemies {
        if e.page < start_page || e.page > end_page {
            continue;
        }
        let rel_page = e.page - start_page;
        match e.kind {
            EnemyCmdKind::AreaPtr { dest_area, .. } => {
                // Keep ONLY an underground ending's exit pipe pointer to `0x25`,
                // rewriting world bits to World 1 (`0x0b`).
                if include_ending && area_type == 2 && (dest_area & 0x7f) == 0x25 {
                    b.push_area_ptr(rel_page, e.x, 0x25, 0x0b);
                    kept_underground_exit_ptr = true;
                }
            }
            EnemyCmdKind::Spawn { mut id, hard } => {
                // Drop Warp Zone triggers (`0x34`), and drop Bowser/Toad on mid-slices.
                if id == 0x34 || (!include_ending && matches!(id, 0x2d | 0x35)) {
                    continue;
                }
                // Keep spawn clear of lethal collisions on page 0 cols 0..=6 while
                // preserving non-lethal moving lifts (`0x24..=0x2c`) that support
                // athletic stage crossings.
                if rel_page == 0 && e.x < 7 && !is_smb_lift_id(id) {
                    continue;
                }
                let mut ex = e.x;
                // Perturb ground walking enemies by X ±2 tiles and ~15% Goomba↔Koopa swap.
                if matches!(id, 0x00 | 0x02 | 0x03 | 0x06) {
                    let shift = (next_draw() % 5) as i8 - 2;
                    let min_x = if rel_page == 0 { 7 } else { 0 };
                    ex = (ex as i8 + shift).clamp(min_x, 15) as u8;
                    if next_draw() % 7 == 0 {
                        id = match id {
                            0x06 => 0x00,
                            0x00 => 0x06,
                            other => other,
                        };
                    }
                }
                b.push_enemy(rel_page, ex, e.y, id, hard);
            }
        }
    }

    if include_ending && area_type == 2 && !kept_underground_exit_ptr {
        let pipe_rel_page = stage
            .exit_pipe_pos
            .map_or(end_page - start_page, |(pg, _)| {
                pg.saturating_sub(start_page)
            });
        b.push_area_ptr(pipe_rel_page, 14, 0x25, 0x0b);
    }

    let total_pages = usize::from(end_page - start_page) + 1;

    // Verify the opening transition off the safe spawn runway (`cols 0..=6`, row 11)
    // onto the first real standable platform in `cols 7..=31`. Athletic stages with
    // `floor_style = 0x00` and Page-0 lifts (e.g. `1-3 pg5`, `4-3 pg3`) can otherwise
    // leave an uncrossable >4-tile void after `col 6`; insert 3-tile stepping blocks
    // with <=3-tile gaps and <=2-row vertical steps to guarantee a playable opening.
    {
        let opening_occ = rasterize_slice_occupancy(b.hdr[1], &b.terrain, total_pages);
        let search_end = (total_pages * 16).min(32);
        let first_landing =
            (7..search_end).find_map(|c| standable_floor_row(opening_occ.solid[c]).map(|r| (c, r)));
        if let Some((target_col, target_row)) = first_landing {
            let mut cur_edge = 6_usize;
            let mut cur_row = 11_usize;
            let mut max_hops = 5_usize;
            while max_hops > 0
                && (target_col > cur_edge + 4
                    || (target_col > cur_edge + 3 && target_row < cur_row)
                    || cur_row.saturating_sub(target_row) > 3)
            {
                max_hops -= 1;
                let step_col = (cur_edge + 3).min(target_col.saturating_sub(2));
                if step_col <= cur_edge {
                    break;
                }
                let step_row = if target_row < cur_row {
                    cur_row.saturating_sub(2).max(target_row)
                } else {
                    cur_row.min(11)
                };
                let step_w = 3_usize.min(target_col.saturating_sub(step_col).max(1));
                let pg = (step_col / 16) as u8;
                let local_c = (step_col % 16) as u8;
                // Keep each horizontal block strip within one page (`local_c + w <= 16`).
                let clamped_w = step_w.min(16 - usize::from(local_c)).max(1) as u8;
                b.h_blocks(pg, local_c, step_row as u8, clamped_w);
                cur_edge = step_col + usize::from(clamped_w) - 1;
                cur_row = step_row;
            }
        }
    }

    // Reject candidate windows whose immediate post-spawn zone (`cols 6..=13`)
    // begins with an impassable 5+ tile sheer wall or ceiling-to-floor blockage
    // (for instance when `cols 0..=5` spawn protection erased the stepping
    // staircase or pipes leading up to a 6-tile wall in `5-2`, `6-2`, or `8-2`).
    let post_repair_occ = rasterize_slice_occupancy(b.hdr[1], &b.terrain, total_pages);
    if !opening_clear_of_sheer_barriers(&post_repair_occ) {
        return Ok(None);
    }

    let goal = if include_ending {
        if let Some((fp_pg, fp_x)) = stage.flagpole_pos {
            let fx = i32::from(fp_pg.saturating_sub(start_page)) * 256 + i32::from(fp_x) * 16;
            GymGoal::NativeExit {
                flagpole_x: Some(fx),
                max_valid_x: Some(fx),
                dead_end_x: Some(fx + 160),
            }
        } else if let Some((ax_pg, ax_x)) = stage.axe_pos {
            let ax = i32::from(ax_pg.saturating_sub(start_page)) * 256 + i32::from(ax_x) * 16;
            GymGoal::NativeExit {
                flagpole_x: None,
                max_valid_x: Some(ax),
                dead_end_x: None,
            }
        } else if let Some((ep_pg, ep_x)) = stage.exit_pipe_pos {
            let px = i32::from(ep_pg.saturating_sub(start_page)) * 256 + i32::from(ep_x) * 16;
            GymGoal::NativeExit {
                flagpole_x: None,
                max_valid_x: Some(px),
                dead_end_x: Some(px + 96),
            }
        } else {
            GymGoal::NativeExit {
                flagpole_x: None,
                max_valid_x: None,
                dead_end_x: None,
            }
        }
    } else {
        // Sample a guaranteed standable, reachable 2D waypoint on the final page
        // (cols 3..=11) from the exact ROM-timed solidity & occupancy grid so the
        // marker never overwrites solid blocks, hidden blocks, or jumpsprings.
        let target_page = end_page - start_page;
        let occ = &post_repair_occ;
        let mut candidates: Vec<(usize, usize)> = Vec::new();
        for local_col in 3..=11_usize {
            let abs_col = usize::from(target_page) * 16 + local_col;
            let sol_mask = occ.solid[abs_col];
            let occ_mask = occ.occupied[abs_col];
            // Standable cell `(abs_col, r)`: solid floor at `r + 1`, completely
            // unoccupied & non-solid at `r` and `r - 1` (2-tile Big Mario headroom).
            for r in 3..=10_usize {
                let floor_solid = (sol_mask & (1 << (r + 1))) != 0;
                let feet_free = ((sol_mask | occ_mask) & (1 << r)) == 0;
                let head_free = ((sol_mask | occ_mask) & (1 << (r - 1))) == 0;
                if floor_solid && feet_free && head_free {
                    candidates.push((local_col, r));
                }
            }
        }
        let (target_local_col, target_row) = if !candidates.is_empty() {
            candidates[usize::from(draws[3]) % candidates.len()]
        } else {
            // Pure mid-air gap on target page: add a 3-tile solid landing pad
            // at `row 8` and place the waypoint cleanly on top at `row 7`.
            b.h_blocks(target_page, 6, 8, 3);
            (7, 7)
        };
        // Mark the waypoint visually with a floating coin right at the free target cell.
        b.coins(target_page, target_local_col as u8, target_row as u8, 1);
        let abs_col = i32::from(target_page) * 16 + target_local_col as i32;
        let (gx, gy) = tile_center_world(abs_col, target_row);
        GymGoal::single_waypoint(GymWaypoint::point(gx, gy), false, Some(gx.round() as i32))
    };

    let start_big = draws[31].is_multiple_of(5);
    let (terrain, enemies) = b.encode()?;
    let image = patch_rom_with_streams(source, target_area_id, &terrain, &enemies)?;
    let mode_tag = if include_ending { "end" } else { "way" };
    Ok(Some(GymPlan {
        image,
        goal,
        spawn_x: None,
        face_left: false,
        start_big,
        target_area_id,
        label_detail: format!("T4 {stage_name} pg{start_page}-{end_page} ({mode_tag})"),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_nes::test_rom::NromBuilder;

    #[test]
    fn refuses_unverified_rom_identity() {
        let other = CartridgeImage::parse(&NromBuilder::new_16k().build()).unwrap();
        for pattern in NesSmbGymCoursePattern::ALL {
            assert!(gym_plan(&other, pattern, 0, false).is_err());
        }
    }

    #[test]
    fn stream_builder_avoids_sentinel_bytes_and_encodes_page_jumps() {
        let mut b = StreamBuilder::new(0x50, 0x21);
        b.scroll_lock(0, 15); // clamped away from 0xFD
        b.pipe(3, 4, 3); // jumps 0 -> 3 via explicit SetPage
        b.push_enemy(2, 8, 11, 0x06, false); // jumps 0 -> 2 via explicit SetPage
        b.push_area_ptr(3, 14, 0x25, 0x0b);
        let (t, e) = b.encode().unwrap();
        assert_eq!(*t.last().unwrap(), 0xfd);
        assert_eq!(*e.last().unwrap(), 0xff);
        // No premature 0xFD in terrain command byte 0 positions.
        let (pairs, rem) = t[2..t.len() - 1].as_chunks::<2>();
        assert!(rem.is_empty());
        for pair in pairs {
            assert_ne!(pair[0], 0xfd);
        }
        assert!(t.len() <= SCRATCH_TERRAIN_MAX_BYTES);
        assert!(e.len() <= SCRATCH_ENEMY_MAX_BYTES);
    }

    #[test]
    fn room_geodesic_field_routes_around_overhangs_and_dividers() {
        let expect_px = |f: &RoomGeodesicField, x: f32, y: f32, grounded: bool, j: u8| -> f32 {
            match f.query(x, y, grounded, j) {
                RoomGeodesicSample::DistancePx(d) => d,
                other => {
                    panic!("expected DistancePx at ({x},{y}, g={grounded}, j={j}), got {other:?}")
                }
            }
        };

        // 1. 2-WP Switchback: floor row 11..12, wall-flush step ledge y=8 cols 10..=14,
        //    high roof y=5 cols 3..=8, target WP1 grounded at (col 5, row 4).
        let mut sw_solid = [[false; RoomGeodesicField::ROWS]; RoomGeodesicField::COLS];
        for col in &mut sw_solid {
            col[11] = true;
            col[12] = true;
        }
        for c in 10..=14 {
            sw_solid[c][8] = true;
        }
        for c in 3..=8 {
            sw_solid[c][5] = true;
        }
        // Leg 0 (WP0 at col 11, row 7): backing out from the dead-end cave under
        // the wall-flush step ledge (`col 12, row 10`) toward the `col 9` climb
        // shaft must strictly reduce geodesic distance.
        let (wx0, wy0) = tile_center_world(11, 7);
        let sw_leg0 = RoomGeodesicField::build(
            &sw_solid,
            GymWaypoint::ledge(wx0, wy0, tile_surface_world_y(8), 24.0),
            4,
        );
        let d_cave = expect_px(&sw_leg0, 12.5 * 16.0, 32.0 + 10.5 * 16.0, true, 4);
        let d_shaft = expect_px(&sw_leg0, 9.5 * 16.0, 32.0 + 10.5 * 16.0, true, 4);
        let d_ledge0 = expect_px(&sw_leg0, 10.5 * 16.0, 32.0 + 7.5 * 16.0, true, 4);
        assert!(
            d_cave > d_shaft && d_shaft > d_ledge0,
            "wall-flush Switchback Leg 0 must guide Mario out of dead-end cave: cave={d_cave}, shaft={d_shaft}, ledge={d_ledge0}"
        );
        let (gx, gy) = tile_center_world(5, 4);
        let sw_wp = GymWaypoint::ledge(gx, gy, tile_surface_world_y(5), 18.0);
        let sw = RoomGeodesicField::build(&sw_solid, sw_wp, 4);

        let d_under_roof = expect_px(&sw, 5.5 * 16.0, 32.0 + 10.5 * 16.0, true, 4);
        let d_step_approach = expect_px(&sw, 9.5 * 16.0, 32.0 + 10.5 * 16.0, true, 4);
        let d_on_step = expect_px(&sw, 10.5 * 16.0, 32.0 + 7.5 * 16.0, true, 4);
        let d_on_roof = expect_px(&sw, 7.5 * 16.0, 32.0 + 4.5 * 16.0, true, 4);
        // Walking AWAY from under the roof toward the step strictly reduces geodesic distance!
        assert!(
            d_under_roof > d_step_approach && d_step_approach > d_on_step && d_on_step > d_on_roof,
            "Switchback geodesic must decrease along detour: under={d_under_roof}, approach={d_step_approach}, step={d_on_step}, roof={d_on_roof}"
        );
        // Sub-tile boundary continuity along floor walk `(5,10) -> (6,10) -> (7,10)`.
        let d_before_edge = expect_px(&sw, 6.0 * 16.0 - 0.05, 32.0 + 10.5 * 16.0, true, 4);
        let d_after_edge = expect_px(&sw, 6.0 * 16.0 + 0.05, 32.0 + 10.5 * 16.0, true, 4);
        assert!(
            (d_before_edge - d_after_edge).abs() < 0.25,
            "tile-boundary discontinuity: {d_before_edge} vs {d_after_edge}"
        );

        // 2. 3-WP Dual-Wing with divider (both L->R and exact mirrored R->L):
        //    bridge y=8 cols 5..=9, divider col 7 rows 9..=10, wings y=6 cols 0..=2 & 12..=14.
        let mut dw_solid = [[false; RoomGeodesicField::ROWS]; RoomGeodesicField::COLS];
        for col in &mut dw_solid {
            col[11] = true;
            col[12] = true;
        }
        for c in 5..=9 {
            dw_solid[c][8] = true;
        }
        dw_solid[7][9] = true;
        dw_solid[7][10] = true;
        for c in [0, 1, 2, 12, 13, 14] {
            dw_solid[c][6] = true;
        }
        let (dx_l, dy_l) = tile_center_world(13, 5);
        let (dx_r, dy_r) = tile_center_world(1, 5);
        let dw = RoomGeodesicField::build(
            &dw_solid,
            GymWaypoint::ledge(dx_l, dy_l, tile_surface_world_y(6), 24.0),
            4,
        );
        let dw_mirrored = RoomGeodesicField::build(
            &dw_solid,
            GymWaypoint::ledge(dx_r, dy_r, tile_surface_world_y(6), 24.0),
            4,
        );

        let d_spawn = expect_px(&dw, 2.0 * 16.0, 32.0 + 10.5 * 16.0, true, 4);
        let d_trapped_under = expect_px(&dw, 6.5 * 16.0, 32.0 + 10.5 * 16.0, true, 4);
        let d_bridge_foot = expect_px(&dw, 4.5 * 16.0, 32.0 + 10.5 * 16.0, true, 4);
        let d_on_bridge = expect_px(&dw, 7.5 * 16.0, 32.0 + 7.5 * 16.0, true, 4);
        let d_under_far_wing = expect_px(&dw, 13.5 * 16.0, 32.0 + 10.5 * 16.0, true, 4);
        // Walking under the bridge into the divider is WORSE than backing out to climb the bridge!
        assert!(
            d_trapped_under > d_bridge_foot && d_bridge_foot > d_on_bridge,
            "Dual-Wing divider trap must be worse than climbing bridge: trapped={d_trapped_under}, foot={d_bridge_foot}, bridge={d_on_bridge}"
        );
        assert!(
            d_spawn > d_on_bridge,
            "climbing onto center bridge must beat spawn ({d_spawn} vs {d_on_bridge})"
        );
        // Standing under the far wing cannot cheat 5 tiles vertically (`max_climb = 4`):
        // it must route back onto the bridge (`d_under_far_wing > d_on_bridge`)!
        assert!(
            d_under_far_wing > d_on_bridge,
            "floor under far wing must route via bridge: under_far={d_under_far_wing} vs bridge={d_on_bridge}"
        );

        // B2 regression: exact L<->R mirror symmetry across EVERY coordinate,
        // including exact airborne bridge-edge boundaries (`x=80` vs `x=160`, `y=145`, `j=1`).
        for &y in &[120.0_f32, 145.0, 152.0, 180.0, 200.0] {
            for &j in &[0_u8, 1, 2, 4] {
                for &grounded in &[false, true] {
                    for xi in 0..=480_u32 {
                        let x = xi as f32 * 0.5;
                        let mx = 240.0 - x;
                        let a = dw.query(x, y, grounded, j);
                        let b = dw_mirrored.query(mx, y, grounded, j);
                        match (a, b) {
                            (
                                RoomGeodesicSample::DistancePx(da),
                                RoomGeodesicSample::DistancePx(db),
                            ) => assert!(
                                (da - db).abs() < 1e-3,
                                "B2 mirror asymmetry at x={x} vs {mx}, y={y}, g={grounded}, j={j}: {da} vs {db}"
                            ),
                            _ => assert_eq!(
                                a, b,
                                "B2 sample-kind asymmetry at x={x} vs {mx}, y={y}, g={grounded}, j={j}"
                            ),
                        }
                    }
                }
            }
        }

        // 3. T0 Wide Pit (`cols 4..=10` open): verify B1 pit-abyss freeze & N1
        //    vertical boundary continuity while descending (`j == 0`)!
        let mut pit_solid = [[false; RoomGeodesicField::ROWS]; RoomGeodesicField::COLS];
        for c in 0..RoomGeodesicField::COLS {
            if !(4..=10).contains(&c) {
                pit_solid[c][11] = true;
                pit_solid[c][12] = true;
            }
        }
        let (ptx, pty) = tile_center_world(13, 10);
        let pit_field = RoomGeodesicField::build(&pit_solid, GymWaypoint::point(ptx, pty), 5);
        // B1: dropping below floor lip (`foot_center_screen_y >= 204`) returns InPitAbyss.
        for &y in &[204.0_f32, 207.0, 208.0, 223.0, 238.0] {
            assert_eq!(
                pit_field.query(90.0, y, false, 0),
                RoomGeodesicSample::InPitAbyss,
                "B1: foot_center_y={y} must report InPitAbyss"
            );
        }
        // N1: descending (`j == 0`) across `y = 127.95 -> 128.05 -> 136.0` at `x = 152`
        // must remain continuous (no 8 px jump) and strictly decrease toward the floor!
        let y_above = expect_px(&pit_field, 152.0, 127.95, false, 0);
        let y_below = expect_px(&pit_field, 152.0, 128.05, false, 0);
        let y_lower = expect_px(&pit_field, 152.0, 136.0, false, 0);
        assert!(
            (y_above - y_below).abs() < 0.25,
            "N1: vertical discontinuity at y=128 while falling (j=0): {y_above} vs {y_below}"
        );
        assert!(
            y_above > y_below && y_below > y_lower + 4.0,
            "N1: falling toward landing bank must decrease smoothly ({y_above} -> {y_below} -> {y_lower})"
        );

        // 4. T0 Tall Sprint Pipe (`h = 5`, rows 6..=10 solid at cols 6..=7) with `max_climb = 5`:
        //    spawn (1, 10) must be cleanly reachable over the pipe to (13, 10).
        let mut pipe_solid = [[false; RoomGeodesicField::ROWS]; RoomGeodesicField::COLS];
        for col in &mut pipe_solid {
            col[11] = true;
            col[12] = true;
        }
        for c in 6..=7 {
            for r in 6..=10 {
                pipe_solid[c][r] = true;
            }
        }
        let (px, py) = tile_center_world(13, 10);
        let pipe_wp = GymWaypoint::point(px, py);
        let pf = RoomGeodesicField::build(&pipe_solid, pipe_wp, 5);
        let d_start = expect_px(&pf, 1.5 * 16.0, 32.0 + 10.5 * 16.0, true, 5);
        let d_pipe_top = expect_px(&pf, 6.5 * 16.0, 32.0 + 5.5 * 16.0, true, 5);
        assert!(
            d_start > d_pipe_top,
            "climbing onto h=5 pipe top must make geodesic progress ({d_start} -> {d_pipe_top})"
        );

        // N2 regression: T0 (`GymBasics`) partial progress chart normalizes by 1.0 leg
        // (half-completed visit `progress=500` -> `50%`, not `25%`), and T1 review of T0
        // uses T0's 1.0 leg scale too!
        {
            use crate::remote::catalog::{
                continuous_progress_percent_from_terms, continuous_review_progress_percent,
            };
            use engine_common::{CoursePattern, CreatureTask};
            let t0_pct = continuous_progress_percent_from_terms(
                CreatureTask::NesSmbGym,
                1,
                Some(0),
                &[CoursePattern::NesSmbGym(NesSmbGymCoursePattern::GymBasics)],
                true,
                [0.0, 0.0, 1.0, 0.0, 500.0, 60.0],
                0.95,
            );
            assert!(
                (t0_pct - 50.0).abs() < 0.1,
                "N2: half-completed T0 Basics visit must chart at 50%, got {t0_pct:.2}%"
            );
            let t1_review_pct = continuous_review_progress_percent(
                CreatureTask::NesSmbGym,
                1,
                1,
                [0.0, 0.0, 1.0, 0.0, 500.0, 60.0],
                0.95,
            )
            .expect("T1 review progress");
            assert!(
                (t1_review_pct - 50.0).abs() < 0.1,
                "N2: T1 review of half-completed T0 Basics visit must chart at 50%, got {t1_review_pct:.2}%"
            );
        }
    }

    #[test]
    fn subtype_buckets_cover_every_tier() {
        let basics_buckets: Vec<usize> = (0..4)
            .map(|s| gym_subtype_bucket(NesSmbGymCoursePattern::GymBasics, s))
            .collect();
        assert_eq!(basics_buckets, vec![0, 1, 2, 3]);
        let room_buckets: Vec<usize> = (0..4)
            .map(|s| gym_subtype_bucket(NesSmbGymCoursePattern::GymRooms, s))
            .collect();
        assert_eq!(room_buckets, vec![0, 1, 2, 3]);
        assert_eq!(gym_subtype_bucket(NesSmbGymCoursePattern::GymScroll, 0), 0);
        let combo_buckets: Vec<usize> = (0..4)
            .map(|s| gym_subtype_bucket(NesSmbGymCoursePattern::GymCombos, s))
            .collect();
        assert_eq!(combo_buckets, vec![0, 1, 2, 3]);
        let real_buckets: Vec<usize> = (0..64)
            .map(|s| gym_subtype_bucket(NesSmbGymCoursePattern::GymRealSlices, s))
            .collect();
        assert!(
            real_buckets.contains(&0) && real_buckets.contains(&1),
            "T4 must produce both waypoint and real-ending slices"
        );

        // N3 regression: mixed 5-tier sampling must keep T4's ~30% native ending
        // rate unbiased regardless of which slot index `GymRealSlices` occupies.
        use crate::creature_task::qualification_cases;
        use engine_common::{CoursePattern, CreatureTask};
        let base_mix = [
            CoursePattern::NesSmbGym(NesSmbGymCoursePattern::GymBasics),
            CoursePattern::NesSmbGym(NesSmbGymCoursePattern::GymRooms),
            CoursePattern::NesSmbGym(NesSmbGymCoursePattern::GymScroll),
            CoursePattern::NesSmbGym(NesSmbGymCoursePattern::GymCombos),
            CoursePattern::NesSmbGym(NesSmbGymCoursePattern::GymRealSlices),
        ];
        for rot in 0..5_usize {
            let mut mix = base_mix;
            mix.rotate_left(rot);
            let mut total = 0_usize;
            let mut endings = 0_usize;
            for seed in 1..=500_u64 {
                for [a, _] in qualification_cases(CreatureTask::NesSmbGym, seed, 8, &mix) {
                    if a.pattern()
                        == CoursePattern::NesSmbGym(NesSmbGymCoursePattern::GymRealSlices)
                    {
                        total += 1;
                        if gym_t4_include_ending(a.seed()) {
                            endings += 1;
                        }
                    }
                }
            }
            let rate = endings as f64 / total.max(1) as f64;
            assert!(
                (0.25..=0.35).contains(&rate),
                "N3: rotation {rot} biased T4 native ending rate to {:.1}% ({endings}/{total})",
                rate * 100.0
            );
        }
    }

    #[test]
    fn gym_task_contract_and_batch_balancing_match_smb_binding() {
        use crate::creature_task::{
            self, CreatureCase, binding_for_task, is_single_stage_nes_pattern, training_cases,
        };
        use crate::trainer::{GenerationBehavior, TrainerConfig};
        use engine_common::{CoursePattern, CreatureTask};

        assert_eq!(
            binding_for_task(CreatureTask::NesSmbGym),
            binding_for_task(CreatureTask::NesSmb)
        );
        assert_eq!(CreatureTask::NesSmbGym.tier_count(), 5);
        assert_eq!(
            CreatureTask::parse_slug("nes-smb-gym"),
            Some(CreatureTask::NesSmbGym)
        );
        assert_eq!(
            CreatureTask::parse_slug("smb-gym"),
            Some(CreatureTask::NesSmbGym)
        );

        let cfg = TrainerConfig::nes_smb_gym(None);
        cfg.validate().unwrap();
        for pattern in NesSmbGymCoursePattern::ALL {
            let cp = CoursePattern::NesSmbGym(pattern);
            assert!(!is_single_stage_nes_pattern(cp));
            assert_eq!(CoursePattern::parse_slug(cp.slug()), Some(cp));
            assert_eq!(serde_json::to_value(cp).unwrap(), cp.slug());
        }

        // T0 (`GymBasics`) and T1 (`GymRooms`) 6-pair batches cover all 4 archetypes
        // on every generation!
        for generation in 1..=6_u64 {
            let t0 = training_cases(
                CreatureTask::NesSmbGym,
                7,
                generation,
                &[CoursePattern::NesSmbGym(NesSmbGymCoursePattern::GymBasics)],
                6,
            )
            .unwrap();
            let mut b_archs = [0usize; 4];
            for pair in &t0 {
                b_archs[usize::from(gym_t0_basics_archetype(pair[0].seed()))] += 1;
            }
            assert!(
                b_archs.iter().all(|&c| (1..=2).contains(&c)),
                "gen {generation}: T0 6-pair batch must cover all 4 sprint-basic archetypes (got {b_archs:?})"
            );

            let t1 = training_cases(
                CreatureTask::NesSmbGym,
                7,
                generation,
                &[CoursePattern::NesSmbGym(NesSmbGymCoursePattern::GymRooms)],
                6,
            )
            .unwrap();
            let mut r_archs = [0usize; 4];
            for pair in &t1 {
                r_archs[usize::from(gym_t1_room_archetype(pair[0].seed()))] += 1;
            }
            assert!(
                r_archs.iter().all(|&c| (1..=2).contains(&c)),
                "gen {generation}: T1 6-pair batch must cover all 4 room archetypes (got {r_archs:?})"
            );
            // Replay JSON roundtrip stays lossless.
            let raw = serde_json::to_vec(&t0[0][0]).unwrap();
            assert_eq!(
                serde_json::from_slice::<CreatureCase>(&raw).unwrap(),
                t0[0][0]
            );
        }

        // T3 (`GymCombos`) training batch of 4 pairs covers all 4 combo motifs, and
        // singleton T3 review phases across 8 generations visit BOTH motif-3 subvariants.
        let t3 = training_cases(
            CreatureTask::NesSmbGym,
            7,
            1,
            &[CoursePattern::NesSmbGym(NesSmbGymCoursePattern::GymCombos)],
            4,
        )
        .unwrap();
        let mut motifs = [0usize; 4];
        for pair in &t3 {
            motifs[usize::from(gym_t3_motif(pair[0].seed()).0)] += 1;
        }
        assert_eq!(motifs, [1, 1, 1, 1]);

        let mut saw_tight = false;
        let mut saw_overhang = false;
        for generation in 0..8_u64 {
            let singleton = training_cases(
                CreatureTask::NesSmbGym,
                7,
                generation,
                &[CoursePattern::NesSmbGym(NesSmbGymCoursePattern::GymCombos)],
                1,
            )
            .unwrap();
            let (m, overhang) = gym_t3_motif(singleton[0][0].seed());
            if m == 3 {
                if overhang {
                    saw_overhang = true;
                } else {
                    saw_tight = true;
                }
            }
        }
        assert!(
            saw_tight && saw_overhang,
            "singleton T3 batches must rotate across both tight-combo and overhang motif-3 variants"
        );

        // N5: Unsupported ROM must fail fast BEFORE creating any Gym run directory or manifest.
        {
            use crate::trainer::Trainer;
            use std::time::{SystemTime, UNIX_EPOCH};
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let tmp = std::env::temp_dir().join(format!("spacewars-smb-gym-badrom-{stamp}"));
            std::fs::create_dir_all(&tmp).unwrap();
            let bad_rom_path = tmp.join("fake.nes");
            std::fs::write(&bad_rom_path, NromBuilder::new_16k().build()).unwrap();
            let run_dir = tmp.join("run");
            let err = Trainer::new(
                TrainerConfig::nes_smb_gym(Some(bad_rom_path)),
                run_dir.clone(),
            )
            .err()
            .expect("synthetic NROM must be rejected for NesSmbGym");
            assert!(err.contains("verified NTSC Super Mario Bros. ROM"), "{err}");
            assert!(
                !run_dir.join("manifest.json").exists(),
                "rejected Gym ROM must not write a checkpoint manifest"
            );
            let _ = std::fs::remove_dir_all(&tmp);
        }

        // N6: Left-movement threshold matches SMB1's applied D-pad Left (`< -250`).
        assert!(!creature_task::is_left_move_active(
            CreatureTask::NesSmbGym,
            -200
        ));
        assert!(!creature_task::is_left_move_active(
            CreatureTask::NesSmbGym,
            -250
        ));
        assert!(creature_task::is_left_move_active(
            CreatureTask::NesSmbGym,
            -251
        ));
        assert!(creature_task::is_left_move_active(
            CreatureTask::ClockDuck,
            -100
        ));

        // Jump-efficiency & left-move telemetry keys appear on both SMB tasks without duck leakage.
        let sample = GenerationBehavior {
            left_move_fraction: 0.22,
            jumps_per_visit: 5.5,
            jumps_per_clear: 3.0,
            ..Default::default()
        };
        let gym_b = creature_task::labeled_behavior(CreatureTask::NesSmbGym, sample);
        assert_eq!(gym_b.get("jumps_per_visit"), Some(&5.5));
        assert_eq!(gym_b.get("jumps_per_clear"), Some(&3.0));
        assert_eq!(gym_b.get("left_move_fraction"), Some(&0.22));
        assert!(!gym_b.contains_key("ledge_fraction"));
        assert!(!gym_b.contains_key("wall_jumps_per_visit"));
    }

    #[test]
    #[ignore = "requires user-supplied NTSC SMB1 ROM in roms/ or SPACEWARS_NES_SMB_ROM"]
    fn real_rom_t0_sprint_basics_require_run_and_clear_both_ways() {
        use crate::creature_task::EpisodeDriver;
        use crate::nes_training::{NesEpisode, NesSmbGymCase, smb};
        use engine_common::{ClockDuckOutcome, brain_controls::CreatureControls};
        use engine_nes::VideoOutput;

        let rom = smb::resolve_rom().expect("SMB1 ROM required");

        // 1. All 4 T0 (`GymBasics`) archetypes across seeds 0..16, BOTH directions:
        //    - headless/video bit-exact parity (seeds 0..4), mirrored spawn x=16 <-> 208, cam_x=0
        //    - constant-right bunny-hop NEVER clears any R->L room
        //    - Scripted Mario clears EVERY SINGLE T0 seed in BOTH directions (32/32 exits)!
        for seed in 0..16_u64 {
            for entrance_right in [false, true] {
                let case =
                    NesSmbGymCase::seeded(seed, NesSmbGymCoursePattern::GymBasics, entrance_right);
                let mut scripted = NesEpisode::new_smb_gym_with_rom(
                    case,
                    EpisodeDriver::Scripted,
                    VideoOutput::Disabled,
                    Arc::clone(&rom),
                )
                .unwrap_or_else(|e| panic!("T0 seed {seed} right={entrance_right} boot: {e}"));
                if seed < 4 {
                    let video = NesEpisode::new_smb_gym_with_rom(
                        case,
                        EpisodeDriver::External,
                        VideoOutput::Enabled,
                        Arc::clone(&rom),
                    )
                    .unwrap();
                    assert_eq!(
                        scripted.machine().state_hash(),
                        video.machine().state_hash(),
                        "headless vs video mismatch on T0 Basics seed {seed} right={entrance_right}"
                    );
                }

                let ram = scripted.machine().bus().ram();
                let start_x = smb::SmbAdapter::mario_world_x(ram);
                let expected_x = if entrance_right { 208 } else { 16 };
                assert!(
                    start_x.abs_diff(expected_x) <= 2,
                    "T0 seed {seed} right={entrance_right}: expected spawn x~{expected_x}, got {start_x}"
                );
                let cam_x = (u16::from(ram[0x071a]) << 8) | u16::from(ram[0x071c]);
                assert_eq!(cam_x, 0, "T0 Basics should stay scroll-locked at cam_x=0");

                for _ in 0..case.visit_ticks() {
                    let p = scripted.step_headless(CreatureControls::default());
                    if p.outcome.is_some() {
                        break;
                    }
                }
                assert_eq!(
                    scripted.progress().outcome,
                    Some(ClockDuckOutcome::Exited),
                    "Scripted Mario failed T0 Basics seed {seed} (arch {}) right={entrance_right}: {:?}",
                    gym_t0_basics_archetype(seed),
                    scripted.progress()
                );

                // Constant-right bunny-hop must never exit R->L.
                if seed < 4 && entrance_right {
                    let mut bunny = NesEpisode::new_smb_gym_with_rom(
                        case,
                        EpisodeDriver::External,
                        VideoOutput::Disabled,
                        Arc::clone(&rom),
                    )
                    .unwrap();
                    for t in 0..480_u64 {
                        let p = bunny.step_headless(CreatureControls {
                            move_milli: 1000,
                            jump: (t % 20) < 10,
                            run: true,
                            dive: false,
                        });
                        if p.outcome.is_some() {
                            break;
                        }
                    }
                    assert_ne!(
                        bunny.progress().outcome,
                        Some(ClockDuckOutcome::Exited),
                        "constant-right bunny-hop must NOT clear T0 R->L seed {seed}"
                    );
                }
            }
        }

        // 2. Real-emulator physics proof: walking (`run = false`) CANNOT clear
        //    Wide Sprint Pit (arch 1, seed 1) OR Tall Sprint Pipe h=5 (arch 3, seed 3)
        //    at ANY takeoff frame `0..=55` in EITHER direction (`L->R` or `R->L`)!
        for seed in [1_u64, 3_u64] {
            for entrance_right in [false, true] {
                let dir = if entrance_right { -1000_i16 } else { 1000_i16 };
                let case =
                    NesSmbGymCase::seeded(seed, NesSmbGymCoursePattern::GymBasics, entrance_right);
                for takeoff in 0..=55_u64 {
                    let mut ep = NesEpisode::new_smb_gym_with_rom(
                        case,
                        EpisodeDriver::External,
                        VideoOutput::Disabled,
                        Arc::clone(&rom),
                    )
                    .unwrap();
                    for t in 0..160_u64 {
                        let p = ep.step_headless(CreatureControls {
                            move_milli: dir,
                            jump: t >= takeoff && t < takeoff + 40,
                            run: false,
                            dive: false,
                        });
                        if p.outcome.is_some() {
                            break;
                        }
                    }
                    assert_ne!(
                        ep.progress().outcome,
                        Some(ClockDuckOutcome::Exited),
                        "Walk-only (run=false) unexpectedly cleared T0 sprint seed {seed} right={entrance_right} at takeoff={takeoff}!"
                    );
                }
            }
        }

        // 3. B1 real-ROM regression: running straight into the Wide Sprint Pit
        //    (seed 1, BOTH entrances) without jumping must freeze progress once
        //    Mario's feet drop below the floor lip (never earning an extra
        //    falling segment milestone!).
        for entrance_right in [false, true] {
            let dir = if entrance_right { -1000_i16 } else { 1000_i16 };
            let case = NesSmbGymCase::seeded(1, NesSmbGymCoursePattern::GymBasics, entrance_right);
            let mut ep = NesEpisode::new_smb_gym_with_rom(
                case,
                EpisodeDriver::External,
                VideoOutput::Disabled,
                Arc::clone(&rom),
            )
            .unwrap();
            let mut frozen_at_abyss: Option<(u32, u32)> = None;
            for _ in 0..140_u64 {
                let p = ep.step_headless(CreatureControls {
                    move_milli: dir,
                    jump: false,
                    run: true,
                    dive: false,
                });
                let ram = ep.machine().bus().ram();
                let top_y = (i32::from(ram[0x00b5] as i8) - 1) * 256 + i32::from(ram[0x00ce]);
                let foot_center_y = top_y + 24;
                if foot_center_y >= 204 {
                    if let Some((saved_cleared, saved_milli)) = frozen_at_abyss {
                        assert_eq!(
                            (p.cleared, p.crossing_milli),
                            (saved_cleared, saved_milli),
                            "B1: falling in pit (right={entrance_right}, foot_center_y={foot_center_y}) gained progress ({saved_cleared}/{saved_milli} -> {}/{})",
                            p.cleared,
                            p.crossing_milli
                        );
                    } else {
                        frozen_at_abyss = Some((p.cleared, p.crossing_milli));
                    }
                }
                if p.outcome.is_some() {
                    break;
                }
            }
            assert_eq!(
                ep.progress().outcome,
                Some(ClockDuckOutcome::Fell),
                "B1: running straight into wide pit must fall (right={entrance_right})"
            );
            assert!(
                frozen_at_abyss.is_some(),
                "B1: expected to observe foot_center_y >= 204 before death"
            );
            assert!(
                ep.progress().cleared <= 1,
                "B1: running straight into wide pit without jumping must not earn >= 2 segments (got {})",
                ep.progress().cleared
            );
        }
    }

    #[test]
    #[ignore = "requires user-supplied NTSC SMB1 ROM in roms/ or SPACEWARS_NES_SMB_ROM"]
    fn real_rom_t1_bidirectional_and_multi_waypoint_rooms_behave_honestly() {
        use crate::creature_task::EpisodeDriver;
        use crate::nes_training::{NesEpisode, NesSmbGymCase, smb};
        use engine_common::{ClockDuckOutcome, brain_controls::CreatureControls};
        use engine_nes::VideoOutput;
        use spacewars_ai::c3::CreatureObservation;

        let rom = smb::resolve_rom().expect("SMB1 ROM required");

        // Seeds 0, 1, 2, 3 select all 4 T1 (`GymRooms`) archetypes:
        // 0 = Low-Ceiling Pit, 1 = 2-WP Switchback, 2 = 3-WP Arena A (Zig-Zag),
        // 3 = 3-WP Arena B (Dual-Wing).
        for seed in [0_u64, 1, 2, 3] {
            for entrance_right in [false, true] {
                let case =
                    NesSmbGymCase::seeded(seed, NesSmbGymCoursePattern::GymRooms, entrance_right);
                let mut headless = NesEpisode::new_smb_gym_with_rom(
                    case,
                    EpisodeDriver::External,
                    VideoOutput::Disabled,
                    Arc::clone(&rom),
                )
                .unwrap_or_else(|e| panic!("seed {seed} right={entrance_right} failed boot: {e}"));
                let video = NesEpisode::new_smb_gym_with_rom(
                    case,
                    EpisodeDriver::External,
                    VideoOutput::Enabled,
                    Arc::clone(&rom),
                )
                .unwrap();
                assert_eq!(
                    headless.machine().state_hash(),
                    video.machine().state_hash(),
                    "headless vs video mismatch on T1 seed {seed} right={entrance_right}"
                );

                // Verify Mario starts alive, grounded, at the mirrored spawn X, camera locked at 0.
                let ram = headless.machine().bus().ram();
                assert!(smb::SmbAdapter::is_ram_gameplay_active(ram));
                assert!(!smb::SmbAdapter::is_ram_dying(ram));
                let start_x = smb::SmbAdapter::mario_world_x(ram);
                let expected_x = if entrance_right { 200 } else { 24 };
                assert!(
                    start_x.abs_diff(expected_x) <= 2,
                    "seed {seed} right={entrance_right}: expected spawn x~{expected_x}, got {start_x}"
                );
                let cam_x = (u16::from(ram[0x071a]) << 8) | u16::from(ram[0x071c]);
                assert_eq!(
                    cam_x, 0,
                    "1-screen room should stay scroll-locked at cam_x=0"
                );
                if seed == 1 {
                    // 2-WP Switchback `y = 8` step ledge must be wall-flush
                    // (`cols 10..=14` on L->R, `cols 0..=4` on R->L) with no open
                    // far-wall chimney bypass.
                    let expected_cols = if entrance_right { 0..=4 } else { 10..=14 };
                    for col in expected_cols {
                        assert_eq!(
                            smb::classify_metatile(ram[0x0500 + 8 * 16 + col]),
                            smb::SmbTileKind::Solid,
                            "2-WP Switchback step ledge must seal col {col} at row 8 (right={entrance_right})"
                        );
                    }
                }

                // Stepping left on a right-side spawn genuinely moves Mario left!
                if entrance_right {
                    let left_ctrl = CreatureControls {
                        move_milli: -1000,
                        jump: false,
                        run: true,
                        dive: false,
                    };
                    for _ in 0..20 {
                        headless.step_headless(left_ctrl);
                    }
                    let moved_x = smb::SmbAdapter::mario_world_x(headless.machine().bus().ram());
                    assert!(
                        moved_x + 12 < start_x,
                        "seed {seed} R->L: Mario did not walk left ({start_x} -> {moved_x})"
                    );
                }

                // Pure run-right + bunny-hop CANNOT clear ANY R->L room OR ANY multi-WP L->R room!
                if entrance_right || matches!(seed, 1 | 2 | 3) {
                    let mut bunny = NesEpisode::new_smb_gym_with_rom(
                        case,
                        EpisodeDriver::External,
                        VideoOutput::Disabled,
                        Arc::clone(&rom),
                    )
                    .unwrap();
                    for t in 0..600_u64 {
                        let p = bunny.step_headless(CreatureControls {
                            move_milli: 1000,
                            jump: (t % 20) < 10,
                            run: true,
                            dive: false,
                        });
                        if p.outcome.is_some() {
                            break;
                        }
                    }
                    assert_ne!(
                        bunny.progress().outcome,
                        Some(ClockDuckOutcome::Exited),
                        "pure run-right bunny-hop must NOT clear T1 seed {seed} right={entrance_right}"
                    );
                    if entrance_right {
                        assert_eq!(
                            bunny.progress().crossings,
                            0,
                            "constant-right must score 0 crossings on T1 R->L seed {seed}"
                        );
                    }
                }

                // Scripted Mario clears Low-Ceiling Pit on BOTH sides, and triggers
                // live mid-episode goal sign flips on 2-WP Switchback & 3-WP Arenas!
                {
                    let mut scripted = NesEpisode::new_smb_gym_with_rom(
                        case,
                        EpisodeDriver::Scripted,
                        VideoOutput::Disabled,
                        Arc::clone(&rom),
                    )
                    .unwrap();
                    let mut obs = CreatureObservation::default();
                    scripted.observation_into(&mut obs).unwrap();
                    let initial_goal_dx = obs.self_goal[0];
                    let expected_sign = if entrance_right { -1.0_f32 } else { 1.0_f32 };
                    assert!(
                        initial_goal_dx * expected_sign > 0.1,
                        "seed {seed} right={entrance_right}: Leg 0 goal_dx={initial_goal_dx} wrong direction"
                    );

                    let mut flipped_after_leg0 = false;
                    let mut flipped_after_leg1 = false;
                    let mut saw_gap_reached = false;
                    let mut prev_crossings = 0_u32;
                    for _ in 0..case.visit_ticks() {
                        let p = scripted.step_headless(CreatureControls::default());
                        assert_eq!(
                            p.crossing_cleared, 0,
                            "bidirectional room seed {seed} right={entrance_right} must not emit synthetic sub-leg gaps (progress={p:?})"
                        );
                        if saw_gap_reached {
                            assert!(
                                p.gap_reached,
                                "bidirectional liveness gap_reached must stay monotonic on seed {seed} right={entrance_right} (progress={p:?})"
                            );
                        }
                        if p.gap_reached {
                            saw_gap_reached = true;
                        }
                        if p.crossings > prev_crossings && p.outcome.is_none() {
                            scripted.observation_into(&mut obs).unwrap();
                            if p.crossings == 1 && obs.self_goal[0] * (-expected_sign) > 0.1 {
                                flipped_after_leg0 = true;
                            }
                            if p.crossings == 2 && obs.self_goal[0] * expected_sign > 0.1 {
                                flipped_after_leg1 = true;
                            }
                            prev_crossings = p.crossings;
                        }
                        if p.outcome.is_some() {
                            break;
                        }
                    }
                    assert!(
                        saw_gap_reached,
                        "expected scripted Mario to cross off-spawn liveness threshold on seed {seed} right={entrance_right}"
                    );

                    match seed {
                        0 => {
                            assert_eq!(
                                scripted.progress().outcome,
                                Some(ClockDuckOutcome::Exited),
                                "scripted Mario failed T1 Low-Ceiling Pit seed {seed} right={entrance_right} (progress={:?})",
                                scripted.progress()
                            );
                        }
                        1 => {
                            // B4 regression: bonking the underside of the `y = 8` ledge
                            // (without landing grounded on top) must NOT complete Leg 0 (`crossings >= 1`).
                            let dir = if entrance_right { -1000_i16 } else { 1000_i16 };
                            let mut bonk_ep = NesEpisode::new_smb_gym_with_rom(
                                case,
                                EpisodeDriver::External,
                                VideoOutput::Disabled,
                                Arc::clone(&rom),
                            )
                            .unwrap();
                            for t in 0..95_u64 {
                                let jump = (64..=74).contains(&t);
                                let p = bonk_ep.step_headless(CreatureControls {
                                    move_milli: if t < 75 { dir } else { -dir },
                                    jump,
                                    run: true,
                                    dive: false,
                                });
                                if p.outcome.is_some() {
                                    break;
                                }
                            }
                            assert_eq!(
                                bonk_ep.progress().crossings,
                                0,
                                "B4: bonking underside of switchback ledge falsely credited Leg 0 (seed {seed} right={entrance_right}, progress={:?})",
                                bonk_ep.progress()
                            );
                            assert_eq!(
                                scripted.progress().outcome,
                                Some(ClockDuckOutcome::Exited),
                                "T1 wall-flush 2-WP Switchback seed {seed} right={entrance_right} failed scripted exit (progress={:?})",
                                scripted.progress()
                            );
                            assert!(
                                flipped_after_leg0,
                                "T1 2-WP Switchback seed {seed} right={entrance_right}: goal_dx did not flip sign upon capturing Leg 0"
                            );
                        }
                        2 | 3 => {
                            // Verify stacked-platform upper-surface isolation on Arena A (`seed 2`):
                            // WP 0 (`y=8`) and WP 2 (`y=3`) share columns yet have disjoint surface bands!
                            if seed == 2 {
                                let plan = gym_plan(
                                    &rom,
                                    NesSmbGymCoursePattern::GymRooms,
                                    seed,
                                    entrance_right,
                                )
                                .unwrap();
                                let wp0 = plan.goal.active_waypoint(0).unwrap();
                                let wp2 = plan.goal.active_waypoint(2).unwrap();
                                assert!(
                                    (wp2.require_grounded_y.unwrap()
                                        - wp0.require_grounded_y.unwrap())
                                    .abs()
                                        >= 64.0,
                                    "Arena A WP 0 and WP 2 must occupy disjoint vertical surface bands"
                                );
                            }
                            assert!(
                                scripted.progress().crossings >= 1,
                                "T1 3-WP Arena seed {seed} right={entrance_right} failed to capture Leg 0 (progress={:?})",
                                scripted.progress()
                            );
                            assert!(
                                flipped_after_leg0,
                                "T1 3-WP Arena seed {seed} right={entrance_right}: goal_dx did not flip sign after Leg 0"
                            );
                            if scripted.progress().crossings >= 2 {
                                assert!(
                                    flipped_after_leg1,
                                    "T1 3-WP Arena seed {seed} right={entrance_right}: goal_dx did not flip back after Leg 1"
                                );
                            }
                        }
                        _ => unreachable!(),
                    }
                }
            }
        }
    }

    #[test]
    #[ignore = "requires user-supplied NTSC SMB1 ROM in roms/ or SPACEWARS_NES_SMB_ROM"]
    fn real_rom_t1_scrolling_and_t2_all_motifs_boot_and_step_cleanly() {
        use crate::creature_task::EpisodeDriver;
        use crate::nes_training::{NesEpisode, NesSmbGymCase, smb};
        use engine_common::brain_controls::CreatureControls;
        use engine_nes::VideoOutput;
        use spacewars_ai::c3::CreatureObservation;

        let rom = smb::resolve_rom().expect("SMB1 ROM required");

        // T1 scrolling runs + all 4 T2 motifs (including 3a scrolling & 3b 2-WP overhang switchback).
        let cases = [
            NesSmbGymCase::seeded(1, NesSmbGymCoursePattern::GymScroll, false),
            NesSmbGymCase::seeded(3, NesSmbGymCoursePattern::GymScroll, true),
            NesSmbGymCase::seeded(0, NesSmbGymCoursePattern::GymCombos, false), // Underground ceiling + $1F pipe
            NesSmbGymCase::seeded(1, NesSmbGymCoursePattern::GymCombos, false), // Staircases
            NesSmbGymCase::seeded(2, NesSmbGymCoursePattern::GymCombos, false), // Islands + patrol lift
            NesSmbGymCase::seeded(3, NesSmbGymCoursePattern::GymCombos, false), // Tight combos
            NesSmbGymCase::seeded(7, NesSmbGymCoursePattern::GymCombos, false), // Overhang switchback L->R
            NesSmbGymCase::seeded(7, NesSmbGymCoursePattern::GymCombos, true), // Overhang switchback R->L
        ];

        let mut obs = CreatureObservation::default();
        for case in cases {
            let mut ep = NesEpisode::new_smb_gym_with_rom(
                case,
                EpisodeDriver::Scripted,
                VideoOutput::Disabled,
                Arc::clone(&rom),
            )
            .unwrap_or_else(|e| panic!("case {case:?} failed boot: {e}"));
            let ram = ep.machine().bus().ram();
            assert!(smb::SmbAdapter::is_ram_gameplay_active(ram));
            assert!(!smb::SmbAdapter::is_ram_dying(ram));
            ep.observation_into(&mut obs).unwrap();
            assert!(obs.self_goal.iter().all(|v| v.is_finite()));
            assert!(
                obs.geometry.cells.iter().any(|c| c[0] > 0.0),
                "case {case:?} had empty polar cells"
            );

            // Idle 20 frames on spawn runway must not die immediately.
            let mut idle = NesEpisode::new_smb_gym_with_rom(
                case,
                EpisodeDriver::External,
                VideoOutput::Disabled,
                Arc::clone(&rom),
            )
            .unwrap();
            for _ in 0..20 {
                let p = idle.step_headless(CreatureControls::default());
                assert!(
                    p.outcome.is_none(),
                    "case {case:?} died/ended within 20 idle frames ({:?})",
                    p.outcome
                );
            }

            // Step scripted for 120 frames to verify active play & no ROM lockup.
            for _ in 0..120 {
                let p = ep.step_headless(CreatureControls::default());
                if p.outcome.is_some() {
                    break;
                }
            }
            ep.observation_into(&mut obs).unwrap();
            assert!(obs.self_goal.iter().all(|v| v.is_finite()));
        }

        // Verify T1 Underground Motif 0 (`seed = 0`) actually enters the sideways `$1F`
        // exit pipe, transitions cleanly from `0x40 -> 0x25`, and clears the real flagpole!
        {
            let case = NesSmbGymCase::seeded(0, NesSmbGymCoursePattern::GymCombos, false);
            let mut ep = NesEpisode::new_smb_gym_with_rom(
                case,
                EpisodeDriver::Scripted,
                VideoOutput::Disabled,
                Arc::clone(&rom),
            )
            .unwrap();
            let mut saw_0x40 = false;
            let mut saw_0x25_exit_room = false;
            for _ in 0..case.visit_ticks() {
                let ram = ep.machine().bus().ram();
                let area_id = ((ram[0x074e] & 3) << 5) | (ram[0x074f] & 0x1f);
                if area_id == 0x40 {
                    saw_0x40 = true;
                } else if area_id == 0x25 {
                    saw_0x25_exit_room = true;
                }
                let p = ep.step_headless(CreatureControls::default());
                if p.outcome.is_some() {
                    break;
                }
            }
            assert!(saw_0x40, "T1 Motif 0 did not boot into underground 0x40");
            assert!(
                saw_0x25_exit_room,
                "T1 Motif 0 failed to transition through $1F sideways exit pipe into 0x25 (progress={:?})",
                ep.progress()
            );
            assert_eq!(
                ep.progress().outcome,
                Some(engine_common::ClockDuckOutcome::Exited),
                "T1 Motif 0 did not clear the untouched 0x25 flagpole (progress={:?})",
                ep.progress()
            );
        }

        // Verify a T1 seed with `start_big == true` actually spawns Big Mario (`$0756 == 1 && $0754 == 0`).
        {
            let big_seed = (0..256_u64)
                .find(|&s| {
                    layout_draws(NesSmbGymCoursePattern::GymCombos, s, 0)[0].is_multiple_of(5)
                })
                .expect("expected a Big Mario T1 seed");
            let case = NesSmbGymCase::seeded(big_seed, NesSmbGymCoursePattern::GymCombos, false);
            let ep = NesEpisode::new_smb_gym_with_rom(
                case,
                EpisodeDriver::External,
                VideoOutput::Disabled,
                Arc::clone(&rom),
            )
            .unwrap();
            let ram = ep.machine().bus().ram();
            assert_eq!(ram[0x0756], 1, "Big Mario should set $0756 = 1");
            assert_eq!(ram[0x0754], 0, "Big Mario should set $0754 = 0");
        }
    }

    #[test]
    fn graduation_exam_requires_paired_clear_in_every_smb_gym_category() {
        use crate::creature_task::{curriculum_graduation_cases, smb_gym_exam_category};
        use crate::trainer::graduation_exam_pair_outcomes_met;
        use engine_common::{ClockDuckOutcome, CreatureTask};

        let exited = Some(ClockDuckOutcome::Exited);
        let failed = Some(ClockDuckOutcome::TimedOut);

        // T0 (`GymBasics`, tier = 0) and T1 (`GymRooms`, tier = 1): every 8-pair exam
        // must contain 2 pairs of each of the 4 categories, and failing any single
        // category (or clearing only one half of a pair) must fail the gate.
        for tier in [0_u8, 1_u8] {
            for generation in 1..=8_u64 {
                let exam =
                    curriculum_graduation_cases(CreatureTask::NesSmbGym, 1, generation, tier, 8)
                        .unwrap();
                let mut counts = [0_usize; 4];
                for [a, _] in &exam {
                    let cat =
                        smb_gym_exam_category(*a).expect("T0/T1 exam case must have category");
                    counts[usize::from(cat)] += 1;
                }
                assert_eq!(
                    counts,
                    [2, 2, 2, 2],
                    "T{tier} gen {generation} exam must include 2 pairs of every category"
                );

                for blocked_cat in 0..4_u8 {
                    let missing_cat = exam.iter().map(|[a, _]| {
                        if smb_gym_exam_category(*a) == Some(blocked_cat) {
                            (*a, failed, failed)
                        } else {
                            (*a, exited, exited)
                        }
                    });
                    assert!(
                        !graduation_exam_pair_outcomes_met(CreatureTask::NesSmbGym, missing_cat),
                        "T{tier} gen {generation}: failing category {blocked_cat} must not pass"
                    );
                }

                // Clearing only ONE direction (`L->R` only) of category 1 must also fail.
                let half_cat1 = exam.iter().map(|[a, _]| {
                    if smb_gym_exam_category(*a) == Some(1) {
                        (*a, exited, failed)
                    } else {
                        (*a, exited, exited)
                    }
                });
                assert!(
                    !graduation_exam_pair_outcomes_met(CreatureTask::NesSmbGym, half_cat1),
                    "T{tier} gen {generation}: unpaired one-sided clear must not pass"
                );

                // Clearing 6/8 pairs with >=1 full paired clear in every category passes!
                let mut skipped_0 = false;
                let mut skipped_3 = false;
                let balanced_6_of_8 = exam.iter().map(|[a, _]| match smb_gym_exam_category(*a) {
                    Some(0) if !skipped_0 => {
                        skipped_0 = true;
                        (*a, failed, failed)
                    }
                    Some(3) if !skipped_3 => {
                        skipped_3 = true;
                        (*a, failed, failed)
                    }
                    _ => (*a, exited, exited),
                });
                assert!(
                    graduation_exam_pair_outcomes_met(CreatureTask::NesSmbGym, balanced_6_of_8),
                    "T{tier} gen {generation}: 6/8 covering all 4 categories must pass"
                );
            }
        }

        // T3 (`GymCombos`, tier = 3): every 8-pair exam must contain all 5 categories
        // (0=Underground, 1=Staircases, 2=Islands+Lift, 3=Tight Combos, 4=Overhang),
        // and failing any category (e.g. Underground or Islands+Lift) must fail!
        for generation in 1..=8_u64 {
            let exam =
                curriculum_graduation_cases(CreatureTask::NesSmbGym, 1, generation, 3, 8).unwrap();
            let mut present_mask = 0_u32;
            for [a, _] in &exam {
                let cat = smb_gym_exam_category(*a).expect("T3 exam case must have category");
                present_mask |= 1 << u32::from(cat);
            }
            assert_eq!(
                present_mask, 0b1_1111,
                "T3 gen {generation} exam must include all 5 combo categories"
            );

            for blocked_cat in 0..=4_u8 {
                let missing_one = exam.iter().map(|[a, _]| {
                    if smb_gym_exam_category(*a) == Some(blocked_cat) {
                        (*a, failed, failed)
                    } else {
                        (*a, exited, exited)
                    }
                });
                assert!(
                    !graduation_exam_pair_outcomes_met(CreatureTask::NesSmbGym, missing_one),
                    "T3 gen {generation}: failing category {blocked_cat} must not pass"
                );
            }

            // Clearing 6/8 (skipping 1 Underground + 1 Staircase while keeping the other) passes.
            let mut skipped_u = false;
            let mut skipped_s = false;
            let balanced_t3 = exam.iter().map(|[a, _]| match smb_gym_exam_category(*a) {
                Some(0) if !skipped_u => {
                    skipped_u = true;
                    (*a, failed, failed)
                }
                Some(1) if !skipped_s => {
                    skipped_s = true;
                    (*a, failed, failed)
                }
                _ => (*a, exited, exited),
            });
            assert!(
                graduation_exam_pair_outcomes_met(CreatureTask::NesSmbGym, balanced_t3),
                "T3 gen {generation}: 6/8 with >=1 paired clear per category must pass"
            );
        }
    }

    #[test]
    fn t2_holds_out_world_1_and_transfer_seeds_cover_all_16_delays() {
        use crate::nes_training::smb::{smb_delay_covering_seeds, smb_title_wait_frames};

        // World 1 (`1-1=0x25`, `1-2=0x40`, `1-3=0x26`, `1-4=0x60`) is strictly held out of T2.
        assert_eq!(DRY_REAL_STAGES.len(), 19);
        for &(name, area_id) in DRY_REAL_STAGES {
            assert!(
                !name.starts_with("1-"),
                "World 1 stage {name} leaked into DRY_REAL_STAGES"
            );
            assert!(
                !matches!(area_id, 0x25 | 0x40 | 0x26 | 0x60),
                "World 1 area id 0x{area_id:02x} ({name}) leaked into DRY_REAL_STAGES"
            );
        }

        // For every analysis seed (including seed 19 where raw draws collided),
        // 8 pairs must cover all 16 distinct start delays `0..15` with zero repeats.
        for seed in 0..64_u64 {
            let seeds = smb_delay_covering_seeds(seed, 8);
            assert_eq!(seeds.len(), 8);
            let mut seen = [false; 16];
            for s in seeds {
                let d0 = smb_title_wait_frames(s, 0);
                let d1 = smb_title_wait_frames(s, 1);
                assert_ne!(
                    d0 & 1,
                    d1 & 1,
                    "seed {seed}: paired variants must oppose parity"
                );
                assert!(!seen[d0], "seed {seed}: duplicate delay {d0}");
                assert!(!seen[d1], "seed {seed}: duplicate delay {d1}");
                seen[d0] = true;
                seen[d1] = true;
            }
            assert!(seen.iter().all(|&x| x), "seed {seed}: missed a start delay");
        }
    }

    #[test]
    #[ignore = "requires user-supplied NTSC SMB1 ROM in roms/ or SPACEWARS_NES_SMB_ROM"]
    fn real_rom_t2_all_19_worlds_2_to_8_stages_boot_safely_for_waypoints_and_endings() {
        use crate::creature_task::EpisodeDriver;
        use crate::nes_training::{NesEpisode, smb};
        use engine_common::brain_controls::CreatureControls;
        use engine_nes::VideoOutput;
        use spacewars_ai::c3::CreatureObservation;

        let rom = smb::resolve_rom().expect("SMB1 ROM required");
        let mut obs = CreatureObservation::default();

        // Exercise EVERY SINGLE ONE of the 19 unique dry non-maze Worlds 2–8 stages,
        // for BOTH a mid-stage waypoint slice and a real ending slice (38 ROM builds)!
        for (stage_idx, &(stage_name, source_area_id)) in DRY_REAL_STAGES.iter().enumerate() {
            for include_ending in [false, true] {
                // Find a deterministic seed that selects `stage_idx` and `include_ending`.
                let mut chosen_seed = None;
                for s in 0..10_000_u64 {
                    if gym_t4_include_ending(s) != include_ending {
                        continue;
                    }
                    let draws = layout_draws(NesSmbGymCoursePattern::GymRealSlices, s, 0);
                    let idx = ((s / 3).wrapping_add(u64::from(draws[0]))
                        % (DRY_REAL_STAGES.len() as u64)) as usize;
                    if idx == stage_idx {
                        chosen_seed = Some(s);
                        break;
                    }
                }
                let seed = chosen_seed.unwrap_or_else(|| {
                    panic!("could not find seed for stage {stage_name} ending={include_ending}")
                });
                let plan = gym_plan(
                    &rom,
                    NesSmbGymCoursePattern::GymRealSlices,
                    seed,
                    false,
                )
                .unwrap_or_else(|e| {
                    panic!("stage {stage_name} (0x{source_area_id:02x}) ending={include_ending} failed build: {e}")
                });
                // Verify untouched `0x25` original PRG-ROM bytes ($A68E..$A6F2).
                assert_eq!(
                    &plan.image.prg_rom()[0x268e..=0x26f2],
                    &rom.prg_rom()[0x268e..=0x26f2],
                    "stage {stage_name} overwrote original 0x25 area data!"
                );

                let image = Arc::clone(&plan.image);
                let adapter = smb::SmbAdapter::new_gym(
                    NesSmbGymCoursePattern::GymRealSlices,
                    Arc::clone(&plan),
                );
                let mut ep = NesEpisode::new(
                    image,
                    Box::new(adapter),
                    seed,
                    0,
                    EpisodeDriver::External,
                    VideoOutput::Disabled,
                )
                .unwrap_or_else(|e| {
                    panic!(
                        "stage {stage_name} ({}) failed boot: {e}",
                        plan.label_detail
                    )
                });
                let ram = ep.machine().bus().ram();
                assert!(
                    smb::SmbAdapter::is_ram_gameplay_active(ram),
                    "stage {stage_name} ({}) not active on boot",
                    plan.label_detail
                );
                assert!(
                    !smb::SmbAdapter::is_ram_dying(ram),
                    "stage {stage_name} ({}) dying on boot",
                    plan.label_detail
                );
                ep.observation_into(&mut obs).unwrap();
                assert!(obs.self_goal.iter().all(|v| v.is_finite()));
                assert!(
                    obs.geometry.cells.iter().any(|c| c[0] > 0.0),
                    "stage {stage_name} ({}) had no visible floor tiles",
                    plan.label_detail
                );

                // Must survive 25 idle frames on the safe spawn runway AND be free to move right!
                let start_x = smb::SmbAdapter::mario_world_x(ep.machine().bus().ram());
                for f in 0..25 {
                    let p = ep.step_headless(CreatureControls::default());
                    assert!(
                        p.outcome.is_none(),
                        "stage {stage_name} ({}) terminated on idle frame {f}: {:?}",
                        plan.label_detail,
                        p.outcome
                    );
                }
                let run_right = CreatureControls {
                    move_milli: 1000,
                    jump: false,
                    run: true,
                    dive: false,
                };
                for _ in 0..45 {
                    let p = ep.step_headless(run_right);
                    if p.outcome.is_some() {
                        break;
                    }
                }
                let moved_x = smb::SmbAdapter::mario_world_x(ep.machine().bus().ram());
                assert!(
                    moved_x >= start_x + 32,
                    "stage {stage_name} ({}) blocked at spawn runway ({start_x} -> {moved_x})",
                    plan.label_detail
                );
            }
        }
    }

    #[test]
    #[ignore = "requires user-supplied NTSC SMB1 ROM in roms/ or SPACEWARS_NES_SMB_ROM"]
    fn real_rom_trainer_generation_telemetry_and_real_smb_transfer_analysis() {
        use crate::{
            duck_analysis::{self, AnalysisConfig, AnalysisSuite},
            duck_recipe,
            nes_training::smb,
            trainer::{Trainer, TrainerConfig},
        };
        use engine_common::{CoursePattern, CreatureTask, NesSmbCoursePattern};
        use std::time::{SystemTime, UNIX_EPOCH};

        let rom = smb::resolve_rom().expect("SMB1 ROM required");
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("spacewars-smb-gym-test-{stamp}"));

        let mut cfg = TrainerConfig::nes_smb_gym(None);
        cfg.population = 4;
        cfg.islands = 1;
        cfg.cases_per_generation = 2;
        cfg.generations = 2;
        cfg.workers = 2;

        let mut trainer = Trainer::new(cfg, dir.clone()).unwrap();
        let gen1 = trainer.run_generation().unwrap();
        let behavior = gen1
            .summary()
            .behavior
            .expect("generation behavior should be populated");
        assert!(behavior.jumps_per_visit >= 0.0);
        assert!((0.0..=1.0).contains(&behavior.left_move_fraction));
        drop(trainer);

        // Resume works cleanly.
        let mut resumed = Trainer::resume(dir.clone()).unwrap();
        let _gen2 = resumed.run_generation().unwrap();
        drop(resumed);

        // Zero-shot cross-task evaluation on unmodified real SMB1 1-1 works directly!
        let champ = Trainer::read_champion(&dir).unwrap();
        let transfer = duck_recipe::evaluate_held_out_for_task_with_rom(
            CreatureTask::NesSmb,
            &champ,
            1,
            1,
            Some(CoursePattern::NesSmb(NesSmbCoursePattern::Smb1_1)),
            None,
            Some(Arc::clone(&rom)),
        )
        .unwrap();
        assert_eq!(transfer.candidate.episodes, 2);

        // Offline analysis automatically populates `real_smb_transfer` (1-1..1-4) and markdown!
        let acfg = AnalysisConfig {
            suite: AnalysisSuite::Auto,
            cases_per_pattern: 1,
            population_sample: 2,
            archive_points: 1,
            untrained_count: 1,
            probe_observations: 16,
            include_lesions: false,
            ..AnalysisConfig::default()
        };
        let report = duck_analysis::analyze_runs(std::slice::from_ref(&dir), &acfg, None).unwrap();
        assert_eq!(report.runs.len(), 1);
        let run = &report.runs[0];
        assert_eq!(
            run.real_smb_transfer.len(),
            4,
            "NesSmbGym analysis must auto-evaluate unmodified 1-1..1-4 transfer"
        );
        let md = duck_analysis::format::render_markdown(&report);
        assert!(md.contains(
            "Held-Out Real SMB1 Transfer (Unseen World 1: 1-1..1-4; 1 pair / 2 start delays per stage)"
        ));
        assert!(md.contains("Jumps / visit"));
        assert!(md.contains("Left move share"));

        // N4 regression: mixed-order analysis `[native_smb, gym]` and `[gym, native_smb]`
        // must attach `real_smb_transfer` ONLY to the Gym run in BOTH directory orders!
        let smb_dir = std::env::temp_dir().join(format!("spacewars-smb-native-test-{stamp}"));
        let mut smb_cfg = TrainerConfig::nes_smb(None);
        smb_cfg.population = 4;
        smb_cfg.islands = 1;
        smb_cfg.cases_per_generation = 1;
        smb_cfg.generations = 1;
        smb_cfg.workers = 2;
        let mut smb_trainer = Trainer::new(smb_cfg, smb_dir.clone()).unwrap();
        let _ = smb_trainer.run_generation().unwrap();
        drop(smb_trainer);

        for (order_name, pair) in [
            ("native_first", [smb_dir.clone(), dir.clone()]),
            ("gym_first", [dir.clone(), smb_dir.clone()]),
        ] {
            let mixed = duck_analysis::analyze_runs(&pair, &acfg, None).unwrap();
            assert_eq!(mixed.runs.len(), 2, "{order_name}");
            for r in &mixed.runs {
                if r.directory == dir.display().to_string() {
                    assert_eq!(
                        r.real_smb_transfer.len(),
                        4,
                        "{order_name}: Gym run must always receive 4 real SMB transfer rows"
                    );
                    assert_eq!(r.real_smb_transfer_pairs, Some(1));
                } else {
                    assert!(
                        r.real_smb_transfer.is_empty(),
                        "{order_name}: native SMB run must NOT receive held-out Gym transfer rows"
                    );
                    assert_eq!(r.real_smb_transfer_pairs, None);
                }
            }
        }

        let _ = std::fs::remove_dir_all(&smb_dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore = "requires user-supplied NTSC SMB1 ROM in roms/ or SPACEWARS_NES_SMB_ROM"]
    fn real_rom_codex_regressions_b1_b2_b3_n1() {
        use crate::creature_task::EpisodeDriver;
        use crate::nes_training::{NesEpisode, NesSmbGymCase, smb};
        use engine_common::brain_controls::CreatureControls;
        use engine_nes::VideoOutput;
        use engine_rapier::world::polar::policy::ObjectKind;
        use spacewars_ai::c3::CreatureObservation;

        let rom = smb::resolve_rom().expect("SMB1 ROM required");

        // B2: AreaPtr bit-7 page advance matches native SMB1 1-1 (`pg 1 col 6` Goomba)
        // and 1-2 (`pg 2 col 13` coin-room AreaPtr).
        let stage_1_1 = read_stage_from_prg(rom.prg_rom(), 0x25).unwrap();
        assert!(
            stage_1_1.enemies.iter().any(|e| {
                e.page == 1 && e.x == 6 && matches!(e.kind, EnemyCmdKind::Spawn { id: 0x06, .. })
            }),
            "B2: 1-1 first Goomba must decode at page 1 col 6: {:?}",
            &stage_1_1.enemies[..stage_1_1.enemies.len().min(4)]
        );
        let stage_1_2 = read_stage_from_prg(rom.prg_rom(), 0x40).unwrap();
        assert!(
            stage_1_2.enemies.iter().any(|e| {
                e.page == 2
                    && e.x == 13
                    && matches!(
                        e.kind,
                        EnemyCmdKind::AreaPtr {
                            dest_area: 0x42,
                            ..
                        }
                    )
            }),
            "B2: 1-2 bonus AreaPtr must decode at page 2 col 13"
        );

        // B1: Athletic abyss openings (`4-3 pg3` & `6-3 pg5`, where `floor_style = 0x00`
        // previously left an uncrossable void after col 6) must be bridged by stepping
        // blocks and crossable onto page 1+ via ordinary controller running jumps!
        for target_prefix in ["T4 4-3 pg3-", "T4 6-3 pg5-"] {
            let seed = (0..2_000_u64)
                .filter(|&s| !gym_t4_include_ending(s))
                .find(|&s| {
                    gym_plan(&rom, NesSmbGymCoursePattern::GymRealSlices, s, false)
                        .is_ok_and(|p| p.label_detail.starts_with(target_prefix))
                })
                .unwrap_or_else(|| panic!("expected a T4 seed for {target_prefix}"));
            let case = NesSmbGymCase::seeded(seed, NesSmbGymCoursePattern::GymRealSlices, false);
            let mut ep = NesEpisode::new_smb_gym_with_rom(
                case,
                EpisodeDriver::Scripted,
                VideoOutput::Disabled,
                Arc::clone(&rom),
            )
            .unwrap();
            let mut max_x = 0_u32;
            for _ in 0..240 {
                let p = ep.step_headless(CreatureControls::default());
                max_x = max_x.max(smb::SmbAdapter::mario_world_x(ep.machine().bus().ram()));
                if p.outcome.is_some() {
                    break;
                }
            }
            assert!(
                max_x >= 260,
                "B1: {target_prefix} (seed {seed}) opening should be crossable onto page 1+ (max_x={max_x})"
            );
        }

        // B3: 60 waypoint seeds + an explicit `6-3` jumpspring slice must place
        // waypoints on genuine standable cells without solid headroom or spring clobber.
        let mut saw_spring_stage = false;
        for seed in (0..400_u64).filter(|&s| !gym_t4_include_ending(s)) {
            let plan = gym_plan(&rom, NesSmbGymCoursePattern::GymRealSlices, seed, false).unwrap();
            let is_6_3 = plan.label_detail.contains("6-3");
            if seed >= 90 && !is_6_3 {
                continue;
            }
            let Some(wp) = plan.goal.active_waypoint(0) else {
                continue;
            };
            let target_col = ((wp.x - 8.0) / SMB_TILE_PX).round() as usize;
            let target_row = ((240.0 - wp.y - SMB_GRID_TOP_Y) / SMB_TILE_PX - 0.5).round() as usize;
            let decoded = read_stage_from_prg(plan.image.prg_rom(), plan.target_area_id).unwrap();
            let total_pages = usize::from(decoded.max_page).max(target_col / 16) + 1;
            let occ = rasterize_slice_occupancy(decoded.hdr[1], &decoded.terrain, total_pages);
            assert!(
                (occ.solid[target_col] & (1 << (target_row + 1))) != 0,
                "B3 seed {seed} ({}): waypoint ({target_col},{target_row}) lacks solid floor below",
                plan.label_detail
            );
            assert!(
                (occ.solid[target_col] & (1 << target_row)) == 0
                    && (occ.solid[target_col] & (1 << (target_row - 1))) == 0,
                "B3 seed {seed} ({}): waypoint ({target_col},{target_row}) has solid collision at feet or head",
                plan.label_detail
            );
            if is_6_3 && decoded.terrain.iter().any(|c| c.y <= 11 && c.obj == 0x0b) {
                saw_spring_stage = true;
                let spring_clobbered = decoded.terrain.iter().any(|c| {
                    c.y <= 11
                        && c.obj == 0x0b
                        && usize::from(c.page) * 16 + usize::from(c.x) == target_col
                        && (usize::from(c.y) == target_row || usize::from(c.y) + 1 == target_row)
                });
                assert!(
                    !spring_clobbered,
                    "B3 seed {seed} ({}): waypoint coin overlaps jumpspring",
                    plan.label_detail
                );
            }
        }
        assert!(
            saw_spring_stage,
            "expected at least one 6-3 jumpspring slice in B3 regression sweep"
        );

        // N1: Off-screen scrolling waypoint must NOT emit `ObjectKind::ClockExit`, and
        // running past a waypoint must NOT increase progress or reset stall!
        {
            let seed = (1..200_u64)
                .find(|&s| !gym_t4_include_ending(s))
                .expect("expected a T4 waypoint seed");
            let plan = gym_plan(&rom, NesSmbGymCoursePattern::GymRealSlices, seed, false).unwrap();
            let Some(wp) = plan.goal.active_waypoint(0) else {
                panic!("expected seed {seed} to be a waypoint slice");
            };
            let wp_x = wp.x;
            let case = NesSmbGymCase::seeded(seed, NesSmbGymCoursePattern::GymRealSlices, false);
            let ep = NesEpisode::new_smb_gym_with_rom(
                case,
                EpisodeDriver::External,
                VideoOutput::Disabled,
                Arc::clone(&rom),
            )
            .unwrap();
            let mut obs = CreatureObservation::default();
            ep.observation_into(&mut obs).unwrap();
            let ram = ep.machine().bus().ram();
            let cam_x = f32::from((u16::from(ram[0x071a]) << 8) | u16::from(ram[0x071c]));
            if wp_x > cam_x + 256.0 {
                let emitted_exit = obs
                    .objects
                    .iter()
                    .any(|o| o[0] > 0.5 && o[ObjectKind::ClockExit as usize] > 0.5);
                assert!(
                    !emitted_exit,
                    "N1: off-screen waypoint at {wp_x} emitted ClockExit while cam_x={cam_x}"
                );
            }
        }
    }

    #[test]
    #[ignore = "requires user-supplied NTSC SMB1 ROM in roms/ or SPACEWARS_NES_SMB_ROM"]
    fn real_rom_codex_round2_regressions_opening_switchback_page0_goal_y() {
        use crate::creature_task::{EpisodeDriver, curriculum_training_cases};
        use crate::nes_training::{NesEpisode, NesSmbGymCase, smb};
        use engine_common::{ClockDuckOutcome, CreatureTask, brain_controls::CreatureControls};
        use engine_nes::VideoOutput;
        use spacewars_ai::c3::CreatureObservation;

        let rom = smb::resolve_rom().expect("SMB1 ROM required");

        // 1. T3 sheer opening barriers: verify the former broken `5-2`/`6-2`/`8-2`
        //    6-tile-wall windows are explicitly rejected AND that 4,000 T3 curriculum
        //    slices (plus seeds 318 & 329) produce ZERO impassable openings.
        {
            let draws0 = layout_draws(NesSmbGymCoursePattern::GymRealSlices, 318, 0);
            for &(name, area_id, bad_start) in &[("6-2", 0x23_u8, 5_u8), ("8-2", 0x32_u8, 1_u8)] {
                let stage = read_stage_from_prg(rom.prg_rom(), area_id).unwrap();
                let res = try_build_t3_slice_window(
                    &rom,
                    name,
                    area_id,
                    &stage,
                    bad_start,
                    bad_start + 2,
                    false,
                    &draws0,
                )
                .unwrap();
                assert!(
                    res.is_none(),
                    "sheer 6-tile wall window {name} pg{bad_start} must be rejected"
                );
            }

            let mut checked = 0_usize;
            for generation in 1..=670_u64 {
                let batch = curriculum_training_cases(CreatureTask::NesSmbGym, 1, generation, 4, 6)
                    .unwrap();
                for pair in batch {
                    let seed = pair[0].seed();
                    let plan =
                        build_gym_plan(&rom, NesSmbGymCoursePattern::GymRealSlices, seed, false)
                            .unwrap_or_else(|e| {
                                panic!("T4 gen {generation} seed {seed} failed: {e}")
                            });
                    let decoded =
                        read_stage_from_prg(plan.image.prg_rom(), plan.target_area_id).unwrap();
                    let total_pages = usize::from(decoded.max_page).max(2) + 1;
                    let occ =
                        rasterize_slice_occupancy(decoded.hdr[1], &decoded.terrain, total_pages);
                    assert!(
                        opening_clear_of_sheer_barriers(&occ),
                        "T3 gen {generation} seed {seed} ({}) failed opening barrier check",
                        plan.label_detail
                    );
                    checked += 1;
                }
            }
            assert!(checked >= 4_000);

            // Live emulator check on seeds 318 & 329: no 5+ tile sheer barrier in
            // live RAM collision buffer `$0500..$05CF` cols 6..=12.
            for seed in [318_u64, 329] {
                let case =
                    NesSmbGymCase::seeded(seed, NesSmbGymCoursePattern::GymRealSlices, false);
                let ep = NesEpisode::new_smb_gym_with_rom(
                    case,
                    EpisodeDriver::External,
                    VideoOutput::Disabled,
                    Arc::clone(&rom),
                )
                .unwrap();
                let ram = ep.machine().bus().ram();
                for col in 6..=12_usize {
                    let solid_5_to_10 = (5..=10_usize).all(|row| ram[0x0500 + row * 16 + col] != 0);
                    assert!(
                        !solid_5_to_10,
                        "T3 seed {seed}: live emulator collision RAM has 6-tile sheer wall at col {col}"
                    );
                }
            }
        }

        // 2. Big Mario switchback ceiling cheat (verified Big Mario overhang seed,
        //    BOTH directions): unbreakable roof blocks + sequential 2-WP gating
        //    prevent vertical ceiling-shortcut clears, AND scripted Mario clears
        //    Overhang Switchback for BOTH Small and Big Mario in BOTH directions!
        let big_overhang_seed = (0..256_u64)
            .find(|&s| {
                gym_t3_motif(s) == (3, true)
                    && layout_draws(NesSmbGymCoursePattern::GymCombos, s, 0)[0].is_multiple_of(5)
            })
            .expect("expected a Big Mario T3 Overhang Switchback seed");
        let small_overhang_seed = (0..256_u64)
            .find(|&s| {
                gym_t3_motif(s) == (3, true)
                    && !layout_draws(NesSmbGymCoursePattern::GymCombos, s, 0)[0].is_multiple_of(5)
            })
            .expect("expected a Small Mario T3 Overhang Switchback seed");

        for entrance_right in [false, true] {
            let case = NesSmbGymCase::seeded(
                big_overhang_seed,
                NesSmbGymCoursePattern::GymCombos,
                entrance_right,
            );
            let mut ep = NesEpisode::new_smb_gym_with_rom(
                case,
                EpisodeDriver::External,
                VideoOutput::Disabled,
                Arc::clone(&rom),
            )
            .unwrap();
            assert_eq!(
                ep.machine().bus().ram()[0x0756],
                1,
                "seed {big_overhang_seed} must actually start as Big Mario"
            );
            let dir = if entrance_right { -1000_i16 } else { 1000_i16 };
            // Reproduce the exact cheat: nudge slightly under the roof, stop,
            // and spam vertical jumps straight into the `y = 6` overhang ceiling.
            for t in 0..240_u64 {
                let p = ep.step_headless(CreatureControls {
                    move_milli: if t < 12 { dir } else { 0 },
                    jump: (t >= 14) && ((t % 24) < 12),
                    run: false,
                    dive: false,
                });
                if p.outcome.is_some() {
                    break;
                }
            }
            assert_ne!(
                ep.progress().outcome,
                Some(ClockDuckOutcome::Exited),
                "T2 seed {big_overhang_seed} right={entrance_right}: Big Mario cheated switchback through roof!"
            );
            // Verify roof row `y = 6` blocks (`cols 2..=8` or mirrored `6..=12`) stayed intact.
            let ram = ep.machine().bus().ram();
            let roof_start = usize::from(mirror_span(2, 7, entrance_right));
            for col in roof_start..roof_start + 7 {
                assert_ne!(
                    ram[0x0500 + 6 * 16 + col],
                    0,
                    "T2 seed {big_overhang_seed} right={entrance_right}: roof block at col {col} was broken!"
                );
            }

            // N1 regression: Scripted Mario clears Overhang Switchback for BOTH Small and Big Mario!
            for (tag, ov_seed) in [("small", small_overhang_seed), ("big", big_overhang_seed)] {
                let ov_case = NesSmbGymCase::seeded(
                    ov_seed,
                    NesSmbGymCoursePattern::GymCombos,
                    entrance_right,
                );
                let mut scripted = NesEpisode::new_smb_gym_with_rom(
                    ov_case,
                    EpisodeDriver::Scripted,
                    VideoOutput::Disabled,
                    Arc::clone(&rom),
                )
                .unwrap();
                for _ in 0..ov_case.visit_ticks() {
                    let p = scripted.step_headless(CreatureControls::default());
                    if p.outcome.is_some() {
                        break;
                    }
                }
                assert_eq!(
                    scripted.progress().outcome,
                    Some(ClockDuckOutcome::Exited),
                    "N1: scripted {tag} Mario failed Overhang seed {ov_seed} right={entrance_right} (progress={:?})",
                    scripted.progress()
                );
            }
        }

        // B1 regression: exhaustively verify Arena A layouts (arch 2: `seed % 4 == 2`),
        // build all 3 platforms in collision RAM, keep `cam_x == 0`, and clear all 3
        // waypoints via scripted controls on BOTH L->R and R->L!
        {
            let mut seen_masks = 0_u16;
            let mut arena_a_seeds = vec![2_u64, 10];
            for s in (2..512_u64).step_by(4) {
                let d = layout_draws(NesSmbGymCoursePattern::GymRooms, s, 0);
                let mask = ((d[2] & 1) << 2) | ((d[3] & 1) << 1) | (d[4] & 1);
                if (seen_masks & (1 << mask)) == 0 {
                    seen_masks |= 1 << mask;
                    if !arena_a_seeds.contains(&s) {
                        arena_a_seeds.push(s);
                    }
                }
            }
            assert_eq!(seen_masks, 0xff, "expected all 8 Arena A layout variants");

            for seed in arena_a_seeds {
                for entrance_right in [false, true] {
                    let case = NesSmbGymCase::seeded(
                        seed,
                        NesSmbGymCoursePattern::GymRooms,
                        entrance_right,
                    );
                    let mut ep = NesEpisode::new_smb_gym_with_rom(
                        case,
                        EpisodeDriver::Scripted,
                        VideoOutput::Disabled,
                        Arc::clone(&rom),
                    )
                    .unwrap();
                    let ram = ep.machine().bus().ram();
                    // Verify all 3 platforms actually materialized in SMB1 collision RAM `$0500..`:
                    let p1_start = usize::from(mirror_span(10, 5, entrance_right));
                    let p2_start = usize::from(mirror_span(4, 5, entrance_right));
                    for col in p1_start..p1_start + 5 {
                        assert_ne!(
                            ram[0x0500 + 8 * 16 + col],
                            0,
                            "B1 Arena A seed {seed} right={entrance_right}: missing y=8 platform at col {col}"
                        );
                        assert_ne!(
                            ram[0x0500 + 3 * 16 + col],
                            0,
                            "B1 Arena A seed {seed} right={entrance_right}: missing y=3 platform at col {col}"
                        );
                    }
                    for col in p2_start..p2_start + 5 {
                        assert_ne!(
                            ram[0x0500 + 5 * 16 + col],
                            0,
                            "B1 Arena A seed {seed} right={entrance_right}: missing y=5 platform at col {col}"
                        );
                    }

                    for _ in 0..case.visit_ticks() {
                        let p = ep.step_headless(CreatureControls::default());
                        let cam_x = (u16::from(ep.machine().bus().ram()[0x071a]) << 8)
                            | u16::from(ep.machine().bus().ram()[0x071c]);
                        assert_eq!(
                            cam_x, 0,
                            "B1 Arena A seed {seed} right={entrance_right}: camera unlocked (cam_x={cam_x})"
                        );
                        if p.outcome.is_some() {
                            break;
                        }
                    }
                    assert_eq!(
                        ep.progress().outcome,
                        Some(ClockDuckOutcome::Exited),
                        "B1 Arena A seed {seed} right={entrance_right} failed scripted 3-WP clear (progress={:?})",
                        ep.progress()
                    );
                    assert_eq!(
                        ep.progress().crossings,
                        3,
                        "B1 Arena A seed {seed} right={entrance_right} must credit all 3 legs"
                    );
                }
            }
        }

        // 3. T1 scrolling runs (including seed 17) must NEVER encode Page-0 enemies,
        //    and Page-1+ enemies genuinely spawn into live RAM `$000F..$0013` as Mario runs!
        {
            let mut enemy_seed = None;
            for seed in 0..64_u64 {
                let plan =
                    build_gym_plan(&rom, NesSmbGymCoursePattern::GymScroll, seed, false).unwrap();
                let decoded =
                    read_stage_from_prg(plan.image.prg_rom(), plan.target_area_id).unwrap();
                let page0_enemies: Vec<_> = decoded
                    .enemies
                    .iter()
                    .filter(|e| e.page == 0 && matches!(e.kind, EnemyCmdKind::Spawn { .. }))
                    .collect();
                assert!(
                    page0_enemies.is_empty(),
                    "T1 scrolling seed {seed} encoded unspawnable Page-0 enemies: {page0_enemies:?}"
                );
                if enemy_seed.is_none()
                    && decoded
                        .enemies
                        .iter()
                        .any(|e| e.page == 1 && matches!(e.kind, EnemyCmdKind::Spawn { .. }))
                {
                    enemy_seed = Some(seed);
                }
            }
            let spawn_seed = enemy_seed.expect("expected a T1 scrolling seed with a Page-1 enemy");
            let case = NesSmbGymCase::seeded(spawn_seed, NesSmbGymCoursePattern::GymScroll, false);
            let mut ep = NesEpisode::new_smb_gym_with_rom(
                case,
                EpisodeDriver::Scripted,
                VideoOutput::Disabled,
                Arc::clone(&rom),
            )
            .unwrap();
            let mut saw_live_enemy = false;
            for _ in 0..300 {
                let p = ep.step_headless(CreatureControls::default());
                let ram = ep.machine().bus().ram();
                if (0..5).any(|slot| ram[0x000f + slot] != 0) {
                    saw_live_enemy = true;
                    break;
                }
                if p.outcome.is_some() {
                    break;
                }
            }
            assert!(
                saw_live_enemy,
                "T1 scrolling seed {spawn_seed} should spawn its Page-1 enemy in live RAM"
            );
        }

        // 4. Honest off-screen scrolling waypoint Y: distant off-screen waypoints
        //    must report neutral `goal_dy == 0.0` (never leaking distant target Y),
        //    while visible 1-screen waypoints expose their true vertical offset.
        {
            let mut offscreen_obs: Vec<(u64, f32, [f32; 2])> = Vec::new();
            for seed in (3..80_u64).filter(|&s| !gym_t4_include_ending(s)) {
                let plan =
                    gym_plan(&rom, NesSmbGymCoursePattern::GymRealSlices, seed, false).unwrap();
                let Some(wp) = plan.goal.active_waypoint(0) else {
                    continue;
                };
                let (x, y) = (wp.x, wp.y);
                if x <= 320.0 {
                    continue;
                }
                let case =
                    NesSmbGymCase::seeded(seed, NesSmbGymCoursePattern::GymRealSlices, false);
                let ep = NesEpisode::new_smb_gym_with_rom(
                    case,
                    EpisodeDriver::External,
                    VideoOutput::Disabled,
                    Arc::clone(&rom),
                )
                .unwrap();
                let mut obs = CreatureObservation::default();
                ep.observation_into(&mut obs).unwrap();
                assert!(
                    obs.self_goal[1].abs() < 1e-5,
                    "T3 seed {seed} ({}): off-screen waypoint at ({x},{y}) leaked goal_dy={}",
                    plan.label_detail,
                    obs.self_goal[1]
                );
                offscreen_obs.push((seed, y, [obs.self_goal[0], obs.self_goal[1]]));
                if offscreen_obs.len() >= 12 {
                    break;
                }
            }
            assert!(
                offscreen_obs.len() >= 6,
                "expected at least 6 off-screen T3 waypoint samples"
            );
            // Confirm our samples actually spanned distinct waypoint Y heights while
            // emitting identical initial `self_goal[0..2]`!
            let min_y = offscreen_obs
                .iter()
                .map(|x| x.1)
                .fold(f32::INFINITY, f32::min);
            let max_y = offscreen_obs
                .iter()
                .map(|x| x.1)
                .fold(f32::NEG_INFINITY, f32::max);
            assert!(
                max_y - min_y >= 16.0,
                "samples should cover distinct waypoint heights ({min_y}..{max_y})"
            );
            for w in offscreen_obs.windows(2) {
                assert!(
                    (w[0].2[0] - w[1].2[0]).abs() < 1e-5 && (w[0].2[1] - w[1].2[1]).abs() < 1e-5,
                    "off-screen goal channels differed across seeds {} vs {}: {:?} vs {:?}",
                    w[0].0,
                    w[1].0,
                    w[0].2,
                    w[1].2
                );
            }

            // Visible 1-screen switchback (`seed 1` in T1 `GymRooms`) still reports genuine non-zero goal_dy!
            let sw_case = NesSmbGymCase::seeded(1, NesSmbGymCoursePattern::GymRooms, false);
            let sw_ep = NesEpisode::new_smb_gym_with_rom(
                sw_case,
                EpisodeDriver::External,
                VideoOutput::Disabled,
                Arc::clone(&rom),
            )
            .unwrap();
            let mut sw_obs = CreatureObservation::default();
            sw_ep.observation_into(&mut sw_obs).unwrap();
            assert!(
                sw_obs.self_goal[1] > 0.05,
                "visible 1-screen switchback should expose positive goal_dy (got {})",
                sw_obs.self_goal[1]
            );
        }

        // 5. N4 regression: scrolling T3 waypoint exits must still credit the
        //    final tick's `stage_delta + vert_bonus` progress (never dropping
        //    back to a flat `512 px` or losing the last tick's distance).
        {
            let mut verified_t4_exit = false;
            for seed in (0..80_u64).filter(|&s| !gym_t4_include_ending(s)) {
                let plan =
                    gym_plan(&rom, NesSmbGymCoursePattern::GymRealSlices, seed, false).unwrap();
                let Some(wp) = plan.goal.active_waypoint(0) else {
                    continue;
                };
                let case =
                    NesSmbGymCase::seeded(seed, NesSmbGymCoursePattern::GymRealSlices, false);
                let mut ep = NesEpisode::new_smb_gym_with_rom(
                    case,
                    EpisodeDriver::Scripted,
                    VideoOutput::Disabled,
                    Arc::clone(&rom),
                )
                .unwrap();
                let start_center_x =
                    i32::from(smb::SmbAdapter::mario_world_x_u16(ep.machine().bus().ram())) + 8;
                for _ in 0..case.visit_ticks() {
                    let p = ep.step_headless(CreatureControls::default());
                    if p.outcome.is_some() {
                        break;
                    }
                }
                if ep.progress().outcome == Some(ClockDuckOutcome::Exited) {
                    let sample = ep.tick_sample().unwrap();
                    let final_center_x =
                        i32::from(smb::SmbAdapter::mario_world_x_u16(ep.machine().bus().ram())) + 8;
                    let clamped_x = final_center_x.min(wp.x.round() as i32);
                    let expected_delta = clamped_x.saturating_sub(start_center_x).max(0) as u32;
                    let vert_bonus =
                        (64.0 - (sample.position.y - wp.y).abs().min(64.0)).round() as u32;
                    let expected_min_px = expected_delta + vert_bonus;
                    let reported_px =
                        ep.progress().crossings * 512 + (ep.progress().crossing_milli * 512) / 1000;
                    assert!(
                        reported_px + 1 >= expected_min_px,
                        "N4 T3 seed {seed}: scrolling exit underreported progress (reported~{reported_px} < expected {expected_min_px})"
                    );
                    verified_t4_exit = true;
                    break;
                }
            }
            assert!(
                verified_t4_exit,
                "N4: expected at least one scripted T4 waypoint exit in seeds 0..80"
            );
        }
    }

    #[test]
    fn viewer_goal_overlay_emits_world_marker_for_duck_and_skips_falling() {
        use crate::creature_task::{CreatureCase, CreatureEpisode, EpisodeDriver};
        use engine_common::{
            CreatureTask, NesFallingCoursePattern, ViewerGoalKind, ViewerGoalSpace,
        };

        assert!(CreatureTask::ClockDuck.shows_viewer_goal_overlay());
        assert!(CreatureTask::NesSmbGym.shows_viewer_goal_overlay());
        assert!(!CreatureTask::NesFalling.shows_viewer_goal_overlay());

        let duck_case = CreatureCase::default_for_task(CreatureTask::ClockDuck, 1);
        let mut duck_ep = CreatureEpisode::new(duck_case, EpisodeDriver::External).unwrap();
        let neutral = engine_common::brain_controls::CreatureControls::default();
        for _ in 0..180 {
            if duck_ep.tick_sample().is_some() {
                break;
            }
            duck_ep.step(neutral);
        }
        let duck_ov = duck_ep.viewer_goal_overlay();
        assert_eq!(duck_ov.space, ViewerGoalSpace::World);
        assert_eq!(duck_ov.markers.len(), 1);
        assert_eq!(duck_ov.markers[0].kind, ViewerGoalKind::Active);
        let sample = duck_ep.tick_sample().unwrap();
        assert!((duck_ov.markers[0].x - sample.goal.x).abs() < 1e-4);
        assert!((duck_ov.markers[0].y - sample.goal.y).abs() < 1e-4);

        let falling_case = CreatureCase::NesFalling(crate::nes_training::NesFallingCase::seeded(
            1,
            NesFallingCoursePattern::FallingSurvive,
            false,
        ));
        let falling_ep = CreatureEpisode::new(falling_case, EpisodeDriver::External).unwrap();
        assert!(falling_ep.viewer_goal_overlay().is_empty());
    }

    #[test]
    #[ignore = "requires user-supplied NTSC SMB1 ROM in roms/ or SPACEWARS_NES_SMB_ROM"]
    fn real_rom_viewer_goal_overlay_snaps_across_waypoints_and_stays_clean_while_scrolling() {
        use crate::creature_task::EpisodeDriver;
        use crate::nes_training::{NesEpisode, NesSmbGymCase, smb};
        use engine_common::{ViewerGoalKind, ViewerGoalSpace, brain_controls::CreatureControls};
        use engine_nes::VideoOutput;

        let rom = smb::resolve_rom().expect("SMB1 ROM required");

        // 1. Arena A (3-WP, arch 2 -> seed 2): Leg 0 emits Active(step=1, ledge bar)
        //    + Upcoming(step=2, step=3), and capturing Leg 0 snaps Active live to step=2!
        let arena_case = NesSmbGymCase::seeded(2, NesSmbGymCoursePattern::GymRooms, false);
        let mut arena_ep = NesEpisode::new_smb_gym_with_rom(
            arena_case,
            EpisodeDriver::Scripted,
            VideoOutput::Disabled,
            Arc::clone(&rom),
        )
        .unwrap();
        let ov0 = arena_ep.viewer_goal_overlay();
        assert_eq!(ov0.space, ViewerGoalSpace::NativeScreenPx);
        assert_eq!(ov0.markers.len(), 3);
        assert_eq!(ov0.markers[0].kind, ViewerGoalKind::Active);
        assert_eq!(ov0.markers[0].step, Some(1));
        assert!(ov0.markers[0].span_half_width.is_some());
        assert!(ov0.markers[0].surface_y.is_some());
        assert!(!ov0.markers[0].offscreen);
        assert_eq!(ov0.markers[1].kind, ViewerGoalKind::Upcoming);
        assert_eq!(ov0.markers[1].step, Some(2));
        assert_eq!(ov0.markers[2].kind, ViewerGoalKind::Upcoming);
        assert_eq!(ov0.markers[2].step, Some(3));

        let mut saw_leg1_snap = false;
        for _ in 0..arena_case.visit_ticks() {
            let p = arena_ep.step_headless(CreatureControls::default());
            if p.crossings == 1 && p.outcome.is_none() {
                let ov1 = arena_ep.viewer_goal_overlay();
                assert_eq!(ov1.markers.len(), 2);
                assert_eq!(ov1.markers[0].kind, ViewerGoalKind::Active);
                assert_eq!(ov1.markers[0].step, Some(2));
                assert_eq!(ov1.markers[1].kind, ViewerGoalKind::Upcoming);
                assert_eq!(ov1.markers[1].step, Some(3));
                saw_leg1_snap = true;
                break;
            }
            if p.outcome.is_some() {
                break;
            }
        }
        assert!(
            saw_leg1_snap,
            "expected Arena A overlay to snap live to Leg 1"
        );

        // 2. T1 scrolling run at spawn (flagpole 4 screens ahead): clean empty overlay!
        let scroll_case = NesSmbGymCase::seeded(1, NesSmbGymCoursePattern::GymScroll, false);
        let scroll_ep = NesEpisode::new_smb_gym_with_rom(
            scroll_case,
            EpisodeDriver::External,
            VideoOutput::Disabled,
            Arc::clone(&rom),
        )
        .unwrap();
        assert!(
            scroll_ep.viewer_goal_overlay().is_empty(),
            "scrolling run should stay clean before flagpole scrolls into view"
        );

        // 3. T4 off-screen scrolling waypoint at spawn: emits single offscreen Active chevron!
        let way_seed = (1..200_u64)
            .find(|&s| {
                !gym_t4_include_ending(s)
                    && gym_plan(&rom, NesSmbGymCoursePattern::GymRealSlices, s, false)
                        .ok()
                        .and_then(|p| p.goal.active_waypoint(0))
                        .is_some_and(|wp| wp.x > 320.0)
            })
            .expect("expected an off-screen T4 waypoint seed");
        let way_case =
            NesSmbGymCase::seeded(way_seed, NesSmbGymCoursePattern::GymRealSlices, false);
        let way_ep = NesEpisode::new_smb_gym_with_rom(
            way_case,
            EpisodeDriver::External,
            VideoOutput::Disabled,
            Arc::clone(&rom),
        )
        .unwrap();
        let way_ov = way_ep.viewer_goal_overlay();
        assert_eq!(way_ov.markers.len(), 1);
        assert_eq!(way_ov.markers[0].kind, ViewerGoalKind::Active);
        assert!(way_ov.markers[0].offscreen);
    }

    #[test]
    #[ignore = "requires user-supplied NTSC SMB1 ROM in roms/ or SPACEWARS_NES_SMB_ROM"]
    fn real_rom_t0_bidirectional_liveness_rejects_wrong_wall_jump_exploit() {
        use crate::creature_task::{CreatureCase, EpisodeDriver, curriculum_training_cases};
        use crate::duck_recipe::{self, Score};
        use crate::nes_training::{NesEpisode, smb};
        use engine_common::{CreatureTask, brain_controls::CreatureControls};
        use engine_nes::VideoOutput;

        let rom = smb::resolve_rom().expect("SMB1 ROM required");
        let pairs = curriculum_training_cases(CreatureTask::NesSmbGym, 4, 2, 0, 2).unwrap();

        let eval_policy = |policy_b: bool| {
            let mut score_pairs = Vec::with_capacity(pairs.len());
            for [left_case, right_case] in &pairs {
                let mut pair_scores = [Score::default(); 2];
                for (slot, &case) in [*left_case, *right_case].iter().enumerate() {
                    let CreatureCase::NesSmbGym(gym_case) = case else {
                        unreachable!()
                    };
                    let mut ep = NesEpisode::new_smb_gym_with_rom(
                        gym_case,
                        EpisodeDriver::External,
                        VideoOutput::Disabled,
                        Arc::clone(&rom),
                    )
                    .unwrap();
                    let dir = if policy_b && gym_case.entrance_right {
                        -1000_i16
                    } else {
                        1000_i16
                    };
                    for tick in 0..gym_case.visit_ticks() {
                        let jump = policy_b || tick >= 30;
                        let p = ep.step_headless(CreatureControls {
                            move_milli: dir,
                            jump,
                            run: true,
                            dive: false,
                        });
                        if p.outcome.is_some() {
                            break;
                        }
                    }
                    pair_scores[slot] = Score::of_for_case(ep.progress(), case);
                }
                score_pairs.push(pair_scores);
            }
            duck_recipe::merged(score_pairs)
        };

        // Policy A runs right into the wrong wall on R->L and jumps from tick 30
        // (earning vertical geodesic height on pipes without moving toward WP0);
        // Policy B genuinely advances toward the goal from both entrances.
        let always_right = eval_policy(false);
        let both_ways = eval_policy(true);
        assert_eq!(
            always_right.worse.gap_reached, 0,
            "jumping against the wrong wall must not earn bidirectional liveness (fit={always_right:?})"
        );
        assert_eq!(
            both_ways.worse.gap_reached, 2,
            "advancing toward the goal from both entrances must earn liveness (fit={both_ways:?})"
        );
        assert!(
            both_ways > always_right,
            "bidirectional movement ({both_ways:?}) must strictly outrank constant-right wrong-wall jumper ({always_right:?})"
        );
    }
}
