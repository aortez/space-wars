//! New Year's Eve 10-second countdown, allied-tank demolition of the outgoing
//! year, celebratory arrival of the new year, and midnight fireworks finale.
//!
//! On December 31 at `23:59:30–49`, ordinary periodic events hold off so the
//! room clears cleanly for the finale. At `23:59:50` (or on any date via manual
//! preview), the face switches to a pulsing 10-second countdown (`10..1`) while
//! two allied Clock tanks beam down onto the floor flanks and elevate their
//! barrels. At midnight (`Jan 1 00:00:00`), the outgoing year (for example
//! `2026`) lights up across the face and both tanks team up to blow it apart in
//! mid-air with arcing shells, fireballs, and vaporizing cell shards. While the
//! tanks continue hunting down and blowing up the remaining battered fragments
//! of the old year, the new year (`2027`) glides into place in champagne gold
//! as fireworks erupt overhead. After a twin skyward salute, the tanks beam
//! back out and `2027` cross-fades cleanly back to live `00:00` time as the
//! 42-second multi-salvo fireworks finale concludes.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use engine_common::ClockFont;
use engine_core::Vec2;
use rand::{Rng, SeedableRng, rngs::StdRng};

use super::{EventPhase, FIXED_HZ};
use crate::{
    ClockReading, fonts,
    layout::{DIGIT_ORIGINS, FACE_WIDTH_UNITS, Layout},
};

/// 10-second countdown (`Warning` phase).
pub const COUNTDOWN_TICKS: u64 = 10 * FIXED_HZ as u64;
/// 42-second midnight demolition, year reveal & fireworks show (`Presenting` phase).
pub const SHOW_TICKS: u64 = 42 * FIXED_HZ as u64;
/// Total bounded duration for catalog and preview runs (52 seconds).
pub const TOTAL_TICKS: u64 = COUNTDOWN_TICKS + SHOW_TICKS;
/// Minimum reuse delay between automatic runs.
pub const REUSE_TICKS: u64 = 60 * FIXED_HZ as u64;

/// Tick into `Stage::Countdown` when the two allied tanks begin beaming down.
pub const TANKS_BEAM_DOWN_START: u64 = 240; // 4.0 s into countdown (at `6`)
/// Duration of tank transporter beam-down / beam-up.
pub const TANKS_BEAM_TICKS: u64 = 110; // ~1.8 s
/// Tick into `Stage::Show` when the new year (`2027`) begins gliding in while
/// tanks continue blowing up drifting fragments of the outgoing year (`2026`).
pub const NEW_YEAR_ARRIVE_TICK: u64 = 168; // 2.8 s
/// Duration of the new year's smooth drop-and-lock arrival.
pub const NEW_YEAR_GLIDE_TICKS: u64 = 84; // 1.4 s
/// Tick into `Stage::Show` when both tanks fire their twin skyward fireworks salute.
pub const TANKS_SALUTE_TICK: u64 = 540; // 9.0 s
/// Tick into `Stage::Show` when both tanks begin beaming back out.
pub const TANKS_BEAM_UP_START: u64 = 576; // 9.6 s
/// End of full gold year reveal (`2027`) before cross-fade back to live `00:00`.
pub const YEAR_REVEAL_TICKS: u64 = 660; // 11.0 s
/// Duration of the cross-fade from the year digits back to live `00:00`.
pub const YEAR_FADE_TICKS: u64 = 60; // 1.0 s

const DT: f32 = 1.0 / FIXED_HZ as f32;
const GRAVITY: f32 = 11.5;
const SHELL_GRAVITY: f32 = 28.0;
const MAX_ROCKETS: usize = 12;
const MAX_SPARKS: usize = 360;
const MAX_FLASHES: usize = 10;
const MAX_SHELLS: usize = 10;
const MAX_BLASTS: usize = 16;
const MAX_SHARDS: usize = 160;
const MAX_SMOKE: usize = 64;

/// Standard Clock/Scorched tank geometry at Spacewars 1:1 world scale.
pub(crate) const TANK_HULL_HALF: Vec2 = Vec2::new(1.6, 0.45);
pub(crate) const TANK_WHEEL_RADIUS: f32 = 0.65;
pub(crate) const TANK_WHEEL_OFFSET_X: f32 = 1.15;
pub(crate) const TANK_WHEEL_OFFSET_Y: f32 = -0.50;
pub(crate) const TANK_BARREL_LEN: f32 = 2.85;
pub(crate) const TANK_TURRET_Y: f32 = 0.52;

/// Whether the reading is in the 20-second New Year's Eve pre-countdown hush
/// (`Dec 31 23:59:30..=23:59:49`) when ordinary periodic events hold off.
pub(crate) fn in_pre_countdown_hush(reading: ClockReading) -> bool {
    let Some(date) = reading.date() else {
        return false;
    };
    date.month() == 12
        && date.day() == 31
        && reading.hour() == 23
        && reading.minute() == 59
        && (30..50).contains(&reading.second())
}

/// If the reading falls inside the automatic New Year trigger window, returns
/// `(celebrated_year, live_countdown)`:
/// - `Dec 31 23:59:50..=23:59:59` -> `Some((date.year() + 1, true))`
/// - `Jan 1 00:00:00..=00:05:59`  -> `Some((date.year(), false))` (catch-up)
pub(crate) fn trigger_window(reading: ClockReading) -> Option<(u16, bool)> {
    let date = reading.date()?;
    if date.month() == 12
        && date.day() == 31
        && reading.hour() == 23
        && reading.minute() == 59
        && reading.second() >= 50
    {
        return Some((date.year().saturating_add(1), true));
    }
    if date.month() == 1 && date.day() == 1 && reading.hour() == 0 && reading.minute() <= 5 {
        return Some((date.year(), false));
    }
    None
}

/// Jewel-tone color family for a firework burst.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BurstPalette {
    ChampagneGold,
    RubyCrimson,
    ElectricCyan,
    EmeraldMint,
    RoyalViolet,
    RoseGold,
}

impl BurstPalette {
    const ALL: [Self; 6] = [
        Self::ChampagneGold,
        Self::RubyCrimson,
        Self::ElectricCyan,
        Self::EmeraldMint,
        Self::RoyalViolet,
        Self::RoseGold,
    ];
}

/// Visual burst geometry archetype.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BurstKind {
    Chrysanthemum,
    DoubleRing,
    Willow,
    Palm,
    CracklePeony,
}

impl BurstKind {
    const ALL: [Self; 5] = [
        Self::Chrysanthemum,
        Self::DoubleRing,
        Self::Willow,
        Self::Palm,
        Self::CracklePeony,
    ];
}

/// One of the two allied Clock tanks teaming up to blow up the outgoing year.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AlliedTank {
    /// `0` = left teal tank, `1` = right orange tank.
    pub slot: usize,
    pub x: f32,
    pub home_x: f32,
    pub target_x: f32,
    pub wheel_angle: f32,
    /// Aiming angle in radians (`0` = right, `PI/2` = straight up, `PI` = left).
    pub barrel_angle: f32,
    pub target_barrel_angle: f32,
    /// Visual kickback on firing (`0.0..=1.0`).
    pub recoil: f32,
    /// Muzzle flash countdown in ticks.
    pub muzzle_flash: u8,
    /// Visibility alpha during beam-down / beam-up (`0.0..=1.0`).
    pub alpha: f32,
    /// Vertical beam-up lift offset in meters.
    pub lift: f32,
    /// Whether the transporter beam column is currently visible.
    pub beaming: bool,
    /// Whether the tank is currently on stage.
    pub visible: bool,
}

impl AlliedTank {
    fn new(slot: usize, x: f32) -> Self {
        let initial_aim = if slot == 0 { 1.15 } else { PI - 1.15 };
        Self {
            slot,
            x,
            home_x: x,
            target_x: x,
            wheel_angle: 0.0,
            barrel_angle: FRAC_PI_2,
            target_barrel_angle: initial_aim,
            recoil: 0.0,
            muzzle_flash: 0,
            alpha: 0.0,
            lift: 0.0,
            beaming: false,
            visible: false,
        }
    }

    pub(crate) fn center(self, floor_y: f32) -> Vec2 {
        let ground_center_y = floor_y + TANK_WHEEL_RADIUS - TANK_WHEEL_OFFSET_Y;
        Vec2::new(self.x, ground_center_y + self.lift)
    }

