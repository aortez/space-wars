//! Pixel-art solid-physics snowman built as Act 2 of a deep snowfall.
//!
//! Every snow block's mass and area is genuinely carved out of `Snowpack` as
//! the visiting Duck rolls snowballs across the drift, leaving a real rolling
//! trough and conserving snow mass to the micro-unit across build, topple,
//! row-by-row melt, and interruption.
use super::{CROW, DUCK_RADIUS, PACK_AREA, SNOWMAN, SNOWMAN_GROUP, Snowpack, VOLUME};
use crate::{events::duck::flaps::DoorPanel, layout::Layout};
use engine_core::Vec2;
use engine_rapier::world::*;
use engine_water::{Parcel, WaterError, WaterWorld};
use rand::{Rng, rngs::StdRng};
use std::f32::consts::PI;

pub(crate) const SNOWMAN_TIERS: usize = 3;
/// Crisp chunky pixel size in meters, matching Clock's Duck/Crow pixel scale.
pub(crate) const PIXEL: f32 = 0.44;
/// Total Act 2 build + admire + calm showcase window before melting.
pub(crate) const BUILD_WINDOW_TICKS: u64 = 22 * 60;

const DOOR_HEIGHT_RADII: f32 = 3.2;

// Choreography timestamps relative to `start_tick` (`DEEP_FALL`).
const ARRIVE_END: u64 = 135;
const BASE_ROLL_END: u64 = 345;
const TORSO_WALK_END: u64 = 415;
const TORSO_ROLL_END: u64 = 590;
const TORSO_LIFT_END: u64 = 635;
const HEAD_LIFT_END: u64 = 745;
const CROW_ARRIVE_START: u64 = 655;
const DRESS_END: u64 = 815;
const HAT_PLACE_END: u64 = 865;
const ADMIRE_END: u64 = 1015;
const DEPART_END: u64 = 1140;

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

    pub fn visible_rows(self, units: usize) -> usize {
        if units == 0 {
            return 0;
        }
        ((self.rows as f32 * units as f32 / self.max_units as f32).ceil() as usize)
            .clamp(1, self.rows)
    }

    pub fn half_for_units(self, units: usize) -> Vec2 {
        Vec2::new(
            self.cols as f32 * PIXEL * 0.5,
            self.visible_rows(units) as f32 * PIXEL * 0.5,
        )
    }
}

pub(crate) const TIER_SPECS: [TierSpec; SNOWMAN_TIERS] = [
    // Base: 10x8 pixels (4.40m x 3.52m), 5 carved clumps (0.800 t)
    TierSpec {
        cols: 10,
        rows: 8,
        max_units: 5,
    },
    // Torso: 8x7 pixels (3.52m x 3.08m), 4 carved clumps (0.640 t)
    TierSpec {
        cols: 8,
        rows: 7,
        max_units: 4,
    },
    // Head: 7x6 pixels (3.08m x 2.64m), 2 carved clumps (0.320 t)
    TierSpec {
        cols: 7,
        rows: 6,
        max_units: 2,
    },
];

#[cfg(test)]
pub(crate) const TOTAL_SNOWMAN_UNITS: usize = 5 + 4 + 2;

/// One solid physical Rapier cuboid tier of the pixel-art snowman.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tier {
    pub index: usize,
    pub body: BodyId,
    pub position: Vec2,
    pub angle: f32,
    pub half: Vec2,
    pub units: usize,
    pub visible_rows: usize,
}

/// Visual state of a pixel snowball currently being rolled or lifted by Duck.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RollingBall {
    pub position: Vec2,
    pub angle: f32,
    pub units: usize,
    pub target_tier: usize,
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
    /// Side (`-1.0` left or `+1.0` right) where Duck enters/exits on the low upwind ramp.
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
    pub thaw_start_units: usize,
    /// Suppresses helper duck if a real player/visiting duck is active.
    duck_suppressed: bool,
    /// Suppresses helper crow if a real crow visit is active.
    crow_suppressed: bool,
    /// Compacted foundation column range `(lo, hi)` kept flat while standing.
    pad_cols: (usize, usize),
}

