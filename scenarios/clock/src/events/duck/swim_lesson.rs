//! Seeded 15-second bank-to-bank swimming and diving exercises built directly
//! on Clock's production `DuckEvent`, `WaterWorld`, and `PhysicsWorld`.
use super::planner::Surface;
use super::*;
use crate::{ClockAction, ClockConfig, ClockReading, ClockScenario, ClockState};
use engine_common::{
    ClockDuckCoursePattern, ClockEventKind, ClockEventProfile, RenderCircle, RenderColor,
    RenderFrame, RenderPoint, RenderPrimitive, Scenario,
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
use std::cmp::Ordering;
use std::time::Duration;

pub use super::episode::DuckControls;

/// Active control horizon for a full bank-to-bank swim visit (15 seconds at 60 Hz).
pub const SWIM_VISIT_TICKS: u64 = 15 * 60;
/// Active control horizon for an in-water far-bank exit exercise (10 seconds at 60 Hz).
pub const BANK_EXIT_VISIT_TICKS: u64 = 10 * 60;
/// Consecutive grounded ticks at least two radii inland on the far bank
/// required to count a stable bank landing.
pub const FAR_BANK_GROUNDED_TICKS: u32 = 12;

/// Variant of a seeded bank-to-bank swim exercise.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DuckSwimKind {
    /// Dry start bank -> underwater target (>= 2.25r deep) -> surface -> far bank.
    #[default]
    Submerged,
    /// Dry start bank -> surface target -> far bank (so blind diving loses time).
    Surface,
    /// In-water spawn at varied depth, speed, and distance -> climb out onto the far bank.
    BankExit,
    /// Near-bank in-water spawn -> swim back to a pool waypoint -> climb out onto the far bank.
    BankReturn,
    /// Mid-pool in-water spawn near the surface above the target -> dive -> surface -> far bank.
    PoolDive,
}

impl DuckSwimKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Submerged => "Dive",
            Self::Surface => "Surface",
            Self::BankExit => "Bank Exit",
            Self::BankReturn => "Bank Return",
            Self::PoolDive => "Pool Dive",
        }
    }

    pub const fn visit_ticks(self) -> u64 {
        match self {
            Self::Submerged | Self::Surface | Self::PoolDive => SWIM_VISIT_TICKS,
            Self::BankExit | Self::BankReturn => BANK_EXIT_VISIT_TICKS,
        }
    }
}

/// Seeded bank-to-bank swimming case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DuckSwimCase {
    pub seed: u64,
    pub entrance_right: bool,
    pub width: u16,
    pub height: u16,
    pub kind: DuckSwimKind,
}

impl DuckSwimCase {
    /// Deterministic seeded swim pair (`entrance_right = false`, then `true`).
    /// Mixes ~75% submerged dive targets with ~25% surface-only targets.
    pub fn pair_for_seed(seed: u64) -> [Self; 2] {
        Self::pair_for_seed_with_bank_exit(seed, 0.0)
    }

    /// Deterministic seeded swim pair that replaces `bank_exit_fraction` (`0.0..=0.5`)
    /// of draws with mirrored in-water [`DuckSwimKind::BankExit`] exercises while
    /// preserving the exact 3:1 `Submerged`:`Surface` draw on all remaining seeds.
    pub fn pair_for_seed_with_bank_exit(seed: u64, bank_exit_fraction: f32) -> [Self; 2] {
        Self::pair_for_seed_with_bank_lessons(seed, bank_exit_fraction, 0.0)
    }

    /// Deterministic seeded swim pair that replaces `bank_exit_fraction +
    /// bank_return_fraction` (`<= 0.5`) of draws with mirrored in-water
    /// [`DuckSwimKind::BankExit`] and [`DuckSwimKind::BankReturn`] exercises
    /// while preserving the exact 3:1 `Submerged`:`Surface` draw on all
    /// remaining seeds (and keeping `Submerged`/`Surface` draws matched across
    /// equal total bank fractions such as `(0.30, 0.0)` vs `(0.15, 0.15)`).
    pub fn pair_for_seed_with_bank_lessons(
        seed: u64,
        bank_exit_fraction: f32,
        bank_return_fraction: f32,
    ) -> [Self; 2] {
        Self::pair_for_seed_with_lessons(seed, bank_exit_fraction, bank_return_fraction, 0.0)
    }

    /// Deterministic seeded swim pair supporting all training lesson variants:
    /// `bank_exit_fraction + bank_return_fraction <= 0.5` replaces bank-lesson
    /// draws, and `pool_dive_fraction` replaces a deterministic slice of the
    /// remaining `Submerged` draws with in-water [`DuckSwimKind::PoolDive`]
    /// starts while keeping every `BankExit`, `BankReturn`, and `Surface` draw
    /// bit-identical to `pool_dive_fraction == 0.0`.
    pub fn pair_for_seed_with_lessons(
        seed: u64,
        bank_exit_fraction: f32,
        bank_return_fraction: f32,
        pool_dive_fraction: f32,
    ) -> [Self; 2] {
        let mut rng = StdRng::seed_from_u64(seed ^ 0x5741_5445_5238_0001);
        let base_surface = rng.random_range(0_u8..4) == 0;
        let exit_p = bank_exit_fraction.clamp(0.0, 0.5);
        let return_p = bank_return_fraction.clamp(0.0, (0.5 - exit_p).max(0.0));
        let bank_total_p = (exit_p + return_p).min(0.5);
        let bank_draw = rng.random::<f32>();
        let kind = if bank_total_p > 0.0 && bank_draw < bank_total_p {
            if bank_draw < exit_p {
                DuckSwimKind::BankExit
            } else {
                DuckSwimKind::BankReturn
            }
        } else if base_surface {
            DuckSwimKind::Surface
        } else {
            let submerged_budget = (1.0 - bank_total_p) * 0.75;
            let pool_p = pool_dive_fraction.clamp(0.0, submerged_budget);
            if pool_p > 0.0 && rng.random::<f32>() * submerged_budget < pool_p {
                DuckSwimKind::PoolDive
            } else {
                DuckSwimKind::Submerged
            }
        };
        let base = Self {
            seed,
            entrance_right: false,
            width: 800,
            height: 480,
            kind,
        };
        [
            base,
            Self {
                entrance_right: true,
                ..base
            },
        ]
    }

    /// True when `seed`'s ordinary [`DuckSwimKind::BankExit`] spawn falls in
    /// the near-bank band (`2.5..=6.5r` from the far bank), so `BankExit` and
    /// `BankReturn` share bit-identical pool geometry, spawn position, and
    /// launch velocity differing only in the initial navigation target.
    pub fn is_near_bank_start(seed: u64) -> bool {
        let mut exit_rng = StdRng::seed_from_u64(seed ^ 0x4241_4E4B_4558_4954);
        exit_rng.random_range(2.5_f32..=10.5_f32) <= 6.5_f32
    }

    pub const fn is_submerged(self) -> bool {
        matches!(self.kind, DuckSwimKind::Submerged | DuckSwimKind::PoolDive)
    }

    pub const fn visit_ticks(self) -> u64 {
        self.kind.visit_ticks()
    }
}

