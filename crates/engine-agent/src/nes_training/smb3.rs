//! `NesGameAdapter` for user-supplied US NTSC *Super Mario Bros. 3* (Mapper 4 / MMC3) ROMs.
//!
//! No copyrighted ROM bytes are bundled in the repository. Callers supply their
//! own US NTSC *Super Mario Bros. 3* `.nes` file via `--rom <PATH>`,
//! `SPACEWARS_NES_SMB3_ROM`, or the Space-Wars `<config-dir>/roms/` library.
//!
//! Verified US NTSC *Super Mario Bros. 3* (PRG1) RAM & PRG-RAM map:
//! - `$0012/$00FD`, `$0013/$00FC`: horizontal/vertical scroll (`Horz_Scroll_Hi/Lo`, `Vert_Scroll_Hi/Lo`)
//! - `$0014`: `Level_ExitToMap` (non-zero when exiting stage to World Map)
//! - `$001E`: `Map_EnterSpecial` (`0` normal panel, `2` World 1–7 Airship)
//! - `$0022`: `Horz_Scroll_Max` (rightmost horizontal camera screen index, Bank 8 `$B185`)
//! - `$0061/$0062`: current stage/sub-area tile layout pointer (`Level_LayPtr_AddrL/H`)
//! - `$0065/$0066`: current stage/sub-area object list pointer (`Level_ObjPtr_AddrL/H`)
//! - `$0075/$0077/$0079`: on World Map, Mario's `(Map_Y, Map_Screen, Map_X)` (`$75,X`, `$77,X`, `$79,X`)
//! - `$0075/$0090`, `$0087/$00A2`: in-stage Player world X (`XHi/XLo`) and Y (`YHi/YLo`)
//! - `$0076..$007D` / `$0091..$0098`, `$0088..$008F` / `$00A3..$00AA`: 8 Object slots world X/Y
//! - `$007F..$0086`: 8 Object slots `Objects_Var1` (Koopaling stomp count `0..=3`, Chest `$52` opened flag)
//! - `$0087/$00A2`: in-stage Player world Y (`YHi/YLo`)
//! - `$009A..$00A1`: 8 Object slots `Objects_Var4` (Boom Boom phase `2..=5`, Fortress Orb `$4A` grabbed, Bowser phase `0..=5`)
//! - `$00BD/$00CF`: Player X/Y velocity (signed 1/16 px/frame)
//! - `$00BE..$00C5` / `$00D0..$00D7`: 8 Object slots X/Y velocity (signed 1/16 px/frame)
//! - `$00CE`: `Level_HaltGame`
//! - `$00D8`: `Player_InAir` (`0` grounded)
//! - `$00D9..$00E0`: 8 Object slots `Objects_Var5` (Goal Card `$41` grabbed phase `0` waiting, `!= 0` celebration)
//! - `$00EB`: `Player_Spawned` (non-zero once Bank 8 `$A23D` initializes spawn/suit)
//! - `$00ED`: `Player_Suit` (`0` Small, `1` Super, `2` Fire, `3` Leaf, `4` Frog, `5` Tanooki, `6` Hammer)
//! - `$00EF`: `Player_FlipBits` (`$40` facing right)
//! - `$00F1`: `Player_IsDying` (`0` alive, `1/2/3` dying/time-up)
//! - `$0100`: `StackArea` (`$C0` active game/map loop)
//! - `$0376`: `Level_Paused`
//! - `$03DD`: `Player_Power` (P-meter `0..=$7F`)
//! - `$03DE`: `Level_JctCtl` (pipe/door sub-area transition active)
//! - `$03EF`: `Level_7Vertical` (`0` horizontal 15×27×16, non-zero vertical 16×15×16)
//! - `$0518..$051F`: 8 Object slots countdown timer (Bowser Phase 5 unlocks Princess Door at `0`)
//! - `$0552/$0553`: hurt invulnerability / Starman invulnerability timers
//! - `$0560`: `Level_TileGroup` (Bank 8 `$A82D`/`$BC35` enterable door/pipe tile rules)
//! - `$0563/$056B/$056E/$056F/$0571/$0575/$0577`: slide, vine-climb, fly-time, duck, halt-tick, swim, Kuribo shoe
//! - `$0567`: `Level_PSwitchCnt` (P-switch timer; swaps coins `$40` and bricks `$67/$66/$05`)
//! - `$0580`: `Level_AScrlConfig` (non-zero on autoscrolling stages)
//! - `$05BF..$05C6` / `$05C9..$05D0` / `$05D3..$05DA` / `$05DD..$05E4`: 8 `SpecialObj` YLo / XLo / VY / VX (1/16 px/frame)
//! - `$05EE..$05F0`: stage countdown timer digits (hundreds, tens, ones)
//! - `$0661..$0668`: `Objects_State` (`0` empty, `1` init, `2` active, `4` stunned/shell, `5` held, `3/6/7/8` dead/poof)
//! - `$0671..$0678`: `Objects_ID` (stomp immunity from bank-local `$A120,Y` bit `$20` in Banks 1–5)
//! - `$06A4`: `Player_IsHolding` (carrying shell / P-switch / white block)
//! - `$070A`: `Level_Tileset` (`0` World Map, `1..=14` excluding `7` action stages, `7` Toad House, `15` Spade)
//! - `$0713`: `Map_ReturnStatus` (`0` cleared stage, non-zero died/aborted)
//! - `$0726/$0727/$0729`: `Player_Current`, `World_Num` (`0..=7`), `Map_Operation` (`0x0D` idle)
//! - `$0736`: `Player_Lives`
//! - `$073C`: `Map_EnterKingRoom` (set on Airship clear to enter King cutscene)
//! - `$0746`: `Map_Power_Disp` (World Map carried suit)
//! - `$078D`: Bowser defeated / Princess rescue ending trigger
//! - `$07BD`: Airship boss/wand end state (`0` live Koopaling, `1` fleeing, `2` Wand live, `>=3` Wand grabbed)
//! - PRG-RAM `$6000..$794F` (`prg_ram[0..0x1950]`): live decoded metatile map
//! - PRG-RAM `$7CF1`: Treasure Chest end-stage countdown timer
//! - PRG-RAM `$7CF6..$7CFD`: `Objects_Health` (Koopaling `$0A->0`, Boom Boom `$25->$20`, Bowser `$22->0`)
//! - PRG-RAM `$7D00..$7D3F`: World Map cleared-stage bitfield
//! - PRG-RAM `$7D80..$7D9A`: Player 1 World Map inventory (Warp Whistles `0x0C` disallowed; Hammer `0x0B` preserved)
//! - PRG-RAM `$7E94..$7E9B`: live per-quadrant tile solidity thresholds (`[0..4]` top-solid, `[4..8]` all-solid)
//! - PRG-RAM `$7EEB/$7EF9/$7F07/$7F15`: World Map object Y, X, Screen, Type (`2` = Airship)
//! - PRG-RAM `$7FC6..$7FCD` / `$7FD5..$7FDC`: 8 `SpecialObj` projectile IDs and YHi
//!
//! Action gameplay is 100% controller-only. Mario always starts Small naturally,
//! Warp Whistles are disallowed, and the harness navigates the World Map between
//! stages on multi-stage tiers (`Smb3World1`, `Smb3FullGame`) while preserving
//! Mario's carried power-up suit naturally across cleared stages.

use super::{
    NesGameAdapter,
    polar::{
        MAX_TILE_GRID_ROWS, NES_SENSOR_RANGE_PX, NesObject, NesSelfState, SolidBox, TileGrid,
        encode_tile_grid_with_boxes_observation,
    },
};
use crate::creature_task::{CreatureAction, CreatureTickSample};
use engine_common::{
    ClockDuckOutcome, NativeVideoCrop, NesSmb3CoursePattern, ViewerGoalMarker, ViewerGoalOverlay,
    brain_controls::{CreatureControls, Smb3Controls},
};
use engine_core::Vec2;
use engine_nes::{
    CartridgeIdentity, CartridgeImage, ControllerButtons, FRAME_HEIGHT, FRAME_WIDTH, FrameInput,
    NesMachine,
};
use engine_rapier::world::polar::policy::{CreatureObservation, ObjectKind, SMB3_EXTRA_FEATURES};
use scenario_clock::duck_training::DuckProgress;
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, RwLock},
};

pub const ENV_SMB3_ROM: &str = "SPACEWARS_NES_SMB3_ROM";
pub const SMB3_BODY_LENGTH_PX: f32 = 24.0;
const SMB3_TILE_PX: f32 = 16.0;
const SMB3_GRID_COLS: usize = 18;
const SMB3_GRID_ROWS: usize = 17;
const SMB3_HORZ_WORLD_H: f32 = 27.0 * SMB3_TILE_PX; // 432 px (27 rows)
const SMB3_VERT_WORLD_H: f32 = 16.0 * 15.0 * SMB3_TILE_PX; // 3840 px (16 screens * 240 px)
const SMB3_CHECKPOINT_PX: u32 = 256;
const SMB3_SUBAREA_BONUS_PX: u32 = 256;
const SMB3_BOSS_HIT_PX: u32 = 160;
const SMB3_STAGE_CLEAR_BONUS_PX: u32 = 512;
const MAX_ROM_BYTES: u64 = 16 * 1024 * 1024;
const BOOT_MAX_FRAMES: usize = 1_600;
const SMB3_INTERNAL_HEADER: &[u8] = b"SUPER MARIO 3";
const BANK_OBJECT_SPLIT: [u8; 5] = [0x00, 0x24, 0x48, 0x6c, 0x90];
const BANK_LOCAL_STOMP_ATTR_OFFSET: usize = 0x0120;
const PRG_BANK_SIZE: usize = 0x2000;
const BANK8_PIPE_FLAGS_OFFSET: usize = 8 * PRG_BANK_SIZE + 0x1c35;

pub const SMB3_VISIBLE_CROP: NativeVideoCrop = NativeVideoCrop {
    x: 0,
    y: 8,
    width: FRAME_WIDTH as u32,
    height: (FRAME_HEIGHT - 16) as u32,
};

// CPU RAM addresses ($0000..$07FF).
const ADDR_CAM_X_HI: usize = 0x0012;
const ADDR_EXIT_TO_MAP: usize = 0x0014;
const ADDR_MAP_ENTER_SPECIAL: usize = 0x001e;
const ADDR_HORZ_SCROLL_MAX: usize = 0x0022;
const ADDR_REAL_LAY_PTR_LO: usize = 0x0061;
const ADDR_REAL_LAY_PTR_HI: usize = 0x0062;
const ADDR_LAY_PTR_LO: usize = 0x0065;
const ADDR_LAY_PTR_HI: usize = 0x0066;
const ADDR_MAP_PLAYER_Y: usize = 0x0075;
const ADDR_PLAYER_X_HI: usize = 0x0075;
const ADDR_OBJ_X_HI: usize = 0x0076;
const ADDR_MAP_PLAYER_SCR: usize = 0x0077;
const ADDR_MAP_PLAYER_X: usize = 0x0079;
const ADDR_OBJ_VAR1: usize = 0x007f;
const ADDR_PLAYER_Y_HI: usize = 0x0087;
const ADDR_OBJ_Y_HI: usize = 0x0088;
const ADDR_PLAYER_X_LO: usize = 0x0090;
const ADDR_OBJ_X_LO: usize = 0x0091;
const ADDR_OBJ_VAR4: usize = 0x009a;
const ADDR_PLAYER_Y_LO: usize = 0x00a2;
const ADDR_OBJ_Y_LO: usize = 0x00a3;
const ADDR_PLAYER_VX: usize = 0x00bd;
const ADDR_OBJ_VX: usize = 0x00be;
const ADDR_PLAYER_VY: usize = 0x00cf;
const ADDR_OBJ_VY: usize = 0x00d0;
const ADDR_PLAYER_IN_AIR: usize = 0x00d8;
const ADDR_OBJ_VAR5: usize = 0x00d9;
const ADDR_PLAYER_SPAWNED: usize = 0x00eb;
const ADDR_PLAYER_SUIT: usize = 0x00ed;
const ADDR_PLAYER_FLIP: usize = 0x00ef;
const ADDR_PLAYER_DYING: usize = 0x00f1;
const ADDR_CAM_X_LO: usize = 0x00fd;
const ADDR_STACK100: usize = 0x0100;
const ADDR_LEVEL_PAUSED: usize = 0x0376;
const ADDR_PLAYER_POWER: usize = 0x03dd;
const ADDR_LEVEL_JCT_CTL: usize = 0x03de;
const ADDR_LEVEL_VERTICAL: usize = 0x03ef;
const ADDR_OBJ_TIMER: usize = 0x0518;
const ADDR_PLAYER_INVULN: usize = 0x0552;
const ADDR_PLAYER_STAR: usize = 0x0553;
const ADDR_TILE_GROUP: usize = 0x0560;
const ADDR_PLAYER_SLIDE: usize = 0x0563;
const ADDR_LEVEL_EVENT: usize = 0x0566;
const ADDR_PSWITCH_CNT: usize = 0x0567;
const ADDR_PLAYER_IN_VINE: usize = 0x056b;
const ADDR_PLAYER_FLY_TIME: usize = 0x056e;
const ADDR_PLAYER_DUCK: usize = 0x056f;
const ADDR_PLAYER_HALT_TICK: usize = 0x0571;
const ADDR_PLAYER_IN_WATER: usize = 0x0575;
const ADDR_PLAYER_KURIBO: usize = 0x0577;
const ADDR_ASCRL_CONFIG: usize = 0x0580;
const ADDR_SPECIAL_Y_LO: usize = 0x05bf;
const ADDR_SPECIAL_X_LO: usize = 0x05c9;
const ADDR_SPECIAL_VY: usize = 0x05d3;
const ADDR_SPECIAL_VX: usize = 0x05dd;
const ADDR_TIMER_HUNDREDS: usize = 0x05ee;
const ADDR_TIMER_TENS: usize = 0x05ef;
const ADDR_TIMER_ONES: usize = 0x05f0;
const ADDR_OBJ_STATE: usize = 0x0661;
const ADDR_OBJ_ID: usize = 0x0671;
const ADDR_PLAYER_HOLDING: usize = 0x06a4;
const ADDR_LEVEL_TILESET: usize = 0x070a;
const ADDR_MAP_RETURN_STATUS: usize = 0x0713;
const ADDR_PLAYER_CURRENT: usize = 0x0726;
const ADDR_WORLD_NUM: usize = 0x0727;
const ADDR_MAP_OPERATION: usize = 0x0729;
const ADDR_PLAYER_LIVES: usize = 0x0736;
const ADDR_MAP_ENTER_KING: usize = 0x073c;
const ADDR_BOWSER_DEFEATED: usize = 0x078d;
const ADDR_AIRSHIP_END_STATE: usize = 0x07bd;

// PRG-RAM offsets relative to $6000.
const WRAM_CHEST_END_TIMER_OFF: usize = 0x1cf1;
const WRAM_OBJ_HEALTH_OFF: usize = 0x1cf6;
const WRAM_MAP_COMPLETIONS_START: u16 = 0x7d00;
const WRAM_MAP_COMPLETIONS_LEN: u16 = 0x0040;
const WRAM_INVENTORY_P1_START: u16 = 0x7d80;
const WRAM_INVENTORY_P1_LEN: u16 = 28;
const WRAM_TILE_ATTR_OFF: usize = 0x1e94;
const WRAM_MAP_OBJ_Y_ADDR: u16 = 0x7eeb;
const WRAM_MAP_OBJ_X_ADDR: u16 = 0x7ef9;
const WRAM_MAP_OBJ_SCR_ADDR: u16 = 0x7f07;
const WRAM_MAP_OBJ_TYPE_ADDR: u16 = 0x7f15;
const WRAM_MAP_OBJ_COUNT: u16 = 14;
const WRAM_SPECIAL_ID_OFF: usize = 0x1fc6;
const WRAM_SPECIAL_Y_HI_OFF: usize = 0x1fd5;

const ITEM_WARP_WHISTLE: u8 = 0x0c;
const SPECIAL_ID_MAGIC_WAND: u8 = 0x10;
const STACK100_ACTIVE: u8 = 0xc0;
const OBJECT_SLOTS: usize = 8;
const SPECIAL_SLOTS: usize = 8;

