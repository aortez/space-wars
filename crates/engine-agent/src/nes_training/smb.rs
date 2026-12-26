//! `NesGameAdapter` for user-supplied NTSC *Super Mario Bros.* (SMB1) ROMs.
//!
//! No copyrighted ROM bytes are bundled in the repository. Callers supply their
//! own NTSC SMB1 `.nes` file via `--rom <PATH>`, `SPACEWARS_NES_SMB_ROM`, or
//! the Space-Wars `<config-dir>/roms/` library.
//!
//! Standard NTSC SMB1 RAM map used (read-only; never written):
//! - `$000E`: game engine subroutine (`0x08` normal play, `0x04`/`0x05` flagpole/castle, `0x06`/`0x0B` dying)
//! - `$001D`: player float state (`0` grounded, `1` rising, `2` falling, `3` sliding flagpole)
//! - `$006D` / `$0086`: Mario horizontal page (`×256`) and screen X
//! - `$00B5` / `$00CE`: Mario vertical viewport (`1` on screen, `>=2` pit) and screen Y
//! - `$0057` / `$009F`: Mario signed X speed (1/16 px/frame) and Y speed (px/frame, down +)
//! - `$071A` / `$071C`: camera left page and fine X scroll
//! - `$0756`: power-up state (`0` small, `1` big, `2` fire), `$075A`: lives (0-based)
//! - `$075C`: displayed level number (`0` = X-1, `1` = X-2, ...), `$075F`: world index (0-based), `$0760`: area/sub-area index
//! - `$0770` / `$0772`: operation mode (`1` game, `2` victory, `3` game over) and task (`3` running)
//! - `$0500..$069F`: live 2-screen 16×13 metatile collision ring buffer (`$00` empty,
//!   `$C2`/`$C3` coins, `$24`/`$25` flagpole, `$5F`/`$60` invisible hidden blocks, other non-zero solid)
//! - `$000F..$0013`: enemy active flags (5 slots), `$0016..$001A` enemy IDs, `$001E..$0022` states,
//!   `$006E..$0072` page X, `$0087..$008B` X, `$00B6..$00BA` Y high viewport, `$00CF..$00D3` Y,
//!   `$0058..$005C` X vel, `$00A0..$00A4` Y vel
//! - `$0014` / `$001B` / `$0073` / `$008C` / `$00D4`: power-up slot active flag, type, page X, X, Y

use super::{
    NesGameAdapter,
    polar::{MAX_TILE_GRID_ROWS, NesObject, NesSelfState, TileGrid, encode_tile_grid_observation},
};
use crate::creature_task::CreatureTickSample;
use engine_common::{
    ClockDuckOutcome, NativeVideoCrop, NesSmbCoursePattern, brain_controls::CreatureControls,
};
use engine_core::Vec2;
use engine_nes::{
    CartridgeIdentity, CartridgeImage, ControllerButtons, FRAME_HEIGHT, FRAME_WIDTH, FrameInput,
    NesMachine,
};
use engine_rapier::world::polar::policy::{CreatureObservation, ObjectKind};
use scenario_clock::duck_training::DuckProgress;
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, RwLock},
};

pub const ENV_SMB_ROM: &str = "SPACEWARS_NES_SMB_ROM";
pub const SMB_BODY_LENGTH_PX: f32 = 16.0;
const SMB_TILE_PX: f32 = 16.0;
const SMB_GRID_COLS: usize = 16;
const SMB_GRID_ROWS: usize = 13;
const SMB_GRID_TOP_Y: f32 = 32.0;
const SMB_SCREEN_H: f32 = FRAME_HEIGHT as f32;
const SMB_CHECKPOINT_PX: u32 = 512;
const SMB_SUB_MILESTONE_PX: u32 = 128;
const MAX_ROM_BYTES: u64 = 16 * 1024 * 1024;