/// Ordered progress through one composite swim visit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DuckSwimProgress {
    pub tick: u64,
    pub completed: bool,
    pub stages_reached: u8,
    pub total_stages: u8,
    /// Monotonic best fraction (`0..=1000`) closed toward the active stage's
    /// target; counted once per stage and reset when advancing to the next stage.
    pub leg_progress_milli: u32,
    pub underwater_reached: bool,
    pub surface_reached: bool,
    pub far_bank_landed: bool,
    pub fell: bool,
    pub max_submerged_milli: u32,
    pub dive_ticks: u32,
    pub swim_strokes: u32,
    /// Submerged ticks where held Jump suppressed an otherwise-valid Dive request.
    #[serde(default)]
    pub suppressed_dive_ticks: u32,
    /// Tick when `StageKind::Underwater` was tagged (`None` if not reached).
    #[serde(default)]
    pub underwater_tick: Option<u64>,
    /// Tick when `StageKind::Surface` was tagged (`None` if not reached).
    #[serde(default)]
    pub surface_tick: Option<u64>,
    /// On `Submerged` visits, the first tick after tagging underwater when
    /// hull immersion returned to `<= 80%`.
    #[serde(default)]
    pub first_ascent_near_surface_tick: Option<u64>,
    /// Horizontal offset from the surface waypoint in milli-radii measured at
    /// `first_ascent_near_surface_tick`.
    #[serde(default)]
    pub ascent_lateral_error_milli_r: Option<u32>,
    /// Remaining visit ticks at the moment `StageKind::Surface` was tagged.
    #[serde(default)]
    pub surface_remaining_ticks: Option<u64>,
    /// True once the duck makes dry grounded contact past the far bank edge
    /// during the `FarBank` stage, even before holding the inland landing streak.
    #[serde(default)]
    pub far_bank_contact: bool,
    /// Longest consecutive grounded streak achieved at least two radii inland
    /// on the far bank (`0..=FAR_BANK_GROUNDED_TICKS`).
    #[serde(default)]
    pub max_far_bank_streak: u32,
    /// First simulation tick where the duck made dry grounded contact on either
    /// bank (`grounded && submerged < SWIM_MIN_IMMERSION`).
    #[serde(default)]
    pub first_dry_contact_tick: Option<u64>,
}

/// Exact open-water swim score for one visit:
/// 1. Completion (`completed = true` outranks incomplete),
/// 2. Ordered stages reached (`stages_reached`),
/// 3. Monotonic best fraction of the current leg closed (`leg_progress_milli`),
/// 4. Faster completion time (`-ticks`) only among finishers.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct DuckSwimScore {
    pub completed: bool,
    pub stages_reached: u8,
    pub leg_progress_milli: u32,
    pub completion_ticks: u64,
}

impl Default for DuckSwimScore {
    fn default() -> Self {
        Self {
            completed: false,
            stages_reached: 0,
            leg_progress_milli: 0,
            completion_ticks: u64::MAX,
        }
    }
}

impl PartialEq for DuckSwimScore {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for DuckSwimScore {}

impl DuckSwimScore {
    pub fn from_progress(progress: DuckSwimProgress) -> Self {
        Self {
            completed: progress.completed,
            stages_reached: progress.stages_reached,
            leg_progress_milli: if progress.completed {
                1000
            } else {
                progress.leg_progress_milli
            },
            completion_ticks: if progress.completed {
                progress.tick
            } else {
                u64::MAX
            },
        }
    }
}

impl Ord for DuckSwimScore {
    fn cmp(&self, other: &Self) -> Ordering {
        self.completed
            .cmp(&other.completed)
            .then_with(|| self.stages_reached.cmp(&other.stages_reached))
            .then_with(|| self.leg_progress_milli.cmp(&other.leg_progress_milli))
            .then_with(|| {
                if self.completed && other.completed {
                    other.completion_ticks.cmp(&self.completion_ticks)
                } else {
                    Ordering::Equal
                }
            })
    }
}

impl PartialOrd for DuckSwimScore {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Mirrored two-direction swim pair fitness, ordering the weaker door first
/// so two-way swimming is always rewarded over one-sided habits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DuckSwimPairFitness {
    pub worse: DuckSwimScore,
    pub better: DuckSwimScore,
}

impl DuckSwimPairFitness {
    pub fn from_pair(a: DuckSwimScore, b: DuckSwimScore) -> Self {
        if a <= b {
            Self {
                worse: a,
                better: b,
            }
        } else {
            Self {
                worse: b,
                better: a,
            }
        }
    }
}

impl Ord for DuckSwimPairFitness {
    fn cmp(&self, other: &Self) -> Ordering {
        self.worse
            .cmp(&other.worse)
            .then_with(|| self.better.cmp(&other.better))
    }
}

impl PartialOrd for DuckSwimPairFitness {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, Copy)]
struct SwimLayoutSpec {
    pool_start: f32,
    pool_end: f32,
    water_level: f32,
    start_bank_top: f32,
    far_bank_top: f32,
    start_inland: f32,
    target_x: f32,
    target_depth: f32,
    far_goal_inland: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StageKind {
    Underwater,
    Surface,
    FarBank,
}

#[derive(Debug, Clone, Copy)]
struct SwimStage {
    kind: StageKind,
    goal_world: Vec2,
}

pub struct DuckSwimEpisode {
    pub(super) state: ClockState,
    case: DuckSwimCase,
    pool_end: f32,
    far_bank_height_r: f32,
    paired_return_waypoint: Option<Vec2>,
    surface_goal_x: Option<f32>,
    stages: Vec<SwimStage>,
    stage_idx: usize,
    leg_start_dist: f32,
    far_bank_streak: u32,
    controls: DuckControls,
    progress: DuckSwimProgress,
}

impl DuckSwimEpisode {
    pub fn new(case: DuckSwimCase) -> Result<Self, &'static str> {
        let aspect = f32::from(case.width) / f32::from(case.height);
        if !(crate::MIN_ASPECT_RATIO..=crate::MAX_ASPECT_RATIO).contains(&aspect) {
            return Err("invalid swim case dimensions");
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
            spec,
            far_bank_height_r,
            paired_return_waypoint,
            radius,
            floor_y,
            world_pool_center_x,
            surface_goal_x,
            initial_vel,
            stages,
        ) = {
            let visit = state.duck_visit.as_mut().ok_or("duck visit unavailable")?;
            let r = visit.radius;
            let width = visit.width;
            let floor_y = visit.layout.floor_y;

            let mut rng = StdRng::seed_from_u64(case.seed ^ 0x4241_4E4B_5357_494D);
            let pool_width = rng.random_range(14.0_f32..=18.0_f32) * r;
            let pool_depth = rng.random_range(10.0_f32..=11.0_f32) * r;
            let start_bank_height = rng.random_range(0.5_f32..=1.5_f32) * r;
            let far_bank_height_r = rng.random_range(0.5_f32..=1.5_f32);
            let far_bank_height = far_bank_height_r * r;
            let start_inland = rng.random_range(4.0_f32..=6.0_f32) * r;
            let target_frac = rng.random_range(0.28_f32..=0.72_f32);
            // Keep submerged targets >= 2.25r deep so Dive is strictly required.
            let target_depth = rng.random_range(2.25_f32..=5.5_f32) * r;
            let far_goal_inland = rng.random_range(4.0_f32..=5.0_f32) * r;

            let margin = (start_inland + 8.0 * r).max(16.0 * r);
            let center_min = margin + pool_width * 0.5;
            let center_max = (width - margin - pool_width * 0.5).max(center_min);
            let pool_center = if center_max > center_min {
                rng.random_range(center_min..=center_max)
            } else {
                width * 0.5
            };
            let pool_start = pool_center - pool_width * 0.5;
            let pool_end = pool_center + pool_width * 0.5;
            let water_level = pool_depth;
            let start_bank_top = water_level + start_bank_height;
            let far_bank_top = water_level + far_bank_height;
            let target_x = pool_start + pool_width * target_frac;

            let spec = SwimLayoutSpec {
                pool_start,
                pool_end,
                water_level,
                start_bank_top,
                far_bank_top,
                start_inland,
                target_x,
                target_depth,
                far_goal_inland,
            };

            let course = visit
                .terrain
                .course
                .as_mut()
                .ok_or("duck course unavailable")?;
            course.surfaces = vec![
                Surface::column(0.0, spec.pool_start, spec.start_bank_top),
                Surface::column(spec.pool_start, spec.pool_end, 0.0),
                Surface::column(spec.pool_end, width, spec.far_bank_top),
            ];
            course.waypoints.clear();
            course.portals = None;

            visit.face(if case.entrance_right { -1.0 } else { 1.0 });
            visit.player = Some(PlayerControl::new(None, 1.0, u64::MAX, &visit.movement));
            let (spawn_course, initial_vel, paired_return_waypoint) = match case.kind {
                DuckSwimKind::Submerged | DuckSwimKind::Surface => {
                    // Start on the dry bank so support can be established before control
                    // and water_coverage sees the pool from dry land before immersion rises.
                    (
                        Vec2::new(
                            spec.pool_start - spec.start_inland,
                            floor_y + spec.start_bank_top + r,
                        ),
                        None,
                        None,
                    )
                }
                DuckSwimKind::BankExit | DuckSwimKind::BankReturn => {
                    // Spawn directly in the pool at varied distance, depth, and mirrored
                    // approach velocity so the duck practices surfacing and climbing out
                    // under its own control from open water. `BankReturn` keeps the start
                    // in the near-bank band (`2.5..=6.5r`) and places its first target
                    // back in open water (`3.0..=6.0r` behind spawn) so seeds where
                    // `BankExit` also spawns within `6.5r` share bit-identical starts.
                    let mut exit_rng = StdRng::seed_from_u64(case.seed ^ 0x4241_4E4B_4558_4954);
                    let raw_dist_from_far_r = exit_rng.random_range(2.5_f32..=10.5_f32);
                    let dist_from_far_r =
                        if case.kind == DuckSwimKind::BankReturn && raw_dist_from_far_r > 6.5_f32 {
                            raw_dist_from_far_r - 4.0_f32
                        } else {
                            raw_dist_from_far_r
                        };
                    let spawn_x = (spec.pool_end - dist_from_far_r * r)
                        .clamp(spec.pool_start + 2.0 * r, spec.pool_end - 2.0 * r);
                    // Half near-surface (post-resurface bobbing, still strictly wet)
                    // and half deep underwater (mid-ascent from a dive).
                    let spawn_depth = if exit_rng.random_bool(0.5) {
                        exit_rng.random_range(-0.15_f32..=0.85_f32) * r
                    } else {
                        exit_rng.random_range(0.85_f32..=4.5_f32) * r
                    };
                    let spawn_y = floor_y + (spec.water_level - spawn_depth).max(2.0 * r);
                    let vx_course =
                        exit_rng.random_range(-4.0_f32..=6.0_f32) * r * visit.movement.pace;
                    let vy = exit_rng.random_range(-2.0_f32..=3.0_f32) * r * visit.movement.pace;
                    let max_offset_r = ((spawn_x - (spec.pool_start + 2.0 * r)) / r).min(6.0_f32);
                    let return_offset_r = if max_offset_r > 3.0_f32 {
                        exit_rng.random_range(3.0_f32..=max_offset_r)
                    } else {
                        max_offset_r.max(0.0_f32)
                    };
                    let return_wp_x =
                        (spawn_x - return_offset_r * r).max(spec.pool_start + 2.0 * r);
                    let return_wp =
                        visit.render_position(Vec2::new(return_wp_x, floor_y + spec.water_level));
                    (
                        Vec2::new(spawn_x, spawn_y),
                        Some(Vec2::new(vx_course * visit.direction, vy)),
                        Some(return_wp),
                    )
                }
                DuckSwimKind::PoolDive => {
                    // Spawn directly in the pool near the surface slightly upstream
                    // of `target_x` so diving down toward the underwater waypoint gives
                    // an immediate vertical gradient without the dry-bank horizontal
                    // skimming ceiling, while preserving the full 3-stage composite
                    // sequence (`Underwater -> Surface -> FarBank`).
                    let mut dive_rng = StdRng::seed_from_u64(case.seed ^ 0x504F_4F4C_4449_5645);
                    let offset_r = dive_rng.random_range(0.5_f32..=3.5_f32);
                    let spawn_x = (spec.target_x - offset_r * r)
                        .clamp(spec.pool_start + 2.0 * r, spec.pool_end - 2.0 * r);
                    let spawn_depth = dive_rng.random_range(0.15_f32..=0.65_f32) * r;
                    let spawn_y = floor_y + (spec.water_level - spawn_depth).max(2.0 * r);
                    let vx_course =
                        dive_rng.random_range(-1.5_f32..=3.5_f32) * r * visit.movement.pace;
                    let vy = dive_rng.random_range(-0.5_f32..=0.5_f32) * r * visit.movement.pace;
                    (
                        Vec2::new(spawn_x, spawn_y),
                        Some(Vec2::new(vx_course * visit.direction, vy)),
                        None,
                    )
                }
            };
            visit.spawn_motion = Some((visit.physics_position(spawn_course), Vec2::ZERO));

            let pool_mid_world =
                visit.render_position(Vec2::new((spec.pool_start + spec.pool_end) * 0.5, floor_y));
            let surface_goal =
                visit.render_position(Vec2::new(spec.target_x, floor_y + spec.water_level));
            let far_goal = visit.render_position(Vec2::new(
                spec.pool_end + spec.far_goal_inland,
                floor_y + spec.far_bank_top + r,
            ));
            let mut stages = Vec::with_capacity(3);
            let surface_goal_x = match case.kind {
                DuckSwimKind::Submerged | DuckSwimKind::PoolDive => {
                    let sub_goal = visit.render_position(Vec2::new(
                        spec.target_x,
                        floor_y + spec.water_level - spec.target_depth,
                    ));
                    stages.push(SwimStage {
                        kind: StageKind::Underwater,
                        goal_world: sub_goal,
                    });
                    stages.push(SwimStage {
                        kind: StageKind::Surface,
                        goal_world: surface_goal,
                    });
                    Some(surface_goal.x)
                }
                DuckSwimKind::Surface => {
                    stages.push(SwimStage {
                        kind: StageKind::Surface,
                        goal_world: surface_goal,
                    });
                    Some(surface_goal.x)
                }
                DuckSwimKind::BankExit => None,
                DuckSwimKind::BankReturn => {
                    let wp = paired_return_waypoint.ok_or("bank return waypoint unavailable")?;
                    stages.push(SwimStage {
                        kind: StageKind::Surface,
                        goal_world: wp,
                    });
                    Some(wp.x)
                }
            };
            stages.push(SwimStage {
                kind: StageKind::FarBank,
                goal_world: far_goal,
            });
            (
                spec,
                far_bank_height_r,
                paired_return_waypoint,
                r,
                floor_y,
                pool_mid_world.x,
                surface_goal_x,
                initial_vel,
                stages,
            )
        };