/// Verified Bank 12 World Map stage panel descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Smb3StageSpec {
    pub label: &'static str,
    /// 0-based world (`0..=7` for Worlds 1–8).
    pub world: u8,
    /// World Map horizontal screen index (`0..=3`).
    pub screen: u8,
    /// World Map pixel X (`$00..=$F0`, aligned to `$10`).
    pub x: u8,
    /// World Map pixel Y (`$20..=$A0`, aligned to `$10`).
    pub y: u8,
    /// World Map object trigger type (`0` = static panel entered via `A`;
    /// `2` = World 1–7 Airship via Bank 12 `$B2A1`; `0x0D` = World 7 Piranha
    /// Traps & World 8 Tanks/Ship/Hand/Airship entered via Map Object `$7F15`).
    pub map_object_type: u8,
    /// Expected Bank 12 `Level_Tileset` (`$070A`) on initial stage entry.
    pub expected_tileset: u8,
    /// Expected Bank 12 `Level_LayPtr` (`$0065/$0066`) on initial stage entry.
    pub expected_lay_ptr: u16,
}

const fn panel(
    label: &'static str,
    world: u8,
    screen: u8,
    x: u8,
    y: u8,
    expected_tileset: u8,
    expected_lay_ptr: u16,
) -> Smb3StageSpec {
    Smb3StageSpec {
        label,
        world,
        screen,
        x,
        y,
        map_object_type: 0,
        expected_tileset,
        expected_lay_ptr,
    }
}

const fn map_obj_panel(
    label: &'static str,
    world: u8,
    screen: u8,
    x: u8,
    y: u8,
    expected_tileset: u8,
    expected_lay_ptr: u16,
) -> Smb3StageSpec {
    Smb3StageSpec {
        label,
        world,
        screen,
        x,
        y,
        map_object_type: 0x0d,
        expected_tileset,
        expected_lay_ptr,
    }
}

const fn airship(
    label: &'static str,
    world: u8,
    x: u8,
    y: u8,
    expected_lay_ptr: u16,
) -> Smb3StageSpec {
    Smb3StageSpec {
        label,
        world,
        screen: 0,
        x,
        y,
        map_object_type: 2,
        expected_tileset: 0x0a,
        expected_lay_ptr,
    }
}

/// All 90 authentic playable action stages across Worlds 1–8 verified directly
/// from US NTSC *Super Mario Bros. 3* Bank 12 World Map panel & Airship tables
/// (excluding Toad Houses, Spade panels, roaming Hammer Bros arenas, Pipe
/// junctions, and King's Castle cutscene rooms).
pub const SMB3_STAGES: &[Smb3StageSpec] = &[
    // World 1: Grass Land (0..8)
    panel("1-1", 0, 0, 0x40, 0x20, 0x01, 0xc527),
    panel("1-2", 0, 0, 0x80, 0x20, 0x03, 0xc6aa),
    panel("1-3", 0, 0, 0xa0, 0x20, 0x01, 0xc2ee),
    panel("1-4", 0, 0, 0xa0, 0x40, 0x04, 0xcc33),
    panel("1-F", 0, 0, 0x60, 0x60, 0x02, 0xd32b),
    panel("1-5", 0, 0, 0x40, 0xa0, 0x0e, 0xc92b),
    panel("1-6", 0, 0, 0x80, 0xa0, 0x04, 0xcc0d),
    airship("1-Airship", 0, 0x40, 0x20, 0xd6ea),
    // World 2: Desert Land (8..17)
    panel("2-1", 1, 0, 0x40, 0x60, 0x09, 0xd189),
    panel("2-2", 1, 0, 0x80, 0x20, 0x03, 0xc895),
    panel("2-F", 1, 0, 0x80, 0x60, 0x09, 0xd222),
    panel("2-3", 1, 0, 0xc0, 0x40, 0x09, 0xd1f0),
    panel("2-Quicksand", 1, 1, 0x00, 0x40, 0x03, 0xc843),
    panel("2-4", 1, 1, 0x20, 0x20, 0x09, 0xd25f),
    panel("2-5", 1, 1, 0x00, 0x80, 0x09, 0xd1c1),
    panel("2-Pyramid", 1, 1, 0x40, 0x80, 0x09, 0xd0f7),
    airship("2-Airship", 1, 0x40, 0x60, 0xd71c),
    // World 3: Water Land (17..29)
    panel("3-1", 2, 0, 0x40, 0x80, 0x06, 0xce25),
    panel("3-2", 2, 0, 0x40, 0x40, 0x04, 0xca23),
    panel("3-3", 2, 0, 0x80, 0x20, 0x01, 0xc58e),
    panel("3-F1", 2, 0, 0x80, 0x60, 0x02, 0xd393),
    panel("3-4", 2, 0, 0xc0, 0x40, 0x0e, 0xc9b3),
    panel("3-5", 2, 0, 0xc0, 0x80, 0x06, 0xcdeb),
    panel("3-6", 2, 1, 0x00, 0x20, 0x04, 0xca63),
    panel("3-7", 2, 1, 0x40, 0x20, 0x01, 0xc46e),
    panel("3-F2", 2, 1, 0x60, 0x40, 0x02, 0xd362),
    panel("3-8", 2, 1, 0x00, 0x40, 0x0e, 0xc954),
    panel("3-9", 2, 1, 0x20, 0x60, 0x01, 0xc38f),
    airship("3-Airship", 2, 0x40, 0x80, 0xd757),
    // World 4: Giant Land (29..38)
    panel("4-1", 3, 1, 0xc0, 0x80, 0x0b, 0xce97),
    panel("4-2", 3, 1, 0xc0, 0x40, 0x0b, 0xcf14),
    panel("4-3", 3, 1, 0x80, 0x40, 0x0b, 0xcf0c),
    panel("4-F1", 3, 1, 0x40, 0x40, 0x02, 0xd528),
    panel("4-4", 3, 1, 0x40, 0x80, 0x0b, 0xcfb9),
    panel("4-5", 3, 0, 0xc0, 0x80, 0x0b, 0xcfec),
    panel("4-6", 3, 0, 0xc0, 0x40, 0x01, 0xc257),
    panel("4-F2", 3, 0, 0xe0, 0x60, 0x02, 0xd508),
    airship("4-Airship", 3, 0xc0, 0x80, 0xd798),
    // World 5: Sky Land (38..51)
    panel("5-1", 4, 0, 0x20, 0x40, 0x01, 0xc3e2),
    panel("5-2", 4, 0, 0x40, 0x20, 0x0e, 0xc8be),
    panel("5-3", 4, 0, 0x80, 0x20, 0x01, 0xc006),
    panel("5-F1", 4, 0, 0x40, 0x60, 0x02, 0xd3d0),
    panel("5-Tower", 4, 0, 0xc0, 0x40, 0x02, 0xd4ec),
    panel("5-4", 4, 1, 0xa0, 0x60, 0x0d, 0xd039),
    panel("5-5", 4, 1, 0xe0, 0x40, 0x04, 0xcb0a),
    panel("5-6", 4, 1, 0xe0, 0xa0, 0x0d, 0xcf40),
    panel("5-7", 4, 1, 0xc0, 0x80, 0x0d, 0xcedd),
    panel("5-F2", 4, 1, 0x80, 0x80, 0x02, 0xd2b4),
    panel("5-8", 4, 1, 0x80, 0xa0, 0x0d, 0xce70),
    panel("5-9", 4, 1, 0x60, 0xa0, 0x0d, 0xcf7b),
    airship("5-Airship", 4, 0x40, 0x20, 0xd6a6),
    // World 6: Ice Land (51..65)
    panel("6-1", 5, 0, 0x60, 0x60, 0x0c, 0xcbc2),
    panel("6-2", 5, 0, 0xa0, 0x40, 0x0c, 0xcb52),
    panel("6-3", 5, 0, 0xc0, 0x80, 0x0c, 0xca8e),
    panel("6-F1", 5, 0, 0xa0, 0x60, 0x02, 0xd4b0),
    panel("6-4", 5, 1, 0x00, 0x80, 0x0c, 0xcc6b),
    panel("6-5", 5, 1, 0x40, 0xa0, 0x0c, 0xcad3),
    panel("6-6", 5, 1, 0x40, 0x60, 0x0c, 0xcce0),
    panel("6-F2", 5, 1, 0x80, 0x60, 0x0c, 0xcaab),
    panel("6-7", 5, 1, 0xc0, 0x80, 0x0c, 0xcd17),
    panel("6-8", 5, 1, 0xc0, 0x60, 0x0e, 0xc9e5),
    panel("6-9", 5, 2, 0x00, 0x40, 0x0c, 0xcd2d),
    panel("6-10", 5, 2, 0x40, 0x80, 0x0c, 0xcce8),
    panel("6-F3", 5, 2, 0x20, 0x60, 0x02, 0xd470),
    airship("6-Airship", 5, 0x60, 0x60, 0xd7e5),
    // World 7: Pipe Land (65..79)
    panel("7-1", 6, 0, 0x20, 0x50, 0x01, 0xc24d),
    panel("7-2", 6, 0, 0x30, 0x90, 0x09, 0xd104),
    panel("7-3", 6, 0, 0xe0, 0x90, 0x03, 0xc6f3),
    panel("7-4", 6, 0, 0xa0, 0x70, 0x01, 0xc3dd),
    panel("7-5", 6, 1, 0x00, 0x70, 0x01, 0xc556),
    panel("7-F1", 6, 0, 0xf0, 0x30, 0x02, 0xd4e4),
    map_obj_panel("7-Piranha1", 6, 0, 0xd0, 0x50, 0x05, 0xd07c),
    panel("7-6", 6, 1, 0x30, 0x30, 0x01, 0xc3d8),
    panel("7-7", 6, 1, 0x60, 0x30, 0x01, 0xc252),
    panel("7-8", 6, 1, 0xa0, 0x50, 0x01, 0xc32d),
    panel("7-9", 6, 1, 0x80, 0x70, 0x09, 0xd15a),
    panel("7-F2", 6, 1, 0xc0, 0x70, 0x02, 0xd41b),
    map_obj_panel("7-Piranha2", 6, 1, 0xc0, 0x90, 0x05, 0xd068),
    airship("7-Airship", 6, 0xa0, 0x70, 0xd814),
    // World 8: Dark Land (79..90)
    map_obj_panel("8-Tank1", 7, 0, 0x40, 0x70, 0x0a, 0xd96f),
    map_obj_panel("8-Ship", 7, 0, 0x80, 0x70, 0x0a, 0xd8cc),
    map_obj_panel("8-Hand1", 7, 1, 0x60, 0x70, 0x0b, 0xd0c1),
    map_obj_panel("8-Hand2", 7, 1, 0x80, 0x70, 0x0b, 0xd093),
    map_obj_panel("8-Hand3", 7, 1, 0xa0, 0x70, 0x0b, 0xd0b0),
    map_obj_panel("8-Airship", 7, 1, 0x40, 0x50, 0x0a, 0xd867),
    panel("8-1", 7, 2, 0x40, 0x70, 0x01, 0xc424),
    panel("8-2", 7, 2, 0x20, 0x90, 0x0e, 0xc8ff),
    panel("8-F", 7, 2, 0x80, 0x70, 0x02, 0xd551),
    map_obj_panel("8-Tank2", 7, 3, 0x40, 0x70, 0x0a, 0xd91c),
    panel("8-Bowser", 7, 3, 0xc0, 0x70, 0x02, 0xd5cd),
];

/// Stage indices into [`SMB3_STAGES`] for World 1 core action stages (Tier 1).
const W1_CORE_POOL: &[usize] = &[0, 1, 2, 5, 6]; // 1-1, 1-2, 1-3, 1-5, 1-6
/// Stage indices into [`SMB3_STAGES`] for World 1 autoscroll & boss stages (Tier 2).
const W1_BOSS_POOL: &[usize] = &[3, 4, 7]; // 1-4, 1-F, 1-Airship
/// Ordered 8-stage continuous World 1 gauntlet (Tier 3).
const W1_FULL_ROUTE: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 7];
/// Ordered 40-stage warpless campaign across all 8 Worlds ending at Bowser's Castle (Tier 9).
const FULL_CAMPAIGN_ROUTE: [usize; NesSmb3CoursePattern::FULL_CAMPAIGN_STAGE_COUNT as usize] = [
    // World 1 (6)
    0, 1, 2, 4, 5, 7, // 1-1, 1-2, 1-3, 1-F, 1-5, 1-Airship
    // World 2 (5)
    8, 9, 10, 15, 16, // 2-1, 2-2, 2-F, 2-Pyramid, 2-Airship
    // World 3 (5)
    17, 19, 20, 25, 28, // 3-1, 3-3, 3-F1, 3-F2, 3-Airship
    // World 4 (5)
    29, 30, 32, 36, 37, // 4-1, 4-2, 4-F1, 4-F2, 4-Airship
    // World 5 (5)
    38, 41, 42, 47, 50, // 5-1, 5-F1, 5-Tower, 5-F2, 5-Airship
    // World 6 (5)
    51, 54, 58, 63, 64, // 6-1, 6-F1, 6-F2, 6-F3, 6-Airship
    // World 7 (4)
    65, 70, 76, 78, // 7-1, 7-F1, 7-F2, 7-Airship
    // World 8 (5)
    79, 80, 85, 87, 89, // 8-Tank1, 8-Ship, 8-1, 8-F, 8-Bowser
];

/// Returns the ordered list of [`SMB3_STAGES`] indices for a curriculum tier and seed.
pub fn stage_sequence_for_case(pattern: NesSmb3CoursePattern, seed: u64) -> Vec<usize> {
    let mixed = NesSmb3CoursePattern::mix_seed(seed) as usize;
    match pattern {
        NesSmb3CoursePattern::Smb3_1_1 => vec![0],
        NesSmb3CoursePattern::Smb3World1Core => vec![W1_CORE_POOL[mixed % W1_CORE_POOL.len()]],
        NesSmb3CoursePattern::Smb3World1Boss => vec![W1_BOSS_POOL[mixed % W1_BOSS_POOL.len()]],
        NesSmb3CoursePattern::Smb3World1 => W1_FULL_ROUTE.to_vec(),
        NesSmb3CoursePattern::Smb3World2 => vec![8 + (mixed % 9)],
        NesSmb3CoursePattern::Smb3World3 => vec![17 + (mixed % 12)],
        NesSmb3CoursePattern::Smb3World4 => vec![29 + (mixed % 9)],
        NesSmb3CoursePattern::Smb3Worlds5To6 => vec![38 + (mixed % 27)], // W5 (13) + W6 (14)
        NesSmb3CoursePattern::Smb3Worlds7To8 => vec![65 + (mixed % 25)], // W7 (14) + W8 (11)
        NesSmb3CoursePattern::Smb3FullGame => FULL_CAMPAIGN_ROUTE.to_vec(),
    }
}

/// Primary starting stage descriptor for a curriculum tier and seed.
pub fn start_stage_spec(pattern: NesSmb3CoursePattern, seed: u64) -> Smb3StageSpec {
    let seq = stage_sequence_for_case(pattern, seed);
    SMB3_STAGES[seq[0]]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NesSmb3Case {
    pub seed: u64,
    pub pattern: NesSmb3CoursePattern,
    pub entrance_right: bool,
    pub width: u16,
    pub height: u16,
}

impl NesSmb3Case {
    pub const fn seeded(seed: u64, pattern: NesSmb3CoursePattern, entrance_right: bool) -> Self {
        Self {
            seed,
            pattern,
            entrance_right,
            width: FRAME_WIDTH as u16,
            height: FRAME_HEIGHT as u16,
        }
    }

    pub const fn visit_ticks(self) -> u64 {
        self.pattern.visit_ticks()
    }
}

fn rom_slot() -> &'static RwLock<Option<Arc<CartridgeImage>>> {
    static ROM: OnceLock<RwLock<Option<Arc<CartridgeImage>>>> = OnceLock::new();
    ROM.get_or_init(|| RwLock::new(None))
}

/// Formats a `CartridgeIdentity` as a canonical `<bytes>:<fnv1a64>` string for
/// checkpoint persistence and remote-head verification.
pub fn format_rom_identity(id: CartridgeIdentity) -> String {
    format!("{}:{:016x}", id.byte_len, id.fnv1a64)
}

/// Checks that `image` matches an expected `rom_identity` fingerprint when present.
pub fn verify_rom_identity(image: &CartridgeImage, expected: &str) -> Result<(), String> {
    let actual = format_rom_identity(image.identity());
    if actual != expected {
        return Err(format!(
            "SMB3 ROM revision mismatch: run recorded {expected}, local ROM is {actual}"
        ));
    }
    Ok(())
}

