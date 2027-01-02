//! `NesGameAdapter` for user-supplied NTSC *Super Mario Bros.* (SMB1) ROMs.
//!
//! No copyrighted ROM bytes are bundled in the repository. Callers supply their
//! own NTSC SMB1 `.nes` file via `--rom <PATH>`, `SPACEWARS_NES_SMB_ROM`, or
//! the Space-Wars `<config-dir>/roms/` library.
//!
//! Standard NTSC SMB1 RAM map used (read-only during gameplay; for non-1-1
//! direct starts only, `$075F`/`$0760` are written one frame before Start on
//! the title screen and `$075C` right after Start switches `$0770` to `1`;
//! `Smb1_1` and `SmbWorld1` boot completely cold with zero RAM writes):
//! - `$000E`: game engine subroutine (`0x08` normal play, `0x04`/`0x05` flagpole/end, `0x06`/`0x0B` dying)
//! - `$001D`: player float state (`0` grounded, `1` rising, `2` falling, `3` flagpole/vine)
//! - `$006D` / `$0086`: Mario horizontal page (`×256`) and screen X
//! - `$00B5` / `$00CE`: Mario vertical viewport (`1` on screen, `>=2` pit) and screen Y
//! - `$0057` / `$009F`: Mario signed X speed (1/16 px/frame) and Y speed (px/frame, down +)
//! - `$0704`: swimming flag (`1` in underwater areas 2-2/7-2/water bonus rooms, `0` dry)
//! - `$071A` / `$071C`: camera left page and fine X scroll
//! - `$0725` / `$0726`: terrain loader head page and column-in-page
//! - `$0756`: power-up state (`0` small, `1` big, `2` fire), `$075A`: lives (0-based)
//! - `$075C`: displayed level number (`0` = X-1, `1` = X-2, ...), `$075F`: world index (0-based), `$0760`: area/sub-area index
//! - `$0770` / `$0772`: operation mode (`1` game, `2` victory/axe, `3` game over) and task (`3` running)
//! - `$0500..$069F`: live 2-screen 16×13 metatile collision ring buffer (ROM `$DF96` solidity table
//!   `[0x24, 0x6D, 0x8A, 0xC6]` minus `$DEBD` veto `0x5F`/`0x60`; `$C2`/`$C3` coins, `$24`/`$25` flagpole, `$C5` axe)
//! - `$000F..$0013`: enemy active flags (5 slots), `$0016..$001A` enemy IDs, `$001E..$0022` states,
//!   `$0034..$0038` firebar spin direction, `$0388..$038C` firebar spin speed, `$0434..$0438` vertical velocity fraction,
//!   `$049A..$049E` ROM `$E1FD` object box row indices, `$0365` Bowser walk speed
//! - `$0014` / `$001B` / `$0073` / `$008C` / `$00D4` / `$049F`: power-up slot 5
//! - `$002A..$0032` / `$0064..$006C` / `$007A..$0082` / `$0093..$009B` / `$00AC..$00B4` / `$00C2..$00CA` / `$00DB..$00E3`:
//!   9 misc projectile slots (Hammer Bro & Bowser hammers when `state & 0x80 != 0`)
//! - `$046B..$047C`: 5 whirlpool current records when `$0704 != 0`

pub(crate) mod gym;
pub(crate) mod sketch_sim;
mod snapshot;

pub use snapshot::{
    SMB_BODY_LENGTH_PX, SMB_GRID_COLS, SMB_GRID_ROWS, SMB_GRID_TOP_Y, SMB_MAX_EXTRA_SPRINGS,
    SMB_MAX_HAZARDS, SMB_MAX_MOVING_SOLIDS, SMB_MAX_POWERUPS, SMB_MAX_SPRINGS,
    SMB_MAX_VISIBLE_COLS, SMB_SCREEN_H, SMB_TILE_PX, SmbHazardSnapshot, SmbPlayerForm,
    SmbPlayerSnapshot, SmbPowerupSnapshot, SmbTileKind, SmbWorldSnapshot, classify_metatile,
    encode_world_snapshot_into, screen_to_world_y,
};

use super::{NesGameAdapter, polar::SolidBox};
use crate::creature_task::{CreatureAction, CreatureTickSample};
use engine_common::{
    ClockDuckOutcome, NativeVideoCrop, NesSmbCoursePattern, NesSmbGymCoursePattern, ViewerGoalKind,
    ViewerGoalMarker, ViewerGoalOverlay, brain_controls::CreatureControls,
};
use engine_core::Vec2;
use engine_nes::{
    CartridgeIdentity, CartridgeImage, ControllerButtons, FRAME_HEIGHT, FRAME_WIDTH, FrameInput,
    NesMachine,
};
use engine_rapier::world::polar::policy::CreatureObservation;
use scenario_clock::duck_training::DuckProgress;
use serde::{Deserialize, Serialize};
use snapshot::prefer_flagpole_tile;
use std::{
    env,
    f32::consts::TAU,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, RwLock},
};

pub const ENV_SMB_ROM: &str = "SPACEWARS_NES_SMB_ROM";
const SMB_CHECKPOINT_PX: u32 = 512;
const SMB_SUB_MILESTONE_PX: u32 = 128;
const MAX_ROM_BYTES: u64 = 16 * 1024 * 1024;
const LEVEL_LOAD_FRAMES: usize = 720;
const HANDOVER_FRAMES: usize = 8;

const _: () = assert!(FRAME_HEIGHT == SMB_SCREEN_H as usize);

/// SMB1 ROM `$E1FD` object bounding-box table: `(west, north, east, south)` in screen pixels.
const OBJECT_BOX_TABLE: [(f32, f32, f32, f32); 12] = [
    (2.0, 8.0, 14.0, 32.0),  // 0: tall enemy (Koopa, Piranha, Hammer Bro)
    (3.0, 20.0, 13.0, 32.0), // 1: Small Mario
    (2.0, 20.0, 14.0, 32.0), // 2: short enemy (Goomba, Spiny, Buzzy Beetle, shell)
    (2.0, 9.0, 14.0, 21.0),  // 3: Bullet Bill / flying enemies / flames
    (0.0, 0.0, 24.0, 6.0),   // 4: small lift (24 px)
    (0.0, 0.0, 32.0, 13.0),  // 5: standard lift (32 px — 1-2, 6-3)
    (0.0, 0.0, 48.0, 13.0),  // 6: wide lift (48 px — 1-3, 3-3, 7-4)
    (0.0, 0.0, 8.0, 8.0),    // 7: hammer / small projectile
    (6.0, 4.0, 10.0, 8.0),   // 8
    (3.0, 14.0, 13.0, 20.0), // 9: Podoboo / power-up
    (0.0, 2.0, 16.0, 21.0),  // 10
    (4.0, 4.0, 12.0, 28.0),  // 11: Bowser front/rear half
];

/// SMB1 ROM `$CCC7` firebar bead displacement table: 11 radii over an 8-step quarter turn.
const FIREBAR_POSITIONS: [[u8; 9]; 11] = [
    [0, 1, 3, 4, 5, 6, 7, 7, 8],
    [0, 3, 6, 9, 11, 13, 14, 15, 16],
    [0, 4, 9, 13, 16, 19, 22, 23, 24],
    [0, 6, 12, 18, 22, 26, 29, 31, 32],
    [0, 7, 15, 22, 28, 33, 37, 39, 40],
    [0, 9, 18, 27, 33, 39, 44, 47, 48],
    [0, 11, 21, 31, 39, 46, 51, 55, 56],
    [0, 12, 24, 36, 45, 53, 59, 62, 64],
    [0, 14, 27, 40, 50, 59, 66, 70, 72],
    [0, 15, 31, 45, 56, 66, 74, 78, 80],
    [0, 17, 34, 49, 62, 73, 81, 86, 88],
];

pub const SMB_VISIBLE_CROP: NativeVideoCrop = NativeVideoCrop {
    x: 0,
    y: 8,
    width: FRAME_WIDTH as u32,
    height: (FRAME_HEIGHT - 16) as u32,
};

// RAM addresses
const ADDR_PLAYER_FACING: usize = 0x0003;
const ADDR_FRAME_COUNTER: usize = 0x0009;
const ADDR_ENGINE_SUB: usize = 0x000e;
const ADDR_ENEMY_FLAG: usize = 0x000f;
const ADDR_POWERUP_FLAG: usize = 0x0014;
const ADDR_ENEMY_ID: usize = 0x0016;
const ADDR_POWERUP_TYPE: usize = 0x001b;
const ADDR_FLOAT_STATE: usize = 0x001d;
const ADDR_ENEMY_STATE: usize = 0x001e;
const ADDR_MISC_STATE: usize = 0x002a;
const ADDR_PLAYER_SPR_FACING: usize = 0x0033;
const ADDR_FIREBAR_DIR: usize = 0x0034;
const ADDR_ENEMY_FACING: usize = 0x0046;
const ADDR_PLAYER_VX: usize = 0x0057;
const ADDR_ENEMY_VX: usize = 0x0058;
const ADDR_POWERUP_VX: usize = 0x005d;
const ADDR_MISC_VX: usize = 0x0064;
const ADDR_PLAYER_PAGE: usize = 0x006d;
const ADDR_ENEMY_PAGE: usize = 0x006e;
const ADDR_POWERUP_PAGE: usize = 0x0073;
const ADDR_MISC_PAGE: usize = 0x007a;
const ADDR_PLAYER_X: usize = 0x0086;
const ADDR_ENEMY_X: usize = 0x0087;
const ADDR_POWERUP_X: usize = 0x008c;
const ADDR_MISC_X: usize = 0x0093;
const ADDR_PLAYER_VY: usize = 0x009f;
const ADDR_ENEMY_VY: usize = 0x00a0;
const ADDR_POWERUP_VY: usize = 0x00a5;
const ADDR_MISC_VY: usize = 0x00ac;
const ADDR_PLAYER_Y_HI: usize = 0x00b5;
const ADDR_ENEMY_Y_HI: usize = 0x00b6;
const ADDR_POWERUP_Y_HI: usize = 0x00bb;
const ADDR_MISC_Y_HI: usize = 0x00c2;
const ADDR_PLAYER_Y: usize = 0x00ce;
const ADDR_ENEMY_Y: usize = 0x00cf;
const ADDR_POWERUP_Y: usize = 0x00d4;
const ADDR_MISC_Y: usize = 0x00db;
const ADDR_BOWSER_ANIM: usize = 0x0363;
const ADDR_BOWSER_SPEED: usize = 0x0365;
const ADDR_FIREBAR_SPEED: usize = 0x0388;
const ADDR_LIFT_RIDER: usize = 0x03a2;
const ADDR_ENEMY_Y_REM: usize = 0x0417;
const ADDR_ENEMY_VY_FRAC: usize = 0x0434;
const ADDR_CURRENT_X_HI: usize = 0x046b;
const ADDR_CURRENT_X_LO: usize = 0x0471;
const ADDR_CURRENT_WIDTH: usize = 0x0477;
const ADDR_ENEMY_BOX_INDEX: usize = 0x049a;
const ADDR_POWERUP_BOX_INDEX: usize = 0x049f;
const ADDR_BLOCK_BUFFER: usize = 0x0500;
const ADDR_HARD_MODE: usize = 0x06cc;
const ADDR_SWIMMING_FLAG: usize = 0x0704;
const ADDR_CAM_PAGE: usize = 0x071a;
const ADDR_CAM_X: usize = 0x071c;
const ADDR_LOADER_PAGE: usize = 0x0725;
const ADDR_LOADER_COL: usize = 0x0726;
// Non-zero (`3`) in Cloud Bonus rooms (`0x2B`, `0x34`) where dropping off the bottom
// (`$00B5 >= 2`) exits cleanly back to the main level instead of killing Mario (`$B18F`).
const ADDR_CLOUD_TYPE_OVERRIDE: usize = 0x0743;
// Current loaded area type (`0` water, `1` overworld, `2` underground, `3` castle)
// and within-type area index (`0..31`), written only during area load (`$9C0F`/`$9C2E`).
// Avoid `$0750` (`AreaPointer`), which SMB1's pipe parser (`$C242`) overwrites mid-level
// with the next enterable pipe's destination pointer as soon as that pipe scrolls on screen.
const ADDR_AREA_TYPE: usize = 0x074e;
const ADDR_AREA_INDEX: usize = 0x074f;
const ADDR_PLAYER_SIZE: usize = 0x0754;
const ADDR_PLAYER_STATUS: usize = 0x0756;
const ADDR_LIVES: usize = 0x075a;
const ADDR_LEVEL: usize = 0x075c;
const ADDR_WORLD: usize = 0x075f;
const ADDR_AREA: usize = 0x0760;
const ADDR_OPER_MODE: usize = 0x0770;
const ADDR_OPER_TASK: usize = 0x0772;
const ADDR_ENEMY_TIMER: usize = 0x078a;
const ADDR_TIMER_HUNDREDS: usize = 0x07f8;
const ADDR_TIMER_TENS: usize = 0x07f9;
const ADDR_TIMER_ONES: usize = 0x07fa;

// Authentic NTSC SMB1 ROM signatures (distinguishing `smb.nes` from other NROM 32K/8K
// cartridges such as `Xevious.nes`, which carries "NINTENDO" in PRG-ROM rather than CHR-ROM):
// - "NINTENDO" in SMB1's title-screen nametable embedded in CHR-ROM (`$1FAB`)
// - "MARIO" (`$8755`) and "WORLD" (`$875D`) status-bar strings in PRG-ROM
const SMB1_CHR_TITLE_SIGNATURE: [u8; 8] = [0x17, 0x12, 0x17, 0x1d, 0x0e, 0x17, 0x0d, 0x18];
const SMB1_PRG_MARIO_SIGNATURE: [u8; 5] = [0x16, 0x0a, 0x1b, 0x12, 0x18];
const SMB1_PRG_WORLD_SIGNATURE: [u8; 5] = [0x20, 0x18, 0x1b, 0x15, 0x0d];

static REGISTERED_ROM: OnceLock<RwLock<Option<Arc<CartridgeImage>>>> = OnceLock::new();

fn rom_slot() -> &'static RwLock<Option<Arc<CartridgeImage>>> {
    REGISTERED_ROM.get_or_init(|| RwLock::new(None))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NesSmbCase {
    pub seed: u64,
    pub pattern: NesSmbCoursePattern,
    /// Selects a second deterministic title-screen Start timing phase so paired
    /// fitness checks robustness across frame-parity/RNG alignment.
    pub entrance_right: bool,
    pub width: u16,
    pub height: u16,
}

impl NesSmbCase {
    pub const fn seeded(seed: u64, pattern: NesSmbCoursePattern, entrance_right: bool) -> Self {
        Self {
            seed,
            pattern,
            entrance_right,
            width: SMB_VISIBLE_CROP.width as u16,
            height: SMB_VISIBLE_CROP.height as u16,
        }
    }

    pub const fn visit_ticks(self) -> u64 {
        self.pattern.visit_ticks()
    }

