//! `NesGameAdapter` for user-supplied US NTSC *Bubble Bobble* (Mapper 1 / MMC1) ROMs.
//!
//! No copyrighted ROM bytes are bundled in the repository. Callers supply their
//! own US NTSC *Bubble Bobble* `.nes` file via `--rom <PATH>`,
//! `SPACEWARS_NES_BUBBLE_BOBBLE_ROM`, or the Space-Wars `<config-dir>/roms/`
//! library.
//!
//! Verified US NTSC *Bubble Bobble* CPU RAM map (`$0000..$07FF`):
//! - `$0012/$0013/$0014`: coroutine sleep counters for Task 2 (players),
//!   Task 3 (enemies), and Task 4 (bubbles); nonzero while scheduled.
//! - `$001F`: global frame counter.
//! - `$002E..$0041` / `$0042..$0055`: Player 1 (Bub) and Player 2 (Bob) state
//!   blocks (`+0` lives, `+2` power-ups, `+3` jump/fall/dying state, `+8` bubble
//!   cooldown, `+9` bubble contact, `+11` invulnerability frames).
//! - `$0056..$0061`: 4 enemy projectile slots × 3 bytes (OAM `$0268..$0287`).
//! - `$0068..$0083`: 7 normal-stage enemy slots × 4 bytes (OAM `$0210..$0247`,
//!   `+0 & 0x0F` species `1..=8`, `+2 & 0x10` trapped in bubble, `+2 & 0x08`
//!   popped/dead); on Super Drunk (`$0462 != 0`), `$006B` = bottle bitmask,
//!   `$006D` = boss phase (`0` fight, `2` giant bubble), `$006F` = boss HP
//!   (`60` normal), `$0072` = victory flag.
//! - `$0088..$00C3`: 15 bubble/fruit slots × 4 bytes (OAM `$0288..$02FF`).
//! - `$00C4..$00C9`: Baron von Blubba (`$C4 >= 4`) or stage/special bonus items
//!   (`$C4 == 1` at OAM `$0258`, `$C7 == 1` at OAM `$0260`).
//! - `$0200..$02FF`: OAM shadow (`$0200..$0207` P1 Bub, `$0208..$020F` P2 Bob;
//!   `+0` Y with `0xF4` offscreen, `+2 & 0x40` facing right, `+3` X).
//! - `$0401`: current 1-based round (`1..=112`; `>= 112` enters Super Drunk).
//! - `$0402`: menu cursor (`0` 1P, `1` 2P, `2` 1P Continue, `3` 2P Continue).
//! - `$040D`: Hurry Up / Baron countdown timer.
//! - `$044D`: Warp Umbrella stage-skip counter (disallowed during training).
//! - `$045F`: Potion / Secret Bonus Room flag (disallowed during training).
//! - `$0461`: EXTEND 1UP cutscene input-lock flag.
//! - `$0462`: Super Drunk boss stage flag (`1` in boss fight).
//! - `$0465/$0466`: Super Drunk left/right Lightning Potion availability.
//! - `$049A`: Crystal Ball flag (`1` unlocks extended rounds `A0..B2`).
//! - `$0500..$07FF`: unpacked 24×32 stage map (`tile == 0` solid brick; low 3
//!   bits encode bubble airflow direction: `3` right, `4` left, `2|7` down,
//!   otherwise up).
//!
//! Gameplay is 100% controller-only across all 113 stages (`1..=112` plus
//! Super Drunk `113`) in both 1-player solo Bub and 2-player co-op Bub+Bob
//! modes. Non-Round-1 starts write `$0401`/`$0402` (and `$049A` for `A0..B2`)
//! once in the 3-frame post-menu window before the ROM's own Continue Round /
//! Super Drunk loader runs; Round 1 boots completely cold with zero RAM writes.

use super::{
    NesGameAdapter,
    polar::{
        MAX_TILE_GRID_ROWS, NES_SENSOR_RANGE_PX, NesObject, NesSelfState, TileGrid,
        encode_tile_grid_observation,
    },
};
use crate::creature_task::{CreatureAction, CreatureTickSample};
use engine_common::{
    ClockDuckOutcome, NativeVideoCrop, NesBubbleBobbleCoursePattern, ViewerGoalMarker,
    ViewerGoalOverlay,
    brain_controls::{BubbleBobbleControls, CreatureControls},
};
use engine_core::Vec2;
use engine_nes::{
    CartridgeIdentity, CartridgeImage, ControllerButtons, FRAME_HEIGHT, FRAME_WIDTH, FrameInput,
    NesMachine,
};
use engine_rapier::world::polar::policy::{
    BUBBLE_BOBBLE_EXTRA_FEATURES, CreatureObservation, ObjectKind,
};
use scenario_clock::duck_training::DuckProgress;
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, RwLock},
};

pub const ENV_BUBBLE_BOBBLE_ROM: &str = "SPACEWARS_NES_BUBBLE_BOBBLE_ROM";
pub const BUBBLE_BOBBLE_BODY_LENGTH_PX: f32 = 12.0;
const BB_TILE_PX: f32 = 8.0;
const BB_GRID_COLS: usize = 32;
const BB_GRID_ROWS: usize = 24;
const BB_MAP_TOP_Y: f32 = 32.0;
const BB_SCREEN_H: f32 = FRAME_HEIGHT as f32;
const BB_STAGE_POINTS: u32 = 1_000;
const BB_ZONE_POINTS: u32 = 250;
const BB_SUB_MILESTONE_POINTS: u32 = 50;
const MAX_ROM_BYTES: u64 = 16 * 1024 * 1024;
const BOOT_MAX_FRAMES: usize = 1_200;
pub const HANDOVER_FRAMES: usize = 4;

pub const BUBBLE_BOBBLE_VISIBLE_CROP: NativeVideoCrop = NativeVideoCrop {
    x: 0,
    y: 8,
    width: FRAME_WIDTH as u32,
    height: (FRAME_HEIGHT - 16) as u32,
};

// Bank 7 hardware vectors for US NTSC Bubble Bobble (NMI=$CE07, RST=$E882, IRQ=$CE61).
const BB_US_VECTORS: [u8; 6] = [0x07, 0xce, 0x82, 0xe8, 0x61, 0xce];

// CPU RAM addresses ($0000..$07FF).
const ADDR_TASK_PLAYER: usize = 0x0012;
const ADDR_TASK_ENEMY: usize = 0x0013;
const ADDR_TASK_BUBBLE: usize = 0x0014;
const ADDR_P1_BASE: usize = 0x002e;
const ADDR_P2_BASE: usize = 0x0042;
const ADDR_ENEMY_PROJ_BASE: usize = 0x0056;
const ADDR_ENEMY_BASE: usize = 0x0068;
const ADDR_BOSS_BOTTLES: usize = 0x006b;
const ADDR_BOSS_PHASE: usize = 0x006d;
const ADDR_BOSS_HP: usize = 0x006f;
const ADDR_BOSS_VICTORY: usize = 0x0072;
const ADDR_BUBBLE_BASE: usize = 0x0088;
const ADDR_BARON_OR_BONUS: usize = 0x00c4;
const ADDR_SPECIAL_ITEM: usize = 0x00c7;
const ADDR_OAM_BASE: usize = 0x0200;
const ADDR_ROUND: usize = 0x0401;
const ADDR_MENU_CURSOR: usize = 0x0402;
const ADDR_HURRY_TIMER: usize = 0x040d;
const ADDR_WARP_SKIP: usize = 0x044d;
const ADDR_BONUS_ROOM: usize = 0x045f;
const ADDR_EXTEND_LOCK: usize = 0x0461;
const ADDR_BOSS_MODE: usize = 0x0462;
const ADDR_BOSS_POTION_L: usize = 0x0465;
const ADDR_BOSS_POTION_R: usize = 0x0466;
const ADDR_ENEMY_SPAWN_COUNT: usize = 0x0496;
const ADDR_CRYSTAL_BALL: usize = 0x049a;
const ADDR_TILE_MAP: usize = 0x0500;

const OAM_OFFSCREEN_Y: u8 = 0xf4;
const OAM_P1_BASE: usize = ADDR_OAM_BASE;
const OAM_P2_BASE: usize = ADDR_OAM_BASE + 0x08;
const OAM_ENEMY_BASE: usize = ADDR_OAM_BASE + 0x10;
const OAM_BOSS_CENTER: usize = ADDR_OAM_BASE + 0x30;
const OAM_BARON_A: usize = ADDR_OAM_BASE + 0x58;
const OAM_BARON_B: usize = ADDR_OAM_BASE + 0x60;
const OAM_ENEMY_PROJ_BASE: usize = ADDR_OAM_BASE + 0x68;
const OAM_BUBBLE_BASE: usize = ADDR_OAM_BASE + 0x88;

const ENEMY_SLOTS: usize = 7;
const ENEMY_PROJ_SLOTS: usize = 4;
const BUBBLE_SLOTS: usize = 15;
const BOSS_BOTTLE_SLOTS: usize = 6;

const BOSS_POTION_L_POS: (f32, f32) = (72.0, 48.0);
const BOSS_POTION_R_POS: (f32, f32) = (168.0, 48.0);

const PLAYER_OFF_LIVES: usize = 0x00;
const PLAYER_OFF_POWERUPS: usize = 0x02;
const PLAYER_OFF_VSTATE: usize = 0x03;
const PLAYER_OFF_BUBBLE_CD: usize = 0x08;
const PLAYER_OFF_ON_BUBBLE: usize = 0x09;
const PLAYER_OFF_INVULN: usize = 0x11;

const ENEMY_FLAG_DEAD: u8 = 0x08;
const ENEMY_FLAG_TRAPPED: u8 = 0x10;
const PLAYER_VSTATE_DYING: u8 = 0x80;
const POWERUP_SPEED_MASK: u8 = 0x81;
const POWERUP_RAPID_FIRE: u8 = 0x04;
const POWERUP_FIRE_BREATH: u8 = 0x08;
const POWERUP_LIGHTNING: u8 = 0x40;

const SUPER_DRUNK_DEFAULT_HP: u8 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NesBubbleBobbleCase {
    pub seed: u64,
    pub pattern: NesBubbleBobbleCoursePattern,
    pub entrance_right: bool,
    pub width: u16,
    pub height: u16,
}

impl NesBubbleBobbleCase {
    pub const fn seeded(
        seed: u64,
        pattern: NesBubbleBobbleCoursePattern,
        entrance_right: bool,
    ) -> Self {
        Self {
            seed,
            pattern,
            entrance_right,
            width: FRAME_WIDTH as u16,
            height: FRAME_HEIGHT as u16,
        }
    }

