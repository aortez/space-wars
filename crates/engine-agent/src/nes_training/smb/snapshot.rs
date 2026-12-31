//! Simulator-agnostic SMB1 world snapshot and polar observation encoder.
//!
//! This module intentionally imports **no** `engine_nes` types or RAM addresses so
//! both live NES cartridge execution (`SmbAdapter::extract_world_snapshot`) and
//! standalone simulators (such as a pure `smb-sim` crate) project into the exact
//! same `creature_polar_v2` [`CreatureObservation`] tensor with zero drift.

use super::super::polar::{
    MAX_TILE_GRID_ROWS, NES_SENSOR_RANGE_PX, NesObject, NesSelfState, SolidBox, TileGrid,
    encode_tile_grid_with_boxes_observation,
};
use engine_common::brain_controls::CreatureControls;
use engine_core::Vec2;
use engine_rapier::world::polar::policy::{CreatureObservation, ObjectKind};

pub const SMB_BODY_LENGTH_PX: f32 = 16.0;
pub const SMB_TILE_PX: f32 = 16.0;
pub const SMB_GRID_COLS: usize = 16;
pub const SMB_GRID_ROWS: usize = 13;
pub const SMB_GRID_TOP_Y: f32 = 32.0;
pub const SMB_SCREEN_H: f32 = 240.0;

/// Maximum visible metatile columns across a 256 px NTSC screen (`16` tile-aligned, `17` mid-scroll).
pub const SMB_MAX_VISIBLE_COLS: usize = SMB_GRID_COLS + 1;
/// Stack capacity for active moving solid platforms/elevators per frame.
pub const SMB_MAX_MOVING_SOLIDS: usize = 12;
/// Stack capacity for active hazards per frame (firebar beads, enemies, projectiles, whirlpools).
pub const SMB_MAX_HAZARDS: usize = 48;
/// Stack capacity for active collectible power-ups per frame.
pub const SMB_MAX_POWERUPS: usize = 4;
/// Stack capacity for emitted deduplicated jumpspring landmarks per frame.
pub const SMB_MAX_SPRINGS: usize = 4;
/// Stack capacity for raw dynamic jumpspring candidates (`0x32` across SMB1's 5 enemy slots)
/// before deduplication against static `$67` tiles.
pub const SMB_MAX_EXTRA_SPRINGS: usize = 5;

/// SMB1 ROM `$DF96` feet-solidity upper bounds indexed by `metatile >> 6`.
const FEET_SOLID_BOUNDS: [u8; 4] = [0x24, 0x6d, 0x8a, 0xc6];

/// Preferred world Y (104 px = screen Y 136, mid-pole) when selecting a single
/// goal landmark among vertically stacked flagpole tiles (`$24`/`$25`).
const FLAGPOLE_GOAL_TARGET_Y: f32 = 104.0;

/// Converts SMB1 screen Y (top-down, `0` = top of screen, `240` = bottom) to
/// camera-anchored local world Y-up pixels (`0` = bottom of playfield).
#[inline]
pub fn screen_to_world_y(screen_y: f32) -> f32 {
    SMB_SCREEN_H - screen_y
}

/// Classifies a tile ID read from SMB1's live collision buffer (`$0500..$069F`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmbTileKind {
    Empty,
    Solid,
    /// Solid sideways enterable pipe mouth (`$1F` underground/overworld/bonus,
    /// `$6C` underwater): stays solid in collision terrain while also marking
    /// the floor-level exit opening.
    ExitPipe,
    /// Solid castle axe (`$C5`): ROM `$DF96`/`$DD9C` treats `$C5` as solid on
    /// side/head contact and triggers victory only on feet collision (`$DD26`),
    /// so it stays solid in terrain while serving as the room's exit goal.
    Axe,
    /// Solid jumpspring (`$67` top / `$68` bottom): stays solid in terrain while
    /// surfacing as an active landmark so mandatory springs (2-1, 6-3, 7-1, 8-2)
    /// are visually distinct from static solid pillars.
    Spring,
    Coin,
    /// Non-solid flagpole orb/shaft (`$24`/`$25`).
    Goal,
}