    pub const fn start_level(self) -> (u8, u8) {
        self.pattern.start_level(self.seed)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NesSmbGymCase {
    pub seed: u64,
    pub pattern: NesSmbGymCoursePattern,
    /// Mirrors 1-screen bidirectional/switchback arenas left↔right, and flips
    /// title-screen Start timing parity on scrolling gym runs and real slices.
    pub entrance_right: bool,
    pub width: u16,
    pub height: u16,
}

impl NesSmbGymCase {
    pub const fn seeded(seed: u64, pattern: NesSmbGymCoursePattern, entrance_right: bool) -> Self {
        Self {
            seed,
            pattern,
            entrance_right,
            width: SMB_VISIBLE_CROP.width as u16,
            height: SMB_VISIBLE_CROP.height as u16,
        }
    }

    pub const fn visit_ticks(self) -> u64 {
        self.pattern.visit_ticks()
    }
}

/// Maps 1-based `(world, level)` (`1..=8`, `1..=4`) to SMB1's `$0760` area slot.
/// Worlds 1, 2, 4, and 7 spend slot `$01` on the pipe transition into level 2,
/// so levels 2..=4 occupy slots `2..=4` in those worlds and `1..=3` elsewhere.
pub const fn level_area_slot(world: u8, level: u8) -> Option<u8> {
    if world == 0 || world > 8 || level == 0 || level > 4 {
        return None;
    }
    let w0 = world - 1;
    let pipe_world = w0 == 0 || w0 == 1 || w0 == 3 || w0 == 6;
    Some(if pipe_world && level > 1 {
        level
    } else {
        level - 1
    })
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
            "SMB ROM revision mismatch: run recorded {expected}, local ROM is {actual}"
        ));
    }
    Ok(())
}

fn has_smb1_filename_hint(filename_hint: Option<&str>) -> bool {
    filename_hint.is_some_and(|name| {
        let lower = name.to_ascii_lowercase();
        lower.contains("super mario bros")
            || lower.contains("super_mario_bros")
            || lower.contains("smb1")
            || lower == "smb.nes"
            || lower == "smb"
    })
}

fn has_smb1_rom_signature(image: &CartridgeImage) -> bool {
    image
        .chr_rom()
        .windows(SMB1_CHR_TITLE_SIGNATURE.len())
        .any(|w| w == SMB1_CHR_TITLE_SIGNATURE)
        && image
            .prg_rom()
            .windows(SMB1_PRG_MARIO_SIGNATURE.len())
            .any(|w| w == SMB1_PRG_MARIO_SIGNATURE)
        && image
            .prg_rom()
            .windows(SMB1_PRG_WORLD_SIGNATURE.len())
            .any(|w| w == SMB1_PRG_WORLD_SIGNATURE)
}

/// Checks whether a parsed cartridge matches the NTSC *Super Mario Bros.* (NROM 32K/8K)
/// hardware profile and either carries SMB1's PRG+CHR signatures or a matching filename hint.
pub fn is_smb1_cartridge(image: &CartridgeImage, filename_hint: Option<&str>) -> bool {
    let meta = image.metadata();
    if meta.mapper != 0
        || meta.prg_rom_len != 32_768
        || meta.chr_rom_len != 8_192
        || meta.chr_is_ram
    {
        return false;
    }
    if has_smb1_rom_signature(image) {
        return true;
    }
    has_smb1_filename_hint(filename_hint)
}

/// Loads and parses an external `.nes` file without modifying any process-global ROM state.
pub fn load_rom_path(path: &Path) -> Result<Arc<CartridgeImage>, String> {
    let meta = fs::metadata(path)
        .map_err(|e| format!("Could not read SMB ROM {}: {e}", path.display()))?;
    if meta.len() > MAX_ROM_BYTES {
        return Err(format!("SMB ROM {} exceeds 16 MiB limit", path.display()));
    }
    let bytes =
        fs::read(path).map_err(|e| format!("Could not read SMB ROM {}: {e}", path.display()))?;
    let image = CartridgeImage::parse(&bytes)
        .map_err(|e| format!("Invalid NES ROM {}: {e}", path.display()))?;
    Ok(Arc::new(image))
}

/// Loads an external `.nes` file and registers it as the process-level SMB1 training ROM.
pub fn register_rom_path(path: &Path) -> Result<Arc<CartridgeImage>, String> {
    let arc = load_rom_path(path)?;
    register_rom_image(Arc::clone(&arc));
    Ok(arc)
}

/// Registers an already-parsed cartridge image for SMB1 training or tests.
pub fn register_rom_image(image: Arc<CartridgeImage>) {
    *rom_slot().write().unwrap() = Some(image);
}

/// Clears any process-registered SMB1 ROM override (useful in tests).
#[cfg(test)]
pub fn clear_registered_rom() {
    *rom_slot().write().unwrap() = None;
}

pub(super) fn default_roms_dir() -> Option<PathBuf> {
    if let Some(override_dir) = env::var_os("SPACEWARS_CONFIG_DIR") {
        return Some(PathBuf::from(override_dir).join("roms"));
    }
    #[cfg(target_os = "windows")]
    let config_root = env::var_os("APPDATA").map(|dir| PathBuf::from(dir).join("spacewars"));
    #[cfg(target_os = "macos")]
    let config_root = env::var_os("HOME").map(|home| {
        PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("spacewars")
    });
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    let config_root = env::var_os("XDG_CONFIG_HOME")
        .filter(|dir| !dir.is_empty())
        .map(|dir| PathBuf::from(dir).join("spacewars"))
        .or_else(|| {
            env::var_os("HOME").map(|home| PathBuf::from(home).join(".config").join("spacewars"))
        });
    config_root.map(|root| root.join("roms"))
}

pub(super) fn discover_smb_rom_in_dir_matching(
    dir: &Path,
    expected_identity: Option<&str>,
) -> Option<Arc<CartridgeImage>> {
    let entries = fs::read_dir(dir).ok()?;
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("nes"))
        })
        .collect();
    paths.sort();

    let mut named_sig_match: Option<Arc<CartridgeImage>> = None;
    let mut sig_match: Option<Arc<CartridgeImage>> = None;
    let mut fallback: Option<Arc<CartridgeImage>> = None;
    for path in paths {
        let Ok(arc) = load_rom_path(&path) else {
            continue;
        };
        if let Some(expected) = expected_identity
            && verify_rom_identity(&arc, expected).is_ok()
        {
            return Some(arc);
        }
        let hint = path.file_name().and_then(|s| s.to_str());
        if is_smb1_cartridge(&arc, hint) {
            // Prefer an exact PRG+CHR signature + SMB filename match over a
            // signature-only match (e.g. an SMB1 ROM hack sorted alphabetically earlier).
            if has_smb1_rom_signature(&arc) {
                if has_smb1_filename_hint(hint) {
                    if expected_identity.is_none() {
                        return Some(arc);
                    }
                    if named_sig_match.is_none() {
                        named_sig_match = Some(arc);
                    }
                } else if sig_match.is_none() {
                    sig_match = Some(arc);
                }
            } else if fallback.is_none() {
                fallback = Some(arc);
            }
        }
    }
    named_sig_match.or(sig_match).or(fallback)
}

/// Resolves an immutable SMB1 cartridge for a specific run without mutating
/// any process-global ROM state.
///
/// Precedence:
/// 1. `explicit_override` (e.g. CLI `--rom <PATH>`) — authoritative; fails if unreadable or mismatched.
/// 2. Process-registered ROM (`register_rom_path` / `register_rom_image`).
/// 3. `SPACEWARS_NES_SMB_ROM` environment variable.
/// 4. `saved_rom_path` recorded in a local run's checkpoint (skipped cleanly if moved/deleted).
/// 5. Auto-discovery in `<config-dir>/roms/` (preferring an exact `expected_identity` match).
pub fn resolve_rom_for_run(
    explicit_override: Option<&Path>,
    saved_rom_path: Option<&Path>,
    expected_identity: Option<&str>,
) -> Result<Arc<CartridgeImage>, String> {
    resolve_rom_for_run_in_dir(
        explicit_override,
        saved_rom_path,
        expected_identity,
        default_roms_dir().as_deref(),
    )
}

pub(crate) fn resolve_rom_for_run_in_dir(
    explicit_override: Option<&Path>,
    saved_rom_path: Option<&Path>,
    expected_identity: Option<&str>,
    roms_dir: Option<&Path>,
) -> Result<Arc<CartridgeImage>, String> {
    if let Some(path) = explicit_override {
        let image = load_rom_path(path)?;
        if let Some(expected) = expected_identity {
            verify_rom_identity(&image, expected)?;
        }
        return Ok(image);
    }

    let mut mismatch_err: Option<String> = None;
    let mut try_candidate = |image: Arc<CartridgeImage>| -> Option<Arc<CartridgeImage>> {
        if let Some(expected) = expected_identity {
            match verify_rom_identity(&image, expected) {
                Ok(()) => Some(image),
                Err(err) => {
                    if mismatch_err.is_none() {
                        mismatch_err = Some(err);
                    }
                    None
                }
            }
        } else {
            Some(image)
        }
    };

    if let Some(img) = rom_slot().read().unwrap().as_ref().cloned()
        && let Some(matched) = try_candidate(img)
    {
        return Ok(matched);
    }
    if let Some(env_path) = env::var_os(ENV_SMB_ROM)
        && !env_path.is_empty()
        && let Ok(img) = load_rom_path(Path::new(&env_path))
        && let Some(matched) = try_candidate(img)
    {
        return Ok(matched);
    }
    if let Some(saved) = saved_rom_path
        && saved.is_file()
        && let Ok(img) = load_rom_path(saved)
        && let Some(matched) = try_candidate(img)
    {
        return Ok(matched);
    }
    if let Some(dir) = roms_dir
        && let Some(found) = discover_smb_rom_in_dir_matching(dir, expected_identity)
        && let Some(matched) = try_candidate(found)
    {
        return Ok(matched);
    }

    if let Some(err) = mismatch_err {
        return Err(err);
    }
    Err(
        "Super Mario Bros. ROM not found. Pass --rom <PATH>, set SPACEWARS_NES_SMB_ROM, \
         or place an NTSC Super Mario Bros. (.nes) ROM in your Space-Wars roms/ directory."
            .into(),
    )
}

/// Resolves and verifies the NTSC SMB1 ROM specifically required by `nes-smb-gym`
/// (`VERIFIED_SMB1_IDENTITY`) before creating a training directory or checkpoint.
pub fn resolve_gym_rom_for_run(
    explicit_override: Option<&Path>,
    saved_rom_path: Option<&Path>,
    expected_identity: Option<&str>,
) -> Result<Arc<CartridgeImage>, String> {
    let image = resolve_rom_for_run(explicit_override, saved_rom_path, expected_identity)?;
    gym::verify_gym_rom(&image)?;
    Ok(image)
}

/// Resolves the SMB1 ROM from (1) explicit registration, (2) `SPACEWARS_NES_SMB_ROM`,
/// or (3) auto-discovery in `<config-dir>/roms/`, without mutating global state.
pub fn resolve_rom() -> Result<Arc<CartridgeImage>, String> {
    resolve_rom_for_run(None, None, None)
}

#[cfg(test)]
pub(crate) fn resolve_rom_in_dir(roms_dir: Option<&Path>) -> Result<Arc<CartridgeImage>, String> {
    resolve_rom_for_run_in_dir(None, None, None, roms_dir)
}

/// Returns true when an SMB1 enemy slot ID (`$0016..$001A`) is a moving platform
/// or elevator (`0x24..=0x2C`) that provides dynamic solid support.
#[inline]
pub fn is_smb_lift_id(enemy_id: u8) -> bool {
    (0x24..=0x2c).contains(&enemy_id)
}

/// Returns true when an SMB1 enemy slot ID (`$0016..$001A`) is a rotating
/// castle firebar (`0x1B..=0x1F`).
#[inline]
pub fn is_smb_firebar_id(enemy_id: u8) -> bool {
    (0x1b..=0x1f).contains(&enemy_id)
}

/// Returns true when an SMB1 object ID (`$0016..$001A`) is an enemy or lethal
/// projectile (including Bullet Bill `0x33` and Bowser `0x2D`), excluding
/// moving platforms (`0x24..=0x2C`), firebars (`0x1B..=0x1F`, emitted via
/// [`FIREBAR_POSITIONS`]), power-ups (`0x2E`), vines (`0x2F`), flags
/// (`0x30`/`0x31`), jumpsprings (`0x32`), fireworks (`0x16`), and spawners.
#[inline]
pub fn is_smb_hazard_id(enemy_id: u8) -> bool {
    matches!(enemy_id, 0x00..=0x15 | 0x20..=0x22 | 0x2d | 0x33)
}

/// Returns true when slot 5 (`$001B`) holds an actual power-up object
/// (Super Mushroom, Fire Flower, Starman, or 1-Up Mushroom) rather than
/// level-management objects such as the flagpole flag (`0x30`) or vine (`0x2f`).
#[inline]
pub fn is_smb_powerup_id(object_id: u8) -> bool {
    object_id == 0x2e
}

#[inline]
fn enemy_box_for_slot(enemy_id: u8, box_idx: u8) -> (f32, f32, f32, f32) {
    let idx = usize::from(box_idx);
    if idx != 0 && idx < OBJECT_BOX_TABLE.len() {
        return OBJECT_BOX_TABLE[idx];
    }
    let fallback = match enemy_id {
        0x00..=0x05 | 0x07 | 0x09 | 0x0d..=0x11 => 0,
        0x0c => 9,
        0x2d => 11,
        0x08 | 0x14 | 0x15 | 0x33 => 3,
        _ => 2,
    };
    OBJECT_BOX_TABLE[fallback]
}

#[inline]
fn lift_box_for_slot(enemy_id: u8, box_idx: u8) -> (f32, f32, f32, f32) {
    let idx = usize::from(box_idx);
    if (4..=6).contains(&idx) {
        return OBJECT_BOX_TABLE[idx];
    }
    let fallback = if enemy_id == 0x28 { 6 } else { 5 };
    OBJECT_BOX_TABLE[fallback]
}

#[inline]
fn firebar_fold(phase: u8) -> usize {
    let p = phase & 15;
    usize::from(if p <= 8 { p } else { 16 - p })
}

