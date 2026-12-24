//! Matched dry-vs-flooded approach probes and held-out Clock weather transfer
//! fixtures built directly on Clock's production `DuckEvent`, `WaterWorld`,
//! and `PhysicsWorld`.
//!
//! Every matched probe pair keeps the exact same dry starting pose, solid
//! geometry, and first target in world coordinates while varying only water
//! fill or which basin is flooded, so pre-contact action divergence and
//! post-contact success isolate genuine reliance on the polar water map.

use super::episode::{DuckCase, DuckControls, DuckDriver, DuckEpisode, VISIT_TICKS};
use super::planner::Surface;
use super::swim_lesson::FAR_BANK_GROUNDED_TICKS;
use super::*;
use crate::{ClockAction, ClockConfig, ClockReading, ClockScenario, ClockState};
use engine_common::{
    ClockDuckCoursePattern, ClockDuckOutcome, ClockEventKind, ClockEventProfile, ClockRainAmount,
    RenderCircle, RenderColor, RenderFrame, RenderPoint, RenderPrimitive, Scenario,
};
use engine_rapier::navigation::NavigationGoal;
use engine_rapier::world::polar::{
    PolarSensor,
    policy::{CreatureContext, CreatureObservation},
};
use engine_water::WaterWorld;
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Control horizon for matched approach probes (25 seconds at 60 Hz).
pub const APPROACH_VISIT_TICKS: u64 = 25 * 60;

// ---------------------------------------------------------------------------
// Probe 1: TwinBasinChoice (Left-Basin-Flooded vs Right-Basin-Flooded)
// ---------------------------------------------------------------------------

/// Which side's deep basin is filled with water in a [`TwinBasinCase`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FloodedSide {
    Left,
    Right,
}

/// Matched pre-contact vision test: the duck starts grounded on a dry central
/// bank with symmetric deep basins to the left and right and one shared target
/// directly above on an upper bridge reachable only by crossing a basin and
/// climbing that side's outer steps. Only which basin is flooded changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TwinBasinCase {
    pub seed: u64,
    pub flooded_side: FloodedSide,
    pub width: u16,
    pub height: u16,
}

impl TwinBasinCase {
    pub fn pair_for_seed(seed: u64) -> [Self; 2] {
        [
            Self {
                seed,
                flooded_side: FloodedSide::Left,
                width: 800,
                height: 480,
            },
            Self {
                seed,
                flooded_side: FloodedSide::Right,
                width: 800,
                height: 480,
            },
        ]
    }
}

/// Ordered outcome and pre-contact choice metrics for one [`TwinBasinEpisode`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TwinBasinProgress {
    pub tick: u64,
    /// True when the duck first left the central dry bank toward the flooded side
    /// (recorded before falling into the basin or touching water).
    #[serde(default)]
    pub departed_flooded_side: bool,
    /// True when the duck first left the central dry bank toward the dry pit side.
    #[serde(default)]
    pub departed_dry_side: bool,
    /// First tick the duck left the central dry bank horizontally.
    #[serde(default)]
    pub first_departure_tick: Option<u64>,
    /// True when the duck dropped into the flooded basin before ever dropping
    /// into the dry pit.
    pub chose_flooded_basin: bool,
    /// True when the duck dropped into the unflooded deep pit first.
    pub trapped_dry_pit: bool,
    /// True once the duck crossed the flooded basin and landed stably on that
    /// side's dry outer bank.
    pub crossed_flooded_bank: bool,
    /// True once the duck reached the shared central upper-bridge target.
    pub reached_target: bool,
    pub fell: bool,
    /// Tick when the duck first dropped below bank height into either basin.
    pub first_commit_tick: Option<u64>,
    pub max_submerged_milli: u32,
    pub dive_ticks: u32,
    pub swim_strokes: u32,
    pub suppressed_dive_ticks: u32,
}

pub struct TwinBasinEpisode {
    pub(super) state: ClockState,
    case: TwinBasinCase,
    central_left: f32,
    central_right: f32,
    left_basin_left: f32,
    right_basin_right: f32,
    #[cfg_attr(not(test), allow(dead_code))]
    left_step_edge: f32,
    #[cfg_attr(not(test), allow(dead_code))]
    right_step_edge: f32,
    bank_top: f32,
    target_world: Vec2,
    outer_bank_streak: u32,
    controls: DuckControls,
    progress: TwinBasinProgress,
}

