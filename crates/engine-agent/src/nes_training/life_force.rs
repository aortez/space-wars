//! `NesGameAdapter` for user-supplied US NTSC *Life Force* (Konami, Mapper 2 / UxROM) ROMs.
//!
//! No copyrighted ROM bytes are bundled in the repository. Callers supply their
//! own US NTSC *Life Force* `.nes` file via `--rom <PATH>`,
//! `SPACEWARS_NES_LIFE_FORCE_ROM`, or the Space-Wars `<config-dir>/roms/`
//! library.
//!
//! Verified US NTSC *Life Force* CPU RAM map (`$0000..$07FF`):
//! - `$0018`: main game mode (`1` Title Screen, `3` Start init, `4` reset `$2C`,
//!   `5` Gameplay).
//! - `$001D`: 2-player mode flag (`0` = 1P solo Vic Viper, `1` = 2P Co-Op Vic Viper
//!   + Lord British).
//! - `$0022`: title-screen 1P/2P cursor (`0` = 1P, `1` = 2P).
//! - `$0024`: pause flag (`0` unpaused).
//! - `$002C`: stage sub-state inside mode 5 (`0` stage init `$FA0D`, `1` pre-scroll,
//!   `2` setup, `3` active stage gameplay `$FC16`, `4` stage clear `$FC9A`,
//!   `5` game over, `6` continue, `7`/`8` Stage 6 ending).
//! - `$0030`: 0-based stage index (`0..=5`: Stage 1 Organic [H], Stage 2 Asteroid [V],
//!   Stage 3 Prominence [H], Stage 4 Cell [V], Stage 5 Egyptian [H], Stage 6
//!   Mechanical Fortress / Zelos + Escape [V]).
//! - `$0034/$0035`: P1 / P2 reserve lives remaining (starts at 3 -> 2 once spawned).
//! - `$0039/$003A`: autoscroll speed (`$3A.$39` fixed-point px/frame).
//! - `$0040`: scroll orientation (`$30 & 1`: `0` Horizontal, `1` Vertical).
//! - `$0043/$0044`: scroll pixel within page (`0..255` H / `0..239` V) and scroll page.
//! - `$004E`: stage clear flag (non-zero once stage boss / Stage 6 escape completes).
//! - `$0063`: scroll lock flag (non-zero during boss arena or timed meteor/flare waves).
//! - `$0064`: countdown timer during Stage 2 asteroid shower / Stage 3 flare wave lock.
//! - `$0070/$0071`: P1 / P2 ship state (`0` init, `1` spawn, `2` fly-in, `3` active,
//!   `4` exploding, `5` dead wait, `6` game over, `7` stage clear fly-out).
//! - `$0076/$0077`: primary weapon (`0` Normal, `1` Ripple, `2` Laser Lv1, `3` Laser Lv2).
//! - `$0078/$0079`: highlighted Gradius power-up bar cursor (`0` none, `1` SPEED,
//!   `2` MISSILE, `3` RIPPLE, `4` LASER, `5` OPTION, `6` FORCE FIELD).
//! - `$0080/$0081`: speed level (`0..=10`).
//! - `$0082/$0083`: Force Field shield HP (`0..=5`).
//! - `$0084/$0085`: spawn invulnerability timer (`$80` down to `0`).
//! - `$0086/$0087`: missile tier (`0` none, `1` single, `2` twin).
//! - `$0088/$0089`: maxed/disabled power-up slot bitmask (`bit i` disables slot `i + 1`).
//! - `$008A/$008B`: Option count owned by P1 / P2 (`0..=2`).
//! - `$0090/$0091`: global Option slot active state (`0` unused, `1` trailing, `2` drifting).
//! - `$0093/$0094`: global Option slot owner (`bit 7 == 0` P1, `bit 7 != 0` P2).
//! - `$00FC/$00FD/$00FF`: vertical scroll, horizontal scroll, PPUCTRL nametable bit.
//! - `$032D/$034E`: Option slot Y / X (`Y = 0..2`).
//! - `$032F/$0350`: P1 / P2 screen Y (`$032F/$0330`) and X (`$0350/$0351`).
//! - `$0310..$04E9`: 17 object slots (`X = 0..=16`): `$0384,X` active, `$0310,X` sprite ID,
//!   `$0331,X` Y, `$0352,X` X, `$03FB,X` type (`0` pickup capsule, non-zero hostile/boss),
//!   `$0450,X` HP (`>= $F0` indestructible), `$0472,X` flags (`bit 0` skip player hit,
//!   `bit 7` skip player shot hit), `$0483,X` capsule subtype (`0` red power, `1` blue clear,
//!   `2` 1-Up, `3` bonus), `$0494,X`/`$04A5,X` boss sub-phase/shield counters.
//! - `$0500..$05FF`: live 2-nametable 8×8 terrain collision bitmap (checked by ROM `$E3B8`).
//! - `$07DF`: Stage 6 Zelos boss kill phase (`0` front barrier, `1` core opening,
//!   `2` core exposed -> escape tunnel, `3` Zelos defeated).
//! - `$07EF`: Konami 30-life code flag (always `0` during training).
//!
//! Gameplay is 100% controller-only across all 6 stages in both 1P solo and 2P Co-Op.
//! Stage 1 and full-game runs boot completely cold with zero RAM writes; direct starts
//! on Stages 2–6 write `$0030` once when `$18 == 5 && $2C == 0` right before the ROM's
//! own `$FA0D` stage loader runs.

use super::{
    NesGameAdapter,
    polar::{
        MAX_TILE_GRID_ROWS, NES_SENSOR_RANGE_PX, NesObject, NesSelfState, TileGrid,
        encode_tile_grid_observation,
    },
};
use crate::creature_task::{CreatureAction, CreatureTickSample};
use engine_common::{
    ClockDuckOutcome, NativeVideoCrop, NesLifeForceCoursePattern, ViewerGoalMarker,
    ViewerGoalOverlay,
    brain_controls::{CreatureControls, LifeForceControls},
};
use engine_core::Vec2;
use engine_nes::{
    CartridgeIdentity, CartridgeImage, ControllerButtons, FRAME_HEIGHT, FRAME_WIDTH, FrameInput,
    NesMachine,
};
use engine_rapier::world::polar::policy::{
    CreatureObservation, LIFE_FORCE_EXTRA_FEATURES, ObjectKind,
};
use scenario_clock::duck_training::DuckProgress;
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, RwLock},
};

pub const ENV_LIFE_FORCE_ROM: &str = "SPACEWARS_NES_LIFE_FORCE_ROM";
pub const LIFE_FORCE_BODY_LENGTH_PX: f32 = 12.0;
const LF_TILE_PX: f32 = 8.0;
/// 33×25 covers all partially visible 8 px edge tiles across all 8×8 sub-tile scroll phases.
const LF_GRID_COLS: usize = 33;
const LF_GRID_ROWS: usize = 25;
/// Playable vertical screen span `[8, 200)` above the Gradius HUD (`Y=200..232`).
const LF_GRID_TOP_Y: i32 = 8;
const LF_GRID_BOTTOM_Y: i32 = 200;
const LF_SCREEN_H: f32 = FRAME_HEIGHT as f32;
const LF_STAGE_POINTS: u32 = 1_000;
const LF_ZONE_POINTS: u32 = 250;
const LF_SUB_MILESTONE_POINTS: u32 = 50;
const LF_SCROLL_POINTS_MAX: u32 = 700;
const LF_WAVE_POINTS_MAX: u32 = 50;
const LF_BOSS_POINTS_MAX: u32 = 250;
const MAX_ROM_BYTES: u64 = 16 * 1024 * 1024;
const BOOT_MAX_FRAMES: usize = 1_200;
pub const HANDOVER_FRAMES: usize = 4;

pub const LIFE_FORCE_VISIBLE_CROP: NativeVideoCrop = NativeVideoCrop {
    x: 0,
    y: 8,
    width: FRAME_WIDTH as u32,
    height: (FRAME_HEIGHT - 16) as u32,
};

// Bank 7 hardware vectors for US NTSC Life Force (NMI=$E76B, RST=$E70A, IRQ=$E7D1).
const LF_US_VECTORS: [u8; 6] = [0x6b, 0xe7, 0x0a, 0xe7, 0xd1, 0xe7];
// Internal Nintendo title header at $FFE6..$FFEF (PRG offset 0x1FFE6..0x1FFEF).
const LF_US_INTERNAL_TITLE: [u8; 10] = *b"LIFE\0FORCE";

// CPU RAM addresses ($0000..$07FF).
const ADDR_GAME_MODE: usize = 0x0018;
const ADDR_TWO_PLAYER: usize = 0x001d;
const ADDR_TITLE_CURSOR: usize = 0x0022;
const ADDR_PAUSE: usize = 0x0024;
const ADDR_STAGE_SUBSTATE: usize = 0x002c;
const ADDR_STAGE: usize = 0x0030;
const ADDR_LIVES_BASE: usize = 0x0034; // +0 P1, +1 P2
const ADDR_SCROLL_SPEED_LO: usize = 0x0039;
const ADDR_SCROLL_SPEED_HI: usize = 0x003a;
const ADDR_IS_VERTICAL: usize = 0x0040;
const ADDR_SCROLL_PIXEL: usize = 0x0043;
const ADDR_SCROLL_PAGE: usize = 0x0044;
const ADDR_STAGE_CLEAR: usize = 0x004e;
const ADDR_SCROLL_LOCKED: usize = 0x0063;
const ADDR_WAVE_TIMER: usize = 0x0064;
const ADDR_PLAYER_STATE_BASE: usize = 0x0070; // +0 P1, +1 P2
const ADDR_WEAPON_BASE: usize = 0x0076; // +0 P1, +1 P2
const ADDR_POWER_CURSOR_BASE: usize = 0x0078; // +0 P1, +1 P2
const ADDR_SPEED_BASE: usize = 0x0080; // +0 P1, +1 P2
const ADDR_SHIELD_BASE: usize = 0x0082; // +0 P1, +1 P2
const ADDR_INVULN_BASE: usize = 0x0084; // +0 P1, +1 P2
const ADDR_MISSILE_BASE: usize = 0x0086; // +0 P1, +1 P2
const ADDR_POWER_MAXED_BASE: usize = 0x0088; // +0 P1, +1 P2
const ADDR_OPTION_COUNT_BASE: usize = 0x008a; // +0 P1, +1 P2
const ADDR_OPTION_STATE_BASE: usize = 0x0090; // +0..+1 (2 global Options)
const ADDR_OPTION_OWNER_BASE: usize = 0x0093; // +0..+1 (bit 7 = P2)
const ADDR_SCROLL_Y: usize = 0x00fc;
const ADDR_SCROLL_X: usize = 0x00fd;
const ADDR_PPUCTRL: usize = 0x00ff;