/// Decodes enemy `(vx, vy)` in world Y-up px/s using each SMB1 enemy handler's
/// actual RAM semantics (since `$0058+n` and `$00A0+n` are reused for timers,
/// swim phases, or target rows by several enemy types).
#[inline]
fn enemy_velocity_world_px_s(ram: &[u8], slot: usize, active: u8, enemy_id: u8) -> (f32, f32) {
    match enemy_id {
        // Blooper (`$CB89`): `$00A0` is swim phase, `$0058` horizontal whole px/frame,
        // `$0434` upward rise whole px/frame, `$0046` facing (`1` east, `2` west).
        0x07 => {
            if (ram[ADDR_ENEMY_VY + slot] & 0x02) != 0 {
                // Floating down 1 px every 2nd frame.
                (0.0, -30.0)
            } else {
                let speed_x = f32::from(ram[ADDR_ENEMY_VX + slot]) * 60.0;
                let vx = if ram[ADDR_ENEMY_FACING + slot] == 1 {
                    speed_x
                } else {
                    -speed_x
                };
                let vy = f32::from(ram[ADDR_ENEMY_VY_FRAC + slot]) * 60.0;
                (vx, vy)
            }
        }
        // Bullet Bills (`$BA20`): pure horizontal motion while alive.
        0x08 | 0x33 => (
            f32::from(ram[ADDR_ENEMY_VX + slot] as i8) * (60.0 / 16.0),
            0.0,
        ),
        // Swimming Cheep-Cheeps (`$CC4A`): always move west (`0x40`/`0x80` sub-px/frame);
        // slots 2..4 bob vertically (`0x20` sub-px/frame = 7.5 px/s) keyed by `$0058 >= 0x10`.
        0x0a | 0x0b => {
            let vx = if enemy_id == 0x0a { -15.0 } else { -30.0 };
            let vy = if slot >= 2 {
                if ram[ADDR_ENEMY_VX + slot] >= 0x10 {
                    -7.5
                } else {
                    7.5
                }
            } else {
                0.0
            };
            (vx, vy)
        }
        // Podoboo lava bubble (`$C9B0`): pure vertical hopper motion.
        0x0c => {
            let vy = -(f32::from(ram[ADDR_ENEMY_VY + slot] as i8)
                + f32::from(ram[ADDR_ENEMY_VY_FRAC + slot]) / 256.0)
                * 60.0;
            (0.0, vy)
        }
        // Piranha Plant (`$D3B0`): pure vertical motion (`$0058` signed px every odd frame
        // when `$00A0 != 0` and wait timer `$078A+slot == 0`).
        0x0d => {
            let moving = ram[ADDR_ENEMY_VY + slot] != 0 && ram[ADDR_ENEMY_TIMER + slot] == 0;
            let vy = if moving {
                -f32::from(ram[ADDR_ENEMY_VX + slot] as i8) * 30.0
            } else {
                0.0
            };
            (0.0, vy)
        }
        // Vertical hovering Red Paratroopa: pure vertical motion.
        0x0f => {
            let vy = -(f32::from(ram[ADDR_ENEMY_VY + slot] as i8)
                + f32::from(ram[ADDR_ENEMY_VY_FRAC + slot]) / 256.0)
                * 60.0;
            (0.0, vy)
        }
        // Horizontal hovering Green Paratroopa (`$CB25`): patrol ramp magnitude in `$0058`,
        // direction in `$00A0 & 2`, plus ±15 px/s vertical sway (`±1 px` every 4 frames,
        // downward when `$0009 & 0x40 != 0`).
        0x10 => {
            let mag = f32::from(ram[ADDR_ENEMY_VX + slot]) * (60.0 / 16.0);
            let vx = if (ram[ADDR_ENEMY_VY + slot] & 0x02) != 0 {
                mag
            } else {
                -mag
            };
            let vy = if (ram[ADDR_FRAME_COUNTER] & 0x40) != 0 {
                -15.0
            } else {
                15.0
            };
            (vx, vy)
        }
        // Lakitu (`MoveLakitu`): constant altitude (`$00A0` stores direction, not vertical speed).
        0x11 => (
            f32::from(ram[ADDR_ENEMY_VX + slot] as i8) * (60.0 / 16.0),
            0.0,
        ),
        // Bowser's Flame (`$D1F0`): fixed westward step (`-75 px/s` normal, `-82.5 px/s` hard)
        // plus whole-pixel vertical approach (`$0434`) until `$00CF == target` (`$0417 & 3`).
        0x15 => {
            let hard = ram[ADDR_HARD_MODE] != 0;
            let vx = -(1.0 + if hard { 0x60_u8 } else { 0x40 } as f32 / 256.0) * 60.0;
            let target = [0x90_u8, 0x80, 0x70, 0x90][usize::from(ram[ADDR_ENEMY_Y_REM + slot] & 3)];
            let vy = if ram[ADDR_ENEMY_Y + slot] == target {
                0.0
            } else {
                -f32::from(ram[ADDR_ENEMY_VY_FRAC + slot] as i8) * 60.0
            };
            (vx, vy)
        }
        // Bowser (`$D07F`): linked rear body (`active & 0x80 != 0`) follows the front slot's
        // motion. `$D07F` only runs `fall()` when `$078A+front == 0` (and initializes `-2` on
        // `== 1`); while grounded (`jump_timer > 1`), `$00A0+front` retains stale bytes from
        // prior slot occupants (e.g. a `$15` flame's `$0B` -> `-660 px/s`). `$D0B0–$D0CF`
        // skips walking at `x_lo >= 0xC8` only while `jump_timer != 0` and Mario is strictly
        // to Bowser's right (signed 16-bit `$E143` comparison, not the stale facing byte).
        0x2d => {
            let front_slot = if (active & 0x80) != 0 {
                usize::from(active & 0x07).min(4)
            } else {
                slot
            };
            let jump_timer = ram[ADDR_ENEMY_TIMER + front_slot];
            let bowser_x = (u16::from(ram[ADDR_ENEMY_PAGE + front_slot]) << 8)
                | u16::from(ram[ADDR_ENEMY_X + front_slot]);
            let mario_strictly_right =
                (SmbAdapter::mario_world_x_u16(ram).wrapping_sub(bowser_x) as i16) > 0;
            let skip_walk =
                jump_timer != 0 && mario_strictly_right && ram[ADDR_ENEMY_X + front_slot] >= 0xc8;
            let vx = if (ram[ADDR_BOWSER_ANIM] & 0x80) != 0 || skip_walk {
                0.0
            } else {
                f32::from(ram[ADDR_BOWSER_SPEED] as i8) * 15.0
            };
            let vy = if jump_timer > 1 {
                0.0
            } else {
                -(f32::from(ram[ADDR_ENEMY_VY + front_slot] as i8)
                    + f32::from(ram[ADDR_ENEMY_VY_FRAC + front_slot]) / 256.0)
                    * 60.0
            };
            (vx, vy)
        }
        // Standard horizontal/vertical movers (Koopas, Goomba, Hammer Bro, hopping Paratroopa,
        // Spinies, flying Cheep-Cheep). Grounded walkers/shells do not run gravity; airborne
        // states (`$CA77–$CA98`: `state & 0x40 != 0` for falling kicked shells `0xC4`, or
        // `state & 0x80 == 0 && (state & 7) in {1, 2, 5}` for falling walkers/stationary shells
        // and bumped enemies) and arcing movers integrate fixed-point `$00A0 + $0434 / 256`.
        _ => {
            let vx = f32::from(ram[ADDR_ENEMY_VX + slot] as i8) * (60.0 / 16.0);
            let state = ram[ADDR_ENEMY_STATE + slot];
            let airborne =
                (state & 0x40) != 0 || ((state & 0x80) == 0 && matches!(state & 0x07, 1 | 2 | 5));
            let grounded_walker = matches!(enemy_id, 0x00..=0x03 | 0x06) && !airborne;
            let vy = if grounded_walker {
                0.0
            } else {
                -(f32::from(ram[ADDR_ENEMY_VY + slot] as i8)
                    + f32::from(ram[ADDR_ENEMY_VY_FRAC + slot]) / 256.0)
                    * 60.0
            };
            (vx, vy)
        }
    }
}