/// Classifies a collision ring metatile using SMB1's exact `$DF96` feet-solidity
/// table and `$DEBD` veto (`0x5F`/`0x60`), plus coins (`0xC2`/`0xC3`), sideways
/// enterable pipe mouths (`0x1F`/`0x6C` from `$DDC6`/`$DDCA`), jumpsprings
/// (`0x67`/`0x68`), castle axe (`0xC5`), and flagpole (`0x24`/`0x25`).
#[inline]
pub fn classify_metatile(tile: u8) -> SmbTileKind {
    match tile {
        // Empty air and `$DEBD`-vetoed cells (unbumped invisible blocks & water filler).
        0x00 | 0x5f | 0x60 => SmbTileKind::Empty,
        // Floating coins (overworld/underground `$C2` and underwater `$C3`).
        0xc2 | 0xc3 => SmbTileKind::Coin,
        // Flagpole orb/shaft (`$24`/`$25`, non-solid contact triggers victory).
        0x24 | 0x25 => SmbTileKind::Goal,
        // Castle axe (`$C5`, solid on side/head collision per `$DF96`, victory on feet `$DD26`).
        0xc5 => SmbTileKind::Axe,
        // Enterable sideways pipe mouths (`$DDCA: CMP #$1F`, `$DDC6: CMP #$6C`).
        // Both stay solid in collision while exposing the enterable exit mouth.
        0x1f | 0x6c => SmbTileKind::ExitPipe,
        // Jumpspring tiles (`$67` top, `$68` bottom — solid per `$DF96`).
        0x67 | 0x68 => SmbTileKind::Spring,
        // ROM `$DF96` feet-solidity rule: non-zero and strictly below band threshold.
        id if id < FEET_SOLID_BOUNDS[(id >> 6) as usize] => SmbTileKind::Solid,
        // Non-solid background/decorative metatiles.
        _ => SmbTileKind::Empty,
    }
}

#[inline]
pub(super) fn prefer_flagpole_tile(current: Option<Vec2>, candidate: Vec2) -> bool {
    current.is_none_or(|p| {
        (candidate.y - FLAGPOLE_GOAL_TARGET_Y).abs() < (p.y - FLAGPOLE_GOAL_TARGET_Y).abs()
    })
}

/// Mario's size/power-up posture (`$0756`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SmbPlayerForm {
    #[default]
    Small,
    Big,
    Fire,
}

impl SmbPlayerForm {
    #[inline]
    pub const fn from_status_byte(status: u8) -> Self {
        match status {
            0 => Self::Small,
            1 => Self::Big,
            _ => Self::Fire,
        }
    }

    #[inline]
    pub const fn is_big(self) -> bool {
        !matches!(self, Self::Small)
    }

    #[inline]
    pub const fn health_fraction(self) -> f32 {
        match self {
            Self::Small => 0.5,
            Self::Big => 0.85,
            Self::Fire => 1.0,
        }
    }
}

/// Player kinematics and physics regime in camera-anchored local world Y-up pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SmbPlayerSnapshot {
    /// Mario center in local world Y-up pixels (`x = 0` at left visible tile column).
    pub position: Vec2,
    /// Mario velocity in world Y-up px/s.
    pub velocity: Vec2,
    /// True when Mario is supported (`$001D == 0`).
    pub grounded: bool,
    /// Small / Big / Fire Mario posture.
    pub form: SmbPlayerForm,
    /// True in underwater swimming areas (`$0704 != 0`).
    pub underwater: bool,
    /// Remaining SMB1 HUD countdown clock in seconds (`ticks * 0.4`).
    pub remaining_seconds: f32,
}

/// Active enemy, firebar bead, projectile, or whirlpool hazard in local world Y-up pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SmbHazardSnapshot {
    pub position: Vec2,
    pub velocity: Vec2,
    pub radius: f32,
    pub hazard_radius: f32,
}

