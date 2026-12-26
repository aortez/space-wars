//! New Year's Eve 10-second countdown, allied-tank demolition of the outgoing
//! year, mechanical arrival of the new year, celebratory marquee banner, and
//! midnight fireworks finale.
//!
//! On December 31 at `23:59:30–49`, ordinary periodic events hold off so the
//! room clears cleanly for the finale. At `23:59:50` (or on any date via manual
//! preview), the face switches to a pulsing 10-second countdown (`10..1`) while
//! two allied Clock tanks beam down onto the floor flanks and elevate their
//! barrels. At midnight (`Jan 1 00:00:00`), the outgoing year (for example
//! `2026`) lights up solid across the face and both tanks coordinate their
//! shots to blow out every single digit block of the old year in mid-air with
//! arcing shells, fireballs, and vaporizing shards. Only once the last block
//! of the old year has been shot out do the four digits of the new year
//! (`2027`) roll mechanically into their slots at full brightness in champagne
//! gold, followed by opening fireworks, a twin skyward tank salute, tank
//! beam-out, one celebratory Marquee ribbon scroll (`"2027, AHH YEAHHH!"`)
//! sweeping `2027` off to the left and bringing live `00:00` back in from the
//! right while fireworks burst overhead, and the multi-salvo grand finale.

use std::collections::VecDeque;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

use engine_common::{ClockFont, ClockMarqueeMessage, ClockMarqueePreset};
use engine_core::Vec2;
use engine_rapier::SURFACE_GRAVITY;
use rand::{Rng, SeedableRng, rngs::StdRng};

use super::{EventPhase, FIXED_HZ, marquee::MarqueeEvent};
use crate::{
    ClockReading, DIGIT_SLOT_COUNT, DisplaySnapshot, fonts,
    layout::{DIGIT_ORIGINS, Layout},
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

/// Beat of clear smoking sky after the last `2026` block is shot out before
/// `2027` begins rolling into the digit slots.
pub const NEW_YEAR_ENTRY_DELAY: u64 = 18; // 0.30 s
/// Stagger between adjacent digit slots during `2027` mechanical arrival.
pub const NEW_YEAR_SLOT_STAGGER: u64 = 11; // ~0.18 s
/// Travel duration for each `2027` digit rolling into the digit band.
pub const NEW_YEAR_SLOT_ROLL_TICKS: u64 = 26; // ~0.43 s
/// How long full solid `2027` holds gleaming in champagne gold before the
/// celebratory `"<year>, AHH YEAHHH!"` marquee sweeps it off the face.
pub const NEW_YEAR_HOLD_TICKS: u64 = 165; // 2.75 s
/// Delay after `2026` is fully shot out before tanks fire their twin skyward salute.
pub const TANKS_SALUTE_DELAY: u64 = 96; // 1.6 s (just after all 4 digits of `2027` lock in)
/// Delay after `2026` is fully shot out before tanks begin beaming back up.
pub const TANKS_BEAM_UP_DELAY: u64 = 132; // 2.2 s

const DT: f32 = 1.0 / FIXED_HZ as f32;
const MAX_ROCKETS: usize = 12;
const MAX_SPARKS: usize = 720;
const MAX_FLASHES: usize = 10;
const MAX_SHELLS: usize = 14;
const MAX_BLASTS: usize = 20;
const MAX_SHARDS: usize = 180;
const MAX_SMOKE: usize = 72;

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
    BrocadeCascade,
}

impl BurstKind {
    const ALL: [Self; 6] = [
        Self::Chrysanthemum,
        Self::DoubleRing,
        Self::Willow,
        Self::Palm,
        Self::CracklePeony,
        Self::BrocadeCascade,
    ];
}

/// Visual & aerodynamic falling behavior of a firework spark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SparkKind {
    /// Crisp radial firework star with vivid color streak.
    Burst,
    /// Long-lived weeping streamer that drapes downward and sheds glitter dust.
    Willow,
    /// Slow-falling, high-drag twinkling stardust / brocade ember rain.
    Glitter,
    /// Lively star that pops into a mini cluster of falling crackle droplets.
    Crackle,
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

/// One solid digit block of the outgoing year (`2026`) sitting on the face
/// until an allied tank shell actually hits and blows it up in mid-air.
#[derive(Clone, Copy, Debug)]
pub(crate) struct OldYearCell {
    pub slot: u8,
    pub pos: Vec2,
    pub alive: bool,
    /// Scorched heat from nearby explosions (`0.0..=1.0`).
    pub charred: f32,
}

/// Ballistic shell fired by an allied tank at a specific outgoing-year block.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TankShell {
    pub slot: usize,
    pub pos: Vec2,
    pub prev: Vec2,
    pub vel: Vec2,
    pub fuse: u16,
    pub target_cell: usize,
}

/// Crisp mid-air explosion burst where a tank shell blows up old-year blocks.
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

/// One glowing firework ember, weeping streamer, falling glitter mote, or fountain spark.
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
    pub kind: SparkKind,
    pub secondary: bool,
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

/// What a single digit slot should draw on the face during `Stage::Show`.
#[derive(Clone, Copy, Debug)]
pub(crate) enum SlotPresentation {
    /// Outgoing year (`2026`) is still being shot out; `old_cells` draws the
    /// surviving blocks directly.
    DemolishingOld,
    /// Brief empty smoking slot after the last `2026` block exploded, waiting
    /// for this slot's mechanical roll-in stagger.
    Empty,
    /// Solid full-opacity `2027` digit rolling mechanically into the slot band
    /// from above (`offset_pitches` = vertical shift in pitch units, `0.0` at rest).
    NewYearRolling { offset_pitches: f32 },
    /// Solid full-opacity `2027` locked at rest in champagne gold.
    NewYearLocked,
    /// Real `MarqueeEvent` scrolling `"<year>, AHH YEAHHH!"` once across the
    /// face while sweeping `2027` off to the left and bringing live `HH:MM`
    /// back in from the right.
    Marquee,
    /// Solid full-opacity live `HH:MM` digit back at rest.
    Live,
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
    /// Outgoing calendar year blown apart block-by-block by allied tanks (e.g. `2026`).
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
    /// Exact `stage_tick` when the final real shell blew up the very last
    /// `2026` block. `None` until `old_cells_alive() == 0`.
    pub old_year_cleared_tick: Option<u64>,
    /// Tracks which slots of `2027` already fired their mechanical lock-in spark pop.
    slot_locked_sparked: [bool; DIGIT_SLOT_COUNT],
    /// Whether the opening fireworks fan (when all 4 `2027` digits lock in) has fired.
    opening_fan_fired: bool,
    /// Whether the twin skyward tank victory salute has fired.
    salute_fired: bool,
    /// Single-pass celebratory Marquee banner (`"<year>, AHH YEAHHH!"`) run
    /// once after `2026` is fully shot out and the fireworks ceremony begins.
    pub marquee: Option<MarqueeEvent>,
    /// True once the celebratory marquee has completed its single scroll pass.
    pub marquee_completed: bool,
    /// Individual solid blocks of the outgoing year (`2026`).
    pub old_cells: Vec<OldYearCell>,
    pub shells: Vec<TankShell>,
    pub blasts: Vec<TankBlast>,
    pub shards: Vec<ExplodedShard>,
    pub smoke: Vec<SmokePuff>,
    /// Next show tick scheduled to fire a choreographed firework salvo.
    next_salvo_tick: u64,
    salvo_index: usize,
    pub rockets: Vec<Rocket>,
    pub sparks: VecDeque<Spark>,
    pub flashes: Vec<SkyFlash>,
    pub midnight_flash: f32,
}