    pub(crate) fn turret_pivot(self, floor_y: f32) -> Vec2 {
        self.center(floor_y) + Vec2::new(0.0, TANK_TURRET_Y)
    }

    pub(crate) fn muzzle(self, floor_y: f32) -> Vec2 {
        let len = TANK_BARREL_LEN - self.recoil * 0.55;
        self.turret_pivot(floor_y) + Vec2::from_radians(self.barrel_angle) * len
    }
}

/// One cell of the outgoing year (`2026`) targeted and blown apart in mid-air.
#[derive(Clone, Copy, Debug)]
pub(crate) struct OldYearCell {
    pub slot: u8,
    pub pos: Vec2,
    pub vel: Vec2,
    pub angle: f32,
    pub spin: f32,
    pub alive: bool,
    /// Scorched heat from nearby explosions (`0.0..=1.0`).
    pub charred: f32,
}

/// Ballistic shell fired by an allied tank at an outgoing-year cell.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TankShell {
    pub slot: usize,
    pub pos: Vec2,
    pub prev: Vec2,
    pub vel: Vec2,
    pub fuse: u16,
    pub target_cell: usize,
}

/// Crisp mid-air explosion burst where a tank shell blows up old-year cells.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TankBlast {
    pub origin: Vec2,
    pub radius: f32,
    pub age: u16,
    pub life: u16,
}

/// Spinning incandescent cell fragment blowing outward and vaporizing in mid-air
/// (never dropping onto the floor as a heavy physics pile).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ExplodedShard {
    pub pos: Vec2,
    pub vel: Vec2,
    pub angle: f32,
    pub spin: f32,
    pub size: f32,
    pub age: u16,
    pub life: u16,
}

/// Rising puff of grey gunsmoke from a tank muzzle, shell trail, or impact blast.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SmokePuff {
    pub pos: Vec2,
    pub vel: Vec2,
    pub radius: f32,
    pub age: u16,
    pub life: u16,
}

/// An ascending firework rocket heading toward its apex burst point.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rocket {
    pub pos: Vec2,
    pub prev: Vec2,
    pub vel: Vec2,
    pub fuse: u16,
    pub kind: BurstKind,
    pub palette: BurstPalette,
    pub accent: BurstPalette,
}

/// One glowing firework ember, blast spark, or fountain spark.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Spark {
    pub pos: Vec2,
    pub prev: Vec2,
    pub vel: Vec2,
    pub age: u16,
    pub life: u16,
    pub drag: f32,
    pub gravity_scale: f32,
    pub palette: BurstPalette,
    pub secondary: bool,
    pub crackle: bool,
    pub size: f32,
    pub seed: u16,
}

/// Brief radial sky glow flash illuminating the cabinet wall on burst.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SkyFlash {
    pub origin: Vec2,
    pub radius: f32,
    pub age: u16,
    pub life: u16,
    pub palette: BurstPalette,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    Countdown,
    Show,
}

/// Active New Year's Eve countdown, allied-tank demolition, and fireworks event.
pub(crate) struct NewYearEvent {
    layout: Layout,
    font: ClockFont,
    rng: StdRng,
    pub stage: Stage,
    pub stage_tick: u64,
    /// Target calendar year celebrated at midnight (e.g. `2027`).
    pub target_year: u16,
    /// Outgoing calendar year blown apart by the allied tanks (e.g. `2026`).
    pub old_year: u16,
    /// True when synchronized directly to live `Dec 31 23:59:50..59` readings.
    live_sync: bool,
    /// Current countdown digit (`10..=1`) during `Stage::Countdown`.
    pub countdown_number: u8,
    /// Ticks elapsed since `countdown_number` last changed (drives pulse ring).
    pub beat_tick: u16,
    /// Two allied Clock tanks teaming up on the floor flanks.
    pub tanks: [AlliedTank; 2],
    /// Next show tick when one of the allied tanks fires at the outgoing year.
    next_tank_shot_tick: u64,
    next_shooter: usize,
    /// Whether the surviving old-year cells have broken loose into drifting chunks.
    old_year_scattered: bool,
    /// Whether the twin skyward fireworks salute has fired.
    salute_fired: bool,
    /// Individual cells of the outgoing year (`2026`) being blasted apart in mid-air.
    pub old_cells: Vec<OldYearCell>,
    pub shells: Vec<TankShell>,
    pub blasts: Vec<TankBlast>,
    pub shards: Vec<ExplodedShard>,
    pub smoke: Vec<SmokePuff>,
    /// Next show tick scheduled to fire a choreographed firework salvo.
    next_salvo_tick: u64,
    salvo_index: usize,
    pub rockets: Vec<Rocket>,
    pub sparks: Vec<Spark>,
    pub flashes: Vec<SkyFlash>,
    pub midnight_flash: f32,
}

impl NewYearEvent {
    /// Start a New Year celebration.
    ///
    /// - When `preview` is true (or on a non-NYE date), plays a full 10-second
    ///   countdown (`10..1`) followed by the 42-second demolition & fireworks show.
    /// - When triggered live on `Dec 31 23:59:50..59`, syncs the countdown to
    ///   the host clock's live seconds until `Jan 1 00:00:00`.
    /// - When triggered live on `Jan 1 00:00:00..00:05:59`, jumps straight into
    ///   the midnight demolition, year reveal, and fireworks show.
    pub(crate) fn new(
        layout: Layout,
        seed: u64,
        reading: Option<ClockReading>,
        font: ClockFont,
        preview: bool,
    ) -> Self {
        let rng = StdRng::seed_from_u64(seed ^ 0x2027_0101_f14e_0001);
        let (target_year, stage, live_sync, countdown_number) =
            if !preview && let Some((year, is_countdown)) = reading.and_then(trigger_window) {
                if is_countdown {
                    let sec = reading.map_or(50, ClockReading::second);
                    let remaining = 60u8.saturating_sub(sec).clamp(1, 10);
                    (year, Stage::Countdown, true, remaining)
                } else {
                    (year, Stage::Show, false, 0)
                }
            } else {
                let year = reading
                    .and_then(ClockReading::date)
                    .map(|d| {
                        if d.month() == 1 && d.day() == 1 {
                            d.year()
                        } else {
                            d.year().saturating_add(1)
                        }
                    })
                    .unwrap_or(2027);
                (year, Stage::Countdown, false, 10)
            };

        let half_w = (layout.bounds_max.x - layout.bounds_min.x) * 0.5;
        let max_x = (half_w - layout.frame_width - 5.5).max(8.0);
        let flank_x = (half_w * 0.52).clamp(8.0, max_x);
        let tanks = [AlliedTank::new(0, -flank_x), AlliedTank::new(1, flank_x)];

        let mut event = Self {
            layout,
            font,
            rng,
            stage,
            stage_tick: 0,
            target_year,
            old_year: target_year.saturating_sub(1),
            live_sync,
            countdown_number,
            beat_tick: 0,
            tanks,
            next_tank_shot_tick: 0,
            next_shooter: 0,
            old_year_scattered: false,
            salute_fired: false,
            old_cells: Vec::new(),
            shells: Vec::with_capacity(MAX_SHELLS),
            blasts: Vec::with_capacity(MAX_BLASTS),
            shards: Vec::with_capacity(MAX_SHARDS),
            smoke: Vec::with_capacity(MAX_SMOKE),
            next_salvo_tick: 0,
            salvo_index: 0,
            rockets: Vec::with_capacity(MAX_ROCKETS),
            sparks: Vec::with_capacity(MAX_SPARKS),
            flashes: Vec::with_capacity(MAX_FLASHES),
            midnight_flash: 0.0,
        };
        if event.stage == Stage::Show {
            event.begin_midnight_show();
        }
        event
    }

    pub(crate) fn phase(&self) -> EventPhase {
        match self.stage {
            Stage::Countdown => EventPhase::Warning,
            Stage::Show => EventPhase::Presenting,
        }
    }

    pub(crate) fn phase_tick(&self) -> u64 {
        self.stage_tick
    }

    /// True while this event draws its own custom face (countdown digits, the
    /// outgoing year being blown apart, or the celebratory new year reveal).
    pub(crate) fn owns_face(&self) -> bool {
        self.stage == Stage::Countdown || self.stage_tick < YEAR_REVEAL_TICKS + YEAR_FADE_TICKS
    }

