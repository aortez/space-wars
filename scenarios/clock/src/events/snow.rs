//! One snowfall in the run's arena. A parcel is either one moving body, a
//! single injection into WaterWorld, a packed unit in a deep snowdrift, an
//! exit, or an explicit recovery.
use super::{
    EventPhase, aquarium,
    duck::{self, ArenaTerrain, DuckEvent, arena::CourseGeometry},
};
use crate::{
    DisplaySnapshot, SegmentState,
    arena::{ClockArena, Owner, Population, ids::canonical::*},
    digits,
    evergreen::GrowIn,
    floor::responsive::{FloorShape, ResponsiveFloor, water_config},
    layout::Layout,
};
use engine_common::{ClockEventKind, ClockSnowAmount, ClockSnowState};
use engine_core::Vec2;
use engine_rapier::world::*;
use engine_water::{Parcel, WaterError, WaterWorld};
use rand::{Rng, SeedableRng, rngs::StdRng};
use std::cell::Cell;

pub(crate) const LIMIT: usize = 256;
pub(crate) const DRIFT_COLUMNS: usize = 24;
pub(crate) const SNOWMAN_BODIES: usize = 3;
const CONTACT_WORK: usize = LIMIT * 40;
const WATER_LIMIT: usize = 384;
pub(crate) const BUDGET: Population = Population::new(
    LIMIT + 1 + 1 + SNOWMAN_BODIES,
    LIMIT + aquarium::MAX_DIGIT_SOLIDS + DRIFT_COLUMNS + SNOWMAN_BODIES,
);
const FALL: u64 = 15 * 60;
const MELT: u64 = FALL + 3 * 60;
const DRAIN: u64 = MELT + 10 * 60;
const CLEAR: u64 = DRAIN + 10 * 60;
pub const TICKS: u64 = CLEAR + 2 * 60;

// A deep winter snowfall piles into sculpted drifts halfway up the digits and
// self-assembles a physical snowman before thawing cleanly into meltwater.
const DEEP_EMIT_CAP: usize = 340;
const DEEP_FALL: u64 = 18 * 60;
const DEEP_ASSEMBLE_END: u64 = DEEP_FALL + 5 * 60;
const DEEP_MELT: u64 = DEEP_ASSEMBLE_END + 11 * 60;
const DEEP_DRAIN: u64 = DEEP_MELT + 10 * 60;
const DEEP_CLEAR: u64 = DEEP_DRAIN + 8 * 60;
pub const DEEP_TICKS: u64 = DEEP_CLEAR + 2 * 60;

const DT: f64 = 1.0 / 60.0;

// Keep the visible pile size and give each clump the density of loose
// snow. With one meter of depth the water-equivalent area determines both
// the mass that loads a branch and the volume that reaches the floor.
pub(crate) const HALF: Vec2 = Vec2::new(0.8, 0.4);
const UNIT: u64 = 160_000;
const VOLUME: f64 = UNIT as f64 / 1e6;
const DENSITY: f32 = VOLUME as f32 / (4.0 * HALF.x * HALF.y);
const DIGITS: PhysicsId = PhysicsId::new(SNOW_DIGITS.start);
const FACE: BodyId = BodyId::new(DIGITS, BodyRole::PRIMARY);
const DRIFT_ID: PhysicsId = PhysicsId::new(SNOW_DRIFT.start);
const DRIFT_BODY: BodyId = BodyId::new(DRIFT_ID, BodyRole::PRIMARY);

pub(crate) const SNOWMAN_RADII: [f32; SNOWMAN_BODIES] = [3.0, 2.15, 1.55];
const SNOWMAN_DENSITY: f32 = 0.22;