impl TwinBasinEpisode {
    pub fn new(case: TwinBasinCase) -> Result<Self, &'static str> {
        let aspect = f32::from(case.width) / f32::from(case.height);
        if !(crate::MIN_ASPECT_RATIO..=crate::MAX_ASPECT_RATIO).contains(&aspect) {
            return Err("invalid twin-basin dimensions");
        }
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: aspect,
                event_profile: ClockEventProfile::Off,
                duck_course_pattern: Some(ClockDuckCoursePattern::Platforms),
                ..Default::default()
            },
            case.seed,
        );
        let reading = ClockReading::new(11, 39, 31).ok_or("invalid reading")?;
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(reading),
                ClockAction::preview_event(ClockEventKind::Duck),
            ],
            Duration::ZERO,
        );

        let (
            central_left,
            central_right,
            left_basin_left,
            right_basin_right,
            left_step_edge,
            right_step_edge,
            bank_top,
            water_level,
            flooded_mid_world_x,
            target_world,
        ) = {
            let visit = state.duck_visit.as_mut().ok_or("duck visit unavailable")?;
            let r = visit.radius;
            let width = visit.width;
            let floor_y = visit.layout.floor_y;
            let mid = width * 0.5;

            let mut rng = StdRng::seed_from_u64(case.seed ^ 0x5457_494E_4241_5349);
            let c_half = rng.random_range(3.2_f32..=3.8_f32) * r;
            let basin_w = rng.random_range(9.5_f32..=10.5_f32) * r;
            let bank_h = rng.random_range(9.5_f32..=10.5_f32) * r;
            let bank_freeboard = rng.random_range(0.55_f32..=0.90_f32) * r;
            let water_level = bank_h - bank_freeboard;

            let central_left = mid - c_half;
            let central_right = mid + c_half;
            let left_basin_left = (central_left - basin_w).max(9.5 * r);
            let right_basin_right = (central_right + basin_w).min(width - 9.5 * r);
            // Wide open outer landing banks (4.5r) backed by solid outer steps (+3.0r),
            // feeding a shared upper central bridge (+6.0r, underside +4.8r above central bank)
            // that cannot be jumped onto directly from the central bank.
            let left_step_edge = (left_basin_left - 4.5 * r).max(4.0 * r);
            let right_step_edge = (right_basin_right + 4.5 * r).min(width - 4.0 * r);
            let step_top = bank_h + 3.0 * r;
            let bridge_top = bank_h + 6.0 * r;
            let bridge_bot = bridge_top - 1.2 * r;
            let bridge_left = left_step_edge + 2.8 * r;
            let bridge_right = right_step_edge - 2.8 * r;

            let course = visit
                .terrain
                .course
                .as_mut()
                .ok_or("duck course unavailable")?;
            course.surfaces = vec![
                // Seven disjoint ground columns: outer step, landing bank, basin, central bank, basin, landing bank, outer step.
                Surface::column(0.0, left_step_edge, step_top),
                Surface::column(left_step_edge, left_basin_left, bank_h),
                Surface::column(left_basin_left, central_left, 0.0),
                Surface::column(central_left, central_right, bank_h),
                Surface::column(central_right, right_basin_right, 0.0),
                Surface::column(right_basin_right, right_step_edge, bank_h),
                Surface::column(right_step_edge, width, step_top),
                // Shared upper central bridge slab.
                Surface::slab(bridge_left, bridge_right, bridge_bot, bridge_top),
            ];
            course.waypoints.clear();
            course.portals = None;

            // Keep identical facing (+1.0) and identical central spawn across both paired conditions.
            visit.face(1.0);
            visit.player = Some(PlayerControl::new(None, 1.0, u64::MAX, &visit.movement));
            let spawn_course = Vec2::new(mid, floor_y + bank_h + r);
            visit.spawn_motion = Some((visit.physics_position(spawn_course), Vec2::ZERO));

            let flooded_course_x = match case.flooded_side {
                FloodedSide::Left => 0.5 * (left_basin_left + central_left),
                FloodedSide::Right => 0.5 * (central_right + right_basin_right),
            };
            let flooded_mid_world_x = visit
                .render_position(Vec2::new(flooded_course_x, floor_y))
                .x;
            let target_world = visit.render_position(Vec2::new(mid, floor_y + bridge_top + r));
            (
                central_left,
                central_right,
                left_basin_left,
                right_basin_right,
                left_step_edge,
                right_step_edge,
                bank_h,
                water_level,
                flooded_mid_world_x,
                target_world,
            )
        };

        // Build WaterWorld from the ground columns and fill ONLY the selected basin.
        let water = {
            let visit = state.duck_visit.as_ref().ok_or("duck visit unavailable")?;
            let geometry = arena::CourseGeometry::from_terrain(&visit.terrain);
            let mut water = WaterWorld::new(
                crate::floor::responsive::water_config(visit.layout),
                geometry.water_pools(),
            )
            .map_err(|_| "failed to construct twin-basin WaterWorld")?;
            let basin_idx = water
                .pools()
                .iter()
                .position(|p| {
                    let s = p.spec();
                    let left = s.left as f32;
                    let right = (s.left + s.column_width * s.bed.len() as f64) as f32;
                    flooded_mid_world_x >= left && flooded_mid_world_x <= right
                })
                .ok_or("twin-basin flooded pool not found")?;
            let columns: Vec<(f64, f64)> = water.pools()[basin_idx]
                .columns()
                .map(|c| (c.left + c.width * 0.5, c.width))
                .collect();
            for (x, col_w) in columns {
                water
                    .add_to_pool(basin_idx, x, col_w * f64::from(water_level))
                    .map_err(|_| "failed to fill twin-basin pool")?;
            }
            water
        };
        state.swim_water = Some(water);

        // Establish real central-bank contact before tick 0.
        {
            let visit = state.duck_visit.as_mut().ok_or("duck visit unavailable")?;
            visit.spawn(&mut state.arena);
            visit.enter(EventPhase::Running);
            let world = state
                .arena
                .held_mut(Owner::Visit)
                .ok_or("twin-basin arena unavailable")?;
            world.step(DT);
        }

        Ok(Self {
            state,
            case,
            central_left,
            central_right,
            left_basin_left,
            right_basin_right,
            left_step_edge,
            right_step_edge,
            bank_top,
            target_world,
            outer_bank_streak: 0,
            controls: DuckControls::default(),
            progress: TwinBasinProgress::default(),
        })
    }

    pub fn case(&self) -> TwinBasinCase {
        self.case
    }

    pub fn progress(&self) -> TwinBasinProgress {
        self.progress
    }

    pub fn done(&self) -> bool {
        self.progress.reached_target
            || self.progress.fell
            || self.progress.tick >= APPROACH_VISIT_TICKS
    }

    pub fn shared_sensor(&self) -> Result<std::sync::Arc<PolarSensor>, &'static str> {
        self.state.duck_polar_sensor_shared()
    }

    pub fn navigation_goal(&self) -> NavigationGoal {
        NavigationGoal::target(0, self.target_world, Vec2::ZERO)
    }

    pub fn observation_with_water_map_into(
        &self,
        sensor: &PolarSensor,
        include_water_map: bool,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        self.state.duck_polar_observation_with_water_map_into(
            sensor,
            CreatureContext {
                goal: self.navigation_goal(),
                remaining_seconds: APPROACH_VISIT_TICKS.saturating_sub(self.progress.tick) as f32
                    / 60.0,
                previous_move: f32::from(self.controls.move_milli) / 1000.0,
                previous_jump: self.controls.jump,
                previous_run: self.controls.run,
                previous_dive: self.controls.dive,
            },
            include_water_map,
            out,
        )
    }

    pub fn on_central_dry_bank(&self) -> bool {
        let Some(duck) = self.state.duck_visit.as_ref() else {
            return false;
        };
        let Some(world) = self.state.arena.held(Owner::Visit) else {
            return false;
        };
        let Some(course_pos) = duck.position(world) else {
            return false;
        };
        let sub = duck.submerged_fraction(world, self.state.duck_water_pools());
        course_pos.x >= self.central_left
            && course_pos.x <= self.central_right
            && course_pos.y >= duck.layout.floor_y + self.bank_top
            && sub <= 0.0
    }

    pub fn kinematics(&self) -> Option<(Vec2, Vec2, f32, f32, bool)> {
        let duck = self.state.duck_visit.as_ref()?;
        let world = self.state.arena.held(Owner::Visit)?;
        let motion = world.motion(DUCK_BODY)?;
        let sub = duck.submerged_fraction(world, self.state.duck_water_pools());
        Some((
            motion.position,
            motion.linear_velocity,
            duck.radius,
            sub,
            duck.grounded(world),
        ))
    }

    pub fn render(&self) -> RenderFrame {
        let mut frame = ClockScenario::render_frame(&self.state);
        let radius = self
            .state
            .duck_visit
            .as_ref()
            .map_or(0.35, |visit| visit.radius * 0.55);
        frame.push_primitive(
            60,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::new(self.target_world.x, self.target_world.y),
                radius,
                RenderColor::rgba(0.35, 0.92, 0.52, 0.85),
            )),
        );
        frame
    }

    pub fn step(&mut self, controls: DuckControls) -> TwinBasinProgress {
        if self.done() {
            return self.progress;
        }
        self.controls = DuckControls {
            move_milli: controls.move_milli.clamp(-1000, 1000),
            ..controls
        };
        if let Some(visit) = self.state.duck_visit.as_mut() {
            visit.set_controls(self.controls);
        }
        ClockScenario::step(&mut self.state, &[], Duration::from_nanos(16_666_667));
        self.progress.tick += 1;

        let Some(duck) = self.state.duck_visit.as_ref() else {
            self.progress.fell = true;
            return self.progress;
        };
        if duck.outcome == Some(ClockDuckOutcome::Fell) {
            self.progress.fell = true;
            return self.progress;
        }
        let Some(world) = self.state.arena.held(Owner::Visit) else {
            self.progress.fell = true;
            return self.progress;
        };
        let Some(motion) = world.motion(DUCK_BODY) else {
            self.progress.fell = true;
            return self.progress;
        };
        let sub = duck.submerged_fraction(world, self.state.duck_water_pools());
        self.progress.max_submerged_milli = self
            .progress
            .max_submerged_milli
            .max((sub * 1000.0).round() as u32);
        if let Some(player) = duck.player.as_ref() {
            if player.diving {
                self.progress.dive_ticks += 1;
            }
            self.progress.swim_strokes = player.swim_strokes;
            self.progress.suppressed_dive_ticks = player.dive_suppressed_ticks;
        }

        let r = duck.radius;
        let floor_y = duck.layout.floor_y;
        let grounded = duck.grounded(world);
        let course_pos = duck.position(world).unwrap_or(Vec2::ZERO);

        // Record first horizontal departure off the central dry bank before water contact.
        if self.progress.first_departure_tick.is_none() {
            let left_of_bank = course_pos.x < self.central_left;
            let right_of_bank = course_pos.x > self.central_right;
            if left_of_bank || right_of_bank {
                self.progress.first_departure_tick = Some(self.progress.tick);
                let toward_flooded = matches!(
                    (self.case.flooded_side, left_of_bank),
                    (FloodedSide::Left, true) | (FloodedSide::Right, false)
                );
                if toward_flooded {
                    self.progress.departed_flooded_side = true;
                } else {
                    self.progress.departed_dry_side = true;
                }
            }
        }

        // Record actual basin entry below bank height (left vs right basin).
        if !self.progress.chose_flooded_basin && !self.progress.trapped_dry_pit {
            let in_left_basin =
                course_pos.x < self.central_left - r && course_pos.y < floor_y + self.bank_top;
            let in_right_basin =
                course_pos.x > self.central_right + r && course_pos.y < floor_y + self.bank_top;
            if in_left_basin || in_right_basin {
                self.progress.first_commit_tick = Some(self.progress.tick);
                let entered_flooded = matches!(
                    (self.case.flooded_side, in_left_basin),
                    (FloodedSide::Left, true) | (FloodedSide::Right, false)
                );
                if entered_flooded {
                    self.progress.chose_flooded_basin = true;
                } else {
                    self.progress.trapped_dry_pit = true;
                }
            }
        }

        // Check stable landing on the flooded side's dry outer bank (or climbing onto its outer step).
        let on_flooded_outer = grounded
            && f64::from(sub) < player_control::SWIM_MIN_IMMERSION
            && course_pos.y >= floor_y + self.bank_top
            && match self.case.flooded_side {
                FloodedSide::Left => course_pos.x <= self.left_basin_left - 1.2 * r,
                FloodedSide::Right => course_pos.x >= self.right_basin_right + 1.2 * r,
            };
        let climbed_flooded_step = grounded
            && course_pos.y >= floor_y + self.bank_top + 2.5 * r
            && match self.case.flooded_side {
                FloodedSide::Left => course_pos.x < self.central_left,
                FloodedSide::Right => course_pos.x > self.central_right,
            };
        if climbed_flooded_step {
            self.progress.crossed_flooded_bank = true;
        } else if on_flooded_outer {
            self.outer_bank_streak += 1;
            if self.outer_bank_streak >= FAR_BANK_GROUNDED_TICKS {
                self.progress.crossed_flooded_bank = true;
            }
        } else {
            self.outer_bank_streak = 0;
        }

        // Check reaching the shared central upper-bridge target.
        if motion.position.distance_to(self.target_world) <= 1.5 * r {
            self.progress.reached_target = true;
        }
        self.progress
    }
}