        // Construct the real still-water basin from the course geometry and fill
        // only the central pool to `spec.water_level`.
        let water = {
            let visit = state.duck_visit.as_ref().ok_or("duck visit unavailable")?;
            let geometry = arena::CourseGeometry::from_terrain(&visit.terrain);
            let mut water = WaterWorld::new(
                crate::floor::responsive::water_config(visit.layout),
                geometry.water_pools(),
            )
            .map_err(|_| "failed to construct swim WaterWorld")?;
            let basin_idx = water
                .pools()
                .iter()
                .position(|p| {
                    let s = p.spec();
                    let left = s.left as f32;
                    let right = (s.left + s.column_width * s.bed.len() as f64) as f32;
                    world_pool_center_x >= left && world_pool_center_x <= right
                })
                .ok_or("swim basin pool not found in course geometry")?;
            let columns: Vec<(f64, f64)> = water.pools()[basin_idx]
                .columns()
                .map(|c| (c.left + c.width * 0.5, c.width))
                .collect();
            for (x, col_w) in columns {
                water
                    .add_to_pool(basin_idx, x, col_w * f64::from(spec.water_level))
                    .map_err(|_| "failed to fill swim basin")?;
            }
            water
        };
        state.swim_water = Some(water);

        // Populate broadphase and establish bank contact (for dry starts) before
        // the first decision while keeping the lesson clock and controller at tick 0.
        let start_pos_world = {
            let visit = state.duck_visit.as_mut().ok_or("duck visit unavailable")?;
            visit.spawn(&mut state.arena);
            visit.enter(EventPhase::Running);
            let world = state
                .arena
                .held_mut(Owner::Visit)
                .ok_or("swim arena unavailable")?;
            world.step(DT);
            if let Some(vel) = initial_vel {
                // Restore the exact seeded in-water launch velocity after the broadphase step.
                world.set_velocity(DUCK_BODY, vel, 0.0, true);
            }
            world
                .motion(DUCK_BODY)
                .ok_or("duck body missing after spawn")?
                .position
        };
        let _ = floor_y;
        let first_dist = start_pos_world
            .distance_to(stages[0].goal_world)
            .max(radius);
        let progress = DuckSwimProgress {
            total_stages: stages.len() as u8,
            ..DuckSwimProgress::default()
        };
        Ok(Self {
            state,
            case,
            pool_end: spec.pool_end,
            far_bank_height_r,
            paired_return_waypoint,
            surface_goal_x,
            stages,
            stage_idx: 0,
            leg_start_dist: first_dist,
            far_bank_streak: 0,
            controls: DuckControls::default(),
            progress,
        })
    }

