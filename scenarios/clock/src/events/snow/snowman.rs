//! Pixel-art solid-physics snowman built as Act 2 of a deep snowfall.
//!
//! Every snow block's mass and cross-sectional area is genuinely carved out of
//! `Snowpack` as the visiting Duck rolls snowballs across the upwind drift:
//! `PIXEL = 0.375 m` (`3/8 m`), so `16 * PIXEL^2 = 2.25 m^2 = PACK_AREA` and
//! `1 pixel cell = 10,000 micro-units` (`0.01 m^2` water equivalent). Carved
//! area, rendered snow-pixel area, and Rapier cuboid area match identically,
//! and Act 3 melts strictly one pixel row per step while preserving each tier's
//! lower face in world space.
use super::{CROW, DUCK_RADIUS, PACK_AREA, SNOWMAN, SNOWMAN_GROUP, Snowpack, UNIT};
use crate::{events::duck::flaps::DoorPanel, layout::Layout};
use engine_core::Vec2;
use engine_rapier::world::*;
use engine_water::{Parcel, WaterError, WaterWorld};
use rand::{Rng, rngs::StdRng};
use std::f32::consts::PI;

pub(crate) const SNOWMAN_TIERS: usize = 3;
/// Exact `3/8 m` pixel size so `16` cells equal `PACK_AREA` (`2.25 m^2`) and
/// `1` cell equals `10,000` water micro-units (`UNIT / 16`), with zero float or
/// integer rounding remainder across build, rolling, and row-by-row melt.
pub(crate) const PIXEL: f32 = 0.375;
pub(crate) const CELLS_PER_UNIT: usize = 16;
pub(crate) const CELL_MICRO_UNITS: u64 = UNIT / CELLS_PER_UNIT as u64;
const SNOW_DENSITY: f32 = (CELL_MICRO_UNITS as f32 / 1e6) / (PIXEL * PIXEL);

/// Total Act 2 build + admire + calm showcase window before melting.
pub(crate) const BUILD_WINDOW_TICKS: u64 = 22 * 60;

const DOOR_HEIGHT_RADII: f32 = 3.2;
// Standing offset from `build_x` derived from the rendered duck silhouette:
// Base half-width (2.25 m) + max leaning bill reach ((7.0 + 0.36 * 2.0) * 1.5 * 0.33 = 3.82 m)
// = 6.07 m, plus 0.53 m visual clearance margin.
const STAND_OFFSET: f32 = 6.6;
// Start opening the exit flap ahead of departure so its 20-tick opening arc
// completes before Duck starts walking toward the doorway.
const EXIT_DOOR_LEAD_TICKS: u64 = 22;

// Single-flank continuous choreography timestamps relative to `start_tick`.
const DOOR_OPEN_END: u64 = 26;
const ARRIVE_END: u64 = 140;
const BASE_ROLL_END: u64 = 335;
const TORSO_WALK_END: u64 = 415;
const TORSO_ROLL_END: u64 = 575;
const TORSO_LIFT_END: u64 = 625;
const HEAD_WALK_END: u64 = 675;
const HEAD_ROLL_END: u64 = 760;
const HEAD_LIFT_END: u64 = 805;
const CROW_ARRIVE_START: u64 = 715;
const DRESS_END: u64 = 875;
const HAT_PLACE_END: u64 = 925;
const ADMIRE_END: u64 = 1060;
const DEPART_WALK_END: u64 = 1185;

#[derive(Clone, Copy, Debug)]
pub(crate) struct TierSpec {
    pub cols: usize,
    pub rows: usize,
    pub max_units: usize,
}

impl TierSpec {
    pub const fn full_half(self) -> Vec2 {
        Vec2::new(
            self.cols as f32 * PIXEL * 0.5,
            self.rows as f32 * PIXEL * 0.5,
        )
    }

    pub const fn half_for_rows(self, rows: usize) -> Vec2 {
        Vec2::new(self.cols as f32 * PIXEL * 0.5, rows as f32 * PIXEL * 0.5)
    }

    pub const fn row_micro_units(self) -> u64 {
        self.cols as u64 * CELL_MICRO_UNITS
    }

    pub const fn full_micro_units(self) -> u64 {
        (self.cols * self.rows) as u64 * CELL_MICRO_UNITS
    }
}

pub(crate) const TIER_SPECS: [TierSpec; SNOWMAN_TIERS] = [
    // Base: 12x8 pixels (4.50m x 3.00m) = 96 cells = 6 clumps (13.50 m^2)
    TierSpec {
        cols: 12,
        rows: 8,
        max_units: 6,
    },
    // Torso: 10x8 pixels (3.75m x 3.00m) = 80 cells = 5 clumps (11.25 m^2)
    TierSpec {
        cols: 10,
        rows: 8,
        max_units: 5,
    },
    // Head: 8x6 pixels (3.00m x 2.25m) = 48 cells = 3 clumps (6.75 m^2)
    TierSpec {
        cols: 8,
        rows: 6,
        max_units: 3,
    },
];

#[cfg(test)]
pub(crate) const TOTAL_SNOWMAN_UNITS: usize = 6 + 5 + 3;

/// One solid physical Rapier cuboid tier of the pixel-art snowman.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tier {
    pub index: usize,
    pub body: BodyId,
    pub position: Vec2,
    pub angle: f32,
    pub half: Vec2,
    pub visible_rows: usize,
    pub micro_units: u64,
}

impl Tier {
    #[cfg(test)]
    pub fn area(self) -> f32 {
        4.0 * self.half.x * self.half.y
    }
}