// Contact-only ledges on the face, foliage and consolidated snowdrift must not
// suddenly push a branch or a visiting duck out of the dial. Only snow parcels
// and the physical snowman stand on CATCH ledges.
const ORDINARY: CollisionGroups = CollisionGroups::new(1, 1 | 2);
const FLAKE: CollisionGroups = CollisionGroups::new(2, 1 | 2 | 4);
pub(crate) const CATCH: CollisionGroups = CollisionGroups::new(4, 2);
pub(crate) fn prepare_contacts(world: &mut PhysicsWorld) {
    world.replace_solver_groups(CollisionGroups::ALL, ORDINARY);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Support {
    Air,
    Digit,
    Floor,
    Tree,
    Actor,
}

enum TreeContact {
    Never,
    SupportedAt(f32),
    Shed,
}

pub(crate) struct Flake {
    body: BodyId,
    slot: usize,
    pub position: Vec2,
    pub angle: f32,
    pub support: Support,
    pub drifting: bool,
    pub variant: usize,
    thaw: u64,
    settled_ticks: u16,
    tree_contact: TreeContact,
}

#[derive(Clone, Copy, Debug)]
struct Timings {
    fall: u64,
    melt: u64,
    drain: u64,
    clear: u64,
    total: u64,
    emit_cap: usize,
}

impl Timings {
    const FLURRY: Self = Self {
        fall: FALL,
        melt: MELT,
        drain: DRAIN,
        clear: CLEAR,
        total: TICKS,
        emit_cap: LIMIT,
    };

    const DEEP: Self = Self {
        fall: DEEP_FALL,
        melt: DEEP_MELT,
        drain: DEEP_DRAIN,
        clear: DEEP_CLEAR,
        total: DEEP_TICKS,
        emit_cap: DEEP_EMIT_CAP,
    };
}

/// Sculpted snowbank rising halfway up the digits during a deep snowfall.
pub(crate) struct Drift {
    pub left: f32,
    pub right: f32,
    pub floor_y: f32,
    pub target: [f32; DRIFT_COLUMNS],
    pub heights: [f32; DRIFT_COLUMNS],
    column_bumps: [f32; DRIFT_COLUMNS],
    pub packed_units: usize,
    peak_packed: usize,
    pub peak_height: f32,
    pub snowman_x: f32,
    pub facing: f32,
    collider_inserted: bool,
    last_sync_tick: u64,
}

impl Drift {
    fn new(layout: Layout, seed: u64, evergreen_xs: &[f32]) -> Self {
        let left = layout.bounds_min.x + layout.frame_width;
        let right = layout.bounds_max.x - layout.frame_width;
        let floor_y = layout.floor_y;
        let mut rng = StdRng::seed_from_u64(seed ^ 0x51a0_d41f_7e33_9c21);

        // Choose a snowman perch clear of resident evergreen trunks and framed
        // beside the center colon so the time stays legible.
        let candidates = [-28.0_f32, 28.0, -40.0, 40.0, -16.0, 16.0, 0.0];
        let start = rng.random_range(0..candidates.len());
        let min_x = left + 11.0;
        let max_x = right - 11.0;
        let snowman_x = (0..candidates.len())
            .map(|offset| candidates[(start + offset) % candidates.len()].clamp(min_x, max_x))
            .find(|&x| evergreen_xs.iter().all(|&tx| (x - tx).abs() >= 15.0))
            .unwrap_or_else(|| candidates[start].clamp(min_x, max_x));
        let facing = if snowman_x <= 0.0 { 1.0 } else { -1.0 };

        // Digits span face_origin.y (-18m) to face_origin.y + 9*pitch (+18m).
        // Halfway up the digits is y = 0m. Keep top clearance under the canopy
        // even on strip displays.
        let digit_bottom = layout.face_origin.y;
        let digit_mid = digit_bottom + 4.5 * layout.pitch;
        let max_top = (digit_mid + 3.2).min(layout.canopy_y - 16.0);
        let shelf_top = (digit_bottom + 3.2 * layout.pitch).min(layout.canopy_y - 21.0);
        let phase_a: f32 = rng.random_range(0.0..std::f32::consts::TAU);
        let phase_b: f32 = rng.random_range(0.0..std::f32::consts::TAU);

        let mut target = [0.0; DRIFT_COLUMNS];
        let span = (right - left).max(1.0);
        for (i, slot) in target.iter_mut().enumerate() {
            let u = (i as f32 + 0.5) / DRIFT_COLUMNS as f32;
            let x = left + u * span;
            // Deeper windblown flanks near the wooden rails, rolling hills
            // reaching halfway up the digits across the room.
            let edge_rise = (2.0 * u - 1.0).powi(2);
            let wave = 2.6 * (u * std::f32::consts::TAU * 1.4 + phase_a).sin()
                + 1.4 * (u * std::f32::consts::TAU * 2.7 + phase_b).cos();
            let mut top_y = (digit_mid - 1.6) + 3.8 * edge_rise + wave;
            // Smooth shelf around the snowman so its base settles squarely.
            let dist_snowman = ((x - snowman_x).abs() / 11.5).min(1.0);
            let shelf_weight = 1.0 - smoothstep_f32(dist_snowman);
            top_y = top_y * (1.0 - shelf_weight) + shelf_top * shelf_weight;
            // Gentle dip right around resident evergreen trunks so lit lower
            // foliage stays visible peeking out of the drift.
            for &tx in evergreen_xs {
                let d = ((x - tx).abs() / 14.0).min(1.0);
                let dip = 1.0 - smoothstep_f32(d);
                top_y -= dip * 4.2;
            }
            let clamped_top = top_y.clamp(floor_y + 4.0, max_top);
            *slot = (clamped_top - floor_y).max(0.0);
        }
        // One gentle 3-tap smoothing pass keeps wind-carved ridges silky without
        // sharp V-notches around trees or shelves.
        let raw = target;
        for i in 1..(DRIFT_COLUMNS - 1) {
            target[i] = 0.22 * raw[i - 1] + 0.56 * raw[i] + 0.22 * raw[i + 1];
        }

        Self {
            left,
            right,
            floor_y,
            target,
            heights: [0.0; DRIFT_COLUMNS],
            column_bumps: [0.0; DRIFT_COLUMNS],
            packed_units: 0,
            peak_packed: 0,
            peak_height: 0.0,
            snowman_x,
            facing,
            collider_inserted: false,
            last_sync_tick: 0,
        }
    }

    pub fn column_width(&self) -> f32 {
        (self.right - self.left) / DRIFT_COLUMNS as f32
    }

    pub fn column_center_x(&self, index: usize) -> f32 {
        self.left + (index as f32 + 0.5) * self.column_width()
    }

    pub fn column_for_x(&self, x: f32) -> usize {
        let u = ((x - self.left) / (self.right - self.left).max(1e-3)).clamp(0.0, 0.9999);
        (u * DRIFT_COLUMNS as f32) as usize
    }

    /// Interpolated snowdrift surface y coordinate at world `x`.
    pub fn surface_y(&self, x: f32) -> f32 {
        let span = (self.right - self.left).max(1e-3);
        let scaled = ((x - self.left) / span).clamp(0.0, 1.0) * DRIFT_COLUMNS as f32 - 0.5;
        let i0 = scaled.floor().clamp(0.0, (DRIFT_COLUMNS - 1) as f32) as usize;
        let i1 = (i0 + 1).min(DRIFT_COLUMNS - 1);
        let t = (scaled - i0 as f32).clamp(0.0, 1.0);
        let h = self.heights[i0] * (1.0 - t) + self.heights[i1] * t;
        self.floor_y + h
    }

    pub fn max_height(&self) -> f32 {
        self.heights.iter().copied().fold(0.0_f32, f32::max)
    }

    fn record_pack(&mut self, x: f32) {
        self.packed_units += 1;
        let col = self.column_for_x(x);
        for (offset, weight) in [(-1isize, 0.18_f32), (0, 0.36), (1, 0.18)] {
            let idx = col as isize + offset;
            if (0..DRIFT_COLUMNS as isize).contains(&idx) {
                let bump = &mut self.column_bumps[idx as usize];
                *bump = (*bump + weight).min(2.2);
            }
        }
    }

    fn update_heights(&mut self, tick: u64, timings: Timings) {
        let fill = if tick < timings.fall {
            let time_frac = smoothstep_f32(tick as f32 / timings.fall as f32);
            let pack_frac = (self.packed_units as f32 / 90.0).min(1.0);
            if self.packed_units == 0 {
                time_frac * 0.08
            } else {
                (time_frac * 0.65 + pack_frac * 0.35).min(1.0)
            }
        } else if tick < timings.melt {
            1.0
        } else if self.peak_packed > 0 {
            let remain = self.packed_units as f32 / self.peak_packed as f32;
            smoothstep_f32(remain.clamp(0.0, 1.0))
        } else {
            let melt_span = (timings.drain - timings.melt).max(1) as f32;
            let remain = 1.0 - ((tick - timings.melt) as f32 / melt_span).clamp(0.0, 1.0);
            smoothstep_f32(remain)
        };
        for i in 0..DRIFT_COLUMNS {
            let desired = (self.target[i] + self.column_bumps[i] * 0.35) * fill;
            // Smooth rate-limited glide so the drift never jumps abruptly.
            self.heights[i] += (desired - self.heights[i]) * 0.14;
            if fill == 0.0 && self.heights[i] < 0.04 {
                self.heights[i] = 0.0;
            }
        }
        self.peak_height = self.peak_height.max(self.max_height());
    }

    fn sync_collider(&mut self, world: &mut PhysicsWorld, tick: u64, force: bool) {
        if !force && tick.saturating_sub(self.last_sync_tick) < 6 {
            return;
        }
        self.last_sync_tick = tick;
        let half_w = self.column_width() * 0.52;
        let specs: Vec<_> = self
            .heights
            .iter()
            .enumerate()
            .filter_map(|(i, &h)| {
                if h < 0.25 {
                    return None;
                }
                let half_h = h * 0.5;
                Some(ColliderSpec {
                    local_position: Vec2::new(self.column_center_x(i), self.floor_y + half_h),
                    solver_groups: CATCH,
                    friction: 0.95,
                    restitution: 0.0,
                    ..ColliderSpec::cuboid(
                        ColliderId::new(DRIFT_ID, ColliderRole::PRIMARY, i as u16),
                        half_w,
                        half_h,
                    )
                })
            })
            .collect();
        if specs.is_empty() {
            self.remove_collider(world);
        } else if !self.collider_inserted {
            assert!(world.insert_body(
                DRIFT_BODY,
                BodySpec {
                    kind: BodyKind::Fixed,
                    ..Default::default()
                },
                &specs,
            ));
            self.collider_inserted = true;
        } else {
            assert!(world.replace_colliders(DRIFT_BODY, ColliderRole::PRIMARY, &specs));
        }
    }

    fn remove_collider(&mut self, world: &mut PhysicsWorld) {
        if self.collider_inserted {
            let _ = world.remove_entity(DRIFT_ID);
            self.collider_inserted = false;
        }
    }
}

/// One physical snowball of the self-assembling snowman.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Snowball {
    pub body: BodyId,
    pub position: Vec2,
    pub angle: f32,
    pub base_radius: f32,
    pub scale: f32,
    spawn_tick: u64,
}