/// Checks whether a parsed cartridge matches US NTSC *Super Mario Bros. 3*
/// (Mapper 4 MMC3, 256 KiB PRG, 128 KiB CHR-ROM, internal `"SUPER MARIO 3"` header).
pub fn is_smb3_cartridge(image: &CartridgeImage, _filename_hint: Option<&str>) -> bool {
    let meta = image.metadata();
    if meta.mapper != 4
        || meta.prg_rom_len != 262_144
        || meta.chr_rom_len != 131_072
        || meta.chr_is_ram
    {
        return false;
    }
    let prg = image.prg_rom();
    let tail = &prg[prg.len().saturating_sub(0x2000)..];
    tail.windows(SMB3_INTERNAL_HEADER.len())
        .any(|w| w == SMB3_INTERNAL_HEADER)
}

fn validate_smb3_cartridge(image: &CartridgeImage, source: &str) -> Result<(), String> {
    if !is_smb3_cartridge(image, None) {
        let meta = image.metadata();
        return Err(format!(
            "ROM {source} is not a supported US NTSC Super Mario Bros. 3 cartridge \
             (expected Mapper 4 MMC3, 256 KiB PRG, 128 KiB CHR-ROM with SUPER MARIO 3 header; \
             got mapper={}, prg={} bytes, chr={} bytes, chr_ram={})",
            meta.mapper, meta.prg_rom_len, meta.chr_rom_len, meta.chr_is_ram
        ));
    }
    Ok(())
}

/// Loads and parses an external `.nes` file without modifying process-global ROM state.
pub fn load_rom_path(path: &Path) -> Result<Arc<CartridgeImage>, String> {
    let meta = fs::metadata(path)
        .map_err(|e| format!("Could not read SMB3 ROM {}: {e}", path.display()))?;
    if meta.len() > MAX_ROM_BYTES {
        return Err(format!("SMB3 ROM {} exceeds 16 MiB limit", path.display()));
    }
    let bytes =
        fs::read(path).map_err(|e| format!("Could not read SMB3 ROM {}: {e}", path.display()))?;
    let image = CartridgeImage::parse(&bytes)
        .map_err(|e| format!("Invalid NES ROM {}: {e}", path.display()))?;
    Ok(Arc::new(image))
}

/// Loads an external `.nes` file and registers it as the process-level SMB3 training ROM.
pub fn register_rom_path(path: &Path) -> Result<Arc<CartridgeImage>, String> {
    let arc = load_rom_path(path)?;
    register_rom_image(Arc::clone(&arc));
    Ok(arc)
}

/// Registers an already-parsed cartridge image for SMB3 training or tests.
pub fn register_rom_image(image: Arc<CartridgeImage>) {
    *rom_slot().write().unwrap() = Some(image);
}

#[cfg(test)]
pub fn clear_registered_rom() {
    *rom_slot().write().unwrap() = None;
}

/// Scans `dir` for a US NTSC SMB3 `.nes` ROM, preferring exact identity matches.
pub fn discover_smb3_rom_in_dir_matching(
    dir: &Path,
    expected_identity: Option<&str>,
) -> Option<Arc<CartridgeImage>> {
    let entries = fs::read_dir(dir).ok()?;
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("nes"))
        })
        .collect();
    paths.sort();

    let mut fallback_match: Option<Arc<CartridgeImage>> = None;
    for path in paths {
        let Ok(image) = load_rom_path(&path) else {
            continue;
        };
        if !is_smb3_cartridge(&image, None) {
            continue;
        }
        if let Some(expected) = expected_identity {
            if format_rom_identity(image.identity()) == expected {
                return Some(image);
            }
            if fallback_match.is_none() {
                fallback_match = Some(image);
            }
        } else {
            return Some(image);
        }
    }
    fallback_match
}

pub fn discover_smb3_rom_in_dir(dir: &Path) -> Option<Arc<CartridgeImage>> {
    discover_smb3_rom_in_dir_matching(dir, None)
}

/// Resolves the SMB3 ROM for a specific run without mutating process-global state.
pub fn resolve_rom_for_run(
    explicit_path: Option<&Path>,
    saved_rom_path: Option<&Path>,
    expected_identity: Option<&str>,
) -> Result<Arc<CartridgeImage>, String> {
    let default_dir = super::smb::default_roms_dir();
    resolve_rom_for_run_in_dir(
        explicit_path,
        saved_rom_path,
        expected_identity,
        default_dir.as_deref(),
    )
}

pub(crate) fn resolve_rom_for_run_in_dir(
    explicit_path: Option<&Path>,
    saved_rom_path: Option<&Path>,
    expected_identity: Option<&str>,
    roms_dir: Option<&Path>,
) -> Result<Arc<CartridgeImage>, String> {
    let mut mismatch: Option<String> = None;

    if let Some(path) = explicit_path {
        let image = load_rom_path(path)?;
        validate_smb3_cartridge(&image, &path.display().to_string())?;
        if let Some(expected) = expected_identity {
            verify_rom_identity(&image, expected)?;
        }
        return Ok(image);
    }

    if let Some(path) = saved_rom_path
        && path.is_file()
    {
        let image = load_rom_path(path)?;
        validate_smb3_cartridge(&image, &path.display().to_string())?;
        match expected_identity {
            Some(expected) => match verify_rom_identity(&image, expected) {
                Ok(()) => return Ok(image),
                Err(err) => mismatch = Some(err),
            },
            None => return Ok(image),
        }
    }

    if let Ok(env_path) = env::var(ENV_SMB3_ROM) {
        let trimmed = env_path.trim();
        if !trimmed.is_empty() {
            let path = PathBuf::from(trimmed);
            let image = load_rom_path(&path)?;
            validate_smb3_cartridge(&image, &path.display().to_string())?;
            match expected_identity {
                Some(expected) => match verify_rom_identity(&image, expected) {
                    Ok(()) => return Ok(image),
                    Err(err) => mismatch = Some(err),
                },
                None => return Ok(image),
            }
        }
    }

    if let Some(image) = rom_slot().read().unwrap().as_ref().map(Arc::clone)
        && is_smb3_cartridge(&image, None)
    {
        match expected_identity {
            Some(expected) => match verify_rom_identity(&image, expected) {
                Ok(()) => return Ok(image),
                Err(err) => mismatch = Some(err),
            },
            None => return Ok(image),
        }
    }

    if let Some(dir) = roms_dir
        && let Some(image) = discover_smb3_rom_in_dir_matching(dir, expected_identity)
    {
        match expected_identity {
            Some(expected) => match verify_rom_identity(&image, expected) {
                Ok(()) => return Ok(image),
                Err(err) => mismatch = Some(err),
            },
            None => return Ok(image),
        }
    }

    if let Some(err) = mismatch {
        return Err(err);
    }

    let hint = roms_dir
        .map(|d| d.display().to_string())
        .unwrap_or_else(|| "<config-dir>/roms".into());
    Err(format!(
        "Super Mario Bros. 3 ROM not found. Place a US NTSC SMB3 .nes file in {hint}, \
         set {ENV_SMB3_ROM}, or pass --rom <PATH>."
    ))
}

/// Resolves the SMB3 ROM via the process-global slot, `SPACEWARS_NES_SMB3_ROM`,
/// or `<config-dir>/roms/`.
pub fn resolve_rom() -> Result<Arc<CartridgeImage>, String> {
    resolve_rom_for_run(None, None, None)
}

/// Lossless mapping of [`Smb3Controls`] onto the NES controller.
pub fn controls_to_buttons(controls: Smb3Controls) -> ControllerButtons {
    let mut buttons = ControllerButtons::NONE;
    if controls.move_x_milli < -250 {
        buttons |= ControllerButtons::LEFT;
    } else if controls.move_x_milli > 250 {
        buttons |= ControllerButtons::RIGHT;
    }
    if controls.move_y_milli > 250 {
        buttons |= ControllerButtons::UP;
    } else if controls.move_y_milli < -250 {
        buttons |= ControllerButtons::DOWN;
    }
    if controls.jump {
        buttons |= ControllerButtons::A;
    }
    if controls.action {
        buttons |= ControllerButtons::B;
    }
    buttons
}

#[inline]
pub fn is_action_tileset(tileset: u8) -> bool {
    (1..=14).contains(&tileset) && tileset != 7
}

/// Matches Bank 30 `$CB01`/`$CCD0` and Bank 31 `$F480`: active gameplay rooms
/// use `$0100` IRQ modes `$40`, `$60`, `$80` (vertical), `$A0` (moving ceiling /
/// fortress split), or `$C0` (standard horizontal), while `$00` (boot/transition)
/// and `$20` (bonus/ending/curtain) are non-playable.
#[inline]
pub(crate) fn is_smb3_active_stage_irq(stack100: u8) -> bool {
    matches!(stack100, 0x40 | 0x60 | 0x80 | 0xa0 | 0xc0)
}

/// Returns true when SMB3 is inside a guaranteed post-objective victory
/// celebration cutscene (Goal Card grabbed, Fortress Orb grabbed, Airship
/// Magic Wand grabbed, or Treasure Chest opened under generator event `$0566 == 7`)
/// where SMB3 locks out gameplay controls before `Level_ExitToMap` (`$0014`) fires.
#[inline]
pub(crate) fn is_smb3_guaranteed_clear_cutscene(ram: &[u8], prg_ram: &[u8]) -> bool {
    if ram[ADDR_LEVEL_TILESET] == 0x0a && ram[ADDR_AIRSHIP_END_STATE] >= 3 {
        return true;
    }
    // Bank 5 `$BCA3–$BCB2` uses `$7CF1` as the Treasure Chest end-stage countdown
    // only when `Level_Event ($0566) == 7`; Airship gameplay (`$0566 == 5`, Bank 5
    // `$BC4A–$BC5D`) reuses `$7CF1` as an ordinary timer and must not trigger this.
    if ram[ADDR_LEVEL_EVENT] == 7
        && prg_ram.get(WRAM_CHEST_END_TIMER_OFF).copied().unwrap_or(0) != 0
    {
        return true;
    }
    for slot in 0..OBJECT_SLOTS {
        if ram[ADDR_OBJ_STATE + slot] != 2 {
            continue;
        }
        match ram[ADDR_OBJ_ID + slot] {
            0x41 if ram[ADDR_OBJ_VAR5 + slot] != 0 => return true,
            0x4a if ram[ADDR_OBJ_VAR4 + slot] != 0 => return true,
            0x52 if ram[ADDR_OBJ_VAR1 + slot] != 0 => return true,
            _ => {}
        }
    }
    false
}