impl SmbHazardSnapshot {
    const ZERO: Self = Self {
        position: Vec2::ZERO,
        velocity: Vec2::ZERO,
        radius: 0.0,
        hazard_radius: 0.0,
    };
}

/// Active collectible power-up (mushroom / fire flower / star / 1-up) in local world Y-up pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SmbPowerupSnapshot {
    pub position: Vec2,
    pub velocity: Vec2,
    pub radius: f32,
}

impl SmbPowerupSnapshot {
    const ZERO: Self = Self {
        position: Vec2::ZERO,
        velocity: Vec2::ZERO,
        radius: 0.0,
    };
}

const ZERO_SOLID_BOX: SolidBox = SolidBox {
    min_x: 0.0,
    min_y: 0.0,
    max_x: 0.0,
    max_y: 0.0,
    vx: 0.0,
    vy: 0.0,
};

/// Stack-allocated, simulator-agnostic snapshot of one visible SMB1 frame.
///
/// All coordinates live in the camera-anchored local frame (`x = 0` at the left
/// visible tile column, Y-up with `y = 0` at the bottom playfield edge).
#[derive(Debug, Clone, PartialEq)]
pub struct SmbWorldSnapshot {
    pub player: SmbPlayerSnapshot,
    /// Number of valid columns (`1..=SMB_MAX_VISIBLE_COLS`) populated in `metatiles`.
    pub visible_cols: usize,
    /// Visible metatile window `metatiles[row][col]` where `row = 0` is the top
    /// playfield row (`screen_y = 32..48`) and `row = 12` is the bottom row (`224..240`).
    pub metatiles: [[u8; SMB_MAX_VISIBLE_COLS]; SMB_GRID_ROWS],
    pub moving_solids: [SolidBox; SMB_MAX_MOVING_SOLIDS],
    pub moving_solids_len: usize,
    pub hazards: [SmbHazardSnapshot; SMB_MAX_HAZARDS],
    pub hazards_len: usize,
    pub powerups: [SmbPowerupSnapshot; SMB_MAX_POWERUPS],
    pub powerups_len: usize,
    /// Dynamic jumpspring candidates (e.g. compressing `$32` across SMB1's 5 enemy
    /// slots), deduplicated against static `$67` tiles into at most [`SMB_MAX_SPRINGS`]
    /// emitted landmarks during encoding.
    pub extra_springs: [Vec2; SMB_MAX_EXTRA_SPRINGS],
    pub extra_springs_len: usize,
    /// Optional explicit 2D waypoint in local world Y-up pixels (procedural gym or
    /// synthetic simulator objective). Overrides metatile flagpole/axe/exit-pipe
    /// goals and hides off-screen vertical coordinates until inside the viewport.
    pub waypoint: Option<Vec2>,
}

impl SmbWorldSnapshot {
    /// Creates an empty snapshot with the given player state and visible column width.
    pub fn new(player: SmbPlayerSnapshot, visible_cols: usize) -> Self {
        Self {
            player,
            visible_cols: visible_cols.min(SMB_MAX_VISIBLE_COLS),
            metatiles: [[0; SMB_MAX_VISIBLE_COLS]; SMB_GRID_ROWS],
            moving_solids: [ZERO_SOLID_BOX; SMB_MAX_MOVING_SOLIDS],
            moving_solids_len: 0,
            hazards: [SmbHazardSnapshot::ZERO; SMB_MAX_HAZARDS],
            hazards_len: 0,
            powerups: [SmbPowerupSnapshot::ZERO; SMB_MAX_POWERUPS],
            powerups_len: 0,
            extra_springs: [Vec2::ZERO; SMB_MAX_EXTRA_SPRINGS],
            extra_springs_len: 0,
            waypoint: None,
        }
    }

