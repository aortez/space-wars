//! Night Sky arena event: a twinkling multi-tier starfield, tall vertical
//! Aurora Borealis curtains, shooting stars, and flaring bolide fireballs that
//! drop real physical molten meteorites directly into Clock's shared
//! `ClockArena`.
//!
//! The distant sky (stars, aurora curtains, and high-altitude meteors) stays on
//! `BACKGROUND_LAYER`, while bolide wake embers and two real Rapier molten
//! meteorite pebbles enter Clock's physical room (`SHOT_LAYER`), colliding
//! with everything in `ClockArena` — the live anchored lit digit blocks,
//! wooden floor, visiting ducks and courses, retained soil, evergreen trees,
//! Christmas presents, crows, and fixtures — illuminating struck digits,
//! spraying ricocheting sparks, and attracting Clock's Lively corner
//! spotlights.

use std::collections::VecDeque;
use std::f32::consts::TAU;

use engine_common::{ClockEventKind, ClockFont, ClockNightSkyState};
use engine_core::Vec2;
use engine_rapier::world::{
    BodyId, BodyKind, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec, CollisionGroups,
    PhysicsId, PhysicsWorld,
};
use rand::{Rng, SeedableRng, rngs::StdRng};

use crate::{
    DisplaySnapshot, SegmentRepresentation, SegmentState,
    arena::{
        ClockArena, Owner, Population, SNOW_CATCH_COLLISION,
        ids::canonical::{NIGHT_SKY_DIGITS, NIGHT_SKY_METEORITES, NIGHT_SKY_WALLS},
    },
    events::{EventContext, EventPhase, FIXED_HZ},
    layout::Layout,
    presentation::{Bounds, effects::smoothstep},
};

/// Smooth starfield and aurora unfurling (2.5 s).
pub const ARRIVE_TICKS: u64 = 150;
/// Full celestial show with aurora curtains, shooting stars, and meteorites (26.5 s).
pub const PRESENT_TICKS: u64 = 1590;
/// Gentle aurora and starlight fade back into the midnight wall (3.0 s).
pub const LEAVE_TICKS: u64 = 180;
/// Total duration of a Night Sky visit (32.0 s).
pub const NIGHT_SKY_TICKS: u64 = ARRIVE_TICKS + PRESENT_TICKS + LEAVE_TICKS;
/// Automatic reuse cooldown (45 s).
pub const REUSE_TICKS: u64 = 45 * FIXED_HZ as u64;

/// Night Sky automatic-weighting window (`22:00–07:00`, inclusive of `22:00`,
/// exclusive of `07:00`).
pub(crate) const fn is_night_hour(reading: crate::ClockReading) -> bool {
    reading.hour() >= 22 || reading.hour() < 7
}

/// Stratified starfield grid (`8 × 7 = 56` stars across the sky).
const STAR_COLS: usize = 8;
const STAR_ROWS: usize = 7;
pub const STAR_COUNT: usize = STAR_COLS * STAR_ROWS;

/// Bounded FIFO caps for room sparks, digit impact shimmers, and sky blooms.
const MAX_WAKE_EMBERS: usize = 128;
const MAX_DIGIT_SHIMMERS: usize = 48;
const MAX_FLASHES: usize = 12;
const METEORITE_TRAIL_LEN: usize = 8;

const DT: f32 = 1.0 / FIXED_HZ as f32;
/// Gentle upper-room drag (`1/s`) on incandescent meteor sparks drifting under
/// `engine_rapier::SURFACE_GRAVITY` (`18 m/s²`).
const EMBER_DRAG: f32 = 2.6;
/// Lighter drag for rising dissolution stardust motes.
const MOTE_DRAG: f32 = 4.2;

/// Physical radius of each molten meteorite pebble in world meters.
pub(crate) const METEORITE_RADIUS: f32 = 1.65;
/// Lifetime of a molten meteorite pebble before dissolving into stardust (6.2 s).
pub(crate) const METEORITE_LIFE_TICKS: u16 = 372;
/// Final ticks during which a cooled meteorite gently dissolves into stardust.
pub(crate) const METEORITE_DISSOLVE_TICKS: u16 = 54;

/// Arena population budget: 2 molten meteorites + 1 fixed compound for live
/// anchored digit cells + 1 fixed body for left/right/canopy interior walls.
pub(crate) const BUDGET: Population = Population::new(4, crate::fonts::MAX_DIGIT_CELLS + 5);

const DIGITS_ENTITY: PhysicsId = PhysicsId::new(NIGHT_SKY_DIGITS.start);
const DIGITS_BODY: BodyId = BodyId::new(DIGITS_ENTITY, BodyRole::PRIMARY);
const WALLS_ENTITY: PhysicsId = PhysicsId::new(NIGHT_SKY_WALLS.start);
const WALLS_BODY: BodyId = BodyId::new(WALLS_ENTITY, BodyRole::PRIMARY);

/// Solver-group partitioning while Night Sky's digit and wall colliders exist
/// in the shared arena (matching `Snow`'s contact isolation pattern):
/// - All ordinary arena bodies (floor, duck/course, soil, evergreen wood,
///   presents, crows, fixtures, stranded spaceling) take `NIGHT_SKY_ORDINARY`
///   and collide with each other (`1`) and with meteorites (`2`).
/// - Meteorites take `METEORITE_SOLVER` (`2`) and collide with every ordinary
///   body (`1`), other meteorites (`2`), and Night Sky's digit/wall colliders
///   (`64`).
/// - Night Sky's digit and wall colliders take `METEORITE_STATIC_SOLVER` (`64`)
///   so they push ONLY meteorites (`2`) and never block or shove flying crows,
///   ducks, evergreen branches, or presents.
const NIGHT_SKY_ORDINARY: CollisionGroups = CollisionGroups::new(1, 1 | 2);
const METEORITE_SOLVER: CollisionGroups = CollisionGroups::new(2, 1 | 2 | 64);
const METEORITE_STATIC_SOLVER: CollisionGroups = CollisionGroups::new(64, 2);

/// Partition solver groups right before `ClockArena::step` so newly inserted
/// visitors, perches, floors, or residents never solve contacts against Night
/// Sky's digit/wall colliders (`METEORITE_STATIC_SOLVER`), while still
/// colliding freely with molten meteorites (`METEORITE_SOLVER`).
pub(crate) fn prepare_contacts(world: &mut PhysicsWorld) {
    world.replace_solver_groups(CollisionGroups::ALL, NIGHT_SKY_ORDINARY);
}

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
    calved_meteorite: bool,
    flared: bool,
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
            let d = (t - 0.50) / 0.16;
            libm::expf(-d * d)
        } else {
            0.0
        };
        (base, flare)
    }
}

/// Room-plane glowing spark or stardust ember that bounces off live lit digit
/// blocks and skips across the wooden floor.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WakeEmber {
    pub pos: Vec2,
    pub prev_pos: Vec2,
    pub vel: Vec2,
    pub age: u16,
    pub life: u16,
    pub kind: MeteorKind,
    pub seed: u16,
    pub radius_units: f32,
    pub bounces: u8,
    /// Rising stardust motes from a dissolving meteorite drift gently upward
    /// without knocking digits.
    pub rising: bool,
}

/// A real Rapier rigid-body molten meteorite pebble in Clock's shared arena.
#[derive(Debug, Clone)]
pub(crate) struct Meteorite {
    pub body_id: BodyId,
    pub kind: MeteorKind,
    pub pos: Vec2,
    pub vel: Vec2,
    pub prev_vel: Vec2,
    pub angle: f32,
    pub radius: f32,
    pub age: u16,
    pub life: u16,
    pub seed: u64,
    pub trail: VecDeque<Vec2>,
    last_bounce_tick: u64,
}

/// Luminous impact glow on a live lit digit cell struck by a meteorite or spark.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DigitShimmer {
    pub center: Vec2,
    pub half: f32,
    pub kind: MeteorKind,
    pub age: u16,
    pub life: u16,
    pub intensity: f32,
}