    /// Visibility blend of the incoming new year (`2027`) in champagne gold:
    /// `0.0` before `NEW_YEAR_ARRIVE_TICK`, eases smoothly to `1.0` as `2027`
    /// glides in while tanks keep destroying `2026`, holds at `1.0`, then
    /// cross-fades to `0.0` as live `00:00` returns.
    pub(crate) fn new_year_blend(&self) -> f32 {
        if self.stage != Stage::Show || self.stage_tick < NEW_YEAR_ARRIVE_TICK {
            return 0.0;
        }
        if self.stage_tick < NEW_YEAR_ARRIVE_TICK + NEW_YEAR_GLIDE_TICKS {
            let u = (self.stage_tick - NEW_YEAR_ARRIVE_TICK) as f32 / NEW_YEAR_GLIDE_TICKS as f32;
            smoothstep(u)
        } else if self.stage_tick < YEAR_REVEAL_TICKS {
            1.0
        } else if self.stage_tick < YEAR_REVEAL_TICKS + YEAR_FADE_TICKS {
            let u = (self.stage_tick - YEAR_REVEAL_TICKS) as f32 / YEAR_FADE_TICKS as f32;
            1.0 - smoothstep(u)
        } else {
            0.0
        }
    }

    /// Vertical glide-in offset (in world meters) as `2027` descends cleanly
    /// into the digit slots while `2026` fragments are being blown up.
    pub(crate) fn new_year_drop_offset(&self) -> f32 {
        if self.stage != Stage::Show || self.stage_tick < NEW_YEAR_ARRIVE_TICK {
            return self.layout.pitch * 4.5;
        }
        let elapsed = self.stage_tick - NEW_YEAR_ARRIVE_TICK;
        if elapsed >= NEW_YEAR_GLIDE_TICKS {
            return 0.0;
        }
        let u = elapsed as f32 / NEW_YEAR_GLIDE_TICKS as f32;
        let ease = 1.0 - (1.0 - u) * (1.0 - u) * (1.0 - u);
        self.layout.pitch * 4.5 * (1.0 - ease)
    }

    /// Visibility blend of the live `HH:MM` digits (`0.0` during demolition &
    /// full year reveal, ramping smoothly to `1.0` during `YEAR_FADE_TICKS`).
    pub(crate) fn live_time_blend(&self) -> f32 {
        if self.stage != Stage::Show || self.stage_tick < YEAR_REVEAL_TICKS {
            return 0.0;
        }
        if self.stage_tick < YEAR_REVEAL_TICKS + YEAR_FADE_TICKS {
            let u = (self.stage_tick - YEAR_REVEAL_TICKS) as f32 / YEAR_FADE_TICKS as f32;
            smoothstep(u)
        } else {
            1.0
        }
    }

    /// Four decimal digits of `target_year` (e.g. `2027 -> [Some(2), Some(0), Some(2), Some(7)]`).
    pub(crate) fn year_digits(&self) -> [Option<u8>; 4] {
        Self::digits_of(self.target_year)
    }

    /// Four decimal digits of `old_year` (e.g. `2026 -> [Some(2), Some(0), Some(2), Some(6)]`).
    pub(crate) fn old_year_digits(&self) -> [Option<u8>; 4] {
        Self::digits_of(self.old_year)
    }

    fn digits_of(year: u16) -> [Option<u8>; 4] {
        let y = year % 10_000;
        [
            Some(((y / 1000) % 10) as u8),
            Some(((y / 100) % 10) as u8),
            Some(((y / 10) % 10) as u8),
            Some((y % 10) as u8),
        ]
    }

    /// Number of outgoing-year cells still intact in the air.
    pub(crate) fn old_cells_alive(&self) -> usize {
        self.old_cells.iter().filter(|c| c.alive).count()
    }

    /// Keep live NYE countdown aligned with host-supplied clock readings.
    pub(crate) fn sync_reading(&mut self, reading: ClockReading) {
        if !self.live_sync || self.stage != Stage::Countdown {
            return;
        }
        if let Some((year, is_countdown)) = trigger_window(reading) {
            if !is_countdown {
                self.target_year = year;
                self.old_year = year.saturating_sub(1);
                self.begin_midnight_show();
            } else {
                let remaining = 60u8.saturating_sub(reading.second()).clamp(1, 10);
                if remaining != self.countdown_number {
                    self.countdown_number = remaining;
                    self.beat_tick = 0;
                }
            }
        }
    }

    /// Advance one 60 Hz tick. Returns `true` when the celebration finishes.
    pub(crate) fn step(&mut self) -> bool {
        self.midnight_flash = (self.midnight_flash - 0.032).max(0.0);
        self.step_particles();

        match self.stage {
            Stage::Countdown => {
                self.stage_tick += 1;
                self.beat_tick = self.beat_tick.saturating_add(1);
                self.step_countdown_tanks();
                if !self.live_sync {
                    let secs_elapsed = (self.stage_tick / u64::from(FIXED_HZ)) as u8;
                    if secs_elapsed >= 10 {
                        self.begin_midnight_show();
                        return false;
                    }
                    let next_num = 10 - secs_elapsed;
                    if next_num != self.countdown_number {
                        self.countdown_number = next_num;
                        self.beat_tick = 0;
                    }
                } else if self.stage_tick >= COUNTDOWN_TICKS + u64::from(FIXED_HZ) * 2 {
                    // Safety bound if host stops sending readings mid-countdown.
                    self.begin_midnight_show();
                    return false;
                }

                // Anticipatory golden spark fountains along the floor during 3..1.
                if self.countdown_number <= 3 && self.stage_tick.is_multiple_of(3) {
                    self.emit_floor_fountains();
                }
                false
            }
            Stage::Show => {
                self.step_show_tanks_and_old_year();
                if self.stage_tick >= self.next_salvo_tick && self.stage_tick < SHOW_TICKS - 240 {
                    self.fire_scheduled_salvo();
                }
                self.stage_tick += 1;
                self.stage_tick >= SHOW_TICKS
            }
        }
    }

    fn step_countdown_tanks(&mut self) {
        let t = self.stage_tick;
        if t < TANKS_BEAM_DOWN_START {
            return;
        }
        let beam_elapsed = t - TANKS_BEAM_DOWN_START;
        let inward_shift = ((self.layout.bounds_max.x - self.layout.bounds_min.x) * 0.04).min(5.0);
        for tank in &mut self.tanks {
            tank.visible = true;
            if beam_elapsed < TANKS_BEAM_TICKS {
                let u = beam_elapsed as f32 / TANKS_BEAM_TICKS as f32;
                tank.beaming = true;
                tank.alpha = (0.12 + 0.88 * smoothstep(u)).clamp(0.12, 1.0);
                tank.lift = (1.0 - smoothstep(u)) * 5.0;
                tank.barrel_angle = FRAC_PI_2;
            } else {
                tank.beaming = false;
                tank.alpha = 1.0;
                tank.lift = 0.0;
                let settle_u = ((beam_elapsed - TANKS_BEAM_TICKS) as f32 / 120.0).clamp(0.0, 1.0);
                let dir = if tank.slot == 0 { 1.0 } else { -1.0 };
                let goal_x = tank.home_x + dir * inward_shift * smoothstep(settle_u);
                let dx = goal_x - tank.x;
                tank.x = goal_x;
                tank.wheel_angle -= dx / TANK_WHEEL_RADIUS;
                // Aim barrels up toward the incoming midnight targets.
                let aim = if tank.slot == 0 { 1.08 } else { PI - 1.08 };
                tank.barrel_angle += (aim - tank.barrel_angle) * 0.08;
            }
        }
    }

    fn populate_old_year_cells(&mut self) {
        self.old_cells.clear();
        let digits = self.old_year_digits();
        for (slot, &origin_x) in DIGIT_ORIGINS.iter().enumerate() {
            let mask = fonts::glyph(self.font, digits[slot]);
            for cell in mask.cells() {
                let center = Vec2::new(
                    self.layout.face_origin.x
                        + (origin_x + f32::from(cell.x) + 0.5) * self.layout.pitch,
                    self.layout.face_origin.y + (f32::from(cell.y) + 0.5) * self.layout.pitch,
                );
                self.old_cells.push(OldYearCell {
                    slot: slot as u8,
                    pos: center,
                    vel: Vec2::ZERO,
                    angle: 0.0,
                    spin: 0.0,
                    alive: true,
                    charred: 0.0,
                });
            }
        }
    }