    pub const fn start_round(self) -> u8 {
        self.pattern.start_round(self.seed)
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
            "Bubble Bobble ROM revision mismatch: run recorded {expected}, local ROM is {actual}"
        ));
    }
    Ok(())
}

/// Checks whether a parsed cartridge matches US NTSC *Bubble Bobble*
/// (Mapper 1 MMC1, 128 KiB PRG, 32 KiB CHR-ROM, Bank 7 reset/NMI/IRQ vectors).
pub fn is_bubble_bobble_cartridge(image: &CartridgeImage, _filename_hint: Option<&str>) -> bool {
    let meta = image.metadata();
    if meta.mapper != 1
        || meta.prg_rom_len != 131_072
        || meta.chr_rom_len != 32_768
        || meta.chr_is_ram
    {
        return false;
    }
    let prg = image.prg_rom();
    prg.len() >= 131_072 && prg[prg.len() - 6..] == BB_US_VECTORS
}

fn validate_bubble_bobble_cartridge(image: &CartridgeImage, source: &str) -> Result<(), String> {
    if !is_bubble_bobble_cartridge(image, None) {
        let meta = image.metadata();
        return Err(format!(
            "ROM {source} is not a supported US NTSC Bubble Bobble cartridge \
             (expected Mapper 1 MMC1, 128 KiB PRG, 32 KiB CHR-ROM with US NTSC vectors; \
             got mapper={}, prg={} bytes, chr={} bytes, chr_ram={})",
            meta.mapper, meta.prg_rom_len, meta.chr_rom_len, meta.chr_is_ram
        ));
    }
    Ok(())
}

/// Loads and parses an external `.nes` file without modifying process-global ROM state.
pub fn load_rom_path(path: &Path) -> Result<Arc<CartridgeImage>, String> {
    let meta = fs::metadata(path)
        .map_err(|e| format!("Could not read Bubble Bobble ROM {}: {e}", path.display()))?;
    if meta.len() > MAX_ROM_BYTES {
        return Err(format!(
            "Bubble Bobble ROM {} exceeds 16 MiB limit",
            path.display()
        ));
    }
    let bytes = fs::read(path)
        .map_err(|e| format!("Could not read Bubble Bobble ROM {}: {e}", path.display()))?;
    let image = CartridgeImage::parse(&bytes)
        .map_err(|e| format!("Invalid NES ROM {}: {e}", path.display()))?;
    Ok(Arc::new(image))
}

/// Loads an external `.nes` file and registers it as the process-level Bubble Bobble ROM.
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