impl NewYearEvent {
    /// Start a New Year celebration.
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
            old_year_cleared_tick: None,
            slot_locked_sparked: [false; DIGIT_SLOT_COUNT],
            opening_fan_fired: false,
            salute_fired: false,
            marquee: None,
            marquee_completed: false,
            old_cells: Vec::new(),
            shells: Vec::with_capacity(MAX_SHELLS),
            blasts: Vec::with_capacity(MAX_BLASTS),
            shards: Vec::with_capacity(MAX_SHARDS),
            smoke: Vec::with_capacity(MAX_SMOKE),
            next_salvo_tick: u64::MAX,
            salvo_index: 0,
            rockets: Vec::with_capacity(MAX_ROCKETS),
            sparks: VecDeque::with_capacity(MAX_SPARKS),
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

    pub(crate) fn is_live_sync(&self) -> bool {
        self.live_sync
    }

    pub(crate) fn in_show(&self) -> bool {
        self.stage == Stage::Show
    }

    /// Validated Marquee banner message for the celebrated year (e.g.
    /// `"2027, AHH YEAHHH!"`).
    pub(crate) fn banner_message(target_year: u16) -> ClockMarqueeMessage {
        format!("{target_year}, AHH YEAHHH!")
            .parse()
            .expect("New Year marquee banner fits ClockMarqueeMessage")
    }

    /// Tick when all four digits of `2027` finish locking into place.
    fn all_new_year_locked_delay() -> u64 {
        NEW_YEAR_ENTRY_DELAY
            + (DIGIT_SLOT_COUNT as u64 - 1) * NEW_YEAR_SLOT_STAGGER
            + NEW_YEAR_SLOT_ROLL_TICKS
    }

    /// Tick offset from `old_year_cleared_tick` when the single-pass marquee
    /// banner begins sweeping `2027` out and scrolling across the face.
    fn marquee_start_delay() -> u64 {
        Self::all_new_year_locked_delay() + NEW_YEAR_HOLD_TICKS
    }

    /// True while this event draws its own custom face (countdown, `2026`
    /// demolition, `2027` mechanical arrival & hold, or the single-pass
    /// celebratory marquee scroll).
    pub(crate) fn owns_face(&self) -> bool {
        if self.stage == Stage::Countdown {
            return true;
        }
        !self.marquee_completed
    }