    fn begin_midnight_show(&mut self) {
        self.stage = Stage::Show;
        self.stage_tick = 0;
        self.countdown_number = 0;
        self.beat_tick = 0;
        self.midnight_flash = 0.85;
        self.salvo_index = 0;
        self.old_year_scattered = false;
        self.salute_fired = false;
        self.next_tank_shot_tick = 8;
        self.next_shooter = 0;
        // Firework salvos begin right as `2027` locks into position while the
        // allied tanks finish blowing up the remaining `2026` fragments.
        self.next_salvo_tick = NEW_YEAR_ARRIVE_TICK + NEW_YEAR_GLIDE_TICKS - 10;

        // Ensure both allied tanks are positioned and ready (handles direct
        // Jan 1 catch-up starts that skipped the countdown).
        let inward_shift = ((self.layout.bounds_max.x - self.layout.bounds_min.x) * 0.04).min(5.0);
        for tank in &mut self.tanks {
            tank.visible = true;
            tank.beaming = false;
            tank.alpha = 1.0;
            tank.lift = 0.0;
            let dir = if tank.slot == 0 { 1.0 } else { -1.0 };
            tank.x = tank.home_x + dir * inward_shift;
            tank.target_x = tank.x;
            tank.barrel_angle = if tank.slot == 0 { 1.08 } else { PI - 1.08 };
            tank.target_barrel_angle = tank.barrel_angle;
        }

        self.populate_old_year_cells();
        self.push_flash(
            Vec2::new(0.0, self.layout.face_origin.y + self.layout.pitch * 4.5),
            self.layout.pitch * 11.0,
            34,
            BurstPalette::ChampagneGold,
        );
    }

    fn scatter_remaining_old_year(&mut self) {
        let face_center = Vec2::new(
            self.layout.face_origin.x + FACE_WIDTH_UNITS * 0.5 * self.layout.pitch,
            self.layout.face_origin.y + 4.5 * self.layout.pitch,
        );
        for cell in &mut self.old_cells {
            if !cell.alive {
                continue;
            }
            let away = cell.pos - face_center;
            let dir = if away.length() > 0.1 {
                away.normalized()
            } else {
                Vec2::new(if cell.slot < 2 { -1.0 } else { 1.0 }, 0.45).normalized()
            };
            let speed = self.rng.random_range(3.2..=6.2);
            cell.vel = Vec2::new(
                dir.x * speed + self.rng.random_range(-1.4..=1.4),
                dir.y * speed * 0.65 + self.rng.random_range(0.6..=2.2),
            );
            cell.spin = self.rng.random_range(-1.6..=1.6);
            cell.charred = (cell.charred + 0.25).min(1.0);
        }
    }

    fn step_show_tanks_and_old_year(&mut self) {
        let t = self.stage_tick;

        // 1. At `NEW_YEAR_ARRIVE_TICK`, break remaining `2026` cells loose into
        //    gently drifting battered fragments so `2027` glides cleanly into
        //    the digit slots while the tanks keep blasting the drifting `2026`.
        if t == NEW_YEAR_ARRIVE_TICK && !self.old_year_scattered {
            self.old_year_scattered = true;
            self.scatter_remaining_old_year();
        }
        // Celebratory midnight flash + opening firework triple-fan right as
        // `2027` locks into position.
        if t == NEW_YEAR_ARRIVE_TICK + NEW_YEAR_GLIDE_TICKS - 12 {
            self.midnight_flash = 0.95;
            self.launch_fan(&[
                (-0.34, BurstKind::Chrysanthemum, BurstPalette::ChampagneGold),
                (0.0, BurstKind::DoubleRing, BurstPalette::RubyCrimson),
                (0.34, BurstKind::Willow, BurstPalette::ElectricCyan),
            ]);
            self.push_flash(
                Vec2::new(0.0, self.layout.face_origin.y + self.layout.pitch * 4.5),
                self.layout.pitch * 12.0,
                40,
                BurstPalette::ChampagneGold,
            );
        }

        // 2. Drift any loose battered `2026` cells gently inside the room walls.
        let min_x = self.layout.bounds_min.x + self.layout.frame_width + self.layout.pitch;
        let max_x = self.layout.bounds_max.x - self.layout.frame_width - self.layout.pitch;
        let min_y = self.layout.floor_y + 9.5;
        let max_y = self.layout.canopy_y - self.layout.pitch;
        for cell in &mut self.old_cells {
            if !cell.alive {
                continue;
            }
            if self.old_year_scattered {
                cell.pos += cell.vel * DT;
                cell.vel *= 0.992;
                cell.angle += cell.spin * DT;
                if cell.pos.x < min_x {
                    cell.pos.x = min_x;
                    cell.vel.x = cell.vel.x.abs() * 0.7;
                } else if cell.pos.x > max_x {
                    cell.pos.x = max_x;
                    cell.vel.x = -cell.vel.x.abs() * 0.7;
                }
                if cell.pos.y < min_y {
                    cell.pos.y = min_y;
                    cell.vel.y = cell.vel.y.abs() * 0.7;
                } else if cell.pos.y > max_y {
                    cell.pos.y = max_y;
                    cell.vel.y = -cell.vel.y.abs() * 0.7;
                }
            }
        }

        // 3. Coordinated allied tank barrage blowing up `2026`!
        if t < TANKS_SALUTE_TICK - 14 && t >= self.next_tank_shot_tick {
            if self.old_cells_alive() > 0 {
                let shooter = self.next_shooter;
                self.next_shooter = 1 - self.next_shooter;
                self.fire_tank_at_old_year(shooter);
                // Fast opening salvo, brisk clean-up barrage while `2027` arrives.
                let cadence = if t < NEW_YEAR_ARRIVE_TICK {
                    self.rng.random_range(11..=15)
                } else {
                    self.rng.random_range(12..=17)
                };
                self.next_tank_shot_tick = t + cadence;
            } else {
                self.next_tank_shot_tick = TANKS_SALUTE_TICK;
            }
        }

        // Guarantee any final straggler old-year cells detonate cleanly before salute.
        if t == TANKS_SALUTE_TICK - 16 {
            let stragglers: Vec<usize> = self
                .old_cells
                .iter()
                .enumerate()
                .filter_map(|(i, c)| c.alive.then_some(i))
                .collect();
            for idx in stragglers {
                if self.old_cells[idx].alive {
                    let origin = self.old_cells[idx].pos;
                    self.detonate_shell_at(origin, idx);
                }
            }
        }

        // 4. Twin skyward victory salute once `2026` is gone!
        if t == TANKS_SALUTE_TICK && !self.salute_fired {
            self.salute_fired = true;
            for slot in 0..2 {
                let aim = if slot == 0 { 1.32 } else { PI - 1.32 };
                self.tanks[slot].barrel_angle = aim;
                self.tanks[slot].target_barrel_angle = aim;
                self.tanks[slot].recoil = 1.0;
                self.tanks[slot].muzzle_flash = 6;
                let muzzle = self.tanks[slot].muzzle(self.layout.floor_y);
                self.push_smoke(muzzle, Vec2::new(0.0, 2.5), 0.7, 36);
            }
            self.launch_fan(&[
                (-0.24, BurstKind::Willow, BurstPalette::ChampagneGold),
                (0.24, BurstKind::DoubleRing, BurstPalette::RoseGold),
            ]);
        }

        // 5. Update tank patrol motion, recoil decay, barrel smoothing, and beam-up.
        for tank in &mut self.tanks {
            tank.recoil = (tank.recoil - 0.10).max(0.0);
            tank.muzzle_flash = tank.muzzle_flash.saturating_sub(1);

            if t >= TANKS_BEAM_UP_START {
                let up_elapsed = t - TANKS_BEAM_UP_START + 1;
                if up_elapsed < TANKS_BEAM_TICKS {
                    let u = up_elapsed as f32 / TANKS_BEAM_TICKS as f32;
                    tank.beaming = true;
                    tank.alpha = (1.0 - smoothstep(u)).clamp(0.0, 1.0);
                    tank.lift = smoothstep(u) * 8.0;
                    tank.barrel_angle += (FRAC_PI_2 - tank.barrel_angle) * 0.12;
                } else {
                    tank.visible = false;
                    tank.beaming = false;
                    tank.alpha = 0.0;
                }
            } else {
                // Gentle patrol along the floor flank while firing.
                let dx = (tank.target_x - tank.x).clamp(-0.14, 0.14);
                tank.x += dx;
                tank.wheel_angle -= dx / TANK_WHEEL_RADIUS;
                let aim_goal = if t >= TANKS_SALUTE_TICK - 14 {
                    if tank.slot == 0 { 1.32 } else { PI - 1.32 }
                } else {
                    tank.target_barrel_angle
                };
                tank.barrel_angle += (aim_goal - tank.barrel_angle) * 0.22;
            }
        }
    }

