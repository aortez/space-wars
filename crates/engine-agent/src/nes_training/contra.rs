//! `NesGameAdapter` for user-supplied NTSC US *Contra* (Mapper 2 / UxROM) ROMs.
//!
//! No copyrighted ROM bytes are bundled in the repository. Callers supply their
//! own NTSC *Contra* `.nes` file via `--rom <PATH>`, `SPACEWARS_NES_CONTRA_ROM`,
//! or the Space-Wars `<config-dir>/roms/` library.
//!
//! Standard US NTSC *Contra* RAM map used (read-only during gameplay; for
//! non-Stage-1 direct starts only, `$0030` `CURRENT_LEVEL` is written once when
//! `GAME_ROUTINE_INDEX == 5 && LEVEL_ROUTINE_INDEX == 0` right before Contra's
//! own `level_routine_00` reads the stage header; `ContraStage1` and
//! `ContraFullGame` boot completely cold with zero RAM writes):
//! - `$0018`: `GAME_ROUTINE_INDEX` (`0..=3` intro/demo, `4` init, `5` gameplay, `6` ending)
//! - `$0025`: `PAUSE_STATE` (`0` active, `1` paused)
//! - `$002C`: `LEVEL_ROUTINE_INDEX` (`0` header load, `4` active play, `8..=9` boss clear)
//! - `$0030`: `CURRENT_LEVEL` (`0..=7` for Stages 1..=8)
//! - `$0032`: `P1_NUM_LIVES` (extra lives remaining; `0` on last life)
//! - `$0037`: `INDOOR_SCREEN_CLEARED` (`0` locked, non-zero electric barrier down)
//! - `$0038`: `P1_GAME_OVER_STATUS` (`0` active, `1` game over)
//! - `$003B`: `BOSS_DEFEATED_FLAG` (`0` alive, non-zero stage boss defeated)
//! - `$0040`: `LEVEL_LOCATION_TYPE` (`0` outdoor, `1` indoor base, `0x80` indoor boss/advance)
//! - `$0041`: `LEVEL_SCROLLING_TYPE` (`0` horizontal/indoor, `1` vertical Stage 3 Waterfall)
//! - `$0058`: `LEVEL_STOP_SCROLL` (`0xFF` once boss auto-scroll starts)
//! - `$0064` / `$0065`: `LEVEL_SCREEN_NUMBER` and `LEVEL_SCREEN_SCROLL_OFFSET`
//! - `$0073`: `INDOOR_SCROLL` (`0` idle, non-zero room transition)
//! - `$0075` / `$0076`: `AUTO_SCROLL_TIMER_00` / `AUTO_SCROLL_TIMER_01`
//! - `$0085` / `$0086`: `BOSS_SCREEN_ENEMIES_DESTROYED` / `WALL_CORE_REMAINING`
//! - `$0090`: `PLAYER_STATE` (`0` drop-in, `1` active, `2` dead, `3` locked)
//! - `$0098` / `$00D4`: P1 horizontal fast velocity and moving-platform boost
//! - `$00A0` / `$00A4` / `$00B6`: jump status, edge fall code, standing-on-enemy flag
//! - `$00AA`: `P1_CURRENT_WEAPON` (low nibble: `0` Rifle, `1` M, `2` F, `3` S, `4` L; bit 4: Rapid `R`)
//! - `$00AE` / `$00B0`: new-life and Barrier (`B`) invincibility timers
//! - `$00B2` / `$00B4` / `$00BC` / `$00C2` / `$00D0`: water state, death flag, posture, aim dir, indoor advance
//! - `$00C4` / `$00C6`: P1 vertical fractional and integer velocity (+down)
//! - `$00FC` / `$00FD` / `$00FF`: `VERTICAL_SCROLL`, `HORIZONTAL_SCROLL`, `PPUCTRL_SETTINGS`
//! - `$030A..$0319` / `$031A` / `$0324..$0333` / `$0334` / `$033E..$034D`: P1 & 16 enemy sprites/positions
//! - `$0388..$0457`: 16 player bullet slots, positions, velocities, owner
//! - `$04B8..$05F7`: 16 enemy routines, velocities, types, HP, collision flags (`$0598`), `VAR_1`/`VAR_4`
//! - `$0680..$06FF`: live 2-nametable 2-bit `BG_COLLISION_DATA` (`0` empty, `1` floor, `2` water, `3` solid)

use super::{
    NesGameAdapter,
    polar::{
        MAX_TILE_GRID_ROWS, NES_SENSOR_RANGE_PX, NesObject, NesSelfState, SolidBox, TileGrid,
        encode_observation, encode_tile_grid_with_boxes_observation,
    },
};
use crate::creature_task::{CreatureAction, CreatureTickSample};
use engine_common::{
    ClockDuckOutcome, NativeVideoCrop, NesContraCoursePattern, ViewerGoalMarker, ViewerGoalOverlay,
    brain_controls::{ContraControls, CreatureControls},
};
use engine_core::Vec2;
use engine_nes::{
    CartridgeIdentity, CartridgeImage, ControllerButtons, FRAME_HEIGHT, FRAME_WIDTH, FrameInput,
    NesMachine,
};
use engine_rapier::world::polar::policy::{CONTRA_EXTRA_FEATURES, CreatureObservation, ObjectKind};
use scenario_clock::duck_training::DuckProgress;
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, RwLock},
};

pub const ENV_CONTRA_ROM: &str = "SPACEWARS_NES_CONTRA_ROM";
pub const CONTRA_BODY_LENGTH_PX: f32 = 24.0;
const CONTRA_TILE_PX: f32 = 16.0;
const CONTRA_GRID_COLS: usize = 17;
const CONTRA_GRID_ROWS: usize = 15;
const CONTRA_SCREEN_W: f32 = FRAME_WIDTH as f32;
const CONTRA_SCREEN_H: f32 = FRAME_HEIGHT as f32;
const CONTRA_CHECKPOINT_PX: u32 = 512;
const CONTRA_SUB_MILESTONE_PX: u32 = 128;
const CONTRA_BOSS_PROGRESS_PX: u32 = 512;
const MAX_ROM_BYTES: u64 = 16 * 1024 * 1024;
const BOOT_MAX_FRAMES: usize = 900;
pub const HANDOVER_FRAMES: usize = 4;

pub const CONTRA_VISIBLE_CROP: NativeVideoCrop = NativeVideoCrop {
    x: 0,
    y: 8,
    width: FRAME_WIDTH as u32,
    height: (FRAME_HEIGHT - 16) as u32,
};

// Zero-page and RAM addresses (US NTSC Contra).
const ADDR_GAME_ROUTINE: usize = 0x0018;
const ADDR_PAUSE_STATE: usize = 0x0025;
const ADDR_LEVEL_ROUTINE: usize = 0x002c;
const ADDR_WEAPON_STRENGTH: usize = 0x002f;
const ADDR_CURRENT_LEVEL: usize = 0x0030;
const ADDR_P1_LIVES: usize = 0x0032;
const ADDR_INDOOR_CLEARED: usize = 0x0037;
const ADDR_P1_GAME_OVER: usize = 0x0038;
const ADDR_BOSS_DEFEATED: usize = 0x003b;
const ADDR_LOCATION_TYPE: usize = 0x0040;
const ADDR_SCROLLING_TYPE: usize = 0x0041;
const ADDR_STOP_SCROLL: usize = 0x0058;
const ADDR_SCREEN_NUMBER: usize = 0x0064;
const ADDR_SCROLL_OFFSET: usize = 0x0065;
const ADDR_INDOOR_SCROLL: usize = 0x0073;
const ADDR_AUTO_SCROLL_0: usize = 0x0075;
const ADDR_AUTO_SCROLL_1: usize = 0x0076;
const ADDR_BOSS_DESTROYED_COUNT: usize = 0x0085;
const ADDR_WALL_CORE_REMAINING: usize = 0x0086;
const ADDR_WALL_PLATING_DESTROYED: usize = 0x0087;
const ADDR_PLAYER_STATE: usize = 0x0090;
const ADDR_PLAYER_VX: usize = 0x0098;
const ADDR_PLAYER_JUMP_STATUS: usize = 0x00a0;
const ADDR_EDGE_FALL_CODE: usize = 0x00a4;
const ADDR_P1_WEAPON: usize = 0x00aa;
const ADDR_NEW_LIFE_INVINCIBLE: usize = 0x00ae;
const ADDR_BARRIER_INVINCIBLE: usize = 0x00b0;
const ADDR_WATER_STATE: usize = 0x00b2;
const ADDR_PLAYER_DEATH_FLAG: usize = 0x00b4;
const ADDR_PLAYER_ON_ENEMY: usize = 0x00b6;
const ADDR_PLAYER_POSTURE: usize = 0x00bc;
const ADDR_PLAYER_AIM_DIR: usize = 0x00c2;
const ADDR_PLAYER_VY_FRACT: usize = 0x00c4;
const ADDR_PLAYER_VY_FAST: usize = 0x00c6;
const ADDR_INDOOR_PLAYER_JUMP_FLAG: usize = 0x00ca;
const ADDR_INDOOR_ADV_FLAG: usize = 0x00d0;
const ADDR_PLAYER_VX_BOOST: usize = 0x00d4;
const ADDR_VERTICAL_SCROLL: usize = 0x00fc;
const ADDR_HORIZONTAL_SCROLL: usize = 0x00fd;
const ADDR_PPUCTRL: usize = 0x00ff;