    /// Exact solid mechanical presentation of `slot` during `Stage::Show` —
    /// ZERO alpha fades; every transition is shell demolition, a clipped
    /// mechanical drop-in, or Clock's full-ink Marquee sweep.
    pub(crate) fn slot_presentation(&self, slot: usize) -> SlotPresentation {
        let Some(cleared) = self.old_year_cleared_tick else {
            return SlotPresentation::DemolishingOld;
        };
        if self.marquee.is_some() {
            return SlotPresentation::Marquee;
        }
        if self.marquee_completed {
            return SlotPresentation::Live;
        }
        let elapsed = self.stage_tick.saturating_sub(cleared);
        let entry_start = NEW_YEAR_ENTRY_DELAY + slot as u64 * NEW_YEAR_SLOT_STAGGER;
        if elapsed < entry_start {
            return SlotPresentation::Empty;
        }
        let entry_end = entry_start + NEW_YEAR_SLOT_ROLL_TICKS;
        if elapsed < entry_end {
            let u = (elapsed - entry_start) as f32 / NEW_YEAR_SLOT_ROLL_TICKS as f32;
            // Snappy ease-out drop from above the digit band (`+10.0` pitches)
            // with a subtle mechanical lock-in bounce (`-0.28` -> `0.0`).
            let offset = if u < 0.82 {
                let k = u / 0.82;
                let ease = 1.0 - (1.0 - k) * (1.0 - k) * (1.0 - k);
                10.0 * (1.0 - ease) - 0.28 * ease
            } else {
                let k = (u - 0.82) / 0.18;
                -0.28 * (1.0 - smoothstep(k))
            };
            return SlotPresentation::NewYearRolling {
                offset_pitches: offset,
            };
        }

        SlotPresentation::NewYearLocked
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

    /// Number of outgoing-year blocks still intact on the face.
    pub(crate) fn old_cells_alive(&self) -> usize {
        self.old_cells.iter().filter(|c| c.alive).count()
    }

    /// Reconcile a live NYE countdown with each authoritative dated reading.
    /// Returns `true` if a clock correction moved outside the NYE trigger
    /// window so the caller should cancel the stale countdown immediately
    /// without firing false fireworks or marking the year as celebrated.
    pub(crate) fn sync_reading(&mut self, reading: ClockReading) -> bool {
        if !self.live_sync || self.stage != Stage::Countdown {
            return false;
        }
        match trigger_window(reading) {
            Some((year, false)) => {
                self.target_year = year;
                self.old_year = year.saturating_sub(1);
                self.begin_midnight_show();
                false
            }
            Some((year, true)) => {
                self.target_year = year;
                self.old_year = year.saturating_sub(1);
                let remaining = 60u8.saturating_sub(reading.second()).clamp(1, 10);
                if remaining != self.countdown_number {
                    self.countdown_number = remaining;
                    self.beat_tick = 0;
                }
                false
            }
            None => true,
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
                } else if self.stage_tick >= COUNTDOWN_TICKS + u64::from(FIXED_HZ) * 5 {
                    // Never fire false fireworks on a stalled live-synced clock;
                    // cancel cleanly if midnight never arrives.
                    return true;
                }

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
        self.midnight_flash = 0.70;
        self.salvo_index = 0;
        self.old_year_cleared_tick = None;
        self.slot_locked_sparked = [false; DIGIT_SLOT_COUNT];
        self.opening_fan_fired = false;
        self.salute_fired = false;
        self.marquee = None;
        self.marquee_completed = false;
        self.next_tank_shot_tick = 6;
        self.next_shooter = 0;
        // Firework salvos start once the tanks actually finish blasting out 2026
        // and 2027 locks into place.
        self.next_salvo_tick = u64::MAX;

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
    }

    fn emit_slot_lock_sparks(&mut self, slot: usize) {
        let cx = self.layout.face_origin.x + (DIGIT_ORIGINS[slot] + 3.0) * self.layout.pitch;
        let cy = self.layout.face_origin.y + 4.5 * self.layout.pitch;
        let origin = Vec2::new(cx, cy);
        for i in 0..10u8 {
            let a = (f32::from(i) / 10.0) * TAU + self.rng.random_range(-0.2..=0.2);
            let speed = self.rng.random_range(12.0..=24.0);
            let life = self.rng.random_range(20..=34);
            let seed = self.rng.random();
            let ox = self.rng.random_range(-6.0..=6.0);
            let oy = self.rng.random_range(-10.0..=10.0);
            self.push_spark(Spark {
                pos: origin + Vec2::new(ox, oy),
                prev: origin,
                vel: Vec2::new(libm::cosf(a) * speed, libm::sinf(a) * speed),
                age: 0,
                life,
                drag: 0.94,
                gravity_scale: 0.29,
                palette: BurstPalette::ChampagneGold,
                kind: SparkKind::Glitter,
                secondary: i % 2 == 0,
                size: 0.28,
                seed,
            });
        }
    }

    fn step_show_tanks_and_old_year(&mut self) {
        let t = self.stage_tick;

        // 1. Detect the exact tick when the final real tank shell blows up the
        //    very last surviving block of the outgoing year (`2026`).
        if self.old_year_cleared_tick.is_none() && self.old_cells_alive() == 0 {
            self.old_year_cleared_tick = Some(t);
        }

        // 2. While ANY block of `2026` still survives, both allied tanks keep
        //    coordinating real shots until every last block has been blown up!
        if self.old_year_cleared_tick.is_none() && t >= self.next_tank_shot_tick {
            let shooter = self.next_shooter;
            self.next_shooter = 1 - self.next_shooter;
            if self.fire_tank_at_old_year(shooter) || self.fire_tank_at_old_year(1 - shooter) {
                let cadence = self.rng.random_range(7..=10);
                self.next_tank_shot_tick = t + cadence;
            } else {
                // Every remaining cell already has an in-flight shell heading for it;
                // re-check quickly in case anything survives an impact.
                self.next_tank_shot_tick = t + 4;
            }
        }

        // 3. Once `2026` is 100% shot out, run the crisp mechanical arrival of
        //    `2027`, opening firework fan, twin tank salute, and beam-out!
        let mut beam_up_start: Option<u64> = None;
        let mut salute_tick: Option<u64> = None;
        if let Some(cleared) = self.old_year_cleared_tick {
            let elapsed = t.saturating_sub(cleared);
            for slot in 0..DIGIT_SLOT_COUNT {
                let lock_at = NEW_YEAR_ENTRY_DELAY
                    + slot as u64 * NEW_YEAR_SLOT_STAGGER
                    + NEW_YEAR_SLOT_ROLL_TICKS;
                if elapsed >= lock_at && !self.slot_locked_sparked[slot] {
                    self.slot_locked_sparked[slot] = true;
                    self.emit_slot_lock_sparks(slot);
                }
            }

            let all_locked = Self::all_new_year_locked_delay();
            if elapsed >= all_locked && !self.opening_fan_fired {
                self.opening_fan_fired = true;
                self.midnight_flash = 0.90;
                self.launch_fan(&[
                    (-0.34, BurstKind::Chrysanthemum, BurstPalette::ChampagneGold),
                    (0.0, BurstKind::BrocadeCascade, BurstPalette::RubyCrimson),
                    (0.34, BurstKind::Willow, BurstPalette::ElectricCyan),
                ]);
                self.push_flash(
                    Vec2::new(0.0, self.layout.face_origin.y + self.layout.pitch * 4.5),
                    self.layout.pitch * 12.0,
                    40,
                    BurstPalette::ChampagneGold,
                );
                self.next_salvo_tick = t + 70;
            }

            let salute_at = cleared + TANKS_SALUTE_DELAY;
            salute_tick = Some(salute_at);
            if t >= salute_at && !self.salute_fired {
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

            beam_up_start = Some(cleared + TANKS_BEAM_UP_DELAY);

            // Launch ONE celebratory Marquee ribbon pass ("2027, AHH YEAHHH!")
            // once `2027` has gleamed and the fireworks ceremony is underway.
            if elapsed >= Self::marquee_start_delay()
                && !self.marquee_completed
                && self.marquee.is_none()
            {
                let display = DisplaySnapshot {
                    digits: self.year_digits(),
                    colon_lit: false,
                    meridiem: None,
                    font: self.font,
                };
                self.marquee = Some(MarqueeEvent::new(
                    ClockMarqueePreset::TextRibbon,
                    Self::banner_message(self.target_year),
                    display,
                ));
            }
        }

        if let Some(marquee) = &mut self.marquee
            && marquee.step()
        {
            self.marquee = None;
            self.marquee_completed = true;
        }

        // 4. Update tank patrol motion, recoil decay, barrel smoothing, and beam-up.
        for tank in &mut self.tanks {
            tank.recoil = (tank.recoil - 0.11).max(0.0);
            tank.muzzle_flash = tank.muzzle_flash.saturating_sub(1);

            if let Some(up_start) = beam_up_start
                && t >= up_start
            {
                let up_elapsed = t - up_start + 1;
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
                let dx = (tank.target_x - tank.x).clamp(-0.16, 0.16);
                tank.x += dx;
                tank.wheel_angle -= dx / TANK_WHEEL_RADIUS;
                let aim_goal = if salute_tick.is_some_and(|s| t + 14 >= s) {
                    if tank.slot == 0 { 1.32 } else { PI - 1.32 }
                } else {
                    tank.target_barrel_angle
                };
                tank.barrel_angle += (aim_goal - tank.barrel_angle) * 0.24;
            }
        }
    }

    /// Coordinated allied targeting: prefer cells that are NOT already covered
    /// by an in-flight shell's blast zone, favoring clusters on the shooter's
    /// own side first before pitching in on its partner's remaining blocks.
    fn choose_target_cell(&mut self, shooter: usize) -> Option<usize> {
        let cover_r = self.layout.pitch * 1.45;
        let is_covered = |pos: Vec2| {
            self.shells.iter().any(|sh| {
                self.old_cells
                    .get(sh.target_cell)
                    .is_some_and(|tc| (tc.pos - pos).length() <= cover_r)
            })
        };

        let mut on_side_uncovered = Vec::new();
        let mut any_uncovered = Vec::new();
        for (i, c) in self.old_cells.iter().enumerate() {
            if !c.alive || is_covered(c.pos) {
                continue;
            }
            any_uncovered.push(i);
            let on_side = if shooter == 0 {
                c.slot < 2
            } else {
                c.slot >= 2
            };
            if on_side {
                on_side_uncovered.push(i);
            }
        }

        let pool = if !on_side_uncovered.is_empty() {
            on_side_uncovered
        } else if !any_uncovered.is_empty() {
            any_uncovered
        } else {
            return None;
        };

        // Pick among the densest surviving clusters so the barrage feels smart
        // and clears the entire year briskly without wasted shots.
        let blast_r = self.layout.pitch * 1.68;
        let mut scored: Vec<(usize, usize)> = pool
            .into_iter()
            .map(|i| {
                let p = self.old_cells[i].pos;
                let neighbors = self
                    .old_cells
                    .iter()
                    .filter(|o| o.alive && (o.pos - p).length() <= blast_r)
                    .count();
                (i, neighbors)
            })
            .collect();
        scored.sort_by_key(|a| std::cmp::Reverse(a.1));
        let top_score = scored[0].1;
        let top_pool: Vec<usize> = scored
            .into_iter()
            .filter(|&(_, s)| s + 1 >= top_score)
            .map(|(i, _)| i)
            .collect();
        Some(top_pool[self.rng.random_range(0..top_pool.len())])
    }

    fn fire_tank_at_old_year(&mut self, shooter: usize) -> bool {
        if self.shells.len() >= MAX_SHELLS {
            return false;
        }
        let Some(target_idx) = self.choose_target_cell(shooter) else {
            return false;
        };
        let target_pos = self.old_cells[target_idx].pos;
        let floor_y = self.layout.floor_y;
        let pivot = self.tanks[shooter].turret_pivot(floor_y);
        let dist = (target_pos - pivot).length();
        let flight_secs = (dist / 78.0).clamp(0.24, 0.44);
        let fuse = (flight_secs * FIXED_HZ as f32).round().max(10.0) as u16;

        let approx_aim = libm::atan2f(target_pos.y - pivot.y, target_pos.x - pivot.x);
        self.tanks[shooter].target_barrel_angle = approx_aim;
        self.tanks[shooter].barrel_angle = approx_aim;
        let muzzle = self.tanks[shooter].muzzle(floor_y);

        let vx = (target_pos.x - muzzle.x) / flight_secs;
        let vy = (target_pos.y - muzzle.y + 0.5 * SURFACE_GRAVITY * flight_secs * flight_secs)
            / flight_secs;
        let launch_angle = libm::atan2f(vy, vx);
        self.tanks[shooter].target_barrel_angle = launch_angle;
        self.tanks[shooter].barrel_angle = launch_angle;
        self.tanks[shooter].recoil = 1.0;
        self.tanks[shooter].muzzle_flash = 4;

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
        true
    }

    fn detonate_shell_at(&mut self, origin: Vec2, primary_idx: usize) {
        if self.blasts.len() >= MAX_BLASTS {
            self.blasts.remove(0);
        }
        self.blasts.push(TankBlast {
            origin,
            radius: self.layout.pitch * 1.50,
            age: 0,
            life: 28,
        });
        self.push_flash(
            origin,
            self.layout.pitch * 3.8,
            22,
            BurstPalette::ChampagneGold,
        );

        // Blow up the struck block plus up to 3 adjacent blocks inside the blast radius.
        let blast_r = self.layout.pitch * 1.68;
        let scorch_r = self.layout.pitch * 3.6;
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

        // Scorch nearby surviving old-year blocks around the blast.
        for cell in &mut self.old_cells {
            if !cell.alive {
                continue;
            }
            let d = (cell.pos - origin).length();
            if d < scorch_r {
                let falloff = 1.0 - d / scorch_r;
                cell.charred = (cell.charred + 0.55 * falloff).min(1.0);
            }
        }

        // Turn each blown-up block into spinning incandescent mid-air shards.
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
                gravity_scale: 0.35,
                palette: if i % 3 == 0 {
                    BurstPalette::RubyCrimson
                } else {
                    BurstPalette::ChampagneGold
                },
                kind: SparkKind::Burst,
                secondary: i % 2 == 0,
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
            self.launch_fan(&[
                (-0.42, BurstKind::Willow, BurstPalette::ChampagneGold),
                (-0.21, BurstKind::BrocadeCascade, BurstPalette::RoseGold),
                (0.0, BurstKind::Willow, BurstPalette::ChampagneGold),
                (0.21, BurstKind::BrocadeCascade, BurstPalette::ElectricCyan),
                (0.42, BurstKind::CracklePeony, BurstPalette::RubyCrimson),
            ]);
            self.next_salvo_tick = SHOW_TICKS;
        } else if t >= finale_start {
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
        let vy = (target_y - floor_y + 0.5 * SURFACE_GRAVITY * fuse_secs * fuse_secs) / fuse_secs;

        let accent_idx = (palette as usize + self.rng.random_range(1..BurstPalette::ALL.len()))
            % BurstPalette::ALL.len();
        let pos = Vec2::new(launch_x, floor_y + 0.06);
        self.rockets.push(Rocket {
            pos,
            prev: pos,
            vel: Vec2::new(vx, vy),
            fuse,
            kind,
            palette,
            accent: BurstPalette::ALL[accent_idx],
        });
        // Crisp upward launch sparks right off the floor surface (strictly above `floor_y`).
        for _ in 0..4 {
            let svx = vx * 0.25 + self.rng.random_range(-3.6..=3.6);
            let svy = self.rng.random_range(10.0..=20.0);
            let life = self.rng.random_range(16..=28);
            let seed = self.rng.random();
            self.push_spark(Spark {
                pos: Vec2::new(launch_x, floor_y + 0.08),
                prev: Vec2::new(launch_x, floor_y + 0.02),
                vel: Vec2::new(svx, svy),
                age: 0,
                life,
                drag: 0.94,
                gravity_scale: 0.67,
                palette: BurstPalette::ChampagneGold,
                kind: SparkKind::Glitter,
                secondary: true,
                size: 0.22,
                seed,
            });
        }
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
                let life = self.rng.random_range(38..=56);
                let seed = self.rng.random();
                self.push_spark(Spark {
                    pos: Vec2::new(x, floor_y + 0.08),
                    prev: Vec2::new(x, floor_y + 0.02),
                    vel: Vec2::new(vx, vy),
                    age: 0,
                    life,
                    drag: 0.968,
                    gravity_scale: 0.86,
                    palette: BurstPalette::ChampagneGold,
                    kind: SparkKind::Burst,
                    secondary: false,
                    size: 0.30,
                    seed,
                });
            }
        }
    }