const ADDR_OPTION_Y_BASE: usize = 0x032d; // +0..+1
const ADDR_OPTION_X_BASE: usize = 0x034e; // +0..+1
const ADDR_PLAYER_Y_BASE: usize = 0x032f; // +0 P1, +1 P2
const ADDR_PLAYER_X_BASE: usize = 0x0350; // +0 P1, +1 P2

const OBJECT_SLOTS: usize = 17; // X = 0x00..=0x10
const ADDR_OBJ_SPRITE: usize = 0x0310;
const ADDR_OBJ_Y: usize = 0x0331;
const ADDR_OBJ_X: usize = 0x0352;
const ADDR_OBJ_ACTIVE: usize = 0x0384;
const ADDR_OBJ_TYPE: usize = 0x03fb;
const ADDR_OBJ_HP: usize = 0x0450;
const ADDR_OBJ_FLAGS: usize = 0x0472;
const ADDR_OBJ_PHASE: usize = 0x0494;
const ADDR_OBJ_LAYERS: usize = 0x04a5;

const ADDR_TERRAIN_BITMAP: usize = 0x0500;
const ADDR_ZELOS_PHASE: usize = 0x07df;
const ADDR_KONAMI_CODE: usize = 0x07ef;

// Verified boss object types ($03FB,X) across all 6 stages.
const OBJ_TYPE_CAPSULE: u8 = 0x00;
const BOSS_TYPE_STAGE1_GOLEM: u8 = 0x25;
const BOSS_TYPE_STAGE2_TETRAN: u8 = 0x2b;
const BOSS_TYPE_STAGE3_INTRUDER: u8 = 0x36;
const BOSS_TYPE_STAGE4_CRANIUM: u8 = 0x50;
const BOSS_TYPE_STAGE5_PHARAOH: u8 = 0x78;
const BOSS_TYPE_STAGE6_ZELOS_FRONT: u8 = 0x65;
const BOSS_TYPE_STAGE6_ZELOS_CORE: u8 = 0x66;

// Verified total scroll distance per stage (0-based Stage 0..=5):
// - Stage 1 (H): $16 * 256 = 5,632 px
// - Stage 2 (V): $19 * 240 + $30 = 6,048 px
// - Stage 3 (H): $14 * 256 + $F0 = 5,360 px
// - Stage 4 (V): $2E * 240 = 11,040 px
// - Stage 5 (H): $1F * 256 = 7,936 px
// - Stage 6 (V): $2B * 240 + $32 = 10,370 px (Zelos Core at 5,744 px, escape finish at 10,370 px)
const STAGE_SCROLL_TARGET_PX: [u32; 6] = [5_632, 6_048, 5_360, 11_040, 7_936, 10_370];

// Verified boss total HP across all 6 stages.
const STAGE_BOSS_MAX_HP: [u32; 6] = [32, 56, 48, 40, 48, 64];

const STAGE_PLAY_MIN_X: f32 = 16.0;
const STAGE_PLAY_MAX_X: f32 = 232.0;
const STAGE_PLAY_MIN_Y: f32 = 26.0;
const STAGE_PLAY_MAX_Y: f32 = 196.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NesLifeForceCase {
    pub seed: u64,
    pub pattern: NesLifeForceCoursePattern,
    /// Selects a second deterministic title-screen Start timing phase so paired
    /// fitness checks robustness across frame-parity/RNG alignment.
    pub entrance_right: bool,
    pub width: u16,
    pub height: u16,
}

impl NesLifeForceCase {
    pub const fn seeded(
        seed: u64,
        pattern: NesLifeForceCoursePattern,
        entrance_right: bool,
    ) -> Self {
        Self {
            seed,
            pattern,
            entrance_right,
            width: LIFE_FORCE_VISIBLE_CROP.width as u16,
            height: LIFE_FORCE_VISIBLE_CROP.height as u16,
        }
    }

    pub const fn start_stage(self) -> u8 {
        self.pattern.start_stage(self.seed)
    }

    pub const fn two_player(self) -> bool {
        self.pattern.start_two_player(self.seed)
    }

    pub const fn visit_ticks(self) -> u64 {
        self.pattern.visit_ticks()
    }
}

fn rom_slot() -> &'static RwLock<Option<Arc<CartridgeImage>>> {
    static ROM: OnceLock<RwLock<Option<Arc<CartridgeImage>>>> = OnceLock::new();
    ROM.get_or_init(|| RwLock::new(None))
}

pub fn format_rom_identity(id: CartridgeIdentity) -> String {
    format!("{}:{:016x}", id.byte_len, id.fnv1a64)
}

pub fn verify_rom_identity(image: &CartridgeImage, expected: &str) -> Result<(), String> {
    let actual = format_rom_identity(image.identity());
    if actual != expected {
        return Err(format!(
            "Life Force ROM revision mismatch: run recorded {expected}, local ROM is {actual}"
        ));
    }
    Ok(())
}

/// Checks whether a parsed cartridge matches US NTSC *Life Force*
/// (Mapper 2 UxROM, 128 KiB PRG, CHR-RAM, Bank 7 `"LIFE\0FORCE"` header & vectors).
pub fn is_life_force_cartridge(image: &CartridgeImage, _filename_hint: Option<&str>) -> bool {
    let meta = image.metadata();
    if meta.mapper != 2 || meta.prg_rom_len != 131_072 || !meta.chr_is_ram {
        return false;
    }
    let prg = image.prg_rom();
    prg.len() >= 131_072
        && prg[prg.len() - 6..] == LF_US_VECTORS
        && prg[prg.len() - 26..prg.len() - 16] == LF_US_INTERNAL_TITLE
}

fn validate_life_force_cartridge(image: &CartridgeImage, source: &str) -> Result<(), String> {
    if !is_life_force_cartridge(image, None) {
        let meta = image.metadata();
        return Err(format!(
            "ROM {source} is not a supported US NTSC Life Force cartridge \
             (expected Mapper 2 UxROM, 128 KiB PRG, CHR-RAM with US NTSC LIFE\\0FORCE header; \
             got mapper={}, prg={} bytes, chr_ram={})",
            meta.mapper, meta.prg_rom_len, meta.chr_is_ram
        ));
    }
    Ok(())
}

/// Loads and parses an external `.nes` file without modifying process-global ROM state.
pub fn load_rom_path(path: &Path) -> Result<Arc<CartridgeImage>, String> {
    let meta = fs::metadata(path)
        .map_err(|e| format!("Could not read Life Force ROM {}: {e}", path.display()))?;
    if meta.len() > MAX_ROM_BYTES {
        return Err(format!(
            "Life Force ROM {} exceeds 16 MiB limit",
            path.display()
        ));
    }
    let bytes = fs::read(path)
        .map_err(|e| format!("Could not read Life Force ROM {}: {e}", path.display()))?;
    let image = CartridgeImage::parse(&bytes)
        .map_err(|e| format!("Invalid NES ROM {}: {e}", path.display()))?;
    Ok(Arc::new(image))
}

/// Loads an external `.nes` file and registers it as the process-level Life Force ROM.
pub fn register_rom_path(path: &Path) -> Result<Arc<CartridgeImage>, String> {
    let arc = load_rom_path(path)?;
    register_rom_image(Arc::clone(&arc));
    Ok(arc)
}

pub fn register_rom_image(image: Arc<CartridgeImage>) {
    *rom_slot().write().unwrap() = Some(image);
}

#[cfg(test)]
pub fn clear_registered_rom() {
    *rom_slot().write().unwrap() = None;
}

/// Scans `dir` for a US NTSC Life Force `.nes` ROM, preferring exact identity matches.
pub fn discover_life_force_rom_in_dir_matching(
    dir: &Path,
    expected_identity: Option<&str>,
) -> Option<Arc<CartridgeImage>> {
    let entries = fs::read_dir(dir).ok()?;
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("nes"))
        })
        .collect();
    paths.sort_by_key(|path| {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let rank = if name == "life force.nes"
            || name == "life_force.nes"
            || name == "life-force.nes"
            || name == "lifeforce.nes"
            || name == "salamander.nes"
        {
            0_u8
        } else if (name.contains("life") && name.contains("force")) || name.contains("salamander") {
            1
        } else {
            2
        };
        (rank, name)
    });
    let mut fallback: Option<Arc<CartridgeImage>> = None;
    for path in paths {
        let Ok(image) = load_rom_path(&path) else {
            continue;
        };
        if !is_life_force_cartridge(&image, None) {
            continue;
        }
        if let Some(expected) = expected_identity {
            if format_rom_identity(image.identity()) == expected {
                return Some(image);
            }
            if fallback.is_none() {
                fallback = Some(image);
            }
        } else {
            return Some(image);
        }
    }
    if expected_identity.is_some() {
        None
    } else {
        fallback
    }
}

pub fn discover_life_force_rom_in_dir(dir: &Path) -> Option<Arc<CartridgeImage>> {
    discover_life_force_rom_in_dir_matching(dir, None)
}

fn default_rom_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(xdg) = env::var("XDG_CONFIG_HOME")
        && !xdg.is_empty()
    {
        dirs.push(PathBuf::from(xdg).join("spacewars/roms"));
    }
    if let Ok(home) = env::var("HOME")
        && !home.is_empty()
    {
        dirs.push(PathBuf::from(&home).join(".config/spacewars/roms"));
        dirs.push(PathBuf::from(&home).join("roms"));
    }
    dirs.push(PathBuf::from("/var/lib/spacewars-trainer/roms"));
    dirs
}