    pub fn case(&self) -> DuckSwimCase {
        self.case
    }

    /// Far bank height above the still waterline in duck radii (`0.5..=1.5`).
    pub const fn far_bank_height_r(&self) -> f32 {
        self.far_bank_height_r
    }

    /// World-space pool return waypoint associated with `BankExit` and
    /// `BankReturn` starts (used as stage 0 on `BankReturn` and as the
    /// incidental-touch reference in paired goal-contrast diagnostics).
    pub const fn paired_return_waypoint(&self) -> Option<Vec2> {
        self.paired_return_waypoint
    }

    /// True when the duck is currently within `1r` of `paired_return_waypoint`
    /// while immersed in swimmable water at `<= 80%` immersion (the exact
    /// hit condition used by [`StageKind::Surface`]).
    pub fn at_return_waypoint(&self) -> bool {
        let Some(wp) = self.paired_return_waypoint else {
            return false;
        };
        let Some((pos, _, r, sub, _)) = self.kinematics() else {
            return false;
        };
        pos.distance_to(wp) <= r
            && f64::from(sub) >= player_control::SWIM_MIN_IMMERSION
            && sub <= 0.80
    }

    pub fn progress(&self) -> DuckSwimProgress {
        self.progress
    }

    pub fn score(&self) -> DuckSwimScore {
        DuckSwimScore::from_progress(self.progress)
    }

    pub fn visit_ticks(&self) -> u64 {
        self.case.visit_ticks()
    }

    pub fn done(&self) -> bool {
        self.progress.completed
            || self.progress.fell
            || self.progress.tick >= self.case.visit_ticks()
    }

