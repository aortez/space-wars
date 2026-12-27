//! `NesGameAdapter` for user-supplied US NTSC *Super Mario Bros. 2* (Mapper 4 / MMC3) ROMs.
//!
//! No copyrighted ROM bytes are bundled in the repository. Callers supply their
//! own US NTSC *Super Mario Bros. 2* `.nes` file via `--rom <PATH>`,
//! `SPACEWARS_NES_SMB2_ROM`, or the Space-Wars `<config-dir>/roms/` library.
//!
//! Standard US NTSC *Super Mario Bros. 2* RAM & PRG-RAM map (`Xkeeper0/smb2`):
//! - `$0010`: global frame counter
//! - `$0014/$0028` & `$001E/$0032`: Player world X (hi/lo) and Y (hi/lo)
//! - `$0015..$001D` / `$0029..$0031`, `$001F..$0027` / `$0033..$003B`: 9 object slots X/Y
//! - `$003C/$0046` & `$003D..$0045` / `$0047..$004F`: Player & 9 object velocities (1/16 px/frame)
//! - `$0050`: `PlayerState` (`0` normal, `1` climbing, `2` lifting, `4..5` jar, `6` hawkmouth, `7` dying)
//! - `$0051..$0059`: `EnemyState` (`0` inactive, `1` alive, `2` dead, `3..7` effects/sand)
//! - `$008F`: `CurrentCharacter` (`0` Mario, `1` Princess, `2` Toad, `3` Luigi)
//! - `$0090..$0098`: `ObjectType` (`EnemyIds`)
//! - `$0099/$009A/$009C/$009D`: `PlayerInAir`, `PlayerDucking`, `HoldingItem`, `PlayerDirection`
//! - `$00CA/$00CB`: `ScreenYHi/Lo` (camera top Y)
//! - `$00EC`: `IsHorizontalLevel` (`0` vertical, `1` horizontal)
//! - `$0100`: `StackArea` (`$40` menu, `$41` pause, `$80` transition, `$C0` gameplay)
//! - `$041B/$0428/$042A/$042B/$042D`: `PlayerLock`, screen X/Y, carried object slot index
//! - `$0465..$046D`: `EnemyHP` (boss hits remaining)
//! - `$046E..$0476`: `SpriteFlags46E` (`bit 0` top-damage, `bit 1` unliftable)
//! - `$04AE/$04B0/$04B4/$04B5/$04B8`: `AreaInitialized`, `KeyUsed`, `HawkmouthClosing`,
//!   `CrystalAndHawkmouthOpenSize`, `BossBeaten`
//! - `$04BE/$04C0`: `ScreenBoundaryLeftHi/Lo` (camera left X)
//! - `$04C2/$04C3/$04C9/$04CA/$04DF/$04E0`: health, max health, float timer, crouch charge, quicksand, star
//! - `$04EC/$04ED/$04F8`: `GameMode` (`0` gameplay, `1` title card, `2` game over, `3` bonus chance, `4` warp),
//!   `ExtraLives`, `FryguySplitFlames`
//! - `$0531/$0532/$0533/$053F`: `CurrentLevel` (`0..=19`), `CurrentLevelArea` (`0..=9`),
//!   `CurrentLevelEntryPage`, `CurrentLevelPages`
//! - `$054C/$0553/$0557`: live character stats (`JumpHeightStanding`, `JumpFloatLength`, `RunSpeedRight`)
//! - `$0609/$0627/$0628/$0629/$0635/$06F3`: `MusicPlaying1`, `DoAreaTransition`, `InSubspaceOrJar`,
//!   `CurrentLevelRelative`, `CurrentWorld`, `GameMilestoneCounter`
//! - `$0700..$07EF`: `SubAreaTileLayout` (decoded 15×16 tilemap for Subspace/Jar)
//! - PRG-RAM `$6000..$695F` (`prg_ram[0..0x960]`): `DecodedLevelData` (10 pages × 240 bytes)
//!
//! Gameplay itself is 100% controller-only. Character selection uses real D-pad
//! presses on the Character Select menu; for non-1-1 stages only, level selection
//! writes `$0635/$0531/$04E7/$0629` once on the Character Select screen before
//! SMB2 natively initializes the stage (`Smb2_1_1`, `Smb2World1`, and
//! `Smb2FullGame` boot completely cold with zero RAM writes).

use super::{
    NesGameAdapter,
    polar::{
        MAX_TILE_GRID_ROWS, NES_SENSOR_RANGE_PX, NesObject, NesSelfState, SolidBox, TileGrid,
        encode_tile_grid_with_boxes_observation,
    },
};
use crate::creature_task::{CreatureAction, CreatureTickSample};
use engine_common::{
    ClockDuckOutcome, NativeVideoCrop, NesSmb2CoursePattern,
    brain_controls::{CreatureControls, Smb2Controls},
};
use engine_core::Vec2;
use engine_nes::{
    CartridgeIdentity, CartridgeImage, ControllerButtons, FRAME_HEIGHT, FRAME_WIDTH, FrameInput,
    NesMachine,
};
use engine_rapier::world::polar::policy::{CreatureObservation, ObjectKind, SMB2_EXTRA_FEATURES};
use scenario_clock::duck_training::DuckProgress;
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, RwLock},
};

pub const ENV_SMB2_ROM: &str = "SPACEWARS_NES_SMB2_ROM";
pub const SMB2_BODY_LENGTH_PX: f32 = 24.0;
const SMB2_TILE_PX: f32 = 16.0;
const SMB2_GRID_COLS: usize = 17;
const SMB2_GRID_ROWS: usize = 16;
const SMB2_SCREEN_H: f32 = FRAME_HEIGHT as f32;
const SMB2_CHECKPOINT_PX: u32 = 512;
const SMB2_SUB_MILESTONE_PX: u32 = 128;
const SMB2_AREA_BONUS_PX: u32 = 512;
const SMB2_BOSS_HP_BUDGET_PX: u32 = 256;
const SMB2_BOSS_BEATEN_PX: u32 = 128;
const SMB2_CRYSTAL_GRABBED_PX: u32 = 192;
const SMB2_STAGE_CLEAR_BONUS_PX: u32 = 512;
const SMB2_KEY_BONUS_PX: u32 = 192;
const SMB2_UNLOCK_BONUS_PX: u32 = 192;
const MAX_ROM_BYTES: u64 = 16 * 1024 * 1024;
const BOOT_MAX_FRAMES: usize = 1_200;
pub const HANDOVER_FRAMES: usize = 4;

pub const SMB2_VISIBLE_CROP: NativeVideoCrop = NativeVideoCrop {
    x: 0,
    y: 8,
    width: FRAME_WIDTH as u32,
    height: (FRAME_HEIGHT - 16) as u32,
};

// US NTSC SMB2 (PRG bank F) hardware/content signatures.
const SMB2_US_WORLD_START_SIG: [u8; 8] = [0x00, 0x03, 0x06, 0x09, 0x0c, 0x0f, 0x12, 0x14];
const SMB2_US_TILE_SOLIDNESS_SIG: [u8; 12] = [
    0x01, 0x43, 0x80, 0xc0, 0x12, 0x60, 0x91, 0xca, 0x18, 0x69, 0x98, 0xd5,
];

// CPU RAM addresses ($0000..$07FF).
const ADDR_PLAYER_X_HI: usize = 0x0014;
const ADDR_OBJECT_X_HI: usize = 0x0015;
const ADDR_PLAYER_Y_HI: usize = 0x001e;
const ADDR_OBJECT_Y_HI: usize = 0x001f;
const ADDR_PLAYER_X_LO: usize = 0x0028;
const ADDR_OBJECT_X_LO: usize = 0x0029;
const ADDR_PLAYER_Y_LO: usize = 0x0032;
const ADDR_OBJECT_Y_LO: usize = 0x0033;
const ADDR_PLAYER_VX: usize = 0x003c;
const ADDR_OBJECT_VX: usize = 0x003d;
const ADDR_PLAYER_VY: usize = 0x0046;
const ADDR_OBJECT_VY: usize = 0x0047;
const ADDR_PLAYER_STATE: usize = 0x0050;
const ADDR_ENEMY_STATE: usize = 0x0051;
const ADDR_CURRENT_CHARACTER: usize = 0x008f;
const ADDR_OBJECT_TYPE: usize = 0x0090;
const ADDR_PLAYER_IN_AIR: usize = 0x0099;
const ADDR_PLAYER_DUCKING: usize = 0x009a;
const ADDR_HOLDING_ITEM: usize = 0x009c;
const ADDR_PLAYER_DIR: usize = 0x009d;
const ADDR_CAM_Y_HI: usize = 0x00ca;
const ADDR_CAM_Y_LO: usize = 0x00cb;
const ADDR_IS_HORIZONTAL: usize = 0x00ec;
const ADDR_STACK100: usize = 0x0100;
const ADDR_PLAYER_LOCK: usize = 0x041b;
const ADDR_PLAYER_SCREEN_X: usize = 0x0428;
const ADDR_PLAYER_SCREEN_Y_HI: usize = 0x042a;
const ADDR_PLAYER_SCREEN_Y_LO: usize = 0x042b;
const ADDR_CARRIED_OBJ_INDEX: usize = 0x042d;
const ADDR_ENEMY_HP: usize = 0x0465;
const ADDR_ENEMY_FLAGS_46E: usize = 0x046e;
const ADDR_AREA_INITIALIZED: usize = 0x04ae;
const ADDR_KEY_USED: usize = 0x04b0;
const ADDR_HAWKMOUTH_CLOSING: usize = 0x04b4;
const ADDR_CRYSTAL_HAWKMOUTH_OPEN: usize = 0x04b5;
const ADDR_BOSS_BEATEN: usize = 0x04b8;
const ADDR_CAM_X_HI: usize = 0x04be;
const ADDR_CAM_X_LO: usize = 0x04c0;
const ADDR_PLAYER_HEALTH: usize = 0x04c2;
const ADDR_PLAYER_MAX_HEALTH: usize = 0x04c3;
const ADDR_PLAYER_IN_ROCKET: usize = 0x04c7;
const ADDR_JUMP_FLOAT_TIMER: usize = 0x04c9;
const ADDR_CROUCH_JUMP_TIMER: usize = 0x04ca;
const ADDR_QUICKSAND_DEPTH: usize = 0x04df;
const ADDR_CURRENT_LEVEL_INIT: usize = 0x04e7;
const ADDR_GAME_MODE: usize = 0x04ec;
const ADDR_EXTRA_LIVES: usize = 0x04ed;
const ADDR_IN_JAR_TYPE: usize = 0x04ee;
const ADDR_FRYGUY_SPLIT_FLAMES: usize = 0x04f8;
const ADDR_CURRENT_LEVEL: usize = 0x0531;
const ADDR_CURRENT_LEVEL_AREA: usize = 0x0532;
const ADDR_CURRENT_LEVEL_PAGES: usize = 0x053f;
const ADDR_JUMP_HEIGHT_STANDING: usize = 0x054c;
const ADDR_JUMP_FLOAT_LENGTH: usize = 0x0553;
const ADDR_RUN_SPEED_RIGHT: usize = 0x0557;
const ADDR_MUSIC_PLAYING_1: usize = 0x0609;
const ADDR_DO_AREA_TRANSITION: usize = 0x0627;
const ADDR_IN_SUBSPACE_OR_JAR: usize = 0x0628;
const ADDR_CURRENT_LEVEL_RELATIVE: usize = 0x0629;
const ADDR_CHAR_LEVELS_COMPLETED: usize = 0x062d;
const ADDR_CURRENT_WORLD: usize = 0x0635;
const ADDR_GAME_MILESTONE: usize = 0x06f3;
const ADDR_SUB_AREA_TILE_LAYOUT: usize = 0x0700;