/// Resolves the US NTSC *Life Force* ROM for a specific run without mutating process-global state.
pub fn resolve_rom_for_run(
    override_path: Option<&Path>,
    saved_path: Option<&Path>,
    expected_identity: Option<&str>,
) -> Result<Arc<CartridgeImage>, String> {
    if let Some(path) = override_path {
        let image = load_rom_path(path)?;
        validate_life_force_cartridge(&image, &path.display().to_string())?;
        if let Some(expected) = expected_identity {
            verify_rom_identity(&image, expected)?;
        }
        return Ok(image);
    }
    if let Some(path) = saved_path
        && path.is_file()
        && let Ok(image) = load_rom_path(path)
        && is_life_force_cartridge(&image, None)
        && expected_identity.is_none_or(|exp| format_rom_identity(image.identity()) == exp)
    {
        return Ok(image);
    }
    if let Some(image) = rom_slot().read().unwrap().as_ref()
        && is_life_force_cartridge(image, None)
        && expected_identity.is_none_or(|exp| format_rom_identity(image.identity()) == exp)
    {
        return Ok(Arc::clone(image));
    }
    if let Ok(raw) = env::var(ENV_LIFE_FORCE_ROM)
        && !raw.trim().is_empty()
    {
        let path = PathBuf::from(raw.trim());
        let image = load_rom_path(&path)?;
        validate_life_force_cartridge(&image, &path.display().to_string())?;
        if let Some(expected) = expected_identity {
            verify_rom_identity(&image, expected)?;
        }
        return Ok(image);
    }
    for dir in default_rom_dirs() {
        if let Some(image) = discover_life_force_rom_in_dir_matching(&dir, expected_identity) {
            return Ok(image);
        }
    }
    if let Some(expected) = expected_identity {
        return Err(format!(
            "No local US NTSC Life Force ROM matching recorded identity {expected} found; \
             place the matching `.nes` ROM in ~/.config/spacewars/roms/, set {ENV_LIFE_FORCE_ROM}, \
             or pass `--rom <PATH>`"
        ));
    }
    Err(format!(
        "No US NTSC Life Force ROM found. Supply your own `.nes` file via `--rom <PATH>`, \
         {ENV_LIFE_FORCE_ROM}, or ~/.config/spacewars/roms/Life Force.nes"
    ))
}

/// Resolves the US NTSC *Life Force* ROM, caching the discovered ROM in process-global state.
pub fn resolve_rom() -> Result<Arc<CartridgeImage>, String> {
    if let Some(image) = rom_slot().read().unwrap().as_ref()
        && is_life_force_cartridge(image, None)
    {
        return Ok(Arc::clone(image));
    }
    let image = resolve_rom_for_run(None, None, None)?;
    register_rom_image(Arc::clone(&image));
    Ok(image)
}

/// Resolves the US NTSC *Life Force* ROM, validating against `expected_identity` when set.
pub fn resolve_rom_matching(
    expected_identity: Option<&str>,
) -> Result<Arc<CartridgeImage>, String> {
    resolve_rom_for_run(None, None, expected_identity)
}

#[inline]
pub const fn controls_to_nes_buttons(controls: LifeForceControls) -> ControllerButtons {
    let mut bits = 0_u8;
    if controls.move_x_milli < -250 {
        bits |= ControllerButtons::LEFT.bits();
    } else if controls.move_x_milli > 250 {
        bits |= ControllerButtons::RIGHT.bits();
    }
    if controls.move_y_milli > 250 {
        bits |= ControllerButtons::UP.bits();
    } else if controls.move_y_milli < -250 {
        bits |= ControllerButtons::DOWN.bits();
    }
    if controls.fire {
        bits |= ControllerButtons::B.bits();
    }
    if controls.power_up {
        bits |= ControllerButtons::A.bits();
    }
    ControllerButtons::from_bits(bits)
}

#[inline]
fn screen_to_world(screen_x: u8, screen_y: u8) -> Vec2 {
    Vec2::new(f32::from(screen_x), LF_SCREEN_H - f32::from(screen_y))
}

/// Exact replica of Life Force's ROM `$E3B8` live terrain bitmap check against
/// `$0500..$05FF` using `$FD` (scroll X), `$FC` (scroll Y), and `$FF` (PPUCTRL bit 0).
#[inline]
pub fn is_screen_pixel_solid(ram: &[u8], screen_x: u8, screen_y: u8) -> bool {
    if ram.len() < ADDR_TERRAIN_BITMAP + 0x100 {
        return false;
    }
    let scroll_x = u16::from(ram[ADDR_SCROLL_X]);
    let scroll_y = u16::from(ram[ADDR_SCROLL_Y]);
    let ppuctrl = ram[ADDR_PPUCTRL];
    let wx = u16::from(screen_x) + scroll_x;
    let nt = (((wx >> 8) as u8) ^ ppuctrl) & 1;
    let col8 = ((wx & 0xff) >> 3) as usize;
    let bit_mask = 0x80_u8 >> (col8 & 7);
    let byte_col = col8 >> 3;
    let wy_sum = u16::from(screen_y) + scroll_y;
    let wy = if wy_sum >= 240 {
        (wy_sum + 16) & 0xff
    } else {
        wy_sum
    } as usize;
    let idx = ((nt as usize) << 7) | ((wy & 0xf8) >> 1) | byte_col;
    (ram[ADDR_TERRAIN_BITMAP + idx] & bit_mask) != 0
}

#[inline]
pub fn is_seat_active(ram: &[u8], seat: usize) -> bool {
    ram.len() >= 0x0800 && seat < 2 && ram[ADDR_PLAYER_STATE_BASE + seat] == 3
}

#[inline]
pub fn is_seat_flying_in(ram: &[u8], seat: usize) -> bool {
    ram.len() >= 0x0800 && seat < 2 && (1..=2).contains(&ram[ADDR_PLAYER_STATE_BASE + seat])
}

#[inline]
pub fn is_seat_dying_or_dead(ram: &[u8], seat: usize) -> bool {
    ram.len() >= 0x0800 && seat < 2 && (4..=6).contains(&ram[ADDR_PLAYER_STATE_BASE + seat])
}

#[inline]
pub fn is_seat_live_playable(ram: &[u8], seat: usize) -> bool {
    ram.len() >= 0x0800
        && ram[ADDR_GAME_MODE] == 5
        && ram[ADDR_STAGE_SUBSTATE] == 3
        && ram[ADDR_PAUSE] == 0
        && ram[ADDR_STAGE_CLEAR] == 0
        && is_seat_active(ram, seat)
}

#[inline]
pub fn is_two_player_mode(ram: &[u8]) -> bool {
    ram.len() >= 0x0800 && ram[ADDR_TWO_PLAYER] != 0
}

#[inline]
pub fn is_title_or_demo(ram: &[u8]) -> bool {
    ram.len() < 0x0800 || ram[ADDR_GAME_MODE] != 5 || ram[ADDR_STAGE_SUBSTATE] >= 5
}

#[inline]
pub fn is_ram_gameplay_active(ram: &[u8]) -> bool {
    if ram.len() < 0x0800 {
        return false;
    }
    if ram[ADDR_GAME_MODE] != 5
        || ram[ADDR_STAGE_SUBSTATE] != 3
        || ram[ADDR_PAUSE] != 0
        || ram[ADDR_STAGE_CLEAR] != 0
    {
        return false;
    }
    if is_two_player_mode(ram) {
        // Wait for both ships to complete stage fly-in ($70/$71 in 1..=2) before active
        // controls resume so neither co-op pilot is inferred on a fabricated position.
        if is_seat_flying_in(ram, 0) || is_seat_flying_in(ram, 1) {
            return false;
        }
        is_seat_active(ram, 0) || is_seat_active(ram, 1)
    } else {
        is_seat_active(ram, 0)
    }
}

#[inline]
pub fn is_live_gameplay_active(ram: &[u8]) -> bool {
    is_ram_gameplay_active(ram)
}

#[inline]
pub fn is_power_slot_available(ram: &[u8], seat: usize) -> bool {
    if ram.len() < 0x0800 || seat >= 2 {
        return false;
    }
    let cursor = ram[ADDR_POWER_CURSOR_BASE + seat];
    if !(1..=6).contains(&cursor) {
        return false;
    }
    let mask = 1_u8 << (cursor - 1);
    (ram[ADDR_POWER_MAXED_BASE + seat] & mask) == 0
}