pub const SMB_VISIBLE_CROP: NativeVideoCrop = NativeVideoCrop {
    x: 0,
    y: 8,
    width: FRAME_WIDTH as u32,
    height: (FRAME_HEIGHT - 16) as u32,
};

// RAM addresses
const ADDR_ENGINE_SUB: usize = 0x000e;
const ADDR_ENEMY_FLAG: usize = 0x000f;
const ADDR_POWERUP_FLAG: usize = 0x0014;
const ADDR_ENEMY_ID: usize = 0x0016;
const ADDR_POWERUP_TYPE: usize = 0x001b;
const ADDR_FLOAT_STATE: usize = 0x001d;
const ADDR_ENEMY_STATE: usize = 0x001e;
const ADDR_PLAYER_VX: usize = 0x0057;
const ADDR_ENEMY_VX: usize = 0x0058;
const ADDR_PLAYER_PAGE: usize = 0x006d;
const ADDR_ENEMY_PAGE: usize = 0x006e;
const ADDR_POWERUP_PAGE: usize = 0x0073;
const ADDR_PLAYER_X: usize = 0x0086;
const ADDR_ENEMY_X: usize = 0x0087;
const ADDR_POWERUP_X: usize = 0x008c;
const ADDR_PLAYER_VY: usize = 0x009f;
const ADDR_ENEMY_VY: usize = 0x00a0;
const ADDR_PLAYER_Y_HI: usize = 0x00b5;
const ADDR_ENEMY_Y_HI: usize = 0x00b6;
const ADDR_POWERUP_Y_HI: usize = 0x00bb;
const ADDR_PLAYER_Y: usize = 0x00ce;
const ADDR_ENEMY_Y: usize = 0x00cf;
const ADDR_POWERUP_Y: usize = 0x00d4;
const ADDR_BLOCK_BUFFER: usize = 0x0500;
const ADDR_CAM_PAGE: usize = 0x071a;
const ADDR_CAM_X: usize = 0x071c;
const ADDR_AREA_POINTER: usize = 0x0750;
const ADDR_PLAYER_STATUS: usize = 0x0756;
const ADDR_LIVES: usize = 0x075a;
const ADDR_LEVEL: usize = 0x075c;
const ADDR_WORLD: usize = 0x075f;
const ADDR_AREA: usize = 0x0760;
const ADDR_OPER_MODE: usize = 0x0770;
const ADDR_OPER_TASK: usize = 0x0772;
const ADDR_TIMER_HUNDREDS: usize = 0x07f8;
const ADDR_TIMER_TENS: usize = 0x07f9;
const ADDR_TIMER_ONES: usize = 0x07fa;

// Tile-index encoding of "NINTENDO" in SMB1's title screen nametable data (PRG-ROM signature).
const SMB1_TITLE_SIGNATURE: [u8; 8] = [0x17, 0x12, 0x17, 0x1d, 0x0e, 0x17, 0x0d, 0x18];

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