/// Returns true during any SMB3 victory or boss-defeat sequence where
/// `stall_ticks` should pause (including ROM-controllable Boom Boom explosion,
/// Koopaling fleeing, and Bowser pit-fall/unlock phases, as well as locked
/// post-objective celebrations) without suppressing live controller input during
/// phases where the ROM still lets Mario move.
#[inline]
pub(crate) fn is_smb3_victory_stall_paused(machine: &NesMachine) -> bool {
    let ram = machine.bus().ram();
    let prg_ram = machine.bus().cartridge().prg_ram();
    if is_smb3_guaranteed_clear_cutscene(ram, prg_ram) {
        return true;
    }
    if ram[ADDR_LEVEL_TILESET] == 0x0a && ram[ADDR_AIRSHIP_END_STATE] == 1 {
        return true;
    }
    for slot in 0..OBJECT_SLOTS {
        if ram[ADDR_OBJ_STATE + slot] != 2 {
            continue;
        }
        match ram[ADDR_OBJ_ID + slot] {
            // Boom Boom exploding for 128 frames before mutating into Orb $4A.
            0x4b | 0x4c if ram[ADDR_OBJ_VAR4 + slot] >= 5 => return true,
            // Bowser falling into pit / fanfare / timer tally / unlocking Princess Door.
            0x18 if matches!(ram[ADDR_OBJ_VAR4 + slot], 2..=4)
                || (ram[ADDR_OBJ_VAR4 + slot] == 5 && ram[ADDR_OBJ_TIMER + slot] != 0) =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

#[inline]
pub fn is_smb3_gameplay_active(machine: &NesMachine) -> bool {
    let ram = machine.bus().ram();
    let prg_ram = machine.bus().cartridge().prg_ram();
    is_action_tileset(ram[ADDR_LEVEL_TILESET])
        && is_smb3_active_stage_irq(ram[ADDR_STACK100])
        && ram[ADDR_PLAYER_SPAWNED] != 0
        && ram[ADDR_PLAYER_DYING] == 0
        && ram[ADDR_EXIT_TO_MAP] == 0
        && ram[ADDR_LEVEL_JCT_CTL] == 0
        && ram[ADDR_PLAYER_HALT_TICK] == 0
        && ram[ADDR_LEVEL_PAUSED] == 0
        && ram[ADDR_BOWSER_DEFEATED] == 0
        && !is_smb3_guaranteed_clear_cutscene(ram, prg_ram)
}

#[inline]
fn is_world_map_idle(machine: &NesMachine) -> bool {
    let ram = machine.bus().ram();
    ram[ADDR_LEVEL_TILESET] == 0
        && ram[ADDR_STACK100] == STACK100_ACTIVE
        && ram[ADDR_MAP_OPERATION] == 0x0d
}

#[inline]
pub fn matches_stage_identity(machine: &NesMachine, stage: Smb3StageSpec) -> bool {
    let ram = machine.bus().ram();
    let lay_ptr = u16::from(ram[ADDR_LAY_PTR_LO]) | (u16::from(ram[ADDR_LAY_PTR_HI]) << 8);
    ram[ADDR_WORLD_NUM] == stage.world
        && ram[ADDR_LEVEL_TILESET] == stage.expected_tileset
        && lay_ptr == stage.expected_lay_ptr
}

#[inline]
fn clear_map_objects(machine: &mut NesMachine) {
    let cart = machine.bus_mut().cartridge_mut();
    for i in 0..WRAM_MAP_OBJ_COUNT {
        cart.cpu_write(WRAM_MAP_OBJ_TYPE_ADDR + i, 0);
    }
    let ram = machine.bus_mut().ram_mut();
    ram[ADDR_MAP_ENTER_SPECIAL] = 0;
    for i in 0..usize::from(WRAM_MAP_OBJ_COUNT) {
        ram[0x0587 + i] = 0;
    }
}

#[inline]
pub(crate) fn strip_warp_whistles(machine: &mut NesMachine) {
    let cart = machine.bus_mut().cartridge_mut();
    for i in 0..WRAM_INVENTORY_P1_LEN {
        let addr = WRAM_INVENTORY_P1_START + i;
        if cart.prg_ram()[(addr - 0x6000) as usize] == ITEM_WARP_WHISTLE {
            cart.cpu_write(addr, 0);
        }
    }
}

/// Positions Mario on the World Map panel for `stage` (clearing conflicting
/// roaming map objects and placing an Airship map object for Worlds 1–7 Airships)
/// so pressing `A` makes SMB3 natively invoke `Map_PrepareLevel` (`$B0FF`).
fn stage_map_entry_prepare(machine: &mut NesMachine, stage: Smb3StageSpec) {
    strip_warp_whistles(machine);
    let cart = machine.bus_mut().cartridge_mut();
    for i in 0..WRAM_MAP_COMPLETIONS_LEN {
        cart.cpu_write(WRAM_MAP_COMPLETIONS_START + i, 0);
    }
    for i in 0..WRAM_MAP_OBJ_COUNT {
        cart.cpu_write(WRAM_MAP_OBJ_TYPE_ADDR + i, 0);
    }
    if stage.map_object_type != 0 {
        // Place World Map encounter object (2 = W1-7 Airship, 0x0D = Piranha/Tank/Ship/Hand/W8 Airship)
        // directly on Mario's coordinates so Bank 11 $B6B2 triggers native Map_PrepareLevel.
        cart.cpu_write(WRAM_MAP_OBJ_Y_ADDR, stage.y);
        cart.cpu_write(WRAM_MAP_OBJ_X_ADDR, stage.x);
        cart.cpu_write(WRAM_MAP_OBJ_SCR_ADDR, stage.screen);
        cart.cpu_write(WRAM_MAP_OBJ_TYPE_ADDR, stage.map_object_type);
    }
    let ram = machine.bus_mut().ram_mut();
    let p = usize::from(ram[ADDR_PLAYER_CURRENT] & 1);
    let world_px = (u16::from(stage.screen) << 8) | u16::from(stage.x);
    let cam_px = world_px.saturating_sub(0x80);
    let cam_col = (cam_px >> 4) as u8;
    ram[ADDR_WORLD_NUM] = stage.world;
    ram[ADDR_MAP_ENTER_KING + p] = 0;
    ram[ADDR_MAP_ENTER_SPECIAL] = 0;
    ram[ADDR_MAP_PLAYER_Y + p] = stage.y;
    ram[ADDR_MAP_PLAYER_SCR + p] = stage.screen;
    ram[ADDR_MAP_PLAYER_X + p] = stage.x;
    // Center the World Map camera on Mario (sprite X in 0x40..0x80) so Bank 10
    // $B0FD never starts a screen scroll ($0710/$03E1 = 0) and Bank 11 $BA8A
    // always marks slot 0 visible ($24 < obj_col <= $23 - 2).
    ram[ADDR_CAM_X_HI] = (cam_px >> 8) as u8;
    ram[ADDR_CAM_X_LO] = (cam_px & 0xff) as u8;
    ram[0x0024] = cam_col;
    ram[0x0023] = cam_col.saturating_add(16);
    ram[0x0710] = 0;
    ram[0x03e1] = 0;
    if stage.map_object_type != 0 {
        ram[0x0500] = stage.y;
        ram[0x050f] = stage.x;
        ram[0x051e] = stage.screen;
        ram[0x0587] = 1;
    }
}

/// Reads an SMB3 decoded metatile from PRG-RAM (`$6000..$794F`) with P-switch
/// coin/brick swapping applied identically to Bank 0 `$C837`.
#[inline]
pub fn read_smb3_tile(ram: &[u8], prg_ram: &[u8], col: i32, row: i32) -> u8 {
    let vertical = ram[ADDR_LEVEL_VERTICAL] != 0;
    let raw = if vertical {
        if !(0..16).contains(&col) || !(0..240).contains(&row) {
            return 0;
        }
        let screen = (row / 15) as usize;
        let local_row = (row % 15) as usize;
        let offset = screen * 0x0f0 + local_row * 16 + col as usize;
        prg_ram.get(offset).copied().unwrap_or(0)
    } else {
        if !(0..240).contains(&col) || !(0..27).contains(&row) {
            return 0;
        }
        let screen = (col >> 4) as usize;
        let local_col = (col & 0x0f) as usize;
        let offset = screen * 0x1b0 + (row as usize) * 16 + local_col;
        prg_ram.get(offset).copied().unwrap_or(0)
    };
    if ram[ADDR_PSWITCH_CNT] != 0 {
        match raw {
            0x40 => 0x67,
            0x67 | 0x66 | 0x05 => 0x40,
            _ => raw,
        }
    } else {
        raw
    }
}

#[inline]
fn tile_solidity(tile: u8, prg_ram: &[u8]) -> (bool, bool) {
    let q = usize::from((tile >> 6) & 3);
    let top_thresh = prg_ram[WRAM_TILE_ATTR_OFF + q];
    let all_thresh = prg_ram[WRAM_TILE_ATTR_OFF + 4 + q];
    (tile >= top_thresh, tile >= all_thresh)
}

#[inline]
fn is_lift_object(id: u8) -> bool {
    matches!(
        id,
        0x24 | 0x26..=0x28 | 0x2c | 0x36..=0x38 | 0x3a | 0x3c | 0x3e | 0x44
    )
}

#[inline]
fn is_powerup_object(slot: usize, id: u8) -> bool {
    // Slots 5..7 are reserved for spawned `?`-block power-ups; Bank 1 IDs
    // $0A..$0D, $19, $1E are Starman, Suits, Mushroom/1-Up, Fire Flower, Leaf.
    slot >= 5 || matches!(id, 0x0a..=0x0d | 0x19 | 0x1e)
}

#[inline]
pub(crate) fn is_boss_object(id: u8) -> bool {
    // Bank 1 $0E = Koopalings (all 7 Airship bosses), Bank 1 $18 = Bowser,
    // Bank 3 $4B/$4C = Boom Boom (grounded / winged).
    matches!(id, 0x0e | 0x18 | 0x4b | 0x4c)
}

/// Matches Bank 8 `$A82D..$A840`: `$43` is an enterable door in every tileset,
/// and `$42` is additionally an enterable door in Fortress tilesets (`$0560 == 1`).
#[inline]
pub(crate) fn is_smb3_enterable_door(tile: u8, ram: &[u8]) -> bool {
    tile == 0x43 || (tile == 0x42 && ram[ADDR_TILE_GROUP] == 1)
}

/// Matches Bank 8 `$BC69..$BC87`: returns true for sideways enterable pipe
/// mouths (`$9E` in vertical rooms, falling through to `$B5` and flag-qualified
/// `$BF` in both horizontal and vertical rooms).
#[inline]
pub(crate) fn is_sideways_enterable_pipe(tile: u8, ram: &[u8], prg_rom: &[u8]) -> bool {
    if ram[ADDR_LEVEL_VERTICAL] != 0 && tile == 0x9e {
        return true;
    }
    if tile == 0xb5 {
        return true;
    }
    if tile == 0xbf {
        let flags = prg_rom
            .get(BANK8_PIPE_FLAGS_OFFSET + usize::from(ram[ADDR_TILE_GROUP]))
            .copied()
            .unwrap_or(0);
        return (flags & 0x40) != 0;
    }
    false
}

/// Matches Bank 8 `$BC35..$BCF5`: returns true for enterable horizontal and
/// vertical pipe mouth metatiles in the active tileset group (`$0560`) and
/// orientation (`$03EF`).
#[inline]
pub(crate) fn is_smb3_enterable_pipe(tile: u8, ram: &[u8], prg_rom: &[u8]) -> bool {
    if is_sideways_enterable_pipe(tile, ram, prg_rom) {
        return true;
    }
    let vertical = ram[ADDR_LEVEL_VERTICAL] != 0;
    let flags = prg_rom
        .get(BANK8_PIPE_FLAGS_OFFSET + usize::from(ram[ADDR_TILE_GROUP]))
        .copied()
        .unwrap_or(0);
    (0xad..=0xb0).contains(&tile)
        || ((0xbd..=0xbe).contains(&tile) && (flags & 0x80) != 0)
        || if vertical {
            (0x91..=0x92).contains(&tile)
        } else {
            (0xb3..=0xb4).contains(&tile)
        }
}

/// Returns true for the right-hand twin of a 2-tile-wide vertical enterable pipe
/// opening (`$AE`, `$B0`, `$BE`, `$B4`, `$92`) so we emit a single centered
/// portal landmark per vertical pipe instead of two adjacent half-lip markers.
#[inline]
fn is_vertical_pipe_right_half(tile: u8) -> bool {
    matches!(tile, 0xae | 0xb0 | 0xbe | 0xb4 | 0x92)
}

#[inline]
fn is_vertical_pipe_left_half(tile: u8) -> bool {
    matches!(tile, 0xad | 0xaf | 0xbd | 0xb3 | 0x91)
}

#[inline]
pub(crate) fn is_boss_defeated_or_dying(id: u8, slot: usize, ram: &[u8]) -> bool {
    match id {
        // Koopaling fleeing / Wand phase (`$07BD >= 1`).
        0x0e => ram[ADDR_AIRSHIP_END_STATE] >= 1,
        // Boom Boom exploding (`$9A >= 5`) before mutating into Orb `$4A`.
        0x4b | 0x4c => ram[ADDR_OBJ_VAR4 + slot] >= 5,
        // Bowser falling into pit / fanfare / tally / Princess Door phase (`$9A >= 2`).
        0x18 => ram[ADDR_OBJ_VAR4 + slot] >= 2,
        _ => false,
    }
}

/// Returns the world Y-up position of the unlocked Princess Door in `8-Bowser`
/// once Bowser (`Obj $18`) finishes its pit-death & unlock countdown (`$9A == 5`
/// and `$0518 == 0`, matching Bank 1 `$BF78..$BF8F`: `$90 in $E4..$EB`, `$87 != 0`),
/// derived from the arena floor row at the doorway column (`row 23 -> Y = 360`
/// Small Mario standing center on real `8-Bowser`).
#[inline]
fn bowser_princess_door_pos(ram: &[u8], prg_ram: &[u8], world_h: f32) -> Option<Vec2> {
    for slot in 0..OBJECT_SLOTS {
        if ram[ADDR_OBJ_STATE + slot] == 2
            && ram[ADDR_OBJ_ID + slot] == 0x18
            && ram[ADDR_OBJ_VAR4 + slot] == 5
            && ram[ADDR_OBJ_TIMER + slot] == 0
        {
            let screen_base_x = i32::from(ram[ADDR_CAM_X_HI]) << 8;
            let door_col = (screen_base_x + 0xe8) / 16;
            let door_x = (screen_base_x + 0xe8) as f32 + 8.0;
            let floor_row = (20..27).find(|&row| {
                let tile = read_smb3_tile(ram, prg_ram, door_col, row);
                tile != 0 && tile_solidity(tile, prg_ram).0
            });
            let door_y_down = floor_row.map_or(360.0, |r| r as f32 * SMB3_TILE_PX - 8.0);
            return Some(Vec2::new(door_x, world_h - door_y_down));
        }
    }
    None
}

/// Decodes verified US NTSC SMB3 boss damage steps and remaining HP fraction
/// from each boss's actual RAM/PRG-RAM health registers (never Bowser's `$0669`
/// animation counter):
/// - Koopalings (`$0E`): stomp count `$007F,X` (`0..=3`) and fireball HP `$7CF6,X` (`$0A->0`)
/// - Boom Boom (`$4B/$4C`): stomp phase `$009A,X` (`2..=5`) and fireball HP `$7CF6,X` (`$25->$20`)
/// - Bowser (`$18`): fireball/hammer HP `$7CF6,X` (`$22->0`; constant `$22` during entrance)
///   and pit-kill defeat (`$009A,X >= 2` -> 5/5 hits, `0.0` HP)
#[inline]
pub(crate) fn boss_damage_and_hp(id: u8, slot: usize, ram: &[u8], prg_ram: &[u8]) -> (u8, f32) {
    let hp_raw = prg_ram
        .get(WRAM_OBJ_HEALTH_OFF + slot)
        .copied()
        .unwrap_or(0);
    match id {
        0x0e => {
            let stomps = ram[ADDR_OBJ_VAR1 + slot].min(3);
            let fire_hits = 10_u8.saturating_sub(hp_raw.min(10));
            let damage_steps = stomps.max((fire_hits * 3) / 10);
            let hp_frac = (1.0 - f32::from(stomps) / 3.0)
                .min(1.0 - f32::from(fire_hits) / 10.0)
                .clamp(0.0, 1.0);
            (damage_steps, hp_frac)
        }
        0x4b | 0x4c => {
            let stomps = ram[ADDR_OBJ_VAR4 + slot].saturating_sub(2).min(3);
            let fire_hits = 0x25_u8.saturating_sub(hp_raw.clamp(0x20, 0x25));
            let damage_steps = stomps.max((fire_hits * 3) / 5);
            let hp_frac = (1.0 - f32::from(stomps) / 3.0)
                .min(1.0 - f32::from(fire_hits) / 5.0)
                .clamp(0.0, 1.0);
            (damage_steps, hp_frac)
        }
        0x18 => {
            if ram[ADDR_OBJ_VAR4 + slot] >= 2 {
                return (5, 0.0);
            }
            let fire_hits = 0x22_u8.saturating_sub(hp_raw.min(0x22));
            let damage_steps = (fire_hits * 5) / 34;
            let hp_frac = (f32::from(hp_raw.min(0x22)) / 34.0).clamp(0.0, 1.0);
            (damage_steps, hp_frac)
        }
        _ => (0, 0.0),
    }
}

/// Counts solid floor bricks in rows `23..27` across Bowser's 16-column
/// arena screen so Small/Super/Leaf pit-kill stomps award progress and
/// reset `stall_ticks` even when `$7CF6` fireball HP stays at `$22`.
fn count_bowser_floor_bricks(ram: &[u8], prg_ram: &[u8], bowser_screen_hi: u8) -> u16 {
    if ram[ADDR_LEVEL_VERTICAL] != 0 {
        return 0;
    }
    let start_col = i32::from(bowser_screen_hi) * 16;
    let mut solid = 0_u16;
    for row in 23..27 {
        for col in start_col..(start_col + 16) {
            let tile = read_smb3_tile(ram, prg_ram, col, row);
            if tile != 0 && tile_solidity(tile, prg_ram).1 {
                solid += 1;
            }
        }
    }
    solid
}

/// Decodes Bank 0 `$D260` stomp-immunity bit (`$20`) from the object's
/// bank-local attribute table at `$A120,Y` in PRG Banks 1–5 (matching Bank 0
/// `$CA41..$CA65` bank dispatch, distinct from Bank 0 `$C2F4` Starman bit `$80`).
#[inline]
pub(crate) fn object_is_unstompable(id: u8, prg_rom: &[u8]) -> bool {
    let mut bank_idx = 4_usize;
    while bank_idx > 0 && id < BANK_OBJECT_SPLIT[bank_idx] {
        bank_idx -= 1;
    }
    let prg_bank = bank_idx + 1; // PRG Banks 1..=5
    let local = usize::from(id - BANK_OBJECT_SPLIT[bank_idx]);
    let offset = prg_bank * PRG_BANK_SIZE + BANK_LOCAL_STOMP_ATTR_OFFSET + local;
    prg_rom
        .get(offset)
        .copied()
        .is_some_and(|attr| (attr & 0x20) != 0)
}

#[inline]
fn is_goal_object(id: u8) -> bool {
    // Bank 2 $35 (popped chest item), Bank 2 $41 (Goal Roulette card box),
    // Bank 3 $4A (Fortress Magic Orb dropped by Boom Boom), Bank 3 $52
    // (end-stage Treasure Chest in 7-Piranha1/2, 8-Hand1-3, 8-Tank1).
    matches!(id, 0x35 | 0x41 | 0x4a | 0x52)
}

#[inline]
fn is_damaging_special_obj(id: u8) -> bool {
    // Bank 7 SpecialObj handlers that reach `$B7D1 -> $D9D3` (`Player_Hurt`),
    // excluding harmless bubbles ($06), Airship Magic Wand ($10), and Mario's
    // own projectiles / debris ($01..$03, $09, $0B, $0D, $0E, $11, $13, $16).
    matches!(
        id,
        0x04 | 0x05 | 0x07 | 0x08 | 0x0a | 0x0c | 0x0f | 0x12 | 0x14 | 0x15
    )
}

#[inline]
fn player_world_xy(ram: &[u8]) -> (i32, i32) {
    let wx = (i32::from(ram[ADDR_PLAYER_X_HI]) << 8) | i32::from(ram[ADDR_PLAYER_X_LO]);
    let wy = (i32::from(ram[ADDR_PLAYER_Y_HI] as i8) << 8) | i32::from(ram[ADDR_PLAYER_Y_LO]);
    (wx, wy)
}

#[inline]
fn player_center_yup(ram: &[u8]) -> (Vec2, f32, bool) {
    let vertical = ram[ADDR_LEVEL_VERTICAL] != 0;
    let world_h = if vertical {
        SMB3_VERT_WORLD_H
    } else {
        SMB3_HORZ_WORLD_H
    };
    let (wx, wy) = player_world_xy(ram);
    let is_small_or_duck = ram[ADDR_PLAYER_SUIT] == 0 || ram[ADDR_PLAYER_DUCK] != 0;
    let cx = wx as f32 + 8.0;
    let cy_down = wy as f32 + if is_small_or_duck { 24.0 } else { 16.0 };
    (Vec2::new(cx, world_h - cy_down), world_h, vertical)
}

#[inline]
fn stage_timer_seconds(ram: &[u8]) -> f32 {
    let h = u32::from(ram[ADDR_TIMER_HUNDREDS].min(9));
    let t = u32::from(ram[ADDR_TIMER_TENS].min(9));
    let o = u32::from(ram[ADDR_TIMER_ONES].min(9));
    // SMB3 ticks down 1 in-game timer second every ~40 NES frames (~0.67 real sec).
    (h * 100 + t * 10 + o) as f32 * (40.0 / 60.0)
}

/// Standalone live observation builder shared by both training [`Smb3Adapter`]
/// and live interactive NES play (`LiveSmb3Brain`).
/// Tracks room-entry vertical progression direction (`descending` vs `ascending`)
/// keyed by `(tileset, lay_ptr, obj_ptr)` so live client play and headless
/// training always agree when descending past `Y = 512` (e.g. `5-2`).
#[derive(Debug, Default, Clone, Copy)]
pub struct Smb3RoomDirection {
    area_key: (u8, u16, u16),
    initialized: bool,
    descending: bool,
}

impl Smb3RoomDirection {
    pub fn reset(&mut self) {
        self.initialized = false;
        self.descending = false;
    }

    pub fn observe(&mut self, machine: &NesMachine) -> bool {
        let ram = machine.bus().ram();
        let key = smb3_area_key(ram);
        if !self.initialized || key != self.area_key {
            let (_, wy) = player_world_xy(ram);
            self.area_key = key;
            self.initialized = true;
            self.descending = ram[ADDR_LEVEL_VERTICAL] != 0 && wy < 512;
        }
        ram[ADDR_LEVEL_VERTICAL] != 0 && self.descending
    }
}

#[inline]
fn smb3_area_key(ram: &[u8]) -> (u8, u16, u16) {
    let lay_ptr =
        u16::from(ram[ADDR_REAL_LAY_PTR_LO]) | (u16::from(ram[ADDR_REAL_LAY_PTR_HI]) << 8);
    let obj_ptr = u16::from(ram[ADDR_LAY_PTR_LO]) | (u16::from(ram[ADDR_LAY_PTR_HI]) << 8);
    (ram[ADDR_LEVEL_TILESET], lay_ptr, obj_ptr)
}

/// Shared final-screen eligibility check for horizontal rooms, including
/// legitimate one-screen rooms where `Horz_Scroll_Max ($0022) == 0` (e.g. `5-3`).
#[inline]
fn horz_end_screen_x(ram: &[u8]) -> Option<i32> {
    if ram[ADDR_LEVEL_VERTICAL] != 0 {
        return None;
    }
    let end_x = i32::from(ram[ADDR_HORZ_SCROLL_MAX]) * 256;
    let (wx, _) = player_world_xy(ram);
    (wx >= end_x - 64).then_some(end_x)
}

#[inline]
fn vertical_bottom_end_row(ram: &[u8]) -> i32 {
    if ram[ADDR_HORZ_SCROLL_MAX] > 0 {
        (i32::from(ram[ADDR_HORZ_SCROLL_MAX]) * 15 - 5).max(15)
    } else {
        165
    }
}

#[inline]
fn smb3_viewport_bounds(ram: &[u8], vertical: bool) -> (i32, usize, i32) {
    let (wx, wy) = player_world_xy(ram);
    let center_col = wx.div_euclid(16);
    let center_row = (wy + 16).div_euclid(16);
    let cam_x = (i32::from(ram[ADDR_CAM_X_HI]) << 8) | i32::from(ram[ADDR_CAM_X_LO]);
    let (min_col, grid_cols) = if vertical {
        (0, 16)
    } else if wx >= cam_x - 16 && wx <= cam_x + 272 {
        ((cam_x.div_euclid(16) - 1).max(0), SMB3_GRID_COLS)
    } else {
        (center_col - (SMB3_GRID_COLS as i32) / 2, SMB3_GRID_COLS)
    };
    let max_row_down = center_row + (SMB3_GRID_ROWS as i32) / 2;
    (min_col, grid_cols, max_row_down)
}

/// Evaluates whether a single `(col, row_down)` tile is the canonical portal
/// landmark for an enterable door or enterable pipe mouth (deduplicating 2-tile
/// vertical pipe mouths and 2-tile doors).
#[inline]
fn canonical_portal_pos(
    ram: &[u8],
    prg_ram: &[u8],
    prg_rom: &[u8],
    col: i32,
    row_down: i32,
    tile: u8,
    world_h: f32,
) -> Option<Vec2> {
    let is_door = is_smb3_enterable_door(tile, ram);
    let is_pipe = !is_door && is_smb3_enterable_pipe(tile, ram, prg_rom);
    if !is_door && !is_pipe {
        return None;
    }
    if is_pipe
        && is_vertical_pipe_right_half(tile)
        && is_vertical_pipe_left_half(read_smb3_tile(ram, prg_ram, col - 1, row_down))
    {
        return None;
    }
    if is_door && is_smb3_enterable_door(read_smb3_tile(ram, prg_ram, col, row_down + 1), ram) {
        return None;
    }
    let center_x_off = if is_pipe
        && is_vertical_pipe_left_half(tile)
        && is_vertical_pipe_right_half(read_smb3_tile(ram, prg_ram, col + 1, row_down))
    {
        16.0
    } else {
        8.0
    };
    Some(Vec2::new(
        col as f32 * SMB3_TILE_PX + center_x_off,
        world_h - (row_down as f32 * SMB3_TILE_PX + 8.0),
    ))
}

#[inline]
fn update_end_portal_candidate(
    ram: &[u8],
    descending: bool,
    origin: Vec2,
    col: i32,
    row_down: i32,
    ppos: Vec2,
    end_portal_pos: &mut Option<Vec2>,
) {
    if let Some(end_screen_x) = horz_end_screen_x(ram) {
        if (col * 16) >= end_screen_x && end_portal_pos.is_none_or(|p| ppos.x > p.x) {
            *end_portal_pos = Some(ppos);
        }
    } else if ram[ADDR_LEVEL_VERTICAL] != 0 {
        let on_vert_end = if descending {
            row_down >= vertical_bottom_end_row(ram)
        } else {
            row_down <= 20
        };
        if on_vert_end
            && end_portal_pos
                .is_none_or(|p| (ppos - origin).length_squared() < (p - origin).length_squared())
        {
            *end_portal_pos = Some(ppos);
        }
    }
}

pub fn build_smb3_observation(
    machine: &NesMachine,
    prev_controls: Smb3Controls,
    out: &mut CreatureObservation,
) -> Result<(), &'static str> {
    build_smb3_observation_with_direction(machine, prev_controls, None, out)
}

/// Builds an SMB3 observation using a persistent [`Smb3RoomDirection`] tracker
/// so live client play matches training across vertical midpoints (e.g. `5-2`).
pub fn build_smb3_observation_tracked(
    machine: &NesMachine,
    prev_controls: Smb3Controls,
    room_direction: &mut Smb3RoomDirection,
    out: &mut CreatureObservation,
) -> Result<(), &'static str> {
    let desc = room_direction.observe(machine);
    build_smb3_observation_with_direction(machine, prev_controls, Some(desc), out)
}

fn build_smb3_observation_with_direction(
    machine: &NesMachine,
    prev_controls: Smb3Controls,
    vertical_descending_hint: Option<bool>,
    out: &mut CreatureObservation,
) -> Result<(), &'static str> {
    let ram = machine.bus().ram();
    let prg_ram = machine.bus().cartridge().prg_ram();
    let prg_rom = machine.bus().cartridge().image().prg_rom();

    let (origin, world_h, vertical) = player_center_yup(ram);
    let vx = f32::from(ram[ADDR_PLAYER_VX] as i8) * (60.0 / 16.0);
    let vy = -f32::from(ram[ADDR_PLAYER_VY] as i8) * (60.0 / 16.0);
    let velocity = Vec2::new(vx, vy);
    let grounded = ram[ADDR_PLAYER_IN_AIR] == 0;
    let suit = ram[ADDR_PLAYER_SUIT];
    let is_small_or_duck = suit == 0 || ram[ADDR_PLAYER_DUCK] != 0;
    let body_h = if is_small_or_duck { 16.0 } else { 28.0 };
    let facing_x = if (ram[ADDR_PLAYER_FLIP] & 0x40) != 0 {
        1.0
    } else {
        -1.0
    };
    let in_water = ram[ADDR_PLAYER_IN_WATER] != 0;
    let p_meter = (f32::from(ram[ADDR_PLAYER_POWER]) / 127.0).clamp(0.0, 1.0);
    let fly_time = (f32::from(ram[ADDR_PLAYER_FLY_TIME]) / 255.0).clamp(0.0, 1.0);

    // Build static tile grid: vertical SMB3 stages are exactly 16 columns wide
    // (`0..16`), so anchor them at column 0 to cover the full screen; horizontal
    // stages align to the live camera viewport (`18 × 17` tiles covering the full
    // 256 px screen with scroll margin, avoiding ego-centered lookahead clipping
    // during P-speed jumps), falling back to an ego-centered window on synthetic
    // RAM tests without camera state.
    let (_, wy) = player_world_xy(ram);
    let descending = vertical && vertical_descending_hint.unwrap_or(wy < 512);
    let feet_row = (wy + 31).div_euclid(16);
    let (min_col, grid_cols, max_row_down) = smb3_viewport_bounds(ram, vertical);
    let min_row_down = max_row_down - (SMB3_GRID_ROWS as i32) + 1;

    let mut solid_rows = [0_u64; MAX_TILE_GRID_ROWS];
    let empty_obj = NesObject {
        kind: ObjectKind::OtherSolid,
        position: Vec2::ZERO,
        velocity: Vec2::ZERO,
        radius: 0.0,
        hazard_radius: 0.0,
        hazard_enabled: false,
        active_frame: false,
    };
    // Keep portals (enterable pipes & doors) and interactive tiles separate from
    // active sprites/projectiles so coins can never evict portals or hazards.
    let mut objects: [NesObject; 80] = [empty_obj; 80];
    let mut obj_len = 0_usize;
    let mut portal_objects: [NesObject; 16] = [empty_obj; 16];
    let mut portal_len = 0_usize;
    let mut tile_objects: [NesObject; 64] = [empty_obj; 64];
    let mut tile_obj_len = 0_usize;

    let mut push_obj = |obj: NesObject| {
        if obj_len < objects.len() {
            objects[obj_len] = obj;
            obj_len += 1;
        }
    };

    let mut end_portal_pos: Option<Vec2> = None;

    for (gr, solid_row) in solid_rows.iter_mut().enumerate().take(SMB3_GRID_ROWS) {
        // gr = 0 is bottom row (max_row_down in Y-down coordinates).
        let row_down = max_row_down - gr as i32;
        let mut mask = 0_u64;
        for gc in 0..grid_cols {
            let col = min_col + gc as i32;
            let tile = read_smb3_tile(ram, prg_ram, col, row_down);
            if tile == 0 {
                continue;
            }
            let (solid_top, solid_all) = tile_solidity(tile, prg_ram);
            // Full solids always block; top-only semisolids act as floor when at/below feet.
            if solid_all || (solid_top && row_down >= feet_row) {
                mask |= 1_u64 << gc;
            }
            // Expose enterable doors and enterable pipe mouths as room portals
            // (`ObjectKind::ClockExit`, `active_frame: false`) while preserving
            // full solidity on enterable pipes in `solid_rows`.
            let is_portal_tile =
                is_smb3_enterable_door(tile, ram) || is_smb3_enterable_pipe(tile, ram, prg_rom);
            if is_portal_tile {
                if let Some(ppos) =
                    canonical_portal_pos(ram, prg_ram, prg_rom, col, row_down, tile, world_h)
                {
                    if portal_len < portal_objects.len() {
                        portal_objects[portal_len] = NesObject {
                            kind: ObjectKind::ClockExit,
                            position: ppos,
                            velocity: Vec2::ZERO,
                            radius: 10.0,
                            hazard_radius: 0.0,
                            hazard_enabled: false,
                            active_frame: false,
                        };
                        portal_len += 1;
                    }
                    update_end_portal_candidate(
                        ram,
                        descending,
                        origin,
                        col,
                        row_down,
                        ppos,
                        &mut end_portal_pos,
                    );
                }
            } else if tile == 0x40 || tile == 0x85 || tile == 0xf2 {
                // Surface high-signal interactive tiles (coins, vines, P-switch blocks).
                let tx = col as f32 * SMB3_TILE_PX + 8.0;
                let ty = world_h - (row_down as f32 * SMB3_TILE_PX + 8.0);
                if (Vec2::new(tx, ty) - origin).length_squared() <= 160.0 * 160.0
                    && tile_obj_len < tile_objects.len()
                {
                    tile_objects[tile_obj_len] = NesObject {
                        kind: ObjectKind::ClockEntrance,
                        position: Vec2::new(tx, ty),
                        velocity: Vec2::ZERO,
                        radius: 6.0,
                        hazard_radius: 0.0,
                        hazard_enabled: false,
                        active_frame: tile != 0x40,
                    };
                    tile_obj_len += 1;
                }
            }
        }
        *solid_row = mask;
    }

    let grid = TileGrid {
        origin_x: min_col as f32 * SMB3_TILE_PX,
        origin_y: world_h - (max_row_down as f32 + 1.0) * SMB3_TILE_PX,
        tile_size: SMB3_TILE_PX,
        cols: grid_cols,
        rows: SMB3_GRID_ROWS,
        solid_rows,
    };

    // Inspect 8 active object slots ($0661,X / $0671,X).
    let mut dynamic_boxes: [SolidBox; 16] = [SolidBox {
        min_x: 0.0,
        min_y: 0.0,
        max_x: 0.0,
        max_y: 0.0,
        vx: 0.0,
        vy: 0.0,
    }; 16];
    let mut box_len = 0_usize;

    let mut boss_pos: Option<Vec2> = None;
    let mut boss_hp_fraction = 0.0_f32;
    let mut goal_pos: Option<Vec2> = bowser_princess_door_pos(ram, prg_ram, world_h);
    if let Some(door_pos) = goal_pos {
        push_obj(NesObject {
            kind: ObjectKind::ClockExit,
            position: door_pos,
            velocity: Vec2::ZERO,
            radius: 12.0,
            hazard_radius: 0.0,
            hazard_enabled: false,
            active_frame: true,
        });
    }

    for slot in 0..OBJECT_SLOTS {
        let state = ram[ADDR_OBJ_STATE + slot];
        if state != 2 && state != 4 {
            continue;
        }
        let id = ram[ADDR_OBJ_ID + slot];
        if id == 0 {
            continue;
        }
        if is_boss_defeated_or_dying(id, slot, ram) {
            continue;
        }
        let ox = (i32::from(ram[ADDR_OBJ_X_HI + slot]) << 8) | i32::from(ram[ADDR_OBJ_X_LO + slot]);
        let oy = (i32::from(ram[ADDR_OBJ_Y_HI + slot] as i8) << 8)
            | i32::from(ram[ADDR_OBJ_Y_LO + slot]);
        let pos = Vec2::new(ox as f32 + 8.0, world_h - (oy as f32 + 16.0));
        let ovx = f32::from(ram[ADDR_OBJ_VX + slot] as i8) * (60.0 / 16.0);
        let ovy = -f32::from(ram[ADDR_OBJ_VY + slot] as i8) * (60.0 / 16.0);
        let ovel = Vec2::new(ovx, ovy);

        if is_lift_object(id) {
            if box_len < dynamic_boxes.len() {
                dynamic_boxes[box_len] = SolidBox {
                    min_x: pos.x - 24.0,
                    min_y: pos.y - 8.0,
                    max_x: pos.x + 24.0,
                    max_y: pos.y + 8.0,
                    vx: ovx,
                    vy: ovy,
                };
                box_len += 1;
            }
            push_obj(NesObject {
                kind: ObjectKind::OtherSolid,
                position: pos,
                velocity: ovel,
                radius: 16.0,
                hazard_radius: 0.0,
                hazard_enabled: false,
                active_frame: false,
            });
        } else if is_goal_object(id) {
            goal_pos = Some(pos);
            push_obj(NesObject {
                kind: ObjectKind::ClockExit,
                position: pos,
                velocity: ovel,
                radius: 12.0,
                hazard_radius: 0.0,
                hazard_enabled: false,
                active_frame: true,
            });
        } else if is_powerup_object(slot, id) {
            // Spawned power-up (Super Mushroom, Fire Flower, Super Leaf, Starman, suits).
            push_obj(NesObject {
                kind: ObjectKind::Planet,
                position: pos,
                velocity: ovel,
                radius: 8.0,
                hazard_radius: 0.0,
                hazard_enabled: false,
                active_frame: true,
            });
        } else if state == 4 || id == 0x5c {
            // Carryable/kickable stunned shell, P-switch, or white/ice block.
            push_obj(NesObject {
                kind: ObjectKind::ClockEntrance,
                position: pos,
                velocity: ovel,
                radius: 8.0,
                hazard_radius: 0.0,
                hazard_enabled: false,
                active_frame: false,
            });
        } else {
            let unstompable = object_is_unstompable(id, prg_rom);
            if is_boss_object(id) {
                let (_, hp_frac) = boss_damage_and_hp(id, slot, ram, prg_ram);
                boss_pos = Some(pos);
                boss_hp_fraction = hp_frac;
            }
            push_obj(NesObject {
                kind: ObjectKind::Sun,
                position: pos,
                velocity: ovel,
                radius: if is_boss_object(id) { 16.0 } else { 8.0 },
                hazard_radius: if unstompable || is_boss_object(id) {
                    14.0
                } else {
                    8.0
                },
                hazard_enabled: true,
                active_frame: unstompable,
            });
        }
    }

    // Inspect 8 `SpecialObj` slots ($7FC6,X): Magic Wand ($10) is the Airship
    // goal, verified enemy projectiles are hazards with `$05DD/$05D3` velocity.
    let cam_x = (i32::from(ram[ADDR_CAM_X_HI]) << 8) | i32::from(ram[ADDR_CAM_X_LO]);
    for slot in 0..SPECIAL_SLOTS {
        let sp_id = prg_ram[WRAM_SPECIAL_ID_OFF + slot];
        if sp_id == 0 {
            continue;
        }
        let sx = cam_x + i32::from(ram[ADDR_SPECIAL_X_LO + slot].wrapping_sub(ram[ADDR_CAM_X_LO]));
        let sy = (i32::from(prg_ram[WRAM_SPECIAL_Y_HI_OFF + slot] as i8) << 8)
            | i32::from(ram[ADDR_SPECIAL_Y_LO + slot]);
        let pos = Vec2::new(sx as f32 + 4.0, world_h - (sy as f32 + 4.0));
        let svx = f32::from(ram[ADDR_SPECIAL_VX + slot] as i8) * (60.0 / 16.0);
        let svy = -f32::from(ram[ADDR_SPECIAL_VY + slot] as i8) * (60.0 / 16.0);
        let svel = Vec2::new(svx, svy);
        if sp_id == SPECIAL_ID_MAGIC_WAND {
            goal_pos = Some(pos);
            push_obj(NesObject {
                kind: ObjectKind::ClockExit,
                position: pos,
                velocity: svel,
                radius: 12.0,
                hazard_radius: 0.0,
                hazard_enabled: false,
                active_frame: true,
            });
        } else if is_damaging_special_obj(sp_id) {
            push_obj(NesObject {
                kind: ObjectKind::Sun,
                position: pos,
                velocity: svel,
                radius: 5.0,
                hazard_radius: 7.0,
                hazard_enabled: true,
                active_frame: true,
            });
        }
    }

    // Append room portals before coins/vines so portals are never evicted by
    // coin-dense screens, while keeping active hazards & stage goals first.
    for &portal in &portal_objects[..portal_len] {
        push_obj(portal);
    }
    for &tile_obj in &tile_objects[..tile_obj_len] {
        push_obj(tile_obj);
    }

    let goal = if let Some(gp) = goal_pos {
        gp
    } else if let Some(bp) = boss_pos {
        bp
    } else if let Some(ep) = end_portal_pos {
        ep
    } else if vertical {
        if descending {
            Vec2::new(origin.x, (origin.y - 160.0).max(16.0))
        } else {
            Vec2::new(origin.x, (origin.y + 160.0).min(world_h - 16.0))
        }
    } else {
        Vec2::new(origin.x + 192.0, origin.y)
    };

    let self_state = NesSelfState {
        origin,
        velocity,
        goal,
        goal_velocity: Vec2::ZERO,
        gravity: Vec2::new(0.0, if in_water { -140.0 } else { -560.0 }),
        remaining_seconds: stage_timer_seconds(ram),
        health_fraction: match suit {
            0 => 0.33,
            1 => 0.67,
            _ => 1.0,
        },
        grounded,
        energy_fraction: p_meter,
        body_length: SMB3_BODY_LENGTH_PX,
        sensor_range: NES_SENSOR_RANGE_PX,
        width: 14.0,
        height: body_h,
        top_speed: 192.0,
        jump_height: 76.0,
        can_run: true,
        can_dive: true,
        prev_controls: CreatureControls {
            move_milli: prev_controls.move_x_milli,
            jump: prev_controls.jump,
            run: prev_controls.action,
            dive: prev_controls.move_y_milli < -250,
        },
    };

    encode_tile_grid_with_boxes_observation(
        &self_state,
        &grid,
        &dynamic_boxes[..box_len],
        &objects[..obj_len],
        out,
    )?;

    let power_level = match suit {
        0 => 0.0,
        1 => 0.5,
        _ => 1.0,
    };
    let can_fly = f32::from(matches!(suit, 3 | 5));
    let has_projectile = f32::from(matches!(suit, 2 | 6));
    let invincible = if ram[ADDR_PLAYER_STAR] != 0 {
        1.0
    } else if ram[ADDR_PLAYER_INVULN] != 0 {
        0.5
    } else {
        0.0
    };
    let p_switch_active = (f32::from(ram[ADDR_PSWITCH_CNT]) / 128.0).clamp(0.0, 1.0);
    let _ = min_row_down;

    out.smb3_extras = [
        power_level,
        can_fly,
        has_projectile,
        p_meter,
        fly_time,
        f32::from(ram[ADDR_PLAYER_HOLDING] != 0),
        f32::from(in_water),
        f32::from(ram[ADDR_PLAYER_IN_VINE] != 0),
        f32::from(ram[ADDR_PLAYER_DUCK] != 0 || ram[ADDR_PLAYER_SLIDE] != 0),
        invincible,
        f32::from(ram[ADDR_PLAYER_KURIBO] != 0),
        f32::from(ram[ADDR_ASCRL_CONFIG] != 0),
        f32::from(vertical),
        p_switch_active,
        f32::from(boss_pos.is_some()),
        boss_hp_fraction,
        facing_x,
    ];
    const _: () = assert!(SMB3_EXTRA_FEATURES.len() == 17);
    Ok(())
}