const STACK100_MENU: u8 = 0x40;
const STACK100_GAMEPLAY: u8 = 0xc0;
const MUSIC1_CHAR_SELECT: u8 = 0x02;

const PLAYER_STATE_CLIMBING: u8 = 0x01;
const PLAYER_STATE_GOING_DOWN_JAR: u8 = 0x04;
const PLAYER_STATE_DYING: u8 = 0x07;

const GAME_MODE_IN_GAME: u8 = 0x00;
const GAME_MODE_GAME_OVER: u8 = 0x02;
const GAME_MODE_WARP: u8 = 0x04;

const ENEMY_STATE_ALIVE: u8 = 0x01;

const OBJECT_SLOTS: usize = 9;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NesSmb2Case {
    pub seed: u64,
    pub pattern: NesSmb2CoursePattern,
    pub entrance_right: bool,
    pub width: u16,
    pub height: u16,
}

impl NesSmb2Case {
    pub const fn seeded(seed: u64, pattern: NesSmb2CoursePattern, entrance_right: bool) -> Self {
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
            "SMB2 ROM revision mismatch: run recorded {expected}, local ROM is {actual}"
        ));
    }
    Ok(())
}

/// Checks whether a parsed cartridge matches US NTSC *Super Mario Bros. 2*
/// (Mapper 4 MMC3, 128 KiB PRG, 128 KiB CHR-ROM) and carries both the
/// `WorldStartingLevel` and `TileSolidnessTable` ROM signatures.
pub fn is_smb2_cartridge(image: &CartridgeImage, _filename_hint: Option<&str>) -> bool {
    let meta = image.metadata();
    if meta.mapper != 4
        || meta.prg_rom_len != 131_072
        || meta.chr_rom_len != 131_072
        || meta.chr_is_ram
    {
        return false;
    }
    let prg = image.prg_rom();
    prg.windows(SMB2_US_WORLD_START_SIG.len())
        .any(|w| w == SMB2_US_WORLD_START_SIG)
        && prg
            .windows(SMB2_US_TILE_SOLIDNESS_SIG.len())
            .any(|w| w == SMB2_US_TILE_SOLIDNESS_SIG)
}

fn validate_smb2_cartridge(image: &CartridgeImage, source: &str) -> Result<(), String> {
    if !is_smb2_cartridge(image, None) {
        let meta = image.metadata();
        return Err(format!(
            "ROM {source} is not a supported US NTSC Super Mario Bros. 2 cartridge \
             (expected Mapper 4 MMC3, 128 KiB PRG, 128 KiB CHR-ROM with SMB2 signatures; \
             got mapper={}, prg={} bytes, chr={} bytes, chr_ram={})",
            meta.mapper, meta.prg_rom_len, meta.chr_rom_len, meta.chr_is_ram
        ));
    }
    Ok(())
}

/// Loads and parses an external `.nes` file without modifying process-global ROM state.
pub fn load_rom_path(path: &Path) -> Result<Arc<CartridgeImage>, String> {
    let meta = fs::metadata(path)
        .map_err(|e| format!("Could not read SMB2 ROM {}: {e}", path.display()))?;
    if meta.len() > MAX_ROM_BYTES {
        return Err(format!("SMB2 ROM {} exceeds 16 MiB limit", path.display()));
    }
    let bytes =
        fs::read(path).map_err(|e| format!("Could not read SMB2 ROM {}: {e}", path.display()))?;
    let image = CartridgeImage::parse(&bytes)
        .map_err(|e| format!("Invalid NES ROM {}: {e}", path.display()))?;
    Ok(Arc::new(image))
}

/// Loads an external `.nes` file and registers it as the process-level SMB2 training ROM.
pub fn register_rom_path(path: &Path) -> Result<Arc<CartridgeImage>, String> {
    let arc = load_rom_path(path)?;
    register_rom_image(Arc::clone(&arc));
    Ok(arc)
}

/// Registers an already-parsed cartridge image for SMB2 training or tests.
pub fn register_rom_image(image: Arc<CartridgeImage>) {
    *rom_slot().write().unwrap() = Some(image);
}

#[cfg(test)]
pub fn clear_registered_rom() {
    *rom_slot().write().unwrap() = None;
}

