//! Night Sky appearance event: a twinkling multi-tier starfield, silky
//! undulating Aurora Borealis curtains, and shooting stars / bolide meteors
//! with ionized wake embers drifting under Spacewars' standard gravity.
//!
//! Purely visual (`EventEffect::Appearance`): owns zero physics bodies,
//! claims no floor or arena slots, leaves the live clock digits and
//! `DigitSurface`s intact, and works both when the time is unknown and
//! alongside visiting characters.

use std::collections::VecDeque;
use std::f32::consts::TAU;

use engine_common::ClockNightSkyState;
use engine_core::Vec2;
use rand::{Rng, SeedableRng, rngs::StdRng};

use crate::{
    events::{EventPhase, FIXED_HZ},
    layout::Layout,
    presentation::{Bounds, effects::smoothstep},
};

/// Smooth starfield and aurora unfurling (2.5 s).
pub const ARRIVE_TICKS: u64 = 150;
/// Full celestial show with aurora curtains and meteor shower (26.5 s).
pub const PRESENT_TICKS: u64 = 1590;
/// Gentle aurora and starlight fade back into the midnight wall (3.0 s).
pub const LEAVE_TICKS: u64 = 180;
/// Total duration of a Night Sky visit (32.0 s).
pub const NIGHT_SKY_TICKS: u64 = ARRIVE_TICKS + PRESENT_TICKS + LEAVE_TICKS;
/// Automatic reuse cooldown (45 s).
pub const REUSE_TICKS: u64 = 45 * FIXED_HZ as u64;

/// Stratified starfield grid (`8 × 7 = 56` stars across the sky).
const STAR_COLS: usize = 8;
const STAR_ROWS: usize = 7;
pub const STAR_COUNT: usize = STAR_COLS * STAR_ROWS;

