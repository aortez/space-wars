//! New Year's Eve 10-second countdown and midnight fireworks celebration.
//!
//! On December 31 at `23:59:30–49`, ordinary periodic events hold off so the
//! room clears cleanly for the finale. At `23:59:50` (or on any date via manual
//! preview), the face switches to a pulsing 10-second countdown (`10..1`) with
//! anticipatory floor spark fountains on `3..1`. At midnight (`Jan 1 00:00:00`),
//! the digits reveal the new year (for example `2027`) in champagne gold while
//! a 40-second multi-salvo fireworks show erupts across the cabinet, then
//! cross-fade smoothly back to live `00:00` time as the finale concludes.

use std::f32::consts::TAU;

use engine_core::Vec2;
use rand::{Rng, SeedableRng, rngs::StdRng};

use super::{EventPhase, FIXED_HZ};
use crate::{ClockReading, layout::Layout};

/// 10-second countdown (`Warning` phase).
pub const COUNTDOWN_TICKS: u64 = 10 * FIXED_HZ as u64;
/// 40-second midnight year reveal + fireworks show (`Presenting` phase).
pub const SHOW_TICKS: u64 = 40 * FIXED_HZ as u64;
/// Total bounded duration for catalog and preview runs (50 seconds).
pub const TOTAL_TICKS: u64 = COUNTDOWN_TICKS + SHOW_TICKS;
/// Minimum reuse delay between automatic runs.
pub const REUSE_TICKS: u64 = 60 * FIXED_HZ as u64;
/// Duration of the celebratory 4-digit year display (e.g. `2027`) after midnight.
pub const YEAR_REVEAL_TICKS: u64 = 330; // 5.5 s
/// Duration of the cross-fade from the year digits back to live `00:00`.
pub const YEAR_FADE_TICKS: u64 = 60; // 1.0 s

const DT: f32 = 1.0 / FIXED_HZ as f32;
const GRAVITY: f32 = 11.5;
const MAX_ROCKETS: usize = 12;
const MAX_SPARKS: usize = 320;
const MAX_FLASHES: usize = 8;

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

/// One glowing firework ember or fountain spark.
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