/// Checks whether a parsed cartridge matches the NTSC *Super Mario Bros.* (NROM 32K/8K)
/// hardware profile and either carries SMB1's title signature or a matching filename hint.
pub fn is_smb1_cartridge(image: &CartridgeImage, filename_hint: Option<&str>) -> bool {
    let meta = image.metadata();
    if meta.mapper != 0
        || meta.prg_rom_len != 32_768
        || meta.chr_rom_len != 8_192
        || meta.chr_is_ram
    {
        return false;
    }
    if image
        .prg_rom()
        .windows(SMB1_TITLE_SIGNATURE.len())
        .any(|w| w == SMB1_TITLE_SIGNATURE)
    {
        return true;
    }
    filename_hint.is_some_and(|name| {
        let lower = name.to_ascii_lowercase();
        lower.contains("super mario bros")
            || lower.contains("super_mario_bros")
            || lower.contains("smb1")
            || lower == "smb.nes"
            || lower == "smb"
    })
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

fn default_roms_dir() -> Option<PathBuf> {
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

fn discover_smb_rom_in_dir_matching(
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
            // Prefer an exact PRG signature match over a filename-only match.
            if arc
                .prg_rom()
                .windows(SMB1_TITLE_SIGNATURE.len())
                .any(|w| w == SMB1_TITLE_SIGNATURE)
            {
                if expected_identity.is_none() {
                    return Some(arc);
                }
                if sig_match.is_none() {
                    sig_match = Some(arc);
                }
            } else if fallback.is_none() {
                fallback = Some(arc);
            }
        }
    }
    sig_match.or(fallback)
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

/// Resolves the SMB1 ROM from (1) explicit registration, (2) `SPACEWARS_NES_SMB_ROM`,
/// or (3) auto-discovery in `<config-dir>/roms/`, without mutating global state.
pub fn resolve_rom() -> Result<Arc<CartridgeImage>, String> {
    resolve_rom_for_run(None, None, None)
}

#[cfg(test)]
pub(crate) fn resolve_rom_in_dir(roms_dir: Option<&Path>) -> Result<Arc<CartridgeImage>, String> {
    resolve_rom_for_run_in_dir(None, None, None, roms_dir)
}

/// Classifies a tile ID read from SMB1's live collision buffer (`$0500..$069F`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmbTileKind {
    Empty,
    Solid,
    Coin,
    Flagpole,
}

#[inline]
pub fn classify_metatile(tile: u8) -> SmbTileKind {
    match tile {
        // Empty air and unbumped invisible blocks (do not leak hidden blocks to the brain).
        0x00 | 0x5f | 0x60 => SmbTileKind::Empty,
        // Floating coins.
        0xc2 | 0xc3 => SmbTileKind::Coin,
        // Flagpole shaft / orb.
        0x24 | 0x25 => SmbTileKind::Flagpole,
        // Ground, bricks, question blocks, pipes, bridges, stairs, solid walls.
        _ => SmbTileKind::Solid,
    }
}

/// Returns true when an SMB1 object ID (`$0016..$001A`) is an actual enemy or
/// lethal projectile/firebar, excluding non-hazard platforms (`0x24..=0x2c`),
/// power-ups (`0x2e`), vines (`0x2f`), flagpole/castle flags (`0x30`/`0x31`),
/// fireworks (`0x16`), warp/Toad, and spawner objects (`0x37+`).
#[inline]
pub fn is_smb_hazard_id(enemy_id: u8) -> bool {
    matches!(enemy_id, 0x00..=0x15 | 0x1b..=0x22 | 0x2d)
}

/// Returns true when slot 5 (`$001B`) holds an actual power-up object
/// (Super Mushroom, Fire Flower, Starman, or 1-Up Mushroom) rather than
/// level-management objects such as the flagpole flag (`0x30`) or vine (`0x2f`).
#[inline]
pub fn is_smb_powerup_id(object_id: u8) -> bool {
    object_id == 0x2e
}

#[inline]
fn screen_to_world_y(screen_y: f32) -> f32 {
    SMB_SCREEN_H - screen_y
}

#[derive(Debug, Clone)]
pub struct SmbAdapter {
    pattern: NesSmbCoursePattern,
    start_x: u32,
    initial_lives: u8,
    prev_world_level: (u8, u8),
    prev_area: u8,
    prev_area_pointer: u8,
    was_gameplay_active: bool,
    last_active_x: u32,
    pending_new_level_start: bool,
    stage_offset_px: u32,
    max_progress_px: u32,
    /// Anchor for stall detection: only advances once Mario moves >= 8 px past
    /// it, so steady 1–3 px/frame running resets the stall timer instead of
    /// falsely timing out at `stall_ticks`.
    stage_stall_anchor_px: u32,
    area_stall_anchor_x: u32,
    active_stall_ticks: u64,
    cleared: bool,
}