/// Per-sub-area high-water mark inside the current stage so revisiting a room
/// via doors or pipes never re-earns already-credited distance, and closing a
/// round-trip optional bonus detour never stacks bonus progress on top of the
/// main path.
#[derive(Debug, Clone, Copy)]
struct AreaProgressRecord {
    key: (u8, u16, u16),
    max_pos: i32,
    best_delta: u32,
    /// Caps scored credit while inside a mid-stage sub-area (e.g. `1-1` bonus
    /// room or `1-3` Coin Heaven) so stalling or dying inside a bonus room can
    /// never outscore reaching the parent room's exit; lifted as soon as the
    /// sub-area reveals a goal/boss or advances past it.
    provisional_cap: Option<u32>,
    descending: bool,
    counted_bonus: bool,
    detour_closed: bool,
}

impl AreaProgressRecord {
    #[inline]
    fn scored_delta(&self) -> u32 {
        if self.detour_closed {
            0
        } else if let Some(cap) = self.provisional_cap {
            self.best_delta.min(cap)
        } else {
            self.best_delta
        }
    }
}

/// Computes an honest horizontal progress clamp (`max_valid_x`) when a stage
/// goal (`$41` Goal Card, `$4A` Orb, `$52` Chest, `$35` item, `$10` Magic Wand)
/// or an end-of-room portal (exit pipe/door on the final scroll screen, including
/// one-screen `$0022 == 0` rooms like `5-3`) is active, so running past/under
/// the objective into the right wall earns zero extra distance or stall resets.
fn horizontal_area_x_cap(ram: &[u8], prg_ram: &[u8], prg_rom: &[u8]) -> Option<i32> {
    if ram[ADDR_LEVEL_VERTICAL] != 0 {
        return None;
    }
    let mut cap: Option<i32> = None;
    let mut has_live_boss = false;
    for slot in 0..OBJECT_SLOTS {
        if ram[ADDR_OBJ_STATE + slot] != 2 {
            continue;
        }
        let id = ram[ADDR_OBJ_ID + slot];
        if id == 0 || is_boss_defeated_or_dying(id, slot, ram) {
            continue;
        }
        if is_goal_object(id) {
            let ox =
                (i32::from(ram[ADDR_OBJ_X_HI + slot]) << 8) | i32::from(ram[ADDR_OBJ_X_LO + slot]);
            let c = ox.saturating_sub(16);
            cap = Some(cap.map_or(c, |prev| prev.min(c)));
        } else if is_boss_object(id) {
            has_live_boss = true;
        }
    }
    let cam_x = (i32::from(ram[ADDR_CAM_X_HI]) << 8) | i32::from(ram[ADDR_CAM_X_LO]);
    for slot in 0..SPECIAL_SLOTS {
        if prg_ram[WRAM_SPECIAL_ID_OFF + slot] == SPECIAL_ID_MAGIC_WAND {
            let sx =
                cam_x + i32::from(ram[ADDR_SPECIAL_X_LO + slot].wrapping_sub(ram[ADDR_CAM_X_LO]));
            let c = sx.saturating_sub(16);
            cap = Some(cap.map_or(c, |prev| prev.min(c)));
        }
    }
    if cap.is_some() || has_live_boss {
        return cap;
    }

    let end_screen_x = horz_end_screen_x(ram)?;
    let (_, wy) = player_world_xy(ram);
    let min_col = end_screen_x / 16;
    let max_col = ((end_screen_x + 256) / 16).min(240);
    let center_row = (wy + 16).div_euclid(16);
    let min_row = (center_row - (SMB3_GRID_ROWS as i32) / 2).max(0);
    let max_row = (center_row + (SMB3_GRID_ROWS as i32) / 2).min(26);
    let mut portal_x: Option<i32> = None;
    for row in min_row..=max_row {
        for col in min_col..max_col {
            let tile = read_smb3_tile(ram, prg_ram, col, row);
            if tile == 0 {
                continue;
            }
            let is_door = is_smb3_enterable_door(tile, ram);
            let is_pipe = !is_door && is_smb3_enterable_pipe(tile, ram, prg_rom);
            if !is_door && !is_pipe {
                continue;
            }
            if is_pipe
                && is_vertical_pipe_right_half(tile)
                && is_vertical_pipe_left_half(read_smb3_tile(ram, prg_ram, col - 1, row))
            {
                continue;
            }
            let px = if is_pipe
                && is_vertical_pipe_left_half(tile)
                && is_vertical_pipe_right_half(read_smb3_tile(ram, prg_ram, col + 1, row))
            {
                col * 16 + 8
            } else if is_pipe && is_sideways_enterable_pipe(tile, ram, prg_rom) {
                col * 16 - 16
            } else {
                col * 16
            };
            portal_x = Some(portal_x.map_or(px, |prev| prev.max(px)));
        }
    }
    portal_x
}