/// Visual state of a pixel snowball currently being rolled or lifted by Duck.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RollingBall {
    pub position: Vec2,
    pub angle: f32,
    pub units: usize,
    pub target_tier: usize,
}

impl RollingBall {
    #[cfg(test)]
    pub fn area(self) -> f32 {
        self.units as f32 * PACK_AREA
    }

    /// Half-height of the exact-area pixel snowball for `units` (`1..=6`).
    pub fn half_height(units: usize) -> f32 {
        let rows = match units {
            0 | 1 => 4,
            2 | 3 => 6,
            4 | 5 => 8,
            _ => 10,
        };
        rows as f32 * PIXEL * 0.5
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct BuilderDuck {
    pub position: Vec2,
    pub facing: f32,
    pub stride: f32,
    pub lean: f32,
    pub hop: f32,
    pub present: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct BuilderCrow {
    pub position: Vec2,
    pub facing_right: bool,
    pub wing: Option<f32>,
    pub lean: f32,
    pub hop: f32,
    pub carrying_hat: bool,
    pub carrying_carrot: bool,
    pub present: bool,
}

/// Pixel-art solid-physics snowman and the Duck + Crow helpers that build it.
pub(crate) struct Snowman {
    layout: Layout,
    pub start_tick: u64,
    pub build_x: f32,
    pub facing: f32,
    /// Side (`-1.0` left or `+1.0` right) where Duck enters, rolls, and exits.
    pub duck_side: f32,
    pub tiers: [Option<Tier>; SNOWMAN_TIERS],
    pub rolling: Option<RollingBall>,
    pub duck: BuilderDuck,
    pub crow: BuilderCrow,
    pub door_open: f32,
    /// Accessory reveal progress: 0..1 across dressing phase.
    pub accessories: f32,
    pub hat_placed: bool,
    pub hat_tilt: f32,
    pub thaw_start_rows: usize,
    /// Suppresses helper duck and halts any unperformed construction when a
    /// real player/visiting duck owns the room.
    pub duck_suppressed: bool,
    /// Suppresses helper crow and halts any unperformed dressing/hat placement
    /// when a real crow visit is active.
    pub crow_suppressed: bool,
    /// Compacted foundation column range `(lo, hi)` kept flat while standing.
    pad_cols: (usize, usize),
}

impl Snowman {
    fn safe_bounds(layout: Layout, pack: &Snowpack) -> (f32, f32, f32) {
        let inner_edge = layout.bounds_max.x - layout.frame_width;
        let door_height = DUCK_RADIUS * DOOR_HEIGHT_RADII;
        // Keep Duck at floor level whenever any silhouette pixel (up to 3.47 m
        // bill reach) could pass beneath the 90°-swung door panel.
        let door_clear_abs = (inner_edge - door_height - 4.0).max(0.0);
        let safe_margin = ((pack.right - pack.left) * 0.35).min(door_height + 4.0);
        let safe_left = pack.left + safe_margin;
        let safe_right = pack.right - safe_margin;
        (door_clear_abs, safe_left, safe_right)
    }

    /// Attempt to start Act 2 on the settled snowpack. Returns `None` if a
    /// visiting/player duck already owns the room, if the snowpack lacks real
    /// snow depth, or if no continuous supported bank connects to a door.
    pub fn try_new(
        layout: Layout,
        pack: &mut Snowpack,
        start_tick: u64,
        world: &mut PhysicsWorld,
        has_duck_visit: bool,
        has_crow_visit: bool,
    ) -> Option<Self> {
        if has_duck_visit || pack.packed_units < 45 {
            return None;
        }
        let (door_clear_abs, safe_left, safe_right) = Self::safe_bounds(layout, pack);
        let (col, duck_side) = pack.choose_snowman_site(
            layout,
            world,
            STAND_OFFSET,
            safe_left,
            safe_right,
            door_clear_abs,
        )?;
        let build_x = pack.column_center_x(col);
        let facing = if build_x <= 0.0 { 1.0 } else { -1.0 };
        let outer_x = duck_side * (layout.bounds_max.x + DUCK_RADIUS * 3.8);

        // Level the foundation pad conservatively right before building so the
        // solid flat-bottomed pixel base sits dead-level.
        let pad_cols = pack.flatten_pad(col);
        pack.sync_collider(world, start_tick, true);

        let crow_outer_x = -duck_side * (layout.bounds_max.x + 8.0);
        let crow_cruise_y = (layout.canopy_y - 5.0).max(layout.floor_y + 24.0);

        Some(Self {
            layout,
            start_tick,
            build_x,
            facing,
            duck_side,
            tiers: [None; SNOWMAN_TIERS],
            rolling: None,
            duck: BuilderDuck {
                position: Vec2::new(outer_x, layout.floor_y + DUCK_RADIUS),
                facing: -duck_side,
                stride: 0.0,
                lean: 0.0,
                hop: 0.0,
                present: true,
            },
            crow: BuilderCrow {
                position: Vec2::new(crow_outer_x, crow_cruise_y),
                facing_right: duck_side > 0.0,
                wing: Some(0.0),
                lean: 0.0,
                hop: 0.0,
                carrying_hat: true,
                carrying_carrot: true,
                present: false,
            },
            door_open: 0.0,
            accessories: 0.0,
            hat_placed: false,
            hat_tilt: -0.06 * facing,
            thaw_start_rows: 0,
            duck_suppressed: false,
            crow_suppressed: has_crow_visit,
            pad_cols,
        })
    }

    pub fn pad_cols(&self) -> (usize, usize) {
        self.pad_cols
    }

    /// Total snow mass in water micro-units held across placed solid tiers
    /// plus any snowball currently being rolled.
    pub fn total_micro_units(&self) -> u64 {
        let placed: u64 = self.tiers.iter().flatten().map(|t| t.micro_units).sum();
        let rolling = self.rolling.map_or(0, |r| r.units as u64 * UNIT);
        placed + rolling
    }

    /// Combined cross-sectional snow area (`m^2`) held across placed solid
    /// cuboid tiers plus any snowball currently being rolled.
    #[cfg(test)]
    pub fn total_area(&self) -> f32 {
        let placed: f32 = self.tiers.iter().flatten().map(|t| t.area()).sum();
        let rolling = self.rolling.map_or(0.0, RollingBall::area);
        placed + rolling
    }

    #[cfg(test)]
    pub fn placed_tier_count(&self) -> usize {
        self.tiers.iter().filter(|t| t.is_some()).count()
    }

    pub fn total_visible_rows(&self) -> usize {
        self.tiers.iter().flatten().map(|t| t.visible_rows).sum()
    }

    /// Hinged wooden doorway on the helper duck's entry/exit side.
    pub fn door(&self) -> Option<DoorPanel> {
        if self.door_open <= 0.005 {
            return None;
        }
        let bottom = self.layout.floor_y;
        let top = bottom + DUCK_RADIUS * DOOR_HEIGHT_RADII;
        let inward = -self.duck_side;
        let edge = if self.duck_side < 0.0 {
            self.layout.bounds_min.x
        } else {
            self.layout.bounds_max.x
        };
        Some(DoorPanel {
            bottom,
            top,
            hinge: Vec2::new(edge, top),
            angle: inward * self.door_open * std::f32::consts::FRAC_PI_2,
            width: self.layout.frame_width,
            inward,
        })
    }

    fn tier_collider(index: usize, visible_rows: usize) -> ColliderSpec {
        let spec = TIER_SPECS[index];
        let half = spec.half_for_rows(visible_rows);
        let entity = PhysicsId::new(SNOWMAN.start + index as u64);
        ColliderSpec {
            density: SNOW_DENSITY,
            friction: 0.92,
            restitution: 0.02,
            solver_groups: SNOWMAN_GROUP,
            ..ColliderSpec::cuboid(
                ColliderId::new(entity, ColliderRole::PRIMARY, 0),
                half.x,
                half.y,
            )
        }
    }

    fn spawn_tier(
        &mut self,
        index: usize,
        units: usize,
        pack: &mut Snowpack,
        world: &mut PhysicsWorld,
    ) {
        let spec = TIER_SPECS[index];
        if self.tiers[index].is_some() {
            for _ in 0..units {
                pack.deposit_avoiding(self.build_x, PACK_AREA, Some(self.pad_cols));
            }
            return;
        }
        if units < spec.max_units {
            // Never inflate a partial snowball into a full-size cuboid.
            for _ in 0..units {
                pack.deposit_avoiding(self.build_x, PACK_AREA, Some(self.pad_cols));
            }
            return;
        }
        if units > spec.max_units {
            for _ in 0..(units - spec.max_units) {
                pack.deposit_avoiding(self.build_x, PACK_AREA, Some(self.pad_cols));
            }
        }
        let half = spec.full_half();
        let (pos, angle) = match index {
            0 => (
                Vec2::new(self.build_x, pack.solid_top_y(self.build_x) + half.y + 0.02),
                0.0,
            ),
            1 => {
                if let Some(base) = self.tiers[0] {
                    let up = Vec2::new(0.0, base.half.y + half.y + 0.02).rotate_radians(base.angle);
                    (base.position + up, base.angle)
                } else {
                    (
                        Vec2::new(self.build_x, pack.solid_top_y(self.build_x) + half.y + 0.02),
                        0.0,
                    )
                }
            }
            _ => {
                if let Some(torso) = self.tiers[1] {
                    let up =
                        Vec2::new(0.0, torso.half.y + half.y + 0.02).rotate_radians(torso.angle);
                    (torso.position + up, torso.angle)
                } else if let Some(base) = self.tiers[0] {
                    let up = Vec2::new(0.0, base.half.y + half.y + 0.02).rotate_radians(base.angle);
                    (base.position + up, base.angle)
                } else {
                    (
                        Vec2::new(self.build_x, pack.solid_top_y(self.build_x) + half.y + 0.02),
                        0.0,
                    )
                }
            }
        };
        let entity = PhysicsId::new(SNOWMAN.start + index as u64);
        let body = BodyId::new(entity, BodyRole::PRIMARY);
        let collider = Self::tier_collider(index, spec.rows);
        let body_spec = BodySpec {
            position: pos,
            angle,
            linear_velocity: Vec2::new(0.0, -0.15),
            angular_velocity: 0.0,
            linear_damping: 0.9,
            angular_damping: 2.2,
            soft_ccd_prediction: 0.35,
            ..Default::default()
        };
        assert!(world.insert_body(body, body_spec, &[collider]));
        self.tiers[index] = Some(Tier {
            index,
            body,
            position: pos,
            angle,
            half,
            visible_rows: spec.rows,
            micro_units: spec.full_micro_units(),
        });
    }

    /// Carve up to `want_units` from `pack` at `x` into `self.rolling`.
    fn carve_into_rolling(
        &mut self,
        target_tier: usize,
        want_units: usize,
        ball_x: f32,
        ball_pos: Vec2,
        angle: f32,
        pack: &mut Snowpack,
    ) {
        let mut units = self.rolling.map_or(0, |r| {
            if r.target_tier == target_tier {
                r.units
            } else {
                0
            }
        });
        while units < want_units && pack.scoop_unit(ball_x, Some(self.pad_cols)) {
            units += 1;
        }
        if units > 0 {
            self.rolling = Some(RollingBall {
                position: ball_pos,
                angle,
                units,
                target_tier,
            });
        }
    }

    /// Return any unplaced rolling snow back to `Snowpack` (conserving exact
    /// mass and area).
    pub fn drop_rolling_to_pack(&mut self, pack: &mut Snowpack) {
        if let Some(ball) = self.rolling.take() {
            for _ in 0..ball.units {
                pack.deposit_avoiding(ball.position.x, PACK_AREA, Some(self.pad_cols));
            }
        }
    }

    /// End Act 2 cleanly before Act 3 melting starts, returning any unfinished
    /// rolling snow to the snowpack and hiding helpers/door.
    pub fn finish_build(&mut self, pack: &mut Snowpack) {
        self.drop_rolling_to_pack(pack);
        self.duck.present = false;
        self.crow.present = false;
        self.door_open = 0.0;
    }

    /// Advance the bird-building choreography while `tick < melt_tick`.
    pub fn step_build(
        &mut self,
        tick: u64,
        melt_tick: u64,
        pack: &mut Snowpack,
        world: &mut PhysicsWorld,
        has_duck_visit: bool,
    ) {
        if tick >= melt_tick || tick < self.start_tick {
            self.finish_build(pack);
            return;
        }

        // Explicit suppression transitions: if a player/visiting duck or rival
        // crow enters, immediately hide the helper, return any unfinished
        // rolling snowball to `Snowpack`, and halt unperformed actions so
        // nothing builds or decorates invisibly.
        if has_duck_visit && !self.duck_suppressed {
            self.duck_suppressed = true;
            self.duck.present = false;
            self.door_open = 0.0;
            self.drop_rolling_to_pack(pack);
        }
        let rival_crow = world.entity_ids().any(|id| CROW.contains(&id.value()));
        if rival_crow && !self.crow_suppressed {
            self.crow_suppressed = true;
            self.crow.present = false;
        }

        let elapsed = tick - self.start_tick;
        let (door_clear_abs, safe_left, safe_right) = Self::safe_bounds(self.layout, pack);
        let outer_x = self.duck_side * (self.layout.bounds_max.x + DUCK_RADIUS * 3.8);

        // Single-flank continuous positions on `duck_side`: Duck stays strictly
        // outside the solid Base cuboid (even at peak rolling lean), clear of
        // the swinging door panel, and past the vertical doorway ramp so every
        // rolling phase starts and stays on the snowpack crest.
        let upwind = self.duck_side;
        let push_dir = -upwind;
        let avail_to_door =
            (door_clear_abs - (self.build_x + upwind * STAND_OFFSET) * upwind).max(0.0);
        let ramp_len = (avail_to_door * 0.35).clamp(0.5, 4.8);
        let (roll_left, roll_right) = if door_clear_abs > ramp_len + 0.5 {
            (
                (-door_clear_abs + ramp_len).max(safe_left),
                (door_clear_abs - ramp_len).min(safe_right),
            )
        } else {
            (safe_left, safe_right)
        };
        let (roll_left, roll_right) = if roll_left <= roll_right {
            (roll_left, roll_right)
        } else {
            (safe_left, safe_right)
        };
        let stand_x = (self.build_x + upwind * STAND_OFFSET).clamp(roll_left, roll_right);
        let base_start_x = (self.build_x + upwind * 17.5).clamp(roll_left, roll_right);
        let torso_start_x = (self.build_x + upwind * 15.0).clamp(roll_left, roll_right);
        let head_start_x = (self.build_x + upwind * 11.2).clamp(roll_left, roll_right);
        let admire_x = (self.build_x + upwind * 9.2).clamp(roll_left, roll_right);

        // Smooth continuous vertical ramp: strictly at floor level underneath
        // the open door panel, blending smoothly onto the snowpack crest inside.
        let floor_y = self.layout.floor_y;
        let duck_ground_y = |x: f32, pack: &Snowpack| -> f32 {
            let ax = x.abs();
            if ax >= door_clear_abs {
                floor_y + DUCK_RADIUS
            } else {
                let ramp = smoothstep(((door_clear_abs - ax) / ramp_len).clamp(0.0, 1.0));
                lerp(
                    floor_y + DUCK_RADIUS,
                    pack.surface_y(x) + DUCK_RADIUS * 0.88,
                    ramp,
                )
            }
        };

        // --- DUCK & ROLLING SNOWBALL CHOREOGRAPHY ---
        self.duck.lean = 0.0;
        self.duck.hop = 0.0;
        self.duck.stride = 0.0;
        if self.duck_suppressed {
            self.duck.present = false;
            self.door_open = 0.0;
        } else if elapsed < DOOR_OPEN_END {
            // Wait outside the closed wall while the wooden door swings open.
            self.duck.position = Vec2::new(outer_x, floor_y + DUCK_RADIUS);
            self.duck.facing = push_dir;
            self.duck.present = true;
        } else if elapsed < ARRIVE_END {
            let u =
                smoothstep((elapsed - DOOR_OPEN_END) as f32 / (ARRIVE_END - DOOR_OPEN_END) as f32);
            let x = lerp(outer_x, base_start_x, u);
            self.duck.position = Vec2::new(x, duck_ground_y(x, pack));
            self.duck.facing = (base_start_x - outer_x).signum();
            if self.duck.facing == 0.0 {
                self.duck.facing = push_dir;
            }
            self.duck.stride = if u > 0.02 && u < 0.96 {
                ((tick / 6) % 2) as f32
            } else {
                0.0
            };
            self.duck.present = true;
        } else if elapsed < BASE_ROLL_END {
            let u = smoothstep((elapsed - ARRIVE_END) as f32 / (BASE_ROLL_END - ARRIVE_END) as f32);
            let duck_x = lerp(base_start_x, stand_x, u);
            let ball_start = base_start_x + push_dir * 2.4;
            let ball_x = lerp(ball_start, self.build_x, u);
            let carve_u = (u / 0.72).clamp(0.0, 1.0);
            let want = ((carve_u * TIER_SPECS[0].max_units as f32).ceil() as usize)
                .clamp(1, TIER_SPECS[0].max_units);
            let r = RollingBall::half_height(want);
            let ball_pos = Vec2::new(ball_x, pack.surface_y(ball_x) + r);
            self.carve_into_rolling(0, want, ball_x, ball_pos, -push_dir * u * 7.5, pack);
            self.duck.position = Vec2::new(duck_x, duck_ground_y(duck_x, pack));
            self.duck.facing = push_dir;
            self.duck.lean = 0.36;
            self.duck.stride = ((tick / 6) % 2) as f32;
            self.duck.present = true;
        } else if elapsed == BASE_ROLL_END {
            let units = self.rolling.take().map_or(0, |r| r.units);
            self.pad_cols = pack.flatten_pad(pack.column_for_x(self.build_x));
            pack.sync_collider(world, tick, true);
            self.spawn_tier(0, units, pack, world);
            self.duck.position = Vec2::new(stand_x, duck_ground_y(stand_x, pack));
            self.duck.facing = push_dir;
            self.duck.present = true;
        } else if elapsed < TORSO_WALK_END {
            let u = smoothstep(
                (elapsed - BASE_ROLL_END) as f32 / (TORSO_WALK_END - BASE_ROLL_END) as f32,
            );
            let x = lerp(stand_x, torso_start_x, u);
            self.duck.position = Vec2::new(x, duck_ground_y(x, pack));
            self.duck.facing = (torso_start_x - stand_x).signum();
            if self.duck.facing == 0.0 {
                self.duck.facing = upwind;
            }
            self.duck.stride = if u > 0.02 && u < 0.96 {
                ((tick / 6) % 2) as f32
            } else {
                0.0
            };
            self.duck.present = true;
        } else if elapsed < TORSO_ROLL_END {
            let u = smoothstep(
                (elapsed - TORSO_WALK_END) as f32 / (TORSO_ROLL_END - TORSO_WALK_END) as f32,
            );
            let duck_x = lerp(torso_start_x, stand_x, u);
            let ball_start = torso_start_x + push_dir * 2.2;
            let ball_end = self.build_x + upwind * 4.25;
            let ball_x = lerp(ball_start, ball_end, u);
            let carve_u = (u / 0.78).clamp(0.0, 1.0);
            let want = ((carve_u * TIER_SPECS[1].max_units as f32).ceil() as usize)
                .clamp(1, TIER_SPECS[1].max_units);
            let r = RollingBall::half_height(want);
            let ball_pos = Vec2::new(ball_x, pack.surface_y(ball_x) + r);
            self.carve_into_rolling(1, want, ball_x, ball_pos, -push_dir * u * 6.5, pack);
            self.duck.position = Vec2::new(duck_x, duck_ground_y(duck_x, pack));
            self.duck.facing = push_dir;
            self.duck.lean = 0.34;
            self.duck.stride = ((tick / 6) % 2) as f32;
            self.duck.present = true;
        } else if elapsed < TORSO_LIFT_END {
            let u = smoothstep(
                (elapsed - TORSO_ROLL_END) as f32 / (TORSO_LIFT_END - TORSO_ROLL_END) as f32,
            );
            let start_x = self.build_x + upwind * 4.25;
            let base_top = self.tiers[0].map_or(
                pack.surface_y(self.build_x) + TIER_SPECS[0].full_half().y * 2.0,
                |b| b.position.y + b.half.y,
            );
            let target_pos = Vec2::new(
                self.tiers[0].map_or(self.build_x, |b| b.position.x),
                base_top + TIER_SPECS[1].full_half().y + 0.08,
            );
            let r = RollingBall::half_height(TIER_SPECS[1].max_units);
            let start_pos = Vec2::new(start_x, pack.surface_y(start_x) + r);
            let lift_arc = libm::sinf(u * PI) * 1.4;
            let ball_pos = Vec2::new(
                lerp(start_pos.x, target_pos.x, u),
                lerp(start_pos.y, target_pos.y, u) + lift_arc,
            );
            if let Some(ball) = self.rolling.as_mut() {
                ball.position = ball_pos;
                ball.angle = lerp(ball.angle, 0.0, 0.2);
            }
            self.duck.position = Vec2::new(stand_x, duck_ground_y(stand_x, pack));
            self.duck.facing = push_dir;
            self.duck.hop = libm::sinf(u * PI) * 2.4;
            self.duck.present = true;
        } else if elapsed == TORSO_LIFT_END {
            let units = self.rolling.take().map_or(0, |r| r.units);
            self.spawn_tier(1, units, pack, world);
            self.duck.position = Vec2::new(stand_x, duck_ground_y(stand_x, pack));
            self.duck.facing = push_dir;
            self.duck.present = true;
        } else if elapsed < HEAD_WALK_END {
            let u = smoothstep(
                (elapsed - TORSO_LIFT_END) as f32 / (HEAD_WALK_END - TORSO_LIFT_END) as f32,
            );
            let x = lerp(stand_x, head_start_x, u);
            self.duck.position = Vec2::new(x, duck_ground_y(x, pack));
            self.duck.facing = (head_start_x - stand_x).signum();
            if self.duck.facing == 0.0 {
                self.duck.facing = upwind;
            }
            self.duck.stride = if u > 0.02 && u < 0.96 {
                ((tick / 6) % 2) as f32
            } else {
                0.0
            };
            self.duck.present = true;
        } else if elapsed < HEAD_ROLL_END {
            let u = smoothstep(
                (elapsed - HEAD_WALK_END) as f32 / (HEAD_ROLL_END - HEAD_WALK_END) as f32,
            );
            let duck_x = lerp(head_start_x, stand_x, u);
            let ball_start = head_start_x + push_dir * 1.9;
            let ball_end = self.build_x + upwind * 4.25;
            let ball_x = lerp(ball_start, ball_end, u);
            let carve_u = (u / 0.72).clamp(0.0, 1.0);
            let want = ((carve_u * TIER_SPECS[2].max_units as f32).ceil() as usize)
                .clamp(1, TIER_SPECS[2].max_units);
            let r = RollingBall::half_height(want);
            let ball_pos = Vec2::new(ball_x, pack.surface_y(ball_x) + r);
            self.carve_into_rolling(2, want, ball_x, ball_pos, -push_dir * u * 4.5, pack);
            self.duck.position = Vec2::new(duck_x, duck_ground_y(duck_x, pack));
            self.duck.facing = push_dir;
            self.duck.lean = 0.28;
            self.duck.stride = ((tick / 6) % 2) as f32;
            self.duck.present = true;
        } else if elapsed < HEAD_LIFT_END {
            let u = smoothstep(
                (elapsed - HEAD_ROLL_END) as f32 / (HEAD_LIFT_END - HEAD_ROLL_END) as f32,
            );
            let torso_top = self.tiers[1].map_or(
                pack.surface_y(self.build_x)
                    + (TIER_SPECS[0].full_half().y + TIER_SPECS[1].full_half().y) * 2.0,
                |t| t.position.y + t.half.y,
            );
            let target_x = self.tiers[1].map_or(self.build_x, |t| t.position.x);
            let start_x = self.build_x + upwind * 4.25;
            let r = RollingBall::half_height(TIER_SPECS[2].max_units);
            let ball_pos = Vec2::new(
                lerp(start_x, target_x, u),
                lerp(
                    pack.surface_y(start_x) + r,
                    torso_top + TIER_SPECS[2].full_half().y + 0.08,
                    u,
                ) + libm::sinf(u * PI) * 2.0,
            );
            if let Some(ball) = self.rolling.as_mut() {
                ball.position = ball_pos;
                ball.angle = lerp(ball.angle, 0.0, 0.25);
            }
            self.duck.position = Vec2::new(stand_x, duck_ground_y(stand_x, pack));
            self.duck.facing = push_dir;
            self.duck.hop = libm::sinf(u * PI) * 3.0;
            self.duck.present = true;
        } else if elapsed == HEAD_LIFT_END {
            let units = self.rolling.take().map_or(0, |r| r.units);
            self.spawn_tier(2, units, pack, world);
            self.duck.position = Vec2::new(stand_x, duck_ground_y(stand_x, pack));
            self.duck.facing = push_dir;
            self.duck.present = true;
        } else if elapsed < ADMIRE_END {
            let step_u = smoothstep(((elapsed - HEAD_LIFT_END) as f32 / 60.0).clamp(0.0, 1.0));
            let x = lerp(stand_x, admire_x, step_u);
            self.duck.position = Vec2::new(x, duck_ground_y(x, pack));
            self.duck.facing = push_dir;
            if step_u < 0.96 {
                self.duck.stride = ((tick / 6) % 2) as f32;
            } else if elapsed >= HAT_PLACE_END && self.hat_placed {
                let cheer = (elapsed - HAT_PLACE_END) as f32;
                let hop_phase = (cheer / 28.0) * PI;
                if cheer < 56.0 {
                    self.duck.hop = libm::sinf(hop_phase).abs() * 1.9;
                }
            }
            self.duck.present = true;
        } else if elapsed < DEPART_WALK_END {
            let u =
                smoothstep((elapsed - ADMIRE_END) as f32 / (DEPART_WALK_END - ADMIRE_END) as f32);
            let x = lerp(admire_x, outer_x, u);
            self.duck.position = Vec2::new(x, duck_ground_y(x, pack));
            self.duck.facing = upwind;
            self.duck.stride = if u > 0.02 && u < 0.96 {
                ((tick / 6) % 2) as f32
            } else {
                0.0
            };
            self.duck.present = true;
        } else {
            self.duck.position = Vec2::new(outer_x, floor_y + DUCK_RADIUS);
            self.duck.present = false;
        }

        // Wooden door swings fully open before Duck crosses the doorway on
        // entry and exit, and closes completely once Duck's trailing pixels clear.
        let door_target = if self.duck_suppressed {
            0.0
        } else if elapsed < ARRIVE_END {
            let entered_clear = self.duck.position.x * upwind < door_clear_abs - 0.5;
            if entered_clear { 0.0 } else { 1.0 }
        } else if elapsed >= ADMIRE_END.saturating_sub(EXIT_DOOR_LEAD_TICKS) {
            let cleared_outside =
                self.duck.position.x * upwind >= self.layout.bounds_max.x + DUCK_RADIUS * 2.5;
            if cleared_outside { 0.0 } else { 1.0 }
        } else {
            0.0
        };
        let door_rate = if door_target > self.door_open {
            1.0 / 20.0
        } else {
            1.0 / 24.0
        };
        if self.door_open < door_target {
            self.door_open = (self.door_open + door_rate).min(1.0);
        } else if self.door_open > door_target {
            self.door_open = (self.door_open - door_rate).max(0.0);
        }

        // --- CROW DRESSING & HAT-PERCHING CHOREOGRAPHY ---
        // Crow only dresses and crowns the snowman while visible and while the
        // Head tier actually exists (no invisible dressing when suppressed).
        let can_dress = !self.crow_suppressed && (!self.duck_suppressed || self.tiers[2].is_some());
        if !can_dress || (elapsed >= HEAD_LIFT_END && self.tiers[2].is_none()) {
            self.crow.present = false;
            return;
        }

        let crow_outer_x = -self.duck_side * (self.layout.bounds_max.x + 8.0);
        let crow_cruise_y = (self.layout.canopy_y - 5.0).max(self.layout.floor_y + 24.0);
        let head_center = self.tiers[2]
            .map(|h| h.position)
            .or_else(|| {
                self.tiers[1].map(|t| {
                    Vec2::new(
                        t.position.x,
                        t.position.y + t.half.y + TIER_SPECS[2].full_half().y,
                    )
                })
            })
            .unwrap_or_else(|| {
                Vec2::new(
                    self.build_x,
                    pack.surface_y(self.build_x)
                        + TIER_SPECS[0].full_half().y * 2.0
                        + TIER_SPECS[1].full_half().y * 2.0
                        + TIER_SPECS[2].full_half().y,
                )
            });
        let head_top = self.tiers[2].map_or(head_center.y + TIER_SPECS[2].full_half().y, |h| {
            h.position.y + h.half.y
        });
        let hat_top_pos = Vec2::new(head_center.x, head_top + 5.0 * PIXEL);

        if elapsed < CROW_ARRIVE_START {
            self.crow.present = false;
        } else if elapsed < HEAD_LIFT_END {
            let u = smoothstep(
                (elapsed - CROW_ARRIVE_START) as f32 / (HEAD_LIFT_END - CROW_ARRIVE_START) as f32,
            );
            let hover_pos = Vec2::new(head_center.x + self.facing * 4.8, head_center.y + 1.8);
            let bob = (1.0 - u) * libm::sinf(tick as f32 * 0.16) * 0.9;
            self.crow.position = Vec2::new(
                lerp(crow_outer_x, hover_pos.x, u),
                lerp(crow_cruise_y, hover_pos.y, u) + bob,
            );
            self.crow.facing_right = head_center.x >= self.crow.position.x;
            self.crow.wing = Some(libm::sinf(tick as f32 * 0.45));
            self.crow.lean = 0.0;
            self.crow.hop = 0.0;
            self.crow.carrying_hat = true;
            self.crow.carrying_carrot = true;
            self.crow.present = true;
        } else if elapsed < DRESS_END {
            let u = (elapsed - HEAD_LIFT_END) as f32 / (DRESS_END - HEAD_LIFT_END) as f32;
            self.accessories = self.accessories.max(smoothstep(u));
            let bob = libm::sinf(u * PI * 3.0) * 0.8;
            self.crow.position = Vec2::new(
                head_center.x + self.facing * (4.0 - 0.6 * libm::sinf(u * PI)),
                head_center.y + 0.4 + bob,
            );
            self.crow.facing_right = self.facing < 0.0;
            self.crow.wing = Some(libm::sinf(tick as f32 * 0.52));
            self.crow.lean = 0.35;
            self.crow.hop = 0.0;
            self.crow.carrying_hat = true;
            self.crow.carrying_carrot = u < 0.65;
            self.crow.present = true;
        } else if elapsed < HAT_PLACE_END {
            self.accessories = 1.0;
            let u = smoothstep((elapsed - DRESS_END) as f32 / (HAT_PLACE_END - DRESS_END) as f32);
            let start = Vec2::new(head_center.x + self.facing * 4.0, head_center.y + 0.8);
            let arc = libm::sinf(u * PI) * 2.8;
            self.crow.position = Vec2::new(
                lerp(start.x, hat_top_pos.x, u),
                lerp(start.y, hat_top_pos.y, u) + arc,
            );
            self.crow.facing_right = self.facing > 0.0;
            self.crow.wing = (u < 0.88).then_some(libm::sinf(tick as f32 * 0.48));
            self.crow.lean = 0.0;
            self.crow.hop = 0.0;
            self.crow.carrying_hat = u < 0.72;
            self.crow.carrying_carrot = false;
            if u >= 0.72 {
                self.hat_placed = true;
            }
            self.crow.present = true;
        } else if elapsed < ADMIRE_END {
            self.accessories = 1.0;
            self.hat_placed = true;
            let local = (elapsed - HAT_PLACE_END) as f32;
            self.crow.position = hat_top_pos;
            self.crow.facing_right = self.duck_side > 0.0;
            self.crow.wing = None;
            self.crow.lean = libm::sinf(local * 0.06).max(0.0) * 0.42;
            self.crow.hop = if (60.0..84.0).contains(&local) {
                libm::sinf((local - 60.0) / 24.0 * PI) * 1.1
            } else {
                0.0
            };
            self.crow.carrying_hat = false;
            self.crow.carrying_carrot = false;
            self.crow.present = true;
        } else if elapsed < DEPART_WALK_END {
            let u =
                smoothstep((elapsed - ADMIRE_END) as f32 / (DEPART_WALK_END - ADMIRE_END) as f32);
            let climb = smoothstep((u / 0.55).clamp(0.0, 1.0));
            let bob = climb * libm::sinf(tick as f32 * 0.16) * 0.8;
            self.crow.position = Vec2::new(
                lerp(hat_top_pos.x, crow_outer_x, u),
                lerp(hat_top_pos.y, crow_cruise_y, climb) + bob,
            );
            self.crow.facing_right = crow_outer_x >= hat_top_pos.x;
            self.crow.wing = Some(libm::sinf(tick as f32 * 0.45));
            self.crow.lean = 0.0;
            self.crow.hop = 0.0;
            self.crow.carrying_hat = false;
            self.crow.carrying_carrot = false;
            self.crow.present = true;
        } else {
            self.crow.present = false;
        }
    }

    /// Melt snowman tiers top-down (`Head -> Torso -> Base`), removing strictly
    /// one pixel row per scheduled transition after `WaterWorld` accepts its
    /// exact row mass, while shifting the body along its rotated local down
    /// axis so the remaining lower face stays flush with zero floating gap.
    #[allow(clippy::too_many_arguments)]
    pub fn step_melt(
        &mut self,
        tick: u64,
        melt_start: u64,
        melt_end: u64,
        world: &mut PhysicsWorld,
        water: &mut WaterWorld,
        rng: &mut StdRng,
        deferred: &mut u64,
    ) {
        self.duck.present = false;
        self.crow.present = false;
        self.door_open = 0.0;

        let total_rows = self.total_visible_rows();
        if total_rows == 0 {
            return;
        }
        if self.thaw_start_rows == 0 {
            self.thaw_start_rows = total_rows;
        }
        let span = melt_end.saturating_sub(melt_start).max(1) as f64;
        let progress = ((tick + 1).saturating_sub(melt_start) as f64 / span).clamp(0.0, 1.0);
        let want_remaining = ((1.0 - progress) * self.thaw_start_rows as f64).floor() as usize;
        let due = tick + 1 >= melt_end || total_rows > want_remaining;
        self.hat_tilt = (-0.06 + progress as f32 * 0.55) * self.facing;

        // Strictly cap admission at one pixel row per step (including during
        // catch-up after WaterError::Capacity and end-of-melt completion).
        if !due {
            return;
        }
        let Some(idx) = (0..SNOWMAN_TIERS).rev().find(|&i| self.tiers[i].is_some()) else {
            return;
        };
        let tier = self.tiers[idx].unwrap();
        let spec = TIER_SPECS[idx];
        let row_micro = if tier.visible_rows == 1 {
            tier.micro_units
        } else {
            spec.row_micro_units().min(tier.micro_units)
        };
        let local_drop = Vec2::new(
            rng.random_range(-tier.half.x * 0.7..tier.half.x * 0.7),
            (tier.half.y - 0.5 * PIXEL).max(0.0),
        );
        let mut drop_pos = tier.position + local_drop.rotate_radians(tier.angle);
        // Preserve the rotated row-local emission point whenever it lies above
        // the bed, guarding only against slight floor penetration.
        drop_pos.y = drop_pos.y.max(self.layout.floor_y + 0.02);
        match water.add_falling(Parcel {
            position: drop_pos,
            velocity: Vec2::new(rng.random_range(-0.9..0.9), -1.4),
            volume: row_micro as f64 / 1e6,
            duration: 0.09,
            horizontal_bounds: None,
        }) {
            Ok(()) => {
                if tier.visible_rows <= 1 {
                    let _ = world.remove_entity(tier.body.entity);
                    self.tiers[idx] = None;
                } else {
                    let new_rows = tier.visible_rows - 1;
                    let new_half = spec.half_for_rows(new_rows);
                    let new_micro = tier.micro_units - row_micro;
                    let shift = Vec2::new(0.0, -0.5 * PIXEL).rotate_radians(tier.angle);
                    let new_pos = tier.position + shift;
                    let new_collider = Self::tier_collider(idx, new_rows);
                    assert!(world.replace_colliders(
                        tier.body,
                        ColliderRole::PRIMARY,
                        &[new_collider],
                    ));
                    assert!(world.set_pose(tier.body, new_pos, tier.angle, true));
                    if let Some(slot) = self.tiers[idx].as_mut() {
                        slot.position = new_pos;
                        slot.visible_rows = new_rows;
                        slot.half = new_half;
                        slot.micro_units = new_micro;
                    }
                }
            }
            Err(WaterError::Capacity) => {
                *deferred += 1;
            }
            Err(e) => panic!("snowman melt: {e}"),
        }
    }

    /// Sync live Rapier poses and remove any tier that exited the room bounds,
    /// returning the exited snow mass in micro-units for exact accounting.
    pub fn observe(&mut self, world: &mut PhysicsWorld) -> u64 {
        let mut exited_micro = 0u64;
        for slot in &mut self.tiers {
            if let Some(tier) = slot {
                if let Some(motion) = world.motion(tier.body) {
                    if motion.position.y < self.layout.bounds_min.y - 2.0
                        || motion.position.x.abs() > self.layout.bounds_max.x + 2.0
                    {
                        let _ = world.remove_entity(tier.body.entity);
                        exited_micro += tier.micro_units;
                        *slot = None;
                    } else {
                        tier.position = motion.position;
                        tier.angle = motion.angle;
                    }
                } else {
                    exited_micro += tier.micro_units;
                    *slot = None;
                }
            }
        }
        exited_micro
    }

    /// Cleanly remove all snowman physics bodies and zero remaining units.
    pub fn release(&mut self, world: Option<&mut PhysicsWorld>) {
        if let Some(world) = world {
            for slot in &mut self.tiers {
                if let Some(tier) = slot.take() {
                    let _ = world.remove_entity(tier.body.entity);
                }
            }
        } else {
            self.tiers = [None; SNOWMAN_TIERS];
        }
        self.rolling = None;
        self.duck.present = false;
        self.crow.present = false;
        self.door_open = 0.0;
    }
}

fn smoothstep(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