    #[inline]
    pub fn set_metatile(&mut self, row: usize, col: usize, tile: u8) {
        if row < SMB_GRID_ROWS && col < self.visible_cols.min(SMB_MAX_VISIBLE_COLS) {
            self.metatiles[row][col] = tile;
        }
    }

    #[inline]
    pub fn push_moving_solid(&mut self, solid: SolidBox) {
        if self.moving_solids_len < SMB_MAX_MOVING_SOLIDS {
            self.moving_solids[self.moving_solids_len] = solid;
            self.moving_solids_len += 1;
        }
    }

    #[inline]
    pub fn push_hazard(&mut self, hazard: SmbHazardSnapshot) {
        if self.hazards_len < SMB_MAX_HAZARDS {
            self.hazards[self.hazards_len] = hazard;
            self.hazards_len += 1;
        }
    }

    #[inline]
    pub fn push_powerup(&mut self, powerup: SmbPowerupSnapshot) {
        if self.powerups_len < SMB_MAX_POWERUPS {
            self.powerups[self.powerups_len] = powerup;
            self.powerups_len += 1;
        }
    }

    #[inline]
    pub fn push_extra_spring(&mut self, pos: Vec2) {
        if self.extra_springs_len < SMB_MAX_EXTRA_SPRINGS {
            self.extra_springs[self.extra_springs_len] = pos;
            self.extra_springs_len += 1;
        }
    }

    #[inline]
    pub fn moving_solids(&self) -> &[SolidBox] {
        &self.moving_solids[..self.moving_solids_len.min(SMB_MAX_MOVING_SOLIDS)]
    }

    #[inline]
    pub fn hazards(&self) -> &[SmbHazardSnapshot] {
        &self.hazards[..self.hazards_len.min(SMB_MAX_HAZARDS)]
    }

    #[inline]
    pub fn powerups(&self) -> &[SmbPowerupSnapshot] {
        &self.powerups[..self.powerups_len.min(SMB_MAX_POWERUPS)]
    }

    #[inline]
    pub fn extra_springs(&self) -> &[Vec2] {
        &self.extra_springs[..self.extra_springs_len.min(SMB_MAX_EXTRA_SPRINGS)]
    }
}