/// Computes the exact active goal position in world Y-up coordinates, shared by
/// `tick_sample` and `build_smb3_observation_with_direction`.
fn resolve_smb3_goal_yup(machine: &NesMachine, vertical_descending_hint: Option<bool>) -> Vec2 {
    let ram = machine.bus().ram();
    let prg_ram = machine.bus().cartridge().prg_ram();
    let prg_rom = machine.bus().cartridge().image().prg_rom();
    let (origin, world_h, vertical) = player_center_yup(ram);
    let (_, wy) = player_world_xy(ram);
    let descending = vertical && vertical_descending_hint.unwrap_or(wy < 512);

    if let Some(door_pos) = bowser_princess_door_pos(ram, prg_ram, world_h) {
        return door_pos;
    }

    let mut goal_pos: Option<Vec2> = None;
    let mut boss_pos: Option<Vec2> = None;
    for slot in 0..OBJECT_SLOTS {
        if ram[ADDR_OBJ_STATE + slot] != 2 {
            continue;
        }
        let id = ram[ADDR_OBJ_ID + slot];
        if id == 0 || is_boss_defeated_or_dying(id, slot, ram) {
            continue;
        }
        let ox = (i32::from(ram[ADDR_OBJ_X_HI + slot]) << 8) | i32::from(ram[ADDR_OBJ_X_LO + slot]);
        let oy = (i32::from(ram[ADDR_OBJ_Y_HI + slot] as i8) << 8)
            | i32::from(ram[ADDR_OBJ_Y_LO + slot]);
        let pos = Vec2::new(ox as f32 + 8.0, world_h - (oy as f32 + 16.0));
        if is_goal_object(id) {
            goal_pos = Some(pos);
        } else if is_boss_object(id) {
            boss_pos = Some(pos);
        }
    }
    let cam_x = (i32::from(ram[ADDR_CAM_X_HI]) << 8) | i32::from(ram[ADDR_CAM_X_LO]);
    for slot in 0..SPECIAL_SLOTS {
        if prg_ram[WRAM_SPECIAL_ID_OFF + slot] == SPECIAL_ID_MAGIC_WAND {
            let sx =
                cam_x + i32::from(ram[ADDR_SPECIAL_X_LO + slot].wrapping_sub(ram[ADDR_CAM_X_LO]));
            let sy = (i32::from(prg_ram[WRAM_SPECIAL_Y_HI_OFF + slot] as i8) << 8)
                | i32::from(ram[ADDR_SPECIAL_Y_LO + slot]);
            goal_pos = Some(Vec2::new(sx as f32 + 4.0, world_h - (sy as f32 + 4.0)));
        }
    }
    if let Some(gp) = goal_pos {
        return gp;
    }
    if let Some(bp) = boss_pos {
        return bp;
    }

    if horz_end_screen_x(ram).is_some() || vertical {
        let (min_col, grid_cols, max_row_down) = smb3_viewport_bounds(ram, vertical);
        let mut end_portal_pos: Option<Vec2> = None;
        for gr in 0..SMB3_GRID_ROWS {
            let row_down = max_row_down - gr as i32;
            for gc in 0..grid_cols {
                let col = min_col + gc as i32;
                let tile = read_smb3_tile(ram, prg_ram, col, row_down);
                if tile == 0 {
                    continue;
                }
                if let Some(ppos) =
                    canonical_portal_pos(ram, prg_ram, prg_rom, col, row_down, tile, world_h)
                {
                    update_end_portal_candidate(
                        ram,
                        descending,
                        origin,
                        col,
                        row_down,
                        ppos,
                        &mut end_portal_pos,
                    );
                }
            }
        }
        if let Some(ep) = end_portal_pos {
            return ep;
        }
    }

    if vertical {
        if descending {
            Vec2::new(origin.x, (origin.y - 160.0).max(16.0))
        } else {
            Vec2::new(origin.x, (origin.y + 160.0).min(world_h - 16.0))
        }
    } else {
        Vec2::new(origin.x + 192.0, origin.y)
    }
}

/// [`NesGameAdapter`] for US NTSC *Super Mario Bros. 3*.
pub struct Smb3Adapter {
    pattern: NesSmb3CoursePattern,
    route: Vec<usize>,
    route_index: usize,
    max_lives: u8,
    current_area_key: (u8, u16, u16),
    area_records: Vec<AreaProgressRecord>,
    last_active_near_end: bool,
    last_active_remaining_px: Option<u32>,
    stage_bonus_px: u32,
    boss_progress_px: u32,
    completed_px: u32,
    best_total_px: u32,
    bowser_initial_floor_bricks: Option<u16>,
    bowser_last_floor_bricks: Option<u16>,
    stage_clear_latched: bool,
    awaiting_next_stage: bool,
    prepared_next_stage: bool,
    pending_world_switch: Option<u8>,
    stall_ticks: u64,
    active_ticks: u64,
    stages_cleared: u8,
}

impl Smb3Adapter {
    pub fn new(pattern: NesSmb3CoursePattern, seed: u64) -> Self {
        let route = stage_sequence_for_case(pattern, seed);
        Self {
            pattern,
            route,
            route_index: 0,
            max_lives: 4,
            current_area_key: (0, 0, 0),
            area_records: Vec::new(),
            last_active_near_end: false,
            last_active_remaining_px: None,
            stage_bonus_px: 0,
            boss_progress_px: 0,
            completed_px: 0,
            best_total_px: 0,
            bowser_initial_floor_bricks: None,
            bowser_last_floor_bricks: None,
            stage_clear_latched: false,
            awaiting_next_stage: false,
            prepared_next_stage: false,
            pending_world_switch: None,
            stall_ticks: 0,
            active_ticks: 0,
            stages_cleared: 0,
        }
    }

    pub fn current_stage(&self) -> Smb3StageSpec {
        let idx = self
            .route
            .get(self.route_index)
            .copied()
            .unwrap_or_else(|| *self.route.last().unwrap_or(&0));
        SMB3_STAGES[idx]
    }