const ADDR_PLAYER_Y: usize = 0x031a;
const ADDR_ENEMY_Y: usize = 0x0324;
const ADDR_PLAYER_X: usize = 0x0334;
const ADDR_ENEMY_X: usize = 0x033e;

const ADDR_PBULLET_SLOT: usize = 0x0388;
const ADDR_PBULLET_Y: usize = 0x03b8;
const ADDR_PBULLET_X: usize = 0x03c8;
const ADDR_PBULLET_VY_FRACT: usize = 0x03d8;
const ADDR_PBULLET_VX_FRACT: usize = 0x03e8;
const ADDR_PBULLET_VY_FAST: usize = 0x03f8;
const ADDR_PBULLET_VX_FAST: usize = 0x0408;
const ADDR_PBULLET_OWNER: usize = 0x0448;

const ADDR_ENEMY_ROUTINE: usize = 0x04b8;
const ADDR_ENEMY_VY_FAST: usize = 0x04e8;
const ADDR_ENEMY_VY_FRACT: usize = 0x04f8;
const ADDR_ENEMY_VX_FAST: usize = 0x0508;
const ADDR_ENEMY_VX_FRACT: usize = 0x0518;
const ADDR_ENEMY_TYPE: usize = 0x0528;
const ADDR_ENEMY_HP: usize = 0x0578;
const ADDR_ENEMY_STATE_WIDTH: usize = 0x0598;
const ADDR_ENEMY_VAR_1: usize = 0x05b8;
const ADDR_ENEMY_VAR_4: usize = 0x05e8;

const ADDR_BG_COLLISION_DATA: usize = 0x0680;

// Level 1 header signature bytes (`LEVEL_ALT_GRAPHICS_POS` through `LEVEL_PALETTE_CYCLE_INDEXES`)
// unique to US NTSC Contra's Bank 2 `level_1_header`.
const CONTRA_US_LEVEL1_HEADER_SIG: [u8; 8] = [0x0b, 0x06, 0xf9, 0xff, 0x05, 0x08, 0x05, 0x08];

static REGISTERED_ROM: OnceLock<RwLock<Option<Arc<CartridgeImage>>>> = OnceLock::new();

fn rom_slot() -> &'static RwLock<Option<Arc<CartridgeImage>>> {
    REGISTERED_ROM.get_or_init(|| RwLock::new(None))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NesContraCase {
    pub seed: u64,
    pub pattern: NesContraCoursePattern,
    /// Selects a second deterministic title-screen Start timing phase so paired
    /// fitness checks robustness across frame-parity/RNG alignment.
    pub entrance_right: bool,
    pub width: u16,
    pub height: u16,
}

impl NesContraCase {
    pub const fn seeded(seed: u64, pattern: NesContraCoursePattern, entrance_right: bool) -> Self {
        Self {
            seed,
            pattern,
            entrance_right,
            width: CONTRA_VISIBLE_CROP.width as u16,
            height: CONTRA_VISIBLE_CROP.height as u16,
        }
    }

    pub const fn visit_ticks(self) -> u64 {
        self.pattern.visit_ticks()
    }

    pub const fn start_stage(self) -> u8 {
        self.pattern.start_stage(self.seed)
    }
}

/// Canonical identity fingerprint (`<byte_len>:<fnv1a64_hex>`) persisted in
/// `TrainerConfig::rom_identity` so resume and remote heads verify they hold
/// the exact same ROM revision.
pub fn format_rom_identity(identity: CartridgeIdentity) -> String {
    format!("{}:{:016x}", identity.byte_len, identity.fnv1a64)
}

/// Checks that `image` matches an expected `rom_identity` fingerprint when present.
pub fn verify_rom_identity(image: &CartridgeImage, expected: &str) -> Result<(), String> {
    let actual = format_rom_identity(image.identity());
    if actual != expected {
        return Err(format!(
            "Contra ROM revision mismatch: run recorded {expected}, local ROM is {actual}"
        ));
    }
    Ok(())
}

/// Checks whether a parsed cartridge matches the US NTSC *Contra* (UxROM 128K PRG / CHR-RAM)
/// hardware profile and carries Contra's Level 1 header signature.
pub fn is_contra_cartridge(image: &CartridgeImage, _filename_hint: Option<&str>) -> bool {
    let meta = image.metadata();
    if meta.mapper != 2 || meta.prg_rom_len != 131_072 || !meta.chr_is_ram {
        return false;
    }
    image
        .prg_rom()
        .windows(CONTRA_US_LEVEL1_HEADER_SIG.len())
        .any(|w| w == CONTRA_US_LEVEL1_HEADER_SIG)
}

fn validate_contra_cartridge(image: &CartridgeImage, source: &str) -> Result<(), String> {
    if !is_contra_cartridge(image, None) {
        let meta = image.metadata();
        return Err(format!(
            "ROM {source} is not a supported US NTSC Contra cartridge \
             (expected Mapper 2 UxROM, 128 KiB PRG, CHR-RAM with Contra header signature; \
             got mapper={}, prg={} bytes, chr_ram={})",
            meta.mapper, meta.prg_rom_len, meta.chr_is_ram
        ));
    }
    Ok(())
}

/// Loads and parses an external `.nes` file without modifying any process-global ROM state.
pub fn load_rom_path(path: &Path) -> Result<Arc<CartridgeImage>, String> {
    let meta = fs::metadata(path)
        .map_err(|e| format!("Could not read Contra ROM {}: {e}", path.display()))?;
    if meta.len() > MAX_ROM_BYTES {
        return Err(format!(
            "Contra ROM {} exceeds 16 MiB limit",
            path.display()
        ));
    }
    let bytes =
        fs::read(path).map_err(|e| format!("Could not read Contra ROM {}: {e}", path.display()))?;
    let image = CartridgeImage::parse(&bytes)
        .map_err(|e| format!("Invalid NES ROM {}: {e}", path.display()))?;
    Ok(Arc::new(image))
}

/// Loads an external `.nes` file and registers it as the process-level Contra training ROM.
pub fn register_rom_path(path: &Path) -> Result<Arc<CartridgeImage>, String> {
    let arc = load_rom_path(path)?;
    register_rom_image(Arc::clone(&arc));
    Ok(arc)
}

/// Registers an already-parsed cartridge image for Contra training or tests.
pub fn register_rom_image(image: Arc<CartridgeImage>) {
    *rom_slot().write().unwrap() = Some(image);
}

/// Clears any process-registered Contra ROM override (useful in tests).
#[cfg(test)]
pub fn clear_registered_rom() {
    *rom_slot().write().unwrap() = None;
}