    fn step_particles(&mut self) {
        // 1. Advance allied tank shells and detonate cleanly on target blocks.
        let mut hits: Vec<(Vec2, usize)> = Vec::new();
        let mut s_idx = 0;
        while s_idx < self.shells.len() {
            let shell = &mut self.shells[s_idx];
            shell.prev = shell.pos;
            shell.vel.y -= SURFACE_GRAVITY * DT;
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
            shard.vel.y -= SURFACE_GRAVITY * 0.22 * DT;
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
            r.vel.y -= SURFACE_GRAVITY * DT;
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
                    let tail_life = self.rng.random_range(26..=44);
                    self.push_spark(Spark {
                        pos: tail_pos,
                        prev: tail_pos,
                        vel: tail_vel,
                        age: 0,
                        life: tail_life,
                        drag: 0.935,
                        gravity_scale: 0.27,
                        palette: BurstPalette::ChampagneGold,
                        kind: SparkKind::Glitter,
                        secondary: false,
                        size: 0.19,
                        seed,
                    });
                }
            }
        }
        for rocket in detonated {
            self.detonate(rocket);
        }

        // 4. Advance sparks with realistic drag, gentle glitter flutter,
        //    weeping willow ember shedding, and crackle sub-bursts.
        let floor_y = self.layout.floor_y;
        let mut shed: Vec<Spark> = Vec::new();
        let mut crackle_pops: Vec<(Vec2, BurstPalette)> = Vec::new();
        let mut j = 0;
        while j < self.sparks.len() {
            let spark_count = self.sparks.len();
            let s = &mut self.sparks[j];
            s.prev = s.pos;
            s.vel *= s.drag;
            s.vel.y -= SURFACE_GRAVITY * s.gravity_scale * DT;
            if s.kind == SparkKind::Glitter {
                // Soft lateral air shimmer as slow stardust drifts downward.
                let flutter = libm::sinf(f32::from(s.age) * 0.22 + f32::from(s.seed) * 0.17);
                s.vel.x += flutter * 0.11;
            }
            s.pos += s.vel * DT;
            s.age = s.age.saturating_add(1);

            if s.kind == SparkKind::Willow
                && s.age > 18
                && s.age + 14 < s.life
                && (s.age.wrapping_add(s.seed)).is_multiple_of(15)
                && spark_count + shed.len() < MAX_SPARKS - 48
            {
                let ember_seed = s.seed.wrapping_mul(251).wrapping_add(s.age);
                let drift_x = (f32::from(ember_seed & 0x1f) / 31.0 - 0.5) * 4.2;
                shed.push(Spark {
                    pos: s.pos,
                    prev: s.pos,
                    vel: Vec2::new(s.vel.x * 0.22 + drift_x, s.vel.y * 0.18 - 1.2),
                    age: 0,
                    life: 44 + (ember_seed % 34),
                    drag: 0.946,
                    gravity_scale: 0.27,
                    palette: s.palette,
                    kind: SparkKind::Glitter,
                    secondary: ember_seed.is_multiple_of(3),
                    size: 0.21,
                    seed: ember_seed,
                });
            }

            if s.pos.y <= floor_y {
                self.sparks.swap_remove_back(j);
            } else if s.age >= s.life {
                let expired = self.sparks.swap_remove_back(j).expect("valid index");
                if expired.kind == SparkKind::Crackle
                    && expired.pos.y > floor_y + 3.0
                    && crackle_pops.len() < 12
                {
                    crackle_pops.push((expired.pos, expired.palette));
                }
            } else {
                j += 1;
            }
        }
        for spark in shed {
            self.push_spark(spark);
        }
        for (origin, pal) in crackle_pops {
            if self.sparks.len() >= MAX_SPARKS - 18 {
                break;
            }
            for _ in 0..3 {
                let a = self.rng.random_range(0.0..TAU);
                let speed = self.rng.random_range(4.5..=12.5);
                let life = self.rng.random_range(28..=48);
                let seed = self.rng.random();
                self.push_spark(Spark {
                    pos: origin,
                    prev: origin,
                    vel: Vec2::new(libm::cosf(a) * speed, libm::sinf(a) * speed - 1.5),
                    age: 0,
                    life,
                    drag: 0.942,
                    gravity_scale: 0.36,
                    palette: pal,
                    kind: SparkKind::Glitter,
                    secondary: true,
                    size: 0.24,
                    seed,
                });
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
                let count = 36usize;
                for i in 0..count {
                    let a = (i as f32 / count as f32) * TAU + self.rng.random_range(-0.07..=0.07);
                    let speed = self.rng.random_range(23.0..=38.0) * scale;
                    let life = self.rng.random_range(56..=82);
                    let seed = self.rng.random();
                    self.push_spark(Spark {
                        pos: origin,
                        prev: origin,
                        vel: Vec2::new(libm::cosf(a) * speed, libm::sinf(a) * speed),
                        age: 0,
                        life,
                        drag: 0.964,
                        gravity_scale: 0.46,
                        palette: rocket.palette,
                        kind: SparkKind::Burst,
                        secondary: i % 5 == 0,
                        size: 0.36,
                        seed,
                    });
                }
                // Inner falling stardust shower drifting down after the petals open.
                for i in 0..16usize {
                    let a = self.rng.random_range(0.0..TAU);
                    let speed = self.rng.random_range(6.0..=17.0) * scale;
                    let life = self.rng.random_range(85..=135);
                    let seed = self.rng.random();
                    self.push_spark(Spark {
                        pos: origin,
                        prev: origin,
                        vel: Vec2::new(libm::cosf(a) * speed, libm::sinf(a) * speed + 2.0),
                        age: 0,
                        life,
                        drag: 0.950,
                        gravity_scale: 0.31,
                        palette: if i % 2 == 0 {
                            BurstPalette::ChampagneGold
                        } else {
                            rocket.accent
                        },
                        kind: SparkKind::Glitter,
                        secondary: i % 3 == 0,
                        size: 0.24,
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
                        let life = self.rng.random_range(54..=72);
                        let seed = self.rng.random();
                        self.push_spark(Spark {
                            pos: origin,
                            prev: origin,
                            vel: Vec2::new(libm::cosf(a) * s, libm::sinf(a) * s),
                            age: 0,
                            life,
                            drag: 0.960,
                            gravity_scale: 0.33,
                            palette: pal,
                            kind: SparkKind::Burst,
                            secondary: sec,
                            size: 0.38,
                            seed,
                        });
                    }
                }
                // Trailing glitter cascade falling out of the double ring center.
                for i in 0..18usize {
                    let a = self.rng.random_range(0.0..TAU);
                    let speed = self.rng.random_range(5.0..=16.0) * scale;
                    let life = self.rng.random_range(90..=142);
                    let seed = self.rng.random();
                    self.push_spark(Spark {
                        pos: origin,
                        prev: origin,
                        vel: Vec2::new(libm::cosf(a) * speed, libm::sinf(a) * speed + 1.5),
                        age: 0,
                        life,
                        drag: 0.948,
                        gravity_scale: 0.28,
                        palette: if i % 3 == 0 {
                            rocket.accent
                        } else {
                            BurstPalette::ChampagneGold
                        },
                        kind: SparkKind::Glitter,
                        secondary: i % 2 == 0,
                        size: 0.24,
                        seed,
                    });
                }
            }
            BurstKind::Willow => {
                let count = 34usize;
                for i in 0..count {
                    let a = (i as f32 / count as f32) * TAU + self.rng.random_range(-0.08..=0.08);
                    let speed = self.rng.random_range(18.0..=33.0) * scale;
                    let life = self.rng.random_range(115..=165);
                    let seed = self.rng.random();
                    self.push_spark(Spark {
                        pos: origin,
                        prev: origin,
                        vel: Vec2::new(libm::cosf(a) * speed, libm::sinf(a) * speed + 4.5),
                        age: 0,
                        life,
                        drag: 0.972,
                        gravity_scale: 0.59,
                        palette: BurstPalette::ChampagneGold,
                        kind: SparkKind::Willow,
                        secondary: i % 4 == 0,
                        size: 0.36,
                        seed,
                    });
                }
                for i in 0..18usize {
                    let a = self.rng.random_range(0.0..TAU);
                    let speed = self.rng.random_range(5.0..=16.0) * scale;
                    let life = self.rng.random_range(105..=155);
                    let seed = self.rng.random();
                    self.push_spark(Spark {
                        pos: origin,
                        prev: origin,
                        vel: Vec2::new(libm::cosf(a) * speed, libm::sinf(a) * speed + 2.5),
                        age: 0,
                        life,
                        drag: 0.946,
                        gravity_scale: 0.26,
                        palette: if i % 3 == 0 {
                            rocket.palette
                        } else {
                            BurstPalette::ChampagneGold
                        },
                        kind: SparkKind::Glitter,
                        secondary: i % 2 == 0,
                        size: 0.25,
                        seed,
                    });
                }
            }
            BurstKind::Palm => {
                let fronds = 10usize;
                let phase: f32 = self.rng.random_range(0.0..TAU);
                for f in 0..fronds {
                    let base_a = phase + (f as f32 / fronds as f32) * TAU;
                    for step in 0..4 {
                        let a = base_a + self.rng.random_range(-0.04..=0.04);
                        let speed = (13.0 + step as f32 * 8.2) * scale;
                        let life = self.rng.random_range(86..=126);
                        let seed = self.rng.random();
                        self.push_spark(Spark {
                            pos: origin,
                            prev: origin,
                            vel: Vec2::new(libm::cosf(a) * speed, libm::sinf(a) * speed + 3.5),
                            age: 0,
                            life,
                            drag: 0.966,
                            gravity_scale: 0.58,
                            palette: if step == 3 {
                                rocket.accent
                            } else {
                                rocket.palette
                            },
                            kind: if step >= 2 {
                                SparkKind::Willow
                            } else {
                                SparkKind::Burst
                            },
                            secondary: step == 3,
                            size: 0.42 - step as f32 * 0.04,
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
                    let life = self.rng.random_range(46..=68);
                    let seed = self.rng.random();
                    self.push_spark(Spark {
                        pos: origin,
                        prev: origin,
                        vel: Vec2::new(libm::cosf(a) * speed, libm::sinf(a) * speed),
                        age: 0,
                        life,
                        drag: 0.954,
                        gravity_scale: 0.37,
                        palette: if i % 3 == 0 {
                            rocket.accent
                        } else {
                            rocket.palette
                        },
                        kind: SparkKind::Crackle,
                        secondary: i % 4 == 0,
                        size: 0.34,
                        seed,
                    });
                }
            }
            BurstKind::BrocadeCascade => {
                // Wide arching brocade dome + lush slow-falling twinkling ember curtain.
                let crown = 26usize;
                for i in 0..crown {
                    let a = (i as f32 / crown as f32) * TAU + self.rng.random_range(-0.08..=0.08);
                    let speed = self.rng.random_range(19.0..=34.0) * scale;
                    let life = self.rng.random_range(108..=152);
                    let seed = self.rng.random();
                    self.push_spark(Spark {
                        pos: origin,
                        prev: origin,
                        vel: Vec2::new(libm::cosf(a) * speed, libm::sinf(a) * speed + 4.0),
                        age: 0,
                        life,
                        drag: 0.970,
                        gravity_scale: 0.55,
                        palette: if i % 3 == 0 {
                            rocket.palette
                        } else {
                            BurstPalette::ChampagneGold
                        },
                        kind: SparkKind::Willow,
                        secondary: i % 3 == 0,
                        size: 0.35,
                        seed,
                    });
                }
                for i in 0..32usize {
                    let a = self.rng.random_range(0.0..TAU);
                    let speed = self.rng.random_range(4.0..=22.0) * scale;
                    let life = self.rng.random_range(105..=160);
                    let gravity_scale = self.rng.random_range(0.23..=0.38);
                    let seed = self.rng.random();
                    self.push_spark(Spark {
                        pos: origin,
                        prev: origin,
                        vel: Vec2::new(libm::cosf(a) * speed, libm::sinf(a) * speed + 3.0),
                        age: 0,
                        life,
                        drag: 0.945,
                        gravity_scale,
                        palette: if i % 2 == 0 {
                            BurstPalette::ChampagneGold
                        } else {
                            rocket.accent
                        },
                        kind: SparkKind::Glitter,
                        secondary: i % 3 == 0,
                        size: 0.25,
                        seed,
                    });
                }
            }
        }
    }

    fn push_spark(&mut self, spark: Spark) {
        if self.sparks.len() >= MAX_SPARKS {
            self.sparks.pop_front();
        }
        self.sparks.push_back(spark);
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
    fn nye_allied_tanks_shoot_out_every_old_year_block_before_new_year_rolls_in() {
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

        // At 23:59:50 New Year's countdown starts automatically at 10, and both
        // allied tanks beam down onto the floor flanks.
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

        // Midnight Jan 1 00:00:00 puts solid 2026 on the face for the tanks to shoot out.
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

        // Step through the entire 42 s show, confirming:
        // - tanks shoot out EVERY SINGLE 2026 block strictly via real shell impacts
        // - 2027 NEVER begins rolling in until `old_cells_alive() == 0`
        // - 2027 rolls in mechanically and locks solidly in gold
        // - the celebratory Marquee ("2027, AHH YEAHHH!") scrolls ONCE after
        //   2026 is destroyed and while fireworks are active, then hands back
        //   to live HH:MM cleanly
        // - both tanks fire their salute and beam out cleanly
        // - zero physics bodies are ever created
        let mut saw_shells = false;
        let mut saw_blasts = false;
        let mut saw_new_year_rolling = false;
        let mut saw_new_year_locked = false;
        let mut marquee_starts = 0usize;
        let mut marquee_was_active = false;
        let mut saw_marquee_text = None;
        let mut saw_live_after_marquee = false;
        let mut saw_tanks_gone = false;
        let mut saw_sparks = false;
        let mut cleared_at = None;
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
                if ev.old_year_cleared_tick.is_some() {
                    cleared_at = ev.old_year_cleared_tick;
                    assert_eq!(ev.old_cells_alive(), 0);
                }
                if let Some(marquee) = &ev.marquee {
                    assert_eq!(
                        ev.old_cells_alive(),
                        0,
                        "marquee must not start until every 2026 block is destroyed"
                    );
                    if !marquee_was_active {
                        marquee_starts += 1;
                        marquee_was_active = true;
                    }
                    assert_eq!(marquee.preset, ClockMarqueePreset::TextRibbon);
                    saw_marquee_text = Some(marquee.diagnostics().content);
                } else {
                    marquee_was_active = false;
                }
                for slot in 0..DIGIT_SLOT_COUNT {
                    match ev.slot_presentation(slot) {
                        SlotPresentation::DemolishingOld => {}
                        SlotPresentation::Empty => {
                            assert_eq!(ev.old_cells_alive(), 0);
                        }
                        SlotPresentation::NewYearRolling { .. } => {
                            assert_eq!(
                                ev.old_cells_alive(),
                                0,
                                "2027 must not roll in while any 2026 block remains"
                            );
                            saw_new_year_rolling = true;
                        }
                        SlotPresentation::NewYearLocked => {
                            assert_eq!(ev.old_cells_alive(), 0);
                            saw_new_year_locked = true;
                        }
                        SlotPresentation::Marquee => {
                            assert_eq!(ev.old_cells_alive(), 0);
                        }
                        SlotPresentation::Live => {
                            assert!(ev.marquee_completed);
                            assert!(!ev.owns_face());
                            saw_live_after_marquee = true;
                        }
                    }
                }
                if !ev.tanks[0].visible && !ev.tanks[1].visible {
                    saw_tanks_gone = true;
                }
            }
            assert_eq!((state.body_count(), state.collider_count()), (0, 0));
        }
        let cleared_tick = cleared_at.expect("tanks must genuinely shoot out every 2026 block");
        assert!(
            cleared_tick < 600,
            "all 2026 blocks should be shot out briskly (cleared at tick {cleared_tick})"
        );
        assert!(saw_shells, "allied tanks must fire shells at 2026");
        assert!(saw_blasts, "shells must detonate on 2026");
        assert!(saw_new_year_rolling, "2027 must roll in mechanically");
        assert!(saw_new_year_locked, "2027 must lock solidly in gold");
        assert_eq!(marquee_starts, 1, "marquee banner must scroll exactly once");
        assert_eq!(saw_marquee_text.as_deref(), Some("2027, AHH YEAHHH!"));
        assert!(
            saw_live_after_marquee,
            "live time must return cleanly after the single marquee scroll"
        );
        assert!(saw_tanks_gone, "tanks must beam out cleanly after salute");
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
            counting_sheep: false,
            calendar: false,
            night_sky: false,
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
            for tick in 0..TOTAL_TICKS + 5 {
                ClockScenario::step(&mut state, &[], STEP_DT);
                if matches!(tick, 60 | 300 | 660 | 950 | 1250 | 2800) {
                    let _ = ClockScenario::render_frame(&state);
                }
            }
            assert_eq!(state.event_kind(), None);
        }
    }

    #[test]
    fn fireworks_and_fountains_clip_strictly_above_floor_and_emit_falling_particles() {
        use engine_common::RenderPrimitive;

        let july = ClockDate::new(2026, 7, 10).unwrap();
        let mut saw_willow = false;
        let mut saw_glitter = false;
        let mut saw_crackle = false;
        let mut saw_falling_ember = false;

        for aspect in [16.0 / 9.0, 1200.0 / 300.0] {
            let mut state = dated_clock(
                ClockReading::new(23, 59, 50).unwrap().with_date(july),
                ClockEventProfile::Off,
                aspect,
                99,
            );
            ClockScenario::step(
                &mut state,
                &[ClockAction::preview_event(ClockEventKind::NewYear)],
                Duration::ZERO,
            );
            let layout = Layout::new(state.aspect_ratio());
            let min_x = layout.bounds_min.x + layout.frame_width - 0.05;
            let max_x = layout.bounds_max.x - layout.frame_width + 0.05;
            let min_y = layout.floor_y - 0.05;
            let max_y = layout.canopy_y + 0.05;

            for tick in 0..TOTAL_TICKS {
                ClockScenario::step(&mut state, &[], STEP_DT);
                if let Some(crate::events::ActiveEvent::NewYear(ev)) = &state.active_event {
                    for s in &ev.sparks {
                        match s.kind {
                            SparkKind::Willow => saw_willow = true,
                            SparkKind::Glitter => saw_glitter = true,
                            SparkKind::Crackle => saw_crackle = true,
                            SparkKind::Burst => {}
                        }
                        if s.vel.y < -4.0
                            && matches!(s.kind, SparkKind::Willow | SparkKind::Glitter)
                        {
                            saw_falling_ember = true;
                        }
                    }
                    // Check countdown rings/fountains, rocket launches, demolition, and finale bursts.
                    if tick.is_multiple_of(20)
                        || (420..=610).contains(&tick) && tick.is_multiple_of(5)
                        || (2700..=3050).contains(&tick) && tick.is_multiple_of(8)
                    {
                        let mut frame = engine_common::RenderFrame::default();
                        if ev.stage == Stage::Countdown {
                            crate::render::new_year::render_face(&mut frame, &state, ev, layout);
                        }
                        crate::render::new_year::render_fireworks(&mut frame, ev, layout);
                        for layer in &frame.layers {
                            if layer.z != crate::render::SHOT_LAYER
                                && layer.z != crate::render::GLOW_LAYER
                            {
                                continue;
                            }
                            for prim in &layer.primitives {
                                match prim {
                                    RenderPrimitive::Line(line) => {
                                        let pad = line.stroke.width * 0.5;
                                        for pt in [line.start, line.end] {
                                            assert!(
                                                pt.y - pad >= min_y
                                                    && pt.y + pad <= max_y
                                                    && pt.x - pad >= min_x
                                                    && pt.x + pad <= max_x,
                                                "aspect {aspect} tick {tick} layer {}: line ({}, {}, w={}) escaped room bounds [{min_x}..{max_x}] x [{min_y}..{max_y}]",
                                                layer.z,
                                                pt.x,
                                                pt.y,
                                                line.stroke.width
                                            );
                                        }
                                    }
                                    RenderPrimitive::Circle(circle) => {
                                        assert!(
                                            circle.center.y - circle.radius >= min_y
                                                && circle.center.y + circle.radius <= max_y
                                                && circle.center.x - circle.radius >= min_x
                                                && circle.center.x + circle.radius <= max_x,
                                            "aspect {aspect} tick {tick} layer {}: circle ({}, {}, r={}) escaped room bounds [{min_x}..{max_x}] x [{min_y}..{max_y}]",
                                            layer.z,
                                            circle.center.x,
                                            circle.center.y,
                                            circle.radius
                                        );
                                    }
                                    RenderPrimitive::Polygon(poly) => {
                                        let pad = poly.stroke.map_or(0.0, |s| s.width * 0.5);
                                        for pt in &poly.points {
                                            assert!(
                                                pt.y - pad >= min_y
                                                    && pt.y + pad <= max_y
                                                    && pt.x - pad >= min_x
                                                    && pt.x + pad <= max_x,
                                                "aspect {aspect} tick {tick} layer {}: polygon ({}, {}, pad={pad}) escaped room bounds [{min_x}..{max_x}] x [{min_y}..{max_y}]",
                                                layer.z,
                                                pt.x,
                                                pt.y
                                            );
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(saw_willow, "fireworks must emit weeping willow streamers");
        assert!(saw_glitter, "fireworks must emit falling glitter rain");
        assert!(saw_crackle, "fireworks must emit crackling stars");
        assert!(
            saw_falling_ember,
            "willow and glitter particles must genuinely cascade downward"
        );
    }

    #[test]
    fn new_year_suppresses_invisible_digit_surfaces_and_crow_perches_until_live_time_returns() {
        let nye = ClockDate::new(2026, 12, 31).unwrap();
        let mut state = dated_clock(
            ClockReading::new(23, 59, 50).unwrap().with_date(nye),
            ClockEventProfile::Off,
            16.0 / 9.0,
            42,
        );
        assert!(!state.digit_surfaces().is_empty());

        // Starting New Year retires anchored digit surfaces so nothing perches on invisible air.
        ClockScenario::step(
            &mut state,
            &[ClockAction::preview_event(ClockEventKind::NewYear)],
            Duration::ZERO,
        );
        assert!(
            state.digit_surfaces().is_empty(),
            "New Year must suppress anchored digit surfaces while replacing the face"
        );
        crate::digit_surface_tests::assert_face_agreement(&state, "new year start");

        // Invite a Crow during countdown and verify it never perches on a hidden digit cell.
        ClockScenario::step(
            &mut state,
            &[ClockAction::preview_event(ClockEventKind::Crow)],
            Duration::ZERO,
        );
        let mut saw_live_surfaces_restored = false;
        for tick in 0..(TOTAL_TICKS + 10) {
            ClockScenario::step(&mut state, &[], STEP_DT);
            if tick.is_multiple_of(120) {
                crate::digit_surface_tests::assert_face_agreement(
                    &state,
                    &format!("new year tick {tick}"),
                );
            }
            if let Some(crate::events::ActiveEvent::NewYear(ev)) = &state.active_event {
                if ev.owns_face() {
                    assert!(
                        state.digit_surfaces().is_empty(),
                        "anchored surfaces must stay suppressed while New Year owns the face"
                    );
                    assert!(
                        state
                            .crow_states()
                            .iter()
                            .all(|c| c.phase != engine_common::ClockCrowPhase::Perched),
                        "a crow must never perch on invisible clock digits during New Year"
                    );
                } else if !state.digit_surfaces().is_empty() {
                    saw_live_surfaces_restored = true;
                }
            }
        }
        assert!(
            saw_live_surfaces_restored,
            "live anchored digit surfaces must be restored once the marquee completes"
        );
        assert!(
            !state.digit_surfaces().is_empty(),
            "anchored surfaces must remain live after New Year finishes"
        );
        crate::digit_surface_tests::assert_face_agreement(&state, "new year complete");
    }

    #[test]
    fn live_countdown_reconciles_clock_corrections_lost_time_and_manual_trigger_cooldown() {
        let nye = ClockDate::new(2026, 12, 31).unwrap();
        let nyd = ClockDate::new(2027, 1, 1).unwrap();

        // 1) Backward correction from 23:59:57 -> 22:59:57 cancels cleanly with zero false fireworks.
        let mut back = dated_clock(
            ClockReading::new(23, 59, 57).unwrap().with_date(nye),
            ClockEventProfile::Calm,
            16.0 / 9.0,
            7,
        );
        ClockScenario::step(&mut back, &[], STEP_DT);
        assert_eq!(back.event_kind(), Some(ClockEventKind::NewYear));
        assert_eq!(back.event_phase(), Some(EventPhase::Warning));
        ClockScenario::step(
            &mut back,
            &[ClockAction::set_reading(
                ClockReading::new(22, 59, 57).unwrap().with_date(nye),
            )],
            Duration::ZERO,
        );
        assert_eq!(
            back.event_kind(),
            None,
            "backward clock correction outside NYE window must cancel stale countdown"
        );
        for _ in 0..900 {
            ClockScenario::step(&mut back, &[], STEP_DT);
            assert_ne!(
                back.event_kind(),
                Some(ClockEventKind::NewYear),
                "stale countdown must not launch false fireworks an hour early"
            );
        }

        // 2) Pausing during countdown and syncing forward past catch-up (00:10:00) cancels cleanly.
        let mut fwd = dated_clock(
            ClockReading::new(23, 59, 55).unwrap().with_date(nye),
            ClockEventProfile::Calm,
            16.0 / 9.0,
            7,
        );
        ClockScenario::step(&mut fwd, &[], STEP_DT);
        assert_eq!(fwd.event_kind(), Some(ClockEventKind::NewYear));
        ClockScenario::step(
            &mut fwd,
            &[ClockAction::set_reading(
                ClockReading::new(0, 10, 0).unwrap().with_date(nyd),
            )],
            Duration::ZERO,
        );
        assert_eq!(
            fwd.event_kind(),
            None,
            "syncing forward past the Jan 1 catch-up window must cancel stale countdown"
        );

        // 3) Losing time at 23:59:55 and regaining trusted time at 00:00:01 STILL celebrates midnight!
        let mut lost = dated_clock(
            ClockReading::new(23, 59, 55).unwrap().with_date(nye),
            ClockEventProfile::Calm,
            16.0 / 9.0,
            7,
        );
        ClockScenario::step(&mut lost, &[], STEP_DT);
        assert_eq!(lost.event_kind(), Some(ClockEventKind::NewYear));
        ClockScenario::step(
            &mut lost,
            &[ClockAction::set_time_unknown()],
            Duration::ZERO,
        );
        assert_eq!(lost.event_kind(), None);
        ClockScenario::step(
            &mut lost,
            &[ClockAction::set_reading(
                ClockReading::new(0, 0, 1).unwrap().with_date(nyd),
            )],
            STEP_DT,
        );
        assert_eq!(
            lost.event_kind(),
            Some(ClockEventKind::NewYear),
            "regaining trusted time at Jan 1 00:00:01 after unknown-time abort must still celebrate"
        );
        assert_eq!(lost.event_phase(), Some(EventPhase::Presenting));

        // 4) Manual CLI trigger on Jan 1 00:01 runs the full countdown preview and respects cooldown.
        let mut manual = dated_clock(
            ClockReading::new(0, 1, 0).unwrap().with_date(nyd),
            ClockEventProfile::Calm,
            16.0 / 9.0,
            7,
        );
        ClockScenario::step(
            &mut manual,
            &[ClockAction::trigger_event(ClockEventKind::NewYear)],
            Duration::ZERO,
        );
        assert_eq!(manual.event_kind(), Some(ClockEventKind::NewYear));
        assert_eq!(
            manual.event_phase(),
            Some(EventPhase::Warning),
            "manual trigger on Jan 1 must run the advertised countdown preview"
        );
        for _ in 0..(TOTAL_TICKS + 10) {
            ClockScenario::step(&mut manual, &[], STEP_DT);
        }
        assert_eq!(
            manual.event_kind(),
            None,
            "automatic calendar admission must respect cooldown after a manual preview finishes"
        );
    }
}