/// Decodes moving platform / elevator (`0x24..=0x2C`) `(vx, vy)` in world Y-up px/s.
///
/// `$28` patrol lifts store unsigned magnitude in `$0058` and direction in `$00A0 & 2`
/// (`$CB66`); `$2A` shuttles store signed horizontal speed in `$0058`; `$29` drop lifts
/// (`$D631`) skip gravity while un-ridden (`$03A2+slot & 0x80 != 0`) leaving stale `$00A0`;
/// other vertical lifts integrate `$00A0 + $0434 / 256`.
#[inline]
fn lift_velocity_world_px_s(ram: &[u8], slot: usize, enemy_id: u8) -> (f32, f32) {
    match enemy_id {
        0x28 => {
            let mag = f32::from(ram[ADDR_ENEMY_VX + slot]) * (60.0 / 16.0);
            let vx = if (ram[ADDR_ENEMY_VY + slot] & 0x02) != 0 {
                mag
            } else {
                -mag
            };
            (vx, 0.0)
        }
        0x29 => {
            if (ram[ADDR_LIFT_RIDER + slot] & 0x80) != 0 {
                (0.0, 0.0)
            } else {
                let vy_px_per_frame = f32::from(ram[ADDR_ENEMY_VY + slot] as i8)
                    + f32::from(ram[ADDR_ENEMY_VY_FRAC + slot]) / 256.0;
                (0.0, -vy_px_per_frame * 60.0)
            }
        }
        0x2a => (
            f32::from(ram[ADDR_ENEMY_VX + slot] as i8) * (60.0 / 16.0),
            0.0,
        ),
        _ => {
            let vy_px_per_frame = f32::from(ram[ADDR_ENEMY_VY + slot] as i8)
                + f32::from(ram[ADDR_ENEMY_VY_FRAC + slot]) / 256.0;
            (0.0, -vy_px_per_frame * 60.0)
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct AreaProgressBounds {
    max_valid_x: i32,
    dead_end_x: Option<i32>,
    flagpole_x: Option<i32>,
}

impl AreaProgressBounds {
    #[inline]
    const fn clamp_only(max_valid_x: i32) -> Self {
        Self {
            max_valid_x,
            dead_end_x: None,
            flagpole_x: None,
        }
    }

    #[inline]
    const fn warp_corridor(max_valid_x: i32, dead_end_x: i32) -> Self {
        Self {
            max_valid_x,
            dead_end_x: Some(dead_end_x),
            flagpole_x: None,
        }
    }

    /// Flagpole area: clamp progress at `flagpole_x`; terminate once SMB1's
    /// left-locked camera scrolls the flagpole off the left edge (`cam_x > flagpole_x + 16`),
    /// with a fallback `flagpole_x + 160` guard for synthetic tests without camera scroll.
    #[inline]
    const fn flagpole(flagpole_x: i32) -> Self {
        Self {
            max_valid_x: flagpole_x,
            dead_end_x: Some(flagpole_x + 160),
            flagpole_x: Some(flagpole_x),
        }
    }
}

/// Shared production scoring state for 1-screen bidirectional SMB Gym rooms
/// (`GymGoal::Waypoints { bidirectional: true }`), invoked identically by both
/// real-NES [`SmbAdapter`] and standalone [`sketch_sim::SmbSketchEpisode`] so
/// geodesic progress, liveness gating, waypoint capture, and stall budgets
/// never drift between simulators.
#[derive(Debug, Clone)]
pub(in crate::nes_training) struct BidirGymScorer {
    pattern: NesSmbGymCoursePattern,
    points: [gym::GymWaypoint; 4],
    leg_count: usize,
    leg_start_pos: Vec2,
    leg_start_dist_px: f32,
    leg_geodesic: Option<gym::RoomGeodesicField>,
    last_ground_row: usize,
    active_leg: usize,
    /// Latched true once Mario advances at least two tiles (`32 px`)
    /// horizontally closer to Leg 0's waypoint (or completes Leg 0), so
    /// vertical jumps against the wrong wall never earn `gap_reached`.
    bidir_advanced_toward_wp0: bool,
    max_progress_px: u32,
    stage_stall_anchor_px: u32,
    active_stall_ticks: u64,
    cleared: bool,
}

#[derive(Debug, Clone, Copy)]
pub(in crate::nes_training) struct BidirGymStepInput {
    pub tick: u64,
    pub player_pos: Vec2,
    pub top_screen_y: f32,
    pub player_vy_px_frame: i8,
    pub grounded: bool,
    pub gameplay_active: bool,
    pub died: bool,
    pub player_status: u8,
}

impl BidirGymScorer {
    pub(in crate::nes_training) fn from_goal(
        pattern: NesSmbGymCoursePattern,
        goal: gym::GymGoal,
    ) -> Option<Self> {
        let gym::GymGoal::Waypoints {
            points,
            len,
            bidirectional: true,
            ..
        } = goal
        else {
            return None;
        };
        Some(Self {
            pattern,
            points,
            leg_count: usize::from(len).max(1),
            leg_start_pos: Vec2::ZERO,
            leg_start_dist_px: 16.0,
            leg_geodesic: None,
            last_ground_row: 10,
            active_leg: 0,
            bidir_advanced_toward_wp0: false,
            max_progress_px: 0,
            stage_stall_anchor_px: 0,
            active_stall_ticks: 0,
            cleared: false,
        })
    }

    pub(in crate::nes_training) fn build_room_geodesic_from_tiles(
        tiles: &[[u8; SMB_GRID_ROWS]; gym::RoomGeodesicField::COLS],
        pattern: NesSmbGymCoursePattern,
        wp: gym::GymWaypoint,
    ) -> gym::RoomGeodesicField {
        let mut solid = [[false; gym::RoomGeodesicField::ROWS]; gym::RoomGeodesicField::COLS];
        for (c, col_solid) in solid.iter_mut().enumerate() {
            for (r, cell) in col_solid.iter_mut().enumerate() {
                *cell = matches!(
                    classify_metatile(tiles[c][r]),
                    SmbTileKind::Solid | SmbTileKind::Spring
                );
            }
        }
        // T0 `GymBasics` includes running-required `h=5` pipes; T1/T3
        // multi-waypoint rooms climb `2–3` tiles per step and have 5-tile
        // floor-to-wing cliffs that must route via the intermediate ledge/bridge.
        let max_climb = if pattern == NesSmbGymCoursePattern::GymBasics {
            5
        } else {
            4
        };
        gym::RoomGeodesicField::build(&solid, wp, max_climb)
    }

    fn init_leg_geodesic(
        &mut self,
        tiles: &[[u8; SMB_GRID_ROWS]; gym::RoomGeodesicField::COLS],
        start_pos: Vec2,
        top_screen_y: f32,
        grounded: bool,
    ) {
        let foot_center_screen_y = top_screen_y + 24.0;
        let cur_row = ((foot_center_screen_y - SMB_GRID_TOP_Y) / SMB_TILE_PX)
            .floor()
            .clamp(0.0, (SMB_GRID_ROWS - 1) as f32) as usize;
        self.leg_start_pos = start_pos;
        self.last_ground_row = cur_row;
        let wp = self.points[self.active_leg.min(self.leg_count - 1)];
        let field = Self::build_room_geodesic_from_tiles(tiles, self.pattern, wp);
        let max_climb = field.max_climb();
        let euclid = (start_pos - Vec2::new(wp.x, wp.y)).length().max(16.0);
        self.leg_start_dist_px =
            match field.query(start_pos.x, foot_center_screen_y, grounded, max_climb) {
                gym::RoomGeodesicSample::DistancePx(d) => d,
                gym::RoomGeodesicSample::InPitAbyss | gym::RoomGeodesicSample::Unreachable => {
                    euclid
                }
            }
            .max(16.0);
        self.leg_geodesic = Some(field);
    }

    pub(in crate::nes_training) fn reset(
        &mut self,
        tiles: &[[u8; SMB_GRID_ROWS]; gym::RoomGeodesicField::COLS],
        start_pos: Vec2,
        top_screen_y: f32,
        grounded: bool,
    ) {
        self.active_leg = 0;
        self.bidir_advanced_toward_wp0 = false;
        self.max_progress_px = 0;
        self.stage_stall_anchor_px = 0;
        self.active_stall_ticks = 0;
        self.cleared = false;
        self.init_leg_geodesic(tiles, start_pos, top_screen_y, grounded);
    }

    #[inline]
    pub(in crate::nes_training) fn active_leg(&self) -> usize {
        self.active_leg
    }

    #[inline]
    pub(in crate::nes_training) fn active_waypoint(&self) -> gym::GymWaypoint {
        self.points[self.active_leg.min(self.leg_count - 1)]
    }

    pub(in crate::nes_training) fn step(
        &mut self,
        tiles: &[[u8; SMB_GRID_ROWS]; gym::RoomGeodesicField::COLS],
        input: BidirGymStepInput,
    ) -> DuckProgress {
        if input.gameplay_active && !self.cleared {
            let cur_leg = self.active_leg.min(self.leg_count - 1);
            let wp = self.points[cur_leg];
            let feet_world_y = screen_to_world_y(input.top_screen_y + 32.0);
            let reached = if let Some(surface_y) = wp.require_grounded_y {
                input.grounded
                    && (input.player_pos.x - wp.x).abs() <= wp.half_width
                    && (surface_y - 4.0..=surface_y + 12.0).contains(&feet_world_y)
            } else {
                (input.player_pos.x - wp.x).abs() <= wp.half_width
                    && (input.player_pos.y - wp.y).abs() <= 18.0
            };

            if cur_leg == 0 && !self.bidir_advanced_toward_wp0 {
                let start_dx = (self.leg_start_pos.x - wp.x).abs();
                let cur_dx = (input.player_pos.x - wp.x).abs();
                if cur_dx + 2.0 * SMB_TILE_PX <= start_dx {
                    self.bidir_advanced_toward_wp0 = true;
                }
            }

            let mut made_progress = false;
            let total_progress = if reached {
                self.bidir_advanced_toward_wp0 = true;
                let next_leg = self.active_leg + 1;
                if next_leg >= self.leg_count {
                    self.cleared = true;
                    Some((self.leg_count as u32).saturating_mul(SMB_CHECKPOINT_PX))
                } else {
                    self.active_leg = next_leg;
                    self.init_leg_geodesic(
                        tiles,
                        input.player_pos,
                        input.top_screen_y,
                        input.grounded,
                    );
                    let base = (next_leg as u32).saturating_mul(SMB_CHECKPOINT_PX);
                    self.stage_stall_anchor_px = base;
                    made_progress = true;
                    Some(base)
                }
            } else {
                let foot_center_screen_y = input.top_screen_y + 24.0;
                let cur_row = ((foot_center_screen_y - SMB_GRID_TOP_Y) / SMB_TILE_PX)
                    .floor()
                    .clamp(0.0, (SMB_GRID_ROWS - 1) as f32) as usize;
                if input.grounded {
                    self.last_ground_row = cur_row;
                }
                let target = Vec2::new(wp.x, wp.y);
                let euclid_d = (input.player_pos - target).length();
                let sample = if let Some(field) = self.leg_geodesic.as_ref() {
                    let max_climb = field.max_climb();
                    let cur_j = if input.grounded {
                        max_climb
                    } else if input.player_vy_px_frame > 0 || cur_row > self.last_ground_row {
                        0
                    } else {
                        let risen = self.last_ground_row.saturating_sub(cur_row) as u8;
                        max_climb.saturating_sub(risen)
                    };
                    match field.query(
                        input.player_pos.x,
                        foot_center_screen_y,
                        input.grounded,
                        cur_j,
                    ) {
                        gym::RoomGeodesicSample::DistancePx(geo_d) => {
                            Some((self.leg_start_dist_px.max(16.0), geo_d))
                        }
                        gym::RoomGeodesicSample::InPitAbyss => None,
                        gym::RoomGeodesicSample::Unreachable => {
                            Some(((self.leg_start_pos - target).length().max(16.0), euclid_d))
                        }
                    }
                } else {
                    Some(((self.leg_start_pos - target).length().max(16.0), euclid_d))
                };
                sample.map(|(d0, d)| {
                    let leg_frac = ((d0 - d).max(0.0) / d0).clamp(0.0, 0.99);
                    let leg_px = (leg_frac * (SMB_CHECKPOINT_PX - 1) as f32).round() as u32;
                    (cur_leg as u32)
                        .saturating_mul(SMB_CHECKPOINT_PX)
                        .saturating_add(leg_px)
                })
            };

            if let Some(total_progress) = total_progress {
                if total_progress > self.max_progress_px {
                    self.max_progress_px = total_progress;
                }
                if total_progress >= self.stage_stall_anchor_px.saturating_add(8) {
                    self.stage_stall_anchor_px = total_progress;
                    made_progress = true;
                }
            }
            if made_progress {
                self.active_stall_ticks = 0;
            } else {
                self.active_stall_ticks = self.active_stall_ticks.saturating_add(1);
            }
        }

        let died = !self.cleared && input.died;
        let stalled =
            !self.cleared && !died && input.gameplay_active && self.active_stall_ticks >= 300;
        let timed_out = !self.cleared && !died && input.tick >= self.pattern.visit_ticks();
        let outcome = if self.cleared {
            Some(ClockDuckOutcome::Exited)
        } else if died {
            Some(ClockDuckOutcome::Fell)
        } else if stalled || timed_out {
            Some(ClockDuckOutcome::TimedOut)
        } else {
            None
        };

        let crossings = self.max_progress_px / SMB_CHECKPOINT_PX;
        let rem = self.max_progress_px % SMB_CHECKPOINT_PX;
        let moved_toward_wp0 = self.bidir_advanced_toward_wp0 || self.active_leg > 0;
        let gap_reached = moved_toward_wp0 && self.max_progress_px >= SMB_SUB_MILESTONE_PX / 2;
        let crossing_milli = ((rem * 1000) / SMB_CHECKPOINT_PX).min(999);

        DuckProgress {
            tick: input.tick,
            crossings,
            crossing_milli,
            cleared: self.max_progress_px / SMB_SUB_MILESTONE_PX,
            crossing_cleared: 0,
            gap_reached,
            landings: u32::from(input.player_status),
            outcome,
            portal_course: false,
        }
    }
}

#[derive(Debug, Clone)]
struct GymRuntime {
    pattern: NesSmbGymCoursePattern,
    plan: Arc<gym::GymPlan>,
    bidir: Option<BidirGymScorer>,
    active_leg: usize,
}

#[derive(Debug, Clone)]
pub struct SmbAdapter {
    pattern: NesSmbCoursePattern,
    gym: Option<GymRuntime>,
    levels_cleared: u8,
    current_level_finished: bool,
    warped_out: bool,
    has_raw_x: bool,
    prev_raw_x: u16,
    unwrapped_x: i32,
    start_x: i32,
    initial_lives: u8,
    prev_world_level: (u8, u8),
    prev_area: u8,
    prev_area_id: u8,
    was_gameplay_active: bool,
    /// Set only when an inactive pause visited a genuine pipe/vine/area transition
    /// (`$000E` in `0x02 | 0x03 | 0x07`), never damage (`0x0A`) or power-up (`0x09`/`0x0C`).
    saw_room_transition_sub: bool,
    last_active_x: i32,
    pending_new_level_start: bool,
    /// True after entering an irreversible forward sub-area (`0x25` flagpole exit room,
    /// `8-4` `0x02` underwater room, or returning `0x02 -> 0x65 pg16`) until the first
    /// active gameplay frame anchors `start_x` to the new spawn X.
    pending_subarea_start: bool,
    entered_flagpole_exit_room: bool,
    entered_8_4_water: bool,
    exited_8_4_water: bool,
    stage_offset_px: u32,
    max_progress_px: u32,
    /// Anchor for stall detection: only advances once Mario moves >= 8 px past
    /// it, so steady 1–3 px/frame running resets the stall timer instead of
    /// falsely timing out at `stall_ticks`.
    stage_stall_anchor_px: u32,
    area_stall_anchor_x: i32,
    active_stall_ticks: u64,
    cleared: bool,
}

impl SmbAdapter {
    pub fn new(pattern: NesSmbCoursePattern) -> Self {
        Self {
            pattern,
            gym: None,
            levels_cleared: 0,
            current_level_finished: false,
            warped_out: false,
            has_raw_x: false,
            prev_raw_x: 0,
            unwrapped_x: 0,
            start_x: 0,
            initial_lives: 2,
            prev_world_level: (0, 0),
            prev_area: 0,
            prev_area_id: 0,
            was_gameplay_active: false,
            saw_room_transition_sub: false,
            last_active_x: 0,
            pending_new_level_start: false,
            pending_subarea_start: false,
            entered_flagpole_exit_room: false,
            entered_8_4_water: false,
            exited_8_4_water: false,
            stage_offset_px: 0,
            max_progress_px: 0,
            stage_stall_anchor_px: 0,
            area_stall_anchor_x: 0,
            active_stall_ticks: 0,
            cleared: false,
        }
    }

    pub(super) fn new_gym(pattern: NesSmbGymCoursePattern, plan: Arc<gym::GymPlan>) -> Self {
        let mut adapter = Self::new(NesSmbCoursePattern::Smb1_1);
        let bidir = BidirGymScorer::from_goal(pattern, plan.goal);
        adapter.gym = Some(GymRuntime {
            pattern,
            plan,
            bidir,
            active_leg: 0,
        });
        adapter
    }

    fn room_tiles_from_ram(ram: &[u8]) -> [[u8; SMB_GRID_ROWS]; gym::RoomGeodesicField::COLS] {
        std::array::from_fn(|c| std::array::from_fn(|r| Self::block_buffer_tile(ram, c, r)))
    }

    pub fn reset_from_ram(&mut self, ram: &[u8]) {
        let raw_x = Self::mario_world_x_u16(ram);
        let x_i32 = i32::from(raw_x);
        let (start_pos, _) = Self::mario_pos_and_vel(ram);
        if let Some(gym_rt) = self.gym.as_mut() {
            gym_rt.active_leg = 0;
            if let Some(bidir) = gym_rt.bidir.as_mut() {
                let tiles = Self::room_tiles_from_ram(ram);
                let top_screen_y = Self::signed_screen_y(ram[ADDR_PLAYER_Y_HI], ram[ADDR_PLAYER_Y]);
                bidir.reset(&tiles, start_pos, top_screen_y, ram[ADDR_FLOAT_STATE] == 0);
            }
        }
        self.levels_cleared = 0;
        self.current_level_finished = false;
        self.warped_out = false;
        self.has_raw_x = true;
        self.prev_raw_x = raw_x;
        self.unwrapped_x = x_i32;
        self.start_x = x_i32;
        self.initial_lives = ram[ADDR_LIVES];
        self.prev_world_level = (ram[ADDR_WORLD], ram[ADDR_LEVEL]);
        self.prev_area = ram[ADDR_AREA];
        self.prev_area_id = Self::current_area_id(ram);
        self.was_gameplay_active = Self::is_ram_gameplay_active(ram);
        self.saw_room_transition_sub = false;
        self.last_active_x = x_i32;
        self.pending_new_level_start = false;
        self.pending_subarea_start = false;
        self.entered_flagpole_exit_room = false;
        self.entered_8_4_water = false;
        self.exited_8_4_water = false;
        self.stage_offset_px = 0;
        self.max_progress_px = 0;
        self.stage_stall_anchor_px = 0;
        self.area_stall_anchor_x = x_i32;
        self.active_stall_ticks = 0;
        self.cleared = false;
    }

    #[inline]
    const fn expected_next_world_level((world, level): (u8, u8)) -> (u8, u8) {
        if level < 3 {
            (world, level + 1)
        } else {
            (world.saturating_add(1), 0)
        }
    }

    /// Current loaded area ID `((AreaType & 3) << 5) | (AreaAddrsLOffset & 0x1F)`,
    /// matching SMB1's un-flagged `AreaPointer` encoding (`0x40` = 1-2 underground,
    /// `0x41` = 4-2 underground, `0x2F` = 4-2 cloud, `0x25` = 1-1 / exit overworld)
    /// without being clobbered mid-level when enterable pipes scroll onto screen.
    #[inline]
    fn current_area_id(ram: &[u8]) -> u8 {
        ((ram[ADDR_AREA_TYPE] & 0x03) << 5) | (ram[ADDR_AREA_INDEX] & 0x1f)
    }

    /// True when `area_id` is an optional bonus subarea (`0x42` coin room, `0x2B`/`0x34`
    /// cloud bonus, or `0x00` underwater bonus room when `$0704 != 0`) whose local X
    /// coordinates must never feed fake progress into main-level `max_progress_px`.
    #[inline]
    fn is_optional_bonus_area(ram: &[u8], area_id: u8) -> bool {
        match area_id & 0x7f {
            0x2b | 0x34 | 0x42 => true,
            // `0x00` is the 5-2/6-2 water bonus room (always underwater `$0704 != 0`);
            // gating on swimming keeps zero-initialized synthetic dry test RAM unaffected.
            0x00 => ram[ADDR_SWIMMING_FLAG] != 0,
            _ => false,
        }
    }

    /// Returns progress-clamp and irreversibility bounds from SMB1's ROM `AreaData`
    /// tables for every flagpole area (18), castle axe area (6), sideways exit pipe area,
    /// and irreversible Warp Zone (`0x2F`, `0x40`, `0x41`).
    ///
    /// Both progress and stall-anchor updates clamp at `max_valid_x` so overshooting a
    /// flagpole, castle axe, sideways exit pipe, or 8-4's pre-water Pipe #3 earns zero
    /// extra progress or stall resets.
    fn area_progress_bounds(&self, ram: &[u8], area_id: u8) -> Option<AreaProgressBounds> {
        if let Some(gym_rt) = &self.gym {
            if self.entered_flagpole_exit_room && (area_id & 0x7f) == 0x25 {
                return Some(AreaProgressBounds::flagpole(3_168));
            }
            return match gym_rt.plan.goal {
                gym::GymGoal::NativeExit {
                    flagpole_x: Some(fx),
                    ..
                } => Some(AreaProgressBounds::flagpole(fx)),
                gym::GymGoal::NativeExit {
                    flagpole_x: None,
                    max_valid_x: Some(mx),
                    dead_end_x: Some(dx),
                } => Some(AreaProgressBounds::warp_corridor(mx, dx)),
                gym::GymGoal::NativeExit {
                    flagpole_x: None,
                    max_valid_x: Some(mx),
                    dead_end_x: None,
                } => Some(AreaProgressBounds::clamp_only(mx)),
                gym::GymGoal::NativeExit { .. } => None,
                gym::GymGoal::Waypoints {
                    max_valid_x: Some(mx),
                    ..
                } => Some(AreaProgressBounds::clamp_only(mx)),
                gym::GymGoal::Waypoints {
                    max_valid_x: None, ..
                } => None,
            };
        }
        match area_id & 0x7f {
            // Underwater areas: `$6C` exit pipe (`0x00` 5-2/6-2 bonus when underwater,
            // `0x01` 2-2/7-2 at pg11c13 `x=3024`, `0x02` 8-4 required water at pg4c4 `x=1088`).
            0x00 if ram[ADDR_SWIMMING_FLAG] != 0 => Some(AreaProgressBounds::clamp_only(976)),
            0x01 => Some(AreaProgressBounds::clamp_only(3_008)),
            0x02 => Some(AreaProgressBounds::clamp_only(1_072)),
            // Overworld flagpole areas (`0x0D / 0x41` exact shaft X): clamp at `flagpole_x`
            // and terminate once the left-locked camera scrolls the flagpole off-screen
            // (`cam_x > flagpole_x + 16`, genuinely irreversible in SMB1).
            0x20 => Some(AreaProgressBounds::flagpole(2_416)), // 3-3
            0x21 => Some(AreaProgressBounds::flagpole(3_424)), // 8-3
            0x22 => Some(AreaProgressBounds::flagpole(3_600)), // 4-1
            0x23 => Some(AreaProgressBounds::flagpole(3_456)), // 6-2
            0x24 => Some(AreaProgressBounds::flagpole(3_200)), // 3-1
            0x25 => Some(AreaProgressBounds::flagpole(3_168)), // 1-1 & 1-2/2-2/4-2/7-2 exit room
            0x26 => Some(AreaProgressBounds::flagpole(2_432)), // 1-3 / 5-3
            0x27 => Some(AreaProgressBounds::flagpole(3_600)), // 2-3 / 7-3
            0x28 => Some(AreaProgressBounds::flagpole(3_200)), // 2-1
            0x2a => Some(AreaProgressBounds::flagpole(3_184)), // 5-1
            0x2c => Some(AreaProgressBounds::flagpole(2_352)), // 4-3
            0x2d => Some(AreaProgressBounds::flagpole(2_672)), // 6-3
            0x2e => Some(AreaProgressBounds::flagpole(2_976)), // 6-1
            // World 4-2 Cloud Warp Zone: irreversible dead-end with no return pointer -> fail immediately.
            0x2f => Some(AreaProgressBounds::warp_corridor(0, 0)),
            0x30 => Some(AreaProgressBounds::flagpole(6_016)), // 8-1
            0x31 => Some(AreaProgressBounds::flagpole(3_200)), // 5-2
            0x32 => Some(AreaProgressBounds::flagpole(3_456)), // 8-2
            0x33 => Some(AreaProgressBounds::flagpole(2_864)), // 7-1
            0x35 => Some(AreaProgressBounds::flagpole(3_344)), // 3-2
            // Underground main areas with sideways `$1F` exit pipe + ceiling Warp Zone.
            0x40 => Some(AreaProgressBounds::warp_corridor(2_640, 2_720)), // 1-2
            0x41 => Some(AreaProgressBounds::warp_corridor(2_976, 3_056)), // 4-2
            // Castle axe areas (`0x0D / 0x42`, axe `$C5` at col 13; overshoot into Toad/Peach
            // room earns 0 extra progress while remaining recoverable if Mario hops back).
            0x60 => Some(AreaProgressBounds::clamp_only(2_256)), // 1-4 / 6-4
            0x61 => Some(AreaProgressBounds::clamp_only(2_768)), // 4-4
            0x62 => Some(AreaProgressBounds::clamp_only(2_256)), // 2-4 / 5-4
            0x63 => Some(AreaProgressBounds::clamp_only(2_256)), // 3-4
            0x64 => Some(AreaProgressBounds::clamp_only(3_280)), // 7-4
            // World 8-4 (`0x65`): clamp pre-water progress at Required Pipe #3 (`pg14c4`,
            // `x = 3648`) so running past Pipe #3 into the `pg16` dead-end loop or detouring
            // and turning back earns 0 extra px; unlock the final Axe bound (`4816`) after
            // returning from the required underwater room (`0x02`).
            0x65 => Some(AreaProgressBounds::clamp_only(if self.exited_8_4_water {
                4_816
            } else {
                3_648
            })),
            _ => None,
        }
    }

    pub fn controls_to_nes_buttons(controls: CreatureControls) -> ControllerButtons {
        let mut buttons = ControllerButtons::NONE;
        if controls.move_milli < -250 {
            buttons |= ControllerButtons::LEFT;
        } else if controls.move_milli > 250 {
            buttons |= ControllerButtons::RIGHT;
        }
        if controls.jump {
            buttons |= ControllerButtons::A;
        }
        if controls.run {
            buttons |= ControllerButtons::B;
        }
        if controls.dive {
            buttons |= ControllerButtons::DOWN;
        }
        buttons
    }

    #[inline]
    pub fn is_ram_gameplay_active(ram: &[u8]) -> bool {
        ram[ADDR_OPER_MODE] == 1 && ram[ADDR_OPER_TASK] == 3 && ram[ADDR_ENGINE_SUB] == 0x08
    }

    /// True while SMB1 is inside an active game session (including pipes,
    /// power-up animations, and inter-level transitions), false on title/demo,
    /// victory, or game-over screens.
    #[inline]
    pub fn is_ram_in_game_session(ram: &[u8]) -> bool {
        ram[ADDR_OPER_MODE] == 1
    }

    #[inline]
    pub fn is_ram_dying(ram: &[u8]) -> bool {
        // Pit fall (`$00B5 >= 2`) only kills Mario during active level execution
        // (`$0770 == 1 && $0772 == 3`) when `CloudTypeOverride` (`$0743`) is clear.
        // Cloud Bonus rooms (`0x2B`, `0x34`) set `$0743 = 3` and transition to
        // `$0772 = 0` (`InitializeArea`), where the ROM clears `$0743` one frame
        // before resetting `$00B5` to `0`.
        let in_running_level = ram[ADDR_OPER_MODE] == 1 && ram[ADDR_OPER_TASK] == 3;
        matches!(ram[ADDR_ENGINE_SUB], 0x06 | 0x0b)
            || (in_running_level
                && ram[ADDR_PLAYER_Y_HI] >= 2
                && ram[ADDR_CLOUD_TYPE_OVERRIDE] == 0)
    }

    #[inline]
    pub fn ram_lives(ram: &[u8]) -> u8 {
        ram[ADDR_LIVES]
    }

    #[inline]
    pub fn mario_world_x_u16(ram: &[u8]) -> u16 {
        (u16::from(ram[ADDR_PLAYER_PAGE]) << 8) | u16::from(ram[ADDR_PLAYER_X])
    }

    #[inline]
    pub fn mario_world_x(ram: &[u8]) -> u32 {
        u32::from(Self::mario_world_x_u16(ram))
    }

    #[inline]
    pub fn signed_screen_y(y_hi: u8, y_lo: u8) -> f32 {
        ((i32::from(y_hi) - 1) * 256 + i32::from(y_lo)) as f32
    }

    #[inline]
    fn mario_pos_and_vel(ram: &[u8]) -> (Vec2, Vec2) {
        let x = Self::mario_world_x(ram) as f32 + 8.0;
        let is_big = ram[ADDR_PLAYER_STATUS] > 0;
        // `$00CE` is always the top of Mario's 32 px sprite box; Small Mario
        // occupies the bottom 16 px (`y + 16..y + 32`), so his center is `y + 24`.
        let top_screen_y = Self::signed_screen_y(ram[ADDR_PLAYER_Y_HI], ram[ADDR_PLAYER_Y]);
        let center_screen_y = top_screen_y + if is_big { 16.0 } else { 24.0 };
        let y = screen_to_world_y(center_screen_y);
        let vx = f32::from(ram[ADDR_PLAYER_VX] as i8) * (60.0 / 16.0);
        let vy = -f32::from(ram[ADDR_PLAYER_VY] as i8) * 60.0;
        (Vec2::new(x, y), Vec2::new(vx, vy))
    }

    #[inline]
    fn block_buffer_tile(ram: &[u8], world_col: usize, row: usize) -> u8 {
        let page = (world_col / SMB_GRID_COLS) & 1;
        let col = world_col % SMB_GRID_COLS;
        ram[ADDR_BLOCK_BUFFER + page * (SMB_GRID_COLS * SMB_GRID_ROWS) + row * SMB_GRID_COLS + col]
    }

    #[inline]
    fn visible_tile_window(ram: &[u8]) -> (u16, u16, usize) {
        let cam_x_u16 = (u16::from(ram[ADDR_CAM_PAGE]) << 8) | u16::from(ram[ADDR_CAM_X]);
        let left_col_u16 = cam_x_u16 >> 4;
        let grid_origin_u16 = cam_x_u16 & !15_u16;
        // Restrict extraction to the visible 256-px screen (`16` columns on
        // tile alignment, `17` while mid-scroll), further bounded by SMB1's
        // terrain loader head (`$0725:$0726`) using wrap-safe 12-bit column
        // arithmetic so stale ring columns beyond the painted horizon are never
        // read as live geometry even across a page-0 wrap.
        let mut visible_cols = if (cam_x_u16 & 15) == 0 {
            SMB_GRID_COLS
        } else {
            SMB_GRID_COLS + 1
        };
        let loader_head_col = ((u16::from(ram[ADDR_LOADER_PAGE]) << 4)
            | u16::from(ram[ADDR_LOADER_COL] & 0x0f))
            & 0x0fff;
        if loader_head_col != 0 {
            let head_delta = loader_head_col.wrapping_sub(left_col_u16) & 0x0fff;
            if head_delta > 0 && head_delta < 256 {
                visible_cols = visible_cols.min(usize::from(head_delta)).max(1);
            }
        }
        (left_col_u16, grid_origin_u16, visible_cols)
    }

    /// Computes Mario's local-frame goal position when a flagpole/axe (`Goal`/`Axe`)
    /// or enterable sideways exit pipe (`ExitPipe`) is visible on screen, with
    /// flagpole/axe taking priority.
    fn visible_goal_local_pos(ram: &[u8], left_col_u16: u16, visible_cols: usize) -> Option<Vec2> {
        let mut goal_pos: Option<Vec2> = None;
        let mut exit_pipe_pos: Option<Vec2> = None;
        for row in 0..SMB_GRID_ROWS {
            let screen_top = SMB_GRID_TOP_Y + row as f32 * SMB_TILE_PX;
            let mid_y = screen_to_world_y(screen_top + SMB_TILE_PX * 0.5);
            for dc in 0..visible_cols {
                let col = usize::from(left_col_u16.wrapping_add(dc as u16) & 0x0fff);
                let tile = Self::block_buffer_tile(ram, col, row);
                match classify_metatile(tile) {
                    SmbTileKind::Goal => {
                        let pos = Vec2::new((dc as f32 + 0.5) * SMB_TILE_PX, mid_y);
                        if prefer_flagpole_tile(goal_pos, pos) {
                            goal_pos = Some(pos);
                        }
                    }
                    SmbTileKind::Axe => {
                        goal_pos = Some(Vec2::new((dc as f32 + 0.5) * SMB_TILE_PX, mid_y));
                    }
                    SmbTileKind::ExitPipe => {
                        let pos = Vec2::new((dc as f32 + 0.5) * SMB_TILE_PX, mid_y);
                        if exit_pipe_pos.is_none_or(|p| pos.x > p.x) {
                            exit_pipe_pos = Some(pos);
                        }
                    }
                    SmbTileKind::Empty
                    | SmbTileKind::Solid
                    | SmbTileKind::Spring
                    | SmbTileKind::Coin => {}
                }
            }
        }
        goal_pos.or(exit_pipe_pos)
    }

    /// Extracts a simulator-agnostic [`SmbWorldSnapshot`] (visible metatiles, moving
    /// platforms/elevators, rotating firebar arms, enemies, flying hammers, underwater
    /// whirlpools, power-ups, compressing jumpsprings, and optional gym waypoint) directly
    /// from SMB1's 2 KiB CPU RAM.
    ///
    /// Coordinates are projected into a camera-anchored local frame using signed
    /// 16-bit wrap differences so castle maze rewinds across page 0 (`65,535 -> 0`)
    /// never blind the polar sensor or split Mario from the visible tile grid.
    pub fn extract_world_snapshot(&self, ram: &[u8]) -> SmbWorldSnapshot {
        let (_, player_vel) = Self::mario_pos_and_vel(ram);
        let form = SmbPlayerForm::from_status_byte(ram[ADDR_PLAYER_STATUS]);
        let top_screen_y = Self::signed_screen_y(ram[ADDR_PLAYER_Y_HI], ram[ADDR_PLAYER_Y]);
        let player_y = screen_to_world_y(top_screen_y + if form.is_big() { 16.0 } else { 24.0 });

        let (left_col_u16, grid_origin_u16, visible_cols) = Self::visible_tile_window(ram);
        let rel_x = |world_x: u16| f32::from(world_x.wrapping_sub(grid_origin_u16) as i16);
        let player_pos = Vec2::new(rel_x(Self::mario_world_x_u16(ram)) + 8.0, player_y);

        // Feed SMB1's real HUD countdown clock (each NES timer tick is 24 frames = 0.4 s)
        // rather than the trainer's per-tier visit cap, so observations stay identical
        // across curriculum tiers and live play without offering a frame-counter shortcut.
        let game_timer = u32::from(ram[ADDR_TIMER_HUNDREDS]) * 100
            + u32::from(ram[ADDR_TIMER_TENS]) * 10
            + u32::from(ram[ADDR_TIMER_ONES]);
        let underwater = ram[ADDR_SWIMMING_FLAG] != 0;

        let mut snapshot = SmbWorldSnapshot::new(
            SmbPlayerSnapshot {
                position: player_pos,
                velocity: player_vel,
                grounded: ram[ADDR_FLOAT_STATE] == 0,
                form,
                underwater,
                remaining_seconds: game_timer as f32 * 0.4,
            },
            visible_cols,
        );

        let clamped_cols = visible_cols.min(SMB_MAX_VISIBLE_COLS);
        for (row, tile_row) in snapshot.metatiles.iter_mut().enumerate() {
            for (dc, cell) in tile_row[..clamped_cols].iter_mut().enumerate() {
                let col = usize::from(left_col_u16.wrapping_add(dc as u16) & 0x0fff);
                *cell = Self::block_buffer_tile(ram, col, row);
            }
        }

        snapshot.waypoint = self.gym.as_ref().and_then(|g| {
            let wp = g.plan.goal.active_waypoint(g.active_leg)?;
            let wx_u16 = (wp.x.round() as i32) as u16;
            Some(Vec2::new(rel_x(wx_u16), wp.y))
        });

        // Active enemy / platform / firebar / jumpspring slots (0..5).
        for slot in 0..5 {
            let active = ram[ADDR_ENEMY_FLAG + slot];
            if active == 0 {
                continue;
            }
            let enemy_id = ram[ADDR_ENEMY_ID + slot];
            let world_x_u16 =
                (u16::from(ram[ADDR_ENEMY_PAGE + slot]) << 8) | u16::from(ram[ADDR_ENEMY_X + slot]);
            let x_base = rel_x(world_x_u16);
            let y_base_screen =
                Self::signed_screen_y(ram[ADDR_ENEMY_Y_HI + slot], ram[ADDR_ENEMY_Y + slot]);

            // 1. Dynamic moving platforms & elevators (`0x24..=0x2C`).
            if is_smb_lift_id(enemy_id) {
                if (active & 0x80) != 0 {
                    continue;
                }
                let (west, north, east, south) =
                    lift_box_for_slot(enemy_id, ram[ADDR_ENEMY_BOX_INDEX + slot]);
                let (lvx, lvy) = lift_velocity_world_px_s(ram, slot, enemy_id);
                // Small looping elevators (`0x2B`/`0x2C`) run two collision passes at `y_lo` and
                // `y_lo.wrapping_add(0x80)` (`$DB7B–$DBB5`), forming two platforms 128 px apart.
                if matches!(enemy_id, 0x2b | 0x2c) {
                    if ram[ADDR_ENEMY_Y_HI + slot] == 1 {
                        let y0 = ram[ADDR_ENEMY_Y + slot];
                        for y_lo in [y0, y0.wrapping_add(0x80)] {
                            if y_lo < 240 {
                                let ys = f32::from(y_lo);
                                snapshot.push_moving_solid(SolidBox {
                                    min_x: x_base + west,
                                    max_x: x_base + east,
                                    min_y: screen_to_world_y(ys + south),
                                    max_y: screen_to_world_y(ys + north),
                                    vx: lvx,
                                    vy: lvy,
                                });
                            }
                        }
                    }
                } else {
                    snapshot.push_moving_solid(SolidBox {
                        min_x: x_base + west,
                        max_x: x_base + east,
                        min_y: screen_to_world_y(y_base_screen + south),
                        max_y: screen_to_world_y(y_base_screen + north),
                        vx: lvx,
                        vy: lvy,
                    });
                }
                continue;
            }

            // 2. Rotating castle firebars (`0x1B..=0x1F`) via exact `$CCC7` positions.
            if is_smb_firebar_id(enemy_id) {
                // Skip long firebar's duplicate OAM owner slot (`active & 0x80 != 0`).
                if (active & 0x80) != 0
                    || ram[ADDR_ENEMY_Y_HI + slot] != 1
                    || x_base < -96.0
                    || x_base > 352.0
                {
                    continue;
                }
                let phase = ram[ADDR_ENEMY_VY + slot];
                let speed = ram[ADDR_FIREBAR_SPEED + slot];
                let direction = ram[ADDR_FIREBAR_DIR + slot];
                let hx = firebar_fold(phase);
                let vy = firebar_fold(phase.wrapping_add(8));
                let mirror = [1_u8, 3, 2, 0][usize::from((phase & 31) >> 3)];
                let omega = (f32::from(speed) / 256.0) * (TAU / 32.0) * 60.0;
                let samples: &[usize] = if enemy_id == 0x1f {
                    &[0, 3, 6, 9, 11]
                } else {
                    &[0, 2, 4, 5]
                };
                let bead_hazard_r = if enemy_id == 0x1f { 12.0 } else { 10.0 };
                for &part in samples {
                    let (dx, dy_screen) = if part == 0 {
                        (0.0, 0.0)
                    } else {
                        let row = FIREBAR_POSITIONS[part - 1];
                        let dx = if (mirror & 1) != 0 {
                            f32::from(row[hx])
                        } else {
                            -f32::from(row[hx])
                        };
                        let dy = if (mirror & 2) != 0 {
                            f32::from(row[vy])
                        } else {
                            -f32::from(row[vy])
                        };
                        (dx, dy)
                    };
                    let rx = dx;
                    let ry = -dy_screen;
                    // Increasing `phase` (`direction == 0`) rotates clockwise in world Y-up.
                    let (bvx, bvy) = if direction == 0 {
                        (omega * ry, -omega * rx)
                    } else {
                        (-omega * ry, omega * rx)
                    };
                    snapshot.push_hazard(SmbHazardSnapshot {
                        position: Vec2::new(
                            x_base + dx + 4.0,
                            screen_to_world_y(y_base_screen + dy_screen + 4.0),
                        ),
                        velocity: Vec2::new(bvx, bvy),
                        radius: 6.0,
                        hazard_radius: bead_hazard_r,
                    });
                }
                continue;
            }

            // 2b. Active compressing jumpspring (`0x32`): deduplicated against static `$67`
            // metatile landmarks inside `encode_world_snapshot_into`.
            if enemy_id == 0x32 {
                if (active & 0x80) == 0 && ram[ADDR_ENEMY_Y_HI + slot] == 1 {
                    snapshot.push_extra_spring(Vec2::new(
                        x_base + 8.0,
                        screen_to_world_y(y_base_screen + 16.0),
                    ));
                }
                continue;
            }

            // 3. Regular enemies, Bullet Bills (`0x33`), flames (`0x15`), and Bowser (`0x2D`).
            // Bowser's linked rear body carries `active = 0x80 | front`; keep it visible.
            if (active & 0x80) != 0 && enemy_id != 0x2d {
                continue;
            }
            let state = ram[ADDR_ENEMY_STATE + slot];
            // Skip defeated / falling-off enemies and squashed Goombas.
            if (state & 0x20) != 0 || (enemy_id == 0x06 && (state & 0x07) == 4) {
                continue;
            }
            if !is_smb_hazard_id(enemy_id) {
                continue;
            }
            let (west, north, east, south) =
                enemy_box_for_slot(enemy_id, ram[ADDR_ENEMY_BOX_INDEX + slot]);
            let ex = x_base + 0.5 * (west + east);
            let ey = screen_to_world_y(y_base_screen + 0.5 * (north + south));
            let (evx, evy) = enemy_velocity_world_px_s(ram, slot, active, enemy_id);
            let half_w = 0.5 * (east - west);
            let half_h = 0.5 * (south - north);
            let radius = half_w.max(half_h).max(6.0);
            snapshot.push_hazard(SmbHazardSnapshot {
                position: Vec2::new(ex, ey),
                velocity: Vec2::new(evx, evy),
                radius,
                hazard_radius: radius + 2.0,
            });
        }

        // Released Hammer Bro / Bowser hammers in the 9 misc projectile slots (`$002A..$0032`).
        // Carried wind-up states (`state & 0x7f >= 2`) bypass projectile collision (`$BAC8`)
        // and carry uninitialized velocity until release (`state & 0x7f <= 1`).
        for n in 0..9 {
            let mstate = ram[ADDR_MISC_STATE + n];
            if (mstate & 0x80) == 0 || (mstate & 0x7f) >= 2 || ram[ADDR_MISC_Y_HI + n] != 1 {
                continue;
            }
            let world_mx =
                (u16::from(ram[ADDR_MISC_PAGE + n]) << 8) | u16::from(ram[ADDR_MISC_X + n]);
            let mx = rel_x(world_mx) + 4.0;
            if (mx - player_pos.x).abs() > 256.0 {
                continue;
            }
            let my = screen_to_world_y(
                Self::signed_screen_y(ram[ADDR_MISC_Y_HI + n], ram[ADDR_MISC_Y + n]) + 4.0,
            );
            let mvx = f32::from(ram[ADDR_MISC_VX + n] as i8) * (60.0 / 16.0);
            let mvy = -f32::from(ram[ADDR_MISC_VY + n] as i8) * 60.0;
            snapshot.push_hazard(SmbHazardSnapshot {
                position: Vec2::new(mx, my),
                velocity: Vec2::new(mvx, mvy),
                radius: 4.0,
                hazard_radius: 7.0,
            });
        }

        // Underwater whirlpool currents (`$046B..$047C`, active only when `$0704 != 0`).
        if underwater {
            for n in 0..5 {
                let x_hi = ram[ADDR_CURRENT_X_HI + n];
                let width = ram[ADDR_CURRENT_WIDTH + n];
                if x_hi == 0 || width == 0 {
                    continue;
                }
                let start_x_u16 = (u16::from(x_hi) << 8) | u16::from(ram[ADDR_CURRENT_X_LO + n]);
                let half_w = f32::from(width) * 0.5;
                let cx = rel_x(start_x_u16) + half_w;
                if cx < -64.0 || cx > 320.0 {
                    continue;
                }
                snapshot.push_hazard(SmbHazardSnapshot {
                    position: Vec2::new(cx, 16.0),
                    velocity: Vec2::new(0.0, -60.0),
                    radius: half_w.max(8.0),
                    hazard_radius: half_w.max(12.0),
                });
            }
        }

        // Active power-up (slot 5 with object ID `0x2e`: mushroom / fire flower / star / 1-up).
        if ram[ADDR_POWERUP_FLAG] != 0 && is_smb_powerup_id(ram[ADDR_POWERUP_TYPE]) {
            let p_box_idx = usize::from(ram[ADDR_POWERUP_BOX_INDEX]);
            let (west, north, east, south) = if p_box_idx != 0 && p_box_idx < OBJECT_BOX_TABLE.len()
            {
                OBJECT_BOX_TABLE[p_box_idx]
            } else {
                OBJECT_BOX_TABLE[9]
            };
            let world_px =
                (u16::from(ram[ADDR_POWERUP_PAGE]) << 8) | u16::from(ram[ADDR_POWERUP_X]);
            let px = rel_x(world_px) + 0.5 * (west + east);
            let py = screen_to_world_y(
                Self::signed_screen_y(ram[ADDR_POWERUP_Y_HI], ram[ADDR_POWERUP_Y])
                    + 0.5 * (north + south),
            );
            let pvx = f32::from(ram[ADDR_POWERUP_VX] as i8) * (60.0 / 16.0);
            let pvy = -f32::from(ram[ADDR_POWERUP_VY] as i8) * 60.0;
            snapshot.push_powerup(SmbPowerupSnapshot {
                position: Vec2::new(px, py),
                velocity: Vec2::new(pvx, pvy),
                radius: 8.0,
            });
        }

        snapshot
    }

    /// Encodes SMB1's 2 KiB CPU RAM into `creature_polar_v2` by extracting an
    /// [`SmbWorldSnapshot`] and delegating to [`encode_world_snapshot_into`].
    pub fn encode_ram_into(
        &self,
        ram: &[u8],
        _tick: u64,
        prev_controls: CreatureControls,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let snapshot = self.extract_world_snapshot(ram);
        encode_world_snapshot_into(&snapshot, prev_controls, out)
    }

    pub fn update_from_ram(&mut self, ram: &[u8], tick: u64) -> DuckProgress {
        let gameplay_active = Self::is_ram_gameplay_active(ram);
        let world_level = (ram[ADDR_WORLD], ram[ADDR_LEVEL]);
        let area = ram[ADDR_AREA];
        let area_id = Self::current_area_id(ram);
        let raw_x = Self::mario_world_x_u16(ram);

        if !self.has_raw_x {
            self.prev_raw_x = raw_x;
            self.unwrapped_x = i32::from(raw_x);
            self.has_raw_x = true;
        } else {
            // Integrate signed 16-bit delta so castle maze rewinds (`$C08C`, `-1024 px`)
            // crossing page 0 (`1018 -> 65532`) decrease `unwrapped_x` to `-6` instead of
            // masquerading as +65,532 px of forward progress.
            let dx = raw_x.wrapping_sub(self.prev_raw_x) as i16;
            self.unwrapped_x = self.unwrapped_x.saturating_add(i32::from(dx));
            self.prev_raw_x = raw_x;
        }

        if world_level != self.prev_world_level {
            if world_level == Self::expected_next_world_level(self.prev_world_level) {
                // Normal sequential level advance (e.g. 1-1 -> 1-2 -> 1-3 -> 1-4 -> 2-1).
                // Credit a clear only if it was not already counted on flagpole/axe contact.
                if !self.current_level_finished {
                    self.levels_cleared = self.levels_cleared.saturating_add(1);
                    if self.levels_cleared >= self.pattern.levels_to_clear() {
                        self.cleared = true;
                    }
                }
                self.current_level_finished = false;
                let next_level_floor = u32::from(self.levels_cleared).saturating_mul(3_200);
                self.stage_offset_px = self.max_progress_px.max(next_level_floor);
                self.prev_world_level = world_level;
                self.prev_area = area;
                self.prev_area_id = area_id;
                self.pending_new_level_start = true;
                self.pending_subarea_start = false;
                self.entered_flagpole_exit_room = false;
                self.entered_8_4_water = false;
                self.exited_8_4_water = false;
                self.saw_room_transition_sub = false;
                self.stage_stall_anchor_px = self.stage_offset_px;
                self.area_stall_anchor_x = 0;
                self.active_stall_ticks = 0;
            } else {
                // Out-of-sequence world/level jump (warp zone pipe in 1-2 or 4-2):
                // all warp pipes are disallowed and terminate the episode without clearing.
                self.warped_out = true;
            }
        } else if area != self.prev_area || area_id != self.prev_area_id {
            // Sub-area transition within the same level (e.g. bonus pipes,
            // 1-2/2-2/4-2/7-2 exit pipe -> flagpole room, or 8-4 water room `0x65 <-> 0x02`).
            let prev_id = self.prev_area_id & 0x7f;
            let next_id = area_id & 0x7f;
            let entered_flagpole_exit_room = !self.warped_out
                && !self.pending_new_level_start
                && !self.entered_flagpole_exit_room
                && matches!(prev_id, 0x01 | 0x40 | 0x41)
                && next_id == 0x25;
            let entered_8_4_water = !self.warped_out
                && !self.pending_new_level_start
                && !self.entered_8_4_water
                && prev_id == 0x65
                && next_id == 0x02;
            let exited_8_4_water = !self.warped_out
                && !self.pending_new_level_start
                && self.entered_8_4_water
                && !self.exited_8_4_water
                && prev_id == 0x02
                && next_id == 0x65;
            self.prev_area = area;
            self.prev_area_id = area_id;
            self.unwrapped_x = i32::from(raw_x);
            self.prev_raw_x = raw_x;
            self.area_stall_anchor_x = self.unwrapped_x;
            self.active_stall_ticks = 0;
            self.saw_room_transition_sub = false;
            if self.pending_new_level_start {
                self.start_x = self.unwrapped_x;
            } else if entered_flagpole_exit_room || entered_8_4_water || exited_8_4_water {
                // One-time irreversible forward sub-area transitions:
                // - 1-2 (`0x40`), 4-2 (`0x41`), 2-2/7-2 (`0x01`) -> `0x25` flagpole exit room
                // - 8-4 (`0x65` Pipe #3) -> `0x02` required underwater room -> `0x65 pg16`
                // Credit one sub-milestone (`+128 px`) and re-anchor `start_x` on the first
                // active frame so swimming `0x02` and finishing `0x65 pg16 -> 4816` (or `0x25`)
                // earn smooth monotonic progress strictly ahead of dead-end loops.
                if entered_flagpole_exit_room {
                    self.entered_flagpole_exit_room = true;
                }
                if entered_8_4_water {
                    self.entered_8_4_water = true;
                }
                if exited_8_4_water {
                    self.exited_8_4_water = true;
                }
                self.stage_offset_px = self.max_progress_px.saturating_add(SMB_SUB_MILESTONE_PX);
                self.max_progress_px = self.stage_offset_px;
                self.stage_stall_anchor_px = self.max_progress_px;
                self.pending_subarea_start = true;
            }
        }

        let area_bounds = self.area_progress_bounds(ram, area_id);
        let in_optional_bonus = Self::is_optional_bonus_area(ram, area_id);
        if gameplay_active
            && !self.warped_out
            && !self.pending_new_level_start
            && !self.pending_subarea_start
            && let Some(bounds) = area_bounds
        {
            let cam_x =
                i32::from((u16::from(ram[ADDR_CAM_PAGE]) << 8) | u16::from(ram[ADDR_CAM_X]));
            let past_dead_end = bounds
                .dead_end_x
                .is_some_and(|dead_end_x| self.unwrapped_x >= dead_end_x);
            let flagpole_scrolled_off = bounds.flagpole_x.is_some_and(|fx| cam_x > fx + 16);
            if past_dead_end || flagpole_scrolled_off {
                // Running over the ceiling past the exit-pipe wall into the Warp Zone
                // corridor (1-2 / 4-2), entering the 4-2 Cloud Warp Zone (`0x2F`), or
                // scrolling a flagpole completely off the left edge of SMB1's left-locked
                // camera is irreversible and terminates immediately.
                self.warped_out = true;
            }
        }

        if !gameplay_active && matches!(ram[ADDR_ENGINE_SUB], 0x02 | 0x03 | 0x07) {
            self.saw_room_transition_sub = true;
        }

        // Delegate 1-screen bidirectional gym rooms to the shared `BidirGymScorer`
        // so real NES and `SmbSketchEpisode` execute identical scoring logic.
        if let Some(gym_rt) = self.gym.as_mut()
            && gym_rt.bidir.is_some()
        {
            let (player_pos, _) = Self::mario_pos_and_vel(ram);
            let top_screen_y = Self::signed_screen_y(ram[ADDR_PLAYER_Y_HI], ram[ADDR_PLAYER_Y]);
            let tiles = Self::room_tiles_from_ram(ram);
            let died = self.warped_out
                || Self::is_ram_dying(ram)
                || ram[ADDR_OPER_MODE] == 3
                || ram[ADDR_LIVES] < self.initial_lives;
            let bidir = gym_rt.bidir.as_mut().unwrap();
            let progress = bidir.step(
                &tiles,
                BidirGymStepInput {
                    tick,
                    player_pos,
                    top_screen_y,
                    player_vy_px_frame: ram[ADDR_PLAYER_VY] as i8,
                    grounded: ram[ADDR_FLOAT_STATE] == 0,
                    gameplay_active: gameplay_active && !self.warped_out,
                    died,
                    player_status: ram[ADDR_PLAYER_STATUS],
                },
            );
            gym_rt.active_leg = bidir.active_leg();
            self.cleared = bidir.cleared;
            self.max_progress_px = bidir.max_progress_px;
            self.stage_stall_anchor_px = bidir.stage_stall_anchor_px;
            self.active_stall_ticks = bidir.active_stall_ticks;
            self.was_gameplay_active = gameplay_active;
            if gameplay_active {
                self.last_active_x = self.unwrapped_x;
            }
            return progress;
        }

        if gameplay_active && !self.warped_out {
            if self.pending_new_level_start || self.pending_subarea_start {
                self.unwrapped_x = i32::from(raw_x);
                self.prev_raw_x = raw_x;
                self.start_x = self.unwrapped_x;
                self.stage_stall_anchor_px = self.max_progress_px;
                self.area_stall_anchor_x = self.unwrapped_x;
                self.pending_new_level_start = false;
                self.pending_subarea_start = false;
                self.active_stall_ticks = 0;
            } else if !self.was_gameplay_active
                && self.saw_room_transition_sub
                && (area_id & 0x7f) != 0x65
                && (self.unwrapped_x.saturating_add(32) < self.area_stall_anchor_x
                    || self.unwrapped_x.saturating_add(32) < self.last_active_x)
            {
                // Confirmed same-level bonus room reload across an actual pipe/area
                // transition (`$000E` in `0x02|0x03|0x07`, never damage `0x0A` or
                // power-up `0x09`/`0x0C`). Explicitly excludes `8-4` (`0x65`) so
                // wrong trap pipes (`pg3c3`/`pg8c4`/`pg13c4`/`pg16c10` -> `pg1`)
                // cannot reset `area_stall_anchor_x` into an infinite loop.
                self.area_stall_anchor_x = self.unwrapped_x;
                self.active_stall_ticks = 0;
            }
            self.saw_room_transition_sub = false;
            let effective_x = match area_bounds {
                Some(bounds) => self.unwrapped_x.min(bounds.max_valid_x),
                None => self.unwrapped_x,
            };
            let mut made_progress = false;
            if let Some(gym_rt) = self.gym.as_mut()
                && let gym::GymGoal::Waypoints {
                    points,
                    len,
                    bidirectional: false,
                    ..
                } = gym_rt.plan.goal
            {
                let leg_count = usize::from(len).max(1);
                let cur_leg = gym_rt.active_leg.min(leg_count - 1);
                let wp = points[cur_leg];
                let (player_pos, _) = Self::mario_pos_and_vel(ram);
                let top_screen_y = Self::signed_screen_y(ram[ADDR_PLAYER_Y_HI], ram[ADDR_PLAYER_Y]);
                let feet_world_y = screen_to_world_y(top_screen_y + 32.0);
                let grounded = ram[ADDR_FLOAT_STATE] == 0;

                // When `require_grounded_y` is set, require Mario to stand grounded
                // on that exact platform surface (preventing underside ceiling bonks
                // AND stacked upper-platform false triggers).
                let reached = if let Some(surface_y) = wp.require_grounded_y {
                    grounded
                        && (player_pos.x - wp.x).abs() <= wp.half_width
                        && (surface_y - 4.0..=surface_y + 12.0).contains(&feet_world_y)
                } else {
                    (player_pos.x - wp.x).abs() <= wp.half_width
                        && (player_pos.y - wp.y).abs() <= 18.0
                };

                // Measure scrolling waypoint progress in consistent center-X
                // coordinates clamped strictly at the waypoint X so running past
                // the waypoint never farms extra progress or resets stall.
                if reached {
                    self.cleared = true;
                }
                let goal_center_x = wp.x.round() as i32;
                let start_center_x = self.start_x.saturating_add(8);
                let cur_center_x = self.unwrapped_x.saturating_add(8);
                let clamped_center_x = cur_center_x.min(goal_center_x);
                let stage_delta = clamped_center_x.saturating_sub(start_center_x).max(0) as u32;
                let vert_bonus = if (player_pos.x - wp.x).abs() <= 32.0 {
                    (64.0 - (player_pos.y - wp.y).abs().min(64.0)).round() as u32
                } else {
                    0
                };
                let total_progress = self
                    .stage_offset_px
                    .saturating_add(stage_delta)
                    .saturating_add(vert_bonus);
                if total_progress > self.max_progress_px {
                    self.max_progress_px = total_progress;
                }
                if total_progress >= self.stage_stall_anchor_px.saturating_add(8) {
                    self.stage_stall_anchor_px = total_progress;
                    made_progress = true;
                }
            } else {
                if !in_optional_bonus {
                    // Optional bonus rooms (`0x42`, `0x2B`, `0x34`, underwater `0x00`) never
                    // feed local subarea X into main-level `max_progress_px` (preventing
                    // e.g. 6-2 `0x42 pg8` +1,952 px fake progress), while still tracking
                    // `area_stall_anchor_x` so traversing them does not falsely time out.
                    let stage_delta = effective_x.saturating_sub(self.start_x).max(0) as u32;
                    let total_progress = self.stage_offset_px.saturating_add(stage_delta);
                    if total_progress > self.max_progress_px {
                        self.max_progress_px = total_progress;
                    }
                    if total_progress >= self.stage_stall_anchor_px.saturating_add(8) {
                        self.stage_stall_anchor_px = total_progress;
                        made_progress = true;
                    }
                }
                if effective_x >= self.area_stall_anchor_x.saturating_add(8) {
                    self.area_stall_anchor_x = effective_x;
                    made_progress = true;
                }
            }
            if made_progress {
                self.active_stall_ticks = 0;
            } else {
                self.active_stall_ticks = self.active_stall_ticks.saturating_add(1);
            }
            self.last_active_x = self.unwrapped_x;
        }
        self.was_gameplay_active = gameplay_active;

        let engine_sub = ram[ADDR_ENGINE_SUB];
        let oper_mode = ram[ADDR_OPER_MODE];
        let lives = ram[ADDR_LIVES];

        let in_running_level = oper_mode == 1 && ram[ADDR_OPER_TASK] == 3;
        // Flagpole slide (`engine_sub == 0x04`/`0x05`) or castle axe victory (`oper_mode == 2`).
        // Deliberately excludes bare `float_state == 3`, which SMB1 also sets while climbing vines.
        let is_waypoint_goal = self
            .gym
            .as_ref()
            .is_some_and(|g| matches!(g.plan.goal, gym::GymGoal::Waypoints { .. }));
        let flagpole_or_castle = !is_waypoint_goal
            && (oper_mode == 2 || (in_running_level && matches!(engine_sub, 0x04 | 0x05)));
        if flagpole_or_castle
            && !self.pending_new_level_start
            && !self.current_level_finished
            && !self.warped_out
        {
            self.current_level_finished = true;
            self.levels_cleared = self.levels_cleared.saturating_add(1);
            let target_clears = if self.gym.is_some() {
                1
            } else {
                self.pattern.levels_to_clear()
            };
            if self.levels_cleared >= target_clears {
                self.cleared = true;
            }
        }

        let died = !self.cleared
            && (self.warped_out
                || Self::is_ram_dying(ram)
                || oper_mode == 3
                || lives < self.initial_lives);
        let stall_budget = match &self.gym {
            Some(g) => match g.plan.goal {
                gym::GymGoal::Waypoints {
                    bidirectional: true,
                    ..
                } => 300,
                _ => g.pattern.stall_ticks(),
            },
            None => self.pattern.stall_ticks(),
        };
        let visit_budget = self
            .gym
            .as_ref()
            .map_or_else(|| self.pattern.visit_ticks(), |g| g.pattern.visit_ticks());
        // Only time out on stall during active gameplay (never during flagpole
        // slides, castle walks, level title cards, or pipe transitions).
        let stalled =
            !self.cleared && !died && gameplay_active && self.active_stall_ticks >= stall_budget;
        let timed_out = !self.cleared && !died && tick >= visit_budget;

        let outcome = if self.cleared {
            Some(ClockDuckOutcome::Exited)
        } else if died {
            Some(ClockDuckOutcome::Fell)
        } else if stalled || timed_out {
            Some(ClockDuckOutcome::TimedOut)
        } else {
            None
        };

        let crossings = self.max_progress_px / SMB_CHECKPOINT_PX;
        let rem = self.max_progress_px % SMB_CHECKPOINT_PX;
        let crossing_cleared = rem / SMB_SUB_MILESTONE_PX;
        let gap_reached = (rem % SMB_SUB_MILESTONE_PX) >= (SMB_SUB_MILESTONE_PX / 2);
        let crossing_milli = ((rem * 1000) / SMB_CHECKPOINT_PX).min(999);

        DuckProgress {
            tick,
            crossings,
            crossing_milli,
            cleared: self.max_progress_px / SMB_SUB_MILESTONE_PX,
            crossing_cleared,
            gap_reached,
            landings: u32::from(ram[ADDR_PLAYER_STATUS]),
            outcome,
            portal_course: false,
        }
    }
}

impl NesGameAdapter for SmbAdapter {
    fn name(&self) -> &'static str {
        if self.gym.is_some() {
            "nes-smb-gym"
        } else {
            "nes-smb"
        }
    }

    fn detail_label(&self) -> Option<&str> {
        self.gym.as_ref().map(|g| g.plan.label_detail.as_str())
    }

    fn body_length_px(&self) -> f32 {
        SMB_BODY_LENGTH_PX
    }

    fn visible_crop(&self) -> NativeVideoCrop {
        SMB_VISIBLE_CROP
    }

    fn max_ticks(&self) -> u64 {
        self.gym
            .as_ref()
            .map_or_else(|| self.pattern.visit_ticks(), |g| g.pattern.visit_ticks())
    }

    fn boot_cache_key(&self, seed: u64, variant: u8) -> u64 {
        if let Some(gym_rt) = &self.gym {
            let spawn_bits = u64::from(gym_rt.plan.spawn_x.unwrap_or(0)) << 24;
            let flags = (u64::from(gym_rt.plan.face_left) << 18)
                | (u64::from(gym_rt.plan.start_big) << 17)
                | (u64::from(gym_rt.plan.target_area_id) << 8);
            return spawn_bits | flags | (smb_title_wait_frames(seed, variant) as u64);
        }
        let (world, level) = self.pattern.start_level(seed);
        (u64::from(world) << 16)
            | (u64::from(level) << 8)
            | (smb_title_wait_frames(seed, variant) as u64)
    }

    fn controls_to_buttons(&self, action: CreatureAction) -> ControllerButtons {
        Self::controls_to_nes_buttons(action.as_telemetry_controls())
    }

    fn boot_to_gameplay(
        &self,
        machine: &mut NesMachine,
        seed: u64,
        variant: u8,
    ) -> Result<(), String> {
        let (world, level) = if self.gym.is_some() {
            (1, 1)
        } else {
            self.pattern.start_level(seed)
        };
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

        // Wait through boot and title-screen display, varying exact Start frame by seed.
        step_frames(
            machine,
            &mut seq,
            ControllerButtons::NONE,
            45 + smb_title_wait_frames(seed, variant),
        )?;

        // For non-1-1 levels, write world & area slot one frame before pressing Start
        // so SMB1's own level loader builds the requested stage cleanly.
        if (world, level) != (1, 1) {
            let slot = level_area_slot(world, level)
                .ok_or_else(|| format!("invalid SMB target level W{world}-{level}"))?;
            let ram = machine.bus_mut().ram_mut();
            ram[ADDR_WORLD] = world - 1;
            ram[ADDR_AREA] = slot;
            step_frames(machine, &mut seq, ControllerButtons::NONE, 1)?;
        }

        // Press Start until SMB1 leaves the title screen (`OperMode == 1`).
        let mut entered_game = false;
        for _ in 0..10 {
            step_frames(machine, &mut seq, ControllerButtons::START, 1)?;
            if machine.bus().ram()[ADDR_OPER_MODE] == 1 {
                entered_game = true;
                break;
            }
        }
        if !entered_game {
            return Err(format!(
                "SMB ROM did not leave title screen for W{world}-{level} after pressing Start"
            ));
        }

        // Initialize displayed level counter (`$075C`) before area loading finishes so
        // the HUD, World 5 difficulty selection, and respawn agree with `(world, level)`.
        if (world, level) != (1, 1) {
            machine.bus_mut().ram_mut()[ADDR_LEVEL] = level - 1;
        }

        // Wait for consecutive active-control handover frames (grounded on dry stages,
        // or active swimming in underwater stages where Mario spawns suspended).
        let mut in_control_for = 0_usize;
        for _ in 0..LEVEL_LOAD_FRAMES {
            let ram = machine.bus().ram();
            let active = Self::is_ram_gameplay_active(ram);
            let ready = active && (ram[ADDR_FLOAT_STATE] == 0 || ram[ADDR_SWIMMING_FLAG] != 0);
            if ready {
                in_control_for += 1;
                if in_control_for >= HANDOVER_FRAMES {
                    if (ram[ADDR_WORLD], ram[ADDR_LEVEL]) != (world - 1, level - 1) {
                        return Err(format!(
                            "SMB ROM landed on W{}-{} instead of requested W{world}-{level}",
                            ram[ADDR_WORLD] + 1,
                            ram[ADDR_LEVEL] + 1,
                        ));
                    }
                    if let Some(gym_rt) = &self.gym {
                        let need_settle = gym_rt.plan.spawn_x.is_some()
                            || gym_rt.plan.face_left
                            || gym_rt.plan.start_big;
                        if need_settle {
                            let ram_mut = machine.bus_mut().ram_mut();
                            if let Some(sx) = gym_rt.plan.spawn_x {
                                ram_mut[ADDR_PLAYER_PAGE] = 0;
                                ram_mut[ADDR_PLAYER_X] = sx;
                                ram_mut[ADDR_PLAYER_VX] = 0;
                            }
                            if gym_rt.plan.face_left {
                                ram_mut[ADDR_PLAYER_FACING] = 2;
                                ram_mut[ADDR_PLAYER_SPR_FACING] = 2;
                            }
                            if gym_rt.plan.start_big {
                                ram_mut[ADDR_PLAYER_STATUS] = 1;
                                ram_mut[ADDR_PLAYER_SIZE] = 0;
                            }
                            step_frames(machine, &mut seq, ControllerButtons::NONE, 2)?;
                        }
                    }
                    return Ok(());
                }
            } else {
                in_control_for = 0;
            }
            step_frames(machine, &mut seq, ControllerButtons::NONE, 1)?;
        }
        Err(format!(
            "SMB ROM did not hand over W{world}-{level} gameplay after pressing Start"
        ))
    }

    fn is_gameplay_active(&self, machine: &NesMachine) -> bool {
        Self::is_ram_gameplay_active(machine.bus().ram())
    }

    fn reset_episode_tracker(&mut self, machine: &NesMachine) {
        self.reset_from_ram(machine.bus().ram());
    }

    fn secondary_posture(&self, machine: &NesMachine) -> bool {
        machine.bus().ram()[ADDR_PLAYER_STATUS] > 0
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
            CreatureAction::Creature(c) => c,
            other => other.as_telemetry_controls(),
        };
        self.encode_ram_into(machine.bus().ram(), tick, prev_controls, out)
    }

    fn tick_sample(&self, machine: &NesMachine) -> Option<CreatureTickSample> {
        let ram = machine.bus().ram();
        let (pos, vel) = Self::mario_pos_and_vel(ram);
        let goal = if let Some(gym_rt) = &self.gym
            && let Some(wp) = gym_rt.plan.goal.active_waypoint(gym_rt.active_leg)
        {
            Vec2::new(wp.x, wp.y)
        } else {
            let (left_col_u16, grid_origin_u16, visible_cols) = Self::visible_tile_window(ram);
            let local_player_x =
                f32::from(Self::mario_world_x_u16(ram).wrapping_sub(grid_origin_u16) as i16) + 8.0;
            Self::visible_goal_local_pos(ram, left_col_u16, visible_cols)
                .map(|gp| Vec2::new(pos.x + (gp.x - local_player_x), gp.y))
                .unwrap_or_else(|| Vec2::new(pos.x + 12.0 * SMB_TILE_PX, pos.y))
        };
        Some(CreatureTickSample {
            position: pos,
            velocity: vel,
            goal,
            radius: SMB_BODY_LENGTH_PX * 0.5,
            grounded: ram[ADDR_FLOAT_STATE] == 0,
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
        let crop = self.visible_crop();
        let min_x = crop.x as f32;
        let max_x = (crop.x + crop.width) as f32;
        let min_y = crop.y as f32;
        let max_y = (crop.y + crop.height) as f32;
        let cam_x_u16 = (u16::from(ram[ADDR_CAM_PAGE]) << 8) | u16::from(ram[ADDR_CAM_X]);

        if let Some(gym_rt) = &self.gym
            && let gym::GymGoal::Waypoints {
                points,
                len,
                bidirectional,
                ..
            } = gym_rt.plan.goal
        {
            let leg_count = usize::from(len);
            if leg_count == 0 {
                return overlay;
            }
            let active_leg = gym_rt.active_leg.min(leg_count - 1);
            let (player_pos, _) = Self::mario_pos_and_vel(ram);
            for (idx, wp) in points[..leg_count].iter().enumerate().skip(active_leg) {
                let wp_x_u16 = (wp.x.round() as i32) as u16;
                let sx = f32::from(wp_x_u16.wrapping_sub(cam_x_u16) as i16);
                let sy = 240.0 - wp.y;
                let in_view = (min_x..=max_x).contains(&sx) && (min_y..=max_y).contains(&sy);
                let step = if leg_count > 1 {
                    Some((idx + 1) as u8)
                } else {
                    None
                };
                if idx == active_leg {
                    // For off-screen scrolling waypoints (T3), show a neutral-height
                    // edge chevron until the waypoint scrolls into view, matching the
                    // honest off-screen sensor behavior.
                    let marker_y = if in_view || bidirectional {
                        sy
                    } else {
                        (240.0 - player_pos.y).clamp(min_y + 20.0, max_y - 20.0)
                    };
                    overlay.markers.push(ViewerGoalMarker {
                        x: sx,
                        y: marker_y,
                        kind: ViewerGoalKind::Active,
                        step,
                        span_half_width: if in_view {
                            wp.require_grounded_y.map(|_| wp.half_width)
                        } else {
                            None
                        },
                        surface_y: if in_view {
                            wp.require_grounded_y.map(|wy| 240.0 - wy)
                        } else {
                            None
                        },
                        offscreen: !in_view,
                    });
                } else if in_view {
                    overlay
                        .markers
                        .push(ViewerGoalMarker::upcoming(sx, sy, step));
                }
            }
            return overlay;
        }

        // Native SMB1 / Gym scrolling exits: stay clean while scrolling, and highlight
        // the flagpole, castle axe, or sideways `$1F` exit pipe once visible on screen.
        let (left_col_u16, grid_origin_u16, visible_cols) = Self::visible_tile_window(ram);
        if let Some(gp) = Self::visible_goal_local_pos(ram, left_col_u16, visible_cols) {
            let origin_off = f32::from(grid_origin_u16.wrapping_sub(cam_x_u16) as i16);
            let sx = gp.x + origin_off;
            let sy = 240.0 - gp.y;
            if (min_x..=max_x).contains(&sx) && (min_y..=max_y).contains(&sy) {
                overlay.markers.push(ViewerGoalMarker::active(sx, sy));
            }
        }
        overlay
    }

    fn scripted_controls(&self, machine: &NesMachine) -> CreatureAction {
        let ram = machine.bus().ram();
        let (pos, _) = Self::mario_pos_and_vel(ram);
        let mx = Self::mario_world_x(ram);
        let top_y = Self::signed_screen_y(ram[ADDR_PLAYER_Y_HI], ram[ADDR_PLAYER_Y]);
        // Mario's feet sit at `top_y + 32` for both Small and Big Mario, and the
        // 13-row block buffer starts at screen Y = 32 (`ground_row = top_y / 16`).
        let ground_row = (top_y.max(0.0) as usize) / 16;
        let is_bidir = self.gym.as_ref().is_some_and(|g| {
            matches!(
                g.plan.goal,
                gym::GymGoal::Waypoints {
                    bidirectional: true,
                    ..
                }
            )
        });
        let cur_col = if is_bidir {
            (pos.x.max(0.0) as i32) / 16
        } else {
            (mx as i32) / 16
        };
        let grounded = ram[ADDR_FLOAT_STATE] == 0;

        let overhead_at = |col: i32| -> bool {
            if col < 0 || ground_row < 2 {
                return false;
            }
            let r_lo = ground_row.saturating_sub(4);
            let r_hi = ground_row.saturating_sub(1).min(SMB_GRID_ROWS);
            (r_lo..r_hi).any(|r| {
                matches!(
                    classify_metatile(Self::block_buffer_tile(ram, col as usize, r)),
                    SmbTileKind::Solid | SmbTileKind::Spring
                )
            })
        };

        let (move_dir, want_climb, needs_climb_higher, under_long_roof) = if let Some(gym_rt) =
            &self.gym
            && let gym::GymGoal::Waypoints {
                bidirectional: true,
                ..
            } = gym_rt.plan.goal
            && let Some(wp) = gym_rt.plan.goal.active_waypoint(gym_rt.active_leg)
        {
            let dx = wp.x - pos.x;
            let dist_x = dx.abs();
            let needs_climb = wp.y > pos.y + 12.0;
            let mut dir = if dx < -6.0 {
                -1_i32
            } else if dx > 6.0 {
                1_i32
            } else {
                0_i32
            };
            let ceiling_at = |col: i32| -> bool {
                if col < 0 || ground_row < 2 {
                    return false;
                }
                let r_lo = ground_row.saturating_sub(5);
                let r_hi = ground_row.saturating_sub(1).min(SMB_GRID_ROWS);
                (r_lo..r_hi).any(|r| {
                    matches!(
                        classify_metatile(Self::block_buffer_tile(ram, col as usize, r)),
                        SmbTileKind::Solid | SmbTileKind::Spring
                    )
                })
            };
            let left_col = ((pos.x - 6.0).max(0.0) as i32) / 16;
            let right_col = ((pos.x + 5.0).max(0.0) as i32) / 16;
            let overhead_here = needs_climb && (overhead_at(left_col) || overhead_at(right_col));
            let ceiling_here = needs_climb && (ceiling_at(left_col) || ceiling_at(right_col));
            // On the floor (`ground_row >= 10`), take off 1–2 tiles before an
            // overhanging ledge; on elevated platforms, wait for `ledge_edge_ahead`
            // so Mario uses the full platform runway before jumping across gaps.
            let overhead_ahead = needs_climb
                && ground_row >= 10
                && dir != 0
                && (overhead_at(cur_col + dir) || overhead_at(cur_col + dir * 2));
            // Only back out from a high roof (`ceiling_here`) when the climbing
            // target is actually right overhead (`dist_x < 48`), not while
            // traversing underneath a long overhang toward a distant step ledge.
            let escape_ceiling = overhead_here || (ceiling_here && dist_x < 48.0);
            if escape_ceiling && grounded {
                let open_left = (1..=6).find(|&d| cur_col - d >= 1 && !ceiling_at(cur_col - d));
                let open_right = (1..=6).find(|&d| cur_col + d <= 13 && !ceiling_at(cur_col + d));
                dir = match (open_left, open_right) {
                    (Some(l), Some(r)) => {
                        if l <= r {
                            -1
                        } else {
                            1
                        }
                    }
                    (Some(_), None) => -1,
                    (None, Some(_)) => 1,
                    (None, None) => dir,
                };
            }
            let jump_for_ledge =
                if needs_climb && ground_row >= 10 && !overhead_here && !ceiling_here {
                    overhead_ahead
                        || if wp.require_grounded_y.is_some() {
                            dist_x > wp.half_width + 2.0 && dist_x < wp.half_width + 30.0
                        } else {
                            dist_x < 40.0
                        }
                } else {
                    false
                };
            (
                dir,
                jump_for_ledge,
                needs_climb,
                ceiling_here && dist_x >= 48.0,
            )
        } else {
            (1_i32, false, false, false)
        };

        let col_ahead = (cur_col + move_dir).max(0) as usize;
        let col_far = (cur_col + move_dir * 2).max(0) as usize;
        let body_row = ground_row.saturating_sub(1);

        let tile_ahead = if body_row < SMB_GRID_ROWS {
            classify_metatile(Self::block_buffer_tile(ram, col_ahead, body_row))
        } else {
            SmbTileKind::Empty
        };
        let tile_far = if body_row < SMB_GRID_ROWS {
            classify_metatile(Self::block_buffer_tile(ram, col_far, body_row))
        } else {
            SmbTileKind::Empty
        };
        let exit_pipe_ahead = tile_ahead == SmbTileKind::ExitPipe
            || (tile_far == SmbTileKind::ExitPipe && tile_ahead == SmbTileKind::Empty);
        let wall_ahead = move_dir != 0
            && !exit_pipe_ahead
            && (matches!(tile_ahead, SmbTileKind::Solid | SmbTileKind::Spring)
                || matches!(tile_far, SmbTileKind::Solid | SmbTileKind::Spring));
        let pit_check_col = if is_bidir {
            ((pos.x + move_dir as f32 * 9.0).max(0.0) as usize) / 16
        } else {
            col_ahead
        };
        let pit_ahead = move_dir != 0
            && (!is_bidir || ground_row >= SMB_GRID_ROWS - 2)
            && ground_row < SMB_GRID_ROWS
            && classify_metatile(Self::block_buffer_tile(
                ram,
                pit_check_col,
                SMB_GRID_ROWS - 1,
            )) == SmbTileKind::Empty
            && classify_metatile(Self::block_buffer_tile(
                ram,
                pit_check_col,
                SMB_GRID_ROWS - 2,
            )) == SmbTileKind::Empty;
        let edge_col = ((pos.x + move_dir as f32 * 6.0).max(0.0) as usize) / 16;
        let ledge_edge_ahead = move_dir != 0
            && needs_climb_higher
            && ground_row < SMB_GRID_ROWS
            && classify_metatile(Self::block_buffer_tile(ram, edge_col, ground_row))
                == SmbTileKind::Empty;

        let mut enemy_ahead = false;
        for slot in 0..5 {
            if ram[ADDR_ENEMY_FLAG + slot] == 0
                || (ram[ADDR_ENEMY_STATE + slot] & 0x20) != 0
                || !is_smb_hazard_id(ram[ADDR_ENEMY_ID + slot])
            {
                continue;
            }
            let ex =
                i32::from(ram[ADDR_ENEMY_PAGE + slot]) * 256 + i32::from(ram[ADDR_ENEMY_X + slot]);
            let dx = (ex - mx as i32) * move_dir;
            if dx > 0 && dx < 44 {
                enemy_ahead = true;
                break;
            }
        }

        let jump = if grounded {
            wall_ahead || pit_ahead || ledge_edge_ahead || enemy_ahead || want_climb
        } else {
            // Hold jump while rising to clear taller pipes and pits.
            (ram[ADDR_PLAYER_VY] as i8) < 0
        };
        let is_big = ram[ADDR_PLAYER_STATUS] > 0;
        CreatureAction::Creature(CreatureControls {
            move_milli: (move_dir * 1000) as i16,
            jump,
            run: is_big || under_long_roof || !(needs_climb_higher && ground_row >= 10),
            dive: false,
        })
    }
}

/// Maps `(seed, variant)` onto the 16 title-screen start delays (`0..16`) while
/// guaranteeing that paired draws (`variant = 0` vs. `variant = 1`) always land
/// on opposite frame parities so single-parity SMB1 policies cannot clear both
/// halves of a pair on lucky carry-free seeds.
pub(crate) fn smb_title_wait_frames(seed: u64, variant: u8) -> usize {
    let base = ((seed.wrapping_mul(6_364_136_223_846_793_005) >> 32) % 16) as usize;
    base ^ usize::from(variant & 1)
}

/// Returns `pairs` deterministic SMB1 seeds whose mirrored `(false, true)`
/// variants cover `2 * pairs` **distinct** title-screen start delays without
/// collision (for `pairs == 8`, an exact bijection onto all 16 delays `0..16`).
pub(crate) fn smb_delay_covering_seeds(seed: u64, pairs: usize) -> Vec<u64> {
    let start_bucket = (seed % 8) as usize;
    let mut out = Vec::with_capacity(pairs);
    for i in 0..pairs {
        let target_bucket = (start_bucket + i) % 8;
        let base = seed.wrapping_add((i as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut s = base;
        loop {
            if (smb_title_wait_frames(s, 0) / 2) == target_bucket {
                out.push(s);
                break;
            }
            s = s.wrapping_add(1);
        }
    }
    out
}

#[cfg(test)]
mod title_wait_tests {
    use super::smb_title_wait_frames;

    #[test]
    fn title_wait_pairs_always_cover_opposite_parities_and_all_delays() {
        let mut seen_v0 = [false; 16];
        let mut seen_v1 = [false; 16];
        for seed in 0..512_u64 {
            let w0 = smb_title_wait_frames(seed, 0);
            let w1 = smb_title_wait_frames(seed, 1);
            assert!(w0 < 16 && w1 < 16);
            assert_ne!(w0, w1, "seed {seed} collided");
            assert_ne!(w0 & 1, w1 & 1, "seed {seed} shared parity ({w0} vs {w1})");
            seen_v0[w0] = true;
            seen_v1[w1] = true;
        }
        assert!(seen_v0.iter().all(|&seen| seen));
        assert!(seen_v1.iter().all(|&seen| seen));
    }
}