/// Projects a simulator-agnostic [`SmbWorldSnapshot`] into the exact `creature_polar_v2`
/// [`CreatureObservation`] tensor consumed by `C3Genome`.
///
/// Every entry in [`SmbWorldSnapshot::moving_solids`] must have finite coordinates and
/// ordered bounds (`min_x <= max_x`, `min_y <= max_y`); invalid boxes return `Err`.
pub fn encode_world_snapshot_into(
    snapshot: &SmbWorldSnapshot,
    prev_controls: CreatureControls,
    out: &mut CreatureObservation,
) -> Result<(), &'static str> {
    for solid in snapshot.moving_solids() {
        if !solid.min_x.is_finite()
            || !solid.max_x.is_finite()
            || !solid.min_y.is_finite()
            || !solid.max_y.is_finite()
            || !solid.vx.is_finite()
            || !solid.vy.is_finite()
            || solid.min_x > solid.max_x
            || solid.min_y > solid.max_y
        {
            return Err("invalid SMB moving solid box");
        }
    }
    let visible_cols = snapshot.visible_cols.min(SMB_MAX_VISIBLE_COLS);
    let mut solid_rows = [0_u64; MAX_TILE_GRID_ROWS];
    let mut obj_buf = [NesObject {
        kind: ObjectKind::OtherSolid,
        position: Vec2::ZERO,
        velocity: Vec2::ZERO,
        radius: 0.0,
        hazard_radius: 0.0,
        hazard_enabled: false,
        active_frame: false,
    }; 64];
    let mut obj_len = 0_usize;
    let mut push_obj = |obj: NesObject| {
        if obj_len < obj_buf.len() {
            obj_buf[obj_len] = obj;
            obj_len += 1;
        }
    };
    let mut coin_buf = [Vec2::ZERO; 32];
    let mut coin_len = 0_usize;
    let mut spring_buf = [Vec2::ZERO; SMB_MAX_SPRINGS];
    let mut spring_len = 0_usize;
    let mut goal_pos: Option<Vec2> = None;
    let mut exit_pipe_pos: Option<Vec2> = None;

    // Pack the visible metatile slice into a bitmask grid (r = 0 is bottom row 12
    // at world Y 0..16; r = 12 is top row 0 at 192..208).
    for (row, tile_row) in snapshot.metatiles.iter().enumerate() {
        let grid_row = SMB_GRID_ROWS - 1 - row;
        let screen_top = SMB_GRID_TOP_Y + row as f32 * SMB_TILE_PX;
        let mid_y = screen_to_world_y(screen_top + SMB_TILE_PX * 0.5);
        let mut row_bits = 0_u64;
        for (dc, &tile) in tile_row[..visible_cols].iter().enumerate() {
            match classify_metatile(tile) {
                SmbTileKind::Solid => {
                    row_bits |= 1_u64 << dc;
                }
                SmbTileKind::Spring => {
                    row_bits |= 1_u64 << dc;
                    // Emit once per 2-tile vertical spring (top tile `$67`) so
                    // mandatory springs (2-1, 6-3, 7-1, 8-2) stand out from static walls.
                    if tile == 0x67 && spring_len < spring_buf.len() {
                        spring_buf[spring_len] = Vec2::new((dc as f32 + 0.5) * SMB_TILE_PX, mid_y);
                        spring_len += 1;
                    }
                }
                SmbTileKind::ExitPipe => {
                    row_bits |= 1_u64 << dc;
                    let pos = Vec2::new((dc as f32 + 0.5) * SMB_TILE_PX, mid_y);
                    if exit_pipe_pos.is_none_or(|p| pos.x > p.x) {
                        exit_pipe_pos = Some(pos);
                    }
                }
                SmbTileKind::Axe => {
                    // ROM `$DF96`/`$DD9C` treats `$C5` as solid on side/head collision
                    // while triggering castle victory on feet collision (`$DD26`).
                    row_bits |= 1_u64 << dc;
                    goal_pos = Some(Vec2::new((dc as f32 + 0.5) * SMB_TILE_PX, mid_y));
                }
                SmbTileKind::Empty => {}
                SmbTileKind::Coin => {
                    if coin_len < coin_buf.len() {
                        coin_buf[coin_len] = Vec2::new((dc as f32 + 0.5) * SMB_TILE_PX, mid_y);
                        coin_len += 1;
                    }
                }
                SmbTileKind::Goal => {
                    let pos = Vec2::new((dc as f32 + 0.5) * SMB_TILE_PX, mid_y);
                    if prefer_flagpole_tile(goal_pos, pos) {
                        goal_pos = Some(pos);
                    }
                }
            }
        }
        solid_rows[grid_row] = row_bits;
    }

    // Deduplicate dynamic compressing springs (`0x32`) against static `$67` landmarks.
    for &sp in snapshot.extra_springs() {
        if spring_len < spring_buf.len()
            && !spring_buf[..spring_len].iter().any(|&existing| {
                (existing.x - sp.x).abs() < 12.0 && (existing.y - sp.y).abs() < 40.0
            })
        {
            spring_buf[spring_len] = sp;
            spring_len += 1;
        }
    }

    // Emit `ObjectKind::ClockExit` only once an explicit waypoint falls inside the
    // actual visible tile window, matching native flagpole/axe/pipe visibility.
    let visible_waypoint = snapshot
        .waypoint
        .filter(|wp| wp.x >= 0.0 && wp.x <= (visible_cols as f32) * SMB_TILE_PX);
    let goal_pos = visible_waypoint.or_else(|| {
        if snapshot.waypoint.is_some() {
            None
        } else {
            goal_pos.or(exit_pipe_pos)
        }
    });
    let grid = TileGrid {
        origin_x: 0.0,
        origin_y: 0.0,
        tile_size: SMB_TILE_PX,
        cols: visible_cols,
        rows: SMB_GRID_ROWS,
        solid_rows,
    };

    // Prioritize level goal, hazards, and power-ups ahead of springs and coins so
    // coin-rich rooms never evict lethal threats from the 64-entry object buffer.
    if let Some(gp) = goal_pos {
        push_obj(NesObject {
            kind: ObjectKind::ClockExit,
            position: gp,
            velocity: Vec2::ZERO,
            radius: 8.0,
            hazard_radius: 0.0,
            hazard_enabled: false,
            active_frame: false,
        });
    }
    for h in snapshot.hazards() {
        push_obj(NesObject {
            kind: ObjectKind::OtherSolid,
            position: h.position,
            velocity: h.velocity,
            radius: h.radius,
            hazard_radius: h.hazard_radius,
            hazard_enabled: true,
            active_frame: false,
        });
    }
    for p in snapshot.powerups() {
        push_obj(NesObject {
            kind: ObjectKind::Planet,
            position: p.position,
            velocity: p.velocity,
            radius: p.radius,
            hazard_radius: 0.0,
            hazard_enabled: false,
            active_frame: false,
        });
    }
    for &spring_pos in &spring_buf[..spring_len] {
        push_obj(NesObject {
            kind: ObjectKind::ClockEntrance,
            position: spring_pos,
            velocity: Vec2::ZERO,
            radius: 8.0,
            hazard_radius: 0.0,
            hazard_enabled: false,
            active_frame: true,
        });
    }
    for &coin_pos in &coin_buf[..coin_len] {
        push_obj(NesObject {
            kind: ObjectKind::ClockEntrance,
            position: coin_pos,
            velocity: Vec2::ZERO,
            radius: 8.0,
            hazard_radius: 0.0,
            hazard_enabled: false,
            active_frame: false,
        });
    }

    let player = snapshot.player;
    // Honest objective direction: once an explicit 2D waypoint is inside the
    // visible tile window, report its exact `(x, y)` (matching visible
    // flagpoles/axes/pipes); while off-screen, expose only horizontal
    // direction at neutral height `player.position.y` so distant target Y never
    // leaks before scrolling into view.
    let goal = if let Some(wp) = visible_waypoint {
        wp
    } else if let Some(wp) = snapshot.waypoint {
        let dir = if wp.x >= player.position.x { 1.0 } else { -1.0 };
        Vec2::new(
            player.position.x + dir * 12.0 * SMB_TILE_PX,
            player.position.y,
        )
    } else {
        goal_pos
            .unwrap_or_else(|| Vec2::new(player.position.x + 12.0 * SMB_TILE_PX, player.position.y))
    };

    let state = NesSelfState {
        origin: player.position,
        velocity: player.velocity,
        goal,
        goal_velocity: Vec2::ZERO,
        gravity: Vec2::new(
            0.0,
            if player.underwater {
                -8.0 * SMB_BODY_LENGTH_PX
            } else {
                -32.0 * SMB_BODY_LENGTH_PX
            },
        ),
        remaining_seconds: player.remaining_seconds,
        health_fraction: player.form.health_fraction(),
        grounded: player.grounded,
        energy_fraction: 1.0,
        body_length: SMB_BODY_LENGTH_PX,
        sensor_range: NES_SENSOR_RANGE_PX,
        width: 14.0,
        height: if player.form.is_big() { 30.0 } else { 16.0 },
        // Live 2-2/7-2 swimming reaches `$0057 = $18` (90 px/s); dry run hits 150 px/s.
        top_speed: if player.underwater { 90.0 } else { 150.0 },
        jump_height: if player.underwater { 24.0 } else { 68.0 },
        can_run: true,
        can_dive: true,
        prev_controls,
    };
    encode_tile_grid_with_boxes_observation(
        &state,
        &grid,
        snapshot.moving_solids(),
        &obj_buf[..obj_len],
        out,
    )
}