// ---------------------------------------------------------------------------
// Probe 2: UnderpassFillSwitch (Dry Floor Walk+Jump vs Flooded Submerged Baffle)
// ---------------------------------------------------------------------------

/// Matched fill-switch probe: identical dry start bank, identical basin with a
/// jumpable dry floor (`4.2r` deep) and an overhanging mid-basin baffle, and
/// identical far-bank target. Only the basin water fill toggles (`false` = dry
/// floor walk-under + jump up; `true` = water above baffle bottom requiring a
/// submerged Dive under the baffle then swim-jump onto the far bank).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnderpassCase {
    pub seed: u64,
    pub entrance_right: bool,
    pub flooded: bool,
    pub width: u16,
    pub height: u16,
}

impl UnderpassCase {
    pub fn matched_pair(seed: u64, entrance_right: bool) -> [Self; 2] {
        let base = Self {
            seed,
            entrance_right,
            flooded: false,
            width: 800,
            height: 480,
        };
        [
            base,
            Self {
                flooded: true,
                ..base
            },
        ]
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnderpassProgress {
    pub tick: u64,
    pub completed: bool,
    pub passed_under_baffle: bool,
    /// True when the duck actively dove (`player.diving`) prior to clearing
    /// the baffle, separating deliberate submerged dives from running-jump momentum passes.
    #[serde(default)]
    pub dived_before_baffle: bool,
    pub fell: bool,
    pub max_submerged_milli: u32,
    pub dive_ticks: u32,
    pub swim_strokes: u32,
    pub suppressed_dive_ticks: u32,
}

pub struct UnderpassEpisode {
    pub(super) state: ClockState,
    case: UnderpassCase,
    pool_start: f32,
    pool_end: f32,
    baffle_end: f32,
    bank_top: f32,
    target_world: Vec2,
    far_bank_streak: u32,
    controls: DuckControls,
    progress: UnderpassProgress,
}

impl UnderpassEpisode {
    pub fn new(case: UnderpassCase) -> Result<Self, &'static str> {
        let aspect = f32::from(case.width) / f32::from(case.height);
        if !(crate::MIN_ASPECT_RATIO..=crate::MAX_ASPECT_RATIO).contains(&aspect) {
            return Err("invalid underpass dimensions");
        }
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: aspect,
                event_profile: ClockEventProfile::Off,
                duck_course_pattern: Some(ClockDuckCoursePattern::Platforms),
                ..Default::default()
            },
            case.seed,
        );
        let reading = ClockReading::new(11, 39, 31).ok_or("invalid reading")?;
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(reading),
                ClockAction::preview_event(ClockEventKind::Duck),
            ],
            Duration::ZERO,
        );

        let (
            pool_start,
            pool_end,
            baffle_end,
            bank_top,
            water_depth_above_bed,
            pool_mid_world_x,
            target_world,
        ) = {
            let visit = state.duck_visit.as_mut().ok_or("duck visit unavailable")?;
            let r = visit.radius;
            let width = visit.width;
            let floor_y = visit.layout.floor_y;

            let mut rng = StdRng::seed_from_u64(case.seed ^ 0x554E_4445_5250_4153);
            let pool_width = rng.random_range(15.0_f32..=16.5_f32) * r;
            let bank_top = rng.random_range(9.5_f32..=10.5_f32) * r;
            // Dry basin depth is 3.5r..3.8r so a single normal jump clears the far bank when dry.
            let basin_depth = rng.random_range(3.5_f32..=3.8_f32) * r;
            let basin_floor = bank_top - basin_depth;
            // Overhead baffle leaves 2.6r vertical tunnel above the basin floor, blocking both
            // jumping over the top and surface floating when flooded (water sits above baffle bottom).
            let baffle_bottom = basin_floor + 2.6 * r;
            let baffle_top = bank_top + 8.0 * r;
            let water_level = bank_top - 0.55 * r;
            let water_depth_above_bed = water_level - basin_floor;

            let start_inland = rng.random_range(4.5_f32..=5.5_f32) * r;
            let far_inland = rng.random_range(4.0_f32..=5.0_f32) * r;
            let margin = (start_inland + 8.0 * r).max(15.0 * r);
            let center_min = margin + pool_width * 0.5;
            let center_max = (width - margin - pool_width * 0.5).max(center_min);
            let pool_center = if center_max > center_min {
                rng.random_range(center_min..=center_max)
            } else {
                width * 0.5
            };
            let pool_start = pool_center - pool_width * 0.5;
            let pool_end = pool_center + pool_width * 0.5;
            let baffle_start = pool_start + 4.2 * r;
            let baffle_end = pool_end - 4.8 * r;

            let course = visit
                .terrain
                .course
                .as_mut()
                .ok_or("duck course unavailable")?;
            course.surfaces = vec![
                Surface::column(0.0, pool_start, bank_top),
                Surface::column(pool_start, pool_end, basin_floor),
                Surface::column(pool_end, width, bank_top),
                Surface::slab(baffle_start, baffle_end, baffle_bottom, baffle_top),
            ];
            course.waypoints.clear();
            course.portals = None;

            visit.face(if case.entrance_right { -1.0 } else { 1.0 });
            visit.player = Some(PlayerControl::new(None, 1.0, u64::MAX, &visit.movement));
            let spawn_course = Vec2::new(pool_start - start_inland, floor_y + bank_top + r);
            visit.spawn_motion = Some((visit.physics_position(spawn_course), Vec2::ZERO));

            let pool_mid_world_x = visit
                .render_position(Vec2::new((pool_start + pool_end) * 0.5, floor_y))
                .x;
            let target_world =
                visit.render_position(Vec2::new(pool_end + far_inland, floor_y + bank_top + r));
            (
                pool_start,
                pool_end,
                baffle_end,
                bank_top,
                water_depth_above_bed,
                pool_mid_world_x,
                target_world,
            )
        };

        if case.flooded {
            let water = {
                let visit = state.duck_visit.as_ref().ok_or("duck visit unavailable")?;
                let geometry = arena::CourseGeometry::from_terrain(&visit.terrain);
                let mut water = WaterWorld::new(
                    crate::floor::responsive::water_config(visit.layout),
                    geometry.water_pools(),
                )
                .map_err(|_| "failed to construct underpass WaterWorld")?;
                let basin_idx = water
                    .pools()
                    .iter()
                    .position(|p| {
                        let s = p.spec();
                        let left = s.left as f32;
                        let right = (s.left + s.column_width * s.bed.len() as f64) as f32;
                        pool_mid_world_x >= left && pool_mid_world_x <= right
                    })
                    .ok_or("underpass basin pool not found")?;
                let columns: Vec<(f64, f64)> = water.pools()[basin_idx]
                    .columns()
                    .map(|c| (c.left + c.width * 0.5, c.width))
                    .collect();
                for (x, col_w) in columns {
                    water
                        .add_to_pool(basin_idx, x, col_w * f64::from(water_depth_above_bed))
                        .map_err(|_| "failed to fill underpass basin")?;
                }
                water
            };
            state.swim_water = Some(water);
        }

        // Establish real start-bank contact before tick 0.
        {
            let visit = state.duck_visit.as_mut().ok_or("duck visit unavailable")?;
            visit.spawn(&mut state.arena);
            visit.enter(EventPhase::Running);
            let world = state
                .arena
                .held_mut(Owner::Visit)
                .ok_or("underpass arena unavailable")?;
            world.step(DT);
        }

        Ok(Self {
            state,
            case,
            pool_start,
            pool_end,
            baffle_end,
            bank_top,
            target_world,
            far_bank_streak: 0,
            controls: DuckControls::default(),
            progress: UnderpassProgress::default(),
        })
    }

    pub fn case(&self) -> UnderpassCase {
        self.case
    }

    pub fn progress(&self) -> UnderpassProgress {
        self.progress
    }

    pub fn done(&self) -> bool {
        self.progress.completed || self.progress.fell || self.progress.tick >= APPROACH_VISIT_TICKS
    }

    pub fn shared_sensor(&self) -> Result<std::sync::Arc<PolarSensor>, &'static str> {
        self.state.duck_polar_sensor_shared()
    }

    pub fn navigation_goal(&self) -> NavigationGoal {
        NavigationGoal::target(0, self.target_world, Vec2::ZERO)
    }

    pub fn observation_with_water_map_into(
        &self,
        sensor: &PolarSensor,
        include_water_map: bool,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        self.state.duck_polar_observation_with_water_map_into(
            sensor,
            CreatureContext {
                goal: self.navigation_goal(),
                remaining_seconds: APPROACH_VISIT_TICKS.saturating_sub(self.progress.tick) as f32
                    / 60.0,
                previous_move: f32::from(self.controls.move_milli) / 1000.0,
                previous_jump: self.controls.jump,
                previous_run: self.controls.run,
                previous_dive: self.controls.dive,
            },
            include_water_map,
            out,
        )
    }

    pub fn on_start_dry_bank(&self) -> bool {
        let Some(duck) = self.state.duck_visit.as_ref() else {
            return false;
        };
        let Some(world) = self.state.arena.held(Owner::Visit) else {
            return false;
        };
        let Some(course_pos) = duck.position(world) else {
            return false;
        };
        let sub = duck.submerged_fraction(world, self.state.duck_water_pools());
        course_pos.x <= self.pool_start
            && course_pos.y >= duck.layout.floor_y + self.bank_top
            && sub <= 0.0
    }

    pub fn kinematics(&self) -> Option<(Vec2, Vec2, f32, f32, bool)> {
        let duck = self.state.duck_visit.as_ref()?;
        let world = self.state.arena.held(Owner::Visit)?;
        let motion = world.motion(DUCK_BODY)?;
        let sub = duck.submerged_fraction(world, self.state.duck_water_pools());
        Some((
            motion.position,
            motion.linear_velocity,
            duck.radius,
            sub,
            duck.grounded(world),
        ))
    }

    pub fn step(&mut self, controls: DuckControls) -> UnderpassProgress {
        if self.done() {
            return self.progress;
        }
        self.controls = DuckControls {
            move_milli: controls.move_milli.clamp(-1000, 1000),
            ..controls
        };
        if let Some(visit) = self.state.duck_visit.as_mut() {
            visit.set_controls(self.controls);
        }
        ClockScenario::step(&mut self.state, &[], Duration::from_nanos(16_666_667));
        self.progress.tick += 1;

        let Some(duck) = self.state.duck_visit.as_ref() else {
            self.progress.fell = true;
            return self.progress;
        };
        if duck.outcome == Some(ClockDuckOutcome::Fell) {
            self.progress.fell = true;
            return self.progress;
        }
        let Some(world) = self.state.arena.held(Owner::Visit) else {
            self.progress.fell = true;
            return self.progress;
        };
        let sub = duck.submerged_fraction(world, self.state.duck_water_pools());
        self.progress.max_submerged_milli = self
            .progress
            .max_submerged_milli
            .max((sub * 1000.0).round() as u32);
        if let Some(player) = duck.player.as_ref() {
            if player.diving {
                self.progress.dive_ticks += 1;
                if !self.progress.passed_under_baffle {
                    self.progress.dived_before_baffle = true;
                }
            }
            self.progress.swim_strokes = player.swim_strokes;
            self.progress.suppressed_dive_ticks = player.dive_suppressed_ticks;
        }

        let r = duck.radius;
        let grounded = duck.grounded(world);
        let course_pos = duck.position(world).unwrap_or(Vec2::ZERO);
        if course_pos.x >= self.baffle_end {
            self.progress.passed_under_baffle = true;
        }
        let on_far_bank = grounded
            && course_pos.x >= self.pool_end + 2.0 * r
            && course_pos.y >= duck.layout.floor_y + self.bank_top
            && f64::from(sub) < player_control::SWIM_MIN_IMMERSION;
        if on_far_bank {
            self.far_bank_streak += 1;
            if self.far_bank_streak >= FAR_BANK_GROUNDED_TICKS {
                self.progress.completed = true;
            }
        } else {
            self.far_bank_streak = 0;
        }
        self.progress
    }
}