/// Self-assembling physical 3-ball snowman standing on top of the deep drift.
pub(crate) struct Snowman {
    pub anchor_x: f32,
    pub facing: f32,
    pub balls: [Option<Snowball>; SNOWMAN_BODIES],
    pub assemble_start: u64,
    pub accessories: f32,
    pub melt_scale: f32,
    pub hat_tilt: f32,
}

impl Snowman {
    fn new(anchor_x: f32, facing: f32, assemble_start: u64) -> Self {
        Self {
            anchor_x,
            facing,
            balls: [None; SNOWMAN_BODIES],
            assemble_start,
            accessories: 0.0,
            melt_scale: 1.0,
            hat_tilt: -0.09 * facing,
        }
    }

    pub fn is_present(&self) -> bool {
        self.balls.iter().any(Option::is_some) && self.melt_scale > 0.08
    }

    fn spawn_ball(&mut self, index: usize, pos: Vec2, tick: u64, world: &mut PhysicsWorld) {
        let entity = PhysicsId::new(SNOWMAN.start + index as u64);
        let body = BodyId::new(entity, BodyRole::PRIMARY);
        let radius = SNOWMAN_RADII[index];
        let collider = ColliderSpec {
            density: SNOWMAN_DENSITY,
            friction: 0.95,
            restitution: 0.04,
            solver_groups: FLAKE,
            ..ColliderSpec::ball(ColliderId::new(entity, ColliderRole::PRIMARY, 0), radius)
        };
        let spec = BodySpec {
            position: pos,
            linear_velocity: Vec2::new(0.0, -1.5),
            angular_velocity: 0.0,
            linear_damping: 1.8,
            angular_damping: 4.5,
            soft_ccd_prediction: 0.4,
            ..Default::default()
        };
        assert!(world.insert_body(body, spec, &[collider]));
        self.balls[index] = Some(Snowball {
            body,
            position: pos,
            angle: 0.0,
            base_radius: radius,
            scale: 0.25,
            spawn_tick: tick,
        });
    }