/// Scans `dir` for a US NTSC SMB2 `.nes` ROM, preferring exact identity matches.
pub fn discover_smb2_rom_in_dir_matching(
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
        if !is_smb2_cartridge(&image, None) {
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

pub fn discover_smb2_rom_in_dir(dir: &Path) -> Option<Arc<CartridgeImage>> {
    discover_smb2_rom_in_dir_matching(dir, None)
}

/// Resolves the SMB2 ROM for a specific run without mutating process-global state.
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

pub fn resolve_rom_for_run_in_dir(
    explicit_path: Option<&Path>,
    saved_rom_path: Option<&Path>,
    expected_identity: Option<&str>,
    roms_dir: Option<&Path>,
) -> Result<Arc<CartridgeImage>, String> {
    if let Some(path) = explicit_path {
        let image = load_rom_path(path)?;
        if let Some(expected) = expected_identity {
            verify_rom_identity(&image, expected)?;
        } else {
            validate_smb2_cartridge(&image, &path.display().to_string())?;
        }
        return Ok(image);
    }

    let mut mismatch_err: Option<String> = None;
    let check_candidate = |image: Arc<CartridgeImage>,
                           source: &str,
                           mismatch_err: &mut Option<String>|
     -> Option<Arc<CartridgeImage>> {
        if let Some(expected) = expected_identity {
            match verify_rom_identity(&image, expected) {
                Ok(()) => Some(image),
                Err(err) => {
                    if mismatch_err.is_none() {
                        *mismatch_err = Some(err);
                    }
                    None
                }
            }
        } else {
            match validate_smb2_cartridge(&image, source) {
                Ok(()) => Some(image),
                Err(err) => {
                    if mismatch_err.is_none() {
                        *mismatch_err = Some(err);
                    }
                    None
                }
            }
        }
    };

    if let Some(img) = rom_slot().read().unwrap().as_ref().cloned()
        && let Some(matched) = check_candidate(img, "registered SMB2 ROM", &mut mismatch_err)
    {
        return Ok(matched);
    }
    if let Some(env_path) = env::var_os(ENV_SMB2_ROM)
        && !env_path.is_empty()
    {
        let p = PathBuf::from(&env_path);
        match load_rom_path(&p) {
            Ok(img) => {
                if let Some(matched) =
                    check_candidate(img, &p.display().to_string(), &mut mismatch_err)
                {
                    return Ok(matched);
                }
            }
            Err(err) => {
                if mismatch_err.is_none() {
                    mismatch_err = Some(err);
                }
            }
        }
    }
    if let Some(saved) = saved_rom_path
        && saved.is_file()
        && let Ok(img) = load_rom_path(saved)
        && let Some(matched) = check_candidate(img, &saved.display().to_string(), &mut mismatch_err)
    {
        return Ok(matched);
    }
    if let Some(dir) = roms_dir
        && let Some(found) = discover_smb2_rom_in_dir_matching(dir, expected_identity)
        && let Some(matched) = check_candidate(found, &dir.display().to_string(), &mut mismatch_err)
    {
        return Ok(matched);
    }

    if let Some(err) = mismatch_err {
        return Err(err);
    }
    Err(
        "SMB2 ROM not found. Pass --rom <PATH>, set SPACEWARS_NES_SMB2_ROM, \
         or place a US NTSC Super Mario Bros. 2 (.nes) ROM in your Space-Wars roms/ directory."
            .into(),
    )
}

pub fn resolve_rom() -> Result<Arc<CartridgeImage>, String> {
    resolve_rom_for_run(None, None, None)
}

#[inline]
fn screen_to_world_y(screen_y: f32) -> f32 {
    SMB2_SCREEN_H - screen_y
}

#[inline]
fn vel_px_s(raw: u8) -> f32 {
    // SMB2 velocities are signed 1/16 px/frame (`16` = 1 px/frame = 60 px/s).
    f32::from(raw as i8) * 3.75
}

/// Exact port of SMB2's `TileSolidnessTable` (group 1: solid on top / one-way platform
/// or full solid wall).
#[inline]
pub fn is_tile_solid_top(tile: u8) -> bool {
    match tile >> 6 {
        0 => tile >= 0x12,
        1 => tile >= 0x60,
        2 => tile >= 0x91,
        _ => tile >= 0xca,
    }
}

/// Exact port of SMB2's `TileSolidnessTable` (group 2: solid on all four sides).
#[inline]
pub fn is_tile_solid_all(tile: u8) -> bool {
    match tile >> 6 {
        0 => tile >= 0x18,
        1 => tile >= 0x69,
        2 => tile >= 0x98,
        _ => tile >= 0xd5,
    }
}

/// Exact match to US NTSC SMB2's 10-entry `ClimbableTiles` table (`prg-0-1.asm`).
#[inline]
pub fn is_tile_climbable(tile: u8) -> bool {
    matches!(
        tile,
        0x07 | 0x17 | 0x80 | 0x81 | 0x94 | 0x95 | 0xc2 | 0xc3 | 0xc4 | 0xd4
    )
}

#[inline]
fn is_tile_door(tile: u8) -> bool {
    matches!(tile, 0x50 | 0x51 | 0x52 | 0x56 | 0x83)
}

#[inline]
fn is_tile_locked_door(tile: u8) -> bool {
    tile == 0x50
}

#[inline]
fn is_tile_enterable_jar(tile: u8, in_subspace: bool) -> bool {
    if in_subspace {
        tile == 0x74
    } else {
        matches!(tile, 0x6f | 0x73)
    }
}

#[inline]
fn is_tile_pullable_or_diggable(tile: u8) -> bool {
    matches!(tile, 0x43..=0x4c | 0x4e | 0x69..=0x6c | 0x93)
}

#[inline]
fn is_tile_hazard(tile: u8, world: u8) -> bool {
    tile == 0x1a || (matches!(world, 1 | 5) && matches!(tile, 0x8a | 0x8b))
}

/// Exact port of SMB2's decoded tilemap lookup (`sub_BANK0_924F` / `sub_BANK0_92AA` /
/// `sub_BANK0_92C1`), reading either `DecodedLevelData` (`prg_ram[0..0x960]`) or
/// `SubAreaTileLayout` (`ram[$0700..$07EF]`).
pub fn smb2_tile_at(ram: &[u8], prg_ram: &[u8], world_x: i32, world_y: i32) -> u8 {
    if world_x < 0 || world_y < 0 {
        return 0x40;
    }
    let page_y = world_y / 240;
    let row = (world_y % 240) / 16;
    let page_x = world_x / 256;
    let col = (world_x % 256) / 16;
    let off = (row as usize) * 16 + (col as usize);
    let in_sub = ram[ADDR_IN_SUBSPACE_OR_JAR] != 0;
    if in_sub {
        if page_y == 0 && (page_x == 0 || page_x == 10) {
            return ram[ADDR_SUB_AREA_TILE_LAYOUT + off];
        }
        return 0x40;
    }
    let is_horiz = ram[ADDR_IS_HORIZONTAL] != 0;
    if is_horiz {
        if page_y == 0 && (0..10).contains(&page_x) {
            let idx = (page_x as usize) * 0xf0 + off;
            return *prg_ram.get(idx).unwrap_or(&0x40);
        }
    } else if page_x == 0 && (0..10).contains(&page_y) {
        let idx = (page_y as usize) * 0xf0 + off;
        return *prg_ram.get(idx).unwrap_or(&0x40);
    }
    0x40
}

#[inline]
fn base_enemy_type(et: u8) -> u8 {
    // SMB2 sets bit 6 ($40) on boss-room copies (`Enemy_BossBirdo = $5C`, etc.).
    if et >= 0x5c && et <= 0x7f {
        et - 0x40
    } else {
        et
    }
}

#[inline]
fn is_boss_enemy(et: u8) -> bool {
    matches!(
        base_enemy_type(et),
        0x1c | 0x1d | 0x1f | 0x21 | 0x2a | 0x2b | 0x2c | 0x2d
    )
}

#[inline]
fn is_rideable_platform_enemy(et: u8) -> bool {
    matches!(base_enemy_type(et), 0x28 | 0x3b | 0x41)
}

#[inline]
fn is_collectible_or_grabbable_item(et: u8) -> bool {
    matches!(
        base_enemy_type(et),
        0x00 | 0x1e
            | 0x22
            | 0x32..=0x3a
            | 0x3d..=0x40
            | 0x45
            | 0x46
    )
}

#[inline]
fn is_hawkmouth_enemy(et: u8) -> bool {
    matches!(et, 0x42 | 0x43)
}

#[inline]
fn is_non_entity_spawner(et: u8) -> bool {
    matches!(base_enemy_type(et), 0x15 | 0x16 | 0x47 | 0x48 | 0x49 | 0x4a)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AreaExit {
    world_x: i32,
    world_y: i32,
    locked: bool,
    is_end_door: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BossEncounterProgress {
    area: u8,
    boss_type: u8,
    peak_hp: u32,
    prev_hp: Option<u32>,
    hp_progress_px: u32,
    beaten_bonus_px: u32,
}

pub struct Smb2Adapter {
    pattern: NesSmb2CoursePattern,
    target_character: u8,
    initial_lives: u8,
    prev_level: u8,
    prev_area: u8,
    prev_in_subspace: u8,
    /// Durable baseline of `sum(CharacterLevelsCompleted[0..4])` (`$062D..$0630`) so
    /// stage clears are never missed when transient `GameMode == 3` clears within 1 frame.
    last_total_clears: u32,
    /// Bitmask of main areas (`0..=9`, `InSubspaceOrJar == 0`) visited in the current level.
    visited_main_areas_mask: u16,
    /// Scanned exits/doors/vines in the current decompressed area.
    area_exits: Vec<AreaExit>,
    area_primary_exit: Option<(i32, i32)>,
    area_entry_world: (i32, i32),
    area_entry_dist: u32,
    /// Cumulative progress earned across all completed prior levels (strictly continuous).
    completed_levels_progress_px: u32,
    /// Per-area high-water mark (`0..16`) so revisiting an area can never farm travel progress.
    area_best_progress_px: [u32; 16],
    /// Independent per-encounter boss HP & defeat credit keyed by `(area, base_boss_type)`.
    boss_encounters: Vec<BossEncounterProgress>,
    /// Independent crystal / hawkmouth open progress within the current level.
    crystal_progress_px: u32,
    /// Stage-clear bonus earned upon genuine `EndOfLevel` completion.
    stage_clear_bonus_px: u32,
    key_bonus_awarded: bool,
    unlock_bonus_awarded: bool,
    /// Monotonic max progress within the current level.
    stage_max_progress_px: u32,
    /// Monotonic max progress across the entire episode.
    max_progress_px: u32,
    /// Stall anchor tracked relative to the current level (`stage_max_progress_px`).
    stall_anchor_px: u32,
    active_stall_ticks: u64,
    stages_cleared: u8,
    /// Set after a genuine stage clear on a multi-stage tier while advancing through
    /// Bonus Chance -> Character Select -> Title Card onto the next stage.
    pending_new_level_start: bool,
    /// Level index that was just cleared (used to recognize arrival in the next stage).
    cleared_level_index: Option<u8>,
    cleared: bool,
    warped: bool,
}

impl Smb2Adapter {
    pub fn new(pattern: NesSmb2CoursePattern) -> Self {
        Self {
            pattern,
            target_character: 0,
            initial_lives: 3,
            prev_level: 0,
            prev_area: 0,
            prev_in_subspace: 0,
            last_total_clears: 0,
            visited_main_areas_mask: 0,
            area_exits: Vec::new(),
            area_primary_exit: None,
            area_entry_world: (0, 0),
            area_entry_dist: 0,
            completed_levels_progress_px: 0,
            area_best_progress_px: [0; 16],
            boss_encounters: Vec::new(),
            crystal_progress_px: 0,
            stage_clear_bonus_px: 0,
            key_bonus_awarded: false,
            unlock_bonus_awarded: false,
            stage_max_progress_px: 0,
            max_progress_px: 0,
            stall_anchor_px: 0,
            active_stall_ticks: 0,
            stages_cleared: 0,
            pending_new_level_start: false,
            cleared_level_index: None,
            cleared: false,
            warped: false,
        }
    }

    pub const fn controls_to_nes_buttons(controls: Smb2Controls) -> ControllerButtons {
        let mut bits = 0_u8;
        if controls.move_x_milli > 250 {
            bits |= ControllerButtons::RIGHT.bits();
        } else if controls.move_x_milli < -250 {
            bits |= ControllerButtons::LEFT.bits();
        }
        if controls.move_y_milli > 250 {
            bits |= ControllerButtons::UP.bits();
        } else if controls.move_y_milli < -250 {
            bits |= ControllerButtons::DOWN.bits();
        }
        if controls.jump {
            bits |= ControllerButtons::A.bits();
        }
        if controls.action {
            bits |= ControllerButtons::B.bits();
        }
        ControllerButtons::from_bits(bits)
    }

    /// True while SMB2 is in an active game session (not title screen or ending).
    pub fn is_ram_in_game_session(ram: &[u8]) -> bool {
        ram[ADDR_GAME_MILESTONE] == 1 && ram[ADDR_GAME_MODE] != GAME_MODE_GAME_OVER
    }

    /// True while the player has active gameplay control (not title card, bonus chance,
    /// character select, area transition, death animation, rocket, or Hawkmouth swallow).
    pub fn is_ram_gameplay_active(ram: &[u8]) -> bool {
        ram[ADDR_GAME_MILESTONE] == 1
            && ram[ADDR_GAME_MODE] == GAME_MODE_IN_GAME
            && ram[ADDR_STACK100] == STACK100_GAMEPLAY
            && ram[ADDR_AREA_INITIALIZED] != 0
            && ram[ADDR_DO_AREA_TRANSITION] == 0
            && ram[ADDR_PLAYER_LOCK] == 0
            && ram[ADDR_PLAYER_IN_ROCKET] == 0
            && ram[ADDR_HAWKMOUTH_CLOSING] == 0
            && matches!(ram[ADDR_PLAYER_STATE], 0..=2)
    }

    /// True while the player is supported on ground, enemy, or platform (not airborne
    /// and not climbing a vine/ladder).
    #[inline]
    pub fn is_ram_grounded(ram: &[u8]) -> bool {
        ram[ADDR_PLAYER_IN_AIR] == 0 && ram[ADDR_PLAYER_STATE] != PLAYER_STATE_CLIMBING
    }

    pub fn is_ram_dying(ram: &[u8]) -> bool {
        ram[ADDR_PLAYER_STATE] == PLAYER_STATE_DYING || ram[ADDR_GAME_MODE] == GAME_MODE_GAME_OVER
    }

    pub fn ram_lives(ram: &[u8]) -> u8 {
        ram[ADDR_EXTRA_LIVES]
    }

    #[inline]
    fn player_world_xy(ram: &[u8]) -> (i32, i32) {
        let wx = (i32::from(ram[ADDR_PLAYER_X_HI]) << 8) | i32::from(ram[ADDR_PLAYER_X_LO]);
        let wy = (i32::from(ram[ADDR_PLAYER_Y_HI] as i8) << 8) | i32::from(ram[ADDR_PLAYER_Y_LO]);
        (wx, wy)
    }

    #[inline]
    fn camera_world_xy(ram: &[u8]) -> (i32, i32) {
        let cx = (i32::from(ram[ADDR_CAM_X_HI]) << 8) | i32::from(ram[ADDR_CAM_X_LO]);
        let cy = (i32::from(ram[ADDR_CAM_Y_HI] as i8) << 8) | i32::from(ram[ADDR_CAM_Y_LO]);
        (cx, cy)
    }

    #[inline]
    fn player_screen_origin_and_vel(ram: &[u8]) -> (Vec2, Vec2) {
        let sx = f32::from(ram[ADDR_PLAYER_SCREEN_X]) + 8.0;
        let sy_top = f32::from(ram[ADDR_PLAYER_SCREEN_Y_HI] as i8) * 256.0
            + f32::from(ram[ADDR_PLAYER_SCREEN_Y_LO]);
        let center_offset = if ram[ADDR_PLAYER_DUCKING] != 0 {
            23.0
        } else {
            19.0
        };
        let sy = (sy_top + center_offset).clamp(-32.0, 272.0);
        let vx = vel_px_s(ram[ADDR_PLAYER_VX]);
        let vy = -vel_px_s(ram[ADDR_PLAYER_VY]);
        (Vec2::new(sx, screen_to_world_y(sy)), Vec2::new(vx, vy))
    }

    #[inline]
    fn is_holding_key(ram: &[u8]) -> bool {
        if ram[ADDR_HOLDING_ITEM] == 0 {
            return false;
        }
        let idx = usize::from(ram[ADDR_CARRIED_OBJ_INDEX]);
        idx < OBJECT_SLOTS && base_enemy_type(ram[ADDR_OBJECT_TYPE + idx]) == 0x3d
    }

    /// Scans the decompressed area tilemap (`prg_ram[0..pages*240]` or `ram[$0700..$07EF]`)
    /// to locate doors, pointer jars, and vertical vine exits so the Polar goal and
    /// directional progress follow the real level geometry in every SMB2 area.
    fn scan_current_area(&mut self, ram: &[u8], prg_ram: &[u8]) {
        self.area_exits.clear();
        let entry = Self::player_world_xy(ram);
        self.area_entry_world = entry;

        let in_sub = ram[ADDR_IN_SUBSPACE_OR_JAR] != 0;
        let is_horiz = ram[ADDR_IS_HORIZONTAL] != 0;
        let pages = if in_sub {
            1_usize
        } else {
            (usize::from(ram[ADDR_CURRENT_LEVEL_PAGES]) + 1).min(10)
        };

        let mut top_vine: Option<(i32, i32)> = None;
        for page in 0..pages {
            for row in 0..15_usize {
                for col in 0..16_usize {
                    let tile = if in_sub {
                        ram[ADDR_SUB_AREA_TILE_LAYOUT + row * 16 + col]
                    } else {
                        *prg_ram.get(page * 0xf0 + row * 16 + col).unwrap_or(&0x40)
                    };
                    let wx = if is_horiz && !in_sub {
                        (page as i32) * 256 + (col as i32) * 16 + 8
                    } else {
                        (col as i32) * 16 + 8
                    };
                    let wy = if is_horiz || in_sub {
                        (row as i32) * 16 + 8
                    } else {
                        (page as i32) * 240 + (row as i32) * 16 + 8
                    };
                    if is_tile_door(tile) {
                        self.area_exits.push(AreaExit {
                            world_x: wx,
                            world_y: wy,
                            locked: is_tile_locked_door(tile),
                            is_end_door: tile == 0x56,
                        });
                    } else if !in_sub && tile == 0x6f {
                        // Pointer jar (`$6F`) leads to another area.
                        self.area_exits.push(AreaExit {
                            world_x: wx,
                            world_y: wy,
                            locked: false,
                            is_end_door: false,
                        });
                    } else if !is_horiz
                        && !in_sub
                        && page == 0
                        && row <= 1
                        && is_tile_climbable(tile)
                    {
                        top_vine = Some((wx, wy));
                    }
                }
            }
        }

        // Choose the primary exit target for this area, preferring doors/exits
        // meaningfully separated from the player's entry tile (so we don't point
        // back at the door we just walked out of!).
        let primary = if let Some(end_door) = self.area_exits.iter().find(|e| e.is_end_door) {
            Some((end_door.world_x, end_door.world_y))
        } else if !is_horiz && !in_sub {
            // Vertical area: prefer a door far from entry, or top vine exit if climbing upward.
            let far_door = self
                .area_exits
                .iter()
                .filter(|e| (e.world_y - entry.1).abs() >= 48 || (e.world_x - entry.0).abs() >= 48)
                .max_by_key(|e| (e.world_y - entry.1).abs() + (e.world_x - entry.0).abs())
                .map(|e| (e.world_x, e.world_y));
            if let Some(door) = far_door {
                if let Some(vine) = top_vine
                    && entry.1 > 160
                    && door.1 > entry.1 - 64
                {
                    Some(vine)
                } else {
                    Some(door)
                }
            } else if let Some(vine) = top_vine {
                Some(vine)
            } else if entry.1 > ((pages as i32) * 240) / 2 {
                Some((128, 16))
            } else {
                Some((128, (pages as i32) * 240 - 32))
            }
        } else if !in_sub {
            // Horizontal area: prefer the furthest rightward exit (or far door if moving left).
            let far_right = self
                .area_exits
                .iter()
                .filter(|e| e.world_x > entry.0 + 48)
                .max_by_key(|e| e.world_x)
                .map(|e| (e.world_x, e.world_y));
            if let Some(target) = far_right {
                Some(target)
            } else {
                let far_any = self
                    .area_exits
                    .iter()
                    .filter(|e| (e.world_x - entry.0).abs() >= 48)
                    .max_by_key(|e| (e.world_x - entry.0).abs())
                    .map(|e| (e.world_x, e.world_y));
                far_any.or_else(|| Some(((pages as i32) * 256 - 48, 160)))
            }
        } else {
            // Subspace or generic jar: exit back out.
            Some((entry.0, 16))
        };

        self.area_primary_exit = primary;
        self.area_entry_dist = primary.map_or(0, |(gx, gy)| {
            (gx - entry.0).unsigned_abs() + (gy - entry.1).unsigned_abs()
        });
    }

    #[inline]
    fn total_character_clears(ram: &[u8]) -> u32 {
        (0..4)
            .map(|i| u32::from(ram[ADDR_CHAR_LEVELS_COMPLETED + i]))
            .sum()
    }

    /// Returns `(base_boss_type, remaining_hits)` for the active boss encounter in RAM.
    ///
    /// Boss HP conventions in US NTSC SMB2:
    /// - Fryguy split phase (`0x2b`): 4 mini-flames share `$04F8` (`FryguySplitFlames`,
    ///   initialized to `3`, decremented per extinguished flame, `BossBeaten` on underflow),
    ///   so remaining hits is `FryguySplitFlames + 1` (counted once, never per sprite).
    /// - Wart (`0x2c`): `EnemyHP` is initialized to `6` and triggers death when `EnemyHP == 0`.
    /// - All other bosses (Birdo `0x1c`, Mouser `0x1d`, Tryclyde `0x1f`, Clawgrip `0x21`,
    ///   Fryguy main `0x2a`, HawkmouthBoss `0x2d`): `EnemyHP` triggers knockout on underflow,
    ///   so remaining hits is `EnemyHP + 1`.
    fn active_boss_encounter(ram: &[u8]) -> Option<(u8, u32)> {
        let mut fryguy_split_alive = false;
        let mut main_boss: Option<(u8, u32)> = None;
        for slot in 0..OBJECT_SLOTS {
            if ram[ADDR_ENEMY_STATE + slot] != ENEMY_STATE_ALIVE {
                continue;
            }
            let et = ram[ADDR_OBJECT_TYPE + slot];
            if !is_boss_enemy(et) {
                continue;
            }
            let base = base_enemy_type(et);
            if base == 0x2b {
                fryguy_split_alive = true;
            } else if main_boss.is_none() {
                let hits = if base == 0x2c {
                    u32::from(ram[ADDR_ENEMY_HP + slot])
                } else {
                    u32::from(ram[ADDR_ENEMY_HP + slot]) + 1
                };
                main_boss = Some((base, hits));
            }
        }
        if fryguy_split_alive {
            let raw = ram[ADDR_FRYGUY_SPLIT_FLAMES];
            let remaining = if raw < 0x80 { u32::from(raw) + 1 } else { 0 };
            return Some((0x2b, remaining));
        }
        main_boss
    }

    fn reset_level_state(&mut self, ram: &[u8], prg_ram: &[u8]) {
        let area = ram[ADDR_CURRENT_LEVEL_AREA];
        let in_sub = ram[ADDR_IN_SUBSPACE_OR_JAR];
        self.prev_level = ram[ADDR_CURRENT_LEVEL];
        self.prev_area = area;
        self.prev_in_subspace = in_sub;
        self.visited_main_areas_mask = if in_sub == 0 && area < 16 {
            1_u16 << area
        } else {
            0
        };
        self.area_best_progress_px = [0; 16];
        self.boss_encounters.clear();
        self.crystal_progress_px = 0;
        self.stage_clear_bonus_px = 0;
        self.key_bonus_awarded = false;
        self.unlock_bonus_awarded = false;
        self.stage_max_progress_px = 0;
        self.stall_anchor_px = 0;
        self.active_stall_ticks = 0;
        self.scan_current_area(ram, prg_ram);
    }

    pub fn reset_from_ram(&mut self, ram: &[u8], prg_ram: &[u8]) {
        self.target_character = ram[ADDR_CURRENT_CHARACTER] & 0x03;
        self.initial_lives = ram[ADDR_EXTRA_LIVES];
        self.last_total_clears = Self::total_character_clears(ram);
        self.completed_levels_progress_px = 0;
        self.max_progress_px = 0;
        self.stages_cleared = 0;
        self.pending_new_level_start = false;
        self.cleared_level_index = None;
        self.cleared = false;
        self.warped = false;
        self.reset_level_state(ram, prg_ram);
    }

    /// Refreshes the scanned area exits and entry anchor during live scenario play
    /// whenever SMB2 transitions between rooms, areas, Subspace, or levels.
    pub fn sync_live_area_from_ram(&mut self, ram: &[u8], prg_ram: &[u8]) {
        if !Self::is_ram_gameplay_active(ram) {
            return;
        }
        let level = ram[ADDR_CURRENT_LEVEL];
        let area = ram[ADDR_CURRENT_LEVEL_AREA];
        let in_sub = ram[ADDR_IN_SUBSPACE_OR_JAR];
        if level != self.prev_level || area != self.prev_area || in_sub != self.prev_in_subspace {
            self.prev_level = level;
            self.prev_area = area;
            self.prev_in_subspace = in_sub;
            self.scan_current_area(ram, prg_ram);
        }
    }

    /// Computes the dynamic screen-space objective vector shared between polar
    /// observations (`encode_ram_into`) and analysis telemetry (`tick_sample`).
    fn compute_dynamic_goal(
        &self,
        ram: &[u8],
        origin: Vec2,
        player_wx: i32,
        player_wy: i32,
        hawkmouth_pos: Option<Vec2>,
        crystal_pos: Option<Vec2>,
        boss_pos: Option<Vec2>,
        key_pos: Option<Vec2>,
    ) -> Vec2 {
        let is_horiz = ram[ADDR_IS_HORIZONTAL] != 0;
        let has_key = Self::is_holding_key(ram);
        let hawkmouth_open = ram[ADDR_CRYSTAL_HAWKMOUTH_OPEN] > 0;
        if hawkmouth_open && let Some(p) = hawkmouth_pos {
            p
        } else if let Some(p) = crystal_pos {
            p
        } else if let Some(p) = boss_pos {
            p
        } else if let Some(p) = key_pos {
            p
        } else if has_key && let Some(locked) = self.area_exits.iter().find(|e| e.locked) {
            let dx = (locked.world_x - player_wx).clamp(-180, 180) as f32;
            let dy = (locked.world_y - player_wy).clamp(-160, 160) as f32;
            Vec2::new(origin.x + dx, origin.y - dy)
        } else if let Some((gx, gy)) = self.area_primary_exit {
            let dx = (gx - player_wx).clamp(-180, 180) as f32;
            let dy = (gy - player_wy).clamp(-160, 160) as f32;
            Vec2::new(origin.x + dx, origin.y - dy)
        } else if is_horiz {
            Vec2::new(origin.x + 180.0, origin.y)
        } else {
            Vec2::new(origin.x, origin.y + 160.0)
        }
    }

    fn scan_dynamic_goal_from_ram(&self, ram: &[u8], origin: Vec2) -> Vec2 {
        let (cam_x, cam_y) = Self::camera_world_xy(ram);
        let (player_wx, player_wy) = Self::player_world_xy(ram);
        let has_key = Self::is_holding_key(ram);
        let key_used = ram[ADDR_KEY_USED] != 0;
        let carried_idx = usize::from(ram[ADDR_CARRIED_OBJ_INDEX]);
        let mut hawkmouth_pos: Option<Vec2> = None;
        let mut crystal_pos: Option<Vec2> = None;
        let mut boss_pos: Option<Vec2> = None;
        let mut key_pos: Option<Vec2> = None;
        for slot in 0..OBJECT_SLOTS {
            if ram[ADDR_ENEMY_STATE + slot] != ENEMY_STATE_ALIVE {
                continue;
            }
            if ram[ADDR_HOLDING_ITEM] != 0 && slot == carried_idx {
                continue;
            }
            let et = ram[ADDR_OBJECT_TYPE + slot];
            if is_non_entity_spawner(et) {
                continue;
            }
            let ox = (i32::from(ram[ADDR_OBJECT_X_HI + slot]) << 8)
                | i32::from(ram[ADDR_OBJECT_X_LO + slot]);
            let oy = (i32::from(ram[ADDR_OBJECT_Y_HI + slot] as i8) << 8)
                | i32::from(ram[ADDR_OBJECT_Y_LO + slot]);
            let osx = (ox - cam_x) as f32 + 8.0;
            let osy = (oy - cam_y) as f32 + 8.0;
            if !(-32.0..=288.0).contains(&osx) || !(-32.0..=272.0).contains(&osy) {
                continue;
            }
            let pos = Vec2::new(osx, screen_to_world_y(osy));
            let base_et = base_enemy_type(et);
            if is_hawkmouth_enemy(et) {
                hawkmouth_pos = Some(pos);
            } else if base_et == 0x44 {
                crystal_pos = Some(pos);
            } else if is_boss_enemy(et) {
                boss_pos = Some(pos);
            } else if base_et == 0x3d && !has_key && !key_used {
                key_pos = Some(pos);
            }
        }
        self.compute_dynamic_goal(
            ram,
            origin,
            player_wx,
            player_wy,
            hawkmouth_pos,
            crystal_pos,
            boss_pos,
            key_pos,
        )
    }

    /// Encodes a live SMB2 RAM + PRG-RAM snapshot into `CreatureObservation` (`smb2_polar_v1`).
    pub fn encode_ram_into(
        &self,
        ram: &[u8],
        prg_ram: &[u8],
        tick: u64,
        prev_controls: Smb2Controls,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let (origin, velocity) = Self::player_screen_origin_and_vel(ram);
        let (cam_x, cam_y) = Self::camera_world_xy(ram);
        let (player_wx, player_wy) = Self::player_world_xy(ram);
        let world = ram[ADDR_CURRENT_WORLD];
        let is_horiz = ram[ADDR_IS_HORIZONTAL] != 0;
        let in_sub_val = ram[ADDR_IN_SUBSPACE_OR_JAR];
        let in_sub = in_sub_val != 0;
        let has_key = Self::is_holding_key(ram);
        let key_used = ram[ADDR_KEY_USED] != 0;
        let hawkmouth_open = ram[ADDR_CRYSTAL_HAWKMOUTH_OPEN] > 0;
        let boss_beaten = ram[ADDR_BOSS_BEATEN] != 0;

        // Build exact camera-aligned 17x16 TileGrid covering visible screen [0..256) x [0..240)
        // using visible-interval overlap across all 16 sub-tile scroll phases.
        let phase_x = cam_x.rem_euclid(16);
        let phase_y = cam_y.rem_euclid(16);
        let grid_top_screen_y = -phase_y;
        let grid_bottom_screen_y = grid_top_screen_y + (SMB2_GRID_ROWS as i32) * 16;
        let mut solid_rows = [0_u32; MAX_TILE_GRID_ROWS];

        let mut tile_objects: Vec<(f32, NesObject)> = Vec::with_capacity(32);

        for r_top in 0..SMB2_GRID_ROWS {
            let row_top = grid_top_screen_y + (r_top as i32) * 16;
            let row_bottom = row_top + 16;
            let vis_top = row_top.max(0);
            let vis_bottom = row_bottom.min(240);
            if vis_top >= vis_bottom {
                continue;
            }
            let sample_sy = (vis_top + vis_bottom - 1) / 2;
            let grid_r = SMB2_GRID_ROWS - 1 - r_top;
            let mut mask = 0_u32;
            for c in 0..SMB2_GRID_COLS {
                let col_left = -phase_x + (c as i32) * 16;
                let col_right = col_left + 16;
                let vis_left = col_left.max(0);
                let vis_right = col_right.min(256);
                if vis_left >= vis_right {
                    continue;
                }
                let sample_sx = (vis_left + vis_right - 1) / 2;
                let wx = cam_x + sample_sx;
                let wy = cam_y + sample_sy;
                let tile = smb2_tile_at(ram, prg_ram, wx, wy);
                if is_tile_solid_top(tile) {
                    mask |= 1_u32 << c;
                }

                // Project special interactive tiles into Polar object candidates.
                let cx = (col_left + 8) as f32;
                let cy = screen_to_world_y((row_top + 8) as f32);
                let pos = Vec2::new(cx, cy);
                let dist = (pos - origin).length();
                if is_tile_door(tile) {
                    let locked = is_tile_locked_door(tile) && !key_used;
                    tile_objects.push((
                        dist * 0.5, // prioritize doors
                        NesObject {
                            kind: ObjectKind::ClockExit,
                            position: pos,
                            velocity: Vec2::ZERO,
                            radius: 10.0,
                            hazard_radius: 0.0,
                            hazard_enabled: false,
                            active_frame: !locked || has_key,
                        },
                    ));
                } else if is_tile_hazard(tile, world) {
                    tile_objects.push((
                        dist * 0.7,
                        NesObject {
                            kind: ObjectKind::Sun,
                            position: pos,
                            velocity: Vec2::ZERO,
                            radius: 8.0,
                            hazard_radius: 8.0,
                            hazard_enabled: true,
                            active_frame: false,
                        },
                    ));
                } else if is_tile_enterable_jar(tile, in_sub) {
                    tile_objects.push((
                        dist * 0.85,
                        NesObject {
                            kind: ObjectKind::ClockEntrance,
                            position: pos,
                            velocity: Vec2::ZERO,
                            radius: 10.0,
                            hazard_radius: 0.0,
                            hazard_enabled: false,
                            active_frame: true,
                        },
                    ));
                } else if is_tile_climbable(tile) && (r_top % 2 == 0) {
                    tile_objects.push((
                        dist,
                        NesObject {
                            kind: ObjectKind::ClockEntrance,
                            position: pos,
                            velocity: Vec2::ZERO,
                            radius: 8.0,
                            hazard_radius: 0.0,
                            hazard_enabled: false,
                            active_frame: false,
                        },
                    ));
                } else if is_tile_pullable_or_diggable(tile) {
                    // For diggable sand ($93), only emit tiles near player so sand walls don't flood slots.
                    if tile != 0x93 || dist <= 56.0 {
                        tile_objects.push((
                            dist * 0.9,
                            NesObject {
                                kind: ObjectKind::Planet,
                                position: pos,
                                velocity: Vec2::ZERO,
                                radius: 8.0,
                                hazard_radius: 0.0,
                                hazard_enabled: false,
                                active_frame: true,
                            },
                        ));
                    }
                }
            }
            solid_rows[grid_r] = mask;
        }

        // Collect dynamic rideable platforms (`SolidBox`) and all active sprite objects (slots 0..9).
        let mut dyn_solids = [SolidBox {
            min_x: 0.0,
            min_y: 0.0,
            max_x: 0.0,
            max_y: 0.0,
            vx: 0.0,
            vy: 0.0,
        }; 12];
        let mut dyn_len = 0_usize;
        let mut objects = Vec::with_capacity(32);

        let mut boss_pos: Option<Vec2> = None;
        let mut crystal_pos: Option<Vec2> = None;
        let mut hawkmouth_pos: Option<Vec2> = None;
        let mut key_pos: Option<Vec2> = None;
        let mut boss_active = false;
        let carried_idx = usize::from(ram[ADDR_CARRIED_OBJ_INDEX]);

        for slot in 0..OBJECT_SLOTS {
            if ram[ADDR_ENEMY_STATE + slot] != ENEMY_STATE_ALIVE {
                continue;
            }
            if ram[ADDR_HOLDING_ITEM] != 0 && slot == carried_idx {
                continue;
            }
            let et = ram[ADDR_OBJECT_TYPE + slot];
            if is_non_entity_spawner(et) {
                continue;
            }
            let ox = (i32::from(ram[ADDR_OBJECT_X_HI + slot]) << 8)
                | i32::from(ram[ADDR_OBJECT_X_LO + slot]);
            let oy = (i32::from(ram[ADDR_OBJECT_Y_HI + slot] as i8) << 8)
                | i32::from(ram[ADDR_OBJECT_Y_LO + slot]);
            let osx = (ox - cam_x) as f32 + 8.0;
            let osy = (oy - cam_y) as f32 + 8.0;
            if !(-32.0..=288.0).contains(&osx) || !(-32.0..=272.0).contains(&osy) {
                continue;
            }
            let pos = Vec2::new(osx, screen_to_world_y(osy));
            let vx = vel_px_s(ram[ADDR_OBJECT_VX + slot]);
            let vy = -vel_px_s(ram[ADDR_OBJECT_VY + slot]);

            // Rideable moving platforms (Falling Logs, Flying Carpet, Whale Spout).
            if is_rideable_platform_enemy(et) && dyn_len < dyn_solids.len() {
                dyn_solids[dyn_len] = SolidBox {
                    min_x: pos.x - 16.0,
                    min_y: pos.y - 6.0,
                    max_x: pos.x + 16.0,
                    max_y: pos.y + 6.0,
                    vx,
                    vy,
                };
                dyn_len += 1;
                continue;
            }

            let base_et = base_enemy_type(et);
            if is_hawkmouth_enemy(et) {
                hawkmouth_pos = Some(pos);
                objects.push(NesObject {
                    kind: ObjectKind::ClockExit,
                    position: pos,
                    velocity: Vec2::ZERO,
                    radius: 16.0,
                    hazard_radius: 0.0,
                    hazard_enabled: false,
                    active_frame: hawkmouth_open,
                });
                continue;
            }
            if base_et == 0x44 {
                // Crystal Ball
                crystal_pos = Some(pos);
                objects.push(NesObject {
                    kind: ObjectKind::ClockExit,
                    position: pos,
                    velocity: Vec2::new(vx, vy),
                    radius: 10.0,
                    hazard_radius: 0.0,
                    hazard_enabled: false,
                    active_frame: true,
                });
                continue;
            }
            if base_et == 0x3c {
                // Subspace Door
                objects.push(NesObject {
                    kind: ObjectKind::ClockEntrance,
                    position: pos,
                    velocity: Vec2::ZERO,
                    radius: 12.0,
                    hazard_radius: 0.0,
                    hazard_enabled: false,
                    active_frame: true,
                });
                continue;
            }
            if is_boss_enemy(et) {
                boss_active = true;
                boss_pos = Some(pos);
                let flags = ram[ADDR_ENEMY_FLAGS_46E + slot];
                objects.push(NesObject {
                    kind: ObjectKind::ClockExit,
                    position: pos,
                    velocity: Vec2::new(vx, vy),
                    radius: 16.0,
                    hazard_radius: 14.0,
                    hazard_enabled: true,
                    active_frame: (flags & 0x01) == 0,
                });
                continue;
            }
            if is_collectible_or_grabbable_item(et) {
                if base_et == 0x3d && !has_key && !key_used {
                    key_pos = Some(pos);
                }
                objects.push(NesObject {
                    kind: ObjectKind::Planet,
                    position: pos,
                    velocity: Vec2::new(vx, vy),
                    radius: 9.0,
                    hazard_radius: 0.0,
                    hazard_enabled: false,
                    active_frame: true,
                });
                continue;
            }

            // Remaining live enemies: split by `SpriteFlags46E` (`bit 0` = top-damage hazard
            // like Porcupo/Sparks/Fireballs/Phanto/WartBubble -> `Sun`; `bit 0 == 0` = rideable
            // & potentially liftable enemy like Shyguy/Tweeter/Snifit/Pidgit/Albatoss -> `OtherSolid`).
            let flags = ram[ADDR_ENEMY_FLAGS_46E + slot];
            let top_damage = (flags & 0x01) != 0;
            let liftable = (flags & 0x02) == 0;
            if top_damage {
                objects.push(NesObject {
                    kind: ObjectKind::Sun,
                    position: pos,
                    velocity: Vec2::new(vx, vy),
                    radius: 8.0,
                    hazard_radius: 9.0,
                    hazard_enabled: true,
                    active_frame: false,
                });
            } else {
                objects.push(NesObject {
                    kind: ObjectKind::OtherSolid,
                    position: pos,
                    velocity: Vec2::new(vx, vy),
                    radius: 9.0,
                    hazard_radius: 8.0,
                    hazard_enabled: true,
                    active_frame: liftable,
                });
            }
        }

        // Pass all prioritized interactive tiles (hazards first, then weighted
        // distance) so `polar.rs` rasterizes every tile hazard and selects the
        // best 32 objects without pullable grass evicting hazards.
        tile_objects.sort_by(|(da, oa), (db, ob)| {
            (!oa.hazard_enabled)
                .cmp(&(!ob.hazard_enabled))
                .then_with(|| da.total_cmp(db))
        });
        for (_, obj) in tile_objects {
            objects.push(obj);
        }

        // Compute dynamic Polar goal in screen coordinates (shared with `tick_sample`).
        let goal = self.compute_dynamic_goal(
            ram,
            origin,
            player_wx,
            player_wy,
            hawkmouth_pos,
            crystal_pos,
            boss_pos,
            key_pos,
        );

        let grounded = Self::is_ram_grounded(ram);
        let is_climbing = ram[ADDR_PLAYER_STATE] == PLAYER_STATE_CLIMBING;
        let is_ducking = ram[ADDR_PLAYER_DUCKING] != 0;
        let holding_item = ram[ADDR_HOLDING_ITEM] != 0;
        let crouch_charge = (f32::from(ram[ADDR_CROUCH_JUMP_TIMER]) / 60.0).clamp(0.0, 1.0);
        let float_remaining = (f32::from(ram[ADDR_JUMP_FLOAT_TIMER]) / 90.0).clamp(0.0, 1.0);
        let in_quicksand = ram[ADDR_QUICKSAND_DEPTH] > 0;
        let max_hp = (f32::from(ram[ADDR_PLAYER_MAX_HEALTH]) + 2.0).clamp(2.0, 4.0);
        let raw_hp = ram[ADDR_PLAYER_HEALTH];
        let cur_hp = if raw_hp >= 0x80 {
            0.0
        } else {
            (f32::from(raw_hp >> 4) + 1.0).clamp(0.0, max_hp)
        };
        let health_fraction = (cur_hp / max_hp).clamp(0.0, 1.0);

        // Live character physics traits from `$054C..$055C` plus facing direction (`$009D`:
        // 1 = right, 0 = left) so the brain knows which character it controls and throw aim.
        let run_speed_px_s = (vel_px_s(ram[ADDR_RUN_SPEED_RIGHT])).clamp(60.0, 150.0);
        let jump_raw = f32::from((ram[ADDR_JUMP_HEIGHT_STANDING] as i8).unsigned_abs());
        let jump_height_px = (jump_raw * 1.15).clamp(48.0, 112.0);
        let char_float_ability = (f32::from(ram[ADDR_JUMP_FLOAT_LENGTH]) / 90.0).clamp(0.0, 1.0);
        let facing_x = if ram[ADDR_PLAYER_DIR] != 0 { 1.0 } else { -1.0 };

        let max_ticks = self.pattern.visit_ticks();
        let remaining_seconds = max_ticks.saturating_sub(tick) as f32 / 60.0;

        let state = NesSelfState {
            origin,
            velocity,
            goal,
            goal_velocity: Vec2::ZERO,
            gravity: Vec2::new(0.0, -540.0),
            remaining_seconds,
            health_fraction,
            grounded,
            energy_fraction: if char_float_ability > 0.0 && !grounded {
                float_remaining
            } else {
                crouch_charge
            },
            body_length: SMB2_BODY_LENGTH_PX,
            sensor_range: NES_SENSOR_RANGE_PX,
            width: 14.0,
            height: if is_ducking { 18.0 } else { 30.0 },
            top_speed: run_speed_px_s,
            jump_height: jump_height_px,
            can_run: true,
            can_dive: true,
            prev_controls: CreatureControls::default(),
        };

        let tile_grid = TileGrid {
            origin_x: -(phase_x as f32),
            origin_y: screen_to_world_y(grid_bottom_screen_y as f32),
            tile_size: SMB2_TILE_PX,
            cols: SMB2_GRID_COLS,
            rows: SMB2_GRID_ROWS,
            solid_rows,
        };
        encode_tile_grid_with_boxes_observation(
            &state,
            &tile_grid,
            &dyn_solids[..dyn_len],
            &objects,
            out,
        )?;

        // Populate `self_goal[27..31]` in exact `SMB2_SLOTS` order (`move_x`, `move_y`, `jump`, `action`).
        out.self_goal[27] = (f32::from(prev_controls.move_x_milli) / 1000.0).clamp(-1.0, 1.0);
        out.self_goal[28] = (f32::from(prev_controls.move_y_milli) / 1000.0).clamp(-1.0, 1.0);
        out.self_goal[29] = if prev_controls.jump { 1.0 } else { 0.0 };
        out.self_goal[30] = if prev_controls.action { 1.0 } else { 0.0 };

        debug_assert_eq!(SMB2_EXTRA_FEATURES.len(), 14);
        out.smb2_extras = [
            if holding_item { 1.0 } else { 0.0 },
            crouch_charge,
            float_remaining,
            if is_climbing { 1.0 } else { 0.0 },
            if is_ducking { 1.0 } else { 0.0 },
            if in_quicksand { 1.0 } else { 0.0 },
            if is_horiz { 1.0 } else { 0.0 },
            if in_sub { 1.0 } else { 0.0 },
            if has_key || key_used { 1.0 } else { 0.0 },
            if boss_active { 1.0 } else { 0.0 },
            if boss_beaten { 1.0 } else { 0.0 },
            if hawkmouth_open { 1.0 } else { 0.0 },
            char_float_ability,
            facing_x,
        ];
        Ok(())
    }

    fn current_stage_progress_px(&self) -> u32 {
        let area_travel: u32 = self.area_best_progress_px.iter().copied().sum();
        let distinct_area_bonuses = self
            .visited_main_areas_mask
            .count_ones()
            .saturating_sub(1)
            .saturating_mul(SMB2_AREA_BONUS_PX);
        let key_bonuses = u32::from(self.key_bonus_awarded) * SMB2_KEY_BONUS_PX
            + u32::from(self.unlock_bonus_awarded) * SMB2_UNLOCK_BONUS_PX;
        let boss_total: u32 = self
            .boss_encounters
            .iter()
            .map(|e| e.hp_progress_px.saturating_add(e.beaten_bonus_px))
            .sum();
        area_travel
            .saturating_add(distinct_area_bonuses)
            .saturating_add(key_bonuses)
            .saturating_add(boss_total)
            .saturating_add(self.crystal_progress_px)
            .saturating_add(self.stage_clear_bonus_px)
    }

    pub fn update_from_ram(&mut self, ram: &[u8], prg_ram: &[u8], tick: u64) -> DuckProgress {
        let level = ram[ADDR_CURRENT_LEVEL];
        let area = ram[ADDR_CURRENT_LEVEL_AREA];
        let in_sub = ram[ADDR_IN_SUBSPACE_OR_JAR];
        let game_mode = ram[ADDR_GAME_MODE];
        let milestone = ram[ADDR_GAME_MILESTONE];
        let gameplay_active = Self::is_ram_gameplay_active(ram);

        // Disallow Warp Jars via both the persistent 16-frame jar-descent state
        // (`PlayerState == 4 && InJarType == 0`) and `GameMode == 4`, plus any
        // unexpected level jump without verified `CharacterLevelsCompleted` clear evidence.
        if game_mode == GAME_MODE_WARP
            || (ram[ADDR_PLAYER_STATE] == PLAYER_STATE_GOING_DOWN_JAR && ram[ADDR_IN_JAR_TYPE] == 0)
        {
            self.warped = true;
        }

        // Durable stage-clear detection:
        // `EndOfLevel` (`prg-e-f.asm`) increments `CharacterLevelsCompleted[CurrentCharacter]`
        // (`$062D..$0630`) BEFORE entering `EndOfRegularLevel` (Bonus Chance) or `EndingSceneRoutine`
        // (7-2), whereas transient `GameMode == 3` is consumed inside the same emulated frame.
        // X-3 Birdo Hawkmouths run `DoAreaTransition` into the World Boss room and NEVER
        // increment `$062D..$0630`.
        let total_clears = Self::total_character_clears(ram);
        let clear_counter_advanced = total_clears > self.last_total_clears;
        let ending_reached_7_2 = milestone >= 2 && self.prev_level == 19;
        if !self.warped
            && !self.pending_new_level_start
            && (clear_counter_advanced || ending_reached_7_2)
        {
            if clear_counter_advanced {
                self.last_total_clears = total_clears;
            }
            self.stage_clear_bonus_px = SMB2_STAGE_CLEAR_BONUS_PX;
            let final_stage = self.current_stage_progress_px();
            if final_stage > self.stage_max_progress_px {
                self.stage_max_progress_px = final_stage;
            }
            self.completed_levels_progress_px = self
                .completed_levels_progress_px
                .saturating_add(self.stage_max_progress_px);
            self.max_progress_px = self.max_progress_px.max(self.completed_levels_progress_px);
            self.stages_cleared = self.stages_cleared.saturating_add(1);
            if self.stages_cleared >= self.pattern.stages_to_clear() {
                self.cleared = true;
            } else {
                self.pending_new_level_start = true;
                self.cleared_level_index = Some(self.prev_level);
            }
        }

        // Reject unexpected level jumps that were not preceded by a verified stage clear
        // (e.g. Warp Jar skip to another world whose transient mode cleared mid-frame).
        if !self.warped && !self.cleared && milestone == 1 && level < 20 && level != self.prev_level
        {
            if self.pending_new_level_start {
                self.prev_level = level;
            } else {
                self.warped = true;
            }
        }

        // Complete transition onto the next level once active gameplay resumes on the new stage.
        if self.pending_new_level_start
            && !self.warped
            && !self.cleared
            && gameplay_active
            && Some(level) != self.cleared_level_index
        {
            self.reset_level_state(ram, prg_ram);
            self.pending_new_level_start = false;
            self.cleared_level_index = None;
        }

        // Handle area or Subspace/Jar changes within the current level.
        let mut verified_milestone_event = false;
        if !self.pending_new_level_start
            && !self.warped
            && !self.cleared
            && gameplay_active
            && (area != self.prev_area || in_sub != self.prev_in_subspace)
        {
            let entering_main = in_sub == 0;
            let is_new_main_area =
                entering_main && area < 16 && (self.visited_main_areas_mask & (1_u16 << area)) == 0;
            if is_new_main_area {
                self.visited_main_areas_mask |= 1_u16 << area;
                verified_milestone_event = true;
            }
            self.prev_area = area;
            self.prev_in_subspace = in_sub;
            self.scan_current_area(ram, prg_ram);
        }

        if gameplay_active && !self.pending_new_level_start && !self.cleared && !self.warped {
            // Track monotonic per-area progress within main areas (ignore Subspace/Common Jar
            // detours for main-area score, while still advancing the stall counter inside jars).
            if in_sub == 0 && usize::from(area) < self.area_best_progress_px.len() {
                let (wx, wy) = Self::player_world_xy(ram);
                let area_px = if let Some((gx, gy)) = self.area_primary_exit {
                    let cur_dist = (gx - wx).unsigned_abs() + (gy - wy).unsigned_abs();
                    self.area_entry_dist.saturating_sub(cur_dist)
                } else if ram[ADDR_IS_HORIZONTAL] != 0 {
                    wx.saturating_sub(self.area_entry_world.0).max(0) as u32
                } else {
                    (wy - self.area_entry_world.1).unsigned_abs()
                };
                let slot = &mut self.area_best_progress_px[usize::from(area)];
                if area_px > *slot {
                    *slot = area_px;
                }
            }

            // Key pickup & locked door unlock milestones (one-time per level).
            if !self.key_bonus_awarded && Self::is_holding_key(ram) {
                self.key_bonus_awarded = true;
                verified_milestone_event = true;
            }
            if !self.unlock_bonus_awarded && ram[ADDR_KEY_USED] != 0 {
                self.unlock_bonus_awarded = true;
                verified_milestone_event = true;
            }

            // Per-encounter boss HP & defeat tracking keyed by `(area, boss_type)` so
            // X-3 Birdo + Crystal never suppress World Boss damage credit, and Fryguy's
            // main (`0x2a`) and split (`0x2b`) phases score cleanly without double-counting.
            let active_boss = if in_sub == 0 {
                Self::active_boss_encounter(ram)
            } else {
                None
            };
            if let Some((boss_type, hits_left)) = active_boss {
                let idx = if let Some(i) = self
                    .boss_encounters
                    .iter()
                    .position(|e| e.area == area && e.boss_type == boss_type)
                {
                    i
                } else {
                    self.boss_encounters.push(BossEncounterProgress {
                        area,
                        boss_type,
                        peak_hp: hits_left,
                        prev_hp: Some(hits_left),
                        hp_progress_px: 0,
                        beaten_bonus_px: 0,
                    });
                    self.boss_encounters.len() - 1
                };
                let enc = &mut self.boss_encounters[idx];
                if hits_left > enc.peak_hp {
                    enc.peak_hp = hits_left;
                }
                if let Some(prev) = enc.prev_hp
                    && hits_left < prev
                {
                    verified_milestone_event = true;
                }
                enc.prev_hp = Some(hits_left);
                if enc.peak_hp > 0 {
                    let dealt = enc.peak_hp.saturating_sub(hits_left);
                    let hp_px = (dealt.saturating_mul(SMB2_BOSS_HP_BUDGET_PX)) / enc.peak_hp;
                    if hp_px > enc.hp_progress_px {
                        enc.hp_progress_px = hp_px;
                    }
                }
                if hits_left == 0 && enc.beaten_bonus_px < SMB2_BOSS_BEATEN_PX {
                    enc.hp_progress_px = SMB2_BOSS_HP_BUDGET_PX;
                    enc.beaten_bonus_px = SMB2_BOSS_BEATEN_PX;
                    verified_milestone_event = true;
                }
            }

            // Credit completed prior boss encounters in this area (e.g. boss defeated
            // and `BossBeaten` set, or Fryguy `0x2a` finished splitting into `0x2b`).
            let boss_beaten_flag = ram[ADDR_BOSS_BEATEN] != 0;
            for enc in &mut self.boss_encounters {
                if enc.area != area {
                    continue;
                }
                let is_currently_active = active_boss.is_some_and(|(bt, _)| bt == enc.boss_type);
                if is_currently_active {
                    continue;
                }
                if enc.boss_type == 0x2a && active_boss.is_some_and(|(bt, _)| bt == 0x2b) {
                    if enc.hp_progress_px < SMB2_BOSS_HP_BUDGET_PX {
                        enc.hp_progress_px = SMB2_BOSS_HP_BUDGET_PX;
                        verified_milestone_event = true;
                    }
                    enc.prev_hp = Some(0);
                } else if boss_beaten_flag && enc.beaten_bonus_px < SMB2_BOSS_BEATEN_PX {
                    enc.hp_progress_px = SMB2_BOSS_HP_BUDGET_PX;
                    enc.beaten_bonus_px = SMB2_BOSS_BEATEN_PX;
                    enc.prev_hp = Some(0);
                    verified_milestone_event = true;
                }
            }

            // Separate crystal/hawkmouth objective (never blocks subsequent World Boss HP credit).
            if ram[ADDR_CRYSTAL_HAWKMOUTH_OPEN] > 0
                && self.crystal_progress_px < SMB2_CRYSTAL_GRABBED_PX
            {
                self.crystal_progress_px = SMB2_CRYSTAL_GRABBED_PX;
                verified_milestone_event = true;
            }

            let current_stage_progress = self.current_stage_progress_px();
            if current_stage_progress > self.stage_max_progress_px {
                self.stage_max_progress_px = current_stage_progress;
            }
            let total_progress = self
                .completed_levels_progress_px
                .saturating_add(self.stage_max_progress_px);
            if total_progress > self.max_progress_px {
                self.max_progress_px = total_progress;
            }

            // Per-level stall accounting with verified-milestone resets.
            if self.stage_max_progress_px >= self.stall_anchor_px.saturating_add(8)
                || verified_milestone_event
            {
                self.stall_anchor_px = self.stage_max_progress_px;
                self.active_stall_ticks = 0;
            } else {
                self.active_stall_ticks = self.active_stall_ticks.saturating_add(1);
            }
        }

        let died = !self.cleared
            && (Self::is_ram_dying(ram) || ram[ADDR_EXTRA_LIVES] < self.initial_lives);
        let stalled = !self.cleared
            && !died
            && !self.warped
            && gameplay_active
            && self.active_stall_ticks >= self.pattern.stall_ticks();
        let timed_out =
            !self.cleared && !died && (self.warped || tick >= self.pattern.visit_ticks());

        let outcome = if self.cleared {
            Some(ClockDuckOutcome::Exited)
        } else if died {
            Some(ClockDuckOutcome::Fell)
        } else if stalled || timed_out {
            Some(ClockDuckOutcome::TimedOut)
        } else {
            None
        };

        let crossings = self.max_progress_px / SMB2_CHECKPOINT_PX;
        let rem = self.max_progress_px % SMB2_CHECKPOINT_PX;
        let crossing_cleared = rem / SMB2_SUB_MILESTONE_PX;
        let gap_reached = (rem % SMB2_SUB_MILESTONE_PX) >= (SMB2_SUB_MILESTONE_PX / 2);
        let crossing_milli = ((rem * 1000) / SMB2_CHECKPOINT_PX).min(999);

        DuckProgress {
            tick,
            crossings,
            crossing_milli,
            cleared: self.max_progress_px / SMB2_SUB_MILESTONE_PX,
            crossing_cleared,
            gap_reached,
            landings: u32::from(ram[ADDR_PLAYER_HEALTH]),
            outcome,
            portal_course: false,
        }
    }

    fn scripted_smb2_controls(&self, ram: &[u8]) -> Smb2Controls {
        let (player_wx, player_wy) = Self::player_world_xy(ram);
        let is_horiz = ram[ADDR_IS_HORIZONTAL] != 0;
        let grounded = Self::is_ram_grounded(ram);
        let (gx, gy) = self
            .area_primary_exit
            .unwrap_or((player_wx + 128, player_wy));
        let dx = gx - player_wx;
        let dy = gy - player_wy;

        // If right next to a door, press Up to enter it!
        if self
            .area_exits
            .iter()
            .any(|e| (e.world_x - player_wx).abs() <= 14 && (e.world_y - player_wy).abs() <= 24)
        {
            return Smb2Controls {
                move_x_milli: dx.clamp(-1, 1) as i16 * 500,
                move_y_milli: 1000,
                jump: false,
                action: false,
            };
        }

        let move_x_milli = if dx > 8 {
            1000
        } else if dx < -8 {
            -1000
        } else if is_horiz {
            1000
        } else {
            0
        };
        let move_y_milli = if !is_horiz && dy < -16 {
            1000
        } else if !is_horiz && dy > 16 {
            -1000
        } else {
            0
        };
        let jump = grounded && (ram[0x0010] & 0x1f) < 6;
        Smb2Controls {
            move_x_milli,
            move_y_milli,
            jump,
            action: true,
        }
    }
}

impl NesGameAdapter for Smb2Adapter {
    fn name(&self) -> &'static str {
        "nes-smb2"
    }

    fn body_length_px(&self) -> f32 {
        SMB2_BODY_LENGTH_PX
    }

    fn visible_crop(&self) -> NativeVideoCrop {
        SMB2_VISIBLE_CROP
    }

    fn max_ticks(&self) -> u64 {
        self.pattern.visit_ticks()
    }

    fn default_action(&self) -> CreatureAction {
        CreatureAction::Smb2(Smb2Controls::default())
    }

    fn boot_cache_key(&self, seed: u64, variant: u8) -> u64 {
        let level_idx = self.pattern.start_level_index(seed);
        let character = NesSmb2CoursePattern::start_character(seed);
        let title_wait = smb2_title_wait_frames(seed, variant);
        (u64::from(level_idx) << 16) | (u64::from(character) << 8) | (title_wait as u64)
    }

    fn controls_to_buttons(&self, action: CreatureAction) -> ControllerButtons {
        match action {
            CreatureAction::Smb2(c) => Self::controls_to_nes_buttons(c),
            _ => ControllerButtons::NONE,
        }
    }

    fn menu_override_buttons(
        &mut self,
        machine: &mut NesMachine,
        tick: u64,
    ) -> Option<ControllerButtons> {
        let ram = machine.bus().ram();
        if Self::is_ram_gameplay_active(ram) || self.pattern.stages_to_clear() <= 1 {
            return None;
        }
        if ram[ADDR_GAME_MILESTONE] != 1 {
            return None;
        }
        // Auto-confirm the episode's deterministic character on inter-stage Character Select.
        if ram[ADDR_STACK100] == STACK100_MENU && ram[ADDR_MUSIC_PLAYING_1] == MUSIC1_CHAR_SELECT {
            if (tick & 7) < 2 {
                if (ram[ADDR_CURRENT_CHARACTER] & 0x03) != self.target_character {
                    return Some(ControllerButtons::LEFT);
                }
                return Some(ControllerButtons::A);
            }
            return Some(ControllerButtons::NONE);
        }
        // Auto-advance the post-clear Bonus Chance slot machine (even when coins were
        // collected) using fresh A-button edges until Character Select / next stage loads.
        if self.pending_new_level_start {
            let press = if (tick % 10) < 2 {
                ControllerButtons::A
            } else {
                ControllerButtons::NONE
            };
            return Some(press);
        }
        None
    }

    fn boot_to_gameplay(
        &self,
        machine: &mut NesMachine,
        seed: u64,
        variant: u8,
    ) -> Result<(), String> {
        let target_level = self.pattern.start_level_index(seed);
        let (target_world, target_rel) = NesSmb2CoursePattern::level_to_world_stage(target_level);
        let target_char = NesSmb2CoursePattern::start_character(seed);
        let title_wait = smb2_title_wait_frames(seed, variant);
        let mut seq = 1_u64;

        let step_frames = |machine: &mut NesMachine,
                           seq: &mut u64,
                           buttons: ControllerButtons,
                           count: usize|
         -> Result<(), String> {
            for _ in 0..count {
                let input = FrameInput::new(*seq, [buttons, ControllerButtons::NONE]);
                *seq += 1;
                machine
                    .run_frame_with_input(input)
                    .map_err(|e| format!("SMB2 boot step failed: {e}"))?;
            }
            Ok(())
        };

        // 1. Power-on through title screen initialization + deterministic RNG wait,
        //    then press Start to leave the title screen (`GameMilestoneCounter` 0 -> 1).
        step_frames(machine, &mut seq, ControllerButtons::NONE, 45 + title_wait)?;
        let mut left_title = false;
        for _ in 0..180 {
            if machine.bus().ram()[ADDR_GAME_MILESTONE] != 0 {
                left_title = true;
                break;
            }
            step_frames(machine, &mut seq, ControllerButtons::START, 2)?;
            step_frames(machine, &mut seq, ControllerButtons::NONE, 4)?;
        }
        if !left_title {
            return Err(format!(
                "SMB2 ROM did not leave title screen for level {}-{} after pressing Start",
                target_world + 1,
                target_rel + 1
            ));
        }

        // 2. Wait for Character Select menu (`StackArea == $40 && MusicPlaying1 == $02`).
        let mut on_char_select = false;
        for _ in 0..240 {
            let ram = machine.bus().ram();
            if ram[ADDR_GAME_MILESTONE] == 1
                && ram[ADDR_STACK100] == STACK100_MENU
                && ram[ADDR_MUSIC_PLAYING_1] == MUSIC1_CHAR_SELECT
            {
                on_char_select = true;
                break;
            }
            step_frames(machine, &mut seq, ControllerButtons::NONE, 1)?;
        }
        if !on_char_select {
            return Err(format!(
                "SMB2 ROM did not reach Character Select for level {}-{}",
                target_world + 1,
                target_rel + 1
            ));
        }

        // Let Character Select finish its PPU draw before reading joypad presses.
        step_frames(machine, &mut seq, ControllerButtons::NONE, 12)?;

        // For non-1-1 stages only, set the stage indices once on Character Select right
        // before SMB2 natively runs `InitializeSomeLevelStuff`, `DisplayLevelTitleCardAndMore`,
        // and `StartLevel`. World 1-1 / World 1 / Full Game boot completely cold.
        if target_level > 0 {
            let ram_mut = machine.bus_mut().ram_mut();
            ram_mut[ADDR_CURRENT_WORLD] = target_world;
            ram_mut[ADDR_CURRENT_LEVEL] = target_level;
            ram_mut[ADDR_CURRENT_LEVEL_INIT] = target_level;
            ram_mut[ADDR_CURRENT_LEVEL_RELATIVE] = target_rel;
        }

        // Select the episode's character using real D-pad LEFT presses (`0 -> 1 -> 2 -> 3`).
        for _ in 0..24 {
            if (machine.bus().ram()[ADDR_CURRENT_CHARACTER] & 0x03) == target_char {
                break;
            }
            step_frames(machine, &mut seq, ControllerButtons::LEFT, 2)?;
            step_frames(machine, &mut seq, ControllerButtons::NONE, 6)?;
        }
        if (machine.bus().ram()[ADDR_CURRENT_CHARACTER] & 0x03) != target_char {
            return Err(format!(
                "SMB2 ROM could not select character {} on Character Select (got {})",
                NesSmb2CoursePattern::character_name(target_char),
                machine.bus().ram()[ADDR_CURRENT_CHARACTER]
            ));
        }

        // 3. Confirm character with real `A` press(es) while on Character Select, then
        //    wait for the Title Card & area load to hand over active gameplay control.
        let mut active_for = 0_usize;
        for frame in 0..BOOT_MAX_FRAMES {
            let ram = machine.bus().ram();
            if Self::is_ram_gameplay_active(ram) {
                active_for += 1;
                if active_for >= HANDOVER_FRAMES {
                    if ram[ADDR_CURRENT_LEVEL] != target_level {
                        return Err(format!(
                            "SMB2 ROM landed on level {} instead of requested level {}",
                            ram[ADDR_CURRENT_LEVEL], target_level
                        ));
                    }
                    if (ram[ADDR_CURRENT_CHARACTER] & 0x03) != target_char {
                        return Err(format!(
                            "SMB2 ROM landed on character {} instead of {}",
                            ram[ADDR_CURRENT_CHARACTER], target_char
                        ));
                    }
                    return Ok(());
                }
            } else {
                active_for = 0;
            }
            let buttons = if ram[ADDR_GAME_MILESTONE] == 1
                && ram[ADDR_STACK100] == STACK100_MENU
                && ram[ADDR_MUSIC_PLAYING_1] == MUSIC1_CHAR_SELECT
                && (frame % 16) < 2
            {
                ControllerButtons::A
            } else {
                ControllerButtons::NONE
            };
            step_frames(machine, &mut seq, buttons, 1)?;
        }

        let ram = machine.bus().ram();
        Err(format!(
            "SMB2 ROM did not hand over level {}-{} gameplay (milestone={}, mode={}, stack={:#04x}, init={}, state={})",
            target_world + 1,
            target_rel + 1,
            ram[ADDR_GAME_MILESTONE],
            ram[ADDR_GAME_MODE],
            ram[ADDR_STACK100],
            ram[ADDR_AREA_INITIALIZED],
            ram[ADDR_PLAYER_STATE],
        ))
    }

    fn is_gameplay_active(&self, machine: &NesMachine) -> bool {
        Self::is_ram_gameplay_active(machine.bus().ram())
    }

    fn reset_episode_tracker(&mut self, machine: &NesMachine) {
        self.reset_from_ram(machine.bus().ram(), machine.bus().cartridge().prg_ram());
    }

    fn secondary_posture(&self, machine: &NesMachine) -> bool {
        machine.bus().ram()[ADDR_HOLDING_ITEM] != 0
    }

    fn update_after_step(
        &mut self,
        machine: &NesMachine,
        tick: u64,
        _action: CreatureAction,
    ) -> DuckProgress {
        self.update_from_ram(
            machine.bus().ram(),
            machine.bus().cartridge().prg_ram(),
            tick,
        )
    }

    fn observe_into(
        &self,
        machine: &NesMachine,
        tick: u64,
        prev_action: CreatureAction,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let prev_controls = match prev_action {
            CreatureAction::Smb2(c) => c,
            _ => Smb2Controls::default(),
        };
        self.encode_ram_into(
            machine.bus().ram(),
            machine.bus().cartridge().prg_ram(),
            tick,
            prev_controls,
            out,
        )
    }

    fn tick_sample(&self, machine: &NesMachine) -> Option<CreatureTickSample> {
        let ram = machine.bus().ram();
        let (pos, vel) = Self::player_screen_origin_and_vel(ram);
        let goal = self.scan_dynamic_goal_from_ram(ram, pos);
        Some(CreatureTickSample {
            position: pos,
            velocity: vel,
            goal,
            radius: SMB2_BODY_LENGTH_PX * 0.5,
            grounded: Self::is_ram_grounded(ram),
            ledge_attached: ram[ADDR_PLAYER_STATE] == PLAYER_STATE_CLIMBING,
            wall_jumps: 0,
            wall_slide_ticks: 0,
            wall_sliding: false,
        })
    }

    fn scripted_controls(&self, machine: &NesMachine) -> CreatureAction {
        CreatureAction::Smb2(self.scripted_smb2_controls(machine.bus().ram()))
    }
}

fn smb2_title_wait_frames(seed: u64, variant: u8) -> usize {
    let mixed = seed
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(u64::from(variant).wrapping_mul(1_442_695_040_888_963_407));
    ((mixed >> 32) % 24) as usize
}