    #[cfg(test)]
    pub(crate) fn set_test_route(&mut self, route: Vec<usize>) {
        self.route = route;
        self.route_index = 0;
    }

    fn current_area_key(ram: &[u8]) -> (u8, u16, u16) {
        smb3_area_key(ram)
    }

    fn current_axis_pos(ram: &[u8], descending: bool) -> i32 {
        let (wx, wy) = player_world_xy(ram);
        if ram[ADDR_LEVEL_VERTICAL] != 0 {
            if descending { wy } else { -wy }
        } else {
            wx
        }
    }

    fn current_vertical_descending(&self) -> Option<bool> {
        self.area_records
            .iter()
            .find(|r| r.key == self.current_area_key)
            .map(|r| r.descending)
    }

    /// Updates bounded, monotonic boss progress (Koopaling/Boom Boom/Bowser HP
    /// hits plus per-brick floor destruction on `8-Bowser`) and returns true
    /// whenever new boss damage or brick destruction occurred so `stall_ticks`
    /// resets immediately even on a 2-tile Bowser slam.
    fn update_boss_progress(&mut self, ram: &[u8], prg_ram: &[u8]) -> bool {
        let mut target_px = self.boss_progress_px;
        let mut newly_broken_bricks = false;
        for slot in 0..OBJECT_SLOTS {
            if ram[ADDR_OBJ_STATE + slot] != 2 {
                continue;
            }
            let id = ram[ADDR_OBJ_ID + slot];
            if !is_boss_object(id) {
                continue;
            }
            let (hits, _) = boss_damage_and_hp(id, slot, ram, prg_ram);
            target_px = target_px.max(u32::from(hits) * SMB3_BOSS_HIT_PX);
            if id == 0x18
                && ram[ADDR_OBJ_VAR4 + slot] <= 1
                && ram[ADDR_PLAYER_X_HI] == ram[ADDR_OBJ_X_HI + slot]
            {
                let solid_now = count_bowser_floor_bricks(ram, prg_ram, ram[ADDR_OBJ_X_HI + slot]);
                let init = *self.bowser_initial_floor_bricks.get_or_insert(solid_now);
                let last = *self.bowser_last_floor_bricks.get_or_insert(solid_now);
                if solid_now < last {
                    self.bowser_last_floor_bricks = Some(solid_now);
                    newly_broken_bricks = true;
                }
                let broken = init.saturating_sub(solid_now);
                // Bounded monotonic partial credit (16 px/brick, capped at 4 hits = 512 px),
                // reserving the final 5th hit (+128 px) for verified pit-kill ($9A >= 2).
                let brick_px = (u32::from(broken) * 16).min(4 * SMB3_BOSS_HIT_PX);
                target_px = target_px.max(brick_px);
            }
        }
        let gained = target_px > self.boss_progress_px;
        if gained {
            self.boss_progress_px = target_px;
        }
        gained || newly_broken_bricks
    }

    fn stage_area_px(&self) -> u32 {
        self.area_records
            .iter()
            .fold(0_u32, |acc, r| acc.saturating_add(r.scored_delta()))
    }

    fn current_total_px(&self) -> u32 {
        self.completed_px
            .saturating_add(self.stage_bonus_px)
            .saturating_add(self.boss_progress_px)
            .saturating_add(self.stage_area_px())
    }

    fn init_stage_area_record(&mut self, ram: &[u8]) {
        let key = Self::current_area_key(ram);
        let (_, wy) = player_world_xy(ram);
        let descending = ram[ADDR_LEVEL_VERTICAL] != 0 && wy < 512;
        let pos = Self::current_axis_pos(ram, descending);
        self.current_area_key = key;
        self.area_records.clear();
        self.area_records.push(AreaProgressRecord {
            key,
            max_pos: pos,
            best_delta: 0,
            provisional_cap: None,
            descending,
            counted_bonus: false,
            detour_closed: false,
        });
        self.last_active_near_end = false;
        self.last_active_remaining_px = None;
        self.bowser_initial_floor_bricks = None;
        self.bowser_last_floor_bricks = None;
    }

    fn progress_snapshot(&self, tick: u64, outcome: Option<ClockDuckOutcome>) -> DuckProgress {
        let total = self.best_total_px;
        const ZONE_PX: u32 = SMB3_CHECKPOINT_PX * 2; // 512 px (~2 screens) per zone
        const SEG_PX: u32 = SMB3_CHECKPOINT_PX / 2; // 128 px per sub-segment
        let zone_rem = total % ZONE_PX;
        let seg_rem = total % SEG_PX;
        DuckProgress {
            tick,
            crossings: total / ZONE_PX,
            crossing_milli: ((zone_rem * 1000) / ZONE_PX).min(999),
            cleared: total / SEG_PX,
            crossing_cleared: zone_rem / SEG_PX,
            gap_reached: seg_rem >= (SEG_PX / 2),
            landings: u32::from(self.stages_cleared),
            outcome,
            portal_course: false,
        }
    }
}