/// Bounded FIFO cap on live bolide wake embers.
const MAX_WAKE_EMBERS: usize = 64;
const DT: f32 = 1.0 / FIXED_HZ as f32;
/// High aerodynamic drag (`1/s`) so microscopic ionized meteor embers drift
/// gently downward under `engine_rapier::SURFACE_GRAVITY` instead of plunging
/// like heavy debris.
const EMBER_DRAG: f32 = 5.4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StarTier {
    Dust,
    Mid,
    Jewel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StarTint {
    Diamond,
    IceCyan,
    Sapphire,
    Champagne,
    PaleRose,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Star {
    /// Normalized coordinates inside the interior sky rectangle `[0, 1] × [0, 1]`.
    pub nx: f32,
    pub ny: f32,
    pub tier: StarTier,
    pub tint: StarTint,
    /// Radius multiplier in `layout.room_unit()` units.
    pub size: f32,
    pub twinkle_speed: f32,
    pub twinkle_phase: f32,
    /// Fraction of `ARRIVE_TICKS` at which this star begins fading in.
    pub arrive_delay: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MeteorKind {
    SilverCyan,
    WarmGold,
    BolideEmerald,
    BolideChampagne,
}

impl MeteorKind {
    pub(crate) const fn is_bolide(self) -> bool {
        matches!(self, Self::BolideEmerald | Self::BolideChampagne)
    }
}

#[derive(Debug, Clone, Copy)]
struct PlannedMeteor {
    spawn_tick: u64,
    kind: MeteorKind,
    start_n: Vec2,
    end_n: Vec2,
    duration_ticks: u16,
    tail_fraction: f32,
    ember_seed: u64,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ActiveMeteor {
    pub kind: MeteorKind,
    pub start_n: Vec2,
    pub end_n: Vec2,
    pub age: u16,
    pub duration_ticks: u16,
    pub tail_fraction: f32,
    ember_seed: u64,
    embers_emitted: u8,
}

/// Hermite smoothstep remapped from `[edge0, edge1]` to `[0, 1]`.
pub(crate) fn smooth_band(edge0: f32, edge1: f32, x: f32) -> f32 {
    if (edge1 - edge0).abs() <= f32::EPSILON {
        return f32::from(x >= edge1);
    }
    smoothstep((x - edge0) / (edge1 - edge0))
}

impl ActiveMeteor {
    pub(crate) fn progress(self) -> f32 {
        (f32::from(self.age) / f32::from(self.duration_ticks.max(1))).clamp(0.0, 1.0)
    }

    /// Position along the trajectory in normalized sky coordinates, with a
    /// subtle ballistic deceleration in the upper atmosphere.
    pub(crate) fn normalized_pos(self, t: f32) -> Vec2 {
        let eased = 1.0 - (1.0 - t) * (1.0 - t) * 0.22 - (1.0 - t) * 0.78;
        self.start_n + (self.end_n - self.start_n) * eased.clamp(0.0, 1.0)
    }

    /// Luminous intensity envelope `[0, 1]`, plus a bright mid-flight
    /// atmospheric ionization flare for bolide fireballs.
    pub(crate) fn intensity(self) -> (f32, f32) {
        let t = self.progress();
        let entry = smooth_band(0.0, 0.14, t);
        let fade = 1.0 - smooth_band(0.68, 1.0, t);
        let base = (entry * fade).clamp(0.0, 1.0);
        let flare = if self.kind.is_bolide() {
            let d = (t - 0.54) / 0.16;
            libm::expf(-d * d)
        } else {
            0.0
        };
        (base, flare)
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct WakeEmber {
    /// World position in meters (Spacewars world scale).
    pub pos: Vec2,
    pub vel: Vec2,
    pub age: u16,
    pub life: u16,
    pub kind: MeteorKind,
    pub seed: u16,
    pub radius_units: f32,
}

pub(crate) struct NightSkyEvent {
    pub tick: u64,
    layout: Layout,
    pub stars: Vec<Star>,
    planned: Vec<PlannedMeteor>,
    next_planned: usize,
    pub meteors: Vec<ActiveMeteor>,
    pub embers: VecDeque<WakeEmber>,
    pub meteors_seen: u32,
    pub bolides_seen: u32,
    /// Per-visit randomized phase offsets so each aurora unfurls uniquely.
    pub aurora_phase: [f32; 4],
    pub hue_bias: f32,
}

/// Interior cabinet sky rectangle strictly inside the wooden frame, floor, and
/// canopy.
pub(crate) fn sky_bounds(layout: Layout) -> Bounds {
    Bounds {
        min: Vec2::new(layout.bounds_min.x + layout.frame_width, layout.floor_y),
        max: Vec2::new(layout.bounds_max.x - layout.frame_width, layout.canopy_y),
    }
}

/// Converts normalized sky coordinates `[0, 1] × [0, 1]` to world meters inside
/// `bounds`.
pub(crate) fn sky_point(bounds: Bounds, norm: Vec2) -> Vec2 {
    Vec2::new(
        bounds.min.x + (bounds.max.x - bounds.min.x) * norm.x,
        bounds.min.y + (bounds.max.y - bounds.min.y) * norm.y,
    )
}

impl NightSkyEvent {
    pub fn new(layout: Layout, seed: u64) -> Self {
        let mut rng = StdRng::seed_from_u64(seed ^ 0x4E49_4748_5453_4B59);
        let stars = build_starfield(&mut rng);
        let planned = build_meteor_schedule(&mut rng);
        let aurora_phase = [
            rng.random_range(0.0..TAU),
            rng.random_range(0.0..TAU),
            rng.random_range(0.0..TAU),
            rng.random_range(0.0..TAU),
        ];
        let hue_bias = rng.random_range(0.0..1.0);
        Self {
            tick: 0,
            layout,
            stars,
            planned,
            next_planned: 0,
            meteors: Vec::with_capacity(6),
            embers: VecDeque::with_capacity(MAX_WAKE_EMBERS),
            meteors_seen: 0,
            bolides_seen: 0,
            aurora_phase,
            hue_bias,
        }
    }

    pub fn phase(&self) -> EventPhase {
        if self.tick < ARRIVE_TICKS {
            EventPhase::Arriving
        } else if self.tick < ARRIVE_TICKS + PRESENT_TICKS {
            EventPhase::Presenting
        } else {
            EventPhase::Leaving
        }
    }

    pub fn phase_tick(&self) -> u64 {
        if self.tick < ARRIVE_TICKS {
            self.tick
        } else if self.tick < ARRIVE_TICKS + PRESENT_TICKS {
            self.tick - ARRIVE_TICKS
        } else {
            self.tick - (ARRIVE_TICKS + PRESENT_TICKS)
        }
    }

    /// Overall starfield visibility `[0, 1]`: stars shimmer in promptly during
    /// `Arriving` and linger slightly past the aurora fade during `Leaving`.
    pub fn star_visibility(&self) -> f32 {
        if self.tick < ARRIVE_TICKS {
            smooth_band(0.0, 0.85, self.tick as f32 / ARRIVE_TICKS as f32)
        } else if self.tick < ARRIVE_TICKS + PRESENT_TICKS {
            1.0
        } else {
            let t = (self.tick - ARRIVE_TICKS - PRESENT_TICKS) as f32 / LEAVE_TICKS as f32;
            1.0 - smooth_band(0.18, 1.0, t)
        }
    }

    /// Aurora Borealis curtain visibility `[0, 1]`: unfurls gracefully right
    /// after the first stars appear and dissolves serenely before the stars go.
    pub fn aurora_visibility(&self) -> f32 {
        if self.tick < ARRIVE_TICKS {
            smooth_band(0.14, 1.0, self.tick as f32 / ARRIVE_TICKS as f32)
        } else if self.tick < ARRIVE_TICKS + PRESENT_TICKS {
            1.0
        } else {
            let t = (self.tick - ARRIVE_TICKS - PRESENT_TICKS) as f32 / LEAVE_TICKS as f32;
            1.0 - smooth_band(0.0, 0.84, t)
        }
    }

    /// Overall combined effect strength `[0, 1]`, reported in diagnostics.
    pub fn strength(&self) -> f32 {
        self.star_visibility().max(self.aurora_visibility())
    }

    pub fn diagnostics(&self) -> ClockNightSkyState {
        ClockNightSkyState {
            ticks: self.tick,
            strength_milli: (self.strength() * 1000.0).round().clamp(0.0, 1000.0) as u32,
            star_count: self.stars.len() as u32,
            active_meteors: self.meteors.len() as u32,
            meteors_seen: self.meteors_seen,
            bolides_seen: self.bolides_seen,
            wake_embers: self.embers.len() as u32,
        }
    }

    pub fn step(&mut self, layout: Layout) -> bool {
        self.layout = layout;
        self.tick += 1;

        // Spawn scheduled meteors whose tick has arrived.
        while let Some(plan) = self.planned.get(self.next_planned).copied() {
            if plan.spawn_tick > self.tick {
                break;
            }
            self.next_planned += 1;
            self.meteors_seen += 1;
            if plan.kind.is_bolide() {
                self.bolides_seen += 1;
            }
            self.meteors.push(ActiveMeteor {
                kind: plan.kind,
                start_n: plan.start_n,
                end_n: plan.end_n,
                age: 0,
                duration_ticks: plan.duration_ticks,
                tail_fraction: plan.tail_fraction,
                ember_seed: plan.ember_seed,
                embers_emitted: 0,
            });
        }

        // Advance active meteors and shed ionized wake embers from bolides.
        let bounds = sky_bounds(self.layout);
        let mut new_embers = Vec::new();
        for meteor in &mut self.meteors {
            meteor.age = meteor.age.saturating_add(1);
            if meteor.kind.is_bolide() {
                let t = meteor.progress();
                // Emit 16 glowing wake embers across the incandescent middle arc.
                let target_emitted = if (0.12..=0.84).contains(&t) {
                    (((t - 0.12) / 0.72) * 16.0).floor() as u8
                } else if t > 0.84 {
                    16
                } else {
                    0
                };
                while meteor.embers_emitted < target_emitted {
                    let idx = u64::from(meteor.embers_emitted);
                    meteor.embers_emitted += 1;
                    let pos = sky_point(bounds, meteor.normalized_pos(t));
                    let start_w = sky_point(bounds, meteor.start_n);
                    let end_w = sky_point(bounds, meteor.end_n);
                    let dir = (end_w - start_w).normalized();
                    let perp = Vec2::new(-dir.y, dir.x);
                    let u1 = hash_unit(meteor.ember_seed, idx * 3 + 1);
                    let u2 = hash_unit(meteor.ember_seed, idx * 3 + 2);
                    let u3 = hash_unit(meteor.ember_seed, idx * 3 + 3);
                    let lateral = (u1 - 0.5) * 12.0;
                    let drift_along = 3.5 + u2 * 7.5;
                    let vel = dir * drift_along + perp * lateral + Vec2::new(0.0, 2.2 * u3);
                    new_embers.push(WakeEmber {
                        pos,
                        vel,
                        age: 0,
                        life: 44 + (u3 * 34.0) as u16,
                        kind: meteor.kind,
                        seed: ((meteor.ember_seed ^ idx.wrapping_mul(251)) & 0xFFFF) as u16,
                        radius_units: 1.9 + u2 * 1.4,
                    });
                }
            }
        }
        self.meteors.retain(|m| m.age < m.duration_ticks);

        for ember in new_embers {
            if self.embers.len() >= MAX_WAKE_EMBERS {
                self.embers.pop_front();
            }
            self.embers.push_back(ember);
        }

        // Advance wake embers under Spacewars' universal surface gravity with
        // strong upper-atmosphere drag.
        let drag = libm::expf(-EMBER_DRAG * DT);
        for ember in &mut self.embers {
            ember.age = ember.age.saturating_add(1);
            ember.vel.y -= engine_rapier::SURFACE_GRAVITY * DT;
            ember.vel *= drag;
            ember.pos += ember.vel * DT;
        }
        self.embers
            .retain(|e| e.age < e.life && e.pos.y >= bounds.min.y);

        self.tick >= NIGHT_SKY_TICKS
    }
}

fn hash_unit(seed: u64, index: u64) -> f32 {
    let mut x = seed ^ index.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^= x >> 31;
    (x >> 40) as f32 / (1u64 << 24) as f32
}

fn build_starfield(rng: &mut StdRng) -> Vec<Star> {
    let mut stars = Vec::with_capacity(STAR_COUNT);
    // Pick 8 well-spaced jewel star cells (one per column, varied rows) so
    // sparkling 4-point diffraction stars frame the entire sky cleanly.
    let mut jewel_rows = [0usize; STAR_COLS];
    for (col, slot) in jewel_rows.iter_mut().enumerate() {
        *slot = ((col * 3 + rng.random_range(0..=2)) % (STAR_ROWS - 1)) + 1;
    }

    for row in 0..STAR_ROWS {
        for (col, &jewel_row) in jewel_rows.iter().enumerate() {
            let cell_x0 = 0.025 + (col as f32 / STAR_COLS as f32) * 0.95;
            let cell_w = 0.95 / STAR_COLS as f32;
            let cell_y0 = 0.14 + (row as f32 / STAR_ROWS as f32) * 0.78;
            let cell_h = 0.78 / STAR_ROWS as f32;

            let nx = (cell_x0 + rng.random_range(0.14..0.86) * cell_w).clamp(0.03, 0.97);
            let ny = (cell_y0 + rng.random_range(0.14..0.86) * cell_h).clamp(0.14, 0.92);

            let tier = if jewel_row == row {
                StarTier::Jewel
            } else if rng.random_bool(0.32) {
                StarTier::Mid
            } else {
                StarTier::Dust
            };

            let tint = match tier {
                StarTier::Jewel => match rng.random_range(0..4) {
                    0 => StarTint::Diamond,
                    1 => StarTint::Champagne,
                    2 => StarTint::Sapphire,
                    _ => StarTint::PaleRose,
                },
                StarTier::Mid => match rng.random_range(0..4) {
                    0 => StarTint::Diamond,
                    1 => StarTint::IceCyan,
                    2 => StarTint::Champagne,
                    _ => StarTint::Sapphire,
                },
                StarTier::Dust => {
                    if rng.random_bool(0.55) {
                        StarTint::IceCyan
                    } else {
                        StarTint::Diamond
                    }
                }
            };

            let (size, arrive_delay) = match tier {
                StarTier::Jewel => (rng.random_range(2.4..3.1), rng.random_range(0.0..0.22)),
                StarTier::Mid => (rng.random_range(1.75..2.45), rng.random_range(0.12..0.40)),
                StarTier::Dust => (rng.random_range(1.05..1.65), rng.random_range(0.22..0.56)),
            };

            stars.push(Star {
                nx,
                ny,
                tier,
                tint,
                size,
                twinkle_speed: rng.random_range(1.5..4.2),
                twinkle_phase: rng.random_range(0.0..TAU),
                arrive_delay,
            });
        }
    }
    stars
}

fn build_meteor_schedule(rng: &mut StdRng) -> Vec<PlannedMeteor> {
    // Organic cadence across the 26.5 s Presenting window:
    // solo streaks, two synchronized twin pairs, and two dramatic bolide fireballs.
    let flip = rng.random_bool(0.5);
    let dir = |left_to_right: bool| if flip { !left_to_right } else { left_to_right };

    let make_streak = |rng: &mut StdRng,
                       spawn_tick: u64,
                       kind: MeteorKind,
                       left_to_right: bool,
                       high_band: bool|
     -> PlannedMeteor {
        let bolide = kind.is_bolide();
        let span_x: f32 = if bolide {
            rng.random_range(0.50..0.66)
        } else {
            rng.random_range(0.24..0.44)
        };
        let drop_y: f32 = if bolide {
            rng.random_range(0.26..0.38)
        } else {
            rng.random_range(0.15..0.28)
        };
        let start_y: f32 = if high_band {
            rng.random_range(0.76..0.95)
        } else {
            rng.random_range(0.62..0.86)
        };
        let end_y = (start_y - drop_y).max(0.20_f32);
        let (start_x, end_x) = if left_to_right {
            let sx: f32 = rng.random_range(0.04..(0.96 - span_x).max(0.06_f32));
            (sx, (sx + span_x).min(0.97_f32))
        } else {
            let sx: f32 = rng.random_range((0.04 + span_x).min(0.94_f32)..0.96);
            (sx, (sx - span_x).max(0.03_f32))
        };
        let duration_ticks = if bolide {
            rng.random_range(72..=88)
        } else {
            rng.random_range(34..=52)
        };
        let tail_fraction = if bolide {
            rng.random_range(0.36..0.44)
        } else {
            rng.random_range(0.28..0.38)
        };
        PlannedMeteor {
            spawn_tick,
            kind,
            start_n: Vec2::new(start_x, start_y),
            end_n: Vec2::new(end_x, end_y),
            duration_ticks,
            tail_fraction,
            ember_seed: rng.random(),
        }
    };

    let jitter = |rng: &mut StdRng, base: u64, spread: i64| -> u64 {
        let offset = rng.random_range(-spread..=spread);
        (base as i64 + offset).max(ARRIVE_TICKS as i64 + 10) as u64
    };

    let t0 = jitter(rng, 178, 8);
    let t1 = jitter(rng, 298, 12);
    let pair1_a = jitter(rng, 418, 12);
    let pair1_b = pair1_a + rng.random_range(12..=18);
    let t4 = jitter(rng, 560, 12);
    let bolide1 = jitter(rng, 680, 14);
    let t6 = jitter(rng, 855, 14);
    let t7 = jitter(rng, 975, 14);
    let pair2_a = jitter(rng, 1095, 12);
    let pair2_b = pair2_a + rng.random_range(12..=18);
    let bolide2 = jitter(rng, 1255, 14);
    let t11 = jitter(rng, 1440, 14);
    let t12 = jitter(rng, 1565, 12);
    let t13 = jitter(rng, 1665, 10);

    let mut planned = Vec::with_capacity(14);
    planned.push(make_streak(
        rng,
        t0,
        MeteorKind::SilverCyan,
        dir(true),
        true,
    ));
    planned.push(make_streak(
        rng,
        t1,
        MeteorKind::WarmGold,
        dir(false),
        false,
    ));

    // Twin pair #1: closely parallel streaks across the upper sky.
    let lead1 = make_streak(rng, pair1_a, MeteorKind::SilverCyan, dir(true), true);
    let dx1 = if dir(true) { 0.05 } else { -0.05 };
    let mate1 = PlannedMeteor {
        spawn_tick: pair1_b,
        kind: MeteorKind::SilverCyan,
        start_n: Vec2::new(
            (lead1.start_n.x + dx1).clamp(0.03, 0.97),
            (lead1.start_n.y - 0.06).clamp(0.55, 0.95),
        ),
        end_n: Vec2::new(
            (lead1.end_n.x + dx1).clamp(0.03, 0.97),
            (lead1.end_n.y - 0.06).clamp(0.18, 0.85),
        ),
        duration_ticks: lead1.duration_ticks.saturating_sub(4).max(30),
        tail_fraction: lead1.tail_fraction * 0.92,
        ember_seed: rng.random(),
    };
    planned.push(lead1);
    planned.push(mate1);

    planned.push(make_streak(
        rng,
        t4,
        MeteorKind::SilverCyan,
        dir(false),
        true,
    ));
    planned.push(make_streak(
        rng,
        bolide1,
        MeteorKind::BolideEmerald,
        dir(true),
        true,
    ));
    planned.push(make_streak(
        rng,
        t6,
        MeteorKind::WarmGold,
        dir(false),
        false,
    ));
    planned.push(make_streak(
        rng,
        t7,
        MeteorKind::SilverCyan,
        dir(true),
        true,
    ));

    // Twin pair #2: complementary gold + cyan crossing opposite direction.
    let lead2 = make_streak(rng, pair2_a, MeteorKind::WarmGold, dir(false), true);
    let dx2 = if dir(false) { 0.04 } else { -0.04 };
    let mate2 = PlannedMeteor {
        spawn_tick: pair2_b,
        kind: MeteorKind::SilverCyan,
        start_n: Vec2::new(
            (lead2.start_n.x + dx2).clamp(0.03, 0.97),
            (lead2.start_n.y - 0.07).clamp(0.55, 0.95),
        ),
        end_n: Vec2::new(
            (lead2.end_n.x + dx2).clamp(0.03, 0.97),
            (lead2.end_n.y - 0.07).clamp(0.18, 0.85),
        ),
        duration_ticks: lead2.duration_ticks + 4,
        tail_fraction: lead2.tail_fraction,
        ember_seed: rng.random(),
    };
    planned.push(lead2);
    planned.push(mate2);

    planned.push(make_streak(
        rng,
        bolide2,
        MeteorKind::BolideChampagne,
        dir(false),
        true,
    ));
    planned.push(make_streak(
        rng,
        t11,
        MeteorKind::SilverCyan,
        dir(true),
        false,
    ));
    planned.push(make_streak(
        rng,
        t12,
        MeteorKind::WarmGold,
        dir(false),
        true,
    ));
    planned.push(make_streak(
        rng,
        t13,
        MeteorKind::SilverCyan,
        dir(true),
        true,
    ));

    planned.sort_by_key(|m| m.spawn_tick);
    planned
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ClockAction, ClockConfig, ClockDate, ClockReading, ClockScenario, ClockState,
        events::EventSchedule, render::render_frame,
    };
    use engine_common::{
        ClockEventKind, ClockEventProfile, ClockEvents, ClockLifePreset, ClockThemeChoice,
        RenderPrimitive, Scenario,
    };
    use std::time::Duration;

    const TICK: Duration = Duration::from_nanos(16_666_667);

    fn step_ticks(state: &mut ClockState, ticks: u64) {
        for _ in 0..ticks {
            ClockScenario::step(state, &[], TICK);
        }
    }

    #[test]
    fn night_sky_runs_through_all_phases_with_zero_physics_and_completes() {
        let mut state = ClockScenario::init(
            ClockConfig {
                event_profile: ClockEventProfile::Off,
                ..ClockConfig::default()
            },
            7,
        );
        let reading = ClockReading::new(23, 15, 0)
            .unwrap()
            .with_date(ClockDate::new(2026, 12, 24).unwrap());
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(reading),
                ClockAction::preview_event(ClockEventKind::NightSky),
            ],
            Duration::ZERO,
        );
        assert_eq!(state.event_kind(), Some(ClockEventKind::NightSky));
        assert_eq!(state.event_phase(), Some(EventPhase::Arriving));

        let mut saw_presenting = false;
        let mut saw_leaving = false;
        let mut peak_meteors = 0u32;
        let mut peak_embers = 0u32;
        let mut final_seen = 0u32;
        let mut final_bolides = 0u32;

        for _ in 0..NIGHT_SKY_TICKS + 10 {
            ClockScenario::step(&mut state, &[], TICK);
            assert_eq!(
                (state.body_count(), state.collider_count()),
                (0, 0),
                "Night Sky owns no physics"
            );
            if let Some(diag) = state.night_sky_state() {
                peak_meteors = peak_meteors.max(diag.active_meteors);
                peak_embers = peak_embers.max(diag.wake_embers);
                final_seen = final_seen.max(diag.meteors_seen);
                final_bolides = final_bolides.max(diag.bolides_seen);
                assert_eq!(diag.star_count, STAR_COUNT as u32);
                assert!(diag.strength_milli <= 1000);
            }
            match state.event_phase() {
                Some(EventPhase::Presenting) => saw_presenting = true,
                Some(EventPhase::Leaving) => saw_leaving = true,
                None => break,
                _ => {}
            }
        }

        assert!(saw_presenting, "never entered Presenting phase");
        assert!(saw_leaving, "never entered Leaving phase");
        assert_eq!(state.event_kind(), None, "Night Sky did not complete");
        assert!(peak_meteors >= 1, "expected active shooting stars");
        assert!(peak_embers >= 4, "expected bolide wake embers");
        assert_eq!(final_seen, 14, "expected all 14 scheduled meteors");
        assert_eq!(final_bolides, 2, "expected 2 bolide fireballs");
    }

    #[test]
    fn night_sky_runs_when_time_is_unknown_and_leaves_digits_anchored() {
        let mut state = ClockScenario::init(
            ClockConfig {
                event_profile: ClockEventProfile::Off,
                ..ClockConfig::default()
            },
            19,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_time_unknown(),
                ClockAction::preview_event(ClockEventKind::NightSky),
            ],
            Duration::ZERO,
        );
        assert_eq!(state.event_kind(), Some(ClockEventKind::NightSky));
        step_ticks(&mut state, ARRIVE_TICKS + 100);
        assert_eq!(state.event_kind(), Some(ClockEventKind::NightSky));
        assert_eq!(state.event_phase(), Some(EventPhase::Presenting));
    }

    #[test]
    fn night_sky_is_weighted_higher_during_night_hours() {
        let only_two = ClockEvents {
            falling: false,
            color_cycle: true,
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
            new_year: false,
            counting_sheep: false,
            calendar: false,
            night_sky: true,
        };
        let night = ClockReading::new(23, 30, 0).unwrap();
        let noon = ClockReading::new(12, 30, 0).unwrap();

        let count_picks = |reading: ClockReading| -> usize {
            let mut night_sky_picks = 0usize;
            for seed in 1..=240u64 {
                let mut schedule = EventSchedule::new(ClockEventProfile::Demo, only_two, seed);
                while schedule
                    .next_event_tick
                    .is_some_and(|at| schedule.tick < at)
                {
                    schedule.advance_tick();
                }
                if schedule.due_event_at(true, Some(reading), ClockLifePreset::Random)
                    == Some(ClockEventKind::NightSky)
                {
                    night_sky_picks += 1;
                }
            }
            night_sky_picks
        };

        let night_picks = count_picks(night);
        let day_picks = count_picks(noon);
        // Night gives 3:1 (75% ≈ 180/240), day gives 1:1 (50% ≈ 120/240).
        assert!(
            night_picks >= 155,
            "expected Night Sky weighted 3x at night, got {night_picks}/240"
        );
        assert!(
            (95..=145).contains(&day_picks),
            "expected even weighting at noon, got {day_picks}/240"
        );
    }

    #[test]
    fn night_sky_clips_all_primitives_inside_interior_sky_across_aspects() {
        for aspect in [0.6_f32, 4.0 / 3.0, 800.0 / 480.0, 16.0 / 9.0, 4.0] {
            let mut state = ClockScenario::init(
                ClockConfig {
                    aspect_ratio: aspect,
                    theme: ClockThemeChoice::Normal,
                    event_profile: ClockEventProfile::Off,
                    ..ClockConfig::default()
                },
                33,
            );
            let reading = ClockReading::new(22, 45, 0)
                .unwrap()
                .with_date(ClockDate::new(2026, 12, 24).unwrap());
            ClockScenario::step(
                &mut state,
                &[
                    ClockAction::set_reading(reading),
                    ClockAction::preview_event(ClockEventKind::NightSky),
                ],
                Duration::ZERO,
            );
            let layout = Layout::new(aspect);
            let sky = sky_bounds(layout);
            let eps = 1e-3;

            // Sample Arriving, mid-Presenting (during bolide + embers), and Leaving.
            for target_tick in [60u64, 210, 710, 1290, 1810] {
                while state
                    .night_sky_state()
                    .is_some_and(|s| s.ticks < target_tick)
                {
                    ClockScenario::step(&mut state, &[], TICK);
                }
                let frame = render_frame(&state);
                let bg = frame
                    .layers
                    .iter()
                    .find(|layer| layer.z == 0)
                    .expect("background layer");
                assert!(
                    bg.primitives.len() > 20,
                    "aspect {aspect} tick {target_tick}: expected night sky primitives"
                );
                // Index 0 is the full-screen BACKGROUND_COLOR wall; every primitive
                // after index 0 in Normal theme belongs to Night Sky and must stay
                // strictly inside the interior sky bounds.
                for (idx, prim) in bg.primitives.iter().enumerate().skip(1) {
                    match prim {
                        RenderPrimitive::Circle(c) => {
                            assert!(
                                c.center.x - c.radius >= sky.min.x - eps
                                    && c.center.x + c.radius <= sky.max.x + eps
                                    && c.center.y - c.radius >= sky.min.y - eps
                                    && c.center.y + c.radius <= sky.max.y + eps,
                                "aspect {aspect} tick {target_tick} circle #{idx} escaped sky {sky:?}: {c:?}"
                            );
                        }
                        RenderPrimitive::Polygon(p) => {
                            for pt in &p.points {
                                assert!(
                                    pt.x >= sky.min.x - eps
                                        && pt.x <= sky.max.x + eps
                                        && pt.y >= sky.min.y - eps
                                        && pt.y <= sky.max.y + eps,
                                    "aspect {aspect} tick {target_tick} polygon #{idx} point {pt:?} escaped sky {sky:?}"
                                );
                            }
                        }
                        RenderPrimitive::Line(l) => {
                            let half = l.stroke.width * 0.5 * layout.room_unit();
                            for pt in [l.start, l.end] {
                                assert!(
                                    pt.x - half >= sky.min.x - eps
                                        && pt.x + half <= sky.max.x + eps
                                        && pt.y - half >= sky.min.y - eps
                                        && pt.y + half <= sky.max.y + eps,
                                    "aspect {aspect} tick {target_tick} line #{idx} escaped sky {sky:?}: {l:?}"
                                );
                            }
                        }
                        RenderPrimitive::Text(_) => {}
                    }
                }
            }
        }
    }
}