    fn step(&mut self, tick: u64, drift: &Drift, timings: Timings, world: &mut PhysicsWorld) {
        if tick < self.assemble_start {
            return;
        }
        let elapsed = tick - self.assemble_start;
        // Sequential self-assembly over 5 seconds:
        // base (0.15s) -> torso (1.45s) -> head (2.65s) -> scarf/carrot/hat (3.5..5.0s).
        if tick < timings.melt {
            if self.balls[0].is_none() && elapsed >= 9 {
                let surface = drift.surface_y(self.anchor_x);
                let pos = Vec2::new(self.anchor_x, surface + SNOWMAN_RADII[0] + 0.15);
                self.spawn_ball(0, pos, tick, world);
            }
            if self.balls[1].is_none()
                && elapsed >= 87
                && let Some(base) = self.balls[0]
            {
                let pos = Vec2::new(
                    base.position.x,
                    base.position.y + SNOWMAN_RADII[0] + SNOWMAN_RADII[1] + 0.5,
                );
                self.spawn_ball(1, pos, tick, world);
            }
            if self.balls[2].is_none()
                && elapsed >= 159
                && let Some(torso) = self.balls[1]
            {
                let pos = Vec2::new(
                    torso.position.x,
                    torso.position.y + SNOWMAN_RADII[1] + SNOWMAN_RADII[2] + 0.45,
                );
                self.spawn_ball(2, pos, tick, world);
            }
            // Accessories appear smoothly over ticks 210..300 (3.5s..5.0s).
            self.accessories = smoothstep_f32((elapsed as f32 - 210.0) / 90.0);
        } else {
            let remain = if drift.peak_packed > 0 {
                (drift.packed_units as f32 / drift.peak_packed as f32).clamp(0.0, 1.0)
            } else {
                let span = (timings.drain - timings.melt).max(1) as f32;
                (1.0 - (tick - timings.melt) as f32 / span).clamp(0.0, 1.0)
            };
            self.melt_scale = remain.sqrt();
            self.hat_tilt = (-0.09 + (1.0 - self.melt_scale) * 0.48) * self.facing;
            if self.melt_scale <= 0.08 {
                self.remove_all(world);
                return;
            }
        }

        // Update visual growth scale for each snowball.
        for ball in self.balls.iter_mut().flatten() {
            let grow = smoothstep_f32((tick.saturating_sub(ball.spawn_tick)) as f32 / 54.0);
            ball.scale = (0.25 + 0.75 * grow) * self.melt_scale;
        }

        // Gentle upright stack alignment so the three snowballs stay stacked
        // naturally on the snowbank while still wobbling physically if bumped.
        if let Some(base) = self.balls[0] {
            if let Some(torso) = self.balls[1] {
                let dx = base.position.x - torso.position.x;
                if dx.abs() < 4.5 {
                    let motion = world.motion(torso.body).unwrap();
                    let ax = (dx * 16.0 - motion.linear_velocity.x * 4.5).clamp(-22.0, 22.0);
                    world.apply_velocity_delta(torso.body, Vec2::new(ax * DT as f32, 0.0), false);
                }
            }
            if let (Some(torso), Some(head)) = (self.balls[1], self.balls[2]) {
                let dx = torso.position.x - head.position.x;
                if dx.abs() < 3.8 {
                    let motion = world.motion(head.body).unwrap();
                    let ax = (dx * 18.0 - motion.linear_velocity.x * 5.0).clamp(-24.0, 24.0);
                    world.apply_velocity_delta(head.body, Vec2::new(ax * DT as f32, 0.0), false);
                }
            }
        }
    }