/// Scans `dir` for a US NTSC Bubble Bobble `.nes` ROM, preferring exact identity matches.
pub fn discover_bubble_bobble_rom_in_dir_matching(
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
        let rank = if name == "bubble bobble.nes"
            || name == "bubble_bobble.nes"
            || name == "bubble-bobble.nes"
            || name == "bubblebobble.nes"
            || name == "bb.nes"
        {
            0_u8
        } else if name.contains("bubble") && name.contains("bobble") && !name.contains('2') {
            1
        } else if name.contains("bubble") {
            2
        } else {
            3
        };
        (rank, name)
    });
    let mut fallback: Option<Arc<CartridgeImage>> = None;
    for path in paths {
        let Ok(image) = load_rom_path(&path) else {
            continue;
        };
        if !is_bubble_bobble_cartridge(&image, None) {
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

pub fn discover_bubble_bobble_rom_in_dir(dir: &Path) -> Option<Arc<CartridgeImage>> {
    discover_bubble_bobble_rom_in_dir_matching(dir, None)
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
        dirs.push(PathBuf::from(home).join("roms"));
    }
    dirs.push(PathBuf::from("/var/lib/spacewars-trainer/roms"));
    dirs
}

/// Resolves the US NTSC Bubble Bobble ROM for a specific run without mutating global state.
pub fn resolve_rom_for_run(
    override_path: Option<&Path>,
    saved_path: Option<&Path>,
    expected_identity: Option<&str>,
) -> Result<Arc<CartridgeImage>, String> {
    if let Some(path) = override_path {
        let image = load_rom_path(path)?;
        validate_bubble_bobble_cartridge(&image, &path.display().to_string())?;
        if let Some(expected) = expected_identity {
            verify_rom_identity(&image, expected)?;
        }
        return Ok(image);
    }
    if let Some(path) = saved_path
        && path.is_file()
        && let Ok(image) = load_rom_path(path)
        && is_bubble_bobble_cartridge(&image, None)
        && expected_identity.is_none_or(|exp| format_rom_identity(image.identity()) == exp)
    {
        return Ok(image);
    }
    if let Some(image) = rom_slot().read().unwrap().as_ref()
        && is_bubble_bobble_cartridge(image, None)
        && expected_identity.is_none_or(|exp| format_rom_identity(image.identity()) == exp)
    {
        return Ok(Arc::clone(image));
    }
    if let Ok(raw) = env::var(ENV_BUBBLE_BOBBLE_ROM)
        && !raw.trim().is_empty()
    {
        let path = PathBuf::from(raw.trim());
        let image = load_rom_path(&path)?;
        validate_bubble_bobble_cartridge(&image, &path.display().to_string())?;
        if let Some(expected) = expected_identity {
            verify_rom_identity(&image, expected)?;
        }
        return Ok(image);
    }
    for dir in default_rom_dirs() {
        if let Some(image) = discover_bubble_bobble_rom_in_dir_matching(&dir, expected_identity) {
            return Ok(image);
        }
    }
    if let Some(expected) = expected_identity {
        return Err(format!(
            "No local US NTSC Bubble Bobble ROM matching run identity {expected} was found. \
             Supply the matching ROM via --rom <PATH>, {ENV_BUBBLE_BOBBLE_ROM}, or ~/.config/spacewars/roms/."
        ));
    }
    Err(format!(
        "Bubble Bobble ROM not found. Supply a local US NTSC Bubble Bobble .nes ROM via \
         --rom <PATH>, {ENV_BUBBLE_BOBBLE_ROM}, or ~/.config/spacewars/roms/."
    ))
}

pub fn resolve_rom() -> Result<Arc<CartridgeImage>, String> {
    if let Some(image) = rom_slot().read().unwrap().as_ref()
        && is_bubble_bobble_cartridge(image, None)
    {
        return Ok(Arc::clone(image));
    }
    let image = resolve_rom_for_run(None, None, None)?;
    register_rom_image(Arc::clone(&image));
    Ok(image)
}

/// Lossless 3-channel mapping for Bubble Bobble (`Left`/`Right`, `A` jump/bounce, `B` blow bubble).
pub const fn controls_to_nes_buttons(controls: BubbleBobbleControls) -> ControllerButtons {
    let mut bits = 0_u8;
    if controls.move_x_milli > 250 {
        bits |= ControllerButtons::RIGHT.bits();
    } else if controls.move_x_milli < -250 {
        bits |= ControllerButtons::LEFT.bits();
    }
    if controls.jump {
        bits |= ControllerButtons::A.bits();
    }
    if controls.bubble {
        bits |= ControllerButtons::B.bits();
    }
    ControllerButtons::from_bits(bits)
}

#[inline]
pub fn is_tile_solid(tile: u8) -> bool {
    tile == 0
}

/// Decodes the Bubble Bobble stage air current at `tile` (`$0500..$07FF`) in world Y-up coordinates.
/// Matches `$DBC0..$DC30`: `tile & 7 == 3` -> Right, `4` -> Left, `2 | 7` -> Down, otherwise Up.
#[inline]
pub fn tile_airflow_dir(tile: u8) -> (f32, f32) {
    match tile & 0x07 {
        3 => (1.0, 0.0),
        4 => (-1.0, 0.0),
        2 | 7 => (0.0, -1.0),
        _ => (0.0, 1.0),
    }
}

#[inline]
fn screen_to_world_center(sx: u8, sy: u8) -> Vec2 {
    Vec2::new(f32::from(sx) + 8.0, BB_SCREEN_H - (f32::from(sy) + 8.0))
}

#[inline]
fn player_ram_base(seat: usize) -> usize {
    if seat == 0 {
        ADDR_P1_BASE
    } else {
        ADDR_P2_BASE
    }
}

#[inline]
fn player_oam_base(seat: usize) -> usize {
    if seat == 0 { OAM_P1_BASE } else { OAM_P2_BASE }
}

/// Returns true when `seat` (`0` = P1 Bub, `1` = P2 Bob) is alive, non-dying,
/// and present in the arena.
///
/// Note: A living player falling through a floor wrap opening legitimately
/// crosses `OAM Y == 0xF4` (244) with `X` in the arena (`16..=224`). Only
/// inactive/hidden seats have `lives == 0`, the dying flag (`$80`), or the
/// cleared OAM sentinel `(X=0, Y=0xF4)`.
#[inline]
pub fn is_player_present(ram: &[u8], seat: usize) -> bool {
    if ram.len() < 0x0800 {
        return false;
    }
    let seat = seat.min(1);
    let base = player_ram_base(seat);
    let oam = player_oam_base(seat);
    ram[base + PLAYER_OFF_LIVES] > 0
        && (ram[base + PLAYER_OFF_VSTATE] & PLAYER_VSTATE_DYING) == 0
        && !(ram[oam] == OAM_OFFSCREEN_Y && ram[oam + 3] == 0)
}

/// Exact US NTSC Bubble Bobble ROM tile lookup matching `$D0BE..$D11D`.
///
/// Screen rows `32..224` index `$0500..$07FF` directly (`row = (y - 32) / 8`,
/// `col = x / 8`). Out-of-range Y coordinates (`y < 32` or `y >= 224`) fall
/// back at `$D107` to bottom row 23 (`$07E0 + col`).
#[inline]
pub fn rom_tile_at(ram: &[u8], screen_x: u8, screen_y: u8) -> u8 {
    let col = usize::from(screen_x >> 3);
    let row = if (32..224).contains(&screen_y) {
        usize::from((screen_y - 32) >> 3)
    } else {
        BB_GRID_ROWS - 1
    };
    ram[ADDR_TILE_MAP + row * BB_GRID_COLS + col]
}

/// True when Super Drunk is currently vulnerable inside the giant bubble (`$006D == 2`, `HP == 0`).
/// Distinguishes the giant bubble from Super Drunk's intro (`$006D == 0x0F`, `HP == 60`).
#[inline]
pub fn is_boss_in_giant_bubble(ram: &[u8]) -> bool {
    ram.len() >= 0x0800
        && ram[ADDR_BOSS_MODE] != 0
        && ram[ADDR_BOSS_HP] == 0
        && ram[ADDR_BOSS_PHASE] == 2
}

/// True once Super Drunk has entered the giant bubble or popped animation (`$006D` in `2..=4`, `HP == 0`).
#[inline]
fn is_boss_popped_or_giant(ram: &[u8]) -> bool {
    ram.len() >= 0x0800
        && ram[ADDR_BOSS_MODE] != 0
        && ram[ADDR_BOSS_HP] == 0
        && matches!(ram[ADDR_BOSS_PHASE], 2..=4)
}

const BB_MENU_WAIT_FRAMES: [usize; 4] = [0, 7, 15, 23];

#[inline]
fn bb_phase_bucket(seed: u64, variant: u8) -> u8 {
    (((seed as u8) & 1) << 1) | (variant & 1)
}

/// Returns true when the Bubble Bobble ROM is in an active game session
/// (at least one player has lives remaining and player task is initialized).
pub fn is_ram_in_game_session(ram: &[u8]) -> bool {
    if ram.len() < 0x0800 {
        return false;
    }
    let p1_lives = ram[ADDR_P1_BASE + PLAYER_OFF_LIVES];
    let p2_lives = ram[ADDR_P2_BASE + PLAYER_OFF_LIVES];
    p1_lives > 0 || p2_lives > 0
}

/// Returns remaining lives for `seat` (`0` = P1 Bub, `1` = P2 Bob).
pub fn ram_seat_lives(ram: &[u8], seat: usize) -> u8 {
    if ram.len() < 0x0800 {
        return 0;
    }
    ram[player_ram_base(seat.min(1)) + PLAYER_OFF_LIVES]
}

/// Returns true when `seat` (`0` = P1 Bub, `1` = P2 Bob) is currently playing its death animation.
pub fn is_ram_seat_dying(ram: &[u8], seat: usize) -> bool {
    if ram.len() < 0x0800 {
        return false;
    }
    (ram[player_ram_base(seat.min(1)) + PLAYER_OFF_VSTATE] & PLAYER_VSTATE_DYING) != 0
}

/// Returns true when the Bubble Bobble ROM is in active interactive gameplay
/// (not title/menu, stage scroll, EXTEND cutscene, or secret bonus room).
pub fn is_ram_gameplay_active(ram: &[u8]) -> bool {
    if ram.len() < 0x0800 {
        return false;
    }
    let task_player = ram[ADDR_TASK_PLAYER] != 0;
    let task_enemy = ram[ADDR_TASK_ENEMY] != 0;
    let task_bubble = ram[ADDR_TASK_BUBBLE] != 0;
    let boss_mode = ram[ADDR_BOSS_MODE] != 0;
    let extend_lock = ram[ADDR_EXTEND_LOCK] != 0;
    let bonus_room = ram[ADDR_BONUS_ROOM] != 0;
    let p1_lives = ram[ADDR_P1_BASE + PLAYER_OFF_LIVES];
    let p2_lives = ram[ADDR_P2_BASE + PLAYER_OFF_LIVES];
    if extend_lock || bonus_room || !task_player || !task_bubble || (p1_lives == 0 && p2_lives == 0)
    {
        return false;
    }
    if boss_mode {
        ram[ADDR_BOSS_VICTORY] == 0
    } else {
        task_enemy
    }
}

#[derive(Clone, Copy, Debug)]
struct DynamicGoal {
    world_pos: Vec2,
    is_pop_or_pickup: bool,
}

fn nearest_dist_sq(origin: Vec2, target: Vec2) -> f32 {
    // Bubble Bobble wraps vertically through floor/ceiling holes; keep direct
    // Euclidean distance for the vector direction while prioritizing closest targets.
    (target - origin).length_squared()
}

fn compute_dynamic_goal(ram: &[u8], seat: usize) -> DynamicGoal {
    let p_base = player_ram_base(seat);
    let p_oam = player_oam_base(seat);
    let self_pos = if is_player_present(ram, seat) {
        screen_to_world_center(ram[p_oam + 3], ram[p_oam])
    } else {
        Vec2::new(128.0, 48.0)
    };
    let boss_mode = ram[ADDR_BOSS_MODE] != 0;

    if boss_mode {
        let has_lightning = (ram[p_base + PLAYER_OFF_POWERUPS] & POWERUP_LIGHTNING) != 0;
        if !has_lightning {
            let mut best_potion: Option<(f32, Vec2)> = None;
            if ram[ADDR_BOSS_POTION_L] != 0 {
                let pos = Vec2::new(
                    BOSS_POTION_L_POS.0 + 8.0,
                    BB_SCREEN_H - (BOSS_POTION_L_POS.1 + 8.0),
                );
                best_potion = Some((nearest_dist_sq(self_pos, pos), pos));
            }
            if ram[ADDR_BOSS_POTION_R] != 0 {
                let pos = Vec2::new(
                    BOSS_POTION_R_POS.0 + 8.0,
                    BB_SCREEN_H - (BOSS_POTION_R_POS.1 + 8.0),
                );
                let d2 = nearest_dist_sq(self_pos, pos);
                if best_potion.is_none_or(|(bd, _)| d2 < bd) {
                    best_potion = Some((d2, pos));
                }
            }
            if let Some((_, pos)) = best_potion {
                return DynamicGoal {
                    world_pos: pos,
                    is_pop_or_pickup: true,
                };
            }
        }
        let boss_pos = if ram[OAM_BOSS_CENTER] != OAM_OFFSCREEN_Y {
            screen_to_world_center(ram[OAM_BOSS_CENTER + 3], ram[OAM_BOSS_CENTER])
        } else {
            Vec2::new(128.0, 128.0)
        };
        let boss_bubbled = is_boss_in_giant_bubble(ram);
        return DynamicGoal {
            world_pos: boss_pos,
            is_pop_or_pickup: boss_bubbled,
        };
    }

    // Normal stage: prioritize nearest trapped enemy (go pop before breakout!),
    // else nearest free enemy (go bubble it!), else nearest fruit/item.
    let mut best_trapped: Option<(f32, Vec2)> = None;
    let mut best_free: Option<(f32, Vec2)> = None;
    for i in 0..ENEMY_SLOTS {
        let zp = ADDR_ENEMY_BASE + i * 4;
        let etype = ram[zp] & 0x0f;
        if etype == 0 {
            continue;
        }
        let flags = ram[zp + 2];
        if (flags & ENEMY_FLAG_DEAD) != 0 {
            continue;
        }
        let oam = OAM_ENEMY_BASE + i * 8;
        let sy = ram[oam];
        if sy == OAM_OFFSCREEN_Y {
            continue;
        }
        let pos = screen_to_world_center(ram[oam + 3], sy);
        let d2 = nearest_dist_sq(self_pos, pos);
        if (flags & ENEMY_FLAG_TRAPPED) != 0 {
            if best_trapped.is_none_or(|(bd, _)| d2 < bd) {
                best_trapped = Some((d2, pos));
            }
        } else if best_free.is_none_or(|(bd, _)| d2 < bd) {
            best_free = Some((d2, pos));
        }
    }
    if let Some((_, pos)) = best_trapped {
        return DynamicGoal {
            world_pos: pos,
            is_pop_or_pickup: true,
        };
    }
    if let Some((_, pos)) = best_free {
        return DynamicGoal {
            world_pos: pos,
            is_pop_or_pickup: false,
        };
    }

    // All enemies cleared: guide toward nearest bonus fruit/item during grace period.
    let mut best_item: Option<(f32, Vec2)> = None;
    for i in 0..BUBBLE_SLOTS {
        let zp = ADDR_BUBBLE_BASE + i * 4;
        if ram[zp] != 0xff {
            continue;
        }
        let oam = OAM_BUBBLE_BASE + i * 8;
        let sy = ram[oam];
        if sy == OAM_OFFSCREEN_Y {
            continue;
        }
        let pos = screen_to_world_center(ram[oam + 3], sy);
        let d2 = nearest_dist_sq(self_pos, pos);
        if best_item.is_none_or(|(bd, _)| d2 < bd) {
            best_item = Some((d2, pos));
        }
    }
    if let Some((_, pos)) = best_item {
        return DynamicGoal {
            world_pos: pos,
            is_pop_or_pickup: true,
        };
    }
    DynamicGoal {
        world_pos: Vec2::new(128.0, 128.0),
        is_pop_or_pickup: false,
    }
}

#[derive(Clone, Debug)]
struct VelocityTracker {
    player_pos: [Option<Vec2>; 2],
    player_vel: [Vec2; 2],
    enemy_pos: [Option<Vec2>; ENEMY_SLOTS],
    enemy_vel: [Vec2; ENEMY_SLOTS],
    bubble_pos: [Option<Vec2>; BUBBLE_SLOTS],
    bubble_vel: [Vec2; BUBBLE_SLOTS],
    baron_pos: [Option<Vec2>; 2],
    baron_vel: [Vec2; 2],
    boss_pos: Option<Vec2>,
    boss_vel: Vec2,
    proj_pos: [Option<Vec2>; BOSS_BOTTLE_SLOTS],
    proj_vel: [Vec2; BOSS_BOTTLE_SLOTS],
}

impl Default for VelocityTracker {
    fn default() -> Self {
        Self {
            player_pos: [None; 2],
            player_vel: [Vec2::ZERO; 2],
            enemy_pos: [None; ENEMY_SLOTS],
            enemy_vel: [Vec2::ZERO; ENEMY_SLOTS],
            bubble_pos: [None; BUBBLE_SLOTS],
            bubble_vel: [Vec2::ZERO; BUBBLE_SLOTS],
            baron_pos: [None; 2],
            baron_vel: [Vec2::ZERO; 2],
            boss_pos: None,
            boss_vel: Vec2::ZERO,
            proj_pos: [None; BOSS_BOTTLE_SLOTS],
            proj_vel: [Vec2::ZERO; BOSS_BOTTLE_SLOTS],
        }
    }
}

impl VelocityTracker {
    fn update_slot(prev: &mut Option<Vec2>, vel: &mut Vec2, next: Option<Vec2>) {
        match (*prev, next) {
            (Some(p), Some(n)) => {
                let d = n - p;
                // Ignore vertical screen-wrap teleports or respawn snaps.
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
        self.enemy_vel = [Vec2::ZERO; ENEMY_SLOTS];
        self.bubble_vel = [Vec2::ZERO; BUBBLE_SLOTS];
        self.baron_vel = [Vec2::ZERO; 2];
        self.boss_vel = Vec2::ZERO;
        self.proj_vel = [Vec2::ZERO; BOSS_BOTTLE_SLOTS];
    }

    fn update_from_ram(&mut self, ram: &[u8]) {
        if ram.len() < 0x0800 {
            return;
        }
        for seat in 0..2 {
            let oam = player_oam_base(seat);
            let next = is_player_present(ram, seat)
                .then(|| screen_to_world_center(ram[oam + 3], ram[oam]));
            Self::update_slot(&mut self.player_pos[seat], &mut self.player_vel[seat], next);
        }
        let boss_mode = ram[ADDR_BOSS_MODE] != 0;
        if boss_mode {
            let next_boss = (ram[OAM_BOSS_CENTER] != OAM_OFFSCREEN_Y)
                .then(|| screen_to_world_center(ram[OAM_BOSS_CENTER + 3], ram[OAM_BOSS_CENTER]));
            Self::update_slot(&mut self.boss_pos, &mut self.boss_vel, next_boss);
            let mask = ram[ADDR_BOSS_BOTTLES];
            for k in 0..BOSS_BOTTLE_SLOTS {
                let oam = OAM_BARON_A + k * 8;
                let active = (mask & (1 << k)) != 0 && ram[oam] != OAM_OFFSCREEN_Y;
                let next = active.then(|| screen_to_world_center(ram[oam + 3], ram[oam]));
                Self::update_slot(&mut self.proj_pos[k], &mut self.proj_vel[k], next);
            }
            for i in 0..ENEMY_SLOTS {
                self.enemy_pos[i] = None;
                self.enemy_vel[i] = Vec2::ZERO;
            }
            for b in 0..2 {
                self.baron_pos[b] = None;
                self.baron_vel[b] = Vec2::ZERO;
            }
        } else {
            self.boss_pos = None;
            self.boss_vel = Vec2::ZERO;
            for i in 0..ENEMY_SLOTS {
                let zp = ADDR_ENEMY_BASE + i * 4;
                let oam = OAM_ENEMY_BASE + i * 8;
                let active = (ram[zp] & 0x0f) != 0
                    && (ram[zp + 2] & ENEMY_FLAG_DEAD) == 0
                    && ram[oam] != OAM_OFFSCREEN_Y;
                let next = active.then(|| screen_to_world_center(ram[oam + 3], ram[oam]));
                Self::update_slot(&mut self.enemy_pos[i], &mut self.enemy_vel[i], next);
            }
            for k in 0..ENEMY_PROJ_SLOTS {
                let zp = ADDR_ENEMY_PROJ_BASE + k * 3;
                let oam = OAM_ENEMY_PROJ_BASE + k * 8;
                let active = ram[zp] != 0 && (ram[zp] & 0x0f) < 0x0e && ram[oam] != OAM_OFFSCREEN_Y;
                let next = active.then(|| screen_to_world_center(ram[oam + 3], ram[oam]));
                Self::update_slot(&mut self.proj_pos[k], &mut self.proj_vel[k], next);
            }
            for k in ENEMY_PROJ_SLOTS..BOSS_BOTTLE_SLOTS {
                self.proj_pos[k] = None;
                self.proj_vel[k] = Vec2::ZERO;
            }
            let baron_active = ram[ADDR_BARON_OR_BONUS] >= 4;
            for (b, oam) in [OAM_BARON_A, OAM_BARON_B].into_iter().enumerate() {
                let next = (baron_active && ram[oam] != OAM_OFFSCREEN_Y)
                    .then(|| screen_to_world_center(ram[oam + 3], ram[oam]));
                Self::update_slot(&mut self.baron_pos[b], &mut self.baron_vel[b], next);
            }
        }
        for i in 0..BUBBLE_SLOTS {
            let zp = ADDR_BUBBLE_BASE + i * 4;
            let oam = OAM_BUBBLE_BASE + i * 8;
            let active = ram[zp] != 0 && ram[oam] != OAM_OFFSCREEN_Y;
            let next = active.then(|| screen_to_world_center(ram[oam + 3], ram[oam]));
            Self::update_slot(&mut self.bubble_pos[i], &mut self.bubble_vel[i], next);
        }
    }
}

/// `NesGameAdapter` for US NTSC *Bubble Bobble* supporting all 112 normal/secret
/// rounds + Super Drunk boss (`113`), in both 1-player solo Bub and 2-player
/// co-op Bub+Bob modes.
pub struct BubbleBobbleAdapter {
    pattern: NesBubbleBobbleCoursePattern,
    two_player: bool,
    start_round: u8,
    max_ticks: u64,
    stall_ticks: u64,
    stages_to_clear: u8,

    // Per-episode progress tracking
    initial_p1_lives: u8,
    initial_p2_lives: u8,
    current_round: u8,
    in_boss: bool,
    stages_cleared: u8,
    stage_initial_enemies: u8,
    stage_ever_trapped_mask: u8,
    stage_best_killed: u8,
    stage_best_approach_pts: u32,
    stage_clear_pending: bool,
    initial_hurry_timer: u8,

    // Boss progress tracking (non-farmable high-water)
    boss_initial_hp: u8,
    boss_grabbed_potion: bool,
    boss_best_damage: u8,
    boss_reached_giant_bubble: bool,
    boss_defeated: bool,

    best_points: u32,
    best_milestone_points: u32,
    stall_active_ticks: u64,
    live_stage_initialized: bool,
    velocities: VelocityTracker,
}

impl BubbleBobbleAdapter {
    pub fn new(pattern: NesBubbleBobbleCoursePattern, seed: u64) -> Self {
        let two_player = pattern.start_two_player(seed);
        let start_round = pattern.start_round(seed);
        Self {
            pattern,
            two_player,
            start_round,
            max_ticks: pattern.visit_ticks(),
            stall_ticks: pattern.stall_ticks(),
            stages_to_clear: pattern.stages_to_clear(),
            initial_p1_lives: 3,
            initial_p2_lives: if two_player { 3 } else { 0 },
            current_round: start_round,
            in_boss: start_round >= NesBubbleBobbleCoursePattern::SUPER_DRUNK_ROUND,
            stages_cleared: 0,
            stage_initial_enemies: 1,
            stage_ever_trapped_mask: 0,
            stage_best_killed: 0,
            stage_best_approach_pts: 0,
            stage_clear_pending: false,
            initial_hurry_timer: 30,
            boss_initial_hp: SUPER_DRUNK_DEFAULT_HP,
            boss_grabbed_potion: false,
            boss_best_damage: 0,
            boss_reached_giant_bubble: false,
            boss_defeated: false,
            best_points: 0,
            best_milestone_points: 0,
            stall_active_ticks: 0,
            live_stage_initialized: false,
            velocities: VelocityTracker::default(),
        }
    }

    pub const fn pattern(&self) -> NesBubbleBobbleCoursePattern {
        self.pattern
    }

    #[inline]
    const fn requires_boss_victory(&self) -> bool {
        matches!(
            self.pattern,
            NesBubbleBobbleCoursePattern::BbSuperDrunk | NesBubbleBobbleCoursePattern::BbFullRun
        )
    }

    /// Creates a lightweight live-play adapter for `engine-client` NES scenario.
    pub fn new_live(two_player: bool) -> Self {
        Self::new(
            if two_player {
                NesBubbleBobbleCoursePattern::BbFullRun
            } else {
                NesBubbleBobbleCoursePattern::BbRound1
            },
            0,
        )
    }

    /// Resets live-play stage metadata (call on title screen / game over).
    pub fn reset_live_stage(&mut self) {
        self.live_stage_initialized = false;
        self.velocities = VelocityTracker::default();
    }

    /// Keeps stage-specific observation denominators (`stage_initial_enemies`,
    /// `initial_hurry_timer`, `boss_initial_hp`) in parity with training across
    /// round and Super Drunk transitions during live play.
    pub fn sync_live_stage_from_ram(&mut self, ram: &[u8]) {
        if ram.len() < 0x0800 || !is_ram_gameplay_active(ram) {
            return;
        }
        let ram_boss = ram[ADDR_BOSS_MODE] != 0;
        let ram_round = ram[ADDR_ROUND].max(1);
        let stage_changed = !self.live_stage_initialized
            || ram_boss != self.in_boss
            || (!ram_boss && ram_round != self.current_round);
        if stage_changed {
            let ready = if ram_boss {
                ram[ADDR_BOSS_HP] > 0
            } else {
                ram[ADDR_ENEMY_SPAWN_COUNT] > 0 || Self::count_enemy_slots(ram).0 > 0
            };
            if ready {
                self.init_stage_state_from_ram(ram);
                self.live_stage_initialized = true;
            }
        } else if !ram_boss {
            let (present, _, _, _) = Self::count_enemy_slots(ram);
            if present > self.stage_initial_enemies {
                self.stage_initial_enemies = present;
            }
        }
    }

    pub fn update_live_velocities(&mut self, ram: &[u8]) {
        self.velocities.update_from_ram(ram);
    }

    fn count_enemy_slots(ram: &[u8]) -> (u8, u8, u8, u8) {
        let mut total_present = 0_u8;
        let mut alive = 0_u8;
        let mut trapped = 0_u8;
        let mut trapped_mask = 0_u8;
        for i in 0..ENEMY_SLOTS {
            let zp = ADDR_ENEMY_BASE + i * 4;
            let etype = ram[zp] & 0x0f;
            if etype == 0 {
                continue;
            }
            total_present += 1;
            let flags = ram[zp + 2];
            if (flags & ENEMY_FLAG_DEAD) == 0 {
                alive += 1;
                if (flags & ENEMY_FLAG_TRAPPED) != 0 {
                    trapped += 1;
                    trapped_mask |= 1 << i;
                }
            }
        }
        (total_present, alive, trapped, trapped_mask)
    }

    fn init_stage_state_from_ram(&mut self, ram: &[u8]) {
        self.in_boss = ram[ADDR_BOSS_MODE] != 0;
        self.current_round = if self.in_boss {
            NesBubbleBobbleCoursePattern::SUPER_DRUNK_ROUND
        } else {
            ram[ADDR_ROUND].max(1)
        };
        self.stage_ever_trapped_mask = 0;
        self.stage_best_killed = 0;
        self.stage_best_approach_pts = 0;
        self.stage_clear_pending = false;
        self.initial_hurry_timer = ram[ADDR_HURRY_TIMER].max(1);
        if self.in_boss {
            self.boss_initial_hp = ram[ADDR_BOSS_HP].max(1);
            self.boss_grabbed_potion = ((ram[ADDR_P1_BASE + PLAYER_OFF_POWERUPS]
                | ram[ADDR_P2_BASE + PLAYER_OFF_POWERUPS])
                & POWERUP_LIGHTNING)
                != 0;
            self.boss_best_damage = 0;
            self.boss_reached_giant_bubble = false;
            self.boss_defeated = ram[ADDR_BOSS_VICTORY] != 0;
            self.stage_initial_enemies = 1;
        } else {
            let (present, alive, _, _) = Self::count_enemy_slots(ram);
            let spawned = ram[ADDR_ENEMY_SPAWN_COUNT];
            self.stage_initial_enemies = spawned.max(present).max(alive).max(1);
        }
    }

    fn compute_approach_pts(&self, ram: &[u8]) -> u32 {
        // Small 0..50 pt (5% of stage) shaping gradient before first trap/kill/potion
        // so Generation 0 rewards approaching enemies (or Lightning Potion on Super Drunk)
        // instead of standing in a corner.
        let mut best_dist = f32::INFINITY;
        let seats = if self.two_player { 2 } else { 1 };
        for seat in 0..seats {
            if !is_player_present(ram, seat) {
                continue;
            }
            let oam = player_oam_base(seat);
            let pos = screen_to_world_center(ram[oam + 3], ram[oam]);
            let goal = compute_dynamic_goal(ram, seat);
            let d = (goal.world_pos - pos).length();
            if d < best_dist {
                best_dist = d;
            }
        }
        if !best_dist.is_finite() {
            return 0;
        }
        let closeness = (1.0 - (best_dist / 240.0).clamp(0.0, 1.0)).clamp(0.0, 1.0);
        (closeness * 50.0).round() as u32
    }

    /// Encodes a Bubble Bobble observation centered on `seat` (`0` = P1 Bub, `1` = P2 Bob)
    /// from a CPU RAM buffer using this adapter's current episode metadata.
    pub fn encode_ram_into(
        &self,
        ram: &[u8],
        seat: usize,
        tick: u64,
        prev_controls: BubbleBobbleControls,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let remaining_s = (self.max_ticks.saturating_sub(tick) as f32 / 60.0).max(0.0);
        Self::encode_seat_ram_into(
            ram,
            seat,
            prev_controls,
            remaining_s,
            self.stage_initial_enemies,
            self.initial_hurry_timer,
            self.boss_initial_hp,
            Some(&self.velocities),
            out,
        )
    }

    /// Encodes a Bubble Bobble observation centered on `seat` (`0` = P1 Bub, `1` = P2 Bob)
    /// directly from CPU RAM without needing a mutable `NesMachine`.
    fn encode_seat_ram_into(
        ram: &[u8],
        seat: usize,
        prev_controls: BubbleBobbleControls,
        remaining_seconds: f32,
        initial_enemies: u8,
        initial_hurry_timer: u8,
        boss_initial_hp: u8,
        velocities: Option<&VelocityTracker>,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        if ram.len() < 0x0800 {
            return Err("Bubble Bobble RAM buffer too small");
        }
        let seat = seat.min(1);
        let other_seat = 1 - seat;
        let p_base = player_ram_base(seat);
        let p_oam = player_oam_base(seat);
        let o_oam = player_oam_base(other_seat);

        // 1. Build 24×32 solid tile bitmask grid directly from $0500..$07FF.
        let mut solid_rows = [0_u64; MAX_TILE_GRID_ROWS];
        for r_grid in 0..BB_GRID_ROWS {
            let r_nes = BB_GRID_ROWS - 1 - r_grid;
            let row_start = ADDR_TILE_MAP + r_nes * BB_GRID_COLS;
            let mut mask = 0_u64;
            for c in 0..BB_GRID_COLS {
                if is_tile_solid(ram[row_start + c]) {
                    mask |= 1_u64 << c;
                }
            }
            solid_rows[r_grid] = mask;
        }
        let grid = TileGrid {
            origin_x: 0.0,
            origin_y: BB_SCREEN_H - (BB_MAP_TOP_Y + (BB_GRID_ROWS as f32) * BB_TILE_PX),
            tile_size: BB_TILE_PX,
            cols: BB_GRID_COLS,
            rows: BB_GRID_ROWS,
            solid_rows,
        };

        // 2. Observing dragon kinematics and body state.
        let origin = if is_player_present(ram, seat) {
            screen_to_world_center(ram[p_oam + 3], ram[p_oam])
        } else {
            Vec2::new(128.0, 48.0)
        };
        let velocity = velocities.map_or(Vec2::ZERO, |v| v.player_vel[seat]);
        let vstate = ram[p_base + PLAYER_OFF_VSTATE];
        let grounded = vstate == 0;
        let facing_x = if (ram[p_oam + 2] & 0x40) != 0 {
            1.0
        } else {
            -1.0
        };
        let powerups = ram[p_base + PLAYER_OFF_POWERUPS];
        let bubble_cd = ram[p_base + PLAYER_OFF_BUBBLE_CD];
        let on_bubble = ram[p_base + PLAYER_OFF_ON_BUBBLE] != 0;
        let invuln = ram[p_base + PLAYER_OFF_INVULN];

        // Local tile airflow under player center matching ROM $D0BE..$D11D.
        let local_tile = rom_tile_at(
            ram,
            ram[p_oam + 3].wrapping_add(8),
            ram[p_oam].wrapping_add(8),
        );
        let (airflow_x, airflow_y) = tile_airflow_dir(local_tile);

        // 3. Gather polar objects (hazards, trapped enemies, floating bubbles, pickups).
        let mut objects: Vec<NesObject> = Vec::with_capacity(32);
        let boss_mode = ram[ADDR_BOSS_MODE] != 0;

        let mut trapped_count = 0_u8;
        let mut alive_count = 0_u8;

        if boss_mode {
            // Super Drunk boss body
            if ram[OAM_BOSS_CENTER] != OAM_OFFSCREEN_Y && ram[ADDR_BOSS_VICTORY] == 0 {
                let bpos = screen_to_world_center(ram[OAM_BOSS_CENTER + 3], ram[OAM_BOSS_CENTER]);
                let bvel = velocities.map_or(Vec2::ZERO, |v| v.boss_vel);
                let in_giant_bubble = is_boss_in_giant_bubble(ram);
                objects.push(NesObject {
                    kind: if in_giant_bubble {
                        ObjectKind::ClockExit
                    } else {
                        ObjectKind::Sun
                    },
                    position: bpos,
                    velocity: bvel,
                    radius: 24.0,
                    hazard_radius: if in_giant_bubble { 0.0 } else { 22.0 },
                    hazard_enabled: !in_giant_bubble,
                    active_frame: true,
                });
            }
            // Super Drunk thrown bottles
            let mask = ram[ADDR_BOSS_BOTTLES];
            for k in 0..BOSS_BOTTLE_SLOTS {
                let oam = OAM_BARON_A + k * 8;
                if (mask & (1 << k)) != 0 && ram[oam] != OAM_OFFSCREEN_Y {
                    objects.push(NesObject {
                        kind: ObjectKind::Sun,
                        position: screen_to_world_center(ram[oam + 3], ram[oam]),
                        velocity: velocities.map_or(Vec2::ZERO, |v| v.proj_vel[k]),
                        radius: 8.0,
                        hazard_radius: 10.0,
                        hazard_enabled: true,
                        active_frame: true,
                    });
                }
            }
            // Lightning Potions on upper ledges
            if ram[ADDR_BOSS_POTION_L] != 0 {
                objects.push(NesObject {
                    kind: ObjectKind::Planet,
                    position: Vec2::new(
                        BOSS_POTION_L_POS.0 + 8.0,
                        BB_SCREEN_H - (BOSS_POTION_L_POS.1 + 8.0),
                    ),
                    velocity: Vec2::ZERO,
                    radius: 8.0,
                    hazard_radius: 0.0,
                    hazard_enabled: false,
                    active_frame: true,
                });
            }
            if ram[ADDR_BOSS_POTION_R] != 0 {
                objects.push(NesObject {
                    kind: ObjectKind::Planet,
                    position: Vec2::new(
                        BOSS_POTION_R_POS.0 + 8.0,
                        BB_SCREEN_H - (BOSS_POTION_R_POS.1 + 8.0),
                    ),
                    velocity: Vec2::ZERO,
                    radius: 8.0,
                    hazard_radius: 0.0,
                    hazard_enabled: false,
                    active_frame: true,
                });
            }
        } else {
            // Normal stage enemies (trapped -> ClockExit gold cross; free -> Hazard)
            for i in 0..ENEMY_SLOTS {
                let zp = ADDR_ENEMY_BASE + i * 4;
                let etype = ram[zp] & 0x0f;
                if etype == 0 {
                    continue;
                }
                let flags = ram[zp + 2];
                if (flags & ENEMY_FLAG_DEAD) != 0 {
                    continue;
                }
                alive_count += 1;
                let is_trapped = (flags & ENEMY_FLAG_TRAPPED) != 0;
                if is_trapped {
                    trapped_count += 1;
                }
                let oam = OAM_ENEMY_BASE + i * 8;
                let sy = ram[oam];
                if sy == OAM_OFFSCREEN_Y {
                    continue;
                }
                let pos = screen_to_world_center(ram[oam + 3], sy);
                let vel = velocities.map_or(Vec2::ZERO, |v| v.enemy_vel[i]);
                objects.push(NesObject {
                    kind: if is_trapped {
                        ObjectKind::ClockExit
                    } else {
                        ObjectKind::Sun
                    },
                    position: pos,
                    velocity: vel,
                    radius: 8.0,
                    hazard_radius: if is_trapped { 0.0 } else { 10.0 },
                    hazard_enabled: !is_trapped,
                    active_frame: true,
                });
            }
            // Baron von Blubba (Skel-Monsta) or stage/special collectible items
            if ram[ADDR_BARON_OR_BONUS] >= 4 {
                for (b, oam) in [OAM_BARON_A, OAM_BARON_B].into_iter().enumerate() {
                    if ram[oam] != OAM_OFFSCREEN_Y {
                        objects.push(NesObject {
                            kind: ObjectKind::Sun,
                            position: screen_to_world_center(ram[oam + 3], ram[oam]),
                            velocity: velocities.map_or(Vec2::ZERO, |v| v.baron_vel[b]),
                            radius: 9.0,
                            hazard_radius: 12.0,
                            hazard_enabled: true,
                            active_frame: true,
                        });
                    }
                }
            } else {
                if ram[ADDR_BARON_OR_BONUS] == 1 && ram[OAM_BARON_A] != OAM_OFFSCREEN_Y {
                    objects.push(NesObject {
                        kind: ObjectKind::Planet,
                        position: screen_to_world_center(ram[OAM_BARON_A + 3], ram[OAM_BARON_A]),
                        velocity: Vec2::ZERO,
                        radius: 8.0,
                        hazard_radius: 0.0,
                        hazard_enabled: false,
                        active_frame: true,
                    });
                }
                if ram[ADDR_SPECIAL_ITEM] == 1 && ram[OAM_BARON_B] != OAM_OFFSCREEN_Y {
                    objects.push(NesObject {
                        kind: ObjectKind::Planet,
                        position: screen_to_world_center(ram[OAM_BARON_B + 3], ram[OAM_BARON_B]),
                        velocity: Vec2::ZERO,
                        radius: 8.0,
                        hazard_radius: 0.0,
                        hazard_enabled: false,
                        active_frame: true,
                    });
                }
            }
            // Enemy projectiles (Mighta boulders, Drunk bottles, Invader lasers)
            for k in 0..ENEMY_PROJ_SLOTS {
                let zp = ADDR_ENEMY_PROJ_BASE + k * 3;
                let oam = OAM_ENEMY_PROJ_BASE + k * 8;
                if ram[zp] != 0 && (ram[zp] & 0x0f) < 0x0e && ram[oam] != OAM_OFFSCREEN_Y {
                    objects.push(NesObject {
                        kind: ObjectKind::Sun,
                        position: screen_to_world_center(ram[oam + 3], ram[oam]),
                        velocity: velocities.map_or(Vec2::ZERO, |v| v.proj_vel[k]),
                        radius: 6.0,
                        hazard_radius: 9.0,
                        hazard_enabled: true,
                        active_frame: true,
                    });
                }
            }
        }

        // Player bubbles, elemental/EXTEND bubbles, and collectible fruits ($88..$C3).
        for i in 0..BUBBLE_SLOTS {
            let zp = ADDR_BUBBLE_BASE + i * 4;
            let state = ram[zp];
            if state == 0 || state == 4 || state == 5 {
                continue;
            }
            let oam = OAM_BUBBLE_BASE + i * 8;
            let sy = ram[oam];
            if sy == OAM_OFFSCREEN_Y {
                continue;
            }
            let pos = screen_to_world_center(ram[oam + 3], sy);
            let vel = velocities.map_or(Vec2::ZERO, |v| v.bubble_vel[i]);
            if state == 0xff {
                objects.push(NesObject {
                    kind: ObjectKind::Planet,
                    position: pos,
                    velocity: vel,
                    radius: 8.0,
                    hazard_radius: 0.0,
                    hazard_enabled: false,
                    active_frame: true,
                });
            } else {
                // Floating/blown/elemental/EXTEND bubbles: bounceable platforms & poppable chain triggers.
                objects.push(NesObject {
                    kind: ObjectKind::ClockEntrance,
                    position: pos,
                    velocity: vel,
                    radius: 8.0,
                    hazard_radius: 0.0,
                    hazard_enabled: false,
                    active_frame: true,
                });
            }
        }

        let goal = compute_dynamic_goal(ram, seat);
        let prev_telemetry = CreatureControls {
            move_milli: prev_controls.move_x_milli,
            jump: prev_controls.jump,
            run: prev_controls.bubble,
            dive: false,
        };
        let self_state = NesSelfState {
            origin,
            velocity,
            goal: goal.world_pos,
            goal_velocity: Vec2::ZERO,
            gravity: Vec2::new(0.0, -320.0),
            remaining_seconds,
            health_fraction: if ram[p_base + PLAYER_OFF_LIVES] > 0
                && (vstate & PLAYER_VSTATE_DYING) == 0
            {
                1.0
            } else {
                0.0
            },
            grounded,
            energy_fraction: (1.0 - f32::from(bubble_cd) / 25.0).clamp(0.0, 1.0),
            body_length: BUBBLE_BOBBLE_BODY_LENGTH_PX,
            sensor_range: NES_SENSOR_RANGE_PX,
            width: 16.0,
            height: 16.0,
            top_speed: if (powerups & POWERUP_SPEED_MASK) != 0 {
                120.0
            } else {
                60.0
            },
            jump_height: 44.0,
            can_run: true,
            can_dive: false,
            prev_controls: prev_telemetry,
        };

        encode_tile_grid_observation(&self_state, &grid, &objects, out)?;

        // 4. Populate the 17 Bubble Bobble extras (matching BUBBLE_BOBBLE_EXTRA_FEATURES).
        let denom_enemies = f32::from(initial_enemies.max(1));
        let (trapped_ratio, remaining_ratio) = if boss_mode {
            let max_hp = f32::from(boss_initial_hp.max(1));
            let hp_frac = (f32::from(ram[ADDR_BOSS_HP]) / max_hp).clamp(0.0, 1.0);
            let trapped_flag = if is_boss_in_giant_bubble(ram) {
                1.0
            } else {
                0.0
            };
            (trapped_flag, hp_frac)
        } else {
            (
                (f32::from(trapped_count) / denom_enemies).clamp(0.0, 1.0),
                (f32::from(alive_count) / denom_enemies).clamp(0.0, 1.0),
            )
        };
        let hurry_pressure = if boss_mode {
            0.0
        } else if ram[ADDR_BARON_OR_BONUS] >= 4 {
            1.0
        } else {
            let init_h = f32::from(initial_hurry_timer.max(1));
            (1.0 - f32::from(ram[ADDR_HURRY_TIMER]) / init_h).clamp(0.0, 1.0)
        };

        let partner_alive = is_player_present(ram, other_seat);
        let sensor_range = NES_SENSOR_RANGE_PX;
        let (partner_dx, partner_dy) = if partner_alive {
            let p_pos = screen_to_world_center(ram[o_oam + 3], ram[o_oam]);
            let delta = (p_pos - origin) / sensor_range;
            (delta.x.clamp(-1.0, 1.0), delta.y.clamp(-1.0, 1.0))
        } else {
            (0.0, 0.0)
        };

        out.bb_extras = [0.0; BUBBLE_BOBBLE_EXTRA_FEATURES.len()];
        out.bb_extras[0] = facing_x;
        out.bb_extras[1] = (f32::from(bubble_cd) / 25.0).clamp(0.0, 1.0);
        out.bb_extras[2] = if on_bubble { 1.0 } else { 0.0 };
        out.bb_extras[3] = (f32::from(invuln) / 200.0).clamp(0.0, 1.0);
        out.bb_extras[4] = if (powerups & POWERUP_SPEED_MASK) != 0 {
            1.0
        } else {
            0.0
        };
        out.bb_extras[5] = if (powerups & POWERUP_RAPID_FIRE) != 0 {
            1.0
        } else {
            0.0
        };
        out.bb_extras[6] = if (powerups & (POWERUP_LIGHTNING | POWERUP_FIRE_BREATH)) != 0 {
            1.0
        } else {
            0.0
        };
        out.bb_extras[7] = airflow_x;
        out.bb_extras[8] = airflow_y;
        out.bb_extras[9] = trapped_ratio;
        out.bb_extras[10] = remaining_ratio;
        out.bb_extras[11] = hurry_pressure;
        out.bb_extras[12] = if goal.is_pop_or_pickup { 1.0 } else { 0.0 };
        out.bb_extras[13] = if boss_mode { 1.0 } else { 0.0 };
        out.bb_extras[14] = if partner_alive { 1.0 } else { 0.0 };
        out.bb_extras[15] = partner_dx;
        out.bb_extras[16] = partner_dy;
        Ok(())
    }

    pub fn observe_seat_for_live(
        &self,
        ram: &[u8],
        seat: usize,
        prev_controls: BubbleBobbleControls,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        if ram.len() < 0x0800 {
            return Err("Bubble Bobble RAM buffer too small");
        }
        if self.live_stage_initialized {
            return self.encode_ram_into(ram, seat, 0, prev_controls, out);
        }
        let boss_mode = ram[ADDR_BOSS_MODE] != 0;
        let init_enemies = if boss_mode {
            1
        } else {
            let (present, alive, _, _) = Self::count_enemy_slots(ram);
            ram[ADDR_ENEMY_SPAWN_COUNT].max(present).max(alive).max(1)
        };
        Self::encode_seat_ram_into(
            ram,
            seat,
            prev_controls,
            30.0,
            init_enemies,
            ram[ADDR_HURRY_TIMER].max(1),
            if boss_mode {
                ram[ADDR_BOSS_HP].max(1)
            } else {
                SUPER_DRUNK_DEFAULT_HP
            },
            Some(&self.velocities),
            out,
        )
    }

    fn current_stage_points(&self) -> u32 {
        if self.in_boss {
            if self.boss_defeated {
                return BB_STAGE_POINTS;
            }
            let mut pts = 0_u32;
            if self.boss_grabbed_potion {
                pts += 100;
            } else {
                pts += self.stage_best_approach_pts;
            }
            let max_hp = u32::from(self.boss_initial_hp.max(1));
            pts += (u32::from(self.boss_best_damage) * 800) / max_hp;
            if self.boss_reached_giant_bubble {
                pts += 50;
            }
            pts.min(950)
        } else {
            if self.stage_clear_pending {
                return BB_STAGE_POINTS;
            }
            let init = u32::from(self.stage_initial_enemies.max(1));
            let trapped_ever = self.stage_ever_trapped_mask.count_ones().min(init);
            let killed = u32::from(self.stage_best_killed).min(init);
            let trapped_pts = (trapped_ever * 300) / init;
            let killed_pts = (killed * 600) / init;
            let milestone_pts = trapped_pts + killed_pts;
            if milestone_pts == 0 {
                self.stage_best_approach_pts
            } else {
                (milestone_pts + 50).min(950)
            }
        }
    }

    fn current_stage_milestone_points(&self) -> u32 {
        let pts = self.current_stage_points();
        let approach_only = if self.in_boss {
            !self.boss_grabbed_potion
        } else {
            self.stage_ever_trapped_mask == 0 && self.stage_best_killed == 0
        };
        if approach_only {
            pts.saturating_sub(self.stage_best_approach_pts)
        } else {
            pts
        }
    }

    /// Uncapped cumulative milestone points used solely for stall-timer resets so
    /// extended Crystal Ball secret rounds (`A0–B2`) continue resetting the stall
    /// clock on real combat milestones without inflating Full Run boss score.
    fn raw_milestone_points(&self) -> u32 {
        u32::from(self.stages_cleared)
            .saturating_mul(BB_STAGE_POINTS)
            .saturating_add(self.current_stage_milestone_points())
    }

    /// Scored progress points mapped onto the tier's `stages_to_clear` scale.
    /// For boss-ending tiers (`BbSuperDrunk`, `BbFullRun`), non-boss clears cap at
    /// `(stages_to_clear - 1) * BB_STAGE_POINTS` (even when taking the Round 99
    /// Crystal Ball into `A0–B2`) so Super Drunk combat always earns strictly more
    /// progress and only confirmed boss victory (`$0072 != 0`) reaches 100%.
    fn total_points(&self) -> u32 {
        let target_total = u32::from(self.stages_to_clear.max(1)) * BB_STAGE_POINTS;
        if self.requires_boss_victory() {
            if self.boss_defeated {
                return target_total;
            }
            let pre_boss_cap = u32::from(self.stages_to_clear.saturating_sub(1)) * BB_STAGE_POINTS;
            if self.in_boss {
                return pre_boss_cap
                    .saturating_add(self.current_stage_points())
                    .min(target_total.saturating_sub(50));
            }
            return u32::from(self.stages_cleared)
                .saturating_mul(BB_STAGE_POINTS)
                .saturating_add(self.current_stage_points())
                .min(pre_boss_cap);
        }
        u32::from(self.stages_cleared)
            .saturating_mul(BB_STAGE_POINTS)
            .saturating_add(self.current_stage_points())
            .min(target_total)
    }

    fn compute_progress(&self, tick: u64, outcome: Option<ClockDuckOutcome>) -> DuckProgress {
        let target_total = u32::from(self.stages_to_clear.max(1)) * BB_STAGE_POINTS;
        let total = if outcome == Some(ClockDuckOutcome::Exited) {
            target_total
        } else {
            self.best_points.max(self.total_points()).min(target_total)
        };
        let crossings = total / BB_ZONE_POINTS;
        let rem = total % BB_ZONE_POINTS;
        let crossing_cleared = rem / BB_SUB_MILESTONE_POINTS;
        let gap_reached = rem >= (BB_ZONE_POINTS / 2);
        let crossing_milli = (rem * 1_000) / BB_ZONE_POINTS;
        DuckProgress {
            tick,
            crossings,
            crossing_milli,
            cleared: total / BB_SUB_MILESTONE_POINTS,
            crossing_cleared,
            gap_reached,
            landings: u32::from(self.stages_cleared),
            outcome,
            portal_course: false,
        }
    }

    fn reset_episode_tracker_from_ram(&mut self, ram: &[u8]) {
        self.initial_p1_lives = ram[ADDR_P1_BASE + PLAYER_OFF_LIVES].max(1);
        self.initial_p2_lives = if self.two_player {
            ram[ADDR_P2_BASE + PLAYER_OFF_LIVES].max(1)
        } else {
            0
        };
        self.stages_cleared = 0;
        self.init_stage_state_from_ram(ram);
        self.best_points = 0;
        self.best_milestone_points = 0;
        self.stall_active_ticks = 0;
        self.live_stage_initialized = true;
        self.velocities.reset_from_ram(ram);
    }

    fn update_after_step_from_ram(&mut self, ram: &[u8], tick: u64) -> DuckProgress {
        self.velocities.update_from_ram(ram);

        // 1. Disallow Warp Umbrellas ($044D) and Potion enemy-skip rooms ($045F).
        if ram[ADDR_WARP_SKIP] != 0 || ram[ADDR_BONUS_ROOM] != 0 {
            return self.compute_progress(tick, Some(ClockDuckOutcome::TimedOut));
        }

        // 2. One-life rule: first death of P1 (or P2 in 2P co-op) ends visit immediately.
        let p1_lives = ram[ADDR_P1_BASE + PLAYER_OFF_LIVES];
        let p1_dying = (ram[ADDR_P1_BASE + PLAYER_OFF_VSTATE] & PLAYER_VSTATE_DYING) != 0;
        let p2_dead = self.two_player
            && (ram[ADDR_P2_BASE + PLAYER_OFF_LIVES] < self.initial_p2_lives
                || (ram[ADDR_P2_BASE + PLAYER_OFF_VSTATE] & PLAYER_VSTATE_DYING) != 0);
        if p1_lives < self.initial_p1_lives || p1_dying || p2_dead {
            return self.compute_progress(tick, Some(ClockDuckOutcome::Fell));
        }

        // 3. Detect transitions into next round (including Round 99 Crystal Ball door
        //    into A0, which transitions while gameplay is inactive) or Super Drunk boss.
        let active = is_ram_gameplay_active(ram);
        let ram_boss = ram[ADDR_BOSS_MODE] != 0;
        if ram_boss && !self.in_boss {
            self.stages_cleared = self.stages_cleared.saturating_add(1);
            self.init_stage_state_from_ram(ram);
            self.stall_active_ticks = 0;
            if !self.requires_boss_victory() && self.stages_cleared >= self.stages_to_clear {
                self.best_points = self.best_points.max(self.total_points());
                return self.compute_progress(tick, Some(ClockDuckOutcome::Exited));
            }
        } else if !ram_boss && active {
            let ram_round = ram[ADDR_ROUND].max(1);
            if ram_round != self.current_round
                && (ram[ADDR_ENEMY_SPAWN_COUNT] > 0 || Self::count_enemy_slots(ram).0 > 0)
            {
                self.stages_cleared = self.stages_cleared.saturating_add(1);
                if !self.requires_boss_victory() && self.stages_cleared >= self.stages_to_clear {
                    self.stage_clear_pending = false;
                    self.best_points = self
                        .best_points
                        .max(u32::from(self.stages_cleared).saturating_mul(BB_STAGE_POINTS));
                    return self.compute_progress(tick, Some(ClockDuckOutcome::Exited));
                }
                self.init_stage_state_from_ram(ram);
                self.stall_active_ticks = 0;
            }
        }

        // 4. Track in-stage progress milestones (non-farmable!).
        let prev_milestone = self.best_milestone_points;
        if self.in_boss {
            if ram[ADDR_BOSS_VICTORY] != 0 {
                self.boss_defeated = true;
                self.stages_cleared = self
                    .stages_cleared
                    .saturating_add(1)
                    .max(self.stages_to_clear);
                self.best_points = self.best_points.max(self.total_points());
                return self.compute_progress(tick, Some(ClockDuckOutcome::Exited));
            }
            if ((ram[ADDR_P1_BASE + PLAYER_OFF_POWERUPS] | ram[ADDR_P2_BASE + PLAYER_OFF_POWERUPS])
                & POWERUP_LIGHTNING)
                != 0
            {
                self.boss_grabbed_potion = true;
            }
            let hp = ram[ADDR_BOSS_HP];
            let damage = self.boss_initial_hp.saturating_sub(hp);
            if damage > self.boss_best_damage {
                self.boss_best_damage = damage;
            }
            // Exact giant-bubble / pop check (HP == 0 and phase 2..=4); never triggers
            // on Super Drunk's intro phase (`$006D == 0x0F`, `HP == 60`).
            if is_boss_popped_or_giant(ram) {
                self.boss_reached_giant_bubble = true;
            }
            if !self.boss_grabbed_potion {
                let ap = self.compute_approach_pts(ram);
                if ap > self.stage_best_approach_pts {
                    self.stage_best_approach_pts = ap;
                }
            }
        } else if active && !self.stage_clear_pending {
            let (present, alive, _, trapped_mask) = Self::count_enemy_slots(ram);
            if present > self.stage_initial_enemies {
                self.stage_initial_enemies = present;
            }
            self.stage_ever_trapped_mask |= trapped_mask;
            let killed = self.stage_initial_enemies.saturating_sub(alive);
            if killed > self.stage_best_killed {
                self.stage_best_killed = killed;
            }
            if self.stage_ever_trapped_mask == 0 && self.stage_best_killed == 0 {
                let ap = self.compute_approach_pts(ram);
                if ap > self.stage_best_approach_pts {
                    self.stage_best_approach_pts = ap;
                }
            }
            if alive == 0 && self.stage_initial_enemies > 0 {
                self.stage_clear_pending = true;
                self.stall_active_ticks = 0;
                if !self.requires_boss_victory()
                    && self.stages_cleared.saturating_add(1) >= self.stages_to_clear
                {
                    self.stages_cleared = self.stages_cleared.saturating_add(1);
                    self.best_points = self
                        .best_points
                        .max(u32::from(self.stages_cleared).saturating_mul(BB_STAGE_POINTS));
                    return self.compute_progress(tick, Some(ClockDuckOutcome::Exited));
                }
            }
        }

        let current_total = self.total_points();
        if current_total > self.best_points {
            self.best_points = current_total;
        }
        let milestone_now = self.raw_milestone_points();
        if milestone_now > prev_milestone {
            self.best_milestone_points = milestone_now;
            self.stall_active_ticks = 0;
        } else if active && !self.stage_clear_pending {
            self.stall_active_ticks = self.stall_active_ticks.saturating_add(1);
        }

        // 5. Stall & visit-time cutoffs.
        if self.stall_active_ticks >= self.stall_ticks || tick >= self.max_ticks {
            return self.compute_progress(tick, Some(ClockDuckOutcome::TimedOut));
        }

        self.compute_progress(tick, None)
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
    pub(crate) fn new_for_round_test(
        pattern: NesBubbleBobbleCoursePattern,
        start_round: u8,
        two_player: bool,
    ) -> Self {
        let mut adapter = Self::new(pattern, 1);
        adapter.start_round = start_round;
        adapter.two_player = two_player;
        adapter.initial_p2_lives = if two_player { 3 } else { 0 };
        adapter.current_round = start_round;
        adapter.in_boss = start_round >= NesBubbleBobbleCoursePattern::SUPER_DRUNK_ROUND;
        adapter
    }

    #[cfg(test)]
    pub(crate) fn boot_round_for_test(
        &self,
        machine: &mut NesMachine,
        _round: u8,
        _two_player: bool,
    ) -> Result<(), String> {
        self.boot_to_gameplay(machine, 1, 0)
    }
}

impl NesGameAdapter for BubbleBobbleAdapter {
    fn name(&self) -> &'static str {
        "nes_bubble_bobble"
    }

    fn body_length_px(&self) -> f32 {
        BUBBLE_BOBBLE_BODY_LENGTH_PX
    }

    fn visible_crop(&self) -> NativeVideoCrop {
        BUBBLE_BOBBLE_VISIBLE_CROP
    }

    fn max_ticks(&self) -> u64 {
        self.max_ticks
    }

    fn default_action(&self) -> CreatureAction {
        CreatureAction::BubbleBobble(BubbleBobbleControls::default())
    }

    fn supports_second_seat(&self) -> bool {
        self.two_player
    }

    fn boot_cache_key(&self, seed: u64, variant: u8) -> u64 {
        (u64::from(self.start_round) << 3)
            | (u64::from(self.two_player) << 2)
            | u64::from(bb_phase_bucket(seed, variant))
    }

    fn controls_to_buttons(&self, action: CreatureAction) -> ControllerButtons {
        match action {
            CreatureAction::BubbleBobble(c) => controls_to_nes_buttons(c),
            other => {
                let c = other.as_telemetry_controls();
                controls_to_nes_buttons(BubbleBobbleControls {
                    move_x_milli: c.move_milli,
                    jump: c.jump,
                    bubble: c.run,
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
        let mut seq = 1_u64;
        let mut step_btn = |m: &mut NesMachine, btn: ControllerButtons| -> Result<(), String> {
            let input = FrameInput::new(seq, [btn, ControllerButtons::NONE]);
            seq += 1;
            m.run_frame_with_input(input)
                .map(|_| ())
                .map_err(|e| format!("Bubble Bobble boot frame error: {e}"))
        };

        // 1. Wait through title scroll until title press-start state, then enter menu.
        // On the 5-option menu ($C985), cursor sprite OAM $0200 == $39 and $0203 == $42.
        let mut in_menu = false;
        for f in 0..500 {
            let ram = machine.bus().ram();
            if ram[OAM_P1_BASE] == 0x39 && ram[OAM_P1_BASE + 3] == 0x42 && ram[ADDR_P1_BASE] == 0 {
                in_menu = true;
                break;
            }
            // Title scroll finishes around frame 245; pulse Start periodically after that.
            let btn = if f >= 245 && (f % 8 == 0 || f % 8 == 1) {
                ControllerButtons::START
            } else {
                ControllerButtons::NONE
            };
            step_btn(machine, btn)?;
        }
        if !in_menu {
            return Err("Bubble Bobble boot timed out waiting for main menu".into());
        }

        // Release Start cleanly so menu detects fresh rising edges.
        for _ in 0..4 {
            step_btn(machine, ControllerButtons::NONE)?;
        }

        // 2. Select 1P START ($0402 == 0) or 2P START ($0402 == 1).
        let desired_cursor = u8::from(self.two_player);
        for _ in 0..16 {
            if machine.bus().ram()[ADDR_MENU_CURSOR] == desired_cursor {
                break;
            }
            step_btn(machine, ControllerButtons::SELECT)?;
            step_btn(machine, ControllerButtons::NONE)?;
            step_btn(machine, ControllerButtons::NONE)?;
        }
        if machine.bus().ram()[ADDR_MENU_CURSOR] != desired_cursor {
            return Err(format!(
                "Bubble Bobble boot failed to select menu cursor {desired_cursor}"
            ));
        }

        // Deterministic menu timing offset so Phase A (`variant=0`) and Phase B
        // (`variant=1`) enter gameplay on distinct frame-counter / PRNG phases.
        let wait_frames = BB_MENU_WAIT_FRAMES[usize::from(bb_phase_bucket(seed, variant))];
        for _ in 0..wait_frames {
            step_btn(machine, ControllerButtons::NONE)?;
        }

        // 3. Press Start to launch game. $CA2F sets $2E = 3 (and $42 = 3 in 2P)
        // and enters the 3-frame wait at $C686 before $C698 reads $0401.
        let mut game_started = false;
        for _ in 0..16 {
            step_btn(machine, ControllerButtons::START)?;
            if machine.bus().ram()[ADDR_P1_BASE + PLAYER_OFF_LIVES] > 0 {
                game_started = true;
                break;
            }
            step_btn(machine, ControllerButtons::NONE)?;
        }
        if !game_started {
            return Err("Bubble Bobble boot failed to start game from menu".into());
        }

        // 4. For non-Round-1 starts, configure the ROM's Continue Round / Super Drunk
        // target in the 3-frame post-menu window before $C698 runs.
        if self.start_round >= NesBubbleBobbleCoursePattern::SUPER_DRUNK_ROUND {
            // $C6A2: CMP #$70; BCS -> enters Bank 5 Super Drunk boss fight natively!
            machine.bus_mut().ram_mut()[ADDR_ROUND] = 0x70;
        } else if self.start_round > 1 {
            // $CB0D checks ($0402 & 2) != 0 (Continue Round flag) to cleanly skip
            // previous-round teardown, then loads map ($0401) and increments $0401.
            let ram_mut = machine.bus_mut().ram_mut();
            ram_mut[ADDR_MENU_CURSOR] |= 2;
            ram_mut[ADDR_ROUND] = self.start_round - 1;
            if self.start_round >= 100 {
                ram_mut[ADDR_CRYSTAL_BALL] = 1;
            }
        }

        // 5. Run through stage scroll / boss intro until gameplay is live.
        let expect_boss = self.start_round >= NesBubbleBobbleCoursePattern::SUPER_DRUNK_ROUND;
        for _ in 0..BOOT_MAX_FRAMES {
            step_btn(machine, ControllerButtons::NONE)?;
            let ram = machine.bus().ram();
            if is_ram_gameplay_active(ram) {
                if expect_boss {
                    if ram[ADDR_BOSS_MODE] != 0
                        && ram[ADDR_BOSS_HP] > 0
                        && ram[OAM_BOSS_CENTER] != OAM_OFFSCREEN_Y
                    {
                        return Ok(());
                    }
                } else if ram[ADDR_BOSS_MODE] == 0
                    && ram[ADDR_ROUND] == self.start_round
                    && (ram[ADDR_ENEMY_SPAWN_COUNT] > 0 || Self::count_enemy_slots(ram).0 > 0)
                {
                    return Ok(());
                }
            }
        }
        Err(format!(
            "Bubble Bobble boot timed out waiting for active gameplay on round {} (2P={})",
            self.start_round, self.two_player
        ))
    }

    fn is_gameplay_active(&self, machine: &NesMachine) -> bool {
        is_ram_gameplay_active(machine.bus().ram())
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
        if seat > 0 && !self.two_player {
            return Err("Bubble Bobble 1P episode has no second seat");
        }
        let prev = match prev_action {
            CreatureAction::BubbleBobble(c) => c,
            other => {
                let c = other.as_telemetry_controls();
                BubbleBobbleControls {
                    move_x_milli: c.move_milli,
                    jump: c.jump,
                    bubble: c.run,
                }
            }
        };
        let remaining_seconds = self.max_ticks.saturating_sub(tick) as f32 / 60.0;
        Self::encode_seat_ram_into(
            machine.bus().ram(),
            seat,
            prev,
            remaining_seconds,
            self.stage_initial_enemies,
            self.initial_hurry_timer,
            self.boss_initial_hp,
            Some(&self.velocities),
            out,
        )
    }

    fn secondary_posture(&self, machine: &NesMachine) -> bool {
        let ram = machine.bus().ram();
        if ram.len() < 0x0800 {
            return false;
        }
        let p_base = ADDR_P1_BASE;
        ram[p_base + PLAYER_OFF_ON_BUBBLE] != 0
            || (ram[p_base + PLAYER_OFF_POWERUPS] & (POWERUP_LIGHTNING | POWERUP_FIRE_BREATH)) != 0
    }

    fn tick_sample(&self, machine: &NesMachine) -> Option<CreatureTickSample> {
        let ram = machine.bus().ram();
        if !is_player_present(ram, 0) {
            return None;
        }
        let origin = screen_to_world_center(ram[OAM_P1_BASE + 3], ram[OAM_P1_BASE]);
        let goal = compute_dynamic_goal(ram, 0);
        let grounded = ram[ADDR_P1_BASE + PLAYER_OFF_VSTATE] == 0;
        Some(CreatureTickSample {
            position: origin,
            velocity: self.velocities.player_vel[0],
            goal: goal.world_pos,
            radius: 8.0,
            grounded,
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
        if !is_ram_gameplay_active(ram) || !is_player_present(ram, 0) {
            return overlay;
        }
        let goal = compute_dynamic_goal(ram, 0);
        let sx = goal.world_pos.x;
        let sy = 240.0 - goal.world_pos.y;
        let crop = self.visible_crop();
        if (crop.x as f32..=(crop.x + crop.width) as f32).contains(&sx)
            && (crop.y as f32..=(crop.y + crop.height) as f32).contains(&sy)
        {
            overlay.markers.push(ViewerGoalMarker::active(sx, sy));
        }
        overlay
    }

    fn scripted_controls(&self, machine: &NesMachine) -> CreatureAction {
        self.scripted_controls_for_seat(machine, 0)
    }

    fn scripted_controls_for_seat(&self, machine: &NesMachine, seat: usize) -> CreatureAction {
        let ram = machine.bus().ram();
        if ram.len() < 0x0800 || !is_ram_gameplay_active(ram) {
            return CreatureAction::BubbleBobble(BubbleBobbleControls::default());
        }
        let seat = if self.two_player { seat.min(1) } else { 0 };
        if !is_player_present(ram, seat) {
            return CreatureAction::BubbleBobble(BubbleBobbleControls::default());
        }
        let oam = player_oam_base(seat);
        let pos = screen_to_world_center(ram[oam + 3], ram[oam]);
        let goal = compute_dynamic_goal(ram, seat);
        let dx = goal.world_pos.x - pos.x;
        let dy = goal.world_pos.y - pos.y;
        let frame = ram[0x001f];
        let move_x_milli = if dx > 6.0 {
            1000
        } else if dx < -6.0 {
            -1000
        } else {
            0
        };
        let jump = dy > 14.0 && (frame & 0x07) < 4;
        // Tap B on alternating frames so rising-edge bubble blowing fires continuously.
        let bubble =
            !goal.is_pop_or_pickup && dx.abs() < 96.0 && dy.abs() < 24.0 && (frame & 1) == 0;
        CreatureAction::BubbleBobble(BubbleBobbleControls {
            move_x_milli,
            jump,
            bubble,
        })
    }
}