/// Soft celestial room glow triggered by a bolide atmospheric flare or impact.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CelestialFlash {
    pub origin: Vec2,
    pub radius: f32,
    pub kind: MeteorKind,
    pub age: u16,
    pub life: u16,
    pub strength: f32,
}

#[derive(Debug, Clone, Copy)]
struct DigitCellBox {
    center: Vec2,
    half: f32,
}

pub(crate) struct NightSkyEvent {
    pub tick: u64,
    layout: Layout,
    pub stars: Vec<Star>,
    planned: Vec<PlannedMeteor>,
    next_planned: usize,
    pub meteors: Vec<ActiveMeteor>,
    pub embers: VecDeque<WakeEmber>,
    pub meteorites: Vec<Meteorite>,
    pub digit_shimmers: VecDeque<DigitShimmer>,
    pub flashes: VecDeque<CelestialFlash>,
    /// Whether `NIGHT_SKY_WALLS`, `NIGHT_SKY_DIGITS`, and `NIGHT_SKY_ORDINARY`
    /// solver groups are currently active in `ClockArena`.
    statics_installed: bool,
    digit_boxes: Vec<DigitCellBox>,
    digit_signature: Option<([Option<u8>; 4], ClockFont, u32)>,
    next_meteorite_slot: u64,
    pub meteors_seen: u32,
    pub bolides_seen: u32,
    pub meteorites_spawned: u32,
    pub digit_bounces: u32,
    pub floor_bounces: u32,
    pub spark_bounces: u32,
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
    pub fn new(arena: &mut ClockArena, layout: Layout, seed: u64) -> Self {
        let _ = arena.claim_resident(Owner::Event(ClockEventKind::NightSky), layout);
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
            meteorites: Vec::with_capacity(2),
            digit_shimmers: VecDeque::with_capacity(MAX_DIGIT_SHIMMERS),
            flashes: VecDeque::with_capacity(MAX_FLASHES),
            statics_installed: false,
            digit_boxes: Vec::with_capacity(72),
            digit_signature: None,
            next_meteorite_slot: 0,
            meteors_seen: 0,
            bolides_seen: 0,
            meteorites_spawned: 0,
            digit_bounces: 0,
            floor_bounces: 0,
            spark_bounces: 0,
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
            active_meteorites: self.meteorites.len() as u32,
            meteorites_spawned: self.meteorites_spawned,
            digit_bounces: self.digit_bounces,
            floor_bounces: self.floor_bounces,
            spark_bounces: self.spark_bounces,
        }
    }

    /// Control-only face synchronization (e.g., paused reading changes or
    /// switching to/from unknown time): updates live digit colliders and drops
    /// stale impact shimmers over unlit cells without advancing event time.
    pub fn synchronize(
        &mut self,
        layout: Layout,
        display: DisplaySnapshot,
        segments: &[SegmentState],
        arena: &mut ClockArena,
    ) {
        self.layout = layout;
        self.sync_digit_boxes(display, segments, arena);
    }

    /// Pre-arena step: spawns scheduled meteors, sheds room sparks, updates
    /// live anchored digit colliders and spawns molten meteorites into
    /// `ClockArena` right before the shared physics world steps.
    pub fn step(&mut self, context: EventContext<'_>, arena: &mut ClockArena) -> bool {
        self.layout = context.layout;
        self.tick += 1;
        let bounds = sky_bounds(self.layout);
        self.sync_digit_boxes(context.display, context.segments, arena);

        // 1. Spawn scheduled meteors whose tick has arrived.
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
                calved_meteorite: false,
                flared: false,
            });
        }

        // 2. Advance active meteors, shed room-plane wake embers, trigger sky
        //    flashes, and calve a real physical molten meteorite from each bolide.
        let mut new_embers = Vec::new();
        let mut calve_requests: Vec<(Vec2, Vec2, MeteorKind, u64)> = Vec::new();
        let mut new_flashes: Vec<CelestialFlash> = Vec::new();

        for meteor in &mut self.meteors {
            meteor.age = meteor.age.saturating_add(1);
            let t = meteor.progress();
            let pos = sky_point(bounds, meteor.normalized_pos(t));
            let start_w = sky_point(bounds, meteor.start_n);
            let end_w = sky_point(bounds, meteor.end_n);
            let dir = (end_w - start_w).normalized();
            let perp = Vec2::new(-dir.y, dir.x);

            if meteor.kind.is_bolide() {
                if !meteor.flared && t >= 0.44 {
                    meteor.flared = true;
                    new_flashes.push(CelestialFlash {
                        origin: pos,
                        radius: (bounds.max.y - bounds.min.y) * 0.46,
                        kind: meteor.kind,
                        age: 0,
                        life: 36,
                        strength: 1.0,
                    });
                }
                if !meteor.calved_meteorite && t >= 0.40 {
                    meteor.calved_meteorite = true;
                    calve_requests.push((pos, dir, meteor.kind, meteor.ember_seed));
                }

                // Emit 18 glowing wake embers that enter the room and bounce
                // off the live lit digit blocks and wooden floor.
                let target_emitted = if (0.12..=0.84).contains(&t) {
                    (((t - 0.12) / 0.72) * 18.0).floor() as u8
                } else if t > 0.84 {
                    18
                } else {
                    0
                };
                while meteor.embers_emitted < target_emitted {
                    let idx = u64::from(meteor.embers_emitted);
                    meteor.embers_emitted += 1;
                    let u1 = hash_unit(meteor.ember_seed, idx * 3 + 1);
                    let u2 = hash_unit(meteor.ember_seed, idx * 3 + 2);
                    let u3 = hash_unit(meteor.ember_seed, idx * 3 + 3);
                    let lateral = (u1 - 0.5) * 14.0;
                    let drift_along = 5.0 + u2 * 10.0;
                    let vel = dir * drift_along + perp * lateral + Vec2::new(0.0, -3.5 - u3 * 5.0);
                    new_embers.push(WakeEmber {
                        pos,
                        prev_pos: pos,
                        vel,
                        age: 0,
                        life: 84 + (u3 * 54.0) as u16,
                        kind: meteor.kind,
                        seed: ((meteor.ember_seed ^ idx.wrapping_mul(251)) & 0xFFFF) as u16,
                        radius_units: 2.0 + u2 * 1.4,
                        bounces: 0,
                        rising: false,
                    });
                }
            } else {
                let target_emitted = if (0.28..=0.72).contains(&t) {
                    (((t - 0.28) / 0.44) * 2.0).ceil() as u8
                } else if t > 0.72 {
                    2
                } else {
                    0
                };
                while meteor.embers_emitted < target_emitted {
                    let idx = u64::from(meteor.embers_emitted);
                    meteor.embers_emitted += 1;
                    let u1 = hash_unit(meteor.ember_seed, idx * 5 + 1);
                    let u2 = hash_unit(meteor.ember_seed, idx * 5 + 2);
                    let vel = dir * (4.0 + u1 * 6.0) + Vec2::new((u2 - 0.5) * 6.0, -2.5 - u1 * 4.0);
                    new_embers.push(WakeEmber {
                        pos,
                        prev_pos: pos,
                        vel,
                        age: 0,
                        life: 72 + (u2 * 40.0) as u16,
                        kind: meteor.kind,
                        seed: ((meteor.ember_seed ^ idx.wrapping_mul(197)) & 0xFFFF) as u16,
                        radius_units: 1.5 + u1 * 0.9,
                        bounces: 0,
                        rising: false,
                    });
                }
            }
        }
        self.meteors.retain(|m| m.age < m.duration_ticks);

        for flash in new_flashes {
            self.push_flash(flash);
        }
        for (origin, dir, kind, seed) in calve_requests {
            self.spawn_meteorite(arena, origin, dir, kind, seed, bounds);
        }
        for ember in new_embers {
            self.push_ember(ember);
        }

        // Snapshot each meteorite's pre-step velocity for bounce detection.
        for m in &mut self.meteorites {
            m.prev_vel = m.vel;
        }

        // Shared-arena events report completion in `observe` after the step.
        false
    }

    /// Post-arena observation: reads each meteorite's motion back from
    /// `ClockArena`, detects physical impacts against digits, floor, and any
    /// arena resident/visitor, advances room sparks, and reports completion.
    pub fn observe(&mut self, context: EventContext<'_>, arena: &mut ClockArena) -> bool {
        self.layout = context.layout;
        let bounds = sky_bounds(self.layout);
        self.observe_meteorites(bounds, arena);
        self.step_embers(bounds);

        for shimmer in &mut self.digit_shimmers {
            shimmer.age = shimmer.age.saturating_add(1);
        }
        self.digit_shimmers.retain(|s| s.age < s.life);

        for flash in &mut self.flashes {
            flash.age = flash.age.saturating_add(1);
        }
        self.flashes.retain(|f| f.age < f.life);

        self.tick >= NIGHT_SKY_TICKS
    }

    /// Restores ordinary solver groups and releases Night Sky's claim on the
    /// shared arena (taking any remaining meteorites, digit colliders, and
    /// walls with it while leaving every other resident and visitor untouched).
    pub fn release(&mut self, arena: &mut ClockArena) {
        self.clear_statics(arena);
        if let Some(world) = arena.held_mut(Owner::Event(ClockEventKind::NightSky)) {
            world.replace_solver_groups(NIGHT_SKY_ORDINARY, CollisionGroups::ALL);
        }
        self.meteorites.clear();
        arena.release(Owner::Event(ClockEventKind::NightSky));
    }

    fn push_ember(&mut self, ember: WakeEmber) {
        if self.embers.len() >= MAX_WAKE_EMBERS {
            self.embers.pop_front();
        }
        self.embers.push_back(ember);
    }

    fn push_shimmer(&mut self, shimmer: DigitShimmer) {
        if let Some(existing) = self
            .digit_shimmers
            .iter_mut()
            .find(|s| (s.center - shimmer.center).length_squared() < 0.25)
        {
            existing.age = 0;
            existing.life = existing.life.max(shimmer.life);
            existing.intensity = existing.intensity.max(shimmer.intensity);
            existing.kind = shimmer.kind;
            return;
        }
        if self.digit_shimmers.len() >= MAX_DIGIT_SHIMMERS {
            self.digit_shimmers.pop_front();
        }
        self.digit_shimmers.push_back(shimmer);
    }

    fn push_flash(&mut self, flash: CelestialFlash) {
        if self.flashes.len() >= MAX_FLASHES {
            self.flashes.pop_front();
        }
        self.flashes.push_back(flash);
    }

    fn sync_digit_boxes(
        &mut self,
        display: DisplaySnapshot,
        segments: &[SegmentState],
        arena: &mut ClockArena,
    ) {
        let sig = (display.digits, display.font, self.layout.pitch.to_bits());
        if self.digit_signature == Some(sig) {
            return;
        }
        self.digit_signature = Some(sig);
        self.digit_boxes.clear();
        let half = self.layout.pitch * crate::digit_surfaces::CELL_HALF;
        for segment in segments {
            if !segment.lit || segment.representation != SegmentRepresentation::Anchored {
                continue;
            }
            for cell in segment.cells() {
                let center = self.layout.cell_center(segment.id, cell);
                self.digit_boxes.push(DigitCellBox { center, half });
            }
        }
        // Discard shimmers whose digit cell is no longer lit at its old pose.
        self.digit_shimmers.retain(|shimmer| {
            self.digit_boxes
                .iter()
                .any(|cell| (cell.center - shimmer.center).length_squared() < 0.25)
        });
        if self.statics_installed
            && let Some(world) = arena.held_mut(Owner::Event(ClockEventKind::NightSky))
        {
            self.rebuild_digit_colliders(world);
        }
    }

    fn install_statics(&mut self, arena: &mut ClockArena, bounds: Bounds) {
        if self.statics_installed {
            return;
        }
        let Some(world) = arena.held_mut(Owner::Event(ClockEventKind::NightSky)) else {
            return;
        };

        let wall_thick = 4.0;
        let room_w = bounds.max.x - bounds.min.x;
        let room_h = bounds.max.y - bounds.min.y;
        let cx = (bounds.min.x + bounds.max.x) * 0.5;
        let cy = (bounds.min.y + bounds.max.y) * 0.5;
        // Left rail, right rail, and canopy ceiling (the shared wooden floor or
        // visiting duck's course is supplied directly by `ClockArena`).
        let slabs = [
            (
                Vec2::new(cx, bounds.max.y + wall_thick * 0.5),
                room_w * 0.5 + wall_thick,
                wall_thick * 0.5,
            ),
            (
                Vec2::new(bounds.min.x - wall_thick * 0.5, cy),
                wall_thick * 0.5,
                room_h * 0.5 + wall_thick,
            ),
            (
                Vec2::new(bounds.max.x + wall_thick * 0.5, cy),
                wall_thick * 0.5,
                room_h * 0.5 + wall_thick,
            ),
        ];
        let wall_colliders: Vec<ColliderSpec> = slabs
            .into_iter()
            .enumerate()
            .map(|(i, (pos, hx, hy))| ColliderSpec {
                local_position: pos,
                friction: 0.38,
                restitution: 0.62,
                collision_groups: SNOW_CATCH_COLLISION,
                solver_groups: METEORITE_STATIC_SOLVER,
                ..ColliderSpec::cuboid(
                    ColliderId::new(WALLS_ENTITY, ColliderRole::PRIMARY, i as u16),
                    hx,
                    hy,
                )
            })
            .collect();
        let _ = world.remove_entity(WALLS_ENTITY);
        assert!(world.insert_body(
            WALLS_BODY,
            BodySpec {
                kind: BodyKind::Fixed,
                ..BodySpec::default()
            },
            &wall_colliders,
        ));
        self.rebuild_digit_colliders(world);
        self.statics_installed = true;
    }

    fn clear_statics(&mut self, arena: &mut ClockArena) {
        if !self.statics_installed {
            return;
        }
        if let Some(world) = arena.held_mut(Owner::Event(ClockEventKind::NightSky)) {
            let _ = world.remove_entity(DIGITS_ENTITY);
            let _ = world.remove_entity(WALLS_ENTITY);
            world.replace_solver_groups(NIGHT_SKY_ORDINARY, CollisionGroups::ALL);
        }
        self.statics_installed = false;
    }

    fn rebuild_digit_colliders(&self, world: &mut PhysicsWorld) {
        let _ = world.remove_entity(DIGITS_ENTITY);
        if self.digit_boxes.is_empty() {
            return;
        }
        let colliders: Vec<ColliderSpec> = self
            .digit_boxes
            .iter()
            .take(crate::fonts::MAX_DIGIT_CELLS)
            .enumerate()
            .map(|(i, cell)| ColliderSpec {
                local_position: cell.center,
                friction: 0.30,
                restitution: 0.72,
                collision_groups: SNOW_CATCH_COLLISION,
                solver_groups: METEORITE_STATIC_SOLVER,
                ..ColliderSpec::cuboid(
                    ColliderId::new(DIGITS_ENTITY, ColliderRole::PRIMARY, i as u16),
                    cell.half,
                    cell.half,
                )
            })
            .collect();
        let _ = world.insert_body(
            DIGITS_BODY,
            BodySpec {
                kind: BodyKind::Fixed,
                ..BodySpec::default()
            },
            &colliders,
        );
    }

    fn spawn_meteorite(
        &mut self,
        arena: &mut ClockArena,
        origin: Vec2,
        bolide_dir: Vec2,
        kind: MeteorKind,
        seed: u64,
        bounds: Bounds,
    ) {
        let capacity = (NIGHT_SKY_METEORITES.end - NIGHT_SKY_METEORITES.start) as usize;
        if self.meteorites.len() >= capacity {
            return;
        }
        self.install_statics(arena, bounds);
        let radius = METEORITE_RADIUS;
        let spawn =
            find_clear_meteorite_spawn(origin, bolide_dir, radius, bounds, &self.digit_boxes);

        let travel_sign = if bolide_dir.x >= 0.0 { 1.0 } else { -1.0 };
        let target = self
            .digit_boxes
            .iter()
            .filter(|b| b.center.y < spawn.y - 2.0)
            .max_by(|a, b| {
                let score = |cell: &DigitCellBox| {
                    let dx = (cell.center.x - spawn.x) * travel_sign;
                    let ahead_bonus = if (2.0..=42.0).contains(&dx) {
                        16.0
                    } else if dx >= -6.0 {
                        6.0
                    } else {
                        -20.0
                    };
                    cell.center.y + ahead_bonus - (dx - 18.0).abs() * 0.25
                };
                score(a).total_cmp(&score(b))
            })
            .copied();

        let launch_vel = if let Some(cell) = target {
            let t_hit = 0.72_f32;
            let aim_pt = cell.center + Vec2::new(-travel_sign * cell.half * 0.55, cell.half);
            let raw_vx = (aim_pt.x - spawn.x) / t_hit;
            // Keep enough horizontal momentum so a meteorite never stalls flat
            // on a horizontal top digit bar and tumbles down into the room.
            let vx = if raw_vx.abs() < 11.5 {
                travel_sign * 11.5
            } else {
                raw_vx.clamp(-34.0, 34.0)
            };
            let vy_cap = if spawn.y > bounds.max.y - radius - 2.5 {
                -1.5
            } else {
                8.0
            };
            let vy = ((aim_pt.y - spawn.y + 0.5 * engine_rapier::SURFACE_GRAVITY * t_hit * t_hit)
                / t_hit)
                .clamp(-24.0, vy_cap);
            Vec2::new(vx, vy)
        } else {
            Vec2::new(travel_sign * 18.0, -10.0)
        };

        let slot = self.next_meteorite_slot % capacity as u64;
        self.next_meteorite_slot += 1;
        let entity = PhysicsId::new(NIGHT_SKY_METEORITES.start + slot);
        let body_id = BodyId::new(entity, BodyRole::PRIMARY);
        let spin = -travel_sign * (5.5 + hash_unit(seed, 91) * 5.0);

        if let Some(world) = arena.held_mut(Owner::Event(ClockEventKind::NightSky)) {
            let _ = world.remove_entity(entity);
            assert!(world.insert_body(
                body_id,
                BodySpec {
                    kind: BodyKind::Dynamic,
                    position: spawn,
                    linear_velocity: launch_vel,
                    angular_velocity: spin,
                    linear_damping: 0.06,
                    angular_damping: 0.12,
                    ccd_enabled: true,
                    ..BodySpec::default()
                },
                &[ColliderSpec {
                    density: 2.6,
                    friction: 0.35,
                    restitution: 0.68,
                    collision_groups: CollisionGroups::ALL,
                    solver_groups: METEORITE_SOLVER,
                    ..ColliderSpec::ball(ColliderId::new(entity, ColliderRole::PRIMARY, 0), radius)
                }],
            ));
        }

        let mut trail = VecDeque::with_capacity(METEORITE_TRAIL_LEN);
        trail.push_back(spawn);
        self.meteorites.push(Meteorite {
            body_id,
            kind,
            pos: spawn,
            vel: launch_vel,
            prev_vel: launch_vel,
            angle: hash_unit(seed, 92) * TAU,
            radius,
            age: 0,
            life: METEORITE_LIFE_TICKS,
            seed,
            trail,
            last_bounce_tick: 0,
        });
        self.meteorites_spawned += 1;
    }

    fn observe_meteorites(&mut self, bounds: Bounds, arena: &mut ClockArena) {
        if self.meteorites.is_empty() {
            self.clear_statics(arena);
            return;
        }

        let mut impact_sparks: Vec<WakeEmber> = Vec::new();
        let mut new_shimmers: Vec<DigitShimmer> = Vec::new();
        let mut new_flashes: Vec<CelestialFlash> = Vec::new();
        let mut expired_entities: Vec<PhysicsId> = Vec::new();

        let digit_boxes = &self.digit_boxes;
        let tick = self.tick;

        for m in &mut self.meteorites {
            m.age = m.age.saturating_add(1);
            let Some(motion) = arena.world().and_then(|w| w.motion(m.body_id)) else {
                m.age = m.life;
                continue;
            };
            m.pos = motion.position;
            m.vel = motion.linear_velocity;
            m.angle = motion.angle;

            if m.trail.len() >= METEORITE_TRAIL_LEN {
                m.trail.pop_front();
            }
            m.trail.push_back(m.pos);

            // Detect real Rapier contact bounce from impulse delta over gravity.
            let expected_vel = m.prev_vel * (1.0 - 0.06 * DT)
                + Vec2::new(0.0, -engine_rapier::SURFACE_GRAVITY * DT);
            let dv_vec = m.vel - expected_vel;
            let dv = dv_vec.length();

            if dv >= 3.8 && tick >= m.last_bounce_tick + 3 {
                m.last_bounce_tick = tick;
                let bounce_dir = if dv > 1e-3 { dv_vec / dv } else { Vec2::Y };
                let collider = ColliderId::new(m.body_id.entity, ColliderRole::PRIMARY, 0);
                let work = std::cell::Cell::new(32);
                let (contacted_digit, contacted_floor, contacted_wall) =
                    arena.world().map_or((false, false, false), |world| {
                        let mut digit = false;
                        let mut floor = false;
                        let mut wall = false;
                        for c in world.surface_contacts_bounded(collider, &work) {
                            if c.collider.entity == DIGITS_ENTITY {
                                digit = true;
                            } else if c.collider.entity == WALLS_ENTITY {
                                wall = true;
                            } else if crate::arena::ids::canonical::ARENA_FLOOR
                                .contains(&c.collider.entity.value())
                            {
                                floor = true;
                            }
                        }
                        (digit, floor, wall)
                    });

                let hit_digit = if contacted_digit || (!contacted_floor && !contacted_wall) {
                    digit_boxes
                        .iter()
                        .filter_map(|cell| {
                            let d = (m.pos - cell.center).length();
                            let reach = if contacted_digit {
                                m.radius + cell.half * 2.0 + 1.5
                            } else {
                                m.radius + cell.half * 1.45 + 0.8
                            };
                            (d <= reach).then_some((*cell, d))
                        })
                        .min_by(|a, b| a.1.total_cmp(&b.1))
                        .map(|(cell, _)| cell)
                } else {
                    None
                };

                let spark_count = if let Some(cell) = hit_digit {
                    self.digit_bounces += 1;
                    new_shimmers.push(DigitShimmer {
                        center: cell.center,
                        half: cell.half,
                        kind: m.kind,
                        age: 0,
                        life: 44,
                        intensity: (0.65 + dv / 26.0).clamp(0.65, 1.15),
                    });
                    new_flashes.push(CelestialFlash {
                        origin: m.pos,
                        radius: (bounds.max.y - bounds.min.y) * 0.24,
                        kind: m.kind,
                        age: 0,
                        life: 22,
                        strength: (0.45 + dv / 34.0).clamp(0.45, 0.90),
                    });
                    10u64
                } else if contacted_floor || m.pos.y <= bounds.min.y + m.radius + 1.4 {
                    self.floor_bounces += 1;
                    7u64
                } else {
                    // Bounce off a resident tree, present, duck, soil bank, or wall.
                    new_flashes.push(CelestialFlash {
                        origin: m.pos,
                        radius: (bounds.max.y - bounds.min.y) * 0.18,
                        kind: m.kind,
                        age: 0,
                        life: 18,
                        strength: (0.35 + dv / 36.0).clamp(0.35, 0.72),
                    });
                    8u64
                };

                let contact_pt = m.pos - bounce_dir * (m.radius * 0.85);
                for k in 0..spark_count {
                    let h = m.seed ^ tick.wrapping_mul(131) ^ k.wrapping_mul(37);
                    let u1 = hash_unit(h, 1);
                    let u2 = hash_unit(h, 2);
                    let u3 = hash_unit(h, 3);
                    let spread_angle = (u1 - 0.5) * 1.9;
                    let c = libm::cosf(spread_angle);
                    let s = libm::sinf(spread_angle);
                    let dir = Vec2::new(
                        bounce_dir.x * c - bounce_dir.y * s,
                        bounce_dir.x * s + bounce_dir.y * c,
                    );
                    let speed = (8.0 + dv * 0.65) * (0.55 + u2 * 0.85);
                    impact_sparks.push(WakeEmber {
                        pos: contact_pt,
                        prev_pos: contact_pt,
                        vel: dir * speed + Vec2::new(0.0, 2.5 * u3),
                        age: 0,
                        life: 36 + (u3 * 36.0) as u16,
                        kind: m.kind,
                        seed: (h & 0xFFFF) as u16,
                        radius_units: 1.7 + u2 * 1.4,
                        bounces: 0,
                        rising: false,
                    });
                }
            }

            // While hot and moving fast, shed a trailing ember every 3 ticks.
            let speed = m.vel.length();
            if m.age < 220 && speed > 4.5 && m.age.is_multiple_of(3) {
                let h = m.seed ^ u64::from(m.age).wrapping_mul(73);
                let u1 = hash_unit(h, 1);
                let u2 = hash_unit(h, 2);
                impact_sparks.push(WakeEmber {
                    pos: m.pos,
                    prev_pos: m.pos,
                    vel: -m.vel * 0.16 + Vec2::new((u1 - 0.5) * 6.0, 1.5 + u2 * 3.0),
                    age: 0,
                    life: 28 + (u2 * 22.0) as u16,
                    kind: m.kind,
                    seed: (h & 0xFFFF) as u16,
                    radius_units: 1.4 + u1 * 0.9,
                    bounces: 0,
                    rising: false,
                });
            }

            // Gentle rising stardust motes while cooling & dissolving.
            if m.age >= m.life.saturating_sub(METEORITE_DISSOLVE_TICKS) && m.age.is_multiple_of(3) {
                let h = m.seed ^ u64::from(m.age).wrapping_mul(97);
                let u1 = hash_unit(h, 1);
                let u2 = hash_unit(h, 2);
                let pos = m.pos + Vec2::new((u1 - 0.5) * m.radius * 1.4, u2 * m.radius * 0.8);
                impact_sparks.push(WakeEmber {
                    pos,
                    prev_pos: pos,
                    vel: Vec2::new((u1 - 0.5) * 3.5, 5.5 + u2 * 5.0),
                    age: 0,
                    life: 36 + (u2 * 24.0) as u16,
                    kind: m.kind,
                    seed: (h & 0xFFFF) as u16,
                    radius_units: 1.3 + u1 * 1.0,
                    bounces: 0,
                    rising: true,
                });
            }

            if m.age >= m.life || m.pos.y < bounds.min.y - 12.0 {
                expired_entities.push(m.body_id.entity);
                m.age = m.life;
            }
        }

        if let Some(world) = arena.held_mut(Owner::Event(ClockEventKind::NightSky)) {
            for entity in expired_entities {
                let _ = world.remove_entity(entity);
            }
        }
        self.meteorites.retain(|m| m.age < m.life);
        if self.meteorites.is_empty() {
            self.clear_statics(arena);
        }

        for shimmer in new_shimmers {
            self.push_shimmer(shimmer);
        }
        for flash in new_flashes {
            self.push_flash(flash);
        }
        for spark in impact_sparks {
            self.push_ember(spark);
        }
    }

    fn step_embers(&mut self, bounds: Bounds) {
        let drag = libm::expf(-EMBER_DRAG * DT);
        let mote_drag = libm::expf(-MOTE_DRAG * DT);
        let mut child_sparks: Vec<WakeEmber> = Vec::new();
        let mut new_shimmers: Vec<DigitShimmer> = Vec::new();
        let digit_boxes = &self.digit_boxes;
        let tick = self.tick;

        for ember in &mut self.embers {
            ember.age = ember.age.saturating_add(1);
            ember.prev_pos = ember.pos;

            if ember.rising {
                ember.vel *= mote_drag;
                ember.vel.y += 1.4 * DT;
                ember.pos += ember.vel * DT;
                continue;
            }

            ember.vel.y -= engine_rapier::SURFACE_GRAVITY * DT;
            ember.vel *= drag;
            ember.pos += ember.vel * DT;

            if ember.pos.x < bounds.min.x {
                ember.pos.x = bounds.min.x;
                ember.vel.x = ember.vel.x.abs() * 0.55;
            } else if ember.pos.x > bounds.max.x {
                ember.pos.x = bounds.max.x;
                ember.vel.x = -ember.vel.x.abs() * 0.55;
            }

            if ember.pos.y < bounds.min.y {
                ember.pos.y = bounds.min.y;
                if ember.vel.y.abs() > 2.2 && ember.bounces < 3 {
                    ember.vel.y = ember.vel.y.abs() * 0.48;
                    ember.vel.x *= 0.78;
                    ember.bounces = ember.bounces.saturating_add(1);
                    self.spark_bounces += 1;
                } else {
                    ember.vel.y = 0.0;
                    ember.vel.x *= 0.72;
                }
            }

            if ember.bounces < 3 {
                let r = 0.25_f32;
                for cell in digit_boxes {
                    let dx = ember.pos.x - cell.center.x;
                    let dy = ember.pos.y - cell.center.y;
                    let reach = cell.half + r;
                    if dx.abs() < reach && dy.abs() < reach {
                        let pen_x = reach - dx.abs();
                        let pen_y = reach - dy.abs();
                        let h = u64::from(ember.seed) ^ tick.wrapping_mul(53);
                        let scatter = (hash_unit(h, 1) - 0.5) * 6.5;
                        if pen_y <= pen_x {
                            let sy = if dy >= 0.0 { 1.0 } else { -1.0 };
                            ember.pos.y = cell.center.y + sy * reach;
                            ember.vel.y = sy * ember.vel.y.abs().max(4.5) * 0.58;
                            ember.vel.x = ember.vel.x * 0.80 + scatter;
                        } else {
                            let sx = if dx >= 0.0 { 1.0 } else { -1.0 };
                            ember.pos.x = cell.center.x + sx * reach;
                            ember.vel.x = sx * ember.vel.x.abs().max(4.5) * 0.58;
                            ember.vel.y = ember.vel.y * 0.80 + scatter * 0.5;
                        }
                        ember.bounces = ember.bounces.saturating_add(1);
                        self.spark_bounces += 1;
                        new_shimmers.push(DigitShimmer {
                            center: cell.center,
                            half: cell.half,
                            kind: ember.kind,
                            age: 0,
                            life: 26,
                            intensity: 0.55,
                        });
                        if ember.bounces == 1 && ember.radius_units >= 2.1 {
                            let u2 = hash_unit(h, 2);
                            child_sparks.push(WakeEmber {
                                pos: ember.pos,
                                prev_pos: ember.pos,
                                vel: Vec2::new(-ember.vel.x * 0.7 + scatter, ember.vel.y * 0.85),
                                age: 0,
                                life: 22 + (u2 * 18.0) as u16,
                                kind: ember.kind,
                                seed: ember.seed.wrapping_add(17),
                                radius_units: 1.15,
                                bounces: 2,
                                rising: false,
                            });
                        }
                        break;
                    }
                }
            }
        }

        self.embers.retain(|e| {
            e.age < e.life && e.pos.y >= bounds.min.y - 0.2 && e.pos.y <= bounds.max.y + 0.5
        });

        for shimmer in new_shimmers {
            self.push_shimmer(shimmer);
        }
        for spark in child_sparks {
            self.push_ember(spark);
        }
    }
}