    fn observe(&mut self, world: &PhysicsWorld) {
        for slot in &mut self.balls {
            if let Some(ball) = slot {
                if let Some(motion) = world.motion(ball.body) {
                    ball.position = motion.position;
                    ball.angle = motion.angle;
                } else {
                    *slot = None;
                }
            }
        }
    }

    fn remove_all(&mut self, world: &mut PhysicsWorld) {
        for slot in &mut self.balls {
            if let Some(ball) = slot.take() {
                let _ = world.remove_entity(ball.body.entity);
            }
        }
    }
}

fn smoothstep_f32(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn choose_deep(start: &Start, amount: ClockSnowAmount, seed: u64, december: bool) -> bool {
    if !matches!(start, Start::Snow) {
        return false;
    }
    match amount {
        ClockSnowAmount::Flurry => false,
        ClockSnowAmount::Deep => true,
        ClockSnowAmount::Varied => {
            let mut x = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
            x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            x ^= x >> 31;
            let threshold = if december { 55 } else { 30 };
            (x % 100) < threshold
        }
    }
}

pub(crate) enum Start {
    Snow,
    Seed(GrowIn),
    Resident,
}

pub(crate) struct Snow {
    pub kind: ClockEventKind,
    pub growth: Option<GrowIn>,
    layout: Layout,
    pub tick: u64,
    timings: Timings,
    rng: StdRng,
    free_slots: Vec<usize>,
    pub flakes: Vec<Flake>,
    pub drift: Option<Drift>,
    pub snowman: Option<Snowman>,
    cells: Vec<aquarium::Obstacle>,
    pub water: WaterWorld,
    stats: ClockSnowState,
}

impl Snow {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        start: Start,
        amount: ClockSnowAmount,
        december: bool,
        evergreen_xs: &[f32],
        arena: &mut ClockArena,
        mut duck: Option<&mut DuckEvent>,
        layout: Layout,
        seed: u64,
        display: DisplaySnapshot,
        segments: &mut [SegmentState],
    ) -> Self {
        let deep = choose_deep(&start, amount, seed, december);
        let timings = if deep { Timings::DEEP } else { Timings::FLURRY };
        let kind = match start {
            Start::Snow => ClockEventKind::Snow,
            Start::Seed(_) | Start::Resident => ClockEventKind::Evergreen,
        };
        if let Some(actor) = duck.as_deref_mut() {
            actor.claim_arena(arena, kind);
        } else {
            ArenaTerrain::lease_panels(
                arena,
                layout,
                seed,
                ResponsiveFloor::new(
                    FloorShape {
                        max_gap: 1.8,
                        max_drop: 8.,
                        ..FloorShape::clock(layout)
                    },
                    0.0,
                ),
            );
            arena.claim(Owner::Event(kind));
        }
        let terrain = duck::leased_terrain(duck, &mut arena.vacant);
        let panels = terrain.responsive_floor();
        let pools = if let Some(floor) = panels {
            floor.shape.pools_at(floor.opening).to_vec()
        } else {
            CourseGeometry::from_terrain(terrain).water_pools()
        };
        let mut config = water_config(layout);
        config.max_parcels = WATER_LIMIT;
        if let Some(floor) = panels {
            config.exit_y -= floor.shape.max_drop;
        }
        config.retain_spill_shapes = true;
        let mut water = WaterWorld::new(config, pools).expect("snow on the visit's terrain");
        if let Some(floor) = panels {
            floor.shape.configure_at(&mut water, floor.opening);
        }
        let drift = deep.then(|| Drift::new(layout, seed, evergreen_xs));
        let snowman = drift
            .as_ref()
            .map(|d| Snowman::new(d.snowman_x, d.facing, timings.fall));
        let stats = ClockSnowState {
            deep_drift: deep,
            ..Default::default()
        };
        let mut snow = Self {
            kind,
            growth: match start {
                Start::Seed(growth) => Some(growth),
                _ => None,
            },
            layout,
            tick: 0,
            timings,
            rng: StdRng::seed_from_u64(seed),
            free_slots: (0..LIMIT).rev().collect(),
            flakes: Vec::with_capacity(LIMIT),
            drift,
            snowman,
            cells: Vec::new(),
            water,
            stats,
        };
        snow.synchronize(display, segments, arena);
        snow
    }

    pub fn synchronize(
        &mut self,
        display: DisplaySnapshot,
        segments: &mut [SegmentState],
        arena: &mut ClockArena,
    ) {
        digits::apply_snapshot(segments, display);
        let mut cells = Vec::new();
        aquarium::append_face_cells(&mut cells, self.layout, display, segments);
        if cells == self.cells {
            return;
        }
        let specs: Vec<_> = cells
            .iter()
            .enumerate()
            .map(|(i, cell)| {
                let half = (cell.max - cell.min) * 0.5;
                ColliderSpec {
                    local_position: (cell.min + cell.max) * 0.5,
                    solver_groups: CATCH,
                    friction: 0.95,
                    restitution: 0.,
                    ..ColliderSpec::cuboid(
                        ColliderId::new(DIGITS, ColliderRole::PRIMARY, i as u16),
                        half.x,
                        half.y,
                    )
                }
            })
            .collect();
        let world = arena.world_mut().unwrap();
        if self.cells.is_empty() {
            assert!(world.insert_body(
                FACE,
                BodySpec {
                    kind: BodyKind::Fixed,
                    ..Default::default()
                },
                &specs
            ));
        } else {
            assert!(world.replace_colliders(FACE, ColliderRole::PRIMARY, &specs));
        }
        self.cells = cells;
    }

    pub fn phase(&self) -> (EventPhase, u64) {
        if let Some(growth) = &self.growth {
            return (EventPhase::Growing, growth.elapsed);
        }
        let t = self.tick;
        let tm = self.timings;
        if t < tm.fall {
            (EventPhase::Snowing, t)
        } else if t < tm.melt {
            (EventPhase::Settling, t - tm.fall)
        } else if t < tm.drain {
            (EventPhase::Melting, t - tm.melt)
        } else if t < tm.clear {
            (EventPhase::Draining, t - tm.drain)
        } else {
            (EventPhase::Clearing, t - tm.clear)
        }
    }

    fn emit(&mut self, world: &mut PhysicsWorld) {
        let cap = self.timings.emit_cap;
        let fall = self.timings.fall;
        // Stratify the showers over time. A missed slot is never owed.
        if self.tick * cap as u64 / fall == (self.tick + 1) * cap as u64 / fall {
            return;
        }
        if self.stats.emitted >= cap || self.free_slots.is_empty() {
            self.stats.throttled += 1;
            return;
        }
        let edge = self.layout.bounds_max.x - self.layout.frame_width - HALF.x;
        let deep = self.drift.is_some();
        for _ in 0..6 {
            let x = self.rng.random_range(-edge..edge);
            let position = Vec2::new(x, self.layout.canopy_y - HALF.y);
            // Don't aim at already deep stacks. Incoming and displaced
            // parcels still collide normally and are never clipped to a cap.
            let mut layers = 0;
            let mut digit = self.cells.iter().any(|c| x >= c.min.x && x <= c.max.x);
            for f in &self.flakes {
                if (f.position.x - x).abs() >= HALF.x {
                    continue;
                }
                if f.support != Support::Air || f.drifting {
                    layers += 1;
                    digit |= f.support == Support::Digit;
                }
            }
            let target = if deep {
                (if digit { 0.85 } else { 2.4 }) * self.layout.pitch
            } else if digit {
                0.5 * self.layout.pitch
            } else {
                1.5 * self.layout.pitch
            };
            if (layers + 1) as f32 * HALF.y * 2.0 > target
                || !world.current_cuboid_is_clear(position, 0., HALF, CollisionGroups::ALL, &[])
            {
                continue;
            }
            self.insert(world, position);
            return;
        }
        self.stats.throttled += 1;
    }

    fn insert(&mut self, world: &mut PhysicsWorld, position: Vec2) {
        let Some(slot) = self.free_slots.pop() else {
            return;
        };
        let entity = PhysicsId::new(SNOW.start + slot as u64);
        let body = BodyId::new(entity, BodyRole::PRIMARY);
        let collider = ColliderSpec {
            density: DENSITY,
            friction: 1.0,
            restitution: 0.0,
            solver_groups: FLAKE,
            ..ColliderSpec::cuboid(
                ColliderId::new(entity, ColliderRole::PRIMARY, 0),
                HALF.x,
                HALF.y,
            )
        };
        let spec = BodySpec {
            position,
            linear_velocity: Vec2::new(self.rng.random_range(-4.0..4.0), -1.5),
            angular_velocity: self.rng.random_range(-0.8..0.8),
            linear_damping: 0.86,
            angular_damping: 2.5,
            soft_ccd_prediction: 0.35,
            ..Default::default()
        };
        assert!(world.insert_body(body, spec, &[collider]));
        let thaw = self.rng.random_range(self.timings.melt..self.timings.drain);
        self.flakes.push(Flake {
            body,
            slot,
            position,
            angle: 0.,
            support: Support::Air,
            drifting: true,
            variant: self.stats.emitted,
            settled_ticks: 0,
            tree_contact: TreeContact::Never,
            thaw,
        });
        self.stats.emitted += 1;
        self.stats.peak_live = self.stats.peak_live.max(self.flakes.len());
    }

    /// Pack settled floor flakes into the rising deep snowdrift so the storm
    /// stays crisp and swirling while keeping live rigid bodies well below LIMIT.
    fn pack_into_drift(&mut self, world: &mut PhysicsWorld) {
        let Some(drift) = self.drift.as_mut() else {
            return;
        };
        let mut live = self.flakes.len();
        let mut packed_this_tick = 0usize;
        self.flakes.retain(|f| {
            if packed_this_tick >= 4 {
                return true;
            }
            let buried = f.position.y < drift.surface_y(f.position.x) - 1.2;
            let settled_floor = f.support == Support::Floor && !f.drifting;
            let ready = buried
                || (settled_floor
                    && (f.settled_ticks >= 55 || (live > 140 && f.settled_ticks >= 18)));
            if !ready {
                return true;
            }
            assert!(world.remove_entity(f.body.entity));
            self.free_slots.push(f.slot);
            drift.record_pack(f.position.x);
            live -= 1;
            packed_this_tick += 1;
            false
        });
    }

    fn melt(&mut self, world: &mut PhysicsWorld) {
        self.flakes.retain(|f| {
            if f.thaw > self.tick {
                return true;
            }
            let motion = world.motion(f.body).unwrap();
            // A newly lit cell may have kicked a parcel above the water
            // solver's speed limit. Keep its mass in the arena until safe.
            if f64::from(motion.linear_velocity.length()) > water_config(self.layout).max_speed {
                self.stats.deferred += 1;
                return true;
            }
            match self.water.add_falling(Parcel {
                position: motion.position,
                velocity: motion.linear_velocity,
                volume: VOLUME,
                duration: 0.09,
                horizontal_bounds: None,
            }) {
                Ok(()) => {
                    assert!(world.remove_entity(f.body.entity));
                    self.free_slots.push(f.slot);
                    false
                }
                Err(WaterError::Capacity) => {
                    self.stats.deferred += 1;
                    true
                }
                Err(e) => panic!("snow melt: {e}"),
            }
        });

        // Thaw packed snowdrift units steadily into WaterWorld across [melt..drain).
        if let Some(drift) = self.drift.as_mut() {
            if drift.peak_packed == 0 && drift.packed_units > 0 {
                drift.peak_packed = drift.packed_units;
            }
            if drift.packed_units > 0 {
                let remaining_ticks = self.timings.drain.saturating_sub(self.tick).max(1) as usize;
                let quota = drift.packed_units.div_ceil(remaining_ticks);
                for _ in 0..quota {
                    let col = self.rng.random_range(0..DRIFT_COLUMNS);
                    let x = drift.column_center_x(col)
                        + self.rng.random_range(-0.4..0.4) * drift.column_width();
                    let y = drift.surface_y(x).max(drift.floor_y + 0.4);
                    match self.water.add_falling(Parcel {
                        position: Vec2::new(x, y),
                        velocity: Vec2::new(self.rng.random_range(-0.8..0.8), -1.2),
                        volume: VOLUME,
                        duration: 0.09,
                        horizontal_bounds: None,
                    }) {
                        Ok(()) => {
                            drift.packed_units -= 1;
                        }
                        Err(WaterError::Capacity) => {
                            self.stats.deferred += 1;
                            break;
                        }
                        Err(e) => panic!("snow drift melt: {e}"),
                    }
                }
            }
        }
    }

    pub fn step(&mut self, player: Option<&mut DuckEvent>, arena: &mut ClockArena) -> bool {
        if self.growth.is_some() {
            return false;
        }
        let world = arena.world_mut().unwrap();
        let tm = self.timings;
        if self.tick < tm.fall {
            self.emit(world);
            self.pack_into_drift(world);
        }
        if self.tick >= tm.melt {
            self.melt(world);
        }
        if let Some(drift) = self.drift.as_mut() {
            if self.tick == tm.melt && drift.peak_packed == 0 {
                drift.peak_packed = drift.packed_units;
            }
            drift.update_heights(self.tick, tm);
            let force = self.tick == tm.fall || self.tick == tm.melt || self.tick == tm.drain;
            drift.sync_collider(world, self.tick, force);
            if let Some(snowman) = self.snowman.as_mut() {
                snowman.step(self.tick, drift, tm, world);
            }
        }
        // A light crosswind works against air drag on moving flakes. A
        // pile never gets a sideways kick just for losing one manifold.
        let seconds = self.tick as f32 / 60.0;
        let wind_gain = if self.drift.is_some() { 0.088 } else { 0.065 };
        for f in self.flakes.iter().filter(|f| f.drifting) {
            let gust = (seconds * 1.8 + f.position.y * 0.055).sin()
                + 0.5 * (seconds * 3. + f.variant as f32).sin();
            world.apply_velocity_delta(f.body, Vec2::X * (gust * wind_gain), false);
        }
        let hull = player
            .as_deref()
            .and_then(|duck| duck.clearance_hull(world));
        if self.tick >= tm.clear {
            // Ease the load to zero before moving the panels. With n steps
            // left, retain (n - 1)²/n² of the remaining water. The last
            // drops then move the floor very little before lease release.
            let n = (tm.total - self.tick) as f64;
            self.water
                .reclaim_fraction((2.0 * n - 1.0) / (n * n))
                .unwrap();
        }
        if self.tick >= tm.drain {
            let terrain = duck::leased_terrain(player, &mut arena.vacant);
            if let Some(floor) = terrain.panels_mut() {
                floor.step_retained(&mut self.water, DT, 0.45, 0.025, hull, 1.0);
            }
        }
        if self.tick >= tm.melt {
            self.water.step(DT).expect("fixed meltwater step");
            self.stats.peak_water_parcels = self
                .stats
                .peak_water_parcels
                .max(self.water.parcels().len());
        }
        self.tick += 1;
        self.tick == tm.total
    }

    pub fn observe(&mut self, arena: &mut ClockArena) -> bool {
        let world = arena.world_mut().unwrap();
        let work = Cell::new(CONTACT_WORK);
        let mut below = [None; LIMIT];
        let mut supports = [Support::Air; LIMIT];
        let mut freed = Vec::new();
        self.flakes.retain_mut(|f| {
            let motion = world.motion(f.body).unwrap();
            f.position = motion.position;
            f.angle = motion.angle;
            f.drifting = motion.linear_velocity.y < -2.0;
            if f.position.y < self.layout.bounds_min.y - 1.0
                || f.position.x.abs() > self.layout.bounds_max.x + 1.0
            {
                assert!(world.remove_entity(f.body.entity));
                freed.push(f.slot);
                self.stats.exited += UNIT;
                return false;
            }
            let id = ColliderId::new(f.body.entity, ColliderRole::PRIMARY, 0);
            let slot = f.slot;
            let mut best = 0.2;
            for c in world.surface_contacts_bounded(id, &work) {
                if c.normal.y <= best || c.separation > 0.055 {
                    continue;
                }
                let other = c.collider.entity.value();
                best = c.normal.y;
                below[slot] = None;
                supports[slot] = if SNOW.contains(&other) {
                    below[slot] = Some((other - SNOW.start) as usize);
                    Support::Air
                } else if EVERGREEN.contains(&other) {
                    Support::Tree
                } else if SNOW_DIGITS.contains(&other)
                    || WOOD_LEDGES.contains(&other)
                    || STRANDED_PERCHES.contains(&other)
                {
                    Support::Digit
                } else if DUCK.contains(&other) || CROW.contains(&other) {
                    Support::Actor
                } else {
                    // Includes the floor, consolidated SNOW_DRIFT, and SNOWMAN.
                    Support::Floor
                };
            }
            true
        });
        self.free_slots.extend(freed);
        // Resolve each stack to its supporting material, counting a parcel
        // only once even when the solver has several points under it.
        let live = self.flakes.len();
        for f in &mut self.flakes {
            let mut i = f.slot;
            for _ in 0..live {
                let Some(next) = below[i] else { break };
                i = next;
            }
            // Count distinct clumps that have dropped clear of a branch.
            // Ignore flickering contacts and later bounces through the tree.
            match f.tree_contact {
                TreeContact::Shed => {}
                _ if supports[i] == Support::Tree => {
                    f.tree_contact = TreeContact::SupportedAt(f.position.y);
                }
                TreeContact::SupportedAt(y) if y - f.position.y > 2.0 * HALF.y => {
                    self.stats.shed += 1;
                    f.tree_contact = TreeContact::Shed;
                }
                _ => {}
            }
            f.support = supports[i];
            if f.support == Support::Floor && !f.drifting {
                f.settled_ticks = f.settled_ticks.saturating_add(1);
            } else {
                f.settled_ticks = 0;
            }
        }
        if let Some(snowman) = self.snowman.as_mut() {
            snowman.observe(world);
        }
        self.stats.peak_contacts = self.stats.peak_contacts.max(CONTACT_WORK - work.get());
        self.stats.peak_tree_load_kg = self
            .stats
            .peak_tree_load_kg
            .max(self.diagnostics().tree_load_kg);
        self.tick >= self.timings.total
    }

    pub fn diagnostics(&self) -> ClockSnowState {
        let mut s = self.stats;
        s.ticks = self.tick;
        let packed = self.drift.as_ref().map_or(0, |d| d.packed_units);
        s.admitted = s.emitted as u64 * UNIT;
        s.frozen = (self.flakes.len() + packed) as u64 * UNIT;
        s.on_floor = packed;
        for f in &self.flakes {
            match f.support {
                Support::Digit => s.on_digits += 1,
                Support::Tree => s.on_tree += 1,
                Support::Floor => s.on_floor += 1,
                Support::Actor => s.on_actor += 1,
                Support::Air => s.airborne += 1,
            }
        }
        s.tree_load_kg = s.on_tree as u64 * (UNIT / 1000);
        s.deep_drift = self.drift.is_some();
        s.snowman_present = self.snowman.as_ref().is_some_and(Snowman::is_present);
        s.peak_drift_milli = self
            .drift
            .as_ref()
            .map_or(0, |d| (d.peak_height * 1000.0).round().max(0.0) as u32);
        let water = self.water.stats();
        let units = |v: f64| (v * 1e6).round() as u64;
        s.melted = units(water.injected);
        s.pooled = units(water.pooled);
        s.in_flight = units(water.in_flight);
        s.drained = units(water.drained);
        s.reclaimed_water = units(water.reclaimed);
        s
    }

    pub fn release(&mut self, player: Option<&mut DuckEvent>, arena: &mut ClockArena) {
        let packed = self.drift.as_ref().map_or(0, |d| d.packed_units);
        self.stats.finished = true;
        self.stats.interrupted = self.tick < self.timings.total;
        self.stats.reclaimed_snow = (self.flakes.len() + packed) as u64 * UNIT;
        self.flakes.clear();
        if let Some(world) = arena.world_mut() {
            if let Some(snowman) = self.snowman.as_mut() {
                snowman.remove_all(world);
            }
            if let Some(drift) = self.drift.as_mut() {
                drift.packed_units = 0;
                drift.remove_collider(world);
            }
            world.replace_solver_groups(ORDINARY, CollisionGroups::ALL);
        }
        self.water.reclaim();
        duck::end_lease(player, arena, self.kind);
    }
}

#[cfg(test)]
mod tests;