impl Snowman {
    /// Attempt to start Act 2 on the settled snowpack. Returns `None` if the
    /// snowpack didn't accumulate enough real snow (e.g., extreme narrow aspects).
    pub fn try_new(
        layout: Layout,
        pack: &mut Snowpack,
        start_tick: u64,
        world: &mut PhysicsWorld,
        has_duck_visit: bool,
        has_crow_visit: bool,
    ) -> Option<Self> {
        if pack.packed_units < 35 {
            return None;
        }
        let col = pack.choose_snowman_column(layout, world)?;
        let build_x = pack.column_center_x(col);
        // Duck enters from the wind-scoured upwind side where the snow ramp
        // curves gently down to the floor rail.
        let duck_side = -pack.wind_dir;
        let facing = if build_x <= 0.0 { 1.0 } else { -1.0 };
        let outer_x = duck_side * (layout.bounds_max.x + DUCK_RADIUS * 2.2);

        // Level the foundation pad conservatively right before building so the
        // solid flat-bottomed pixel base sits dead-level.
        let pad_cols = pack.flatten_pad(col);
        pack.sync_collider(world, start_tick, true);

        let crow_outer_x = -duck_side * (layout.bounds_max.x + 8.0);
        let crow_cruise_y = (layout.canopy_y - 6.0).max(layout.floor_y + 24.0);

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
                present: !has_duck_visit,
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
            thaw_start_units: 0,
            duck_suppressed: has_duck_visit,
            crow_suppressed: has_crow_visit,
            pad_cols,
        })
    }

    pub fn pad_cols(&self) -> (usize, usize) {
        self.pad_cols
    }

    /// Total snow clumps currently held in placed solid tiers plus any
    /// snowball being actively rolled.
    pub fn total_units(&self) -> usize {
        let placed: usize = self.tiers.iter().flatten().map(|t| t.units).sum();
        let rolling = self.rolling.map_or(0, |r| r.units);
        placed + rolling
    }

    #[cfg(test)]
    pub fn placed_tier_count(&self) -> usize {
        self.tiers.iter().filter(|t| t.is_some()).count()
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

    fn tier_collider(index: usize, units: usize) -> ColliderSpec {
        let spec = TIER_SPECS[index];
        let half = spec.half_for_units(units);
        let entity = PhysicsId::new(SNOWMAN.start + index as u64);
        let mass = units as f32 * VOLUME as f32;
        let density = (mass / (4.0 * half.x * half.y)).max(0.01);
        ColliderSpec {
            density,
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
        pack: &Snowpack,
        world: &mut PhysicsWorld,
    ) {
        if units == 0 || self.tiers[index].is_some() {
            return;
        }
        let spec = TIER_SPECS[index];
        let half = spec.half_for_units(units);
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
        let collider = Self::tier_collider(index, units);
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
            units,
            visible_rows: spec.visible_rows(units),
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

    /// Return any unplaced rolling snow back to `Snowpack` (conserving exact mass).
    fn drop_rolling_to_pack(&mut self, pack: &mut Snowpack) {
        if let Some(ball) = self.rolling.take() {
            for _ in 0..ball.units {
                pack.deposit(ball.position.x, PACK_AREA);
            }
        }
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
            self.drop_rolling_to_pack(pack);
            self.duck.present = false;
            self.crow.present = false;
            self.door_open = 0.0;
            return;
        }
        // Check dynamically if a rival crow entered or player duck joined.
        let rival_crow = world.entity_ids().any(|id| CROW.contains(&id.value()));
        if rival_crow {
            self.crow_suppressed = true;
            self.crow.present = false;
        }
        if has_duck_visit && !self.duck_suppressed {
            self.duck_suppressed = true;
            self.duck.present = false;
            self.door_open = 0.0;
        }

        let elapsed = tick - self.start_tick;
        let inner_edge = self.layout.bounds_max.x - self.layout.frame_width;
        let duck_door_x = self.duck_side * inner_edge;
        let outer_x = self.duck_side * (self.layout.bounds_max.x + DUCK_RADIUS * 2.4);
        let safe_left = pack.left + 4.5;
        let safe_right = pack.right - 4.5;

        // Roll start positions on opposite flanks of `build_x`, clamped inside the room.
        let base_start_x = (self.build_x + self.duck_side * 15.0).clamp(safe_left, safe_right);
        let base_push_dir = (self.build_x - base_start_x).signum().clamp(-1.0, 1.0);
        let base_push_dir = if base_push_dir == 0.0 {
            -self.duck_side
        } else {
            base_push_dir
        };
        let torso_start_x = (self.build_x - self.duck_side * 13.0).clamp(safe_left, safe_right);
        let torso_push_dir = (self.build_x - torso_start_x).signum();
        let torso_push_dir = if torso_push_dir == 0.0 {
            self.duck_side
        } else {
            torso_push_dir
        };
        let head_scoop_x = (self.build_x + self.duck_side * 7.5).clamp(safe_left, safe_right);
        let admire_x = (self.build_x + self.duck_side * 8.2).clamp(safe_left, safe_right);

        // Helper for Duck standing cleanly on the snowpack crest (or floor outside door).
        let floor_y = self.layout.floor_y;
        let duck_ground_y = |x: f32, pack: &Snowpack| -> f32 {
            if x.abs() >= inner_edge {
                floor_y + DUCK_RADIUS
            } else {
                pack.surface_y(x) + DUCK_RADIUS * 0.88
            }
        };

        // --- DUCK & ROLLING SNOWBALL CHOREOGRAPHY ---
        self.duck.lean = 0.0;
        self.duck.hop = 0.0;
        self.duck.stride = 0.0;
        if elapsed < ARRIVE_END {
            let u = smoothstep(elapsed as f32 / ARRIVE_END as f32);
            let x = lerp(outer_x, base_start_x, u);
            self.duck.position = Vec2::new(x, duck_ground_y(x, pack));
            self.duck.facing = (base_start_x - outer_x).signum();
            self.duck.stride = if u > 0.02 && u < 0.96 {
                ((tick / 6) % 2) as f32
            } else {
                0.0
            };
            self.duck.present = !self.duck_suppressed;
        } else if elapsed < BASE_ROLL_END {
            let u = smoothstep((elapsed - ARRIVE_END) as f32 / (BASE_ROLL_END - ARRIVE_END) as f32);
            let ball_x = lerp(base_start_x, self.build_x, u);
            let carve_u = (u / 0.70).clamp(0.0, 1.0);
            let want = ((carve_u * 5.0).ceil() as usize).clamp(1, TIER_SPECS[0].max_units);
            let approx_r = 0.55 + (want as f32 / 5.0) * 0.95;
            let ball_pos = Vec2::new(ball_x, pack.surface_y(ball_x) + approx_r * 0.92);
            self.carve_into_rolling(0, want, ball_x, ball_pos, -base_push_dir * u * 7.5, pack);
            let duck_x = (ball_x - base_push_dir * (approx_r + DUCK_RADIUS * 0.95))
                .clamp(safe_left - 2.0, safe_right + 2.0);
            self.duck.position = Vec2::new(duck_x, duck_ground_y(duck_x, pack));
            self.duck.facing = base_push_dir;
            self.duck.lean = 0.36;
            self.duck.stride = ((tick / 6) % 2) as f32;
            self.duck.present = !self.duck_suppressed;
        } else if elapsed == BASE_ROLL_END {
            let units = self.rolling.take().map_or(0, |r| r.units);
            self.pad_cols = pack.flatten_pad(pack.column_for_x(self.build_x));
            pack.sync_collider(world, tick, true);
            self.spawn_tier(0, units, pack, world);
            self.duck.present = !self.duck_suppressed;
        } else if elapsed < TORSO_WALK_END {
            let u = smoothstep(
                (elapsed - BASE_ROLL_END) as f32 / (TORSO_WALK_END - BASE_ROLL_END) as f32,
            );
            let start_x = self.build_x - base_push_dir * 3.0;
            let x = lerp(start_x, torso_start_x, u);
            // Cute little hop as Duck hops over the newly planted Base!
            let hop_arc = (u * PI).sin();
            self.duck.position = Vec2::new(x, duck_ground_y(x, pack));
            self.duck.hop = if (x - self.build_x).abs() < 3.5 {
                hop_arc * 3.2
            } else {
                0.0
            };
            self.duck.facing = (torso_start_x - start_x).signum();
            self.duck.stride = ((tick / 5) % 2) as f32;
            self.duck.present = !self.duck_suppressed;
        } else if elapsed < TORSO_ROLL_END {
            let u = smoothstep(
                (elapsed - TORSO_WALK_END) as f32 / (TORSO_ROLL_END - TORSO_WALK_END) as f32,
            );
            let end_x = self.build_x - torso_push_dir * 2.6;
            let ball_x = lerp(torso_start_x, end_x, u);
            let carve_u = (u / 0.75).clamp(0.0, 1.0);
            let want = ((carve_u * 4.0).ceil() as usize).clamp(1, TIER_SPECS[1].max_units);
            let approx_r = 0.50 + (want as f32 / 4.0) * 0.80;
            let ball_pos = Vec2::new(ball_x, pack.surface_y(ball_x) + approx_r * 0.92);
            self.carve_into_rolling(1, want, ball_x, ball_pos, -torso_push_dir * u * 6.5, pack);
            let duck_x = (ball_x - torso_push_dir * (approx_r + DUCK_RADIUS * 0.95))
                .clamp(safe_left - 2.0, safe_right + 2.0);
            self.duck.position = Vec2::new(duck_x, duck_ground_y(duck_x, pack));
            self.duck.facing = torso_push_dir;
            self.duck.lean = 0.34;
            self.duck.stride = ((tick / 6) % 2) as f32;
            self.duck.present = !self.duck_suppressed;
        } else if elapsed < TORSO_LIFT_END {
            let u = smoothstep(
                (elapsed - TORSO_ROLL_END) as f32 / (TORSO_LIFT_END - TORSO_ROLL_END) as f32,
            );
            let start_x = self.build_x - torso_push_dir * 2.6;
            let base_top = self.tiers[0].map_or(pack.surface_y(self.build_x) + 3.0, |b| {
                b.position.y + b.half.y
            });
            let target_pos = Vec2::new(
                self.tiers[0].map_or(self.build_x, |b| b.position.x),
                base_top + TIER_SPECS[1].full_half().y + 0.10,
            );
            let start_pos = Vec2::new(start_x, pack.surface_y(start_x) + 1.2);
            let lift_arc = (u * PI).sin() * 1.4;
            let ball_pos = Vec2::new(
                lerp(start_pos.x, target_pos.x, u),
                lerp(start_pos.y, target_pos.y, u) + lift_arc,
            );
            if let Some(ball) = self.rolling.as_mut() {
                ball.position = ball_pos;
                ball.angle = lerp(ball.angle, 0.0, 0.2);
            }
            let duck_x = self.build_x - torso_push_dir * 3.8;
            self.duck.position = Vec2::new(duck_x, duck_ground_y(duck_x, pack));
            self.duck.facing = torso_push_dir;
            self.duck.hop = (u * PI).sin() * 2.4;
            self.duck.present = !self.duck_suppressed;
        } else if elapsed == TORSO_LIFT_END {
            let units = self.rolling.take().map_or(0, |r| r.units);
            self.spawn_tier(1, units, pack, world);
            self.duck.present = !self.duck_suppressed;
        } else if elapsed < HEAD_LIFT_END {
            let local = (elapsed - TORSO_LIFT_END) as f32 / (HEAD_LIFT_END - TORSO_LIFT_END) as f32;
            let head_dir = (self.build_x - head_scoop_x).signum();
            let head_dir = if head_dir == 0.0 {
                -self.duck_side
            } else {
                head_dir
            };
            if local < 0.55 {
                let u = smoothstep(local / 0.55);
                let ball_x = lerp(head_scoop_x, self.build_x - head_dir * 2.5, u);
                let carve_u = (u / 0.65).clamp(0.0, 1.0);
                let want = ((carve_u * 2.0).ceil() as usize).clamp(1, TIER_SPECS[2].max_units);
                let ball_pos = Vec2::new(ball_x, pack.surface_y(ball_x) + 0.95);
                self.carve_into_rolling(2, want, ball_x, ball_pos, -head_dir * u * 3.5, pack);
                let duck_x = (ball_x - head_dir * 2.1).clamp(safe_left - 2.0, safe_right + 2.0);
                self.duck.position = Vec2::new(duck_x, duck_ground_y(duck_x, pack));
                self.duck.facing = head_dir;
                self.duck.lean = 0.28;
                self.duck.stride = ((tick / 6) % 2) as f32;
            } else {
                let u = smoothstep((local - 0.55) / 0.45);
                let torso_top = self.tiers[1].map_or(pack.surface_y(self.build_x) + 5.7, |t| {
                    t.position.y + t.half.y
                });
                let target_x = self.tiers[1].map_or(self.build_x, |t| t.position.x);
                let start_x = self.build_x - head_dir * 2.5;
                let ball_pos = Vec2::new(
                    lerp(start_x, target_x, u),
                    lerp(
                        pack.surface_y(start_x) + 1.0,
                        torso_top + TIER_SPECS[2].full_half().y + 0.10,
                        u,
                    ) + (u * PI).sin() * 2.0,
                );
                if let Some(ball) = self.rolling.as_mut() {
                    ball.position = ball_pos;
                    ball.angle = lerp(ball.angle, 0.0, 0.25);
                }
                let duck_x = self.build_x - head_dir * 3.8;
                self.duck.position = Vec2::new(duck_x, duck_ground_y(duck_x, pack));
                self.duck.facing = head_dir;
                self.duck.hop = (u * PI).sin() * 3.0;
            }
            self.duck.present = !self.duck_suppressed;
        } else if elapsed == HEAD_LIFT_END {
            let units = self.rolling.take().map_or(0, |r| r.units);
            self.spawn_tier(2, units, pack, world);
            self.duck.present = !self.duck_suppressed;
        } else if elapsed < ADMIRE_END {
            // Step back and admire as Crow places the carrot & pixel top hat!
            let step_u = smoothstep(((elapsed - HEAD_LIFT_END) as f32 / 65.0).clamp(0.0, 1.0));
            let start_x = self.build_x + self.duck_side * 3.8;
            let x = lerp(start_x, admire_x, step_u);
            self.duck.position = Vec2::new(x, duck_ground_y(x, pack));
            self.duck.facing = (self.build_x - x).signum();
            if self.duck.facing == 0.0 {
                self.duck.facing = -self.duck_side;
            }
            if step_u < 0.96 {
                self.duck.stride = ((tick / 6) % 2) as f32;
            } else if elapsed >= HAT_PLACE_END {
                // Two celebratory hops once Crow crowns the snowman!
                let cheer = (elapsed - HAT_PLACE_END) as f32;
                let hop_phase = (cheer / 28.0) * PI;
                if cheer < 56.0 {
                    self.duck.hop = hop_phase.sin().abs() * 1.9;
                }
            }
            self.duck.present = !self.duck_suppressed;
        } else if elapsed < DEPART_END {
            let u = smoothstep((elapsed - ADMIRE_END) as f32 / (DEPART_END - ADMIRE_END) as f32);
            let x = lerp(admire_x, outer_x, u);
            self.duck.position = Vec2::new(x, duck_ground_y(x, pack));
            self.duck.facing = self.duck_side;
            self.duck.stride = if u > 0.02 && u < 0.96 {
                ((tick / 6) % 2) as f32
            } else {
                0.0
            };
            self.duck.present = !self.duck_suppressed;
        } else {
            self.duck.present = false;
        }

        // Smooth wooden door opening with full swept clearance for Duck on entry & exit.
        let near_door = self.duck.present
            && (self.duck.position.x - duck_door_x).abs() < DUCK_RADIUS * 11.5
            && (elapsed < ARRIVE_END + 20 || elapsed >= ADMIRE_END);
        let door_target = if near_door { 1.0 } else { 0.0 };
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
        // Top of the 5-pixel charcoal top hat sits 5 * PIXEL above the head top.
        let hat_top_pos = Vec2::new(head_center.x, head_top + 5.0 * PIXEL);

        if elapsed >= HEAD_LIFT_END {
            self.accessories = smoothstep(
                ((elapsed - HEAD_LIFT_END) as f32 / (DRESS_END - HEAD_LIFT_END) as f32)
                    .clamp(0.0, 1.0),
            );
        }
        if elapsed >= HAT_PLACE_END {
            self.hat_placed = true;
        }

        if self.crow_suppressed {
            self.crow.present = false;
        } else if elapsed < CROW_ARRIVE_START {
            self.crow.present = false;
        } else if elapsed < HEAD_LIFT_END {
            // Crow swoops in over the frame carrying carrot + pixel top hat!
            let u = smoothstep(
                (elapsed - CROW_ARRIVE_START) as f32 / (HEAD_LIFT_END - CROW_ARRIVE_START) as f32,
            );
            let hover_pos = Vec2::new(head_center.x + self.facing * 5.0, head_center.y + 1.8);
            let bob = (1.0 - u) * (tick as f32 * 0.16).sin() * 0.9;
            self.crow.position = Vec2::new(
                lerp(crow_outer_x, hover_pos.x, u),
                lerp(crow_cruise_y, hover_pos.y, u) + bob,
            );
            self.crow.facing_right = head_center.x >= self.crow.position.x;
            self.crow.wing = Some((tick as f32 * 0.45).sin());
            self.crow.lean = 0.0;
            self.crow.hop = 0.0;
            self.crow.carrying_hat = true;
            self.crow.carrying_carrot = true;
            self.crow.present = true;
        } else if elapsed < DRESS_END {
            // Crow flutters right beside the face & torso adding scarf, twig arms, coal & carrot!
            let u = (elapsed - HEAD_LIFT_END) as f32 / (DRESS_END - HEAD_LIFT_END) as f32;
            let bob = (u * PI * 3.0).sin() * 0.8;
            self.crow.position = Vec2::new(
                head_center.x + self.facing * (4.2 - 0.6 * (u * PI).sin()),
                head_center.y + 0.4 + bob,
            );
            self.crow.facing_right = self.facing < 0.0;
            self.crow.wing = Some((tick as f32 * 0.52).sin());
            self.crow.lean = 0.35;
            self.crow.hop = 0.0;
            self.crow.carrying_hat = true;
            self.crow.carrying_carrot = u < 0.65;
            self.crow.present = true;
        } else if elapsed < HAT_PLACE_END {
            // Crow arcs up over the head, drops the pixel top hat, and lands on its crown!
            let u = smoothstep((elapsed - DRESS_END) as f32 / (HAT_PLACE_END - DRESS_END) as f32);
            let start = Vec2::new(head_center.x + self.facing * 4.2, head_center.y + 0.8);
            let arc = (u * PI).sin() * 2.8;
            self.crow.position = Vec2::new(
                lerp(start.x, hat_top_pos.x, u),
                lerp(start.y, hat_top_pos.y, u) + arc,
            );
            self.crow.facing_right = self.facing > 0.0;
            self.crow.wing = (u < 0.88).then_some((tick as f32 * 0.48).sin());
            self.crow.lean = 0.0;
            self.crow.hop = 0.0;
            self.crow.carrying_hat = u < 0.72;
            self.crow.carrying_carrot = false;
            self.hat_placed = u >= 0.72;
            self.crow.present = true;
        } else if elapsed < ADMIRE_END {
            // Crow perches proudly right on top of the snowman's pixel top hat!
            let local = (elapsed - HAT_PLACE_END) as f32;
            self.crow.position = hat_top_pos;
            self.crow.facing_right = self.duck_side > 0.0;
            self.crow.wing = None;
            self.crow.lean = (local * 0.06).sin().max(0.0) * 0.42;
            self.crow.hop = if (60.0..84.0).contains(&local) {
                ((local - 60.0) / 24.0 * PI).sin() * 1.1
            } else {
                0.0
            };
            self.crow.carrying_hat = false;
            self.crow.carrying_carrot = false;
            self.crow.present = true;
        } else if elapsed < DEPART_END {
            // Crow spreads its wings and flies gracefully out over the frame.
            let u = smoothstep((elapsed - ADMIRE_END) as f32 / (DEPART_END - ADMIRE_END) as f32);
            let climb = smoothstep((u / 0.55).clamp(0.0, 1.0));
            let bob = climb * (tick as f32 * 0.16).sin() * 0.8;
            self.crow.position = Vec2::new(
                lerp(hat_top_pos.x, crow_outer_x, u),
                lerp(hat_top_pos.y, crow_cruise_y, climb) + bob,
            );
            self.crow.facing_right = crow_outer_x >= hat_top_pos.x;
            self.crow.wing = Some((tick as f32 * 0.45).sin());
            self.crow.lean = 0.0;
            self.crow.hop = 0.0;
            self.crow.carrying_hat = false;
            self.crow.carrying_carrot = false;
            self.crow.present = true;
        } else {
            self.crow.present = false;
        }
    }

    /// Melt snowman tiers top-down (`Head -> Torso -> Base`), shrinking both
    /// rendered pixel rows AND Rapier collider height/mass in lockstep while
    /// transferring exact `VOLUME` meltwater parcels into `WaterWorld`.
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

        let total = self.total_units();
        if total == 0 {
            return;
        }
        if self.thaw_start_units == 0 {
            self.thaw_start_units = total;
        }
        let span = melt_end.saturating_sub(melt_start).max(1) as f64;
        let progress = ((tick + 1).saturating_sub(melt_start) as f64 / span).clamp(0.0, 1.0);
        let want_remaining = ((1.0 - progress) * self.thaw_start_units as f64).floor() as usize;
        let mut quota = if tick + 1 >= melt_end {
            total
        } else {
            total.saturating_sub(want_remaining)
        };
        self.hat_tilt = (-0.06 + progress as f32 * 0.55) * self.facing;

        while quota > 0 {
            // Pick topmost remaining tier (`2 -> 1 -> 0`).
            let Some(idx) = (0..SNOWMAN_TIERS).rev().find(|&i| self.tiers[i].is_some()) else {
                break;
            };
            let tier = self.tiers[idx].unwrap();
            let drop_pos = Vec2::new(
                tier.position.x + rng.random_range(-tier.half.x * 0.7..tier.half.x * 0.7),
                (tier.position.y + tier.half.y).max(self.layout.floor_y + 0.5),
            );
            match water.add_falling(Parcel {
                position: drop_pos,
                velocity: Vec2::new(rng.random_range(-0.9..0.9), -1.4),
                volume: VOLUME,
                duration: 0.09,
                horizontal_bounds: None,
            }) {
                Ok(()) => {
                    quota -= 1;
                    let remaining = tier.units - 1;
                    if remaining == 0 {
                        let _ = world.remove_entity(tier.body.entity);
                        self.tiers[idx] = None;
                    } else {
                        let spec = TIER_SPECS[idx];
                        let new_rows = spec.visible_rows(remaining);
                        let new_half = spec.half_for_units(remaining);
                        let new_collider = Self::tier_collider(idx, remaining);
                        assert!(world.replace_colliders(
                            tier.body,
                            ColliderRole::PRIMARY,
                            &[new_collider],
                        ));
                        // Wake the block so gravity settles its shorter bottom cleanly.
                        world.apply_velocity_delta(tier.body, Vec2::new(0.0, -0.05), true);
                        if let Some(slot) = self.tiers[idx].as_mut() {
                            slot.units = remaining;
                            slot.visible_rows = new_rows;
                            slot.half = new_half;
                        }
                    }
                }
                Err(WaterError::Capacity) => {
                    *deferred += 1;
                    break;
                }
                Err(e) => panic!("snowman melt: {e}"),
            }
        }
    }

    /// Sync live Rapier poses and remove any tier that exited the room bounds,
    /// returning the count of exited snow clumps for exact mass accounting.
    pub fn observe(&mut self, world: &mut PhysicsWorld) -> usize {
        let mut exited_units = 0usize;
        for slot in &mut self.tiers {
            if let Some(tier) = slot {
                if let Some(motion) = world.motion(tier.body) {
                    if motion.position.y < self.layout.bounds_min.y - 2.0
                        || motion.position.x.abs() > self.layout.bounds_max.x + 2.0
                    {
                        let _ = world.remove_entity(tier.body.entity);
                        exited_units += tier.units;
                        *slot = None;
                    } else {
                        tier.position = motion.position;
                        tier.angle = motion.angle;
                    }
                } else {
                    exited_units += tier.units;
                    *slot = None;
                }
            }
        }
        exited_units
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