impl NesGameAdapter for Smb3Adapter {
    fn name(&self) -> &'static str {
        "nes-smb3"
    }

    fn body_length_px(&self) -> f32 {
        SMB3_BODY_LENGTH_PX
    }

    fn visible_crop(&self) -> NativeVideoCrop {
        SMB3_VISIBLE_CROP
    }

    fn max_ticks(&self) -> u64 {
        self.pattern.visit_ticks()
    }

    fn default_action(&self) -> CreatureAction {
        CreatureAction::Smb3(Smb3Controls::default())
    }

    fn boot_cache_key(&self, _seed: u64, variant: u8) -> u64 {
        let stage_idx = self.route.first().copied().unwrap_or(0) as u64;
        (stage_idx << 8) | u64::from(variant & 1)
    }

    fn controls_to_buttons(&self, action: CreatureAction) -> ControllerButtons {
        match action {
            CreatureAction::Smb3(c) => controls_to_buttons(c),
            _ => ControllerButtons::NONE,
        }
    }

    fn menu_override_buttons(
        &mut self,
        machine: &mut NesMachine,
        tick: u64,
    ) -> Option<ControllerButtons> {
        if is_smb3_gameplay_active(machine) && !self.awaiting_next_stage {
            return None;
        }
        strip_warp_whistles(machine);

        // Skip King's Rescue cutscene after clearing an Airship on multi-stage tiers.
        {
            let ram = machine.bus_mut().ram_mut();
            let p = usize::from(ram[ADDR_PLAYER_CURRENT] & 1);
            if ram[ADDR_MAP_ENTER_KING + p] != 0 {
                ram[ADDR_MAP_ENTER_KING + p] = 0;
            }
            if let Some(next_world) = self.pending_world_switch {
                // Switch World_Num right as SMB3 leaves the cleared stage for the map
                // so Bank 12 natively loads the next world's tilemap, palettes, and objects.
                if ram[ADDR_EXIT_TO_MAP] != 0 || ram[ADDR_LEVEL_TILESET] == 0 {
                    ram[ADDR_WORLD_NUM] = next_world;
                    if ram[ADDR_LEVEL_TILESET] == 0 {
                        self.pending_world_switch = None;
                    }
                }
            }
        }

        if self.awaiting_next_stage {
            let next_stage = self.current_stage();
            if is_world_map_idle(machine) {
                stage_map_entry_prepare(machine, next_stage);
                let first_prepare = !self.prepared_next_stage;
                self.prepared_next_stage = true;
                // Only press A on static stage panels; encounter panels (Airships,
                // Piranha Traps, W8 Tanks/Ship/Hands/Airship) enter natively via
                // Bank 11 $B6B2 without A so conflicting static panels cannot fire.
                let press_a = next_stage.map_object_type == 0 && (first_prepare || (tick & 3) == 0);
                return Some(if press_a {
                    ControllerButtons::A
                } else {
                    ControllerButtons::NONE
                });
            }
            // Before we explicitly prepare the next stage on idle $0D, suppress all
            // roaming/stale World Map objects so Map_Operation $0C -> $0D cannot
            // auto-enter an unintended Airship or Hammer Bro encounter.
            if !self.prepared_next_stage {
                clear_map_objects(machine);
            }
        }
        Some(ControllerButtons::NONE)
    }

    fn boot_to_gameplay(
        &self,
        machine: &mut NesMachine,
        _seed: u64,
        variant: u8,
    ) -> Result<(), String> {
        let stage = SMB3_STAGES[self.route[0]];
        let extra_title_wait: usize = if (variant & 1) != 0 { 19 } else { 0 };
        let mut entered_map = false;
        let mut map_ready_frames = 0_usize;

        for frame in 0..BOOT_MAX_FRAMES {
            let seq = frame as u64 + 1;
            let buttons = if !entered_map {
                let ram = machine.bus().ram();
                if ram[ADDR_LEVEL_TILESET] == 0
                    && ram[ADDR_STACK100] == STACK100_ACTIVE
                    && ram[ADDR_MAP_OPERATION] == 0x0d
                {
                    entered_map = true;
                    ControllerButtons::NONE
                } else {
                    if ram[ADDR_LEVEL_TILESET] == 0 && ram[ADDR_STACK100] == STACK100_ACTIVE {
                        // Suppress roaming World Map objects during Map_Init so no
                        // encounter can fire before we reach idle $0D.
                        clear_map_objects(machine);
                    }
                    if frame >= 90 + extra_title_wait && ((frame - extra_title_wait) % 12) < 2 {
                        ControllerButtons::START
                    } else {
                        ControllerButtons::NONE
                    }
                }
            } else {
                if is_smb3_gameplay_active(machine) && matches_stage_identity(machine, stage) {
                    return Ok(());
                }
                if is_world_map_idle(machine) {
                    map_ready_frames += 1;
                    stage_map_entry_prepare(machine, stage);
                    if stage.map_object_type == 0 && map_ready_frames % 4 == 1 {
                        ControllerButtons::A
                    } else {
                        ControllerButtons::NONE
                    }
                } else {
                    ControllerButtons::NONE
                }
            };

            // For World 2..8 starts, write target World_Num on the Title Screen right
            // before Start launches World Map init so Bank 12 natively loads that world.
            if !entered_map && stage.world != 0 && frame >= 80 + extra_title_wait {
                let ram = machine.bus_mut().ram_mut();
                if ram[ADDR_LEVEL_TILESET] == 0 && ram[ADDR_WORLD_NUM] != stage.world {
                    ram[ADDR_WORLD_NUM] = stage.world;
                }
            }

            machine
                .run_frame_with_input(FrameInput::new(seq, [buttons, ControllerButtons::NONE]))
                .map_err(|e| format!("SMB3 boot frame {frame} failed: {e}"))?;

            if entered_map
                && is_smb3_gameplay_active(machine)
                && matches_stage_identity(machine, stage)
            {
                return Ok(());
            }
        }

        let ram = machine.bus().ram();
        let lay_ptr = u16::from(ram[ADDR_LAY_PTR_LO]) | (u16::from(ram[ADDR_LAY_PTR_HI]) << 8);
        Err(format!(
            "SMB3 failed to reach stage {} (expected ts=0x{:02x} lay=0x{:04x}) within {BOOT_MAX_FRAMES} frames \
             (world={}, tileset=0x{:02x}, lay=0x{:04x}, stack100=0x{:02x}, map_op=0x{:02x}, dying={}, exit={})",
            stage.label,
            stage.expected_tileset,
            stage.expected_lay_ptr,
            ram[ADDR_WORLD_NUM] + 1,
            ram[ADDR_LEVEL_TILESET],
            lay_ptr,
            ram[ADDR_STACK100],
            ram[ADDR_MAP_OPERATION],
            ram[ADDR_PLAYER_DYING],
            ram[ADDR_EXIT_TO_MAP],
        ))
    }

    fn is_gameplay_active(&self, machine: &NesMachine) -> bool {
        is_smb3_gameplay_active(machine) && !self.awaiting_next_stage
    }

    fn reset_episode_tracker(&mut self, machine: &NesMachine) {
        let ram = machine.bus().ram();
        self.route_index = 0;
        self.max_lives = ram[ADDR_PLAYER_LIVES];
        self.init_stage_area_record(ram);
        self.stage_bonus_px = 0;
        self.boss_progress_px = 0;
        self.completed_px = 0;
        self.best_total_px = 0;
        self.stage_clear_latched = false;
        self.awaiting_next_stage = false;
        self.prepared_next_stage = false;
        self.pending_world_switch = None;
        self.stall_ticks = 0;
        self.active_ticks = 0;
        self.stages_cleared = 0;
    }

    fn update_after_step(
        &mut self,
        machine: &NesMachine,
        tick: u64,
        _action: CreatureAction,
    ) -> DuckProgress {
        let ram = machine.bus().ram();
        let prg_ram = machine.bus().cartridge().prg_ram();
        let prg_rom = machine.bus().cartridge().image().prg_rom();
        let active = is_smb3_gameplay_active(machine);
        let stall_paused = is_smb3_victory_stall_paused(machine);

        // Strict 1-life rule: track peak lives so collecting a 1-Up never masks
        // a later life loss, and end immediately on dying animation or failed map return.
        let lives = ram[ADDR_PLAYER_LIVES];
        let died = ram[ADDR_PLAYER_DYING] != 0
            || lives < self.max_lives
            || (ram[ADDR_EXIT_TO_MAP] != 0 && ram[ADDR_MAP_RETURN_STATUS] != 0);
        if died {
            return self.progress_snapshot(tick, Some(ClockDuckOutcome::Fell));
        }
        self.max_lives = self.max_lives.max(lives);

        // Award boss hits and Bowser floor-brick breaks even during boss-defeat
        // transitions so stall_ticks resets immediately (including 2-tile slams).
        let mut boss_made_progress = false;
        if !self.awaiting_next_stage && !self.stage_clear_latched {
            boss_made_progress = self.update_boss_progress(ram, prg_ram);
            if boss_made_progress {
                self.best_total_px = self.current_total_px();
                self.stall_ticks = 0;
            }
        }

        // Stage clear detection: Goal Roulette, Fortress Orb, Airship Wand, Treasure Chest,
        // or Bowser Princess Door. Also credit a guaranteed-clear celebration cutscene if
        // `visit_ticks` expires during victory music on the final required stage.
        let target = self.pattern.stages_to_clear().min(self.route.len() as u8);
        let cutscene_clear_at_cap = tick >= self.max_ticks()
            && self.stages_cleared.saturating_add(1) >= target
            && is_smb3_guaranteed_clear_cutscene(ram, prg_ram);
        let cleared_now = !self.stage_clear_latched
            && !self.awaiting_next_stage
            && ((ram[ADDR_EXIT_TO_MAP] != 0 && ram[ADDR_MAP_RETURN_STATUS] == 0)
                || ram[ADDR_BOWSER_DEFEATED] != 0
                || cutscene_clear_at_cap);
        if cleared_now {
            self.stage_clear_latched = true;
            self.stages_cleared = self.stages_cleared.saturating_add(1);
            self.completed_px = self
                .current_total_px()
                .saturating_add(SMB3_STAGE_CLEAR_BONUS_PX);
            self.area_records.clear();
            self.stage_bonus_px = 0;
            self.boss_progress_px = 0;
            self.bowser_initial_floor_bricks = None;
            self.bowser_last_floor_bricks = None;
            self.best_total_px = self.completed_px;
            self.stall_ticks = 0;

            if self.stages_cleared >= target || ram[ADDR_BOWSER_DEFEATED] != 0 {
                return self.progress_snapshot(tick, Some(ClockDuckOutcome::Exited));
            }
            let prev_world = self.current_stage().world;
            self.route_index = (self.route_index + 1).min(self.route.len() - 1);
            let next_world = self.current_stage().world;
            if next_world != prev_world {
                self.pending_world_switch = Some(next_world);
            }
            self.awaiting_next_stage = true;
            self.prepared_next_stage = false;
        }

        if active {
            if self.awaiting_next_stage {
                let expected = self.current_stage();
                if self.prepared_next_stage && matches_stage_identity(machine, expected) {
                    // Confirmed entry into the expected next stage on a multi-stage tier.
                    self.awaiting_next_stage = false;
                    self.prepared_next_stage = false;
                    self.stage_clear_latched = false;
                    self.init_stage_area_record(ram);
                    self.stage_bonus_px = 0;
                    self.boss_progress_px = 0;
                    self.best_total_px = self.completed_px;
                    self.stall_ticks = 0;
                } else {
                    if tick >= self.max_ticks() {
                        return self.progress_snapshot(tick, Some(ClockDuckOutcome::TimedOut));
                    }
                    return self.progress_snapshot(tick, None);
                }
            }

            self.active_ticks = self.active_ticks.saturating_add(1);
            let mut local_progress = boss_made_progress;

            // Track per-sub-area high-water mark keyed by `(tileset, lay_ptr, obj_ptr)` so
            // revisiting a room through doors or pipes never re-earns distance, and returning
            // from an optional round-trip bonus room rolls back its provisional credit cleanly.
            let key = Self::current_area_key(ram);
            if key != self.current_area_key {
                self.current_area_key = key;
                if let Some(revisit_idx) = self.area_records.iter().position(|r| r.key == key) {
                    if self.area_records[revisit_idx].detour_closed {
                        // Re-entering a previously closed sibling room (e.g. 4-6 giant/small
                        // world swap): do not re-grant sub-area bonus, and anchor max_pos to
                        // at least the new entry point so already-traversed coordinates never
                        // earn progress while genuinely new ground further ahead still counts.
                        let desc = self.area_records[revisit_idx].descending;
                        let entry_pos = Self::current_axis_pos(ram, desc);
                        let rec = &mut self.area_records[revisit_idx];
                        rec.max_pos = rec.max_pos.max(entry_pos);
                        rec.detour_closed = false;
                    }
                    for rec in &mut self.area_records[(revisit_idx + 1)..] {
                        if rec.counted_bonus {
                            self.stage_bonus_px =
                                self.stage_bonus_px.saturating_sub(SMB3_SUBAREA_BONUS_PX);
                            rec.counted_bonus = false;
                        }
                        rec.best_delta = 0;
                        rec.detour_closed = true;
                    }
                } else {
                    // Promote any open provisional parent room once the player progresses
                    // onward into a further unvisited room.
                    for rec in &mut self.area_records {
                        if !rec.detour_closed {
                            rec.provisional_cap = None;
                        }
                    }
                    let (_, wy) = player_world_xy(ram);
                    let descending = ram[ADDR_LEVEL_VERTICAL] != 0 && wy < 512;
                    let start_pos = Self::current_axis_pos(ram, descending);
                    let award_bonus = self.last_active_near_end;
                    let provisional_cap = if award_bonus {
                        None
                    } else {
                        self.last_active_remaining_px
                    };
                    self.area_records.push(AreaProgressRecord {
                        key,
                        max_pos: start_pos,
                        best_delta: 0,
                        provisional_cap,
                        descending,
                        counted_bonus: award_bonus,
                        detour_closed: false,
                    });
                    if award_bonus {
                        self.stage_bonus_px =
                            self.stage_bonus_px.saturating_add(SMB3_SUBAREA_BONUS_PX);
                    }
                    local_progress = true;
                }
            }

            let has_goal_or_boss = (0..OBJECT_SLOTS).any(|s| {
                ram[ADDR_OBJ_STATE + s] == 2
                    && (is_goal_object(ram[ADDR_OBJ_ID + s])
                        || is_boss_object(ram[ADDR_OBJ_ID + s]))
            }) || (0..SPECIAL_SLOTS)
                .any(|s| prg_ram[WRAM_SPECIAL_ID_OFF + s] == SPECIAL_ID_MAGIC_WAND);

            let cap_now = horizontal_area_x_cap(ram, prg_ram, prg_rom);
            if let Some(rec) = self.area_records.iter_mut().find(|r| r.key == key) {
                if has_goal_or_boss {
                    rec.provisional_cap = None;
                }
                let axis_pos = Self::current_axis_pos(ram, rec.descending);
                let effective_pos = cap_now.map_or(axis_pos, |cap| axis_pos.min(cap));
                if effective_pos > rec.max_pos {
                    let gained = (effective_pos - rec.max_pos) as u32;
                    rec.max_pos = effective_pos;
                    rec.best_delta = rec.best_delta.saturating_add(gained);
                    local_progress = true;
                }
                let (wx, wy) = player_world_xy(ram);
                if ram[ADDR_LEVEL_VERTICAL] != 0 {
                    let row = (wy + 16).div_euclid(16);
                    self.last_active_near_end = if rec.descending {
                        row >= vertical_bottom_end_row(ram)
                    } else {
                        row <= 20
                    };
                    self.last_active_remaining_px = None;
                } else {
                    let end_x = i32::from(ram[ADDR_HORZ_SCROLL_MAX]) * 256;
                    self.last_active_near_end = wx >= end_x - 64;
                    let remaining = (end_x + 112)
                        .saturating_sub(rec.max_pos)
                        .saturating_sub(64)
                        .max(0) as u32;
                    self.last_active_remaining_px = Some(remaining);
                }
            }

            // Recompute committed progress from the active non-detour path so closing
            // an optional bonus room never leaves excess detour credit frozen in score.
            self.best_total_px = self.current_total_px();

            if local_progress {
                self.stall_ticks = 0;
            } else if !stall_paused {
                self.stall_ticks = self.stall_ticks.saturating_add(1);
            }

            if self.stall_ticks >= self.pattern.stall_ticks() {
                return self.progress_snapshot(tick, Some(ClockDuckOutcome::TimedOut));
            }
        }

        if tick >= self.max_ticks() {
            return self.progress_snapshot(tick, Some(ClockDuckOutcome::TimedOut));
        }

        self.progress_snapshot(tick, None)
    }

    fn observe_into(
        &self,
        machine: &NesMachine,
        _tick: u64,
        prev_action: CreatureAction,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let prev = match prev_action {
            CreatureAction::Smb3(c) => c,
            _ => Smb3Controls::default(),
        };
        build_smb3_observation_with_direction(
            machine,
            prev,
            self.current_vertical_descending(),
            out,
        )
    }

    fn secondary_posture(&self, machine: &NesMachine) -> bool {
        machine.bus().ram()[ADDR_PLAYER_SUIT] > 0
    }

    fn tick_sample(&self, machine: &NesMachine) -> Option<CreatureTickSample> {
        if !is_smb3_gameplay_active(machine) {
            return None;
        }
        let ram = machine.bus().ram();
        let (origin, _, _) = player_center_yup(ram);
        let vx = f32::from(ram[ADDR_PLAYER_VX] as i8) * (60.0 / 16.0);
        let vy = -f32::from(ram[ADDR_PLAYER_VY] as i8) * (60.0 / 16.0);
        let goal = resolve_smb3_goal_yup(machine, self.current_vertical_descending());
        Some(CreatureTickSample {
            position: origin,
            velocity: Vec2::new(vx, vy),
            goal,
            radius: SMB3_BODY_LENGTH_PX * 0.5,
            grounded: ram[ADDR_PLAYER_IN_AIR] == 0,
            ledge_attached: ram[ADDR_PLAYER_IN_VINE] != 0 || ram[ADDR_PLAYER_SUIT] > 0,
            wall_jumps: 0,
            wall_slide_ticks: 0,
            wall_sliding: false,
            blast_knocks: 0,
        })
    }

    fn viewer_goal_overlay(&self, machine: &NesMachine) -> ViewerGoalOverlay {
        let mut overlay = ViewerGoalOverlay::empty_native();
        if !is_smb3_gameplay_active(machine) {
            return overlay;
        }
        let ram = machine.bus().ram();
        let prg_ram = machine.bus().cartridge().prg_ram();
        let prg_rom = machine.bus().cartridge().image().prg_rom();
        let (origin, world_h, vertical) = player_center_yup(ram);
        let (_, wy) = player_world_xy(ram);
        let descending = vertical && self.current_vertical_descending().unwrap_or(wy < 512);

        let mut target = bowser_princess_door_pos(ram, prg_ram, world_h);
        if target.is_none() {
            let mut boss_pos = None;
            for slot in 0..OBJECT_SLOTS {
                if ram[ADDR_OBJ_STATE + slot] != 2 {
                    continue;
                }
                let id = ram[ADDR_OBJ_ID + slot];
                if id == 0 || is_boss_defeated_or_dying(id, slot, ram) {
                    continue;
                }
                let ox = (i32::from(ram[ADDR_OBJ_X_HI + slot]) << 8)
                    | i32::from(ram[ADDR_OBJ_X_LO + slot]);
                let oy = (i32::from(ram[ADDR_OBJ_Y_HI + slot] as i8) << 8)
                    | i32::from(ram[ADDR_OBJ_Y_LO + slot]);
                let pos = Vec2::new(ox as f32 + 8.0, world_h - (oy as f32 + 16.0));
                if is_goal_object(id) {
                    target = Some(pos);
                } else if is_boss_object(id) {
                    boss_pos = Some(pos);
                }
            }
            let cam_x = (i32::from(ram[ADDR_CAM_X_HI]) << 8) | i32::from(ram[ADDR_CAM_X_LO]);
            for slot in 0..SPECIAL_SLOTS {
                if prg_ram[WRAM_SPECIAL_ID_OFF + slot] == SPECIAL_ID_MAGIC_WAND {
                    let sx = cam_x
                        + i32::from(ram[ADDR_SPECIAL_X_LO + slot].wrapping_sub(ram[ADDR_CAM_X_LO]));
                    let sy = (i32::from(prg_ram[WRAM_SPECIAL_Y_HI_OFF + slot] as i8) << 8)
                        | i32::from(ram[ADDR_SPECIAL_Y_LO + slot]);
                    target = Some(Vec2::new(sx as f32 + 4.0, world_h - (sy as f32 + 4.0)));
                }
            }
            target = target.or(boss_pos);
        }
        if target.is_none() && (horz_end_screen_x(ram).is_some() || vertical) {
            let (min_col, grid_cols, max_row_down) = smb3_viewport_bounds(ram, vertical);
            let mut end_portal_pos = None;
            for gr in 0..SMB3_GRID_ROWS {
                let row_down = max_row_down - gr as i32;
                for gc in 0..grid_cols {
                    let col = min_col + gc as i32;
                    let tile = read_smb3_tile(ram, prg_ram, col, row_down);
                    if tile == 0 {
                        continue;
                    }
                    if let Some(ppos) =
                        canonical_portal_pos(ram, prg_ram, prg_rom, col, row_down, tile, world_h)
                    {
                        update_end_portal_candidate(
                            ram,
                            descending,
                            origin,
                            col,
                            row_down,
                            ppos,
                            &mut end_portal_pos,
                        );
                    }
                }
            }
            target = end_portal_pos;
        }

        if let Some(gp) = target {
            let cam_x = (i32::from(ram[ADDR_CAM_X_HI]) << 8) | i32::from(ram[ADDR_CAM_X_LO]);
            let cam_y = if vertical {
                i32::from(ram[0x0013]) * 240 + i32::from(ram[0x00fc])
            } else {
                i32::from(ram[0x00fc])
            };
            let sx = gp.x - cam_x as f32;
            let sy = (world_h - gp.y) - cam_y as f32;
            let crop = self.visible_crop();
            let max_y = (crop.y + crop.height).min(192) as f32;
            if (crop.x as f32..=(crop.x + crop.width) as f32).contains(&sx)
                && (crop.y as f32..=max_y).contains(&sy)
            {
                overlay.markers.push(ViewerGoalMarker::active(sx, sy));
            }
        }
        overlay
    }

    fn scripted_controls(&self, machine: &NesMachine) -> CreatureAction {
        let ram = machine.bus().ram();
        let prg_ram = machine.bus().cartridge().prg_ram();
        let prg_rom = machine.bus().cartridge().image().prg_rom();
        let (wx, wy) = player_world_xy(ram);
        let col = (wx + 8).div_euclid(16);
        let feet_row = (wy + 32).div_euclid(16);
        let grounded = ram[ADDR_PLAYER_IN_AIR] == 0;
        let rising = (ram[ADDR_PLAYER_VY] as i8) < 0;

        // Steer directly beneath Goal Roulette Card (`$41`) and jump straight up into it
        // (including walking back left if Mario ran past it).
        for slot in 0..OBJECT_SLOTS {
            if ram[ADDR_OBJ_STATE + slot] == 2
                && ram[ADDR_OBJ_ID + slot] == 0x41
                && ram[ADDR_OBJ_VAR5 + slot] == 0
            {
                let ox = (i32::from(ram[ADDR_OBJ_X_HI + slot]) << 8)
                    | i32::from(ram[ADDR_OBJ_X_LO + slot]);
                let dx = (ox + 4) - wx;
                if (-160..=48).contains(&dx) {
                    let move_x_milli = if dx < -6 {
                        -1000
                    } else if dx > 6 {
                        1000
                    } else {
                        0
                    };
                    let under_card = (-14..=14).contains(&dx);
                    return CreatureAction::Smb3(Smb3Controls {
                        move_x_milli,
                        move_y_milli: 0,
                        jump: under_card && (grounded || rising),
                        action: false,
                    });
                }
            }
        }

        // Enter door at Mario's feet/body or vertical pipe beneath Mario on the final screen.
        let tile_at_body = read_smb3_tile(ram, prg_ram, col, feet_row - 1);
        let tile_at_feet = read_smb3_tile(ram, prg_ram, col, feet_row);
        if grounded && is_smb3_enterable_door(tile_at_body, ram) {
            return CreatureAction::Smb3(Smb3Controls {
                move_x_milli: 0,
                move_y_milli: 1000,
                jump: false,
                action: false,
            });
        }
        if grounded
            && horz_end_screen_x(ram).is_some_and(|end_x| wx >= end_x - 32)
            && is_smb3_enterable_pipe(tile_at_feet, ram, prg_rom)
            && !is_sideways_enterable_pipe(tile_at_feet, ram, prg_rom)
        {
            return CreatureAction::Smb3(Smb3Controls {
                move_x_milli: 0,
                move_y_milli: -1000,
                jump: false,
                action: false,
            });
        }

        // If Mario jumped past an end-screen portal (e.g. 5-3 one-screen vertical pipe
        // or Airship deck pipe), walk back left and hop onto it rather than running into
        // the right wall.
        if horz_end_screen_x(ram).is_some() {
            let goal_x =
                resolve_smb3_goal_yup(machine, self.current_vertical_descending()).x as i32;
            let dx = goal_x - (wx + 8);
            if dx < -12 {
                let wall_left =
                    tile_solidity(read_smb3_tile(ram, prg_ram, col - 1, feet_row - 1), prg_ram).1;
                return CreatureAction::Smb3(Smb3Controls {
                    move_x_milli: -1000,
                    move_y_milli: 0,
                    jump: if grounded { wall_left } else { rising },
                    action: false,
                });
            }
        }

        let tile_ahead = read_smb3_tile(ram, prg_ram, col + 1, feet_row - 1);
        let tile_far = read_smb3_tile(ram, prg_ram, col + 2, feet_row - 1);
        let sideways_pipe_ahead = is_sideways_enterable_pipe(tile_ahead, ram, prg_rom)
            || (is_sideways_enterable_pipe(tile_far, ram, prg_rom)
                && !tile_solidity(tile_ahead, prg_ram).1);
        let ahead_wall = !sideways_pipe_ahead
            && (tile_solidity(tile_ahead, prg_ram).1 || tile_solidity(tile_far, prg_ram).1);
        let ahead_pit = !tile_solidity(read_smb3_tile(ram, prg_ram, col + 1, feet_row), prg_ram).0
            && !tile_solidity(read_smb3_tile(ram, prg_ram, col + 2, feet_row), prg_ram).0;
        let enemy_ahead = (0..OBJECT_SLOTS).any(|slot| {
            if ram[ADDR_OBJ_STATE + slot] != 2 {
                return false;
            }
            let id = ram[ADDR_OBJ_ID + slot];
            if id == 0
                || is_lift_object(id)
                || is_powerup_object(slot, id)
                || is_goal_object(id)
                || is_boss_defeated_or_dying(id, slot, ram)
            {
                return false;
            }
            let ox =
                (i32::from(ram[ADDR_OBJ_X_HI + slot]) << 8) | i32::from(ram[ADDR_OBJ_X_LO + slot]);
            let oy = (i32::from(ram[ADDR_OBJ_Y_HI + slot] as i8) << 8)
                | i32::from(ram[ADDR_OBJ_Y_LO + slot]);
            let dx = ox - wx;
            let dy = (oy - wy).abs();
            (4..=52).contains(&dx) && dy < 40
        });
        let jump = if grounded {
            ahead_wall || ahead_pit || enemy_ahead
        } else {
            rising
        };
        CreatureAction::Smb3(Smb3Controls {
            move_x_milli: 1000,
            move_y_milli: 0,
            jump,
            action: true,
        })
    }
}