fn circle_overlaps_digit(p: Vec2, clearance: f32, digit_boxes: &[DigitCellBox]) -> bool {
    let c2 = clearance * clearance;
    digit_boxes.iter().any(|cell| {
        let cx =
            p.x.clamp(cell.center.x - cell.half, cell.center.x + cell.half);
        let cy =
            p.y.clamp(cell.center.y - cell.half, cell.center.y + cell.half);
        let dx = p.x - cx;
        let dy = p.y - cy;
        dx * dx + dy * dy < c2
    })
}

/// Finds a deterministic spawn point for a newly calved meteorite that stays
/// strictly inside `bounds` and clear of every lit digit collider. Traces
/// backward along `-bolide_dir` first so the pebble emerges naturally along
/// the bolide's glowing path, falling back to the open canopy sky above the
/// digits when needed.
fn find_clear_meteorite_spawn(
    origin: Vec2,
    bolide_dir: Vec2,
    radius: f32,
    bounds: Bounds,
    digit_boxes: &[DigitCellBox],
) -> Vec2 {
    let min_x = bounds.min.x + radius + 1.5;
    let max_x = (bounds.max.x - radius - 1.5).max(min_x);
    let min_y = bounds.min.y + radius + 4.0;
    let max_y = (bounds.max.y - radius - 0.75).max(min_y);
    let clamp_pt = |p: Vec2| Vec2::new(p.x.clamp(min_x, max_x), p.y.clamp(min_y, max_y));
    let clearance = radius + 0.15;

    let initial = clamp_pt(origin);
    if !circle_overlaps_digit(initial, clearance, digit_boxes) {
        return initial;
    }

    let back = if bolide_dir.length_squared() > 1e-6 {
        -bolide_dir.normalized()
    } else {
        Vec2::Y
    };
    let step_len = radius * 0.65;
    for step in 1..=32 {
        let cand = clamp_pt(origin + back * (step as f32 * step_len));
        if !circle_overlaps_digit(cand, clearance, digit_boxes) {
            return cand;
        }
    }

    let highest_top = digit_boxes
        .iter()
        .map(|cell| cell.center.y + cell.half)
        .fold(min_y, f32::max);
    let canopy_y = (highest_top + clearance + 0.25).clamp(min_y, max_y);
    for y in [canopy_y, max_y] {
        let base_x = origin.x.clamp(min_x, max_x);
        let center = Vec2::new(base_x, y);
        if !circle_overlaps_digit(center, clearance, digit_boxes) {
            return center;
        }
        for k in 1..=16 {
            let offset = k as f32 * radius;
            for sign in [-1.0_f32, 1.0] {
                let cand = Vec2::new((base_x + sign * offset).clamp(min_x, max_x), y);
                if !circle_overlaps_digit(cand, clearance, digit_boxes) {
                    return cand;
                }
            }
        }
    }

    Vec2::new(origin.x.clamp(min_x, max_x), max_y)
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
            rng.random_range(0.52..0.64)
        } else {
            rng.random_range(0.24..0.44)
        };
        let drop_y: f32 = if bolide {
            rng.random_range(0.22..0.30)
        } else {
            rng.random_range(0.15..0.28)
        };
        let start_y: f32 = if bolide {
            rng.random_range(0.84..0.94)
        } else if high_band {
            rng.random_range(0.76..0.95)
        } else {
            rng.random_range(0.62..0.86)
        };
        let end_y = (start_y - drop_y).max(0.22_f32);
        let (start_x, end_x) = if bolide {
            if left_to_right {
                let sx: f32 = rng.random_range(0.08..0.22);
                (sx, (sx + span_x).min(0.92_f32))
            } else {
                let sx: f32 = rng.random_range(0.78..0.92);
                (sx, (sx - span_x).max(0.08_f32))
            }
        } else if left_to_right {
            let sx: f32 = rng.random_range(0.04..(0.96 - span_x).max(0.06_f32));
            (sx, (sx + span_x).min(0.97_f32))
        } else {
            let sx: f32 = rng.random_range((0.04 + span_x).min(0.94_f32)..0.96);
            (sx, (sx - span_x).max(0.03_f32))
        };
        let duration_ticks = if bolide {
            rng.random_range(72..=86)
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
    let t4 = jitter(rng, 540, 12);
    let bolide1 = jitter(rng, 645, 12);
    let t6 = jitter(rng, 855, 14);
    let t7 = jitter(rng, 975, 14);
    let pair2_a = jitter(rng, 1085, 12);
    let pair2_b = pair2_a + rng.random_range(12..=18);
    let bolide2 = jitter(rng, 1220, 12);
    let t11 = jitter(rng, 1435, 14);
    let t12 = jitter(rng, 1560, 12);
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
        arena_fixture::FixtureBall, events::EventSchedule, render::render_frame,
    };
    use engine_common::{
        ClockEventKind, ClockEventProfile, ClockEvents, ClockLampActivity, ClockLampMode,
        ClockLifePreset, ClockThemeChoice, RenderPrimitive, Scenario,
    };
    use std::time::Duration;

    const TICK: Duration = Duration::from_nanos(16_666_667);

    fn step_ticks(state: &mut ClockState, ticks: u64) {
        for _ in 0..ticks {
            ClockScenario::step(state, &[], TICK);
        }
    }

    #[test]
    fn night_sky_runs_through_all_phases_bounces_meteorites_and_cleans_up_arena() {
        let mut state = ClockScenario::init(
            ClockConfig {
                event_profile: ClockEventProfile::Off,
                lamps: ClockLampMode::Lively,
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
        let mut peak_bodies = 0usize;
        let mut final_seen = 0u32;
        let mut final_bolides = 0u32;
        let mut final_meteorites = 0u32;
        let mut final_digit_bounces = 0u32;
        let mut final_floor_bounces = 0u32;
        let mut final_spark_bounces = 0u32;
        let mut lamps_tracked_meteorite = false;

        for _ in 0..NIGHT_SKY_TICKS + 10 {
            ClockScenario::step(&mut state, &[], TICK);
            peak_bodies = peak_bodies.max(state.body_count());
            assert!(
                state.body_count() <= 5 && state.collider_count() <= 230,
                "bounded shared arena usage: bodies={} colliders={}",
                state.body_count(),
                state.collider_count()
            );
            if let Some(diag) = state.night_sky_state() {
                if diag.meteorites_spawned == 0 {
                    assert_eq!(
                        (diag.digit_bounces, diag.floor_bounces),
                        (0, 0),
                        "physical meteorite impact counters must stay zero before any meteorite spawns"
                    );
                }
                peak_meteors = peak_meteors.max(diag.active_meteors);
                peak_embers = peak_embers.max(diag.wake_embers);
                final_seen = final_seen.max(diag.meteors_seen);
                final_bolides = final_bolides.max(diag.bolides_seen);
                final_meteorites = final_meteorites.max(diag.meteorites_spawned);
                final_digit_bounces = final_digit_bounces.max(diag.digit_bounces);
                final_floor_bounces = final_floor_bounces.max(diag.floor_bounces);
                final_spark_bounces = final_spark_bounces.max(diag.spark_bounces);
                assert_eq!(diag.star_count, STAR_COUNT as u32);
                assert!(diag.strength_milli <= 1000);
                if diag.active_meteorites > 0 {
                    let lamps = state.lamps_state();
                    if [lamps.left, lamps.right].iter().any(|l| {
                        matches!(
                            l.state,
                            ClockLampActivity::Notice | ClockLampActivity::Track
                        )
                    }) {
                        lamps_tracked_meteorite = true;
                    }
                }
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
        assert_eq!(
            (state.body_count(), state.collider_count()),
            (0, 0),
            "Night Sky must release its shared arena claim on completion"
        );
        assert!(
            peak_bodies >= 4,
            "expected shared arena floor + statics + meteorite"
        );
        assert!(peak_meteors >= 1, "expected active shooting stars");
        assert!(peak_embers >= 6, "expected bolide wake and impact embers");
        assert_eq!(final_seen, 14, "expected all 14 scheduled meteors");
        assert_eq!(final_bolides, 2, "expected 2 bolide fireballs");
        assert_eq!(final_meteorites, 2, "expected 2 physical molten meteorites");
        assert!(
            final_digit_bounces >= 1,
            "expected physical meteorites to strike live lit digits (got {final_digit_bounces})"
        );
        assert!(
            final_floor_bounces >= 1,
            "expected physical meteorites to bounce on the wooden floor (got {final_floor_bounces})"
        );
        assert!(
            final_spark_bounces >= 4,
            "expected wake embers to bounce through the room (got {final_spark_bounces})"
        );
        assert!(
            lamps_tracked_meteorite,
            "expected Lively corner lamps to perceive and track a falling meteorite"
        );
    }

    #[test]
    fn night_sky_meteorites_physically_collide_with_arena_residents_and_restore_solver_groups() {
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
            &[ClockAction::set_reading(reading)],
            Duration::ZERO,
        );
        let layout = Layout::new(state.aspect_ratio());
        let r = crate::arena_fixture::ArenaFixture::radius(layout);
        // Place a row of 4 resting resident balls across the floor in ClockArena.
        let start_balls: Vec<FixtureBall> = [-26.0_f32, -8.0, 10.0, 28.0]
            .into_iter()
            .map(|x| FixtureBall {
                position: Vec2::new(x, layout.floor_y + r + 0.02),
                velocity: Vec2::ZERO,
            })
            .collect();
        let fixture_idx = state
            .admit_arena_fixture(&start_balls)
            .expect("admit floor resident fixture");
        step_ticks(&mut state, 15);
        let before: Vec<Vec2> = state
            .arena_fixture(fixture_idx)
            .unwrap()
            .balls
            .iter()
            .map(|b| b.position)
            .collect();

        ClockScenario::step(
            &mut state,
            &[ClockAction::preview_event(ClockEventKind::NightSky)],
            Duration::ZERO,
        );
        step_ticks(&mut state, NIGHT_SKY_TICKS + 5);
        assert_eq!(state.event_kind(), None);

        // Resident balls stay alive in the shared arena after Night Sky ends,
        // and at least one ball was physically bumped/nudged by a rolling meteorite.
        let after: Vec<Vec2> = state
            .arena_fixture(fixture_idx)
            .unwrap()
            .balls
            .iter()
            .map(|b| b.position)
            .collect();
        assert_eq!(after.len(), before.len());
        let max_shift = before
            .iter()
            .zip(&after)
            .map(|(a, b)| a.distance_to(*b))
            .fold(0.0_f32, f32::max);
        assert!(
            max_shift > 0.25,
            "expected falling/rolling meteorite to physically nudge a floor resident (max_shift={max_shift})"
        );
    }

    #[test]
    fn night_sky_runs_beside_visiting_duck_and_when_time_is_unknown() {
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
                ClockAction::preview_event(ClockEventKind::Duck),
                ClockAction::preview_event(ClockEventKind::NightSky),
            ],
            Duration::ZERO,
        );
        assert!(state.has_duck_visit());
        assert_eq!(state.event_kind(), Some(ClockEventKind::NightSky));
        step_ticks(&mut state, ARRIVE_TICKS + 650);
        assert_eq!(state.event_kind(), Some(ClockEventKind::NightSky));
        assert_eq!(state.event_phase(), Some(EventPhase::Presenting));
        assert!(
            state
                .night_sky_state()
                .is_some_and(|s| s.meteorites_spawned >= 1)
        );
    }

    #[test]
    fn night_sky_survives_duck_departure_and_player_join_in_shared_arena() {
        let mut state = ClockScenario::init(
            ClockConfig {
                event_profile: ClockEventProfile::Off,
                ..ClockConfig::default()
            },
            23,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(ClockReading::new(23, 45, 0).unwrap()),
                ClockAction::preview_event(ClockEventKind::Duck),
            ],
            Duration::ZERO,
        );
        // Advance the visiting duck to ~700 ticks before `DUCK_TICKS` so it
        // departs right in the middle of Night Sky's Presenting phase.
        step_ticks(&mut state, crate::DUCK_TICKS - 700);
        assert!(state.has_duck_visit());
        ClockScenario::step(
            &mut state,
            &[ClockAction::preview_event(ClockEventKind::NightSky)],
            Duration::ZERO,
        );
        assert!(state.has_duck_visit());
        assert_eq!(state.event_kind(), Some(ClockEventKind::NightSky));

        // Run past duck departure; Night Sky must stay active on ARENA_FLOOR.
        let mut saw_duck_gone = false;
        for _ in 0..900 {
            step_ticks(&mut state, 1);
            if !state.has_duck_visit() {
                saw_duck_gone = true;
                break;
            }
        }
        assert!(saw_duck_gone, "visiting duck should depart mid-NightSky");
        assert_eq!(state.event_kind(), Some(ClockEventKind::NightSky));

        // Now a player duck joins mid-NightSky without cancelling it.
        ClockScenario::step(
            &mut state,
            &[ClockAction::toggle_player_duck(1)],
            Duration::ZERO,
        );
        assert!(state.player_duck_session().is_some());
        assert_eq!(state.event_kind(), Some(ClockEventKind::NightSky));
        step_ticks(&mut state, 120);
        assert_eq!(state.event_kind(), Some(ClockEventKind::NightSky));

        // Dismiss player duck and let Night Sky finish cleanly.
        ClockScenario::step(
            &mut state,
            &[ClockAction::toggle_player_duck(1)],
            Duration::ZERO,
        );
        step_ticks(&mut state, NIGHT_SKY_TICKS + 120);
        assert_eq!(state.event_kind(), None);
        assert!(!state.has_duck_visit());
        assert_eq!((state.body_count(), state.collider_count()), (0, 0));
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
                if schedule.due_event_at(true, Some(reading), ClockLifePreset::Random, false)
                    == Some(ClockEventKind::NightSky)
                {
                    night_sky_picks += 1;
                }
            }
            night_sky_picks
        };

        let night_picks = count_picks(night);
        let day_picks = count_picks(noon);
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
    fn night_sky_clips_all_sky_and_room_primitives_inside_interior_bounds_across_aspects() {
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

            for target_tick in [60u64, 210, 725, 810, 1295, 1810] {
                while state
                    .night_sky_state()
                    .is_some_and(|s| s.ticks < target_tick)
                {
                    ClockScenario::step(&mut state, &[], TICK);
                }
                let frame = render_frame(&state);
                for layer_z in [0i32, crate::render::SHOT_LAYER] {
                    let Some(layer) = frame.layers.iter().find(|layer| layer.z == layer_z) else {
                        continue;
                    };
                    let skip = usize::from(layer_z == 0);
                    if layer_z == 0 {
                        assert!(
                            layer.primitives.len() > 20,
                            "aspect {aspect} tick {target_tick}: expected night sky primitives"
                        );
                    }
                    for (idx, prim) in layer.primitives.iter().enumerate().skip(skip) {
                        match prim {
                            RenderPrimitive::Circle(c) => {
                                assert!(
                                    c.center.x - c.radius >= sky.min.x - eps
                                        && c.center.x + c.radius <= sky.max.x + eps
                                        && c.center.y - c.radius >= sky.min.y - eps
                                        && c.center.y + c.radius <= sky.max.y + eps,
                                    "aspect {aspect} tick {target_tick} z={layer_z} circle #{idx} escaped sky {sky:?}: {c:?}"
                                );
                            }
                            RenderPrimitive::Polygon(p) => {
                                for pt in &p.points {
                                    assert!(
                                        pt.x >= sky.min.x - eps
                                            && pt.x <= sky.max.x + eps
                                            && pt.y >= sky.min.y - eps
                                            && pt.y <= sky.max.y + eps,
                                        "aspect {aspect} tick {target_tick} z={layer_z} polygon #{idx} point {pt:?} escaped sky {sky:?}"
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
                                        "aspect {aspect} tick {target_tick} z={layer_z} line #{idx} escaped sky {sky:?}: {l:?}"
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

    #[test]
    fn night_sky_meteorites_spawn_clear_of_digits_and_move_freely_across_seeds() {
        // Covers seed 10 (which previously spawned embedded inside a digit cell)
        // plus a broad seed sweep at 800x480 and narrow/wide aspects.
        for (aspect, seeds) in [
            (800.0_f32 / 480.0, (0u64..40).collect::<Vec<_>>()),
            (0.6_f32, vec![7, 10, 19]),
            (16.0_f32 / 9.0, vec![7, 10, 19]),
        ] {
            for seed in seeds {
                let mut state = ClockScenario::init(
                    ClockConfig {
                        aspect_ratio: aspect,
                        event_profile: ClockEventProfile::Off,
                        ..ClockConfig::default()
                    },
                    seed,
                );
                let reading = ClockReading::new(23, 58, 0)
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

                let mut seen_spawns: Vec<(BodyId, Vec2, f32)> = Vec::new();
                for _ in 0..NIGHT_SKY_TICKS {
                    ClockScenario::step(&mut state, &[], TICK);
                    let Some(crate::events::ActiveEvent::NightSky(event)) =
                        state.active_event.as_ref()
                    else {
                        break;
                    };
                    for m in &event.meteorites {
                        if let Some(entry) = seen_spawns.iter_mut().find(|e| e.0 == m.body_id) {
                            entry.2 = entry.2.max(m.pos.distance_to(entry.1));
                        } else {
                            assert!(
                                !circle_overlaps_digit(
                                    m.trail.front().copied().unwrap_or(m.pos),
                                    m.radius - 1e-3,
                                    &event.digit_boxes
                                ),
                                "aspect={aspect} seed={seed}: meteorite {:?} spawned overlapping a digit cell at {:?}",
                                m.body_id,
                                m.trail.front()
                            );
                            seen_spawns.push((m.body_id, m.pos, 0.0));
                        }
                    }
                }
                assert_eq!(
                    seen_spawns.len(),
                    2,
                    "aspect={aspect} seed={seed}: expected 2 meteorites"
                );
                for (id, start, max_travel) in seen_spawns {
                    assert!(
                        max_travel > 4.0,
                        "aspect={aspect} seed={seed}: meteorite {id:?} spawned at {start:?} stayed stuck (max_travel={max_travel:.3} m)"
                    );
                }
            }
        }
    }

    #[test]
    fn night_sky_startup_preserves_initial_deadline_for_dated_undated_and_only_night_sky() {
        // 1. Undated Calm startup keeps its initial deadline without redrawing.
        let mut undated = ClockScenario::init(
            ClockConfig {
                event_profile: ClockEventProfile::Calm,
                ..ClockConfig::default()
            },
            23,
        );
        let initial_undated = undated.next_event_tick().expect("initial Calm deadline");
        ClockScenario::step(
            &mut undated,
            &[ClockAction::set_reading(
                ClockReading::new(23, 58, 0).unwrap(),
            )],
            Duration::ZERO,
        );
        assert_eq!(undated.next_event_tick(), Some(initial_undated));
        step_ticks(&mut undated, 60);
        assert_eq!(undated.next_event_tick(), Some(initial_undated));

        // 2. Dated startup also keeps the same initial deadline when Calendar is
        //    off (so only Night Sky's initial eligibility is under test).
        let mut dated = ClockScenario::init(
            ClockConfig {
                event_profile: ClockEventProfile::Calm,
                events: ClockEvents {
                    calendar: false,
                    ..ClockEvents::default()
                },
                ..ClockConfig::default()
            },
            23,
        );
        let initial_dated = dated.next_event_tick().expect("initial dated deadline");
        ClockScenario::step(
            &mut dated,
            &[ClockAction::set_reading(
                ClockReading::new(23, 58, 0)
                    .unwrap()
                    .with_date(ClockDate::new(2026, 12, 24).unwrap()),
            )],
            Duration::ZERO,
        );
        assert_eq!(dated.next_event_tick(), Some(initial_dated));

        // 3. Night-Sky-only undated startup immediately has a scheduled deadline.
        let only_night_sky = ClockEvents {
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
            new_year: false,
            counting_sheep: false,
            calendar: false,
            night_sky: true,
        };
        let mut night_only = ClockScenario::init(
            ClockConfig {
                event_profile: ClockEventProfile::Calm,
                events: only_night_sky,
                ..ClockConfig::default()
            },
            23,
        );
        let first_due = night_only
            .next_event_tick()
            .expect("Night-Sky-only clock must schedule immediately without a date");
        ClockScenario::step(
            &mut night_only,
            &[ClockAction::set_reading(
                ClockReading::new(23, 58, 0).unwrap(),
            )],
            Duration::ZERO,
        );
        assert_eq!(night_only.next_event_tick(), Some(first_due));
    }

    #[test]
    fn night_sky_paused_reading_and_unknown_time_sync_colliders_and_clear_stale_shimmers() {
        let mut state = ClockScenario::init(
            ClockConfig {
                event_profile: ClockEventProfile::Off,
                ..ClockConfig::default()
            },
            7,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(ClockReading::new(23, 15, 0).unwrap()),
                ClockAction::preview_event(ClockEventKind::NightSky),
            ],
            Duration::ZERO,
        );
        // Step until a meteorite has spawned (installing NIGHT_SKY_DIGITS) and
        // created at least one digit impact shimmer.
        let mut saw_shimmer = false;
        for _ in 0..900 {
            ClockScenario::step(&mut state, &[], TICK);
            if let Some(crate::events::ActiveEvent::NightSky(event)) = state.active_event.as_ref()
                && event.statics_installed
                && !event.digit_shimmers.is_empty()
            {
                saw_shimmer = true;
                break;
            }
        }
        assert!(
            saw_shimmer,
            "expected installed digit colliders and shimmer"
        );

        let count_lit_cells = |s: &ClockState| -> usize {
            s.segments()
                .iter()
                .filter(|seg| seg.lit && seg.representation == SegmentRepresentation::Anchored)
                .map(|seg| seg.cells().count())
                .sum()
        };
        let count_digit_colliders = |s: &ClockState| -> usize {
            s.arena.world().map_or(0, |w| {
                w.collider_ids()
                    .filter(|c| c.entity == DIGITS_ENTITY)
                    .count()
            })
        };

        // Paused reading change (dt = ZERO): digit colliders must update immediately.
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(11, 11, 0).unwrap(),
            )],
            Duration::ZERO,
        );
        assert_eq!(count_digit_colliders(&state), count_lit_cells(&state));

        // Paused switch to unknown time (`--:--`): colliders shrink to the 4
        // dashes immediately and no shimmer remains over removed cells.
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_time_unknown()],
            Duration::ZERO,
        );
        assert_eq!(count_digit_colliders(&state), count_lit_cells(&state));
        if let Some(crate::events::ActiveEvent::NightSky(event)) = state.active_event.as_ref() {
            for shimmer in &event.digit_shimmers {
                assert!(
                    event
                        .digit_boxes
                        .iter()
                        .any(|cell| (cell.center - shimmer.center).length_squared() < 0.25),
                    "stale shimmer left over an unlit cell after switching to unknown time"
                );
            }
        }
    }

    #[test]
    fn night_sky_night_hour_window_matches_documented_boundaries() {
        assert!(!is_night_hour(ClockReading::new(21, 59, 59).unwrap()));
        assert!(is_night_hour(ClockReading::new(22, 0, 0).unwrap()));
        assert!(is_night_hour(ClockReading::new(22, 10, 0).unwrap()));
        assert!(is_night_hour(ClockReading::new(0, 0, 0).unwrap()));
        assert!(is_night_hour(ClockReading::new(6, 59, 59).unwrap()));
        assert!(!is_night_hour(ClockReading::new(7, 0, 0).unwrap()));
        assert!(!is_night_hour(ClockReading::new(12, 30, 0).unwrap()));
    }
}