/// Active New Year's Eve countdown and fireworks event.
pub(crate) struct NewYearEvent {
    layout: Layout,
    rng: StdRng,
    pub stage: Stage,
    pub stage_tick: u64,
    /// Target calendar year celebrated at midnight (e.g. `2027`).
    pub target_year: u16,
    /// True when synchronized directly to live `Dec 31 23:59:50..59` readings.
    live_sync: bool,
    /// Current countdown digit (`10..=1`) during `Stage::Countdown`.
    pub countdown_number: u8,
    /// Ticks elapsed since `countdown_number` last changed (drives pulse ring).
    pub beat_tick: u16,
    /// Next show tick scheduled to fire a choreographed salvo.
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
    ///   countdown (`10..1`) followed by the 40-second year reveal & fireworks.
    /// - When triggered live on `Dec 31 23:59:50..59`, syncs the countdown to
    ///   the host clock's live seconds until `Jan 1 00:00:00`.
    /// - When triggered live on `Jan 1 00:00:00..00:05:59`, jumps straight into
    ///   the midnight year reveal and fireworks show.
    pub(crate) fn new(
        layout: Layout,
        seed: u64,
        reading: Option<ClockReading>,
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

        let mut event = Self {
            layout,
            rng,
            stage,
            stage_tick: 0,
            target_year,
            live_sync,
            countdown_number,
            beat_tick: 0,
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

    /// True while this event draws its own custom face (countdown digits or the
    /// celebratory 4-digit year reveal) instead of the ordinary `HH:MM` segments.
    pub(crate) fn owns_face(&self) -> bool {
        self.stage == Stage::Countdown || self.stage_tick < YEAR_REVEAL_TICKS + YEAR_FADE_TICKS
    }

    /// Blend factor `1.0` = showing the 4-digit year (`2027`), `0.0` = normal `HH:MM`.
    pub(crate) fn year_reveal_blend(&self) -> f32 {
        if self.stage != Stage::Show {
            return 0.0;
        }
        if self.stage_tick < YEAR_REVEAL_TICKS {
            1.0
        } else if self.stage_tick < YEAR_REVEAL_TICKS + YEAR_FADE_TICKS {
            let u = (self.stage_tick - YEAR_REVEAL_TICKS) as f32 / YEAR_FADE_TICKS as f32;
            1.0 - smoothstep(u)
        } else {
            0.0
        }
    }

    /// Four decimal digits of `target_year` (e.g. `2027 -> [Some(2), Some(0), Some(2), Some(7)]`).
    pub(crate) fn year_digits(&self) -> [Option<u8>; 4] {
        let y = self.target_year % 10_000;
        [
            Some(((y / 1000) % 10) as u8),
            Some(((y / 100) % 10) as u8),
            Some(((y / 10) % 10) as u8),
            Some((y % 10) as u8),
        ]
    }

    /// Keep live NYE countdown aligned with host-supplied clock readings.
    pub(crate) fn sync_reading(&mut self, reading: ClockReading) {
        if !self.live_sync || self.stage != Stage::Countdown {
            return;
        }
        if let Some((year, is_countdown)) = trigger_window(reading) {
            if !is_countdown {
                self.target_year = year;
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
                if self.stage_tick >= self.next_salvo_tick && self.stage_tick < SHOW_TICKS - 240 {
                    self.fire_scheduled_salvo();
                }
                self.stage_tick += 1;
                self.stage_tick >= SHOW_TICKS
            }
        }
    }

    fn begin_midnight_show(&mut self) {
        self.stage = Stage::Show;
        self.stage_tick = 0;
        self.countdown_number = 0;
        self.beat_tick = 0;
        self.midnight_flash = 1.0;
        self.salvo_index = 0;
        self.next_salvo_tick = 75;

        // Opening triple-salvo fan right at the stroke of midnight!
        self.launch_fan(&[
            (-0.32, BurstKind::Chrysanthemum, BurstPalette::ChampagneGold),
            (0.0, BurstKind::DoubleRing, BurstPalette::RubyCrimson),
            (0.32, BurstKind::Willow, BurstPalette::ElectricCyan),
        ]);
        // Celebrate with a celebratory champagne flash behind the year digits.
        self.push_flash(
            Vec2::new(0.0, self.layout.face_origin.y + self.layout.pitch * 4.5),
            self.layout.pitch * 12.0,
            42,
            BurstPalette::ChampagneGold,
        );
    }

    fn fire_scheduled_salvo(&mut self) {
        let t = self.stage_tick;
        let idx = self.salvo_index;
        self.salvo_index += 1;

        let finale_start = SHOW_TICKS - 660; // last 11 s -> rapid finale for 7 s, then 4 s fade
        let climax_tick = SHOW_TICKS - 300; // synchronized grand climax at 35 s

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
        // Aim bursts into the scenic upper/mid zone framing the clock face.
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
        let offset = (width * 0.28).min(36.0);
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
        // Advance rockets and trigger bursts when their fuses burn out.
        let mut detonated = Vec::new();
        let mut i = 0;
        while i < self.rockets.len() {
            let r = &mut self.rockets[i];
            r.prev = r.pos;
            r.vel.y -= GRAVITY * DT;
            r.pos += r.vel * DT;
            r.fuse = r.fuse.saturating_sub(1);

            // Emit subtle golden tail spark behind climbing rocket.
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

        // Advance sparks with realistic drag + gravity.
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

        // Advance radial sky flashes.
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
                // Outer primary ring + contrasting inner ring.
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
                // Graceful long-drifting golden weeping trails.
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
                        size: 0.35,
                        seed,
                    });
                }
            }
            BurstKind::Palm => {
                // 9 bold sweeping arms with multiple beads along each frond.
                let arms = 9usize;
                let phase: f32 = self.rng.random_range(0.0..TAU);
                for arm in 0..arms {
                    let a = phase + (arm as f32 / arms as f32) * TAU;
                    let dir = Vec2::new(libm::cosf(a), libm::sinf(a));
                    for bead in 0..3 {
                        let speed = (19.0 + bead as f32 * 7.6) * scale;
                        let life = self.rng.random_range(54..=74);
                        let seed = self.rng.random();
                        self.push_spark(Spark {
                            pos: origin,
                            prev: origin,
                            vel: dir * speed,
                            age: 0,
                            life,
                            drag: 0.958,
                            gravity_scale: 0.85,
                            palette: rocket.palette,
                            secondary: bead == 2,
                            crackle: bead == 2,
                            size: 0.32 + bead as f32 * 0.07,
                            seed,
                        });
                    }
                }
            }
            BurstKind::CracklePeony => {
                let count = 30usize;
                for i in 0..count {
                    let a = (i as f32 / count as f32) * TAU + self.rng.random_range(-0.12..=0.12);
                    let speed = self.rng.random_range(15.0..=36.0) * scale;
                    let life = self.rng.random_range(46..=68);
                    let seed = self.rng.random();
                    self.push_spark(Spark {
                        pos: origin,
                        prev: origin,
                        vel: Vec2::new(libm::cosf(a) * speed, libm::sinf(a) * speed),
                        age: 0,
                        life,
                        drag: 0.956,
                        gravity_scale: 0.55,
                        palette: if i % 3 == 0 {
                            rocket.accent
                        } else {
                            rocket.palette
                        },
                        secondary: i % 3 == 0,
                        crackle: true,
                        size: 0.36,
                        seed,
                    });
                }
            }
        }
    }

    fn push_spark(&mut self, spark: Spark) {
        if self.sparks.len() < MAX_SPARKS {
            self.sparks.push(spark);
        } else {
            // Recycle the oldest spark so finale bursts stay lush and bounded.
            if let Some((oldest_idx, _)) = self.sparks.iter().enumerate().max_by_key(|(_, s)| s.age)
            {
                self.sparks[oldest_idx] = spark;
            }
        }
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
    fn nye_live_countdown_syncs_to_midnight_reveals_year_and_fires_once_per_year() {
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

        // At 23:59:50 New Year's countdown starts automatically at 10!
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
            }
            for _ in 0..59 {
                ClockScenario::step(&mut state, &[], STEP_DT);
            }
        }

        // Midnight Jan 1 00:00:00 flips straight into the 2027 reveal & fireworks!
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(0, 0, 0).unwrap().with_date(nyd),
            )],
            STEP_DT,
        );
        assert_eq!(state.event_kind(), Some(ClockEventKind::NewYear));
        assert_eq!(state.event_phase(), Some(EventPhase::Presenting));
        if let Some(crate::events::ActiveEvent::NewYear(ev)) = &state.active_event {
            assert_eq!(ev.year_digits(), [Some(2), Some(0), Some(2), Some(7)]);
            assert!(!ev.rockets.is_empty());
        }

        // Run through the entire 40s fireworks show, confirming particles stay bounded.
        let mut saw_sparks = false;
        for _ in 0..SHOW_TICKS + 10 {
            ClockScenario::step(&mut state, &[], STEP_DT);
            if let Some(crate::events::ActiveEvent::NewYear(ev)) = &state.active_event {
                assert!(ev.rockets.len() <= MAX_ROCKETS);
                assert!(ev.sparks.len() <= MAX_SPARKS);
                assert!(ev.flashes.len() <= MAX_FLASHES);
                saw_sparks |= !ev.sparks.is_empty();
            }
        }
        assert!(saw_sparks, "fireworks must burst into sparks");
        assert_eq!(state.event_kind(), None);
        assert_eq!((state.body_count(), state.collider_count()), (0, 0));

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
    fn preview_runs_full_countdown_and_fireworks_across_all_five_shapes_and_never_fires_in_july() {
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
            // Sample frames during countdown, year reveal, and fireworks.
            for tick in 0..TOTAL_TICKS + 5 {
                ClockScenario::step(&mut state, &[], STEP_DT);
                if tick == 60 || tick == 660 || tick == 1200 || tick == 2760 {
                    let _ = ClockScenario::render_frame(&state);
                }
            }
            assert_eq!(state.event_kind(), None);
        }
    }
}