    fn choose_target_cell(&mut self, shooter: usize) -> Option<usize> {
        // Left tank favors left digits (`0, 1`), right tank favors right digits (`2, 3`),
        // then both team up on whichever side still has surviving cells!
        let preferred: Vec<usize> = self
            .old_cells
            .iter()
            .enumerate()
            .filter_map(|(i, c)| {
                let on_side = if shooter == 0 {
                    c.slot < 2
                } else {
                    c.slot >= 2
                };
                (c.alive && on_side).then_some(i)
            })
            .collect();
        let pool = if !preferred.is_empty() {
            preferred
        } else {
            self.old_cells
                .iter()
                .enumerate()
                .filter_map(|(i, c)| c.alive.then_some(i))
                .collect()
        };
        if pool.is_empty() {
            return None;
        }
        Some(pool[self.rng.random_range(0..pool.len())])
    }

    fn fire_tank_at_old_year(&mut self, shooter: usize) {
        if self.shells.len() >= MAX_SHELLS {
            return;
        }
        let Some(target_idx) = self.choose_target_cell(shooter) else {
            return;
        };
        let cell = self.old_cells[target_idx];
        let floor_y = self.layout.floor_y;
        let pivot = self.tanks[shooter].turret_pivot(floor_y);
        let dist = (cell.pos - pivot).length();
        let flight_secs = (dist / 64.0).clamp(0.30, 0.56);
        let fuse = (flight_secs * FIXED_HZ as f32).round().max(12.0) as u16;
        let predicted = cell.pos + cell.vel * flight_secs;

        let approx_aim = libm::atan2f(predicted.y - pivot.y, predicted.x - pivot.x);
        self.tanks[shooter].target_barrel_angle = approx_aim;
        self.tanks[shooter].barrel_angle = approx_aim;
        let muzzle = self.tanks[shooter].muzzle(floor_y);

        let vx = (predicted.x - muzzle.x) / flight_secs;
        let vy = (predicted.y - muzzle.y + 0.5 * SHELL_GRAVITY * flight_secs * flight_secs)
            / flight_secs;
        let launch_angle = libm::atan2f(vy, vx);
        self.tanks[shooter].target_barrel_angle = launch_angle;
        self.tanks[shooter].barrel_angle = launch_angle;
        self.tanks[shooter].recoil = 1.0;
        self.tanks[shooter].muzzle_flash = 4;

        // Pick a fresh nearby patrol spot along the flank so both tanks feel alive.
        let half_w = (self.layout.bounds_max.x - self.layout.bounds_min.x) * 0.5;
        let max_x = (half_w - self.layout.frame_width - 5.5).max(8.0);
        let jitter = self.rng.random_range(-6.0..=6.0);
        let base = self.tanks[shooter].home_x;
        self.tanks[shooter].target_x = if shooter == 0 {
            (base + jitter).clamp(-max_x, -6.5)
        } else {
            (base + jitter).clamp(6.5, max_x)
        };

        self.shells.push(TankShell {
            slot: shooter,
            pos: muzzle,
            prev: muzzle,
            vel: Vec2::new(vx, vy),
            fuse,
            target_cell: target_idx,
        });
        self.push_smoke(
            muzzle,
            Vec2::new(
                libm::cosf(launch_angle) * 2.2,
                libm::sinf(launch_angle) * 2.2 + 1.2,
            ),
            0.55,
            26,
        );
    }

    fn detonate_shell_at(&mut self, origin: Vec2, primary_idx: usize) {
        if self.blasts.len() >= MAX_BLASTS {
            self.blasts.remove(0);
        }
        self.blasts.push(TankBlast {
            origin,
            radius: self.layout.pitch * 1.45,
            age: 0,
            life: 28,
        });
        self.push_flash(
            origin,
            self.layout.pitch * 3.8,
            22,
            BurstPalette::ChampagneGold,
        );

        // Blow up the target cell plus nearby cells inside blast radius (up to 4 total).
        let blast_r = self.layout.pitch * 1.55;
        let scorch_r = self.layout.pitch * 3.4;
        let mut candidates: Vec<(usize, f32)> = self
            .old_cells
            .iter()
            .enumerate()
            .filter_map(|(i, c)| {
                if !c.alive {
                    return None;
                }
                let d = (c.pos - origin).length();
                if i == primary_idx || d <= blast_r {
                    Some((i, d))
                } else {
                    None
                }
            })
            .collect();
        candidates.sort_by(|a, b| a.1.total_cmp(&b.1));
        candidates.truncate(4);

        let mut blown_positions = Vec::with_capacity(candidates.len());
        for (idx, _) in candidates {
            if self.old_cells[idx].alive {
                self.old_cells[idx].alive = false;
                blown_positions.push(self.old_cells[idx].pos);
            }
        }

        // Scorch and jolt nearby surviving old-year cells.
        for cell in &mut self.old_cells {
            if !cell.alive {
                continue;
            }
            let delta = cell.pos - origin;
            let d = delta.length();
            if d < scorch_r {
                let falloff = 1.0 - d / scorch_r;
                cell.charred = (cell.charred + 0.55 * falloff).min(1.0);
                if self.old_year_scattered && d > 0.05 {
                    cell.vel += (delta / d) * (3.5 * falloff);
                }
            }
        }

        // Turn each blown-up cell into incandescent mid-air shards (no heavy floor pile).
        for cpos in blown_positions {
            for _ in 0..3 {
                if self.shards.len() >= MAX_SHARDS {
                    self.shards.remove(0);
                }
                let a = self.rng.random_range(0.0..TAU);
                let speed = self.rng.random_range(12.0..=28.0);
                self.shards.push(ExplodedShard {
                    pos: cpos
                        + Vec2::new(
                            self.rng.random_range(-1.2..=1.2),
                            self.rng.random_range(-1.2..=1.2),
                        ),
                    vel: Vec2::new(libm::cosf(a) * speed, libm::sinf(a) * speed + 3.0),
                    angle: self.rng.random_range(0.0..TAU),
                    spin: self.rng.random_range(-11.0..=11.0),
                    size: self.layout.pitch * self.rng.random_range(0.28..=0.46),
                    age: 0,
                    life: self.rng.random_range(28..=46),
                });
            }
        }

        // Fiery blast sparks + rising smoke puffs.
        for i in 0..10u8 {
            let a = (f32::from(i) / 10.0) * TAU + self.rng.random_range(-0.25..=0.25);
            let speed = self.rng.random_range(16.0..=32.0);
            let life = self.rng.random_range(22..=38);
            let seed = self.rng.random();
            self.push_spark(Spark {
                pos: origin,
                prev: origin,
                vel: Vec2::new(libm::cosf(a) * speed, libm::sinf(a) * speed),
                age: 0,
                life,
                drag: 0.935,
                gravity_scale: 0.55,
                palette: if i % 3 == 0 {
                    BurstPalette::RubyCrimson
                } else {
                    BurstPalette::ChampagneGold
                },
                secondary: i % 2 == 0,
                crackle: false,
                size: 0.30,
                seed,
            });
        }
        for _ in 0..3 {
            let ox = self.rng.random_range(-1.8..=1.8);
            let oy = self.rng.random_range(-1.2..=1.2);
            let vx = self.rng.random_range(-1.8..=1.8);
            let vy = self.rng.random_range(2.2..=4.8);
            let radius = self.rng.random_range(0.9..=1.6);
            let life = self.rng.random_range(34..=54);
            self.push_smoke(origin + Vec2::new(ox, oy), Vec2::new(vx, vy), radius, life);
        }
    }

    fn push_smoke(&mut self, pos: Vec2, vel: Vec2, radius: f32, life: u16) {
        if self.smoke.len() >= MAX_SMOKE {
            self.smoke.remove(0);
        }
        self.smoke.push(SmokePuff {
            pos,
            vel,
            radius,
            age: 0,
            life,
        });
    }