    pub fn shared_sensor(&self) -> Result<std::sync::Arc<PolarSensor>, &'static str> {
        self.state.duck_polar_sensor_shared()
    }

    pub fn navigation_goal(&self) -> Option<NavigationGoal> {
        let stage = self
            .stages
            .get(self.stage_idx)
            .or_else(|| self.stages.last())?;
        Some(NavigationGoal::target(
            self.stage_idx as u64,
            stage.goal_world,
            Vec2::ZERO,
        ))
    }

    pub fn observation_into(
        &self,
        sensor: &PolarSensor,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        self.observation_with_water_map_into(sensor, true, out)
    }

    pub fn observation_with_water_map_into(
        &self,
        sensor: &PolarSensor,
        include_water_map: bool,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let goal = self.navigation_goal().ok_or("swim visit has no stage")?;
        self.state.duck_polar_observation_with_water_map_into(
            sensor,
            CreatureContext {
                goal,
                remaining_seconds: self.case.visit_ticks().saturating_sub(self.progress.tick)
                    as f32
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

    pub fn observation(&self, sensor: &PolarSensor) -> Result<CreatureObservation, &'static str> {
        let mut out = CreatureObservation::default();
        self.observation_into(sensor, &mut out)?;
        Ok(out)
    }

    pub fn render(&self) -> RenderFrame {
        let mut frame = ClockScenario::render_frame(&self.state);
        if let Some(stage) = self.stages.get(self.stage_idx) {
            let radius = self
                .state
                .duck_visit
                .as_ref()
                .map_or(0.35, |visit| visit.radius * 0.55);
            let color = match stage.kind {
                StageKind::Underwater => RenderColor::rgba(0.18, 0.78, 0.96, 0.85),
                StageKind::Surface => RenderColor::rgba(0.98, 0.86, 0.25, 0.85),
                StageKind::FarBank => RenderColor::rgba(0.35, 0.92, 0.52, 0.85),
            };
            frame.push_primitive(
                60,
                RenderPrimitive::Circle(RenderCircle::filled(
                    RenderPoint::new(stage.goal_world.x, stage.goal_world.y),
                    radius,
                    color,
                )),
            );
        }
        frame
    }

    /// World-space kinematics and live post-step immersion for diagnostic scripts/tests.
    pub fn kinematics(&self) -> Option<(Vec2, Vec2, f32, f32, bool)> {
        let duck = self.state.duck_visit.as_ref()?;
        let world = self.state.arena.held(Owner::Visit)?;
        let motion = world.motion(DUCK_BODY)?;
        let pools = self.state.duck_water_pools();
        let submerged = duck.submerged_fraction(world, pools);
        Some((
            motion.position,
            motion.linear_velocity,
            duck.radius,
            submerged,
            duck.grounded(world),
        ))
    }

    pub fn step(&mut self, controls: DuckControls) -> DuckSwimProgress {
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
        let pools = self.state.duck_water_pools();
        let submerged = duck.submerged_fraction(world, pools);
        let sub_milli = (submerged * 1000.0).round() as u32;
        self.progress.max_submerged_milli = self.progress.max_submerged_milli.max(sub_milli);
        if let Some(player) = duck.player.as_ref() {
            if player.diving {
                self.progress.dive_ticks += 1;
            }
            self.progress.swim_strokes = player.swim_strokes;
            self.progress.suppressed_dive_ticks = player.dive_suppressed_ticks;
        }

        let pos_world = motion.position;
        let radius = duck.radius;
        let grounded = duck.grounded(world);
        let course_pos = duck.position(world).unwrap_or(Vec2::ZERO);

        if self.progress.first_dry_contact_tick.is_none()
            && grounded
            && f64::from(submerged) < player_control::SWIM_MIN_IMMERSION
        {
            self.progress.first_dry_contact_tick = Some(self.progress.tick);
        }

        if self.progress.underwater_reached
            && self.progress.first_ascent_near_surface_tick.is_none()
            && submerged <= 0.80
        {
            self.progress.first_ascent_near_surface_tick = Some(self.progress.tick);
            if let Some(surface_x) = self.surface_goal_x {
                let lat_err_r = (pos_world.x - surface_x).abs() / radius.max(1.0e-6);
                self.progress.ascent_lateral_error_milli_r =
                    Some((lat_err_r * 1000.0).round() as u32);
            }
        }

        if let Some(stage) = self.stages.get(self.stage_idx).copied() {
            let dist = pos_world.distance_to(stage.goal_world);
            let raw_frac =
                ((self.leg_start_dist - dist) / self.leg_start_dist.max(radius)).clamp(0.0, 1.0);
            let mut stage_done = false;
            match stage.kind {
                StageKind::Underwater => {
                    let milli = (raw_frac * 1000.0).round() as u32;
                    self.progress.leg_progress_milli =
                        self.progress.leg_progress_milli.max(milli.min(999));
                    if dist <= radius && f64::from(submerged) >= player_control::SWIM_MIN_IMMERSION
                    {
                        self.progress.underwater_reached = true;
                        self.progress.underwater_tick = Some(self.progress.tick);
                        stage_done = true;
                    }
                }
                StageKind::Surface => {
                    let milli = (raw_frac * 1000.0).round() as u32;
                    self.progress.leg_progress_milli =
                        self.progress.leg_progress_milli.max(milli.min(999));
                    let entered = self.stage_idx != 0
                        || f64::from(submerged) >= player_control::SWIM_MIN_IMMERSION;
                    if entered && dist <= radius && submerged <= 0.80 {
                        self.progress.surface_reached = true;
                        self.progress.surface_tick = Some(self.progress.tick);
                        self.progress.surface_remaining_ticks =
                            Some(self.case.visit_ticks().saturating_sub(self.progress.tick));
                        stage_done = true;
                    }
                }
                StageKind::FarBank => {
                    let touched_far_bank = grounded
                        && course_pos.x >= self.pool_end
                        && f64::from(submerged) < player_control::SWIM_MIN_IMMERSION;
                    if touched_far_bank {
                        self.progress.far_bank_contact = true;
                    }
                    let on_far_bank =
                        touched_far_bank && course_pos.x >= self.pool_end + 2.0 * radius;
                    if on_far_bank {
                        self.far_bank_streak += 1;
                        self.progress.max_far_bank_streak =
                            self.progress.max_far_bank_streak.max(self.far_bank_streak);
                    } else {
                        self.far_bank_streak = 0;
                    }
                    let dist_milli = (raw_frac * 900.0).round() as u32;
                    let streak_milli = (self.far_bank_streak.min(FAR_BANK_GROUNDED_TICKS) * 100)
                        / FAR_BANK_GROUNDED_TICKS;
                    self.progress.leg_progress_milli = self
                        .progress
                        .leg_progress_milli
                        .max((dist_milli + streak_milli).min(999));
                    if self.far_bank_streak >= FAR_BANK_GROUNDED_TICKS {
                        self.progress.far_bank_landed = true;
                        stage_done = true;
                    }
                }
            }
            if stage_done {
                self.stage_idx += 1;
                self.progress.stages_reached = self.stage_idx as u8;
                self.far_bank_streak = 0;
                if self.stage_idx >= self.stages.len() {
                    self.progress.completed = true;
                    self.progress.leg_progress_milli = 1000;
                } else {
                    self.progress.leg_progress_milli = 0;
                    self.leg_start_dist = pos_world
                        .distance_to(self.stages[self.stage_idx].goal_world)
                        .max(radius);
                }
            }
        }
        self.progress
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_rapier::world::polar::policy::{
        SELF_DIVE_RECHARGING_INDEX, SELF_DIVE_RESERVE_INDEX, SELF_SUBMERGED_INDEX,
    };

    fn scripted_swim_controls(
        episode: &DuckSwimEpisode,
        tick: u64,
        allow_jump: bool,
        allow_dive: bool,
    ) -> DuckControls {
        let Some((pos, vel, r, _sub, _grounded)) = episode.kinematics() else {
            return DuckControls::default();
        };
        let Some(goal) = episode.navigation_goal() else {
            return DuckControls::default();
        };
        let dx_r = (goal.position.x - pos.x) / r;
        let dy_r = (goal.position.y - pos.y) / r;
        let vx_r = vel.x / r;
        let steer = (0.55 * dx_r - 0.12 * vx_r).clamp(-1.0, 1.0);
        let dive = allow_dive && dy_r < -0.65 && dx_r.abs() < 1.8;
        let jump = allow_jump && !dive && dy_r > 0.6 && (tick % 30) < 15;
        DuckControls {
            move_milli: (steer * 1000.0).round() as i16,
            jump,
            run: false,
            dive,
        }
    }

    #[test]
    fn first_decision_has_supported_feet_and_can_jump_from_either_bank() {
        for case in DuckSwimCase::pair_for_seed(42) {
            let mut ep = DuckSwimEpisode::new(case).unwrap();
            let (start, _, r, immersion, grounded) = ep.kinematics().unwrap();
            assert_eq!(ep.progress().tick, 0);
            assert_eq!(immersion, 0.0);
            assert!(grounded);
            let sensor = ep.shared_sensor().unwrap();
            let obs = ep.observation(&sensor).unwrap();
            assert_eq!(obs.self_goal[18], 1.0);
            for _ in 0..12 {
                ep.step(DuckControls {
                    jump: true,
                    ..DuckControls::default()
                });
            }
            assert!(ep.kinematics().unwrap().0.y > start.y + r);
        }
    }

    #[test]
    fn first_surface_target_requires_entering_swimmable_water() {
        for case in DuckSwimCase::pair_for_seed(62) {
            let mut ep = DuckSwimEpisode::new(DuckSwimCase {
                kind: DuckSwimKind::Surface,
                ..case
            })
            .unwrap();
            while !ep.done() && !ep.progress().surface_reached {
                let ctrl = scripted_swim_controls(&ep, ep.progress().tick, true, true);
                ep.step(ctrl);
            }
            assert!(ep.progress().surface_reached);
            assert!(ep.progress().surface_tick.is_some());
            assert!(ep.progress().surface_remaining_ticks.is_some());
            let (_, _, _, immersion, _) = ep.kinematics().unwrap();
            assert!(f64::from(immersion) >= player_control::SWIM_MIN_IMMERSION);
            assert!(immersion <= 0.80);
        }
    }

    #[test]
    fn score_ord_eq_default_and_suppressed_dive_and_render_marker_are_consistent() {
        let default_score = DuckSwimScore::default();
        let measured_zero = DuckSwimScore::from_progress(DuckSwimProgress::default());
        assert_eq!(default_score.cmp(&measured_zero), Ordering::Equal);
        assert_eq!(default_score, measured_zero);
        let arbitrary_incomplete = DuckSwimScore {
            completed: false,
            stages_reached: 0,
            leg_progress_milli: 0,
            completion_ticks: 123,
        };
        assert_eq!(default_score.cmp(&arbitrary_incomplete), Ordering::Equal);
        assert_eq!(default_score, arbitrary_incomplete);

        // Rendering must visually distinguish underwater vs surface initial target.
        let sub_case = DuckSwimCase {
            seed: 42,
            entrance_right: false,
            width: 800,
            height: 480,
            kind: DuckSwimKind::Submerged,
        };
        let surf_case = DuckSwimCase {
            kind: DuckSwimKind::Surface,
            ..sub_case
        };
        let sub_ep = DuckSwimEpisode::new(sub_case).unwrap();
        let surf_ep = DuckSwimEpisode::new(surf_case).unwrap();
        let sub_frame = sub_ep.render();
        assert_ne!(sub_frame, surf_ep.render());
        // The still-water basin must render blue water polygons on the background layer.
        let has_water_poly = sub_frame
            .layers
            .iter()
            .filter(|layer| layer.z == 0)
            .flat_map(|layer| layer.primitives.iter())
            .any(|prim| match prim {
                RenderPrimitive::Polygon(poly) => poly
                    .fill
                    .is_some_and(|f| f.color.b > 0.6 && f.color.b > f.color.r),
                _ => false,
            });
        assert!(
            has_water_poly,
            "swim lesson render frame must draw the visible blue water basin"
        );

        // Holding Jump + Dive simultaneously while submerged records suppressed_dive_ticks.
        let mut ep = sub_ep;
        for _ in 0..180 {
            ep.step(DuckControls {
                move_milli: 1000,
                jump: true,
                run: false,
                dive: true,
            });
            if ep.progress().suppressed_dive_ticks > 0 {
                break;
            }
        }
        assert!(
            ep.progress().suppressed_dive_ticks > 0,
            "expected Jump+Dive in water to record suppressed_dive_ticks"
        );
    }

    #[test]
    fn scripted_controller_completes_composite_swim_and_controls_validate_dive_and_jump() {
        let mut submerged_completed = 0usize;
        let mut submerged_total = 0usize;
        let mut surface_completed = 0usize;
        let mut surface_total = 0usize;

        for seed in 1_u64..=12 {
            for case in DuckSwimCase::pair_for_seed(seed) {
                let mut ep = DuckSwimEpisode::new(case).unwrap();
                for tick in 0..SWIM_VISIT_TICKS {
                    let ctrl = scripted_swim_controls(&ep, tick, true, true);
                    ep.step(ctrl);
                    if ep.done() {
                        break;
                    }
                }
                let p = ep.progress();
                if case.is_submerged() {
                    submerged_total += 1;
                    assert!(
                        p.underwater_reached && p.surface_reached,
                        "scripted must reach underwater + surface on seed={seed} right={}: {p:?}",
                        case.entrance_right
                    );
                    assert!(p.underwater_tick.is_some());
                    assert!(p.first_ascent_near_surface_tick.is_some());
                    assert!(p.ascent_lateral_error_milli_r.is_some());
                    assert!(p.surface_tick.is_some());
                    assert!(p.surface_remaining_ticks.is_some());
                    if p.completed {
                        assert!(p.far_bank_contact);
                        assert_eq!(p.max_far_bank_streak, FAR_BANK_GROUNDED_TICKS);
                        submerged_completed += 1;
                    }
                } else {
                    surface_total += 1;
                    assert!(
                        p.surface_reached,
                        "scripted must reach surface on seed={seed} right={}: {p:?}",
                        case.entrance_right
                    );
                    if p.completed {
                        assert!(p.far_bank_contact);
                        assert_eq!(p.max_far_bank_streak, FAR_BANK_GROUNDED_TICKS);
                        surface_completed += 1;
                    }
                }
            }
        }
        assert!(submerged_total >= 12 && surface_total >= 4);
        assert!(
            submerged_completed * 2 >= submerged_total,
            "expected strong composite completion: {submerged_completed}/{submerged_total}"
        );
        assert!(
            surface_completed * 2 >= surface_total,
            "expected strong surface completion: {surface_completed}/{surface_total}"
        );

        // Control checks: withholding Dive reaches 0 underwater targets; withholding Jump reaches 0 far-bank landings.
        let mut checked_submerged = 0usize;
        for seed in 1_u64..=8 {
            for case in DuckSwimCase::pair_for_seed(seed) {
                if !case.is_submerged() {
                    continue;
                }
                checked_submerged += 1;
                let mut no_dive = DuckSwimEpisode::new(case).unwrap();
                for tick in 0..SWIM_VISIT_TICKS {
                    let ctrl = scripted_swim_controls(&no_dive, tick, true, false);
                    no_dive.step(ctrl);
                    if no_dive.done() {
                        break;
                    }
                }
                assert!(
                    !no_dive.progress().underwater_reached,
                    "without Dive, underwater target must be unreachable on seed={seed}: {:?}",
                    no_dive.progress()
                );

                let mut no_jump = DuckSwimEpisode::new(case).unwrap();
                for tick in 0..SWIM_VISIT_TICKS {
                    let ctrl = scripted_swim_controls(&no_jump, tick, false, true);
                    no_jump.step(ctrl);
                    if no_jump.done() {
                        break;
                    }
                }
                assert!(
                    no_jump.progress().underwater_reached && !no_jump.progress().far_bank_landed,
                    "without Jump, duck dives but cannot climb far bank on seed={seed}: {:?}",
                    no_jump.progress()
                );
            }
        }
        assert!(checked_submerged >= 8);
    }

    #[test]
    fn water_observation_sees_pool_from_dry_bank_matches_post_step_immersion_and_tracks_dive_reserve()
     {
        let case = DuckSwimCase {
            seed: 42,
            entrance_right: false,
            width: 800,
            height: 480,
            kind: DuckSwimKind::Submerged,
        };
        let mut ep = DuckSwimEpisode::new(case).unwrap();
        let sensor = ep.shared_sensor().unwrap();
        let mut obs = CreatureObservation::default();

        // Tick 0 on dry bank: water_coverage ALREADY sees the pool while submerged_fraction == 0.
        ep.observation_into(&sensor, &mut obs).unwrap();
        assert_eq!(obs.self_goal[SELF_SUBMERGED_INDEX], 0.0);
        assert_eq!(obs.self_goal[SELF_DIVE_RESERVE_INDEX], 1.0);
        assert_eq!(obs.self_goal[SELF_DIVE_RECHARGING_INDEX], 0.0);
        assert_eq!(obs.geometry.water_cells.len(), 23 * 64);
        assert!(
            obs.geometry.water_cells.iter().any(|&v| v > 0.0),
            "duck on dry bank must see pool water_coverage before getting wet"
        );

        // Walk into the pool and verify live post-step submerged_fraction matches the hull
        // without 1-tick lag, then hold Dive long enough to drain dive_reserve_fraction.
        let mut saw_wet = false;
        let mut saw_drain = false;
        let mut saw_recharge_lock = false;
        for tick in 0..700 {
            let (_, _, _, sub, _) = ep.kinematics().unwrap();
            let ctrl = if sub < 0.2 {
                DuckControls {
                    move_milli: 1000,
                    jump: false,
                    run: false,
                    dive: false,
                }
            } else {
                DuckControls {
                    move_milli: 0,
                    jump: false,
                    run: false,
                    dive: true,
                }
            };
            ep.step(ctrl);
            ep.observation_into(&sensor, &mut obs).unwrap();
            let (_, _, _, live_sub, _) = ep.kinematics().unwrap();
            assert!(
                (obs.self_goal[SELF_SUBMERGED_INDEX] - live_sub).abs() < 1e-6,
                "tick {tick}: observation immersion must equal post-step hull immersion"
            );
            if live_sub >= 0.2 {
                saw_wet = true;
            }
            if obs.self_goal[SELF_DIVE_RESERVE_INDEX] < 0.9 {
                saw_drain = true;
            }
            if obs.self_goal[SELF_DIVE_RECHARGING_INDEX] == 1.0 {
                saw_recharge_lock = true;
                break;
            }
        }
        assert!(saw_wet && saw_drain && saw_recharge_lock);
    }

    #[test]
    fn fast_water_coverage_matches_reference_sample_pools_cell_for_cell_including_displacement() {
        let case = DuckSwimCase {
            seed: 7,
            entrance_right: false,
            width: 800,
            height: 480,
            kind: DuckSwimKind::Submerged,
        };
        let mut ep = DuckSwimEpisode::new(case).unwrap();
        // Add a real rotated displacement box inside the wet pool to verify Aquarium/debris parity!
        {
            let water = ep.state.swim_water.as_mut().unwrap();
            let wet_idx = water
                .pools()
                .iter()
                .position(|p| p.wet_bounds().is_some())
                .unwrap();
            let b = water.pools()[wet_idx].wet_bounds().unwrap();
            let center = Vec2::new((b[0] + b[1]) * 0.5, (b[2] + b[3]) * 0.5);
            water
                .set_displacer(
                    wet_idx,
                    Some(engine_water::displacement::DisplacementBox {
                        center,
                        half_extents: Vec2::new(2.0, 1.5),
                        angle: 0.35,
                    }),
                )
                .unwrap();
        }
        let sensor = ep.shared_sensor().unwrap();
        let pools = ep.state.duck_water_pools();
        let (origin, _, _, _, _) = ep.kinematics().unwrap();

        let mut fast = Vec::new();
        super::super::polar::sample_water_coverage_into(&sensor, origin, 0.0, pools, &mut fast);

        // Brute-force reference directly against `WaterWorld::sample_pools` over full sensor bounds.
        let mut reference = Vec::new();
        let huge = [[-1.0e5_f32, 1.0e5, -1.0e5, 1.0e5]];
        sensor.sample_point_coverage_into(
            origin,
            0.0,
            &huge,
            |pt| WaterWorld::sample_pools(pools, pt).is_some(),
            &mut reference,
        );
        assert_eq!(fast.len(), 23 * 64);
        assert_eq!(fast, reference);
    }

    #[test]
    fn composite_swim_episode_replays_deterministically() {
        let case = DuckSwimCase::pair_for_seed(19)[0];
        let run = || {
            let mut ep = DuckSwimEpisode::new(case).unwrap();
            let sensor = ep.shared_sensor().unwrap();
            let mut obs = CreatureObservation::default();
            let mut checksum = 0.0_f64;
            for tick in 0..300 {
                ep.observation_into(&sensor, &mut obs).unwrap();
                checksum += f64::from(obs.self_goal[SELF_SUBMERGED_INDEX])
                    + obs
                        .geometry
                        .water_cells
                        .iter()
                        .map(|&v| f64::from(v))
                        .sum::<f64>();
                let ctrl = scripted_swim_controls(&ep, tick, true, true);
                ep.step(ctrl);
            }
            (ep.progress(), checksum)
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn bank_exit_spawns_mirrored_in_water_and_scripted_completes_both_banks() {
        let mut completed = 0usize;
        let mut total = 0usize;
        let mut saw_positive_vx = false;
        let mut saw_negative_vx = false;
        let mut saw_deep = false;
        let mut saw_shallow = false;

        for seed in 1_u64..=16 {
            let left_case = DuckSwimCase {
                seed,
                entrance_right: false,
                width: 800,
                height: 480,
                kind: DuckSwimKind::BankExit,
            };
            let right_case = DuckSwimCase {
                entrance_right: true,
                ..left_case
            };
            let mut left = DuckSwimEpisode::new(left_case).unwrap();
            let mut right = DuckSwimEpisode::new(right_case).unwrap();

            let (lp, lv, lr, lsub, lground) = left.kinematics().unwrap();
            let (rp, rv, rr, rsub, rground) = right.kinematics().unwrap();
            assert!((lr - rr).abs() < 1e-6);
            assert!(!lground && !rground, "BankExit must start in water");
            assert!(
                f64::from(lsub) >= player_control::SWIM_MIN_IMMERSION
                    && f64::from(rsub) >= player_control::SWIM_MIN_IMMERSION,
                "BankExit must start immersed: left={lsub} right={rsub}"
            );
            assert!(
                (lp.x + rp.x).abs() < 1e-4 && (lp.y - rp.y).abs() < 1e-4,
                "BankExit spawn position must mirror across X: left={lp:?} right={rp:?}"
            );
            assert!(
                (lv.x + rv.x).abs() < 1e-4 && (lv.y - rv.y).abs() < 1e-4,
                "BankExit spawn velocity must mirror across X: left={lv:?} right={rv:?}"
            );
            if lv.x > 0.25 * lr {
                saw_positive_vx = true;
            }
            if lv.x < -0.25 * lr {
                saw_negative_vx = true;
            }
            if lsub >= 0.99 {
                saw_deep = true;
            }
            if lsub <= 0.85 {
                saw_shallow = true;
            }

            // Confirm tick-0 observation already sees water & immersion cleanly.
            let sensor = left.shared_sensor().unwrap();
            let obs = left.observation(&sensor).unwrap();
            assert!((obs.self_goal[SELF_SUBMERGED_INDEX] - lsub).abs() < 1e-6);

            for ep in [&mut left, &mut right] {
                total += 1;
                for tick in 0..ep.visit_ticks() {
                    let ctrl = scripted_swim_controls(ep, tick, true, true);
                    ep.step(ctrl);
                    if ep.done() {
                        break;
                    }
                }
                let p = ep.progress();
                assert_eq!(p.total_stages, 1);
                if p.completed {
                    assert!(p.far_bank_contact);
                    assert!(p.far_bank_landed);
                    assert_eq!(p.max_far_bank_streak, FAR_BANK_GROUNDED_TICKS);
                    completed += 1;
                }
            }

            // Control check: withholding Jump prevents climbing out onto the far bank.
            let mut no_jump = DuckSwimEpisode::new(left_case).unwrap();
            for tick in 0..no_jump.visit_ticks() {
                let ctrl = scripted_swim_controls(&no_jump, tick, false, true);
                no_jump.step(ctrl);
                if no_jump.done() {
                    break;
                }
            }
            assert!(
                !no_jump.progress().far_bank_landed,
                "without Jump, duck must not climb onto far bank on seed={seed}"
            );
        }
        assert!(
            saw_positive_vx && saw_negative_vx,
            "expected both approach directions"
        );
        assert!(saw_deep && saw_shallow, "expected varied starting depths");
        assert!(
            completed * 4 >= total * 3,
            "expected strong scripted BankExit completion: {completed}/{total}"
        );
    }

    #[test]
    fn bank_return_matches_near_bank_start_and_scripted_solves_paired_goal_contrast() {
        let mut return_completed = 0usize;
        let mut return_clean = 0usize;
        let mut both_routes_clean = 0usize;
        let mut starts = 0usize;
        let mut offsets_r = Vec::new();

        let mut seed = 1_u64;
        let mut layouts = 0usize;
        while layouts < 16 {
            if !DuckSwimCase::is_near_bank_start(seed) {
                seed += 1;
                continue;
            }
            layouts += 1;
            for entrance_right in [false, true] {
                let exit_case = DuckSwimCase {
                    seed,
                    entrance_right,
                    width: 800,
                    height: 480,
                    kind: DuckSwimKind::BankExit,
                };
                let return_case = DuckSwimCase {
                    kind: DuckSwimKind::BankReturn,
                    ..exit_case
                };
                let mut exit_ep = DuckSwimEpisode::new(exit_case).unwrap();
                let mut ret_ep = DuckSwimEpisode::new(return_case).unwrap();

                let (ep, ev, er, esub, eground) = exit_ep.kinematics().unwrap();
                let (rp, rv, rr, rsub, rground) = ret_ep.kinematics().unwrap();
                assert!(!eground && !rground);
                assert!((er - rr).abs() < 1e-6);
                assert!((ep.x - rp.x).abs() < 1e-5 && (ep.y - rp.y).abs() < 1e-5);
                assert!((ev.x - rv.x).abs() < 1e-5 && (ev.y - rv.y).abs() < 1e-5);
                assert!((esub - rsub).abs() < 1e-5);
                assert!((exit_ep.far_bank_height_r() - ret_ep.far_bank_height_r()).abs() < 1e-6);
                assert_eq!(
                    exit_ep.paired_return_waypoint(),
                    ret_ep.paired_return_waypoint()
                );
                let wp = ret_ep.paired_return_waypoint().unwrap();
                let offset = (rp.x - wp.x).abs() / rr;
                assert!(
                    (2.9..=6.1).contains(&offset),
                    "expected varied pool return offset 3..=6r, got {offset:.2}r on seed={seed}"
                );
                offsets_r.push(offset);

                // Initial goal must oppose the far bank on BankReturn and match it on BankExit.
                let exit_goal = exit_ep.navigation_goal().unwrap().position;
                let ret_goal = ret_ep.navigation_goal().unwrap().position;
                assert!(
                    (exit_goal.x - ep.x).signum() != (ret_goal.x - rp.x).signum(),
                    "paired goals must point opposite ways on seed={seed} right={entrance_right}"
                );

                // Run ordinary BankExit with scripted controller, checking incidental pool hits.
                let mut ordinary_touched_pool_before_dry = false;
                for tick in 0..exit_ep.visit_ticks() {
                    let ctrl = scripted_swim_controls(&exit_ep, tick, true, true);
                    exit_ep.step(ctrl);
                    if exit_ep.progress().first_dry_contact_tick.is_none()
                        && exit_ep.at_return_waypoint()
                    {
                        ordinary_touched_pool_before_dry = true;
                    }
                    if exit_ep.done() {
                        break;
                    }
                }
                let ep_prog = exit_ep.progress();
                let ordinary_clean = ep_prog.completed && !ordinary_touched_pool_before_dry;

                // Run paired BankReturn with the same scripted controller.
                for tick in 0..ret_ep.visit_ticks() {
                    let ctrl = scripted_swim_controls(&ret_ep, tick, true, true);
                    ret_ep.step(ctrl);
                    if ret_ep.done() {
                        break;
                    }
                }
                let ret_prog = ret_ep.progress();
                assert_eq!(ret_prog.total_stages, 2);
                starts += 1;
                if ret_prog.completed {
                    return_completed += 1;
                }
                let ret_before_dry = ret_prog
                    .surface_tick
                    .is_some_and(|st| ret_prog.first_dry_contact_tick.is_none_or(|dt| st < dt));
                let ret_clean = ret_prog.completed && ret_before_dry;
                if ret_clean {
                    return_clean += 1;
                }
                if ordinary_clean && ret_clean {
                    both_routes_clean += 1;
                }
            }
            seed += 1;
        }
        let min_off = offsets_r.iter().copied().fold(f32::INFINITY, f32::min);
        let max_off = offsets_r.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!(
            max_off - min_off > 1.5,
            "expected varied return waypoint offsets, got range {min_off:.2}..{max_off:.2}r"
        );
        assert!(
            return_completed * 4 >= starts * 3,
            "expected strong scripted BankReturn completion: {return_completed}/{starts}"
        );
        assert!(
            return_clean * 4 >= starts * 3,
            "expected scripted BankReturn to tag pool before dry contact: {return_clean}/{starts}"
        );
        assert!(
            both_routes_clean * 2 >= starts,
            "expected scripted reference to solve both routes cleanly on same start: {both_routes_clean}/{starts}"
        );
    }

    #[test]
    fn pair_for_seed_with_bank_exit_preserves_baseline_and_draws_all_kinds() {
        let mut counts = [0usize; 3];
        let mut split_counts = [0usize; 4];
        for seed in 1_u64..=200 {
            let base = DuckSwimCase::pair_for_seed(seed);
            let zero = DuckSwimCase::pair_for_seed_with_bank_exit(seed, 0.0);
            assert_eq!(base, zero);
            assert_ne!(base[0].kind, DuckSwimKind::BankExit);
            assert_ne!(base[0].kind, DuckSwimKind::BankReturn);

            let mixed = DuckSwimCase::pair_for_seed_with_bank_exit(seed, 0.30);
            assert_eq!(mixed[0].kind, mixed[1].kind);
            assert!(!mixed[0].entrance_right && mixed[1].entrance_right);
            match mixed[0].kind {
                DuckSwimKind::Submerged => counts[0] += 1,
                DuckSwimKind::Surface => counts[1] += 1,
                DuckSwimKind::BankExit => counts[2] += 1,
                DuckSwimKind::BankReturn | DuckSwimKind::PoolDive => {
                    panic!("0.0 return/pool_dive fraction must never draw BankReturn or PoolDive")
                }
            }

            let split = DuckSwimCase::pair_for_seed_with_bank_lessons(seed, 0.15, 0.15);
            assert_eq!(split[0].kind, split[1].kind);
            // Non-bank draws stay identical between (0.30, 0.0) and (0.15, 0.15).
            if matches!(
                mixed[0].kind,
                DuckSwimKind::Submerged | DuckSwimKind::Surface
            ) {
                assert_eq!(split[0].kind, mixed[0].kind);
            } else {
                assert!(matches!(
                    split[0].kind,
                    DuckSwimKind::BankExit | DuckSwimKind::BankReturn
                ));
            }
            match split[0].kind {
                DuckSwimKind::Submerged => split_counts[0] += 1,
                DuckSwimKind::Surface => split_counts[1] += 1,
                DuckSwimKind::BankExit => split_counts[2] += 1,
                DuckSwimKind::BankReturn => split_counts[3] += 1,
                DuckSwimKind::PoolDive => panic!("0.0 pool_dive fraction must never draw PoolDive"),
            }
        }
        assert!(counts[0] >= 70, "expected majority Submerged: {counts:?}");
        assert!(counts[1] >= 15, "expected Surface draws: {counts:?}");
        assert!(counts[2] >= 35, "expected ~30% BankExit draws: {counts:?}");
        assert_eq!(split_counts[0], counts[0]);
        assert_eq!(split_counts[1], counts[1]);
        assert_eq!(split_counts[2] + split_counts[3], counts[2]);
        assert!(
            split_counts[2] >= 15,
            "expected ~15% BankExit: {split_counts:?}"
        );
        assert!(
            split_counts[3] >= 15,
            "expected ~15% BankReturn: {split_counts:?}"
        );

        // PoolDive splits only the Submerged branch while keeping BankExit and Surface identical.
        let mut dive_counts = [0usize; 4];
        for seed in 1_u64..=400 {
            let ctrl = DuckSwimCase::pair_for_seed_with_lessons(seed, 0.30, 0.0, 0.0);
            let with_dive = DuckSwimCase::pair_for_seed_with_lessons(seed, 0.30, 0.0, 0.20);
            assert_eq!(with_dive[0].kind, with_dive[1].kind);
            if matches!(ctrl[0].kind, DuckSwimKind::BankExit | DuckSwimKind::Surface) {
                assert_eq!(with_dive[0].kind, ctrl[0].kind);
            } else {
                assert_eq!(ctrl[0].kind, DuckSwimKind::Submerged);
                assert!(matches!(
                    with_dive[0].kind,
                    DuckSwimKind::Submerged | DuckSwimKind::PoolDive
                ));
            }
            match with_dive[0].kind {
                DuckSwimKind::Submerged => dive_counts[0] += 1,
                DuckSwimKind::PoolDive => dive_counts[1] += 1,
                DuckSwimKind::Surface => dive_counts[2] += 1,
                DuckSwimKind::BankExit => dive_counts[3] += 1,
                DuckSwimKind::BankReturn => {
                    panic!("0.0 return fraction must never draw BankReturn")
                }
            }
        }
        assert!(
            dive_counts[0] >= 90,
            "expected ~32.5% Submerged: {dive_counts:?}"
        );
        assert!(
            dive_counts[1] >= 50,
            "expected ~20% PoolDive: {dive_counts:?}"
        );
        assert!(
            dive_counts[2] >= 45,
            "expected ~17.5% Surface: {dive_counts:?}"
        );
        assert!(
            dive_counts[3] >= 90,
            "expected ~30% BankExit: {dive_counts:?}"
        );
    }

    #[test]
    fn pool_dive_spawns_wet_above_target_requires_dive_and_completes_both_ways() {
        let mut both_way_completed = 0usize;
        let mut total_pairs = 0usize;
        let mut no_dive_max_leg_sum = 0u64;
        let mut no_dive_visits = 0u64;
        for seed in 1_u64..=12 {
            total_pairs += 1;
            let [left_case, right_case] = DuckSwimCase::pair_for_seed(seed).map(|c| DuckSwimCase {
                kind: DuckSwimKind::PoolDive,
                ..c
            });
            let left_ep = DuckSwimEpisode::new(left_case).unwrap();
            let right_ep = DuckSwimEpisode::new(right_case).unwrap();
            let (lpos, lvel, lr, lsub, lground) = left_ep.kinematics().unwrap();
            let (rpos, rvel, rr, rsub, rground) = right_ep.kinematics().unwrap();
            let lgoal = left_ep.navigation_goal().unwrap().position;
            let rgoal = right_ep.navigation_goal().unwrap().position;
            assert!(!lground && !rground);
            assert!(
                f64::from(lsub) >= player_control::SWIM_MIN_IMMERSION
                    && f64::from(rsub) >= player_control::SWIM_MIN_IMMERSION,
                "PoolDive must start strictly wet on seed={seed}: lsub={lsub} rsub={rsub}"
            );
            assert!((lpos.x + rpos.x).abs() < 1.0e-3);
            assert!((lpos.y - rpos.y).abs() < 1.0e-3);
            assert!((lvel.x + rvel.x).abs() < 1.0e-3);
            assert!((lvel.y - rvel.y).abs() < 1.0e-3);
            assert!(
                lpos.distance_to(lgoal) > lr * 1.5 && rpos.distance_to(rgoal) > rr * 1.5,
                "PoolDive start must remain well above underwater target on seed={seed}"
            );

            let mut pair_done = true;
            for case in [left_case, right_case] {
                let mut ep = DuckSwimEpisode::new(case).unwrap();
                for tick in 0..case.visit_ticks() {
                    let ctrl = scripted_swim_controls(&ep, tick, true, true);
                    ep.step(ctrl);
                    if ep.done() {
                        break;
                    }
                }
                let p = ep.progress();
                assert!(
                    p.underwater_reached && p.surface_reached,
                    "scripted must dive and resurface on PoolDive seed={seed} right={}: {p:?}",
                    case.entrance_right
                );
                pair_done &= p.completed;

                let mut no_dive = DuckSwimEpisode::new(case).unwrap();
                for tick in 0..case.visit_ticks() {
                    let ctrl = scripted_swim_controls(&no_dive, tick, true, false);
                    no_dive.step(ctrl);
                    if no_dive.done() {
                        break;
                    }
                }
                let np = no_dive.progress();
                assert!(
                    !np.underwater_reached,
                    "without Dive, PoolDive underwater target must be unreachable on seed={seed}: {np:?}"
                );
                no_dive_max_leg_sum += u64::from(np.leg_progress_milli);
                no_dive_visits += 1;

                let mut no_jump = DuckSwimEpisode::new(case).unwrap();
                for tick in 0..case.visit_ticks() {
                    let ctrl = scripted_swim_controls(&no_jump, tick, false, true);
                    no_jump.step(ctrl);
                    if no_jump.done() {
                        break;
                    }
                }
                let jp = no_jump.progress();
                assert!(
                    jp.underwater_reached && !jp.far_bank_landed,
                    "without Jump, PoolDive dives but cannot land on far bank on seed={seed}: {jp:?}"
                );
            }
            if pair_done {
                both_way_completed += 1;
            }
        }
        assert!(
            both_way_completed * 2 >= total_pairs,
            "expected strong two-way scripted PoolDive completions: {both_way_completed}/{total_pairs}"
        );
        let mean_no_dive_leg = no_dive_max_leg_sum as f64 / no_dive_visits as f64;
        assert!(
            mean_no_dive_leg < 450.0,
            "expected non-diving surface skimming to score far below dry-start Submerged ceiling: mean={mean_no_dive_leg:.1}"
        );
    }
}