impl SmbAdapter {
    pub fn new(pattern: NesSmbCoursePattern) -> Self {
        Self {
            pattern,
            start_x: 0,
            initial_lives: 2,
            prev_world_level: (0, 0),
            prev_area: 0,
            prev_area_pointer: 0,
            was_gameplay_active: false,
            last_active_x: 0,
            pending_new_level_start: false,
            stage_offset_px: 0,
            max_progress_px: 0,
            stage_stall_anchor_px: 0,
            area_stall_anchor_x: 0,
            active_stall_ticks: 0,
            cleared: false,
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
        matches!(ram[ADDR_ENGINE_SUB], 0x06 | 0x0b) || ram[ADDR_PLAYER_Y_HI] >= 2
    }

    #[inline]
    pub fn ram_lives(ram: &[u8]) -> u8 {
        ram[ADDR_LIVES]
    }

    #[inline]
    pub fn mario_world_x(ram: &[u8]) -> u32 {
        u32::from(ram[ADDR_PLAYER_PAGE]) * 256 + u32::from(ram[ADDR_PLAYER_X])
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

    /// Extracts merged solid-tile boxes, collectible coins, flagpole, enemies,
    /// and power-ups directly from SMB1's 2 KiB CPU RAM.
    pub fn encode_ram_into(
        &self,
        ram: &[u8],
        _tick: u64,
        prev_controls: CreatureControls,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let (player_pos, player_vel) = Self::mario_pos_and_vel(ram);
        let cam_x = usize::from(ram[ADDR_CAM_PAGE]) * 256 + usize::from(ram[ADDR_CAM_X]);
        let left_col = cam_x / 16;
        // Restrict extraction to the visible 256-px screen (`16` columns on
        // tile alignment, `17` while mid-scroll). Reading further into the
        // 32-column ring buffer pulls stale terrain from behind the camera
        // before SMB1's AreaParserCore overwrites those columns.
        let visible_cols = if (cam_x & 15) == 0 {
            SMB_GRID_COLS
        } else {
            SMB_GRID_COLS + 1
        };

        let mut solid_rows = [0_u32; MAX_TILE_GRID_ROWS];
        let mut obj_buf = [NesObject {
            kind: ObjectKind::OtherSolid,
            position: Vec2::ZERO,
            velocity: Vec2::ZERO,
            radius: 0.0,
            hazard_radius: 0.0,
            hazard_enabled: false,
            active_frame: false,
        }; 40];
        let mut obj_len = 0_usize;
        let mut push_obj = |obj: NesObject| {
            if obj_len < obj_buf.len() {
                obj_buf[obj_len] = obj;
                obj_len += 1;
            }
        };
        let mut flagpole_pos: Option<Vec2> = None;

        // Pack the visible on-screen slice of SMB1's collision buffer into a
        // 52-byte bitmask grid (r = 0 is bottom row 12 at world Y 0..16;
        // r = 12 is top row 0 at 192..208).
        for row in 0..SMB_GRID_ROWS {
            let grid_row = SMB_GRID_ROWS - 1 - row;
            let screen_top = SMB_GRID_TOP_Y + row as f32 * SMB_TILE_PX;
            let mid_y = screen_to_world_y(screen_top + SMB_TILE_PX * 0.5);
            let mut row_bits = 0_u32;
            for dc in 0..visible_cols {
                let col = left_col + dc;
                let tile = Self::block_buffer_tile(ram, col, row);
                match classify_metatile(tile) {
                    SmbTileKind::Solid => {
                        row_bits |= 1_u32 << dc;
                    }
                    SmbTileKind::Empty => {}
                    SmbTileKind::Coin => {
                        push_obj(NesObject {
                            kind: ObjectKind::ClockEntrance,
                            position: Vec2::new((col as f32 + 0.5) * SMB_TILE_PX, mid_y),
                            velocity: Vec2::ZERO,
                            radius: 8.0,
                            hazard_radius: 0.0,
                            hazard_enabled: false,
                            active_frame: false,
                        });
                    }
                    SmbTileKind::Flagpole => {
                        let pos = Vec2::new((col as f32 + 0.5) * SMB_TILE_PX, mid_y);
                        if flagpole_pos.is_none_or(|p| pos.y > p.y) {
                            flagpole_pos = Some(pos);
                        }
                    }
                }
            }
            solid_rows[grid_row] = row_bits;
        }
        let grid = TileGrid {
            origin_x: left_col as f32 * SMB_TILE_PX,
            origin_y: 0.0,
            tile_size: SMB_TILE_PX,
            cols: visible_cols,
            rows: SMB_GRID_ROWS,
            solid_rows,
        };

        if let Some(fp) = flagpole_pos {
            push_obj(NesObject {
                kind: ObjectKind::ClockExit,
                position: fp,
                velocity: Vec2::ZERO,
                radius: 8.0,
                hazard_radius: 0.0,
                hazard_enabled: false,
                active_frame: false,
            });
        }

        // Active enemies (5 slots), filtered by actual hazard object IDs.
        for slot in 0..5 {
            if ram[ADDR_ENEMY_FLAG + slot] == 0 {
                continue;
            }
            let state = ram[ADDR_ENEMY_STATE + slot];
            // Skip defeated / falling-off enemies (high state bits).
            if (state & 0x20) != 0 {
                continue;
            }
            let enemy_id = ram[ADDR_ENEMY_ID + slot];
            if !is_smb_hazard_id(enemy_id) {
                continue;
            }
            let ex = (usize::from(ram[ADDR_ENEMY_PAGE + slot]) * 256
                + usize::from(ram[ADDR_ENEMY_X + slot])) as f32
                + 8.0;
            let ey = screen_to_world_y(
                Self::signed_screen_y(ram[ADDR_ENEMY_Y_HI + slot], ram[ADDR_ENEMY_Y + slot]) + 8.0,
            );
            let evx = f32::from(ram[ADDR_ENEMY_VX + slot] as i8) * (60.0 / 16.0);
            let evy = -f32::from(ram[ADDR_ENEMY_VY + slot] as i8) * 60.0;
            let is_tall = matches!(enemy_id, 0x00 | 0x01 | 0x05 | 0x0d);
            push_obj(NesObject {
                kind: ObjectKind::OtherSolid,
                position: Vec2::new(ex, ey),
                velocity: Vec2::new(evx, evy),
                radius: if is_tall { 12.0 } else { 8.0 },
                hazard_radius: if is_tall { 14.0 } else { 10.0 },
                hazard_enabled: true,
                active_frame: false,
            });
        }

        // Active power-up (slot 5 with object ID `0x2e`: mushroom / fire flower / star / 1-up).
        if ram[ADDR_POWERUP_FLAG] != 0 && is_smb_powerup_id(ram[ADDR_POWERUP_TYPE]) {
            let px = (usize::from(ram[ADDR_POWERUP_PAGE]) * 256 + usize::from(ram[ADDR_POWERUP_X]))
                as f32
                + 8.0;
            let py = screen_to_world_y(
                Self::signed_screen_y(ram[ADDR_POWERUP_Y_HI], ram[ADDR_POWERUP_Y]) + 8.0,
            );
            push_obj(NesObject {
                kind: ObjectKind::Planet,
                position: Vec2::new(px, py),
                velocity: Vec2::ZERO,
                radius: 8.0,
                hazard_radius: 0.0,
                hazard_enabled: false,
                active_frame: false,
            });
        }

        // Honest objective direction: flagpole when in view, otherwise straight ahead to the right.
        let goal = flagpole_pos
            .unwrap_or_else(|| Vec2::new(player_pos.x + 12.0 * SMB_TILE_PX, player_pos.y));
        let is_big = ram[ADDR_PLAYER_STATUS] > 0;
        let grounded = ram[ADDR_FLOAT_STATE] == 0;
        // Feed SMB1's real HUD countdown clock (each NES timer tick is 24 frames = 0.4 s)
        // rather than the trainer's per-tier visit cap, so observations stay identical
        // across curriculum tiers (1-1, 1-1 speed, 1-2) and live play without offering
        // a smooth 60 Hz frame-counter shortcut.
        let game_timer = u32::from(ram[ADDR_TIMER_HUNDREDS]) * 100
            + u32::from(ram[ADDR_TIMER_TENS]) * 10
            + u32::from(ram[ADDR_TIMER_ONES]);
        let remaining_seconds = game_timer as f32 * 0.4;

        let state = NesSelfState {
            origin: player_pos,
            velocity: player_vel,
            goal,
            goal_velocity: Vec2::ZERO,
            gravity: Vec2::new(0.0, -32.0 * SMB_BODY_LENGTH_PX),
            remaining_seconds,
            health_fraction: match ram[ADDR_PLAYER_STATUS] {
                0 => 0.5,
                1 => 0.85,
                _ => 1.0,
            },
            grounded,
            energy_fraction: 1.0,
            body_length: SMB_BODY_LENGTH_PX,
            width: 14.0,
            height: if is_big { 30.0 } else { 16.0 },
            top_speed: 150.0,
            jump_height: 68.0,
            can_run: true,
            can_dive: true,
            prev_controls,
        };
        encode_tile_grid_observation(&state, &grid, &obj_buf[..obj_len], out)
    }

    pub fn update_from_ram(&mut self, ram: &[u8], tick: u64) -> DuckProgress {
        let gameplay_active = Self::is_ram_gameplay_active(ram);
        let world_level = (ram[ADDR_WORLD], ram[ADDR_LEVEL]);
        let area = ram[ADDR_AREA];
        let area_pointer = ram[ADDR_AREA_POINTER];
        let current_x = Self::mario_world_x(ram);

        if world_level > self.prev_world_level {
            // Mario advanced to the next numbered level (e.g. 1-1 -> 1-2).
            // Defer latching `start_x` until normal play resumes after title card / intro pipe.
            self.stage_offset_px = self.max_progress_px.max(self.stage_offset_px + 3_200);
            self.prev_world_level = world_level;
            self.prev_area = area;
            self.prev_area_pointer = area_pointer;
            self.pending_new_level_start = true;
            self.stage_stall_anchor_px = self.stage_offset_px;
            self.area_stall_anchor_x = 0;
            self.active_stall_ticks = 0;
            if self.pattern != NesSmbCoursePattern::Smb1_2 {
                self.cleared = true;
            }
        } else if area != self.prev_area || area_pointer != self.prev_area_pointer {
            // Sub-area transition within the same level (e.g. 1-1 bonus pipe or
            // 1-2 overworld intro -> underground). Reset local area stall tracking
            // while keeping stage-wide `max_progress_px` intact.
            self.prev_area = area;
            self.prev_area_pointer = area_pointer;
            self.area_stall_anchor_x = current_x;
            self.active_stall_ticks = 0;
            if self.pending_new_level_start {
                self.start_x = current_x;
            }
        }

        if gameplay_active {
            if self.pending_new_level_start {
                self.start_x = current_x;
                self.stage_stall_anchor_px = self.max_progress_px;
                self.area_stall_anchor_x = current_x;
                self.pending_new_level_start = false;
                self.active_stall_ticks = 0;
            } else if !self.was_gameplay_active
                && (current_x.saturating_add(32) < self.area_stall_anchor_x
                    || current_x.saturating_add(32) < self.last_active_x)
            {
                // Confirmed same-level room reload (e.g. entering a bonus pipe
                // where `$0760` stayed unchanged and Mario warped back to X≈24):
                // re-latch the local stall anchor without re-scoring stage distance.
                self.area_stall_anchor_x = current_x;
                self.active_stall_ticks = 0;
            }
            let stage_delta = current_x.saturating_sub(self.start_x);
            let total_progress = self.stage_offset_px.saturating_add(stage_delta);
            if total_progress > self.max_progress_px {
                self.max_progress_px = total_progress;
            }
            let mut made_progress = false;
            if total_progress >= self.stage_stall_anchor_px.saturating_add(8) {
                self.stage_stall_anchor_px = total_progress;
                made_progress = true;
            }
            if current_x >= self.area_stall_anchor_x.saturating_add(8) {
                self.area_stall_anchor_x = current_x;
                made_progress = true;
            }
            if made_progress {
                self.active_stall_ticks = 0;
            } else {
                self.active_stall_ticks = self.active_stall_ticks.saturating_add(1);
            }
            self.last_active_x = current_x;
        }
        self.was_gameplay_active = gameplay_active;

        let engine_sub = ram[ADDR_ENGINE_SUB];
        let float_state = ram[ADDR_FLOAT_STATE];
        let oper_mode = ram[ADDR_OPER_MODE];
        let y_hi = ram[ADDR_PLAYER_Y_HI];
        let lives = ram[ADDR_LIVES];

        let in_running_level = oper_mode == 1 && ram[ADDR_OPER_TASK] == 3;
        let flagpole_or_castle = oper_mode == 2
            || (in_running_level && (float_state == 3 || matches!(engine_sub, 0x04 | 0x05)));
        if flagpole_or_castle
            && !self.pending_new_level_start
            && (self.pattern != NesSmbCoursePattern::Smb1_2 || world_level >= (0, 1))
        {
            self.cleared = true;
        }

        let died = !self.cleared
            && (matches!(engine_sub, 0x06 | 0x0b)
                || y_hi >= 2
                || oper_mode == 3
                || lives < self.initial_lives);
        // Only time out on stall during active gameplay (never during flagpole
        // slides, castle walks, level title cards, or pipe transitions).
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
        "nes-smb"
    }

    fn body_length_px(&self) -> f32 {
        SMB_BODY_LENGTH_PX
    }

    fn visible_crop(&self) -> NativeVideoCrop {
        SMB_VISIBLE_CROP
    }

    fn max_ticks(&self) -> u64 {
        self.pattern.visit_ticks()
    }

    fn boot_cache_key(&self, seed: u64, variant: u8) -> u64 {
        smb_title_wait_frames(seed, variant) as u64
    }

    fn controls_to_buttons(&self, controls: CreatureControls) -> ControllerButtons {
        Self::controls_to_nes_buttons(controls)
    }

    fn boot_to_gameplay(
        &self,
        machine: &mut NesMachine,
        seed: u64,
        variant: u8,
    ) -> Result<(), String> {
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
        step_frames(machine, &mut seq, ControllerButtons::START, 3)?;
        step_frames(machine, &mut seq, ControllerButtons::NONE, 10)?;

        // Wait through the World 1-1 intro card until normal gameplay takes control.
        for _ in 0..240 {
            let ram = machine.bus().ram();
            if ram[ADDR_OPER_MODE] == 1 && ram[ADDR_OPER_TASK] == 3 && ram[ADDR_ENGINE_SUB] == 0x08
            {
                return Ok(());
            }
            step_frames(machine, &mut seq, ControllerButtons::NONE, 1)?;
        }
        Err("SMB ROM did not enter World 1-1 gameplay after pressing Start".into())
    }

    fn is_gameplay_active(&self, machine: &NesMachine) -> bool {
        Self::is_ram_gameplay_active(machine.bus().ram())
    }

    fn reset_episode_tracker(&mut self, machine: &NesMachine) {
        let ram = machine.bus().ram();
        self.start_x = Self::mario_world_x(ram);
        self.initial_lives = ram[ADDR_LIVES];
        self.prev_world_level = (ram[ADDR_WORLD], ram[ADDR_LEVEL]);
        self.prev_area = ram[ADDR_AREA];
        self.prev_area_pointer = ram[ADDR_AREA_POINTER];
        self.was_gameplay_active = Self::is_ram_gameplay_active(ram);
        self.last_active_x = self.start_x;
        self.pending_new_level_start = false;
        self.stage_offset_px = 0;
        self.max_progress_px = 0;
        self.stage_stall_anchor_px = 0;
        self.area_stall_anchor_x = self.start_x;
        self.active_stall_ticks = 0;
        self.cleared = false;
    }

    fn secondary_posture(&self, machine: &NesMachine) -> bool {
        machine.bus().ram()[ADDR_PLAYER_STATUS] > 0
    }

    fn update_after_step(
        &mut self,
        machine: &NesMachine,
        tick: u64,
        _controls: CreatureControls,
    ) -> DuckProgress {
        self.update_from_ram(machine.bus().ram(), tick)
    }

    fn observe_into(
        &self,
        machine: &NesMachine,
        tick: u64,
        prev_controls: CreatureControls,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        self.encode_ram_into(machine.bus().ram(), tick, prev_controls, out)
    }

    fn tick_sample(&self, machine: &NesMachine) -> Option<CreatureTickSample> {
        let ram = machine.bus().ram();
        let (pos, vel) = Self::mario_pos_and_vel(ram);
        Some(CreatureTickSample {
            position: pos,
            velocity: vel,
            goal: Vec2::new(pos.x + 12.0 * SMB_TILE_PX, pos.y),
            radius: SMB_BODY_LENGTH_PX * 0.5,
            grounded: ram[ADDR_FLOAT_STATE] == 0,
            ledge_attached: false,
            wall_jumps: 0,
            wall_slide_ticks: 0,
            wall_sliding: false,
        })
    }

    fn scripted_controls(&self, machine: &NesMachine) -> CreatureControls {
        let ram = machine.bus().ram();
        let mx = Self::mario_world_x(ram);
        let top_y = Self::signed_screen_y(ram[ADDR_PLAYER_Y_HI], ram[ADDR_PLAYER_Y]);
        // Mario's feet sit at `top_y + 32` for both Small and Big Mario, and the
        // 13-row block buffer starts at screen Y = 32 (`ground_row = top_y / 16`).
        let ground_row = (top_y.max(0.0) as usize) / 16;
        let col_ahead = (mx as usize / 16) + 1;
        let col_far = col_ahead + 1;
        let body_row = ground_row.saturating_sub(1);

        let wall_ahead = body_row < SMB_GRID_ROWS
            && (classify_metatile(Self::block_buffer_tile(ram, col_ahead, body_row))
                == SmbTileKind::Solid
                || classify_metatile(Self::block_buffer_tile(ram, col_far, body_row))
                    == SmbTileKind::Solid);
        let pit_ahead = ground_row < SMB_GRID_ROWS
            && classify_metatile(Self::block_buffer_tile(ram, col_ahead, SMB_GRID_ROWS - 1))
                == SmbTileKind::Empty
            && classify_metatile(Self::block_buffer_tile(ram, col_ahead, SMB_GRID_ROWS - 2))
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
                u32::from(ram[ADDR_ENEMY_PAGE + slot]) * 256 + u32::from(ram[ADDR_ENEMY_X + slot]);
            if ex > mx && ex - mx < 44 {
                enemy_ahead = true;
                break;
            }
        }

        let grounded = ram[ADDR_FLOAT_STATE] == 0;
        let jump = if grounded {
            wall_ahead || pit_ahead || enemy_ahead
        } else {
            // Hold jump while rising to clear taller pipes and pits.
            (ram[ADDR_PLAYER_VY] as i8) < 0
        };
        CreatureControls {
            move_milli: 1000,
            jump,
            run: true,
            dive: false,
        }
    }
}

fn smb_title_wait_frames(seed: u64, variant: u8) -> usize {
    let mixed = seed
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(u64::from(variant).wrapping_mul(1_442_695_040_888_963_407));
    ((mixed >> 32) % 32) as usize
}