    fn fire_scheduled_salvo(&mut self) {
        let t = self.stage_tick;
        let idx = self.salvo_index;
        self.salvo_index += 1;

        let finale_start = SHOW_TICKS - 660;
        let climax_tick = SHOW_TICKS - 300;

        if t >= climax_tick {
            // Synchronized 5-rocket grand finale climax!
            self.launch_fan(&[
                (-0.42, BurstKind::Willow, BurstPalette::ChampagneGold),
                (-0.20, BurstKind::DoubleRing, BurstPalette::RubyCrimson),
                (0.0, BurstKind::Willow, BurstPalette::ChampagneGold),
                (0.20, BurstKind::DoubleRing, BurstPalette::ElectricCyan),
                (0.42, BurstKind::Willow, BurstPalette::RoseGold),
            ]);
            self.next_salvo_tick = SHOW_TICKS;
        } else if t >= finale_start {
            // Rapid-fire crescendo pairs!
            let pair = if idx.is_multiple_of(2) {
                [-0.30_f32, 0.28]
            } else {
                [-0.14_f32, 0.36]
            };
            for frac in pair {
                let kind = BurstKind::ALL[self.rng.random_range(0..BurstKind::ALL.len())];
                let pal = BurstPalette::ALL[self.rng.random_range(0..BurstPalette::ALL.len())];
                let jitter = self.rng.random_range(-0.07..=0.07);
                self.launch_rocket(frac + jitter, kind, pal);
            }
            self.next_salvo_tick = t + self.rng.random_range(26..=36);
        } else {
            // Choreographed mid-show rhythm: alternating singles and graceful pairs.
            let count = if idx % 3 == 1 { 2 } else { 1 };
            for slot in 0..count {
                let base_frac = if count == 2 {
                    if slot == 0 {
                        self.rng.random_range(-0.40..=-0.12)
                    } else {
                        self.rng.random_range(0.12..=0.40)
                    }
                } else {
                    self.rng.random_range(-0.38..=0.38)
                };
                let kind = BurstKind::ALL[(idx + slot) % BurstKind::ALL.len()];
                let pal = BurstPalette::ALL[self.rng.random_range(0..BurstPalette::ALL.len())];
                self.launch_rocket(base_frac, kind, pal);
            }
            self.next_salvo_tick = t + self.rng.random_range(58..=95);
        }
    }

    fn launch_fan(&mut self, shots: &[(f32, BurstKind, BurstPalette)]) {
        for &(frac, kind, palette) in shots {
            self.launch_rocket(frac, kind, palette);
        }
    }

    fn launch_rocket(&mut self, x_frac: f32, kind: BurstKind, palette: BurstPalette) {
        if self.rockets.len() >= MAX_ROCKETS {
            return;
        }
        let width = self.layout.bounds_max.x - self.layout.bounds_min.x;
        let floor_y = self.layout.floor_y;
        let sky_top = self.layout.canopy_y - 4.0;
        let sky_span = (sky_top - floor_y).max(20.0);

        let target_x = (x_frac * width * 0.84).clamp(
            self.layout.bounds_min.x + 12.0,
            self.layout.bounds_max.x - 12.0,
        );
        let launch_x = (target_x + self.rng.random_range(-8.0..=8.0)).clamp(
            self.layout.bounds_min.x + 10.0,
            self.layout.bounds_max.x - 10.0,
        );
        let target_y = floor_y + sky_span * self.rng.random_range(0.58..=0.88);

        let fuse_secs = self.rng.random_range(0.68..=0.98);
        let fuse = (fuse_secs * FIXED_HZ as f32).round() as u16;
        let vx = (target_x - launch_x) / fuse_secs;
        let vy = (target_y - floor_y + 0.5 * GRAVITY * fuse_secs * fuse_secs) / fuse_secs;

        let accent_idx = (palette as usize + self.rng.random_range(1..BurstPalette::ALL.len()))
            % BurstPalette::ALL.len();
        let pos = Vec2::new(launch_x, floor_y + 0.4);
        self.rockets.push(Rocket {
            pos,
            prev: pos,
            vel: Vec2::new(vx, vy),
            fuse,
            kind,
            palette,
            accent: BurstPalette::ALL[accent_idx],
        });
    }

    fn emit_floor_fountains(&mut self) {
        let width = self.layout.bounds_max.x - self.layout.bounds_min.x;
        let floor_y = self.layout.floor_y;
        let offset = (width * 0.16).min(20.0);
        for side in [-1.0_f32, 1.0_f32] {
            for _ in 0..2 {
                let x = side * offset + self.rng.random_range(-0.6..=0.6);
                let vx = self.rng.random_range(-6.5..=6.5);
                let vy = self.rng.random_range(20.0..=34.0);
                let life = self.rng.random_range(34..=52);
                let seed = self.rng.random();
                self.push_spark(Spark {
                    pos: Vec2::new(x, floor_y + 0.5),
                    prev: Vec2::new(x, floor_y + 0.2),
                    vel: Vec2::new(vx, vy),
                    age: 0,
                    life,
                    drag: 0.968,
                    gravity_scale: 1.35,
                    palette: BurstPalette::ChampagneGold,
                    secondary: false,
                    crackle: false,
                    size: 0.32,
                    seed,
                });
            }
        }
    }

    fn step_particles(&mut self) {
        // 1. Advance allied tank shells and detonate on arrival!
        let mut hits: Vec<(Vec2, usize)> = Vec::new();
        let mut s_idx = 0;
        while s_idx < self.shells.len() {
            let shell = &mut self.shells[s_idx];
            shell.prev = shell.pos;
            shell.vel.y -= SHELL_GRAVITY * DT;
            shell.pos += shell.vel * DT;
            shell.fuse = shell.fuse.saturating_sub(1);
            let pos = shell.pos;
            let target_cell = shell.target_cell;
            let hit_target = self
                .old_cells
                .get(target_cell)
                .is_some_and(|c| c.alive && (c.pos - pos).length() <= self.layout.pitch * 0.72);
            if shell.fuse == 0 || hit_target || pos.y >= self.layout.canopy_y - 1.0 {
                self.shells.swap_remove(s_idx);
                hits.push((pos, target_cell));
            } else {
                s_idx += 1;
                if self.stage_tick.is_multiple_of(3) {
                    self.push_smoke(pos, Vec2::new(0.0, 1.4), 0.36, 18);
                }
            }
        }
        for (origin, target_cell) in hits {
            self.detonate_shell_at(origin, target_cell);
        }

        // 2. Advance tank blasts, exploded mid-air shards, and gunsmoke.
        let mut b_idx = 0;
        while b_idx < self.blasts.len() {
            self.blasts[b_idx].age = self.blasts[b_idx].age.saturating_add(1);
            if self.blasts[b_idx].age >= self.blasts[b_idx].life {
                self.blasts.swap_remove(b_idx);
            } else {
                b_idx += 1;
            }
        }
        let mut sh_idx = 0;
        while sh_idx < self.shards.len() {
            let shard = &mut self.shards[sh_idx];
            shard.vel *= 0.945;
            shard.vel.y -= GRAVITY * 0.35 * DT;
            shard.pos += shard.vel * DT;
            shard.angle += shard.spin * DT;
            shard.age = shard.age.saturating_add(1);
            if shard.age >= shard.life {
                self.shards.swap_remove(sh_idx);
            } else {
                sh_idx += 1;
            }
        }
        let mut sm_idx = 0;
        while sm_idx < self.smoke.len() {
            let puff = &mut self.smoke[sm_idx];
            puff.vel *= 0.96;
            puff.pos += puff.vel * DT;
            puff.age = puff.age.saturating_add(1);
            if puff.age >= puff.life {
                self.smoke.swap_remove(sm_idx);
            } else {
                sm_idx += 1;
            }
        }

        // 3. Advance fireworks rockets and detonate at apex.
        let mut detonated = Vec::new();
        let mut i = 0;
        while i < self.rockets.len() {
            let r = &mut self.rockets[i];
            r.prev = r.pos;
            r.vel.y -= GRAVITY * DT;
            r.pos += r.vel * DT;
            r.fuse = r.fuse.saturating_sub(1);

            let tail_pos = r.pos;
            let tail_vel = Vec2::new(
                -r.vel.x * 0.08 + self.rng.random_range(-1.2..=1.2),
                -r.vel.y * 0.08 - 1.5,
            );
            let seed: u16 = self.rng.random();
            let expired = r.fuse == 0 || r.pos.y >= self.layout.canopy_y - 2.0;
            if expired {
                detonated.push(self.rockets.swap_remove(i));
            } else {
                i += 1;
                if self.stage_tick.is_multiple_of(2) {
                    self.push_spark(Spark {
                        pos: tail_pos,
                        prev: tail_pos,
                        vel: tail_vel,
                        age: 0,
                        life: 16,
                        drag: 0.92,
                        gravity_scale: 0.5,
                        palette: BurstPalette::ChampagneGold,
                        secondary: false,
                        crackle: false,
                        size: 0.16,
                        seed,
                    });
                }
            }
        }
        for rocket in detonated {
            self.detonate(rocket);
        }

        // 4. Advance sparks with realistic drag + gravity.
        let floor_y = self.layout.floor_y;
        let mut j = 0;
        while j < self.sparks.len() {
            let s = &mut self.sparks[j];
            s.prev = s.pos;
            s.vel *= s.drag;
            s.vel.y -= GRAVITY * s.gravity_scale * DT;
            s.pos += s.vel * DT;
            s.age = s.age.saturating_add(1);
            if s.age >= s.life || s.pos.y < floor_y {
                self.sparks.swap_remove(j);
            } else {
                j += 1;
            }
        }

        // 5. Advance radial sky flashes.
        let mut k = 0;
        while k < self.flashes.len() {
            self.flashes[k].age = self.flashes[k].age.saturating_add(1);
            if self.flashes[k].age >= self.flashes[k].life {
                self.flashes.swap_remove(k);
            } else {
                k += 1;
            }
        }
    }