// ---------------------------------------------------------------------------
// Probe 3: Held-Out Clock Weather Visits (Rain & Aquarium on real courses)
// ---------------------------------------------------------------------------

/// Live Clock weather event combined with a held-out duck visit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClockWeatherKind {
    LightRain,
    MediumRain,
    HeavyRain,
    Aquarium,
}

impl ClockWeatherKind {
    pub const fn slug(self) -> &'static str {
        match self {
            Self::LightRain => "light_rain",
            Self::MediumRain => "medium_rain",
            Self::HeavyRain => "heavy_rain",
            Self::Aquarium => "aquarium",
        }
    }

    pub const fn default_start_tick(self) -> u64 {
        match self {
            // Start rain immediately so puddles form during a normal 15-40s visit.
            Self::LightRain | Self::MediumRain | Self::HeavyRain => 0,
            // Start Aquarium shortly after the duck enters so it encounters rapid flooding.
            Self::Aquarium => 150,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DuckWeatherCase {
    pub duck: DuckCase,
    pub weather: ClockWeatherKind,
    pub weather_start_tick: u64,
}

impl DuckWeatherCase {
    pub fn new(duck: DuckCase, weather: ClockWeatherKind) -> Self {
        Self {
            duck,
            weather,
            weather_start_tick: weather.default_start_tick(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DuckWeatherProgress {
    pub tick: u64,
    pub outcome: Option<ClockDuckOutcome>,
    pub waypoints: u32,
    pub max_submerged_milli: u32,
    pub first_water_map_tick: Option<u64>,
    pub first_immersion_tick: Option<u64>,
    pub dive_ticks: u32,
    pub swim_strokes: u32,
    pub suppressed_dive_ticks: u32,
}

pub struct DuckWeatherEpisode {
    episode: DuckEpisode,
    case: DuckWeatherCase,
    weather_triggered: bool,
    sim_tick: u64,
    controls: DuckControls,
    progress: DuckWeatherProgress,
}

impl DuckWeatherEpisode {
    pub fn new(case: DuckWeatherCase) -> Result<Self, &'static str> {
        let mut episode = DuckEpisode::new(case.duck, DuckDriver::External)?;
        if let Some(amount) = match case.weather {
            ClockWeatherKind::LightRain => Some(ClockRainAmount::Light),
            ClockWeatherKind::MediumRain => Some(ClockRainAmount::Medium),
            ClockWeatherKind::HeavyRain => Some(ClockRainAmount::Heavy),
            ClockWeatherKind::Aquarium => None,
        } {
            episode.state.config.rain_amount = amount;
        }
        let mut out = Self {
            episode,
            case,
            weather_triggered: false,
            sim_tick: 0,
            controls: DuckControls::default(),
            progress: DuckWeatherProgress::default(),
        };
        if case.weather_start_tick == 0 {
            out.trigger_weather();
        }
        Ok(out)
    }

    fn trigger_weather(&mut self) {
        if self.weather_triggered {
            return;
        }
        let kind = match self.case.weather {
            ClockWeatherKind::LightRain
            | ClockWeatherKind::MediumRain
            | ClockWeatherKind::HeavyRain => ClockEventKind::Rain,
            ClockWeatherKind::Aquarium => ClockEventKind::Aquarium,
        };
        ClockScenario::step(
            &mut self.episode.state,
            &[ClockAction::preview_event(kind)],
            Duration::ZERO,
        );
        self.weather_triggered = true;
    }

    pub fn case(&self) -> DuckWeatherCase {
        self.case
    }

    pub fn progress(&self) -> DuckWeatherProgress {
        self.progress
    }

    pub fn controls_active(&self) -> bool {
        self.episode.controls_active()
    }

    pub fn done(&self) -> bool {
        self.progress.outcome.is_some() || self.progress.tick >= VISIT_TICKS
    }

    pub fn shared_sensor(&self) -> Result<std::sync::Arc<PolarSensor>, &'static str> {
        self.episode.shared_sensor()
    }

    pub fn observation_with_water_map_into(
        &mut self,
        sensor: &PolarSensor,
        include_water_map: bool,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let duck = self
            .episode
            .state
            .duck_visit
            .as_ref()
            .ok_or("no duck visit")?;
        let goal = self.episode.navigation_goal().ok_or("no duck visit")?;
        let prev = self.controls;
        self.episode
            .state
            .duck_polar_observation_with_water_map_into(
                sensor,
                CreatureContext {
                    goal,
                    remaining_seconds: VISIT_TICKS.saturating_sub(duck.tick) as f32 / 60.0,
                    previous_move: f32::from(prev.move_milli) / 1000.0,
                    previous_jump: prev.jump,
                    previous_run: prev.run,
                    previous_dive: prev.dive,
                },
                include_water_map,
                out,
            )?;
        if self.progress.first_water_map_tick.is_none()
            && out.geometry.water_cells.iter().any(|&w| w > 0.0)
        {
            self.progress.first_water_map_tick = Some(self.sim_tick);
        }
        Ok(())
    }

    pub fn step(&mut self, controls: DuckControls) -> DuckWeatherProgress {
        if self.done() {
            return self.progress;
        }
        if !self.weather_triggered && self.sim_tick >= self.case.weather_start_tick {
            self.trigger_weather();
        }
        self.controls = DuckControls {
            move_milli: controls.move_milli.clamp(-1000, 1000),
            ..controls
        };
        let ep_prog = self.episode.step(self.controls);
        self.sim_tick += 1;
        self.progress.tick = ep_prog.tick;
        self.progress.outcome = ep_prog.outcome;
        self.progress.waypoints = ep_prog.crossings;
        if let Some(duck) = self.episode.state.duck_visit.as_ref() {
            if let Some(world) = self.episode.state.arena.held(Owner::Visit) {
                let sub = duck.submerged_fraction(world, self.episode.state.duck_water_pools());
                let milli = (sub * 1000.0).round() as u32;
                self.progress.max_submerged_milli = self.progress.max_submerged_milli.max(milli);
                if self.progress.first_immersion_tick.is_none()
                    && f64::from(sub) >= player_control::SWIM_MIN_IMMERSION
                {
                    self.progress.first_immersion_tick = Some(self.sim_tick);
                }
            }
            if let Some(player) = duck.player.as_ref() {
                if player.diving {
                    self.progress.dive_ticks += 1;
                }
                self.progress.swim_strokes = player.swim_strokes;
                self.progress.suppressed_dive_ticks = player.dive_suppressed_ticks;
            }
        }
        self.progress
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scripted_twin_basin_controls(
        ep: &TwinBasinEpisode,
        tick: u64,
        go_side: FloodedSide,
    ) -> DuckControls {
        let Some((pos, _vel, r, sub, grounded)) = ep.kinematics() else {
            return DuckControls::default();
        };
        let duck = ep.state.duck_visit.as_ref().unwrap();
        let world = ep.state.arena.held(Owner::Visit).unwrap();
        let cpos = duck.position(world).unwrap();
        let floor_y = duck.layout.floor_y;
        let dir = match go_side {
            FloodedSide::Left => -1.0_f32,
            FloodedSide::Right => 1.0_f32,
        };
        let outer_edge = match go_side {
            FloodedSide::Left => ep.left_basin_left,
            FloodedSide::Right => ep.right_basin_right,
        };
        let mid = duck.width * 0.5;
        let bank_y = floor_y + ep.bank_top;

        // Phase 1: move toward chosen side across basin until stably on outer bank
        // (or recover back onto outer bank if currently in the water).
        let in_water = f64::from(sub) >= player_control::SWIM_MIN_IMMERSION;
        if !ep.progress().crossed_flooded_bank || in_water || cpos.y < bank_y - 0.2 * r {
            let dist_to_edge = (outer_edge - cpos.x) * dir; // positive while still in basin before outer_edge
            let past_outer = dist_to_edge <= -2.2 * r;
            // Stroke as we approach the outer lip (while carrying forward speed), and release once airborne.
            let jump = in_water && dist_to_edge > -0.5 * r && dist_to_edge < 3.5 * r;
            // If stalled flush against the bank wall, back off briefly to regain forward carry.
            let stalled_at_wall =
                in_water && dist_to_edge < 1.3 * r && _vel.x.abs() < 0.3 * r && (tick % 40) < 14;
            let mv = if past_outer {
                0
            } else if stalled_at_wall {
                (-dir * 800.0) as i16
            } else {
                (dir * 1000.0) as i16
            };
            return DuckControls {
                move_milli: mv,
                jump: jump && !stalled_at_wall,
                run: !past_outer && !stalled_at_wall,
                dive: false,
            };
        }
        // Phase 2: climb outer step (+3.0r) -> upper bridge (+6.0r) -> central target.
        let step_edge = match go_side {
            FloodedSide::Left => ep.left_step_edge,
            FloodedSide::Right => ep.right_step_edge,
        };
        let step_y = bank_y + 3.0 * r;
        let bridge_y = bank_y + 6.0 * r;
        if cpos.y < step_y + 0.5 * r {
            // Walk up to the outer step wall, let energy stay above jump fatigue, and hop up onto it.
            let near_step = (cpos.x - step_edge).abs() < 2.2 * r;
            let jump_phase = (tick % 80) < 32;
            let mv = if near_step && grounded && !jump_phase {
                0
            } else {
                (dir * 900.0) as i16
            };
            DuckControls {
                move_milli: mv,
                jump: near_step && jump_phase,
                run: false,
                dive: false,
            }
        } else if cpos.y < bridge_y + 0.5 * r {
            // Walk back onto the outer step to get a clean runway, accelerate inward,
            // and launch right at the step edge with full inward speed onto the upper bridge.
            let inward = -dir;
            let dist_outward = (cpos.x - step_edge) * dir;
            let inward_speed = _vel.x * inward;
            if !grounded {
                // While airborne: if still climbing onto the step (near outer edge with outward motion),
                // keep moving outward to land squarely; once jumping inward, steer onto the bridge.
                let jumping_inward = inward_speed > 0.5 * r;
                DuckControls {
                    move_milli: ((if jumping_inward { inward } else { dir }) * 1000.0) as i16,
                    jump: jumping_inward,
                    run: jumping_inward,
                    dive: false,
                }
            } else if inward_speed > 2.0 * r && dist_outward <= 1.4 * r {
                // Full inward run speed right at the launch lip -> fire clean rising-edge jump!
                DuckControls {
                    move_milli: (inward * 1000.0) as i16,
                    jump: true,
                    run: true,
                    dive: false,
                }
            } else if inward_speed > 0.5 * r || dist_outward >= 2.6 * r {
                // Build inward run speed toward the launch lip.
                DuckControls {
                    move_milli: (inward * 1000.0) as i16,
                    jump: false,
                    run: true,
                    dive: false,
                }
            } else {
                // Just landed near the lip: walk outward onto the step for a clean runway.
                DuckControls {
                    move_milli: (dir * 900.0) as i16,
                    jump: false,
                    run: false,
                    dive: false,
                }
            }
        } else {
            // Walk along upper central bridge to the shared central target.
            let dx = mid - cpos.x;
            let mv = (dx / r).clamp(-1.0, 1.0);
            let _ = pos;
            DuckControls {
                move_milli: (mv * 1000.0) as i16,
                jump: false,
                run: false,
                dive: false,
            }
        }
    }

    fn scripted_underpass_controls(
        ep: &UnderpassEpisode,
        tick: u64,
        allow_dive: bool,
    ) -> DuckControls {
        let Some((_pos, _vel, r, sub, grounded)) = ep.kinematics() else {
            return DuckControls::default();
        };
        let duck = ep.state.duck_visit.as_ref().unwrap();
        let world = ep.state.arena.held(Owner::Visit).unwrap();
        let cpos = duck.position(world).unwrap();
        let screen_dir = if ep.case().entrance_right {
            -1.0_f32
        } else {
            1.0_f32
        };
        let in_water = f64::from(sub) >= player_control::SWIM_MIN_IMMERSION;

        // If flooded and approaching or under the baffle, hold Dive to pass below baffle_bottom.
        let near_or_under_baffle =
            cpos.x >= ep.pool_start + 1.5 * r && cpos.x <= ep.baffle_end + 1.2 * r;
        let dive = allow_dive && in_water && near_or_under_baffle;

        // Once clear of the baffle's far edge, jump up the far wall (dry) or swim-jump onto the far bank (flooded).
        let clear_of_baffle = cpos.x >= ep.baffle_end + 1.4 * r && cpos.x < ep.pool_end + 1.2 * r;
        let jump = !dive
            && clear_of_baffle
            && (if in_water {
                (tick % 24) < 12
            } else {
                (tick % 32) < 20
            });
        let _ = grounded;
        let slow_for_far_landing = cpos.x >= ep.pool_end + 3.0 * r;
        let move_milli = if slow_for_far_landing {
            0
        } else {
            (screen_dir * 950.0) as i16
        };
        DuckControls {
            move_milli,
            jump,
            run: false,
            dive,
        }
    }

    #[test]
    fn twin_basin_pair_has_identical_dry_start_geometry_and_target_and_reverses_preferred_side() {
        let mut flooded_chose = 0usize;
        let mut flooded_crossed = 0usize;
        let mut flooded_reached = 0usize;
        let mut dry_crossed = 0usize;
        let mut dry_trapped = 0usize;
        let mut total = 0usize;

        for seed in 1_u64..=8 {
            let [left_case, right_case] = TwinBasinCase::pair_for_seed(seed);
            let left_ep = TwinBasinEpisode::new(left_case).unwrap();
            let right_ep = TwinBasinEpisode::new(right_case).unwrap();
            let sensor = left_ep.shared_sensor().unwrap();
            let mut obs_l = CreatureObservation::default();
            let mut obs_r = CreatureObservation::default();
            left_ep
                .observation_with_water_map_into(&sensor, true, &mut obs_l)
                .unwrap();
            right_ep
                .observation_with_water_map_into(&sensor, true, &mut obs_r)
                .unwrap();

            // At tick 0 on the dry central bank, EVERY non-water sense and target is bit-identical.
            assert_eq!(
                left_ep.kinematics().unwrap().0,
                right_ep.kinematics().unwrap().0
            );
            assert_eq!(left_ep.navigation_goal(), right_ep.navigation_goal());
            assert_eq!(obs_l.self_goal, obs_r.self_goal);
            assert_eq!(obs_l.geometry.cells, obs_r.geometry.cells);
            assert_eq!(obs_l.geometry.rays, obs_r.geometry.rays);
            assert_eq!(obs_l.geometry.nearest, obs_r.geometry.nearest);
            assert_eq!(obs_l.objects, obs_r.objects);
            assert_ne!(
                obs_l.geometry.water_cells, obs_r.geometry.water_cells,
                "water_cells must distinguish LeftFlooded vs RightFlooded from the dry central bank"
            );
            assert!(obs_l.geometry.water_cells.iter().any(|&w| w > 0.0));
            assert!(obs_r.geometry.water_cells.iter().any(|&w| w > 0.0));

            for case in [left_case, right_case] {
                total += 1;
                // Scripted approach toward the flooded side crosses and reaches the shared target.
                let mut good = TwinBasinEpisode::new(case).unwrap();
                for tick in 0..APPROACH_VISIT_TICKS {
                    let ctrl = scripted_twin_basin_controls(&good, tick, case.flooded_side);
                    good.step(ctrl);
                    if good.done() {
                        break;
                    }
                }
                let gp = good.progress();
                if gp.chose_flooded_basin {
                    flooded_chose += 1;
                }
                if gp.crossed_flooded_bank {
                    flooded_crossed += 1;
                }
                if gp.reached_target {
                    flooded_reached += 1;
                }

                // Scripted approach toward the dry pit side gets trapped and never crosses.
                let wrong_side = match case.flooded_side {
                    FloodedSide::Left => FloodedSide::Right,
                    FloodedSide::Right => FloodedSide::Left,
                };
                let mut bad = TwinBasinEpisode::new(case).unwrap();
                for tick in 0..APPROACH_VISIT_TICKS {
                    let ctrl = scripted_twin_basin_controls(&bad, tick, wrong_side);
                    bad.step(ctrl);
                    if bad.done() {
                        break;
                    }
                }
                let bp = bad.progress();
                if bp.crossed_flooded_bank || bp.reached_target {
                    dry_crossed += 1;
                }
                if bp.trapped_dry_pit {
                    dry_trapped += 1;
                }
            }
        }
        assert_eq!(flooded_chose, total, "expected 100% flooded choice");
        assert_eq!(
            flooded_crossed, total,
            "expected 100% flooded bank crossing"
        );
        assert_eq!(
            flooded_reached, total,
            "expected 100% upper bridge target reach"
        );
        assert_eq!(
            dry_trapped, total,
            "expected 100% dry pit trap on wrong side"
        );
        assert_eq!(
            dry_crossed, 0,
            "wrong side must never cross or reach target"
        );

        // Trying to jump straight up from the central bank must never bypass the basins.
        let mut jump_up = TwinBasinEpisode::new(TwinBasinCase::pair_for_seed(1)[0]).unwrap();
        for tick in 0..300 {
            jump_up.step(DuckControls {
                move_milli: 0,
                jump: (tick % 40) < 25,
                run: false,
                dive: false,
            });
        }
        assert!(!jump_up.progress().reached_target);
    }

    #[test]
    fn underpass_pair_has_identical_dry_start_and_requires_dive_only_when_flooded() {
        let mut dry_ok = 0usize;
        let mut flooded_with_dive_ok = 0usize;
        let mut flooded_no_dive_ok = 0usize;
        let mut total = 0usize;

        for seed in 1_u64..=8 {
            for entrance_right in [false, true] {
                total += 1;
                let [dry_case, wet_case] = UnderpassCase::matched_pair(seed, entrance_right);
                let dry_ep = UnderpassEpisode::new(dry_case).unwrap();
                let wet_ep = UnderpassEpisode::new(wet_case).unwrap();
                let sensor = dry_ep.shared_sensor().unwrap();
                let mut obs_d = CreatureObservation::default();
                let mut obs_w = CreatureObservation::default();
                dry_ep
                    .observation_with_water_map_into(&sensor, true, &mut obs_d)
                    .unwrap();
                wet_ep
                    .observation_with_water_map_into(&sensor, true, &mut obs_w)
                    .unwrap();

                // Exact start invariance: identical start pose, target, solid geometry, and body state.
                assert_eq!(
                    dry_ep.kinematics().unwrap().0,
                    wet_ep.kinematics().unwrap().0
                );
                assert_eq!(dry_ep.navigation_goal(), wet_ep.navigation_goal());
                assert_eq!(obs_d.self_goal, obs_w.self_goal);
                assert_eq!(obs_d.geometry.cells, obs_w.geometry.cells);
                assert_eq!(obs_d.geometry.rays, obs_w.geometry.rays);
                assert_eq!(obs_d.geometry.nearest, obs_w.geometry.nearest);
                assert_eq!(obs_d.objects, obs_w.objects);
                assert!(obs_d.geometry.water_cells.is_empty());
                assert!(obs_w.geometry.water_cells.iter().any(|&w| w > 0.0));

                // Dry condition succeeds with zero Dive.
                let mut d = dry_ep;
                for tick in 0..APPROACH_VISIT_TICKS {
                    let ctrl = scripted_underpass_controls(&d, tick, false);
                    d.step(ctrl);
                    if d.done() {
                        break;
                    }
                }
                if d.progress().completed {
                    dry_ok += 1;
                }

                // Flooded condition fails without Dive (buoyancy floats duck into baffle).
                let mut w_nodive = UnderpassEpisode::new(wet_case).unwrap();
                for tick in 0..APPROACH_VISIT_TICKS {
                    let ctrl = scripted_underpass_controls(&w_nodive, tick, false);
                    w_nodive.step(ctrl);
                    if w_nodive.done() {
                        break;
                    }
                }
                if w_nodive.progress().completed {
                    flooded_no_dive_ok += 1;
                }

                // Flooded condition succeeds with Dive under the baffle.
                let mut w_dive = wet_ep;
                for tick in 0..APPROACH_VISIT_TICKS {
                    let ctrl = scripted_underpass_controls(&w_dive, tick, true);
                    w_dive.step(ctrl);
                    if w_dive.done() {
                        break;
                    }
                }
                if w_dive.progress().completed {
                    assert!(
                        w_dive.progress().dived_before_baffle,
                        "diving script must record dived_before_baffle on seed={seed}"
                    );
                    flooded_with_dive_ok += 1;
                }
            }
        }
        assert_eq!(dry_ok, total, "dry walk+jump must solve 100% without Dive");
        assert_eq!(
            flooded_no_dive_ok, 0,
            "flooded underpass must block non-diving floaters"
        );
        assert_eq!(
            flooded_with_dive_ok, total,
            "flooded underpass with Dive must solve 100%"
        );
    }

    #[test]
    fn twin_basin_separates_bank_departure_from_basin_entry_and_underpass_separates_no_dive_passes()
    {
        // Verify TwinBasin records bank departure strictly before basin entry.
        let case = TwinBasinCase::pair_for_seed(1)[0];
        let mut tb = TwinBasinEpisode::new(case).unwrap();
        for _ in 0..120 {
            tb.step(DuckControls {
                move_milli: -1000,
                jump: false,
                run: false,
                dive: false,
            });
            if tb.progress().first_commit_tick.is_some() {
                break;
            }
        }
        let p = tb.progress();
        assert!(p.departed_flooded_side && !p.departed_dry_side);
        assert!(p.chose_flooded_basin && !p.trapped_dry_pit);
        assert!(
            p.first_departure_tick.unwrap() < p.first_commit_tick.unwrap(),
            "expected first_departure_tick < first_commit_tick: {p:?}"
        );

        // Verify a momentum running-jump pass under the flooded baffle records
        // passed_under_baffle=true with dived_before_baffle=false.
        let wet = UnderpassCase::matched_pair(1, false)[1];
        let mut ep = UnderpassEpisode::new(wet).unwrap();
        for tick in 0..420 {
            let controls = if tick <= 27 {
                DuckControls {
                    move_milli: 750,
                    jump: true,
                    run: true,
                    dive: false,
                }
            } else if tick <= 264 {
                DuckControls {
                    move_milli: 750,
                    jump: false,
                    run: true,
                    dive: false,
                }
            } else if tick <= 271 {
                DuckControls {
                    move_milli: 1000,
                    jump: false,
                    run: false,
                    dive: false,
                }
            } else {
                DuckControls {
                    move_milli: 1000,
                    jump: true,
                    run: false,
                    dive: false,
                }
            };
            ep.step(controls);
            if ep.done() {
                break;
            }
        }
        let up = ep.progress();
        assert!(
            up.passed_under_baffle && !up.dived_before_baffle && up.dive_ticks == 0,
            "momentum pass must record passed_under_baffle without dived_before_baffle: {up:?}"
        );
    }

    #[test]
    fn delayed_weather_preserves_the_return_goal_on_a_wall_course() {
        for entrance_right in [false, true] {
            let case = DuckCase {
                pattern: ClockDuckCoursePattern::Platforms,
                entrance_right,
                ..DuckCase::seeded(0)
            };
            let mut plain = DuckEpisode::new(case, DuckDriver::External).unwrap();
            let mut weather = DuckWeatherEpisode::new(DuckWeatherCase {
                duck: case,
                weather: ClockWeatherKind::LightRain,
                weather_start_tick: VISIT_TICKS + 1,
            })
            .unwrap();
            let sensor = plain.shared_sensor().unwrap();
            let mut observed = CreatureObservation::default();
            while plain.progress().crossings == 0 && !weather.done() {
                let controls = DuckControls {
                    move_milli: if entrance_right { -1000 } else { 1000 },
                    jump: plain.progress().gap_reached,
                    run: true,
                    dive: false,
                };
                plain.step(controls);
                weather.step(controls);
            }
            assert_eq!(plain.progress().crossings, 1);
            weather
                .observation_with_water_map_into(&sensor, true, &mut observed)
                .unwrap();
            assert_eq!(plain.observation(&sensor).unwrap(), observed);
        }
    }

    #[test]
    fn held_out_weather_episodes_expose_water_before_immersion_and_honor_mask() {
        for weather in [ClockWeatherKind::HeavyRain, ClockWeatherKind::Aquarium] {
            let duck_case = DuckCase {
                seed: 42,
                pattern: ClockDuckCoursePattern::Steps,
                entrance_right: false,
                clock_second: 11 * 3600 + 39 * 60 + 31,
                width: 800,
                height: 480,
            };
            let mut ep = DuckWeatherEpisode::new(DuckWeatherCase::new(duck_case, weather)).unwrap();
            let sensor = ep.shared_sensor().unwrap();
            let mut full_obs = CreatureObservation::default();
            let mut masked_obs = CreatureObservation::default();
            let mut saw_map = false;
            for _ in 0..900 {
                if ep.controls_active() {
                    ep.observation_with_water_map_into(&sensor, true, &mut full_obs)
                        .unwrap();
                    ep.observation_with_water_map_into(&sensor, false, &mut masked_obs)
                        .unwrap();
                    assert!(masked_obs.geometry.water_cells.is_empty());
                    assert_eq!(full_obs.self_goal, masked_obs.self_goal);
                    assert_eq!(full_obs.geometry.cells, masked_obs.geometry.cells);
                    if full_obs.geometry.water_cells.iter().any(|&w| w > 0.0) {
                        saw_map = true;
                    }
                }
                ep.step(DuckControls::default());
                if ep.done() {
                    break;
                }
            }
            let p = ep.progress();
            assert!(
                saw_map && p.first_water_map_tick.is_some(),
                "expected {weather:?} to expose polar water map: {p:?}"
            );
            assert!(
                p.first_immersion_tick.is_some() && p.max_submerged_milli >= 200,
                "expected {weather:?} to reach >=20% immersion: {p:?}"
            );
            assert!(
                p.first_water_map_tick.unwrap() <= p.first_immersion_tick.unwrap(),
                "expected water map visible on or before 20% immersion on {weather:?}: {p:?}"
            );
        }
    }
}