/// Scans `dir` for a US NTSC Contra `.nes` ROM, preferring exact identity matches.
pub fn discover_contra_rom_in_dir_matching(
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
        let hint = path.file_name().and_then(|n| n.to_str());
        if !is_contra_cartridge(&image, hint) {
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

pub fn discover_contra_rom_in_dir(dir: &Path) -> Option<Arc<CartridgeImage>> {
    discover_contra_rom_in_dir_matching(dir, None)
}

/// Resolves the Contra ROM for a specific run without mutating process-global state.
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
            validate_contra_cartridge(&image, &path.display().to_string())?;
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
            match validate_contra_cartridge(&image, source) {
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
        && let Some(matched) = check_candidate(img, "registered Contra ROM", &mut mismatch_err)
    {
        return Ok(matched);
    }
    if let Some(env_path) = env::var_os(ENV_CONTRA_ROM)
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
        && let Some(found) = discover_contra_rom_in_dir_matching(dir, expected_identity)
        && let Some(matched) = check_candidate(found, &dir.display().to_string(), &mut mismatch_err)
    {
        return Ok(matched);
    }

    if let Some(err) = mismatch_err {
        return Err(err);
    }
    Err(
        "Contra ROM not found. Pass --rom <PATH>, set SPACEWARS_NES_CONTRA_ROM, \
         or place a US NTSC Contra (.nes) ROM in your Space-Wars roms/ directory."
            .into(),
    )
}

/// Resolves the Contra ROM from (1) explicit registration, (2) `SPACEWARS_NES_CONTRA_ROM`,
/// or (3) auto-discovery in `<config-dir>/roms/`, without mutating global state.
pub fn resolve_rom() -> Result<Arc<CartridgeImage>, String> {
    resolve_rom_for_run(None, None, None)
}

/// Exact port of Contra's `bg_collision_logic` (`bank7.asm`), returning:
/// `0` = empty, `1` = one-way floor, `2` = water, `3` = solid wall.
#[inline]
pub fn bg_collision_code(ram: &[u8], screen_x: u8, screen_y: u8) -> u8 {
    if screen_y >= 0xe0 {
        return 0;
    }
    let v_scroll = ram[ADDR_VERTICAL_SCROLL];
    let (sum_y, carry_y) = screen_y.overflowing_add(v_scroll);
    // Both overflow paths into `@vert_overflow` have carry set (`adc #$0f` adds 0x10).
    let y_nt = if carry_y || sum_y >= 0xf0 {
        sum_y.wrapping_add(0x10)
    } else {
        sum_y
    };
    let h_scroll = ram[ADDR_HORIZONTAL_SCROLL];
    let (x_nt, carry_x) = screen_x.overflowing_add(h_scroll);
    let mut nt_bit = ram[ADDR_PPUCTRL] & 0x01;
    if carry_x {
        nt_bit ^= 0x01;
    }
    let row_part = (y_nt >> 2) & 0x3c;
    let col_tile = x_nt >> 4;
    let byte_offset =
        usize::from(row_part | (col_tile >> 2) | if nt_bit != 0 { 0x40 } else { 0x00 });
    let byte = ram[ADDR_BG_COLLISION_DATA + byte_offset];
    let sub_col = col_tile & 0x03;
    let shift = (3 - sub_col) * 2;
    (byte >> shift) & 0x03
}

#[inline]
fn screen_to_world_y(screen_y: f32) -> f32 {
    CONTRA_SCREEN_H - screen_y
}

#[inline]
fn fixed_vel_px_s(fast: u8, fract: u8) -> f32 {
    (f32::from(fast as i8) + f32::from(fract) / 256.0) * 60.0
}

#[inline]
fn is_spawner_or_non_entity(level: u8, enemy_type: u8) -> bool {
    match level {
        0 => enemy_type == 0x12, // Exploding Bridge (live tiles already in BG_COLLISION_DATA)
        1 | 3 => matches!(enemy_type, 0x19 | 0x1a | 0x20),
        2 => enemy_type == 0x12,                // Rock Cave spawner
        4 => matches!(enemy_type, 0x10 | 0x13), // Ice Grenade Generator / Ice Separator
        6 => matches!(enemy_type, 0x13 | 0x18), // Mining Cart / Soldier Generators
        _ => false,
    }
}

#[inline]
fn is_boss_or_objective(level: u8, enemy_type: u8) -> bool {
    match level {
        0 => enemy_type == 0x11,                       // Plated Door
        1 => matches!(enemy_type, 0x0a | 0x10 | 0x14), // Wall Plating, Boss Eye, Core
        2 => enemy_type == 0x14,                       // Dragon Mouth
        3 => matches!(enemy_type, 0x0a | 0x14 | 0x1c), // Wall Plating, Core, Godomuga
        4 => enemy_type == 0x14,                       // Alien Carrier
        5 => enemy_type == 0x13,                       // Giant Boss Soldier
        6 => enemy_type == 0x16,                       // Armored Door
        7 => enemy_type == 0x16,                       // Gomeramos King (Alien Heart)
        _ => false,
    }
}

#[inline]
fn is_indestructible_projectile(level: u8, enemy_type: u8) -> bool {
    if matches!(enemy_type, 0x01 | 0x0b | 0x0f) {
        return true;
    }
    match level {
        1 | 3 => enemy_type == 0x12,                   // Indoor Grenade
        2 => enemy_type == 0x11, // Moving Flame (Falling Rock $13 is destructible)
        4 => enemy_type == 0x11, // Ice Grenade
        5 => matches!(enemy_type, 0x10..=0x12 | 0x14), // Fire Beams, Spiked Projectile
        6 => enemy_type == 0x10, // Claw
        _ => false,
    }
}

/// Reads effective HP for an objective/boss enemy slot, accounting for Contra's
/// boss-specific HP storage (`ENEMY_VAR_1` for Boss Eye & closed Dragon Mouth,
/// `ENEMY_VAR_4` for Godomuga helmets).
#[inline]
fn effective_objective_hp(ram: &[u8], level: u8, slot: usize, enemy_type: u8) -> u16 {
    let raw_hp = ram[ADDR_ENEMY_HP + slot];
    match (level, enemy_type) {
        (1, 0x10) => u16::from(ram[ADDR_ENEMY_VAR_1 + slot]),
        (2, 0x14) => {
            if raw_hp >= 0xf0 {
                u16::from(ram[ADDR_ENEMY_VAR_1 + slot])
            } else {
                u16::from(raw_hp)
            }
        }
        (3, 0x1c) => u16::from(ram[ADDR_ENEMY_VAR_4 + slot]),
        _ => {
            if raw_hp >= 0xf0 {
                0
            } else {
                u16::from(raw_hp)
            }
        }
    }
}

/// Decodes Bill's current gun aim direction into a Y-up unit vector.
#[inline]
fn aim_unit_vector(ram: &[u8]) -> (f32, f32) {
    if ram[ADDR_LOCATION_TYPE] != 0 {
        // Indoor base levels shoot straight into the background (+Y in screen space).
        return (0.0, 1.0);
    }
    let diag = std::f32::consts::FRAC_1_SQRT_2;
    let jumping = (ram[ADDR_PLAYER_JUMP_STATUS] & 0x0f) != 0;
    match ram[ADDR_PLAYER_AIM_DIR] {
        0 | 9 => (0.0, 1.0),
        1 => (diag, diag),
        2 => (1.0, 0.0),
        3 => (diag, -diag),
        4 => {
            if jumping {
                (0.0, -1.0)
            } else {
                (1.0, 0.0)
            }
        }
        5 => {
            if jumping {
                (0.0, -1.0)
            } else {
                (-1.0, 0.0)
            }
        }
        6 => (-diag, -diag),
        7 => (-1.0, 0.0),
        8 => (-diag, diag),
        _ => (1.0, 0.0),
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct ObjectivePhaseSnapshot {
    phase1_hp: u32,
    phase1_present: bool,
    phase1_vulnerable: bool,
    phase2_hp: u32,
    phase2_present: bool,
    phase2_vulnerable: bool,
}

pub struct ContraAdapter {
    pattern: NesContraCoursePattern,
    initial_lives: u8,
    prev_level: u8,
    prev_screen: u8,
    prev_location_type: u8,
    start_scroll_px: u32,
    /// Cumulative earned progress across all completed prior stages (strictly continuous).
    completed_stages_progress_px: u32,
    /// Max scroll progress within the current stage.
    stage_max_scroll_px: u32,
    /// Cumulative boss/core progress credited within the current stage/room.
    boss_progress_px: u32,
    /// Monotonic max progress within the current stage (`stage_max_scroll_px + boss_progress_px`).
    stage_max_progress_px: u32,
    /// Phase 1 (wall plating / armor) tracking for the current indoor room or boss screen.
    phase1_seen: bool,
    phase1_peak_hp: u32,
    phase1_prev_hp: Option<u32>,
    phase1_progress_px: u32,
    prev_plating_destroyed: u8,
    /// Phase 2 (primary boss / wall core) tracking for the current indoor room or boss screen.
    phase2_peak_hp: u32,
    phase2_prev_hp: Option<u32>,
    phase2_progress_px: u32,
    /// Monotonic max progress across the entire episode.
    max_progress_px: u32,
    /// Stall progress anchor tracked relative to the current stage (`stage_max_progress_px`).
    stall_anchor_px: u32,
    active_stall_ticks: u64,
    stages_cleared: u8,
    current_stage_finished: bool,
    /// Requires observing `$003B == 0` after the new stage initializes before counting a boss clear.
    boss_flag_cleared_on_stage: bool,
    pending_new_stage_start: bool,
    cleared: bool,
}

impl ContraAdapter {
    pub fn new(pattern: NesContraCoursePattern) -> Self {
        Self {
            pattern,
            initial_lives: 2,
            prev_level: 0,
            prev_screen: 0,
            prev_location_type: 0,
            start_scroll_px: 0,
            completed_stages_progress_px: 0,
            stage_max_scroll_px: 0,
            boss_progress_px: 0,
            stage_max_progress_px: 0,
            phase1_seen: false,
            phase1_peak_hp: 0,
            phase1_prev_hp: None,
            phase1_progress_px: 0,
            prev_plating_destroyed: 0,
            phase2_peak_hp: 0,
            phase2_prev_hp: None,
            phase2_progress_px: 0,
            max_progress_px: 0,
            stall_anchor_px: 0,
            active_stall_ticks: 0,
            stages_cleared: 0,
            current_stage_finished: false,
            boss_flag_cleared_on_stage: true,
            pending_new_stage_start: false,
            cleared: false,
        }
    }

    fn reset_room_objective_state(&mut self, plating_destroyed: u8) {
        self.boss_progress_px = 0;
        self.phase1_seen = false;
        self.phase1_peak_hp = 0;
        self.phase1_prev_hp = None;
        self.phase1_progress_px = 0;
        self.prev_plating_destroyed = plating_destroyed;
        self.phase2_peak_hp = 0;
        self.phase2_prev_hp = None;
        self.phase2_progress_px = 0;
    }

    pub const fn controls_to_nes_buttons(controls: ContraControls) -> ControllerButtons {
        let mut bits = 0_u8;
        if controls.move_x_milli > 250 {
            bits |= ControllerButtons::RIGHT.bits();
        } else if controls.move_x_milli < -250 {
            bits |= ControllerButtons::LEFT.bits();
        }
        if controls.aim_y_milli > 250 {
            bits |= ControllerButtons::UP.bits();
        } else if controls.aim_y_milli < -250 {
            bits |= ControllerButtons::DOWN.bits();
        }
        if controls.jump {
            bits |= ControllerButtons::A.bits();
        }
        if controls.fire {
            bits |= ControllerButtons::B.bits();
        }
        ControllerButtons::from_bits(bits)
    }

    /// True while Contra is in an active game session (as opposed to title/demo/ending).
    pub fn is_ram_in_game_session(ram: &[u8]) -> bool {
        ram[ADDR_GAME_ROUTINE] == 5 && ram[ADDR_P1_GAME_OVER] == 0
    }

    /// True while Bill has active gameplay control (not in title, stage card,
    /// death animation, boss victory walk, or indoor room transition).
    pub fn is_ram_gameplay_active(ram: &[u8]) -> bool {
        ram[ADDR_GAME_ROUTINE] == 5
            && ram[ADDR_LEVEL_ROUTINE] == 4
            && ram[ADDR_PAUSE_STATE] == 0
            && ram[ADDR_PLAYER_STATE] == 1
            && (ram[ADDR_PLAYER_DEATH_FLAG] & 0x01) == 0
            && ram[ADDR_P1_GAME_OVER] == 0
            && ram[ADDR_BOSS_DEFEATED] == 0
            && ram[ADDR_INDOOR_SCROLL] == 0
            && ram[ADDR_INDOOR_ADV_FLAG] == 0
    }

    /// True while Bill is supported on ground/floor/platform (not mid-jump or falling)
    /// across both outdoor and indoor stages.
    #[inline]
    pub fn is_ram_grounded(ram: &[u8]) -> bool {
        let jumping =
            (ram[ADDR_PLAYER_JUMP_STATUS] & 0x0f) != 0 || ram[ADDR_INDOOR_PLAYER_JUMP_FLAG] != 0;
        let falling = ram[ADDR_EDGE_FALL_CODE] != 0;
        (!jumping && !falling) || ram[ADDR_PLAYER_ON_ENEMY] != 0
    }

    /// True while Bill has active gameplay control AND has finished his initial
    /// drop-in onto his starting floor/corridor lane.
    pub fn is_ram_landed_and_ready(ram: &[u8]) -> bool {
        if !Self::is_ram_gameplay_active(ram) {
            return false;
        }
        if ram[ADDR_LOCATION_TYPE] != 0 {
            ram[ADDR_PLAYER_Y] >= 160 && Self::is_ram_grounded(ram) && ram[ADDR_PLAYER_VY_FAST] == 0
        } else {
            Self::is_ram_grounded(ram) && ram[ADDR_PLAYER_VY_FAST] == 0
        }
    }

    pub fn is_ram_dying(ram: &[u8]) -> bool {
        (ram[ADDR_PLAYER_DEATH_FLAG] & 0x01) != 0
            || ram[ADDR_PLAYER_STATE] == 2
            || ram[ADDR_P1_GAME_OVER] != 0
    }

    pub fn ram_lives(ram: &[u8]) -> u8 {
        ram[ADDR_P1_LIVES]
    }

    fn current_raw_scroll_px(ram: &[u8]) -> u32 {
        let loc = ram[ADDR_LOCATION_TYPE];
        let screen = u32::from(ram[ADDR_SCREEN_NUMBER]);
        if loc != 0 {
            // Indoor/Base stages progress room-by-room (`LEVEL_SCREEN_NUMBER`), 512 px per room.
            return screen * CONTRA_CHECKPOINT_PX;
        }
        let offset = u32::from(ram[ADDR_SCROLL_OFFSET]);
        if ram[ADDR_SCROLLING_TYPE] != 0 {
            // Stage 3 Waterfall scrolls upward (240 px per screen).
            let py = u32::from(ram[ADDR_PLAYER_Y]).min(240);
            screen * 240 + offset + (240 - py)
        } else {
            // Horizontal outdoor stages (1, 5, 6, 7, 8).
            screen * 256 + offset + u32::from(ram[ADDR_PLAYER_X])
        }
    }

    /// Reads remaining objective HP split into Phase 1 (wall plating / armor, `$0A`)
    /// and Phase 2 (primary boss / corridor wall cores) so armor destruction never
    /// saturates progress before the boss weak point (e.g. Base 1 Boss Eye) initializes.
    fn current_objective_phases(ram: &[u8]) -> ObjectivePhaseSnapshot {
        let level = ram[ADDR_CURRENT_LEVEL];
        let loc = ram[ADDR_LOCATION_TYPE];
        let mut snap = ObjectivePhaseSnapshot::default();
        for slot in 0..16 {
            if ram[ADDR_ENEMY_ROUTINE + slot] == 0 {
                continue;
            }
            let et = ram[ADDR_ENEMY_TYPE + slot];
            if !is_boss_or_objective(level, et) {
                continue;
            }
            let sw = ram[ADDR_ENEMY_STATE_WIDTH + slot];
            let eff_hp = u32::from(effective_objective_hp(ram, level, slot, et));
            // Skip exploded/destroyed objective slots that have no remaining HP.
            if (sw & 0x81) == 0x81 && eff_hp == 0 {
                continue;
            }
            let vulnerable = ram[ADDR_ENEMY_HP + slot] < 0xf0 && (sw & 0x80) == 0;
            if et == 0x0a {
                snap.phase1_present = true;
                snap.phase1_vulnerable |= vulnerable;
                snap.phase1_hp = snap.phase1_hp.saturating_add(eff_hp);
            } else {
                snap.phase2_present = true;
                snap.phase2_vulnerable |= vulnerable;
                snap.phase2_hp = snap.phase2_hp.saturating_add(eff_hp);
            }
        }
        // On Stage 4 indoor boss (Godomuga), `WALL_CORE_REMAINING` counts remaining
        // helmets even when one helmet has split or respawns briefly.
        if level == 3 && loc == 0x80 && snap.phase2_present {
            let extra_helmets = u32::from(ram[ADDR_WALL_CORE_REMAINING]).saturating_sub(1);
            snap.phase2_hp = snap.phase2_hp.saturating_add(extra_helmets * 10);
        }
        // On Stage 7 boss screen, mortar launchers (`BOSS_SCREEN_ENEMIES_DESTROYED`)
        // provide intermediate damage progress alongside the Armored Door.
        if level == 6 && ram[ADDR_STOP_SCROLL] == 0xff {
            let mortars_left = 2_u32.saturating_sub(u32::from(ram[ADDR_BOSS_DESTROYED_COUNT]));
            snap.phase2_hp = snap.phase2_hp.saturating_add(mortars_left * 8);
        }
        snap
    }

    pub fn reset_from_ram(&mut self, ram: &[u8]) {
        self.initial_lives = ram[ADDR_P1_LIVES];
        self.prev_level = ram[ADDR_CURRENT_LEVEL];
        self.prev_screen = ram[ADDR_SCREEN_NUMBER];
        self.prev_location_type = ram[ADDR_LOCATION_TYPE];
        self.start_scroll_px = Self::current_raw_scroll_px(ram);
        self.completed_stages_progress_px = 0;
        self.stage_max_scroll_px = 0;
        self.stage_max_progress_px = 0;
        self.reset_room_objective_state(ram[ADDR_WALL_PLATING_DESTROYED]);
        self.max_progress_px = 0;
        self.stall_anchor_px = 0;
        self.active_stall_ticks = 0;
        self.stages_cleared = 0;
        self.current_stage_finished = false;
        self.boss_flag_cleared_on_stage = ram[ADDR_BOSS_DEFEATED] == 0;
        self.pending_new_stage_start = false;
        self.cleared = false;
    }

    fn player_pos_and_vel(ram: &[u8]) -> (Vec2, Vec2) {
        let px = f32::from(ram[ADDR_PLAYER_X]);
        let py = screen_to_world_y(f32::from(ram[ADDR_PLAYER_Y]));
        let vx = (f32::from(ram[ADDR_PLAYER_VX] as i8)
            + f32::from(ram[ADDR_PLAYER_VX_BOOST] as i8))
            * 60.0;
        let vy = -fixed_vel_px_s(ram[ADDR_PLAYER_VY_FAST], ram[ADDR_PLAYER_VY_FRACT]);
        (Vec2::new(px, py), Vec2::new(vx, vy))
    }

    /// Encodes a live Contra RAM snapshot into `CreatureObservation` (`contra_polar_v1`).
    pub fn encode_ram_into(
        &self,
        ram: &[u8],
        tick: u64,
        prev_controls: ContraControls,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let level = ram[ADDR_CURRENT_LEVEL];
        let loc = ram[ADDR_LOCATION_TYPE];
        let is_indoor = loc != 0;
        let is_vertical = !is_indoor && ram[ADDR_SCROLLING_TYPE] != 0;
        let boss_active = ram[ADDR_STOP_SCROLL] == 0xff || loc == 0x80;
        let indoor_cleared = is_indoor && ram[ADDR_INDOOR_CLEARED] != 0;

        let (origin, velocity) = Self::player_pos_and_vel(ram);

        // Build terrain geometry: exact sub-tile scroll-aligned `BG_COLLISION_DATA`
        // for outdoor stages, plus moving platform `SolidBox`es (floating rocks,
        // mine carts), or corridor bounds for indoor base stages.
        let mut solid_rows = [0_u64; MAX_TILE_GRID_ROWS];
        let mut dyn_solids = [SolidBox {
            min_x: 0.0,
            min_y: 0.0,
            max_x: 0.0,
            max_y: 0.0,
            vx: 0.0,
            vy: 0.0,
        }; 16];
        let mut dyn_len = 0_usize;

        let (grid_origin_x, grid_origin_y, grid_cols, grid_rows) = if is_indoor {
            // Flat floor and left/right room boundaries on Base 1 / Base 2.
            // Corridor lanes place Bill at screen Y=168; indoor boss rooms (`loc == 0x80`)
            // place Bill at screen Y=201, so offset the floor cleanly beneath his feet in both.
            let floor_screen_y = if loc == 0x80 { 221.0 } else { 188.0 };
            dyn_solids[0] = SolidBox {
                min_x: 0.0,
                min_y: 0.0,
                max_x: CONTRA_SCREEN_W,
                max_y: screen_to_world_y(floor_screen_y),
                vx: 0.0,
                vy: 0.0,
            };
            dyn_solids[1] = SolidBox {
                min_x: -16.0,
                min_y: 0.0,
                max_x: 16.0,
                max_y: CONTRA_SCREEN_H,
                vx: 0.0,
                vy: 0.0,
            };
            dyn_solids[2] = SolidBox {
                min_x: 240.0,
                min_y: 0.0,
                max_x: 272.0,
                max_y: CONTRA_SCREEN_H,
                vx: 0.0,
                vy: 0.0,
            };
            dyn_len = 3;
            (0.0, 0.0, 0, 0)
        } else {
            let phase_x = i32::from(ram[ADDR_HORIZONTAL_SCROLL] & 0x0f);
            let phase_y = i32::from(ram[ADDR_VERTICAL_SCROLL] & 0x0f);
            let grid_top_screen_y = -phase_y;
            let grid_bottom_screen_y = grid_top_screen_y + (CONTRA_GRID_ROWS as i32) * 16;
            for r_top in 0..CONTRA_GRID_ROWS {
                let row_top = grid_top_screen_y + (r_top as i32) * 16;
                let row_bottom = row_top + 16;
                let vis_top = row_top.max(0);
                let vis_bottom = row_bottom.min(224);
                if vis_top >= vis_bottom {
                    continue;
                }
                let sample_y = ((vis_top + vis_bottom - 1) / 2) as u8;
                let grid_r = CONTRA_GRID_ROWS - 1 - r_top;
                let mut mask = 0_u64;
                for c in 0..CONTRA_GRID_COLS {
                    let col_left = -phase_x + (c as i32) * 16;
                    let col_right = col_left + 16;
                    let vis_left = col_left.max(0);
                    let vis_right = col_right.min(256);
                    if vis_left >= vis_right {
                        continue;
                    }
                    let sample_x = ((vis_left + vis_right - 1) / 2) as u8;
                    let code = bg_collision_code(ram, sample_x, sample_y);
                    // Floor (1), Water (2), and Solid Wall (3) are support surfaces;
                    // Empty (0) exposes open air and bottomless pits cleanly to Polar rays.
                    if code != 0 {
                        mask |= 1_u64 << c;
                    }
                }
                solid_rows[grid_r] = mask;
            }
            (
                -(phase_x as f32),
                screen_to_world_y(grid_bottom_screen_y as f32),
                CONTRA_GRID_COLS,
                CONTRA_GRID_ROWS,
            )
        };

        // Collect active enemies, boss targets, power-ups, moving platforms, and player bullets.
        let mut objects = Vec::with_capacity(32);
        let mut nearest_objective: Option<(f32, Vec2)> = None;

        for slot in 0..16 {
            let routine = ram[ADDR_ENEMY_ROUTINE + slot];
            if routine == 0 {
                continue;
            }
            let et = ram[ADDR_ENEMY_TYPE + slot];
            if is_spawner_or_non_entity(level, et) {
                continue;
            }
            let state_width = ram[ADDR_ENEMY_STATE_WIDTH + slot];
            let hp = ram[ADDR_ENEMY_HP + slot];
            let inactive_or_exploding = (state_width & 0x81) == 0x81;
            let ex = f32::from(ram[ADDR_ENEMY_X + slot]);
            let ey = screen_to_world_y(f32::from(ram[ADDR_ENEMY_Y + slot]));
            let pos = Vec2::new(ex, ey);
            let vx = fixed_vel_px_s(
                ram[ADDR_ENEMY_VX_FAST + slot],
                ram[ADDR_ENEMY_VX_FRACT + slot],
            );
            let vy = if level == 3 && et == 0x1c {
                // Godomuga repurposes Y velocity bytes for horizontal speed.
                0.0
            } else {
                -fixed_vel_px_s(
                    ram[ADDR_ENEMY_VY_FAST + slot],
                    ram[ADDR_ENEMY_VY_FRACT + slot],
                )
            };

            // Rideable moving platforms (Stage 3 Floating Rock, Stage 7 Mining Carts).
            if (state_width & 0x40) != 0 && dyn_len < dyn_solids.len() {
                dyn_solids[dyn_len] = SolidBox {
                    min_x: ex - 16.0,
                    min_y: ey - 8.0,
                    max_x: ex + 16.0,
                    max_y: ey + 8.0,
                    vx,
                    vy,
                };
                dyn_len += 1;
                continue;
            }

            // Bosses and indoor wall cores (`ObjectKind::ClockExit`).
            if is_boss_or_objective(level, et) {
                if inactive_or_exploding && effective_objective_hp(ram, level, slot, et) == 0 {
                    continue;
                }
                let vulnerable = hp < 0xf0 && (state_width & 0x80) == 0;
                let contact_lethal =
                    (state_width & 0x01) == 0 && !matches!(et, 0x0a | 0x11 | 0x14 | 0x16);
                let dist = (pos - origin).length();
                if nearest_objective.is_none_or(|(best, _)| dist < best) {
                    nearest_objective = Some((dist, pos));
                }
                objects.push(NesObject {
                    kind: ObjectKind::ClockExit,
                    position: pos,
                    velocity: Vec2::new(vx, vy),
                    radius: 16.0,
                    hazard_radius: if contact_lethal { 14.0 } else { 0.0 },
                    hazard_enabled: contact_lethal,
                    active_frame: vulnerable,
                });
                continue;
            }

            // Filter out explosions and inactive slots (both bullet and player collision disabled)
            // BEFORE pickup classification so Base 1/2 wall-destruction `$02` explosion slots are
            // never misclassified as weapon containers.
            if inactive_or_exploding {
                continue;
            }

            // Weapon pickups (`$00` Falcon) and shootable outdoor weapon containers (`$02` Pill Box, `$03` Capsule).
            if matches!(et, 0x00 | 0x02 | 0x03) {
                if et == 0x02 && (is_indoor || routine >= 6) {
                    continue;
                }
                let collectible = et == 0x00;
                objects.push(NesObject {
                    kind: ObjectKind::Planet,
                    position: pos,
                    velocity: Vec2::new(vx, vy),
                    radius: if collectible { 8.0 } else { 10.0 },
                    hazard_radius: 0.0,
                    hazard_enabled: false,
                    active_frame: collectible || (hp < 0xf0 && (state_width & 0x80) == 0),
                });
                continue;
            }

            // Indestructible enemy projectiles / hazards (`ObjectKind::Sun`).
            let bullets_pass_through = (state_width & 0x80) != 0 || hp >= 0xf0;
            if is_indestructible_projectile(level, et) || bullets_pass_through {
                objects.push(NesObject {
                    kind: ObjectKind::Sun,
                    position: pos,
                    velocity: Vec2::new(vx, vy),
                    radius: 4.0,
                    hazard_radius: 6.0,
                    hazard_enabled: true,
                    active_frame: false,
                });
                continue;
            }

            // Shootable enemies, destructible boulders, and turrets (`ObjectKind::OtherSolid`).
            objects.push(NesObject {
                kind: ObjectKind::OtherSolid,
                position: pos,
                velocity: Vec2::new(vx, vy),
                radius: 10.0,
                hazard_radius: if (state_width & 0x01) == 0 { 10.0 } else { 0.0 },
                hazard_enabled: (state_width & 0x01) == 0,
                active_frame: true,
            });
        }

        // When an indoor corridor room is cleared, place an exit landmark at the
        // back door so Bill sees where to press Up and advance.
        if indoor_cleared {
            let door_pos = Vec2::new(128.0, screen_to_world_y(96.0));
            nearest_objective = Some((0.0, door_pos));
            objects.push(NesObject {
                kind: ObjectKind::ClockExit,
                position: door_pos,
                velocity: Vec2::ZERO,
                radius: 16.0,
                hazard_radius: 0.0,
                hazard_enabled: false,
                active_frame: true,
            });
        }

        // Bill's own active bullets (`ObjectKind::ClockEntrance`) so C3 can track
        // its shot trajectories across 8-way aim directions.
        let mut active_p1_bullets = 0_u32;
        for slot in 0..16 {
            if ram[ADDR_PBULLET_SLOT + slot] == 0 || ram[ADDR_PBULLET_OWNER + slot] != 0 {
                continue;
            }
            active_p1_bullets += 1;
            let bx = f32::from(ram[ADDR_PBULLET_X + slot]);
            let by = screen_to_world_y(f32::from(ram[ADDR_PBULLET_Y + slot]));
            let bvx = fixed_vel_px_s(
                ram[ADDR_PBULLET_VX_FAST + slot],
                ram[ADDR_PBULLET_VX_FRACT + slot],
            );
            let bvy = -fixed_vel_px_s(
                ram[ADDR_PBULLET_VY_FAST + slot],
                ram[ADDR_PBULLET_VY_FRACT + slot],
            );
            objects.push(NesObject {
                kind: ObjectKind::ClockEntrance,
                position: Vec2::new(bx, by),
                velocity: Vec2::new(bvx, bvy),
                radius: 4.0,
                hazard_radius: 0.0,
                hazard_enabled: false,
                active_frame: true,
            });
        }

        let goal = if let Some((_, obj_pos)) = nearest_objective {
            if boss_active || is_indoor {
                obj_pos
            } else if is_vertical {
                Vec2::new(origin.x, origin.y + 160.0)
            } else {
                Vec2::new(origin.x + 180.0, origin.y)
            }
        } else if is_vertical {
            Vec2::new(origin.x, origin.y + 160.0)
        } else if is_indoor {
            Vec2::new(128.0, screen_to_world_y(96.0))
        } else {
            Vec2::new(origin.x + 180.0, origin.y)
        };

        let is_prone = ram[ADDR_PLAYER_POSTURE] == 2;
        let in_water = (ram[ADDR_WATER_STATE] & 0x04) != 0;
        let grounded = Self::is_ram_grounded(ram);
        let invincible = ram[ADDR_NEW_LIFE_INVINCIBLE] > 0 || ram[ADDR_BARRIER_INVINCIBLE] > 0;
        let weapon_byte = ram[ADDR_P1_WEAPON];
        let weapon_type = weapon_byte & 0x0f;
        let rapid_fire = (weapon_byte & 0x10) != 0;
        let weapon_auto = matches!(weapon_type, 1 | 4);
        let weapon_spread = weapon_type == 3;
        let (aim_x, aim_y) = aim_unit_vector(ram);

        let max_ticks = self.pattern.visit_ticks();
        let remaining_seconds = max_ticks.saturating_sub(tick) as f32 / 60.0;
        let bullet_headroom = (1.0 - (active_p1_bullets as f32 / 6.0)).clamp(0.0, 1.0);

        let state = NesSelfState {
            origin,
            velocity,
            goal,
            goal_velocity: Vec2::ZERO,
            gravity: Vec2::new(0.0, -540.0),
            remaining_seconds,
            health_fraction: 1.0,
            grounded,
            energy_fraction: bullet_headroom,
            body_length: CONTRA_BODY_LENGTH_PX,
            sensor_range: NES_SENSOR_RANGE_PX,
            width: if is_prone { 24.0 } else { 14.0 },
            height: if is_prone || in_water { 14.0 } else { 32.0 },
            top_speed: 90.0,
            jump_height: 64.0,
            can_run: true,
            can_dive: true,
            prev_controls: CreatureControls::default(),
        };

        if is_indoor {
            encode_observation(&state, &dyn_solids[..dyn_len], &objects, out)?;
        } else {
            let tile_grid = TileGrid {
                origin_x: grid_origin_x,
                origin_y: grid_origin_y,
                tile_size: CONTRA_TILE_PX,
                cols: grid_cols,
                rows: grid_rows,
                solid_rows,
            };
            encode_tile_grid_with_boxes_observation(
                &state,
                &tile_grid,
                &dyn_solids[..dyn_len],
                &objects,
                out,
            )?;
        }

        // Populate `self_goal[27..31]` in exact `CONTRA_SLOTS` order (`move_x`, `aim_y`, `jump`, `fire`)
        // so recurrent firing oscillation (`prev_fire`) and 8-way aim have direct proprioceptive feedback.
        out.self_goal[27] = (f32::from(prev_controls.move_x_milli) / 1000.0).clamp(-1.0, 1.0);
        out.self_goal[28] = (f32::from(prev_controls.aim_y_milli) / 1000.0).clamp(-1.0, 1.0);
        out.self_goal[29] = f32::from(prev_controls.jump);
        out.self_goal[30] = f32::from(prev_controls.fire);

        // Populate `contra_extras` matching `CONTRA_EXTRA_FEATURES`.
        out.contra_extras = [
            aim_x,
            aim_y,
            f32::from(is_prone),
            f32::from(in_water),
            f32::from(invincible),
            f32::from(weapon_auto),
            f32::from(weapon_spread),
            f32::from(rapid_fire),
            f32::from(is_indoor),
            f32::from(is_vertical),
            f32::from(indoor_cleared),
            f32::from(boss_active),
        ];
        debug_assert_eq!(out.contra_extras.len(), CONTRA_EXTRA_FEATURES.len());
        Ok(())
    }

    pub fn update_from_ram(&mut self, ram: &[u8], tick: u64) -> DuckProgress {
        let level = ram[ADDR_CURRENT_LEVEL];
        let screen = ram[ADDR_SCREEN_NUMBER];
        let loc = ram[ADDR_LOCATION_TYPE];
        let gameplay_active = Self::is_ram_gameplay_active(ram);

        // Handle multi-stage transition when Contra advances to the next stage.
        // Commit the completed stage's actual earned progress so longer stages
        // (e.g. Stages 4 and 5) never leave the next stage in a progress deficit.
        if level != self.prev_level && ram[ADDR_GAME_ROUTINE] == 5 && level < 8 {
            let completed_stage_total = self.stage_max_progress_px.max(
                self.stage_max_scroll_px
                    .saturating_add(self.boss_progress_px),
            );
            self.completed_stages_progress_px = self
                .completed_stages_progress_px
                .saturating_add(completed_stage_total);
            self.max_progress_px = self.max_progress_px.max(self.completed_stages_progress_px);
            self.stage_max_scroll_px = 0;
            self.stage_max_progress_px = 0;
            self.reset_room_objective_state(ram[ADDR_WALL_PLATING_DESTROYED]);
            self.prev_level = level;
            self.prev_screen = screen;
            self.prev_location_type = loc;
            self.start_scroll_px = Self::current_raw_scroll_px(ram);
            self.current_stage_finished = false;
            self.boss_flag_cleared_on_stage = false;
            self.pending_new_stage_start = true;
            self.stall_anchor_px = 0;
            self.active_stall_ticks = 0;
        }

        // Wait until Bill finishes dropping onto the new stage's floor (which also
        // guarantees `$003B == 0`) before latching `start_scroll_px` and re-arming
        // boss-defeat detection for the new stage.
        if self.pending_new_stage_start {
            if Self::is_ram_landed_and_ready(ram) {
                self.start_scroll_px = Self::current_raw_scroll_px(ram);
                self.prev_screen = screen;
                self.prev_location_type = loc;
                self.prev_plating_destroyed = ram[ADDR_WALL_PLATING_DESTROYED];
                self.pending_new_stage_start = false;
                self.boss_flag_cleared_on_stage = true;
                self.stall_anchor_px = 0;
                self.active_stall_ticks = 0;
            }
        } else if ram[ADDR_BOSS_DEFEATED] == 0 {
            self.boss_flag_cleared_on_stage = true;
        }

        // Reset per-room objective phase tracking when advancing into a new indoor corridor
        // room or entering the indoor boss screen (`LEVEL_LOCATION_TYPE` switches `1 -> 0x80`).
        if !self.pending_new_stage_start
            && loc != 0
            && (screen != self.prev_screen || loc != self.prev_location_type)
        {
            self.prev_screen = screen;
            self.prev_location_type = loc;
            self.reset_room_objective_state(ram[ADDR_WALL_PLATING_DESTROYED]);
            let scroll_delta =
                Self::current_raw_scroll_px(ram).saturating_sub(self.start_scroll_px);
            if scroll_delta > self.stage_max_scroll_px {
                self.stage_max_scroll_px = scroll_delta;
            }
            if self.stage_max_scroll_px > self.stage_max_progress_px {
                self.stage_max_progress_px = self.stage_max_scroll_px;
            }
            self.stall_anchor_px = self.stage_max_progress_px;
            self.active_stall_ticks = 0;
        }

        // Boss defeat triggers stage clear once per stage, only after the stage
        // has initialized with a cleared `$003B` flag so carried-over transition
        // bytes never double-credit entering the next stage.
        if ram[ADDR_GAME_ROUTINE] == 5
            && !self.pending_new_stage_start
            && self.boss_flag_cleared_on_stage
            && ram[ADDR_BOSS_DEFEATED] != 0
            && !self.current_stage_finished
        {
            self.current_stage_finished = true;
            self.boss_progress_px = CONTRA_BOSS_PROGRESS_PX;
            self.stage_max_progress_px = self.stage_max_progress_px.max(
                self.stage_max_scroll_px
                    .saturating_add(self.boss_progress_px),
            );
            self.max_progress_px = self.max_progress_px.max(
                self.completed_stages_progress_px
                    .saturating_add(self.stage_max_progress_px),
            );
            self.stages_cleared = self.stages_cleared.saturating_add(1);
            if self.stages_cleared >= self.pattern.stages_to_clear() {
                self.cleared = true;
            }
        }

        if gameplay_active && !self.pending_new_stage_start {
            let raw_scroll = Self::current_raw_scroll_px(ram);
            let scroll_delta = raw_scroll.saturating_sub(self.start_scroll_px);
            if scroll_delta > self.stage_max_scroll_px {
                self.stage_max_scroll_px = scroll_delta;
            }

            // Track objective/boss HP damage on boss screens and indoor corridor rooms
            // with separate budgets for Phase 1 (wall plating / armor) and Phase 2
            // (primary boss / core) so armor kills never starve Boss Eye or core progress.
            let on_objective_screen = loc != 0 || ram[ADDR_STOP_SCROLL] == 0xff;
            let mut waiting_for_shutter = false;
            let mut verified_objective_damage = false;
            if on_objective_screen {
                let snap = Self::current_objective_phases(ram);
                let is_indoor_corridor = loc != 0 && loc != 0x80;
                let is_indoor_boss = loc == 0x80;
                if snap.phase1_present || (is_indoor_boss && matches!(level, 1 | 3)) {
                    self.phase1_seen = true;
                }

                let (p1_budget, p2_budget) = if is_indoor_corridor {
                    if self.phase1_seen {
                        (160_u32, CONTRA_CHECKPOINT_PX - 64 - 160)
                    } else {
                        (0_u32, CONTRA_CHECKPOINT_PX - 64)
                    }
                } else if self.phase1_seen {
                    (240_u32, CONTRA_BOSS_PROGRESS_PX - 16 - 240)
                } else {
                    (0_u32, CONTRA_BOSS_PROGRESS_PX - 16)
                };

                // Phase 1: armor / wall plating (`$0A`).
                if snap.phase1_hp > self.phase1_peak_hp {
                    self.phase1_peak_hp = snap.phase1_hp;
                }
                if let Some(prev_hp) = self.phase1_prev_hp
                    && snap.phase1_hp < prev_hp
                {
                    verified_objective_damage = true;
                }
                self.phase1_prev_hp = Some(snap.phase1_hp);

                let plating_destroyed = ram[ADDR_WALL_PLATING_DESTROYED];
                if plating_destroyed > self.prev_plating_destroyed {
                    verified_objective_damage = true;
                }
                self.prev_plating_destroyed = plating_destroyed;

                if p1_budget > 0 {
                    let mut p1_px = if self.phase1_peak_hp > 0 {
                        let dealt = self.phase1_peak_hp.saturating_sub(snap.phase1_hp);
                        (dealt.saturating_mul(p1_budget)) / self.phase1_peak_hp
                    } else {
                        0
                    };
                    if plating_destroyed > 0 {
                        p1_px = p1_px.max((u32::from(plating_destroyed) * 48).min(p1_budget));
                    }
                    if self.phase1_seen
                        && !snap.phase1_present
                        && (self.phase1_peak_hp > 0 || (snap.phase2_present && snap.phase2_hp > 0))
                    {
                        p1_px = p1_budget;
                    }
                    if p1_px > self.phase1_progress_px {
                        self.phase1_progress_px = p1_px;
                    }
                }

                // Phase 2: primary boss (e.g. Base 1 Boss Eye, Godomuga, Dragon Mouth) or corridor core.
                if snap.phase2_hp > self.phase2_peak_hp {
                    self.phase2_peak_hp = snap.phase2_hp;
                }
                if let Some(prev_hp) = self.phase2_prev_hp
                    && snap.phase2_hp < prev_hp
                {
                    verified_objective_damage = true;
                }
                self.phase2_prev_hp = Some(snap.phase2_hp);

                if p2_budget > 0 && self.phase2_peak_hp > 0 {
                    let dealt = self.phase2_peak_hp.saturating_sub(snap.phase2_hp);
                    let p2_px = (dealt.saturating_mul(p2_budget)) / self.phase2_peak_hp;
                    if p2_px > self.phase2_progress_px {
                        self.phase2_progress_px = p2_px;
                    }
                }

                if is_indoor_corridor
                    && ram[ADDR_INDOOR_CLEARED] == 0
                    && !snap.phase1_vulnerable
                    && !snap.phase2_vulnerable
                {
                    // Indoor corridor cores open on a built-in delay (up to 240 frames);
                    // pause stall counting until a core shutter opens.
                    waiting_for_shutter = true;
                }

                let mut obj_px = self
                    .phase1_progress_px
                    .saturating_add(self.phase2_progress_px);
                if is_indoor_corridor
                    && (ram[ADDR_INDOOR_CLEARED] != 0
                        || (!snap.phase1_present
                            && !snap.phase2_present
                            && (self.phase1_peak_hp > 0 || self.phase2_peak_hp > 0)))
                {
                    // Barrier down! Reward clearing the room while leaving headroom for
                    // actually stepping forward into `screen + 1`.
                    obj_px = obj_px.max(CONTRA_CHECKPOINT_PX - 32);
                }
                if obj_px > self.boss_progress_px {
                    self.boss_progress_px = obj_px;
                }
            }

            let current_stage_progress = self
                .stage_max_scroll_px
                .saturating_add(self.boss_progress_px);
            if current_stage_progress > self.stage_max_progress_px {
                self.stage_max_progress_px = current_stage_progress;
            }
            let total_progress = self
                .completed_stages_progress_px
                .saturating_add(self.stage_max_progress_px);
            if total_progress > self.max_progress_px {
                self.max_progress_px = total_progress;
            }

            let auto_scrolling = ram[ADDR_AUTO_SCROLL_0] != 0 || ram[ADDR_AUTO_SCROLL_1] != 0;
            if self.stage_max_progress_px >= self.stall_anchor_px.saturating_add(8)
                || verified_objective_damage
            {
                self.stall_anchor_px = self.stage_max_progress_px;
                self.active_stall_ticks = 0;
            } else if !auto_scrolling && !waiting_for_shutter {
                self.active_stall_ticks = self.active_stall_ticks.saturating_add(1);
            }
        }

        let died =
            !self.cleared && (Self::is_ram_dying(ram) || ram[ADDR_P1_LIVES] < self.initial_lives);
        let stalled = !self.cleared
            && !died
            && gameplay_active
            && self.active_stall_ticks >= self.pattern.stall_ticks();
        let timed_out = !self.cleared && !died && tick >= self.pattern.visit_ticks();

        let outcome = if self.cleared {
            Some(ClockDuckOutcome::Exited)
        } else if died {
            Some(ClockDuckOutcome::Fell)
        } else if stalled || timed_out {
            Some(ClockDuckOutcome::TimedOut)
        } else {
            None
        };

        let crossings = self.max_progress_px / CONTRA_CHECKPOINT_PX;
        let rem = self.max_progress_px % CONTRA_CHECKPOINT_PX;
        let crossing_cleared = rem / CONTRA_SUB_MILESTONE_PX;
        let gap_reached = (rem % CONTRA_SUB_MILESTONE_PX) >= (CONTRA_SUB_MILESTONE_PX / 2);
        let crossing_milli = ((rem * 1000) / CONTRA_CHECKPOINT_PX).min(999);

        DuckProgress {
            tick,
            crossings,
            crossing_milli,
            cleared: self.max_progress_px / CONTRA_SUB_MILESTONE_PX,
            crossing_cleared,
            gap_reached,
            landings: u32::from(ram[ADDR_WEAPON_STRENGTH]),
            outcome,
            portal_course: false,
        }
    }

    /// Reference scripted Contra runner for evaluation baselines and smoke checks.
    pub fn scripted_contra_controls(&self, ram: &[u8]) -> ContraControls {
        let loc = ram[ADDR_LOCATION_TYPE];
        let is_indoor = loc != 0;
        let is_vertical = !is_indoor && ram[ADDR_SCROLLING_TYPE] != 0;
        let px = i32::from(ram[ADDR_PLAYER_X]);
        let py = i32::from(ram[ADDR_PLAYER_Y]);
        let level = ram[ADDR_CURRENT_LEVEL];

        // Pulse fire every 4 frames so non-auto rifle / Spread fire continuously.
        let fire = (ram[0x001a] & 0x03) < 2;

        if is_indoor {
            if ram[ADDR_INDOOR_CLEARED] != 0 {
                return ContraControls {
                    move_x_milli: if px < 120 {
                        1000
                    } else if px > 136 {
                        -1000
                    } else {
                        0
                    },
                    aim_y_milli: 1000,
                    jump: false,
                    fire: false,
                };
            }
            // Align with nearest remaining core / boss target and shoot; duck if a bullet is near.
            let mut target_x: Option<i32> = None;
            let mut bullet_near = false;
            for slot in 0..16 {
                if ram[ADDR_ENEMY_ROUTINE + slot] == 0 {
                    continue;
                }
                let et = ram[ADDR_ENEMY_TYPE + slot];
                let ex = i32::from(ram[ADDR_ENEMY_X + slot]);
                let ey = i32::from(ram[ADDR_ENEMY_Y + slot]);
                if et == 0x01 && (ex - px).abs() < 24 && (ey - py).abs() < 36 {
                    bullet_near = true;
                }
                if is_boss_or_objective(level, et) && target_x.is_none() {
                    target_x = Some(ex);
                }
            }
            if bullet_near && loc != 0x80 {
                return ContraControls {
                    move_x_milli: 0,
                    aim_y_milli: -1000,
                    jump: false,
                    fire,
                };
            }
            let move_x = target_x.map_or(0, |tx| {
                if tx > px + 2 {
                    1000
                } else if tx < px - 2 {
                    -1000
                } else {
                    0
                }
            });
            return ContraControls {
                move_x_milli: move_x,
                aim_y_milli: 0,
                jump: false,
                fire,
            };
        }

        if is_vertical {
            let grounded = (ram[ADDR_PLAYER_JUMP_STATUS] & 0x0f) == 0;
            let jump = grounded && (ram[0x001a] & 0x1f) == 0;
            return ContraControls {
                move_x_milli: if px < 112 {
                    1000
                } else if px > 144 {
                    -1000
                } else {
                    0
                },
                aim_y_milli: 1000,
                jump,
                fire,
            };
        }

        // Horizontal outdoor stages: run right, jump over gaps and low bullets, fire ahead/up-right.
        let sample_ahead_x = (px + 18).clamp(0, 255) as u8;
        let feet_y = (py + 20).clamp(0, 223) as u8;
        let pit_ahead = bg_collision_code(ram, sample_ahead_x, feet_y) == 0
            && bg_collision_code(ram, sample_ahead_x, (py + 36).clamp(0, 223) as u8) == 0;
        let grounded = (ram[ADDR_PLAYER_JUMP_STATUS] & 0x0f) == 0;
        let boss_screen = ram[ADDR_STOP_SCROLL] == 0xff;
        ContraControls {
            move_x_milli: if boss_screen && px > 110 { 0 } else { 1000 },
            aim_y_milli: if boss_screen { 0 } else { 0 },
            jump: grounded && pit_ahead,
            fire,
        }
    }
}

impl NesGameAdapter for ContraAdapter {
    fn name(&self) -> &'static str {
        "nes-contra"
    }

    fn body_length_px(&self) -> f32 {
        CONTRA_BODY_LENGTH_PX
    }

    fn visible_crop(&self) -> NativeVideoCrop {
        CONTRA_VISIBLE_CROP
    }

    fn max_ticks(&self) -> u64 {
        self.pattern.visit_ticks()
    }

    fn default_action(&self) -> CreatureAction {
        CreatureAction::Contra(ContraControls::default())
    }

    fn boot_cache_key(&self, seed: u64, variant: u8) -> u64 {
        let stage = self.pattern.start_stage(seed);
        (u64::from(stage) << 8) | (contra_title_wait_frames(seed, variant) as u64)
    }

    fn controls_to_buttons(&self, action: CreatureAction) -> ControllerButtons {
        match action {
            CreatureAction::Contra(c) => Self::controls_to_nes_buttons(c),
            CreatureAction::Creature(c) => Self::controls_to_nes_buttons(ContraControls {
                move_x_milli: c.move_milli,
                aim_y_milli: if c.dive { -1000 } else { 0 },
                jump: c.jump,
                fire: c.run,
            }),
            other => {
                let c = other.as_telemetry_controls();
                Self::controls_to_nes_buttons(ContraControls {
                    move_x_milli: c.move_milli,
                    aim_y_milli: 0,
                    jump: c.jump,
                    fire: c.dive,
                })
            }
        }
    }

    fn boot_to_gameplay(
        &self,
        machine: &mut NesMachine,
        seed: u64,
        variant: u8,
    ) -> Result<(), String> {
        let stage = self.pattern.start_stage(seed);
        let mut seq = machine.last_applied_input().sequence_id.wrapping_add(1);
        fn step_frames(
            machine: &mut NesMachine,
            seq: &mut u64,
            buttons: ControllerButtons,
            frames: usize,
        ) -> Result<(), String> {
            for _ in 0..frames {
                machine
                    .run_frame_with_input(FrameInput::new(*seq, [buttons, ControllerButtons::NONE]))
                    .map_err(|e| e.to_string())?;
                *seq = seq.wrapping_add(1);
            }
            Ok(())
        }

        // Advance past power-on init into the title screen (`GAME_ROUTINE_INDEX == 1`),
        // pressing Start once to skip the title slide-in and a second time after a
        // seed-dependent wait to start 1-Player mode with distinct RNG alignment.
        step_frames(machine, &mut seq, ControllerButtons::NONE, 16)?;
        step_frames(machine, &mut seq, ControllerButtons::START, 2)?;
        step_frames(
            machine,
            &mut seq,
            ControllerButtons::NONE,
            16 + contra_title_wait_frames(seed, variant),
        )?;

        let mut started = false;
        for _ in 0..20 {
            step_frames(machine, &mut seq, ControllerButtons::START, 2)?;
            step_frames(machine, &mut seq, ControllerButtons::NONE, 2)?;
            if machine.bus().ram()[ADDR_GAME_ROUTINE] >= 3 {
                started = true;
                break;
            }
        }
        if !started {
            return Err(format!(
                "Contra ROM did not leave title screen for Stage {stage} after pressing Start"
            ));
        }

        // Wait for `game_routine_04` to clear stage memory and enter `game_routine_05`
        // (`level_routine_00`), then write `CURRENT_LEVEL` once for non-Stage-1 starts
        // before Contra loads the stage header. Gameplay thereafter is controller-only.
        let mut wrote_stage = stage == 1;
        let mut in_control_for = 0_usize;
        for _ in 0..BOOT_MAX_FRAMES {
            if !wrote_stage {
                let ram = machine.bus().ram();
                if ram[ADDR_GAME_ROUTINE] == 5 && ram[ADDR_LEVEL_ROUTINE] == 0 {
                    machine.bus_mut().ram_mut()[ADDR_CURRENT_LEVEL] = stage - 1;
                    wrote_stage = true;
                }
            }
            let ram = machine.bus().ram();
            if Self::is_ram_landed_and_ready(ram) {
                in_control_for += 1;
                if in_control_for >= HANDOVER_FRAMES {
                    if ram[ADDR_CURRENT_LEVEL] != stage - 1 {
                        return Err(format!(
                            "Contra ROM landed on Stage {} instead of requested Stage {stage}",
                            ram[ADDR_CURRENT_LEVEL] + 1
                        ));
                    }
                    return Ok(());
                }
            } else {
                in_control_for = 0;
            }
            step_frames(machine, &mut seq, ControllerButtons::NONE, 1)?;
        }

        Err(format!(
            "Contra ROM did not hand over Stage {stage} gameplay (routine={}, level_routine={}, state={})",
            machine.bus().ram()[ADDR_GAME_ROUTINE],
            machine.bus().ram()[ADDR_LEVEL_ROUTINE],
            machine.bus().ram()[ADDR_PLAYER_STATE],
        ))
    }

    fn is_gameplay_active(&self, machine: &NesMachine) -> bool {
        Self::is_ram_gameplay_active(machine.bus().ram())
    }

    fn reset_episode_tracker(&mut self, machine: &NesMachine) {
        self.reset_from_ram(machine.bus().ram());
    }

    fn secondary_posture(&self, machine: &NesMachine) -> bool {
        let ram = machine.bus().ram();
        (ram[ADDR_P1_WEAPON] & 0x0f) > 0
    }

    fn update_after_step(
        &mut self,
        machine: &NesMachine,
        tick: u64,
        _action: CreatureAction,
    ) -> DuckProgress {
        self.update_from_ram(machine.bus().ram(), tick)
    }

    fn observe_into(
        &self,
        machine: &NesMachine,
        tick: u64,
        prev_action: CreatureAction,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let prev_controls = match prev_action {
            CreatureAction::Contra(c) => c,
            _ => ContraControls::default(),
        };
        self.encode_ram_into(machine.bus().ram(), tick, prev_controls, out)
    }

    fn tick_sample(&self, machine: &NesMachine) -> Option<CreatureTickSample> {
        let ram = machine.bus().ram();
        let (pos, vel) = Self::player_pos_and_vel(ram);
        let is_vertical = ram[ADDR_LOCATION_TYPE] == 0 && ram[ADDR_SCROLLING_TYPE] != 0;
        let goal = if is_vertical {
            Vec2::new(pos.x, pos.y + 160.0)
        } else if ram[ADDR_LOCATION_TYPE] != 0 {
            Vec2::new(128.0, screen_to_world_y(96.0))
        } else {
            Vec2::new(pos.x + 180.0, pos.y)
        };
        let grounded = Self::is_ram_grounded(ram);
        Some(CreatureTickSample {
            position: pos,
            velocity: vel,
            goal,
            radius: CONTRA_BODY_LENGTH_PX * 0.5,
            grounded,
            ledge_attached: false,
            wall_jumps: 0,
            wall_slide_ticks: 0,
            wall_sliding: false,
            blast_knocks: 0,
        })
    }

    fn viewer_goal_overlay(&self, machine: &NesMachine) -> ViewerGoalOverlay {
        let mut overlay = ViewerGoalOverlay::empty_native();
        let ram = machine.bus().ram();
        if !Self::is_ram_gameplay_active(ram) {
            return overlay;
        }
        let level = ram[ADDR_CURRENT_LEVEL];
        let (origin, _) = Self::player_pos_and_vel(ram);
        let mut nearest: Option<(f32, f32, f32)> = None;
        for slot in 0..16 {
            if ram[ADDR_ENEMY_ROUTINE + slot] == 0 {
                continue;
            }
            let et = ram[ADDR_ENEMY_TYPE + slot];
            if is_spawner_or_non_entity(level, et) || !is_boss_or_objective(level, et) {
                continue;
            }
            let state_width = ram[ADDR_ENEMY_STATE_WIDTH + slot];
            let inactive_or_exploding = (state_width & 0x81) == 0x81;
            if inactive_or_exploding && effective_objective_hp(ram, level, slot, et) == 0 {
                continue;
            }
            let sx = f32::from(ram[ADDR_ENEMY_X + slot]);
            let sy = f32::from(ram[ADDR_ENEMY_Y + slot]);
            let dist = (Vec2::new(sx, screen_to_world_y(sy)) - origin).length();
            if nearest.is_none_or(|(best, _, _)| dist < best) {
                nearest = Some((dist, sx, sy));
            }
        }
        let crop = self.visible_crop();
        let target = nearest.map(|(_, sx, sy)| (sx, sy)).or_else(|| {
            let indoor_cleared = ram[ADDR_LOCATION_TYPE] != 0 && ram[ADDR_INDOOR_CLEARED] != 0;
            indoor_cleared.then_some((128.0, 96.0))
        });
        if let Some((sx, sy)) = target
            && (crop.x as f32..=(crop.x + crop.width) as f32).contains(&sx)
            && (crop.y as f32..=(crop.y + crop.height) as f32).contains(&sy)
        {
            overlay.markers.push(ViewerGoalMarker::active(sx, sy));
        }
        overlay
    }

    fn scripted_controls(&self, machine: &NesMachine) -> CreatureAction {
        CreatureAction::Contra(self.scripted_contra_controls(machine.bus().ram()))
    }
}

fn contra_title_wait_frames(seed: u64, variant: u8) -> usize {
    let mixed = seed
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(u64::from(variant).wrapping_mul(1_442_695_040_888_963_407));
    ((mixed >> 32) % 24) as usize
}