    fn detonate(&mut self, rocket: Rocket) {
        let origin = rocket.pos;
        let scale = (self.layout.bounds_max.y - self.layout.floor_y)
            .min(self.layout.bounds_max.x - self.layout.bounds_min.x)
            / 75.0;
        let scale = scale.clamp(0.70, 1.25);

        self.push_flash(origin, 24.0 * scale, 30, rocket.palette);

        match rocket.kind {
            BurstKind::Chrysanthemum => {
                let count = 34usize;
                for i in 0..count {
                    let a = (i as f32 / count as f32) * TAU + self.rng.random_range(-0.07..=0.07);
                    let speed = self.rng.random_range(23.0..=38.0) * scale;
                    let life = self.rng.random_range(48..=72);
                    let seed = self.rng.random();
                    self.push_spark(Spark {
                        pos: origin,
                        prev: origin,
                        vel: Vec2::new(libm::cosf(a) * speed, libm::sinf(a) * speed),
                        age: 0,
                        life,
                        drag: 0.962,
                        gravity_scale: 0.65,
                        palette: rocket.palette,
                        secondary: i % 5 == 0,
                        crackle: false,
                        size: 0.36,
                        seed,
                    });
                }
            }
            BurstKind::DoubleRing => {
                for (ring_count, speed, pal, sec) in [
                    (24usize, 34.0 * scale, rocket.palette, false),
                    (14usize, 19.5 * scale, rocket.accent, true),
                ] {
                    let phase: f32 = self.rng.random_range(0.0..TAU);
                    for i in 0..ring_count {
                        let a = phase + (i as f32 / ring_count as f32) * TAU;
                        let s = speed * self.rng.random_range(0.95..=1.05);
                        let life = self.rng.random_range(50..=66);
                        let seed = self.rng.random();
                        self.push_spark(Spark {
                            pos: origin,
                            prev: origin,
                            vel: Vec2::new(libm::cosf(a) * s, libm::sinf(a) * s),
                            age: 0,
                            life,
                            drag: 0.958,
                            gravity_scale: 0.45,
                            palette: pal,
                            secondary: sec,
                            crackle: false,
                            size: 0.38,
                            seed,
                        });
                    }
                }
            }
            BurstKind::Willow => {
                let count = 28usize;
                for i in 0..count {
                    let a = (i as f32 / count as f32) * TAU + self.rng.random_range(-0.08..=0.08);
                    let speed = self.rng.random_range(19.0..=32.0) * scale;
                    let life = self.rng.random_range(78..=108);
                    let seed = self.rng.random();
                    self.push_spark(Spark {
                        pos: origin,
                        prev: origin,
                        vel: Vec2::new(libm::cosf(a) * speed, libm::sinf(a) * speed + 3.0),
                        age: 0,
                        life,
                        drag: 0.970,
                        gravity_scale: 0.95,
                        palette: BurstPalette::ChampagneGold,
                        secondary: i % 4 == 0,
                        crackle: false,
                        size: 0.36,
                        seed,
                    });
                }
            }
            BurstKind::Palm => {
                let fronds = 9usize;
                let phase: f32 = self.rng.random_range(0.0..TAU);
                for f in 0..fronds {
                    let base_a = phase + (f as f32 / fronds as f32) * TAU;
                    for step in 0..3 {
                        let a = base_a + self.rng.random_range(-0.04..=0.04);
                        let speed = (16.0 + step as f32 * 9.5) * scale;
                        let life = self.rng.random_range(56..=78);
                        let seed = self.rng.random();
                        self.push_spark(Spark {
                            pos: origin,
                            prev: origin,
                            vel: Vec2::new(libm::cosf(a) * speed, libm::sinf(a) * speed + 2.5),
                            age: 0,
                            life,
                            drag: 0.960,
                            gravity_scale: 0.85,
                            palette: if step == 2 {
                                rocket.accent
                            } else {
                                rocket.palette
                            },
                            secondary: step == 2,
                            crackle: false,
                            size: 0.42 - step as f32 * 0.05,
                            seed,
                        });
                    }
                }
            }
            BurstKind::CracklePeony => {
                let count = 30usize;
                for i in 0..count {
                    let a = self.rng.random_range(0.0..TAU);
                    let speed = self.rng.random_range(12.0..=34.0) * scale;
                    let life = self.rng.random_range(44..=66);
                    let seed = self.rng.random();
                    self.push_spark(Spark {
                        pos: origin,
                        prev: origin,
                        vel: Vec2::new(libm::cosf(a) * speed, libm::sinf(a) * speed),
                        age: 0,
                        life,
                        drag: 0.954,
                        gravity_scale: 0.55,
                        palette: if i % 3 == 0 {
                            rocket.accent
                        } else {
                            rocket.palette
                        },
                        secondary: i % 4 == 0,
                        crackle: true,
                        size: 0.34,
                        seed,
                    });
                }
            }
        }
    }

    fn push_spark(&mut self, spark: Spark) {
        if self.sparks.len() >= MAX_SPARKS {
            self.sparks.remove(0);
        }
        self.sparks.push(spark);
    }