#[inline]
pub fn stage_scroll_px(ram: &[u8]) -> u32 {
    if ram.len() < 0x0800 {
        return 0;
    }
    let page = u32::from(ram[ADDR_SCROLL_PAGE]);
    let pix = u32::from(ram[ADDR_SCROLL_PIXEL]);
    if ram[ADDR_IS_VERTICAL] != 0 {
        page.saturating_mul(240).saturating_add(pix.min(239))
    } else {
        page.saturating_mul(256).saturating_add(pix)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BossState {
    pub slot: usize,
    pub world_pos: Vec2,
    pub remaining_hp: u32,
    pub max_hp: u32,
    pub vulnerable: bool,
}

/// Exact replica of Life Force's object shot-collision gate at ROM `$D4C9..$D4E1`:
/// an object slot can only take player-shot/missile damage when active, its sprite
/// ID `$0310,X` is non-zero, `$0472,X` bit 7 is clear, and `$0450,X < 0xF0`.
#[inline]
fn is_boss_slot_vulnerable(ram: &[u8], slot: usize, defeated: bool) -> bool {
    !defeated
        && ram[ADDR_OBJ_ACTIVE + slot] != 0
        && ram[ADDR_OBJ_SPRITE + slot] != 0
        && (ram[ADDR_OBJ_FLAGS + slot] & 0x80) == 0
        && ram[ADDR_OBJ_HP + slot] < 0xf0
}

/// Reads the active stage boss weakpoint position and exact remaining HP across
/// all 6 stages directly from verified ROM object tables (`$0384..$04A5`, `$07DF`).
pub fn read_boss_state(ram: &[u8]) -> Option<BossState> {
    if ram.len() < 0x0800 {
        return None;
    }
    let stage = ram[ADDR_STAGE];
    match stage {
        0 => {
            // Stage 1: Golem (type 0x25, 32 HP once eye opens at $8C99).
            let slot = (0..OBJECT_SLOTS).find(|&i| {
                ram[ADDR_OBJ_ACTIVE + i] != 0 && ram[ADDR_OBJ_TYPE + i] == BOSS_TYPE_STAGE1_GOLEM
            })?;
            let hp_raw = ram[ADDR_OBJ_HP + slot];
            let flags = ram[ADDR_OBJ_FLAGS + slot];
            let max_hp = STAGE_BOSS_MAX_HP[0];
            let defeated = hp_raw == 0 && (flags & 0x81) == 0x81;
            let vulnerable = is_boss_slot_vulnerable(ram, slot, defeated);
            let remaining_hp = if defeated {
                0
            } else if hp_raw >= 0xf0 {
                max_hp
            } else {
                u32::from(hp_raw).min(max_hp)
            };
            Some(BossState {
                slot,
                world_pos: screen_to_world(ram[ADDR_OBJ_X + slot], ram[ADDR_OBJ_Y + slot]),
                remaining_hp,
                max_hp,
                vulnerable,
            })
        }
        1 => {
            // Stage 2: Tetran (type 0x2B, 3 shield layers × 8 HP + 32 HP exposed core = 56 HP).
            let slot = (0..OBJECT_SLOTS).find(|&i| {
                ram[ADDR_OBJ_ACTIVE + i] != 0 && ram[ADDR_OBJ_TYPE + i] == BOSS_TYPE_STAGE2_TETRAN
            })?;
            let state = ram[ADDR_OBJ_ACTIVE + slot];
            let hp_raw = ram[ADDR_OBJ_HP + slot];
            let layers = ram[ADDR_OBJ_LAYERS + slot].min(3);
            let max_hp = STAGE_BOSS_MAX_HP[1];
            let defeated = state >= 6;
            let vulnerable = is_boss_slot_vulnerable(ram, slot, defeated);
            let remaining_hp = if defeated {
                0
            } else if layers > 0 {
                let layer_hp = if hp_raw >= 0xf0 {
                    8
                } else {
                    u32::from(hp_raw).min(8)
                };
                (u32::from(layers - 1) * 8 + layer_hp + 32).min(max_hp)
            } else if hp_raw >= 0xf0 {
                32
            } else {
                u32::from(hp_raw).min(32)
            };
            Some(BossState {
                slot,
                world_pos: screen_to_world(ram[ADDR_OBJ_X + slot], ram[ADDR_OBJ_Y + slot]),
                remaining_hp,
                max_hp,
                vulnerable,
            })
        }
        2 => {
            // Stage 3: Intruder (type 0x36, 48 HP main slot; child body slot uses HP = 0xF1).
            let mut chosen: Option<usize> = None;
            for i in 0..OBJECT_SLOTS {
                if ram[ADDR_OBJ_ACTIVE + i] == 0
                    || ram[ADDR_OBJ_TYPE + i] != BOSS_TYPE_STAGE3_INTRUDER
                {
                    continue;
                }
                let hp = ram[ADDR_OBJ_HP + i];
                if hp < 0xf0 {
                    chosen = Some(i);
                    break;
                }
                if hp == 0xf0 && chosen.is_none() {
                    chosen = Some(i);
                }
            }
            let slot = chosen?;
            let state = ram[ADDR_OBJ_ACTIVE + slot];
            let hp_raw = ram[ADDR_OBJ_HP + slot];
            let max_hp = STAGE_BOSS_MAX_HP[2];
            let defeated = state >= 5;
            let vulnerable = is_boss_slot_vulnerable(ram, slot, defeated);
            let remaining_hp = if defeated {
                0
            } else if hp_raw >= 0xf0 {
                max_hp
            } else {
                u32::from(hp_raw).min(max_hp)
            };
            Some(BossState {
                slot,
                world_pos: screen_to_world(ram[ADDR_OBJ_X + slot], ram[ADDR_OBJ_Y + slot]),
                remaining_hp,
                max_hp,
                vulnerable,
            })
        }
        3 => {
            // Stage 4: Cranium (type 0x50, 40 HP core).
            let slot = (0..OBJECT_SLOTS).find(|&i| {
                ram[ADDR_OBJ_ACTIVE + i] != 0 && ram[ADDR_OBJ_TYPE + i] == BOSS_TYPE_STAGE4_CRANIUM
            })?;
            let state = ram[ADDR_OBJ_ACTIVE + slot];
            let hp_raw = ram[ADDR_OBJ_HP + slot];
            let max_hp = STAGE_BOSS_MAX_HP[3];
            let defeated = state >= 6;
            let vulnerable = is_boss_slot_vulnerable(ram, slot, defeated);
            let remaining_hp = if defeated {
                0
            } else if hp_raw >= 0xf0 {
                max_hp
            } else {
                u32::from(hp_raw).min(max_hp)
            };
            Some(BossState {
                slot,
                world_pos: screen_to_world(ram[ADDR_OBJ_X + slot], ram[ADDR_OBJ_Y + slot]),
                remaining_hp,
                max_hp,
                vulnerable,
            })
        }
        4 => {
            // Stage 5: Pharaoh (type 0x78, 48 HP main slot; 8 guard slots use HP = 0xF1).
            let mut chosen: Option<usize> = None;
            let mut best_state = 0_u8;
            for i in 0..OBJECT_SLOTS {
                let st = ram[ADDR_OBJ_ACTIVE + i];
                if st == 0 || ram[ADDR_OBJ_TYPE + i] != BOSS_TYPE_STAGE5_PHARAOH {
                    continue;
                }
                let hp = ram[ADDR_OBJ_HP + i];
                if hp < 0xf0 {
                    chosen = Some(i);
                    break;
                }
                if hp == 0xf0 || st > best_state {
                    best_state = st;
                    chosen = Some(i);
                }
            }
            let slot = chosen?;
            let state = ram[ADDR_OBJ_ACTIVE + slot];
            let hp_raw = ram[ADDR_OBJ_HP + slot];
            let max_hp = STAGE_BOSS_MAX_HP[4];
            let defeated = state >= 11;
            let vulnerable = is_boss_slot_vulnerable(ram, slot, defeated);
            let remaining_hp = if defeated {
                0
            } else if hp_raw >= 0xf0 {
                max_hp
            } else {
                u32::from(hp_raw).min(max_hp)
            };
            Some(BossState {
                slot,
                world_pos: screen_to_world(ram[ADDR_OBJ_X + slot], ram[ADDR_OBJ_Y + slot]),
                remaining_hp,
                max_hp,
                vulnerable,
            })
        }
        5 => {
            // Stage 6: Zelos Core (Phase 1: type 0x65 with $0494 == 0 [32 HP];
            // Phase 2: type 0x66 [32 HP]; once $07DF >= 3 boss is defeated & escape runs).
            // Note: the ROM spawns the hidden `0x66` core before the `0x65` front barrier
            // while `$07DF == 0`, so never report Phase-2-only HP (`32`) while `$07DF == 0`.
            let zelos_phase = ram[ADDR_ZELOS_PHASE];
            if zelos_phase >= 3 {
                return None;
            }
            let max_hp = STAGE_BOSS_MAX_HP[5];
            if zelos_phase == 0 {
                if let Some(slot) = (0..OBJECT_SLOTS).find(|&i| {
                    ram[ADDR_OBJ_ACTIVE + i] != 0
                        && ram[ADDR_OBJ_TYPE + i] == BOSS_TYPE_STAGE6_ZELOS_FRONT
                        && ram[ADDR_OBJ_PHASE + i] == 0
                }) {
                    let hp_raw = ram[ADDR_OBJ_HP + slot];
                    let vulnerable = is_boss_slot_vulnerable(ram, slot, false);
                    let phase1_hp = if hp_raw >= 0xf0 {
                        32
                    } else {
                        u32::from(hp_raw).min(32)
                    };
                    return Some(BossState {
                        slot,
                        world_pos: screen_to_world(ram[ADDR_OBJ_X + slot], ram[ADDR_OBJ_Y + slot]),
                        remaining_hp: 32 + phase1_hp,
                        max_hp,
                        vulnerable,
                    });
                }
                let core_slot = (0..OBJECT_SLOTS).find(|&i| {
                    ram[ADDR_OBJ_ACTIVE + i] != 0
                        && ram[ADDR_OBJ_TYPE + i] == BOSS_TYPE_STAGE6_ZELOS_CORE
                })?;
                return Some(BossState {
                    slot: core_slot,
                    world_pos: screen_to_world(
                        ram[ADDR_OBJ_X + core_slot],
                        ram[ADDR_OBJ_Y + core_slot],
                    ),
                    remaining_hp: max_hp,
                    max_hp,
                    vulnerable: false,
                });
            }
            let slot = (0..OBJECT_SLOTS).find(|&i| {
                ram[ADDR_OBJ_ACTIVE + i] != 0
                    && ram[ADDR_OBJ_TYPE + i] == BOSS_TYPE_STAGE6_ZELOS_CORE
            })?;
            let hp_raw = ram[ADDR_OBJ_HP + slot];
            let vulnerable = zelos_phase >= 2 && is_boss_slot_vulnerable(ram, slot, false);
            let remaining_hp = if zelos_phase >= 2 {
                if hp_raw >= 0xf0 {
                    32
                } else {
                    u32::from(hp_raw).min(32)
                }
            } else {
                // Phase 1 just ended ($07DF == 1), core opening soon.
                32
            };
            Some(BossState {
                slot,
                world_pos: screen_to_world(ram[ADDR_OBJ_X + slot], ram[ADDR_OBJ_Y + slot]),
                remaining_hp,
                max_hp,
                vulnerable,
            })
        }
        _ => None,
    }
}

#[derive(Clone, Debug)]
struct VelocityTracker {
    player_pos: [Option<Vec2>; 2],
    player_vel: [Vec2; 2],
    obj_pos: [Option<Vec2>; OBJECT_SLOTS],
    obj_vel: [Vec2; OBJECT_SLOTS],
    obj_type: [u8; OBJECT_SLOTS],
}

impl Default for VelocityTracker {
    fn default() -> Self {
        Self {
            player_pos: [None; 2],
            player_vel: [Vec2::ZERO; 2],
            obj_pos: [None; OBJECT_SLOTS],
            obj_vel: [Vec2::ZERO; OBJECT_SLOTS],
            obj_type: [0; OBJECT_SLOTS],
        }
    }
}

impl VelocityTracker {
    fn update_slot(prev: &mut Option<Vec2>, vel: &mut Vec2, next: Option<Vec2>) {
        match (*prev, next) {
            (Some(p), Some(n)) => {
                let d = n - p;
                if d.x.abs() <= 24.0 && d.y.abs() <= 24.0 {
                    *vel = d * 60.0;
                } else {
                    *vel = Vec2::ZERO;
                }
            }
            _ => *vel = Vec2::ZERO,
        }
        *prev = next;
    }

    fn reset_from_ram(&mut self, ram: &[u8]) {
        *self = Self::default();
        self.update_from_ram(ram);
        self.player_vel = [Vec2::ZERO; 2];
        self.obj_vel = [Vec2::ZERO; OBJECT_SLOTS];
    }

    fn update_from_ram(&mut self, ram: &[u8]) {
        if ram.len() < 0x0800 {
            return;
        }
        for seat in 0..2 {
            let next = is_seat_active(ram, seat).then(|| {
                screen_to_world(
                    ram[ADDR_PLAYER_X_BASE + seat],
                    ram[ADDR_PLAYER_Y_BASE + seat],
                )
            });
            Self::update_slot(&mut self.player_pos[seat], &mut self.player_vel[seat], next);
        }
        for i in 0..OBJECT_SLOTS {
            let active = ram[ADDR_OBJ_ACTIVE + i] != 0 && ram[ADDR_OBJ_SPRITE + i] != 0;
            let otype = ram[ADDR_OBJ_TYPE + i];
            if !active || otype != self.obj_type[i] {
                self.obj_pos[i] = None;
                self.obj_vel[i] = Vec2::ZERO;
                self.obj_type[i] = if active { otype } else { 0 };
            }
            let next = active.then(|| screen_to_world(ram[ADDR_OBJ_X + i], ram[ADDR_OBJ_Y + i]));
            Self::update_slot(&mut self.obj_pos[i], &mut self.obj_vel[i], next);
        }
    }
}

fn build_terrain_grid(ram: &[u8]) -> TileGrid {
    let mut solid_rows = [0_u64; MAX_TILE_GRID_ROWS];
    let rem_x = if ram.len() >= 0x0800 {
        i32::from(ram[ADDR_SCROLL_X] & 7)
    } else {
        0
    };
    let rem_y = if ram.len() >= 0x0800 {
        i32::from(ram[ADDR_SCROLL_Y] & 7)
    } else {
        0
    };
    for (r_grid, row_bits) in solid_rows.iter_mut().take(LF_GRID_ROWS).enumerate() {
        let r_top = (LF_GRID_ROWS - 1 - r_grid) as i32;
        let y0 = LF_GRID_TOP_Y + r_top * 8 - rem_y;
        // Skip the 25th bottom row when rem_y == 0 (falls into the HUD bar at Y >= 200).
        if y0 >= LF_GRID_BOTTOM_Y {
            *row_bits = 0;
            continue;
        }
        let sample_y = y0.max(LF_GRID_TOP_Y) as u8;
        let mut mask = 0_u64;
        for c in 0..LF_GRID_COLS {
            let x0 = (c as i32) * 8 - rem_x;
            if x0 >= 256 {
                break;
            }
            let sample_x = x0.max(0) as u8;
            if is_screen_pixel_solid(ram, sample_x, sample_y) {
                mask |= 1_u64 << c;
            }
        }
        *row_bits = mask;
    }
    let grid_bottom_y = LF_GRID_TOP_Y + (LF_GRID_ROWS as i32) * 8 - rem_y;
    TileGrid {
        origin_x: -(rem_x as f32),
        origin_y: LF_SCREEN_H - (grid_bottom_y as f32),
        tile_size: LF_TILE_PX,
        cols: LF_GRID_COLS,
        rows: LF_GRID_ROWS,
        solid_rows,
    }
}

/// `NesGameAdapter` for US NTSC *Life Force* supporting all 6 stages (H & V),
/// Gradius power-up bar economy, all 6 bosses + Stage 6 escape tunnel, and
/// both solo 1P and 2P Co-Op neural seats.
pub struct LifeForceAdapter {
    pattern: NesLifeForceCoursePattern,
    start_stage: u8,
    two_player: bool,
    max_ticks: u64,
    current_stage: u8,
    stages_cleared: u8,
    stage_clear_counted: bool,
    stage_peak_scroll_px: u32,
    stage_wave_peak_timer: u8,
    stage_wave_best_progress: u8,
    stage_boss_peak_damage: u32,
    stage_boss_max_hp: u32,
    stage_boss_ever_vulnerable: bool,
    best_points: u32,
    boss_stall_counter: u64,
    seat_entered_play: [bool; 2],
    seat_peak_lives: [u8; 2],
    last_wave_timer: u8,
    velocities: VelocityTracker,
    live_stage_initialized: bool,
}

impl LifeForceAdapter {
    pub fn new(pattern: NesLifeForceCoursePattern, seed: u64) -> Self {
        let start_stage = pattern.start_stage(seed);
        let two_player = pattern.start_two_player(seed);
        let stage_idx = start_stage.saturating_sub(1).min(5);
        Self {
            pattern,
            start_stage,
            two_player,
            max_ticks: pattern.visit_ticks(),
            current_stage: stage_idx,
            stages_cleared: 0,
            stage_clear_counted: false,
            stage_peak_scroll_px: 0,
            stage_wave_peak_timer: 0,
            stage_wave_best_progress: 0,
            stage_boss_peak_damage: 0,
            stage_boss_max_hp: STAGE_BOSS_MAX_HP[stage_idx as usize],
            stage_boss_ever_vulnerable: false,
            best_points: 0,
            boss_stall_counter: 0,
            seat_entered_play: [false; 2],
            seat_peak_lives: [0; 2],
            last_wave_timer: 0,
            velocities: VelocityTracker::default(),
            live_stage_initialized: false,
        }
    }

    pub fn live_for_play(two_player: bool) -> Self {
        Self::new(
            if two_player {
                NesLifeForceCoursePattern::LfFullCoop
            } else {
                NesLifeForceCoursePattern::LfFullSolo
            },
            0,
        )
    }

    pub fn reset_live_stage(&mut self) {
        self.live_stage_initialized = false;
        self.velocities = VelocityTracker::default();
    }

    pub fn sync_live_stage_from_ram(&mut self, ram: &[u8]) {
        if ram.len() < 0x0800 || !is_ram_gameplay_active(ram) {
            return;
        }
        let stage = ram[ADDR_STAGE].min(5);
        if !self.live_stage_initialized || stage != self.current_stage {
            self.reset_stage_counters(stage);
            self.live_stage_initialized = true;
        }
    }

    pub fn update_live_velocities(&mut self, ram: &[u8]) {
        self.velocities.update_from_ram(ram);
    }

    fn reset_stage_counters(&mut self, stage_idx: u8) {
        let idx = stage_idx.min(5);
        self.current_stage = idx;
        self.stage_clear_counted = false;
        self.stage_peak_scroll_px = 0;
        self.stage_wave_peak_timer = 0;
        self.stage_wave_best_progress = 0;
        self.stage_boss_peak_damage = 0;
        self.stage_boss_max_hp = STAGE_BOSS_MAX_HP[idx as usize];
        self.stage_boss_ever_vulnerable = false;
        self.boss_stall_counter = 0;
        self.seat_entered_play = [false; 2];
        self.seat_peak_lives = [0; 2];
        self.last_wave_timer = 0;
    }

    fn current_stage_points(&self) -> u32 {
        let idx = (self.current_stage as usize).min(5);
        let scroll_target = STAGE_SCROLL_TARGET_PX[idx].max(1);
        let scroll_pts = self
            .stage_peak_scroll_px
            .saturating_mul(LF_SCROLL_POINTS_MAX)
            .checked_div(scroll_target)
            .unwrap_or(0)
            .min(LF_SCROLL_POINTS_MAX);
        let wave_pts = if self.stage_wave_peak_timer > 0 {
            u32::from(self.stage_wave_best_progress).saturating_mul(LF_WAVE_POINTS_MAX)
                / u32::from(self.stage_wave_peak_timer)
        } else {
            0
        }
        .min(LF_WAVE_POINTS_MAX);
        let boss_pts = self
            .stage_boss_peak_damage
            .saturating_mul(LF_BOSS_POINTS_MAX)
            .checked_div(self.stage_boss_max_hp.max(1))
            .unwrap_or(0)
            .min(LF_BOSS_POINTS_MAX);
        scroll_pts
            .saturating_add(wave_pts)
            .saturating_add(boss_pts)
            .min(LF_STAGE_POINTS - 1)
    }

    fn total_progress_points(&self) -> u32 {
        let target_total = u32::from(self.pattern.stages_to_clear().max(1)) * LF_STAGE_POINTS;
        let cleared = u32::from(self.stages_cleared).saturating_mul(LF_STAGE_POINTS);
        let raw = if self.stage_clear_counted {
            cleared
        } else {
            cleared.saturating_add(self.current_stage_points())
        };
        raw.min(target_total)
    }

    fn compute_progress(&self, tick: u64, outcome: Option<ClockDuckOutcome>) -> DuckProgress {
        let target_total = u32::from(self.pattern.stages_to_clear().max(1)) * LF_STAGE_POINTS;
        let total = if outcome == Some(ClockDuckOutcome::Exited) {
            target_total
        } else {
            self.best_points
                .max(self.total_progress_points())
                .min(target_total)
        };
        let crossings = total / LF_ZONE_POINTS;
        let rem = total % LF_ZONE_POINTS;
        let crossing_cleared = rem / LF_SUB_MILESTONE_POINTS;
        let gap_reached = rem >= (LF_ZONE_POINTS / 2);
        let crossing_milli = (rem * 1_000) / LF_ZONE_POINTS;
        DuckProgress {
            tick,
            crossings,
            crossing_milli,
            cleared: total / LF_SUB_MILESTONE_POINTS,
            crossing_cleared,
            gap_reached,
            landings: u32::from(self.stages_cleared),
            outcome,
            portal_course: false,
        }
    }

    fn reset_episode_tracker_from_ram(&mut self, ram: &[u8]) {
        let stage = ram[ADDR_STAGE].min(5);
        self.stages_cleared = 0;
        self.best_points = 0;
        self.reset_stage_counters(stage);
        let seats = if self.two_player { 2 } else { 1 };
        for seat in 0..seats {
            if is_seat_active(ram, seat) {
                self.seat_entered_play[seat] = true;
                self.seat_peak_lives[seat] = ram[ADDR_LIVES_BASE + seat];
            }
        }
        self.stage_peak_scroll_px = stage_scroll_px(ram);
        self.velocities.reset_from_ram(ram);
        self.live_stage_initialized = true;
    }

    fn update_after_step_from_ram(&mut self, ram: &[u8], tick: u64) -> DuckProgress {
        self.velocities.update_from_ram(ram);

        let mode = ram[ADDR_GAME_MODE];
        let sub = ram[ADDR_STAGE_SUBSTATE];
        let stage = ram[ADDR_STAGE].min(5);
        let stage_clear_flag = ram[ADDR_STAGE_CLEAR] != 0;

        // 1. Detect arrival in the next stage on multi-stage tiers (power-ups carry naturally).
        if self.stage_clear_counted
            && mode == 5
            && sub == 3
            && !stage_clear_flag
            && stage != self.current_stage
        {
            self.reset_stage_counters(stage);
        }

        // 2. Strict 1-life enforcement across active seats BEFORE awarding any stage clear
        //    so a pilot exploding on the exact clear frame (`$4E != 0` with `$70/$71 == 4`)
        //    always ends with `Fell` rather than a false `Exited`.
        let seats = if self.two_player { 2 } else { 1 };
        let mut died = mode == 5 && (sub == 5 || sub == 6);
        if mode == 5 && matches!(sub, 3 | 4 | 7 | 8) {
            for seat in 0..seats {
                let pstate = ram[ADDR_PLAYER_STATE_BASE + seat];
                let lives = ram[ADDR_LIVES_BASE + seat];
                if pstate == 3 {
                    if !self.seat_entered_play[seat] {
                        self.seat_entered_play[seat] = true;
                        self.seat_peak_lives[seat] = lives;
                    } else if lives > self.seat_peak_lives[seat] {
                        // Track 1-Up pickups so a later death is never masked.
                        self.seat_peak_lives[seat] = lives;
                    } else if lives < self.seat_peak_lives[seat] {
                        died = true;
                    }
                } else if self.seat_entered_play[seat] {
                    if (4..=6).contains(&pstate) {
                        died = true;
                    } else if pstate == 7 && lives < self.seat_peak_lives[seat] {
                        died = true;
                    }
                }
            }
        }

        if died {
            self.best_points = self.best_points.max(self.total_progress_points());
            return self.compute_progress(tick, Some(ClockDuckOutcome::Fell));
        }

        // 3. Detect Stage 6 Ending ($2C == 7/8) or stage clear flag ($4E != 0).
        let clear_triggered =
            (mode == 5 && (stage_clear_flag || sub == 7 || sub == 8)) && !self.stage_clear_counted;
        if clear_triggered {
            self.stages_cleared = self.stages_cleared.saturating_add(1);
            self.stage_clear_counted = true;
            self.boss_stall_counter = 0;
            self.best_points = self.best_points.max(self.total_progress_points());
            if self.stages_cleared >= self.pattern.stages_to_clear() {
                return self.compute_progress(tick, Some(ClockDuckOutcome::Exited));
            }
        }

        // 4. Advance monotonic stage progress (scroll + timed wave lock + boss damage).
        let mut boss_stalled = false;
        if mode == 5 && sub == 3 && !stage_clear_flag && !self.stage_clear_counted {
            let cur_scroll = stage_scroll_px(ram);
            if cur_scroll > self.stage_peak_scroll_px {
                self.stage_peak_scroll_px = cur_scroll;
            }
            let scroll_locked = ram[ADDR_SCROLL_LOCKED] != 0;
            let wave_timer = ram[ADDR_WAVE_TIMER];
            let boss = read_boss_state(ram);

            if let Some(b) = boss {
                self.stage_boss_max_hp = b.max_hp.max(1);
                if b.vulnerable {
                    self.stage_boss_ever_vulnerable = true;
                }
                let damage = b.max_hp.saturating_sub(b.remaining_hp);
                if damage > self.stage_boss_peak_damage {
                    self.stage_boss_peak_damage = damage;
                    self.boss_stall_counter = 0;
                } else if scroll_locked && self.stage_boss_ever_vulnerable && b.remaining_hp > 0 {
                    // Only count stall ticks after the boss has become hittable at least once
                    // so mandatory invulnerable boss intros (e.g. Pharaoh's 2,449-frame intro)
                    // never trigger premature TimedOut.
                    self.boss_stall_counter = self.boss_stall_counter.saturating_add(1);
                    if self.boss_stall_counter >= self.pattern.boss_stall_ticks() {
                        boss_stalled = true;
                    }
                }
            } else if scroll_locked && wave_timer > 0 {
                // Timed scroll-lock survival wave (Stage 2 meteor storm / Stage 3 fire wave).
                if wave_timer > self.stage_wave_peak_timer {
                    self.stage_wave_peak_timer = wave_timer;
                }
                let elapsed = self.stage_wave_peak_timer.saturating_sub(wave_timer);
                if elapsed > self.stage_wave_best_progress {
                    self.stage_wave_best_progress = elapsed;
                }
                if wave_timer != self.last_wave_timer {
                    self.last_wave_timer = wave_timer;
                }
                self.boss_stall_counter = 0;
            } else {
                self.boss_stall_counter = 0;
            }
        }

        self.best_points = self.best_points.max(self.total_progress_points());
        let outcome = if boss_stalled || tick >= self.max_ticks {
            Some(ClockDuckOutcome::TimedOut)
        } else {
            None
        };
        self.compute_progress(tick, outcome)
    }

    #[cfg(test)]
    pub(crate) fn reset_from_ram_for_test(&mut self, ram: &[u8]) {
        self.reset_episode_tracker_from_ram(ram);
    }

    #[cfg(test)]
    pub(crate) fn update_from_ram_for_test(&mut self, ram: &[u8], tick: u64) -> DuckProgress {
        self.update_after_step_from_ram(ram, tick)
    }

    #[cfg(test)]
    pub(crate) fn new_for_stage_test(
        pattern: NesLifeForceCoursePattern,
        start_stage: u8,
        two_player: bool,
    ) -> Self {
        let mut adapter = Self::new(pattern, 1);
        adapter.start_stage = start_stage;
        adapter.two_player = two_player;
        adapter.reset_stage_counters(start_stage.saturating_sub(1).min(5));
        adapter
    }

    /// Encodes a Life Force observation centered on `seat` (`0` = P1 Vic Viper,
    /// `1` = P2 Lord British) directly from CPU RAM.
    pub fn encode_ram_into(
        &self,
        ram: &[u8],
        seat: usize,
        _tick: u64,
        prev_controls: LifeForceControls,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        Self::encode_seat_ram_into(ram, seat, prev_controls, Some(&self.velocities), out)
    }

    fn encode_seat_ram_into(
        ram: &[u8],
        seat: usize,
        prev_controls: LifeForceControls,
        velocities: Option<&VelocityTracker>,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        if ram.len() < 0x0800 {
            return Err("Life Force RAM buffer too small");
        }
        let seat = seat.min(1);
        let other_seat = 1 - seat;
        let is_vertical = ram[ADDR_IS_VERTICAL] != 0;
        let scroll_locked = ram[ADDR_SCROLL_LOCKED] != 0;
        let stage = ram[ADDR_STAGE].min(5);
        let grid = build_terrain_grid(ram);

        let origin = if is_seat_active(ram, seat) {
            screen_to_world(
                ram[ADDR_PLAYER_X_BASE + seat],
                ram[ADDR_PLAYER_Y_BASE + seat],
            )
        } else if is_vertical {
            Vec2::new(128.0, 80.0)
        } else {
            Vec2::new(64.0, 128.0)
        };
        let velocity = velocities.map_or(Vec2::ZERO, |v| v.player_vel[seat]);

        let boss = read_boss_state(ram);
        let mut objects: Vec<NesObject> = Vec::with_capacity(32);

        // Emit active boss weakpoint target as ClockExit (masked by C3Lesion::NoGoal).
        if let Some(b) = boss {
            let bvel = velocities.map_or(Vec2::ZERO, |v| v.obj_vel[b.slot]);
            objects.push(NesObject {
                kind: ObjectKind::ClockExit,
                position: b.world_pos,
                velocity: bvel,
                radius: 16.0,
                hazard_radius: 0.0,
                hazard_enabled: false,
                active_frame: b.vulnerable,
            });
        }

        // All 17 live object slots: pickup capsules, shootable enemies, and enemy bullets/hazards.
        for i in 0..OBJECT_SLOTS {
            if ram[ADDR_OBJ_ACTIVE + i] == 0 || ram[ADDR_OBJ_SPRITE + i] == 0 {
                continue;
            }
            let otype = ram[ADDR_OBJ_TYPE + i];
            let flags = ram[ADDR_OBJ_FLAGS + i];
            let hp = ram[ADDR_OBJ_HP + i];
            let pos = screen_to_world(ram[ADDR_OBJ_X + i], ram[ADDR_OBJ_Y + i]);
            let vel = velocities.map_or(Vec2::ZERO, |v| v.obj_vel[i]);
            let skips_player_hit = (flags & 0x01) != 0;
            let skips_shot_hit = (flags & 0x80) != 0;

            if otype == OBJ_TYPE_CAPSULE {
                if !skips_player_hit {
                    objects.push(NesObject {
                        kind: ObjectKind::Planet,
                        position: pos,
                        velocity: vel,
                        radius: 8.0,
                        hazard_radius: 0.0,
                        hazard_enabled: false,
                        active_frame: true,
                    });
                }
            } else if !skips_player_hit {
                let is_indestructible = skips_shot_hit || hp >= 0xf0;
                objects.push(NesObject {
                    kind: if is_indestructible {
                        ObjectKind::Sun
                    } else {
                        ObjectKind::OtherSolid
                    },
                    position: pos,
                    velocity: vel,
                    radius: if is_indestructible { 6.0 } else { 10.0 },
                    hazard_radius: if is_indestructible { 10.0 } else { 12.0 },
                    hazard_enabled: true,
                    active_frame: true,
                });
            }
        }

        // Global Option slots (trailing ally Options = ClockEntrance; drifting reclaimable = Planet).
        for y in 0..2 {
            let opt_state = ram[ADDR_OPTION_STATE_BASE + y];
            if opt_state == 0 {
                continue;
            }
            let pos = screen_to_world(ram[ADDR_OPTION_X_BASE + y], ram[ADDR_OPTION_Y_BASE + y]);
            let is_reclaimable = opt_state >= 2;
            objects.push(NesObject {
                kind: if is_reclaimable {
                    ObjectKind::Planet
                } else {
                    ObjectKind::ClockEntrance
                },
                position: pos,
                velocity: Vec2::ZERO,
                radius: 7.0,
                hazard_radius: 0.0,
                hazard_enabled: false,
                active_frame: ((ram[ADDR_OPTION_OWNER_BASE + y] >> 7) as usize) == seat,
            });
        }

        // Co-op partner ship marker when 2P mode is active and partner is flying.
        let partner_alive = is_two_player_mode(ram) && is_seat_active(ram, other_seat);
        let partner_pos = if partner_alive {
            let ppos = screen_to_world(
                ram[ADDR_PLAYER_X_BASE + other_seat],
                ram[ADDR_PLAYER_Y_BASE + other_seat],
            );
            let pvel = velocities.map_or(Vec2::ZERO, |v| v.player_vel[other_seat]);
            objects.push(NesObject {
                kind: ObjectKind::ClockEntrance,
                position: ppos,
                velocity: pvel,
                radius: 8.0,
                hazard_radius: 0.0,
                hazard_enabled: false,
                active_frame: true,
            });
            Some(ppos)
        } else {
            None
        };

        // Goal points to active boss weakpoint when present, else forward along scroll axis.
        let (goal_pos, goal_vel) = if let Some(b) = boss {
            (
                b.world_pos,
                velocities.map_or(Vec2::ZERO, |v| v.obj_vel[b.slot]),
            )
        } else if is_vertical {
            (Vec2::new(128.0, 212.0), Vec2::ZERO)
        } else {
            (Vec2::new(224.0, 128.0), Vec2::ZERO)
        };

        let speed_lvl = ram[ADDR_SPEED_BASE + seat].min(10);
        let shield_hp = ram[ADDR_SHIELD_BASE + seat].min(5);
        // Exact per-axis speed from ROM table `$C5B2`: 1.25 + 0.25 * speed_lvl px/frame.
        let top_speed = 75.0 + f32::from(speed_lvl) * 15.0;
        let stage_target = STAGE_SCROLL_TARGET_PX[stage as usize].max(1) as f32;
        let stage_progress = (stage_scroll_px(ram) as f32 / stage_target).clamp(0.0, 1.0);
        // Gameplay-derived remaining time (identical across all 9 tiers and live play so
        // deploying a single-stage champion into gauntlets/full-game/live play sees the exact
        // same input distribution): timed scroll-lock waves report their countdown; normal
        // autoscroll reports remaining stage scroll fraction scaled to 180 s.
        let wave_timer = ram[ADDR_WAVE_TIMER];
        let remaining_seconds = if scroll_locked && boss.is_none() && wave_timer > 0 {
            let frames_per_tick = if stage == 1 { 16.0 } else { 8.0 };
            f32::from(wave_timer) * frames_per_tick / 60.0
        } else {
            (1.0 - stage_progress) * 180.0
        };
        let self_state = NesSelfState {
            origin,
            velocity,
            goal: goal_pos,
            goal_velocity: goal_vel,
            gravity: Vec2::ZERO,
            remaining_seconds,
            health_fraction: if is_seat_active(ram, seat) { 1.0 } else { 0.0 },
            grounded: false,
            energy_fraction: f32::from(shield_hp) / 5.0,
            body_length: LIFE_FORCE_BODY_LENGTH_PX,
            sensor_range: NES_SENSOR_RANGE_PX,
            width: 14.0,
            height: 12.0,
            top_speed,
            jump_height: 0.0,
            can_run: true,
            can_dive: true,
            prev_controls: CreatureControls::default(),
        };

        encode_tile_grid_observation(&self_state, &grid, &objects, out)?;
        // Populate `self_goal[27..31]` explicitly in Life Force's 4-slot action order
        // (`move_x`, `move_y`, `fire`, `power_up`) so signed vertical input is preserved.
        out.self_goal[27] = (f32::from(prev_controls.move_x_milli) / 1000.0).clamp(-1.0, 1.0);
        out.self_goal[28] = (f32::from(prev_controls.move_y_milli) / 1000.0).clamp(-1.0, 1.0);
        out.self_goal[29] = f32::from(prev_controls.fire);
        out.self_goal[30] = f32::from(prev_controls.power_up);

        // Populate the 18 Life Force extras (matching LIFE_FORCE_EXTRA_FEATURES).
        let scroll_speed_px_per_frame = if scroll_locked {
            0.0
        } else {
            f32::from(ram[ADDR_SCROLL_SPEED_HI]) + f32::from(ram[ADDR_SCROLL_SPEED_LO]) / 256.0
        };
        let power_cursor = ram[ADDR_POWER_CURSOR_BASE + seat].min(6);
        let power_available = is_power_slot_available(ram, seat);
        let missile_lvl = ram[ADDR_MISSILE_BASE + seat].min(2);
        let weapon = ram[ADDR_WEAPON_BASE + seat] & 0x0f;
        let weapon_ripple = if weapon == 1 { 1.0 } else { 0.0 };
        let weapon_laser = match weapon {
            2 => 0.5,
            3 => 1.0,
            _ => 0.0,
        };
        let option_count = ram[ADDR_OPTION_COUNT_BASE + seat].min(2);
        let invuln = ram[ADDR_INVULN_BASE + seat];
        let (boss_active, boss_hp_fraction) = match boss {
            Some(b) => (
                1.0,
                (b.remaining_hp as f32 / b.max_hp.max(1) as f32).clamp(0.0, 1.0),
            ),
            None => (0.0, 0.0),
        };
        let sensor_range = NES_SENSOR_RANGE_PX;
        let (partner_dx, partner_dy) = match partner_pos {
            Some(ppos) => {
                let d = (ppos - origin) / sensor_range;
                (d.x.clamp(-1.0, 1.0), d.y.clamp(-1.0, 1.0))
            }
            None => (0.0, 0.0),
        };

        out.lf_extras = [0.0; LIFE_FORCE_EXTRA_FEATURES.len()];
        out.lf_extras[0] = if is_vertical { 1.0 } else { 0.0 };
        out.lf_extras[1] = if scroll_locked { 1.0 } else { 0.0 };
        out.lf_extras[2] = (scroll_speed_px_per_frame / 4.0).clamp(0.0, 1.0);
        out.lf_extras[3] = stage_progress;
        out.lf_extras[4] = f32::from(power_cursor) / 6.0;
        out.lf_extras[5] = if power_available { 1.0 } else { 0.0 };
        out.lf_extras[6] = f32::from(speed_lvl) / 10.0;
        out.lf_extras[7] = f32::from(missile_lvl) / 2.0;
        out.lf_extras[8] = weapon_ripple;
        out.lf_extras[9] = weapon_laser;
        out.lf_extras[10] = f32::from(option_count) / 2.0;
        out.lf_extras[11] = f32::from(shield_hp) / 5.0;
        out.lf_extras[12] = (f32::from(invuln) / 128.0).clamp(0.0, 1.0);
        out.lf_extras[13] = boss_active;
        out.lf_extras[14] = boss_hp_fraction;
        out.lf_extras[15] = if partner_alive { 1.0 } else { 0.0 };
        out.lf_extras[16] = partner_dx;
        out.lf_extras[17] = partner_dy;
        Ok(())
    }
}

impl NesGameAdapter for LifeForceAdapter {
    fn name(&self) -> &'static str {
        "nes-life-force"
    }

    fn body_length_px(&self) -> f32 {
        LIFE_FORCE_BODY_LENGTH_PX
    }

    fn visible_crop(&self) -> NativeVideoCrop {
        LIFE_FORCE_VISIBLE_CROP
    }

    fn max_ticks(&self) -> u64 {
        self.max_ticks
    }

    fn default_action(&self) -> CreatureAction {
        CreatureAction::LifeForce(LifeForceControls::default())
    }

    fn supports_second_seat(&self) -> bool {
        self.two_player
    }

    fn boot_cache_key(&self, _seed: u64, variant: u8) -> u64 {
        (u64::from(self.start_stage) << 8)
            | (u64::from(self.two_player) << 4)
            | u64::from(variant & 1)
    }

    fn controls_to_buttons(&self, action: CreatureAction) -> ControllerButtons {
        match action {
            CreatureAction::LifeForce(c) => controls_to_nes_buttons(c),
            _ => ControllerButtons::NONE,
        }
    }

    fn boot_to_gameplay(
        &self,
        machine: &mut NesMachine,
        _seed: u64,
        variant: u8,
    ) -> Result<(), String> {
        let mut seq = 1_u64;
        let mut step = |m: &mut NesMachine, p1: ControllerButtons| -> Result<(), String> {
            let input = FrameInput::new(seq, [p1, ControllerButtons::NONE]);
            seq += 1;
            m.run_frame_with_input(input)
                .map(|_| ())
                .map_err(|e| format!("Life Force boot frame error: {e}"))
        };

        // 1. Wait for Title Screen ($18 == 1).
        let mut frames = 0;
        while frames < BOOT_MAX_FRAMES && machine.bus().ram()[ADDR_GAME_MODE] != 1 {
            step(machine, ControllerButtons::NONE)?;
            frames += 1;
        }
        if machine.bus().ram()[ADDR_GAME_MODE] != 1 {
            return Err("Life Force did not reach title screen".into());
        }

        // Deterministic phase offset between variant 0 and variant 1.
        let settle = 10 + usize::from(variant & 1) * 7;
        for _ in 0..settle {
            step(machine, ControllerButtons::NONE)?;
            frames += 1;
        }

        // 2. Select 2P mode if requested ($22 == 1 via SELECT pulse).
        if self.two_player {
            let mut tries = 0;
            while frames < BOOT_MAX_FRAMES
                && machine.bus().ram()[ADDR_TITLE_CURSOR] != 1
                && tries < 8
            {
                step(machine, ControllerButtons::SELECT)?;
                step(machine, ControllerButtons::NONE)?;
                step(machine, ControllerButtons::NONE)?;
                frames += 3;
                tries += 1;
            }
            if machine.bus().ram()[ADDR_TITLE_CURSOR] != 1 {
                return Err("Life Force failed to select 2P mode on title screen".into());
            }
        }

        // 3. Press START to launch game ($18 leaves 1).
        let mut start_tries = 0;
        while frames < BOOT_MAX_FRAMES
            && machine.bus().ram()[ADDR_GAME_MODE] == 1
            && start_tries < 12
        {
            step(machine, ControllerButtons::START)?;
            step(machine, ControllerButtons::START)?;
            step(machine, ControllerButtons::NONE)?;
            step(machine, ControllerButtons::NONE)?;
            frames += 4;
            start_tries += 1;
        }
        if machine.bus().ram()[ADDR_GAME_MODE] == 1 {
            return Err("Life Force did not leave title screen after START".into());
        }

        // 4. For direct starts on Stages 2–6, write $0030 once right before $FA0D loads the stage.
        let target_stage = self.start_stage.saturating_sub(1).min(5);
        let mut stage_patched = target_stage == 0;
        while frames < BOOT_MAX_FRAMES {
            if !stage_patched
                && machine.bus().ram()[ADDR_GAME_MODE] == 5
                && machine.bus().ram()[ADDR_STAGE_SUBSTATE] == 0
            {
                machine.bus_mut().ram_mut()[ADDR_STAGE] = target_stage;
                stage_patched = true;
            }
            let ram = machine.bus().ram();
            let p1_ready = is_seat_active(ram, 0);
            let p2_ready = !self.two_player || is_seat_active(ram, 1);
            if ram[ADDR_GAME_MODE] == 5
                && ram[ADDR_STAGE_SUBSTATE] == 3
                && ram[ADDR_STAGE_CLEAR] == 0
                && p1_ready
                && p2_ready
            {
                break;
            }
            step(machine, ControllerButtons::NONE)?;
            frames += 1;
        }

        let ram = machine.bus().ram();
        if !is_ram_gameplay_active(ram) {
            return Err(format!(
                "Life Force did not enter active gameplay within {BOOT_MAX_FRAMES} frames \
                 (mode={}, sub={}, stage={}, p1={}, p2={})",
                ram[ADDR_GAME_MODE],
                ram[ADDR_STAGE_SUBSTATE],
                ram[ADDR_STAGE],
                ram[ADDR_PLAYER_STATE_BASE],
                ram[ADDR_PLAYER_STATE_BASE + 1],
            ));
        }
        if ram[ADDR_STAGE] != target_stage {
            return Err(format!(
                "Life Force booted into stage {} instead of expected stage {target_stage}",
                ram[ADDR_STAGE]
            ));
        }
        let expected_vertical = target_stage & 1;
        if ram[ADDR_IS_VERTICAL] != expected_vertical {
            return Err(format!(
                "Life Force stage {} orientation mismatch: $40={}, expected {expected_vertical}",
                target_stage + 1,
                ram[ADDR_IS_VERTICAL]
            ));
        }
        if (ram[ADDR_TWO_PLAYER] != 0) != self.two_player {
            return Err(format!(
                "Life Force player mode mismatch: $1D={}, expected two_player={}",
                ram[ADDR_TWO_PLAYER], self.two_player
            ));
        }
        if ram[ADDR_KONAMI_CODE] != 0 {
            return Err("Life Force booted with unexpected Konami code state".into());
        }
        Ok(())
    }

    fn is_gameplay_active(&self, machine: &NesMachine) -> bool {
        is_ram_gameplay_active(machine.bus().ram())
    }

    fn menu_override_buttons(
        &mut self,
        machine: &mut NesMachine,
        _tick: u64,
    ) -> Option<ControllerButtons> {
        // Release both controllers during inactive stage-clear, loading, and fly-in frames
        // so training, replay, and live play share identical transition timing and neither
        // ship cuts automatic fly-in short with stale held directions.
        (!is_ram_gameplay_active(machine.bus().ram())).then_some(ControllerButtons::NONE)
    }

    fn reset_episode_tracker(&mut self, machine: &NesMachine) {
        self.reset_episode_tracker_from_ram(machine.bus().ram());
    }

    fn update_after_step(
        &mut self,
        machine: &NesMachine,
        tick: u64,
        _action: CreatureAction,
    ) -> DuckProgress {
        self.update_after_step_from_ram(machine.bus().ram(), tick)
    }

    fn observe_into(
        &self,
        machine: &NesMachine,
        tick: u64,
        prev_action: CreatureAction,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        self.observe_seat_into(machine, 0, tick, prev_action, out)
    }

    fn observe_seat_into(
        &self,
        machine: &NesMachine,
        seat: usize,
        tick: u64,
        prev_action: CreatureAction,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let prev = match prev_action {
            CreatureAction::LifeForce(c) => c,
            _ => LifeForceControls::default(),
        };
        self.encode_ram_into(machine.bus().ram(), seat, tick, prev, out)
    }

    fn secondary_posture(&self, machine: &NesMachine) -> bool {
        let ram = machine.bus().ram();
        ram.len() >= 0x0800
            && (ram[ADDR_WEAPON_BASE] != 0
                || ram[ADDR_SHIELD_BASE] != 0
                || ram[ADDR_OPTION_COUNT_BASE] != 0)
    }

    fn tick_sample(&self, machine: &NesMachine) -> Option<CreatureTickSample> {
        let ram = machine.bus().ram();
        if ram.len() < 0x0800 || !is_seat_active(ram, 0) {
            return None;
        }
        let pos = screen_to_world(ram[ADDR_PLAYER_X_BASE], ram[ADDR_PLAYER_Y_BASE]);
        let vel = self.velocities.player_vel[0];
        let goal = if let Some(b) = read_boss_state(ram) {
            b.world_pos
        } else if ram[ADDR_IS_VERTICAL] != 0 {
            Vec2::new(128.0, 212.0)
        } else {
            Vec2::new(224.0, 128.0)
        };
        Some(CreatureTickSample {
            position: pos,
            velocity: vel,
            goal,
            radius: 6.0,
            grounded: false,
            ledge_attached: self.secondary_posture(machine),
            wall_jumps: 0,
            wall_slide_ticks: 0,
            wall_sliding: false,
            blast_knocks: 0,
        })
    }

    fn viewer_goal_overlay(&self, machine: &NesMachine) -> ViewerGoalOverlay {
        let mut overlay = ViewerGoalOverlay::empty_native();
        let ram = machine.bus().ram();
        if ram.len() < 0x0800 || !is_ram_gameplay_active(ram) {
            return overlay;
        }
        if let Some(boss) = read_boss_state(ram) {
            let sx = boss.world_pos.x;
            let sy = 240.0 - boss.world_pos.y;
            let crop = self.visible_crop();
            if (crop.x as f32..=(crop.x + crop.width) as f32).contains(&sx)
                && (crop.y as f32..=(crop.y + crop.height) as f32).contains(&sy)
            {
                overlay.markers.push(ViewerGoalMarker::active(sx, sy));
            }
        }
        overlay
    }

    fn scripted_controls(&self, machine: &NesMachine) -> CreatureAction {
        self.scripted_controls_for_seat(machine, 0)
    }

    fn scripted_controls_for_seat(&self, machine: &NesMachine, seat: usize) -> CreatureAction {
        let ram = machine.bus().ram();
        if ram.len() < 0x0800 || !is_seat_active(ram, seat) {
            return CreatureAction::LifeForce(LifeForceControls::default());
        }
        let seat = seat.min(1);
        let sx = f32::from(ram[ADDR_PLAYER_X_BASE + seat]);
        let sy = f32::from(ram[ADDR_PLAYER_Y_BASE + seat]);
        let is_vertical = ram[ADDR_IS_VERTICAL] != 0;
        let frame = ram[0x001a];

        // 1. Choose a safe steering target away from solid terrain ahead and nearby threats.
        let mut steer_x = 0.0_f32;
        let mut steer_y = 0.0_f32;

        // Keep comfortably away from screen edges; seat 0 and seat 1 offset slightly in 2P.
        let pref_x = if is_vertical {
            if self.two_player {
                if seat == 0 { 104.0 } else { 152.0 }
            } else {
                128.0
            }
        } else {
            68.0
        };
        let pref_y = if is_vertical {
            152.0
        } else if self.two_player {
            if seat == 0 { 84.0 } else { 132.0 }
        } else {
            108.0
        };
        steer_x += (pref_x - sx) * 0.03;
        steer_y += (sy - pref_y) * 0.03; // Y-up!

        // Check solid terrain tiles around and ahead of ship, push away from walls.
        for dy in [-24_i32, -16, -8, 0, 8, 16, 24] {
            for dx in [-16_i32, -8, 0, 8, 16, 24, 32, 40] {
                let px = sx as i32 + if is_vertical { dy } else { dx };
                let py = sy as i32 + if is_vertical { -dx } else { dy };
                if !(0..256).contains(&px) || !(8..200).contains(&py) {
                    continue;
                }
                if is_screen_pixel_solid(ram, px as u8, py as u8) {
                    let rx = sx - px as f32;
                    let ry = (py as f32) - sy; // Y-up away vector
                    let d2 = (rx * rx + ry * ry).max(16.0);
                    let w = 90.0 / d2;
                    steer_x += rx * w;
                    steer_y += ry * w;
                }
            }
        }

        // Dodge nearby hostile objects / bullets; gently attract to safe nearby capsules.
        let mut enemy_present = false;
        for i in 0..OBJECT_SLOTS {
            if ram[ADDR_OBJ_ACTIVE + i] == 0 || ram[ADDR_OBJ_SPRITE + i] == 0 {
                continue;
            }
            let otype = ram[ADDR_OBJ_TYPE + i];
            let flags = ram[ADDR_OBJ_FLAGS + i];
            if (flags & 0x01) != 0 {
                continue;
            }
            let ox = f32::from(ram[ADDR_OBJ_X + i]);
            let oy = f32::from(ram[ADDR_OBJ_Y + i]);
            let rx = sx - ox;
            let ry = oy - sy; // Y-up away vector
            let dist = (rx * rx + ry * ry).sqrt().max(1.0);
            if otype == OBJ_TYPE_CAPSULE {
                if dist < 96.0 {
                    steer_x -= (rx / dist) * 0.7;
                    steer_y -= (ry / dist) * 0.7;
                }
            } else {
                enemy_present = true;
                if dist < 56.0 {
                    let rep = (56.0 - dist) / 14.0;
                    steer_x += (rx / dist) * rep;
                    steer_y += (ry / dist) * rep;
                }
            }
        }

        // Align with active boss weakpoint when safe.
        if let Some(boss) = read_boss_state(ram) {
            enemy_present = true;
            let bx = boss.world_pos.x;
            let by_screen = LF_SCREEN_H - boss.world_pos.y;
            if is_vertical {
                steer_x += (bx - sx).clamp(-24.0, 24.0) * 0.05;
            } else {
                steer_y += (sy - by_screen).clamp(-24.0, 24.0) * 0.05;
            }
        }

        // Clamp against screen borders.
        if sx <= STAGE_PLAY_MIN_X + 8.0 {
            steer_x = steer_x.max(0.5);
        } else if sx >= STAGE_PLAY_MAX_X - 8.0 {
            steer_x = steer_x.min(-0.5);
        }
        if sy <= STAGE_PLAY_MIN_Y + 8.0 {
            steer_y = steer_y.min(-0.5);
        } else if sy >= STAGE_PLAY_MAX_Y - 8.0 {
            steer_y = steer_y.max(0.5);
        }

        let move_x_milli = (steer_x.clamp(-1.0, 1.0) * 1000.0).round() as i16;
        let move_y_milli = (steer_y.clamp(-1.0, 1.0) * 1000.0).round() as i16;

        // 2. Smart Gradius power-up purchasing (A rising edge).
        let cursor = ram[ADDR_POWER_CURSOR_BASE + seat];
        let speed_lvl = ram[ADDR_SPEED_BASE + seat];
        let missile_lvl = ram[ADDR_MISSILE_BASE + seat];
        let weapon = ram[ADDR_WEAPON_BASE + seat] & 0x0f;
        let shield = ram[ADDR_SHIELD_BASE + seat];
        let want_buy = is_power_slot_available(ram, seat)
            && match cursor {
                1 => speed_lvl < 2,
                2 => missile_lvl < 2,
                3 => weapon == 0,
                4 => weapon < 2,
                5 => true, // Option!
                6 => shield < 3,
                _ => false,
            };
        let power_up = want_buy && (frame & 1) == 0;

        // 3. Fire: hold for Laser, rapid pulse for Normal/Ripple when targets are present.
        let fire = if weapon >= 2 {
            enemy_present || (frame & 3) != 0
        } else {
            (frame & 1) == 0
        };

        CreatureAction::LifeForce(LifeForceControls {
            move_x_milli,
            move_y_milli,
            fire,
            power_up,
        })
    }
}