    fn push_flash(&mut self, origin: Vec2, radius: f32, life: u16, palette: BurstPalette) {
        if self.flashes.len() >= MAX_FLASHES {
            self.flashes.remove(0);
        }
        self.flashes.push(SkyFlash {
            origin,
            radius,
            age: 0,
            life,
            palette,
        });
    }
}

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use engine_common::{
        ClockEventKind, ClockEventProfile, ClockEvents, ClockThemeChoice, Scenario,
    };

    use super::*;
    use crate::{ClockAction, ClockConfig, ClockDate, ClockReading, ClockScenario, ClockState};

    const STEP_DT: Duration = Duration::from_nanos(16_666_667);

    fn dated_clock(
        reading: ClockReading,
        profile: ClockEventProfile,
        aspect_ratio: f32,
        seed: u64,
    ) -> ClockState {
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio,
                event_profile: profile,
                theme: ClockThemeChoice::Auto,
                ..ClockConfig::default()
            },
            seed,
        );
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(reading)],
            Duration::ZERO,
        );
        state
    }

    #[test]
    fn trigger_window_and_hush_match_new_years_eve_only() {
        let nye = ClockDate::new(2026, 12, 31).unwrap();
        let nyd = ClockDate::new(2027, 1, 1).unwrap();
        let xmas = ClockDate::new(2026, 12, 25).unwrap();

        assert!(!in_pre_countdown_hush(
            ClockReading::new(23, 59, 29).unwrap().with_date(nye)
        ));
        assert!(in_pre_countdown_hush(
            ClockReading::new(23, 59, 30).unwrap().with_date(nye)
        ));
        assert!(in_pre_countdown_hush(
            ClockReading::new(23, 59, 49).unwrap().with_date(nye)
        ));
        assert!(!in_pre_countdown_hush(
            ClockReading::new(23, 59, 50).unwrap().with_date(nye)
        ));

        assert_eq!(
            trigger_window(ClockReading::new(23, 59, 49).unwrap().with_date(nye)),
            None
        );
        assert_eq!(
            trigger_window(ClockReading::new(23, 59, 50).unwrap().with_date(nye)),
            Some((2027, true))
        );
        assert_eq!(
            trigger_window(ClockReading::new(23, 59, 59).unwrap().with_date(nye)),
            Some((2027, true))
        );
        assert_eq!(
            trigger_window(ClockReading::new(0, 0, 0).unwrap().with_date(nyd)),
            Some((2027, false))
        );
        assert_eq!(
            trigger_window(ClockReading::new(0, 5, 59).unwrap().with_date(nyd)),
            Some((2027, false))
        );
        assert_eq!(
            trigger_window(ClockReading::new(0, 6, 0).unwrap().with_date(nyd)),
            None
        );
        assert_eq!(
            trigger_window(ClockReading::new(0, 0, 0).unwrap().with_date(xmas)),
            None
        );
    }

    #[test]
    fn nye_allied_tanks_blow_up_old_year_while_new_year_arrives_and_fires_once_per_year() {
        let nye = ClockDate::new(2026, 12, 31).unwrap();
        let nyd = ClockDate::new(2027, 1, 1).unwrap();

        let mut state = dated_clock(
            ClockReading::new(23, 59, 49).unwrap().with_date(nye),
            ClockEventProfile::Calm,
            1024.0 / 768.0,
            42,
        );
        let mut settings = state.settings();
        settings.events.digit_slide = false;
        ClockScenario::step(
            &mut state,
            &[ClockAction::configure(settings)],
            Duration::ZERO,
        );

        // At 23:59:49 the room stays hushed and idle.
        for _ in 0..30 {
            ClockScenario::step(&mut state, &[], STEP_DT);
        }
        assert_eq!(state.event_kind(), None);

        // At 23:59:50 New Year's countdown starts automatically at 10, and the
        // two allied tanks beam down halfway through the countdown!
        for sec in 50u8..=59 {
            ClockScenario::step(
                &mut state,
                &[ClockAction::set_reading(
                    ClockReading::new(23, 59, sec).unwrap().with_date(nye),
                )],
                STEP_DT,
            );
            assert_eq!(state.event_kind(), Some(ClockEventKind::NewYear));
            assert_eq!(state.event_phase(), Some(EventPhase::Warning));
            if let Some(crate::events::ActiveEvent::NewYear(ev)) = &state.active_event {
                assert_eq!(ev.countdown_number, 60 - sec);
                assert_eq!(ev.target_year, 2027);
                assert_eq!(ev.old_year, 2026);
            }
            for _ in 0..59 {
                ClockScenario::step(&mut state, &[], STEP_DT);
            }
        }

        // Midnight Jan 1 00:00:00 launches the allied-tank demolition of 2026!
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(0, 0, 0).unwrap().with_date(nyd),
            )],
            STEP_DT,
        );
        assert_eq!(state.event_kind(), Some(ClockEventKind::NewYear));
        assert_eq!(state.event_phase(), Some(EventPhase::Presenting));
        let initial_old_cells = match &state.active_event {
            Some(crate::events::ActiveEvent::NewYear(ev)) => {
                assert_eq!(ev.old_year_digits(), [Some(2), Some(0), Some(2), Some(6)]);
                assert_eq!(ev.year_digits(), [Some(2), Some(0), Some(2), Some(7)]);
                assert!(ev.tanks[0].visible && ev.tanks[1].visible);
                ev.old_cells_alive()
            }
            _ => panic!("expected NewYear"),
        };
        assert!(initial_old_cells > 40);

        // Step through the entire 42s show, confirming:
        // - tanks fire shells & create blasts/mid-air shards
        // - `2026` is still being blown up while `2027` is arriving (`overlap`)
        // - `2026` is 100% obliterated before the tanks beam out
        // - zero physics bodies are ever created (explosions stay mid-air)
        let mut saw_shells = false;
        let mut saw_blasts = false;
        let mut saw_overlap = false;
        let mut saw_sparks = false;
        for _ in 0..SHOW_TICKS + 10 {
            ClockScenario::step(&mut state, &[], STEP_DT);
            if let Some(crate::events::ActiveEvent::NewYear(ev)) = &state.active_event {
                assert!(ev.rockets.len() <= MAX_ROCKETS);
                assert!(ev.sparks.len() <= MAX_SPARKS);
                assert!(ev.flashes.len() <= MAX_FLASHES);
                assert!(ev.shells.len() <= MAX_SHELLS);
                assert!(ev.blasts.len() <= MAX_BLASTS);
                assert!(ev.shards.len() <= MAX_SHARDS);
                saw_shells |= !ev.shells.is_empty();
                saw_blasts |= !ev.blasts.is_empty();
                saw_sparks |= !ev.sparks.is_empty();
                if ev.new_year_blend() > 0.1 && ev.old_cells_alive() > 0 {
                    saw_overlap = true;
                }
                if ev.stage_tick >= TANKS_SALUTE_TICK {
                    assert_eq!(
                        ev.old_cells_alive(),
                        0,
                        "all 2026 cells must be destroyed before tanks salute"
                    );
                }
                if ev.stage_tick >= TANKS_BEAM_UP_START + TANKS_BEAM_TICKS {
                    assert!(!ev.tanks[0].visible && !ev.tanks[1].visible);
                }
            }
            assert_eq!((state.body_count(), state.collider_count()), (0, 0));
        }
        assert!(saw_shells, "allied tanks must fire shells at 2026");
        assert!(saw_blasts, "shells must detonate on 2026");
        assert!(
            saw_overlap,
            "tanks must continue blowing up 2026 while 2027 arrives"
        );
        assert!(saw_sparks, "fireworks must burst into sparks");
        assert_eq!(state.event_kind(), None);

        // Staying in Jan 1 00:01..00:05 does NOT re-trigger New Year for 2027.
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(0, 2, 0).unwrap().with_date(nyd),
            )],
            STEP_DT,
        );
        assert_eq!(state.event_kind(), None);
    }

    #[test]
    fn preview_runs_full_countdown_tanks_and_fireworks_across_all_five_shapes_and_never_fires_in_july()
     {
        let july = ClockDate::new(2026, 7, 10).unwrap();
        let mut quiet = dated_clock(
            ClockReading::new(23, 59, 55).unwrap().with_date(july),
            ClockEventProfile::Demo,
            1024.0 / 768.0,
            7,
        );
        let mut settings = quiet.settings();
        settings.events = ClockEvents {
            falling: false,
            color_cycle: false,
            meltdown: false,
            duck: false,
            marquee: false,
            digit_slide: false,
            rain: false,
            crow: false,
            explosion: false,
            aquarium: false,
            cell_swap: false,
            grass: false,
            slot_machine: false,
            spider: false,
            coins: false,
            tanks: false,
            chess: false,
            snow: false,
            evergreen: false,
            cocoa: false,
            life: false,
            santa: false,
            new_year: true,
        };
        ClockScenario::step(
            &mut quiet,
            &[ClockAction::configure(settings)],
            Duration::ZERO,
        );
        for _ in 0..600 {
            ClockScenario::step(&mut quiet, &[], STEP_DT);
            assert_eq!(quiet.event_kind(), None);
        }

        // Manual preview works cleanly across all 5 display shapes.
        for (idx, aspect) in [
            1024.0 / 768.0,
            800.0 / 480.0,
            1280.0 / 720.0,
            480.0 / 800.0,
            1200.0 / 300.0,
        ]
        .into_iter()
        .enumerate()
        {
            let mut state = dated_clock(
                ClockReading::new(23, 59, 50).unwrap().with_date(july),
                ClockEventProfile::Off,
                aspect,
                50 + idx as u64,
            );
            ClockScenario::step(
                &mut state,
                &[ClockAction::preview_event(ClockEventKind::NewYear)],
                Duration::ZERO,
            );
            assert_eq!(state.event_kind(), Some(ClockEventKind::NewYear));
            assert_eq!(state.event_phase(), Some(EventPhase::Warning));
            // Sample frames during countdown, beam-down, 2026 barrage, 2027 overlap, and finale.
            for tick in 0..TOTAL_TICKS + 5 {
                ClockScenario::step(&mut state, &[], STEP_DT);
                if matches!(tick, 60 | 300 | 660 | 810 | 1100 | 2800) {
                    let _ = ClockScenario::render_frame(&state);
                }
            }
            assert_eq!(state.event_kind(), None);
        }
    }
}
