//! Closed-loop Joust Crow training episodes (`crow_controls_v1` + `crow_polar_v1`),
//! covering T0 (`Perches`), T1 (`Digits` + live minute rollover), and T2
//! (`Forage` with ground + midair/digit peck targets), plus a scripted reference
//! driver proving 100% solvability on every tier using the exact same controls.
use std::{sync::Arc, time::Duration};

use engine_common::{
    ClockCrowCoursePattern, ClockDuckOutcome, ClockEventProfile, ClockFont, ClockFontSettings,
    ClockLampMode, Fill, RenderColor, RenderFrame, RenderPoint, RenderPolygon, RenderPrimitive,
    Scenario, Stroke, brain_controls::CrowControls,
};
use engine_core::Vec2;
use engine_rapier::{
    navigation::NavigationGoal,
    world::polar::{
        PolarSensor,
        policy::{
            CreatureBody, CreatureContext, CreatureLandmark, CreatureObservation, ObjectKind,
        },
    },
};
use rand::{Rng, SeedableRng, rngs::StdRng};
use serde::{Deserialize, Serialize};

use super::{
    Perch,
    body::RADIUS_PITCH,
    joust::{JUMP_HEIGHT_PITCHES, MAX_FLAP_IMPULSE_PITCHES},
};
use crate::{
    ClockAction, ClockConfig, ClockCrowInput, ClockReading, ClockScenario, ClockState,
    arena::Owner, events::duck::episode::DuckProgress, layout::Layout,
};

/// Maximum duration of a single Clock Crow training visit (`26 s` at 60 Hz,
/// leaving comfortable room for multi-stop dive/forage/perch/exit visits).
pub const VISIT_TICKS: u64 = 26 * 60;
const TICK: Duration = Duration::from_nanos(16_666_667);

/// Consecutive grounded ticks required on a `Perch` goal (0.20 s) so high-speed
/// grazing does not credit a soft landing.
const SETTLE_TICKS: u16 = 12;
const PERCH_REACH_X_PITCHES: f32 = 1.35;
const PERCH_REACH_Y_PITCHES: f32 = 0.70;
const PECK_REACH_PITCHES: f32 = 2.15;
const EXIT_REACH_PITCHES: f32 = 2.40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrowCase {
    pub seed: u64,
    pub pattern: ClockCrowCoursePattern,
    pub entrance_right: bool,
    pub width: u16,
    pub height: u16,
}

impl CrowCase {
    pub fn seeded(seed: u64, pattern: ClockCrowCoursePattern, entrance_right: bool) -> Self {
        Self {
            seed,
            pattern,
            entrance_right,
            width: 800,
            height: 600,
        }
    }

    pub fn aspect_ratio(self) -> f32 {
        if self.height == 0 {
            4.0 / 3.0
        } else {
            f32::from(self.width) / f32::from(self.height)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrowDriver {
    External,
    Scripted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageKind {
    Perch,
    Peck,
    Exit,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StageGoal {
    pub kind: StageKind,
    /// Target foot position (for Perch/floor) or target center (for Midair Peck / Exit).
    pub target: Vec2,
    /// True if this target is a floor spot beneath the digits.
    pub on_floor: bool,
    /// True if this target is a midair hover-peck target.
    pub midair: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrowTickSample {
    pub position: Vec2,
    pub velocity: Vec2,
    pub goal: Vec2,
    pub radius: f32,
    pub grounded: bool,
    pub wings_open: bool,
    pub energy: f32,
    pub jumps: u32,
    pub flaps: u32,
    pub pecks: u32,
    pub bounces: u32,
}

pub struct CrowEpisode {
    case: CrowCase,
    driver: CrowDriver,
    state: ClockState,
    session_id: u64,
    layout: Layout,
    stages: Vec<StageGoal>,
    stage_index: usize,
    rollover_reading: Option<ClockReading>,
    rolled_over: bool,
    tick: u64,
    settle_ticks: u16,
    last_pecks: u32,
    stage_start_dist: f32,
    best_stage_progress_milli: u32,
    reached_current_zone: bool,
    landings: u32,
    pecks_landed: u32,
    cleared: u32,
    took_off: bool,
    prev_controls: CrowControls,
    outcome: Option<ClockDuckOutcome>,
    /// Internal scripted-driver memory for clean edge-triggered flapping/pecking.
    script_prev_flap: bool,
    script_prev_peck: bool,
}

impl CrowEpisode {
    pub fn new(case: CrowCase, driver: CrowDriver) -> Result<Self, &'static str> {
        let mut rng = StdRng::seed_from_u64(case.seed ^ 0x4352_4f57_4550_5331);
        let font = match case.pattern {
            ClockCrowCoursePattern::CrowPerches => ClockFont::Classic,
            ClockCrowCoursePattern::CrowDigits | ClockCrowCoursePattern::CrowForage => {
                ClockFont::ALL[rng.random_range(0..ClockFont::ALL.len())]
            }
        };
        let hour: u8 = rng.random_range(1..=12);
        let minute: u8 = rng.random_range(0..60);
        let reading = ClockReading::new(hour, minute, 0).expect("valid seeded reading");
        let rollover_reading = (case.pattern == ClockCrowCoursePattern::CrowDigits).then(|| {
            let next_min = (minute + 1 + rng.random_range(0..7)) % 60;
            let next_hour = if next_min <= minute {
                (hour % 12) + 1
            } else {
                hour
            };
            ClockReading::new(next_hour, next_min, 0).expect("valid rollover reading")
        });

        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: case.aspect_ratio(),
                event_profile: ClockEventProfile::Off,
                lamps: ClockLampMode::Steady,
                fonts: ClockFontSettings {
                    selected: font,
                    rotate: false,
                    ..Default::default()
                },
                ..Default::default()
            },
            case.seed ^ 0x4352_4f57_434c_4b31,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(reading),
                ClockAction::toggle_player_crow(1),
            ],
            Duration::ZERO,
        );
        let (session_id, _) = state
            .player_crow_session()
            .ok_or("failed to spawn training crow")?;
        let layout = Layout::new(state.aspect_ratio());
        let perches = collect_perches(&state, layout);
        if perches.len() < 2 {
            return Err("clock face has too few perches for crow course");
        }

        let side = if case.entrance_right { 1.0 } else { -1.0 };
        let spawn = pick_side_perch(&perches, side, &mut rng, None);
        {
            let world = state
                .arena
                .held_mut(Owner::Crow)
                .ok_or("crow arena unavailable")?;
            let crow = state.player_crow.as_mut().ok_or("crow missing")?;
            crow.place_at(world, spawn.feet, true, !case.entrance_right);
        }

        let stages = build_stages(case.pattern, layout, &perches, spawn, side, &mut rng);
        let start_center = crow_center(spawn.feet, layout);
        let stage_start_dist = (stages[0].target - start_center)
            .length()
            .max(layout.pitch * 2.0);

        Ok(Self {
            case,
            driver,
            state,
            session_id,
            layout,
            stages,
            stage_index: 0,
            rollover_reading,
            rolled_over: false,
            tick: 0,
            settle_ticks: 0,
            last_pecks: 0,
            stage_start_dist,
            best_stage_progress_milli: 0,
            reached_current_zone: false,
            landings: 0,
            pecks_landed: 0,
            cleared: 0,
            took_off: false,
            prev_controls: CrowControls::default(),
            outcome: None,
            script_prev_flap: false,
            script_prev_peck: false,
        })
    }

    pub fn case(&self) -> CrowCase {
        self.case
    }

    pub fn controls_active(&self) -> bool {
        self.outcome.is_none()
    }

    pub fn wings_open(&self) -> bool {
        self.state
            .player_crow
            .as_ref()
            .is_some_and(|crow| crow.wings_open())
    }

    pub fn shared_sensor(&self) -> Result<Arc<PolarSensor>, &'static str> {
        let diameter = 2.0 * self.layout.pitch * RADIUS_PITCH;
        PolarSensor::shared_for_body_length(diameter)
    }

    pub fn current_stage(&self) -> StageGoal {
        let idx = self.stage_index.min(self.stages.len() - 1);
        self.stages[idx]
    }

    pub fn observation_into(
        &self,
        sensor: &PolarSensor,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let crow = self.state.player_crow.as_ref().ok_or("no training crow")?;
        let world = self
            .state
            .arena
            .held(Owner::Crow)
            .ok_or("crow arena unavailable")?;
        let radius = self.layout.pitch * RADIUS_PITCH;
        let diameter = 2.0 * radius;
        let stage = self.current_stage();
        let goal_point = match stage.kind {
            StageKind::Perch => stage.target + Vec2::new(0.0, radius),
            StageKind::Peck | StageKind::Exit => stage.target,
        };
        let body = CreatureBody {
            id: crow.body().body_id(),
            body_length: diameter,
            width: diameter,
            height: diameter,
            top_speed: 6.5 * self.layout.pitch,
            jump_height: JUMP_HEIGHT_PITCHES * self.layout.pitch,
            gravity: Vec2::new(0.0, -crate::arena::gravity(self.layout)),
            health_fraction: 1.0,
            support: crow.support_contact(world),
            energy_fraction: crow.energy,
            can_run: false,
            can_dive: true,
        };
        let context = CreatureContext {
            goal: NavigationGoal::target(self.stage_index as u64, goal_point, Vec2::ZERO),
            remaining_seconds: VISIT_TICKS.saturating_sub(self.tick) as f32 / 60.0,
            previous_move: f32::from(self.prev_controls.move_x_milli) / 1000.0,
            previous_jump: self.prev_controls.flap,
            previous_run: false,
            previous_dive: self.prev_controls.peck,
        };
        let landmark = CreatureLandmark {
            kind: match stage.kind {
                StageKind::Exit => ObjectKind::ClockExit,
                StageKind::Perch | StageKind::Peck => ObjectKind::ClockEntrance,
            },
            position: goal_point,
            velocity: Vec2::ZERO,
            radius: radius * 1.6,
        };
        body.observe_with_landmarks_into(
            world,
            sensor,
            context,
            &[landmark],
            |_| ObjectKind::OtherSolid,
            out,
        )?;
        // Store previous controls in exact `crow_controls_v1` slot order:
        // [27] move_x, [28] flap_y, [29] flap, [30] peck.
        out.self_goal[27] = f32::from(self.prev_controls.move_x_milli) / 1000.0;
        out.self_goal[28] = f32::from(self.prev_controls.flap_y_milli) / 1000.0;
        out.self_goal[29] = if self.prev_controls.flap { 1.0 } else { 0.0 };
        out.self_goal[30] = if self.prev_controls.peck { 1.0 } else { 0.0 };
        // Populate `crow_polar_v1` extra readiness + goal-kind channels.
        out.crow_extras = [
            if crow.stroke_ready() { 1.0 } else { 0.0 },
            crow.stroke_progress(),
            if crow.wings_open() { 1.0 } else { 0.0 },
            if crow.peck_ready() { 1.0 } else { 0.0 },
            if stage.kind == StageKind::Perch {
                1.0
            } else {
                0.0
            },
            if stage.kind == StageKind::Peck {
                1.0
            } else {
                0.0
            },
            if stage.kind == StageKind::Exit {
                1.0
            } else {
                0.0
            },
        ];
        Ok(())
    }

    pub fn step(&mut self, external_controls: CrowControls) -> DuckProgress {
        if self.outcome.is_some() {
            return self.progress();
        }
        let controls = match self.driver {
            CrowDriver::External => external_controls,
            CrowDriver::Scripted => self.scripted_controls(),
        };
        self.prev_controls = controls;
        ClockScenario::step(
            &mut self.state,
            &[ClockAction::player_crow_input(ClockCrowInput {
                session_id: self.session_id,
                player: 1,
                move_x_milli: controls.move_x_milli,
                flap_y_milli: controls.flap_y_milli,
                flap: controls.flap,
                peck: controls.peck,
            })],
            TICK,
        );
        self.tick += 1;
        self.update_progress();
        if self.outcome.is_none() && self.tick >= VISIT_TICKS {
            self.outcome = Some(ClockDuckOutcome::TimedOut);
        }
        self.progress()
    }

    fn update_progress(&mut self) {
        let Some(crow) = self.state.player_crow.as_ref() else {
            return;
        };
        let feet = crow.position;
        let center = crow_center(feet, self.layout);
        let grounded = crow.grounded;
        let pecks = crow.pecks;
        let pecked_this_tick = pecks > self.last_pecks;
        self.last_pecks = pecks;

        if !self.took_off && !grounded {
            self.took_off = true;
            self.cleared += 1;
        }

        let stage = self.current_stage();
        let goal_center = match stage.kind {
            StageKind::Perch => stage.target + Vec2::new(0.0, self.layout.pitch * RADIUS_PITCH),
            StageKind::Peck | StageKind::Exit => stage.target,
        };
        let dist = (goal_center - center).length();
        let approach = (1.0 - dist / self.stage_start_dist).clamp(0.0, 1.0);
        let pitch = self.layout.pitch;

        match stage.kind {
            StageKind::Perch => {
                let on_target = grounded
                    && (feet.x - stage.target.x).abs() <= pitch * PERCH_REACH_X_PITCHES
                    && (feet.y - stage.target.y).abs() <= pitch * PERCH_REACH_Y_PITCHES;
                if on_target {
                    self.reached_current_zone = true;
                    // Anti-peck-spam rule: pecking while settling on a perch
                    // interrupts the settle timer.
                    if pecked_this_tick {
                        self.settle_ticks = 0;
                    } else {
                        self.settle_ticks = self.settle_ticks.saturating_add(1);
                    }
                } else {
                    self.settle_ticks = 0;
                }
                let dwell_frac = f32::from(self.settle_ticks) / f32::from(SETTLE_TICKS);
                let progress_milli =
                    ((approach * 0.75 + dwell_frac * 0.25) * 1000.0).round() as u32;
                self.best_stage_progress_milli =
                    self.best_stage_progress_milli.max(progress_milli.min(999));
                if self.settle_ticks >= SETTLE_TICKS {
                    self.landings += 1;
                    self.advance_stage(center);
                }
            }
            StageKind::Peck => {
                let in_reach = dist <= pitch * PECK_REACH_PITCHES;
                if in_reach {
                    self.reached_current_zone = true;
                }
                let reach_bonus = if in_reach { 0.15 } else { 0.0 };
                let progress_milli = ((approach * 0.80 + reach_bonus) * 1000.0).round() as u32;
                self.best_stage_progress_milli =
                    self.best_stage_progress_milli.max(progress_milli.min(999));
                if in_reach && pecked_this_tick {
                    self.landings += 1;
                    self.pecks_landed += 1;
                    self.advance_stage(center);
                }
            }
            StageKind::Exit => {
                let in_exit = dist <= pitch * EXIT_REACH_PITCHES;
                if in_exit {
                    self.reached_current_zone = true;
                }
                let progress_milli = (approach * 999.0).round() as u32;
                self.best_stage_progress_milli =
                    self.best_stage_progress_milli.max(progress_milli.min(999));
                if in_exit {
                    self.advance_stage(center);
                }
            }
        }
    }

    fn advance_stage(&mut self, crow_center: Vec2) {
        self.stage_index += 1;
        self.cleared += 1;
        self.settle_ticks = 0;
        self.best_stage_progress_milli = 0;
        self.reached_current_zone = false;

        // T1 (`CrowDigits`): trigger a live Clock reading rollover after Stage 0
        // completes, rebuilding solid digits and refreshing Stage 1's perch to
        // a valid lit top cell on the new face.
        if !self.rolled_over
            && self.stage_index == 1
            && let Some(next_reading) = self.rollover_reading
        {
            self.rolled_over = true;
            ClockScenario::step(
                &mut self.state,
                &[ClockAction::set_reading(next_reading)],
                Duration::ZERO,
            );
            let perches = collect_perches(&self.state, self.layout);
            if !perches.is_empty() && self.stage_index < self.stages.len() {
                let side = if self.case.entrance_right { 1.0 } else { -1.0 };
                let mut rng = StdRng::seed_from_u64(self.case.seed ^ 0x524f_4c4c_4f56_4552);
                let refreshed = pick_side_perch(&perches, side, &mut rng, None);
                self.stages[self.stage_index].target = refreshed.feet;
            }
        }

        if self.stage_index >= self.stages.len() {
            self.outcome = Some(ClockDuckOutcome::Exited);
            self.best_stage_progress_milli = 1000;
        } else {
            let next_stage = self.current_stage();
            let goal_center = match next_stage.kind {
                StageKind::Perch => {
                    next_stage.target + Vec2::new(0.0, self.layout.pitch * RADIUS_PITCH)
                }
                StageKind::Peck | StageKind::Exit => next_stage.target,
            };
            self.stage_start_dist = (goal_center - crow_center)
                .length()
                .max(self.layout.pitch * 2.0);
        }
    }

    pub fn progress(&self) -> DuckProgress {
        DuckProgress {
            tick: self.tick,
            crossings: self.stage_index as u32,
            crossing_milli: self.best_stage_progress_milli,
            cleared: self.cleared,
            crossing_cleared: self.stage_index as u32,
            gap_reached: self.reached_current_zone,
            landings: self.landings,
            outcome: self.outcome,
            portal_course: true,
        }
    }

    pub fn tick_sample(&self) -> Option<CrowTickSample> {
        let crow = self.state.player_crow.as_ref()?;
        let radius = self.layout.pitch * RADIUS_PITCH;
        let stage = self.current_stage();
        let goal = match stage.kind {
            StageKind::Perch => stage.target + Vec2::new(0.0, radius),
            StageKind::Peck | StageKind::Exit => stage.target,
        };
        Some(CrowTickSample {
            position: crow.position + Vec2::new(0.0, radius),
            velocity: crow.velocity,
            goal,
            radius,
            grounded: crow.grounded,
            wings_open: crow.wings_open(),
            energy: crow.energy,
            jumps: crow.jumps,
            flaps: crow.flaps,
            pecks: crow.pecks,
            bounces: crow.bounces,
        })
    }

    /// Renders the live Clock room with crisp visual beacons for active and
    /// upcoming Crow training goals (perch pad, gold forage diamond, emerald exit).
    pub fn render_frame(&self) -> RenderFrame {
        let mut frame = ClockScenario::render_frame(&self.state);
        let pitch = self.layout.pitch;
        for (idx, stage) in self.stages.iter().enumerate() {
            if idx < self.stage_index {
                continue;
            }
            let active = idx == self.stage_index;
            let alpha = if active { 0.92 } else { 0.30 };
            let (color, radius) = match stage.kind {
                StageKind::Perch => (
                    RenderColor::rgba(0.28, 0.88, 0.96, alpha),
                    if active { pitch * 0.72 } else { pitch * 0.40 },
                ),
                StageKind::Peck => (
                    RenderColor::rgba(0.98, 0.78, 0.22, alpha),
                    if active { pitch * 0.62 } else { pitch * 0.36 },
                ),
                StageKind::Exit => (
                    RenderColor::rgba(0.28, 0.94, 0.56, alpha),
                    if active { pitch * 0.95 } else { pitch * 0.45 },
                ),
            };
            match stage.kind {
                StageKind::Perch => {
                    // Landing bracket sitting flush on top of the target perch.
                    let y = stage.target.y + pitch * 0.08;
                    let half_w = radius;
                    let h = pitch * 0.22;
                    frame.push_primitive(
                        95,
                        RenderPrimitive::Polygon(RenderPolygon {
                            points: vec![
                                RenderPoint::new(stage.target.x - half_w, y),
                                RenderPoint::new(stage.target.x + half_w, y),
                                RenderPoint::new(stage.target.x + half_w, y + h),
                                RenderPoint::new(stage.target.x - half_w, y + h),
                            ],
                            fill: Some(Fill::new(color)),
                            stroke: None,
                        }),
                    );
                }
                StageKind::Peck => {
                    // Gold diamond forage target.
                    let c = stage.target;
                    frame.push_primitive(
                        95,
                        RenderPrimitive::Polygon(RenderPolygon {
                            points: vec![
                                RenderPoint::new(c.x, c.y + radius),
                                RenderPoint::new(c.x + radius, c.y),
                                RenderPoint::new(c.x, c.y - radius),
                                RenderPoint::new(c.x - radius, c.y),
                            ],
                            fill: Some(Fill::new(color)),
                            stroke: Some(Stroke::new(
                                RenderColor::rgba(1.0, 0.95, 0.70, alpha),
                                pitch * 0.08,
                            )),
                        }),
                    );
                }
                StageKind::Exit => {
                    // Emerald octagonal exit beacon ring.
                    let c = stage.target;
                    let points = (0..8)
                        .map(|i| {
                            let angle = std::f32::consts::TAU * (i as f32 / 8.0);
                            RenderPoint::new(
                                c.x + libm::cosf(angle) * radius,
                                c.y + libm::sinf(angle) * radius,
                            )
                        })
                        .collect();
                    frame.push_primitive(
                        95,
                        RenderPrimitive::Polygon(RenderPolygon {
                            points,
                            fill: Some(Fill::new(RenderColor::rgba(
                                color.r,
                                color.g,
                                color.b,
                                alpha * 0.25,
                            ))),
                            stroke: Some(Stroke::new(color, pitch * 0.14)),
                        }),
                    );
                }
            }
        }
        frame
    }

    /// Reference Joust Crow controller using ONLY ordinary `crow_controls_v1`
    /// actions (continuous `move_x`, biased `flap_y`, edge-triggered `flap`
    /// and `peck`). Proves 100% physical solvability across all T0/T1/T2 seeds.
    fn scripted_controls(&mut self) -> CrowControls {
        let Some(crow) = self.state.player_crow.as_ref() else {
            return CrowControls::default();
        };
        let pitch = self.layout.pitch;
        let radius = pitch * RADIUS_PITCH;
        let feet = crow.position;
        let center = feet + Vec2::new(0.0, radius);
        let vel = crow.velocity;
        let grounded = crow.grounded;
        let energy = crow.energy;
        let stroke_ready = crow.stroke_ready();
        let peck_ready = crow.peck_ready();
        let stage = self.current_stage();
        let solid_cells = crow.solid_cells();

        let goal_center = match stage.kind {
            StageKind::Perch => stage.target + Vec2::new(0.0, radius),
            StageKind::Peck | StageKind::Exit => stage.target,
        };
        let dist = (goal_center - center).length();

        // Check if already settling cleanly on a Perch goal.
        if stage.kind == StageKind::Perch
            && grounded
            && (feet.x - stage.target.x).abs() <= pitch * PERCH_REACH_X_PITCHES
            && (feet.y - stage.target.y).abs() <= pitch * PERCH_REACH_Y_PITCHES
        {
            self.script_prev_flap = false;
            self.script_prev_peck = false;
            return CrowControls {
                move_x_milli: ((stage.target.x - feet.x) * 180.0 - vel.x * 120.0)
                    .clamp(-500.0, 500.0) as i16,
                flap_y_milli: 0,
                flap: false,
                peck: false,
            };
        }

        // Compute an obstacle-clear intermediate waypoint around the digit face
        // when solid digit cells block the straight path.
        let top_lane_y = (self.layout.face_origin.y + 9.0 * pitch + 2.4 * pitch)
            .min(self.layout.canopy_y - 2.6 * radius);
        let under_lane_y = self.layout.floor_y + 2.2 * pitch;
        let left_lane_x = self.layout.bounds_min.x + self.layout.frame_width + 2.2 * radius;
        let right_lane_x = self.layout.bounds_max.x - self.layout.frame_width - 2.2 * radius;
        let digit_top_y = self.layout.face_origin.y + 9.0 * pitch;
        let digit_bot_y = self.layout.face_origin.y;

        // Aim clearance check slightly above perch/floor tops so the target
        // surface itself never registers as an obstacle blocking landing.
        let ray_end = match stage.kind {
            StageKind::Perch => goal_center + Vec2::new(0.0, radius * 0.55),
            StageKind::Peck if stage.on_floor => goal_center + Vec2::new(0.0, radius * 0.45),
            StageKind::Peck | StageKind::Exit => goal_center,
        };
        let blocked_straight = path_hits_any_cell(center, ray_end, radius * 1.02, solid_cells);
        // Check if a solid digit overhang sits directly above the crow while
        // inside the digit face band so we sidestep out of digit alcoves.
        let ceiling_blocked = center.y >= digit_bot_y - radius
            && solid_cells.iter().any(|(min, max)| {
                max.x > center.x - radius * 1.15
                    && min.x < center.x + radius * 1.15
                    && min.y >= center.y - radius * 0.2
                    && min.y <= center.y + pitch * 4.5
            });
        let escape_x = if ceiling_blocked {
            let side_blocked = |dx: f32| {
                path_hits_any_cell(
                    center,
                    Vec2::new(center.x + dx, center.y),
                    radius * 0.95,
                    solid_cells,
                )
            };
            let left_clear = solid_cells
                .iter()
                .filter(|(min, max)| {
                    min.y <= center.y + pitch * 4.5
                        && max.y >= center.y - pitch * 1.0
                        && min.x <= center.x + pitch * 2.0
                        && max.x >= center.x - pitch * 6.0
                })
                .map(|(min, _)| min.x)
                .fold(center.x, f32::min)
                - radius * 1.8;
            let right_clear = solid_cells
                .iter()
                .filter(|(min, max)| {
                    min.y <= center.y + pitch * 4.5
                        && max.y >= center.y - pitch * 1.0
                        && max.x >= center.x - pitch * 2.0
                        && min.x <= center.x + pitch * 6.0
                })
                .map(|(_, max)| max.x)
                .fold(center.x, f32::max)
                + radius * 1.8;
            let left_hit = side_blocked(-pitch * 1.1);
            let right_hit = side_blocked(pitch * 1.1);
            if left_hit && !right_hit {
                right_clear.min(right_lane_x)
            } else if right_hit && !left_hit {
                left_clear.max(left_lane_x)
            } else if (center.x - left_clear).abs() <= (right_clear - center.x).abs() {
                left_clear.max(left_lane_x)
            } else {
                right_clear.min(right_lane_x)
            }
        } else {
            center.x
        };
        // The colon gap between hours (x <= -8 m) and minutes (x >= +8 m) is a
        // 16 m wide vertical corridor across all four Clock fonts.
        let chute_x = 0.0_f32;
        let in_chute = (center.x - chute_x).abs() <= pitch * 1.4;
        let waypoint = if ceiling_blocked && blocked_straight {
            Vec2::new(escape_x, center.y)
        } else if stage.on_floor && center.y > digit_bot_y - radius {
            // Dropping from above/within digits to a floor target: always route
            // over the top into the 16 m central colon chute, drop cleanly
            // through it, then slide beneath the digits to the floor target.
            if in_chute {
                Vec2::new(chute_x, under_lane_y)
            } else if center.y < digit_top_y + pitch * 0.5 {
                Vec2::new(center.x, top_lane_y)
            } else {
                Vec2::new(chute_x, top_lane_y)
            }
        } else if !stage.on_floor && center.y < digit_bot_y - radius && goal_center.y > digit_bot_y
        {
            // Climbing from below the digit face to a perch/forage/exit above
            // the face: route cleanly into the 16 m central colon chute first.
            if in_chute {
                Vec2::new(chute_x, top_lane_y)
            } else {
                Vec2::new(chute_x, under_lane_y)
            }
        } else if !stage.on_floor
            && in_chute
            && center.y < digit_top_y + pitch * 1.2
            && goal_center.y > digit_bot_y
        {
            // Finish ascending cleanly out of the colon chute before turning sideways.
            Vec2::new(chute_x, top_lane_y)
        } else if !blocked_straight {
            // Approach perches slightly from above so landing is soft & centered.
            if stage.kind == StageKind::Perch && (center.x - goal_center.x).abs() > pitch * 1.1 {
                Vec2::new(goal_center.x, goal_center.y + pitch * 1.6)
            } else {
                goal_center
            }
        } else {
            // Crossing across the digit face: cruise cleanly over the top lane.
            if center.y < top_lane_y - pitch * 1.2 && (center.x - goal_center.x).abs() > pitch * 2.5
            {
                Vec2::new(
                    center.x + (goal_center.x - center.x).clamp(-pitch * 3.0, pitch * 3.0),
                    top_lane_y,
                )
            } else {
                Vec2::new(goal_center.x, top_lane_y)
            }
        };

        let dx = waypoint.x - center.x;
        let dy = waypoint.y - center.y;

        // Horizontal PD steering (continuous analog [-1000, 1000]).
        let near_perch =
            stage.kind == StageKind::Perch && (goal_center.x - center.x).abs() < pitch * 3.0;
        let desired_vx = if near_perch {
            (dx * 2.6).clamp(-pitch * 3.2, pitch * 3.2)
        } else {
            (dx * 3.2).clamp(-pitch * 6.2, pitch * 6.2)
        };
        let move_x = ((desired_vx - vel.x) / (pitch * 2.0)).clamp(-1.0, 1.0);

        // Deliberate peck when in reach of a Peck stage.
        let mut peck = false;
        if stage.kind == StageKind::Peck
            && dist <= pitch * (PECK_REACH_PITCHES * 0.85)
            && peck_ready
            && !self.script_prev_peck
        {
            peck = true;
        }

        // Jump-to-flap + biased vertical flap control.
        let mut flap = false;
        let mut flap_y = 0.0_f32;
        if grounded {
            // Needs to leave this perch/floor to reach the target.
            let need_takeoff = dy > pitch * 0.4 || dx.abs() > pitch * 1.4;
            if need_takeoff && !self.script_prev_flap {
                flap = true;
            }
        } else if stroke_ready && !self.script_prev_flap {
            let max_up = MAX_FLAP_IMPULSE_PITCHES * pitch;
            let settling_onto_perch = stage.kind == StageKind::Perch
                && (goal_center.x - center.x).abs() < pitch * 0.9
                && vel.x.abs() < pitch * 1.5
                && center.y >= goal_center.y - pitch * 0.2
                && center.y <= goal_center.y + pitch * 2.5;
            if settling_onto_perch {
                // Coast gently onto the perch; only brake if dropping fast.
                if vel.y < -pitch * 3.2 && energy >= 0.11 {
                    flap_y = 0.0;
                    flap = true;
                }
            } else if energy >= 0.11 {
                let desired_vy = if stage.kind == StageKind::Perch
                    && (goal_center.x - center.x).abs() < pitch * 1.4
                    && dy < 0.0
                {
                    (dy * 1.4).clamp(-pitch * 2.6, -pitch * 0.8)
                } else {
                    (dy * 2.6).clamp(-pitch * 5.8, pitch * 5.4)
                };

                if vel.y < desired_vy - pitch * 0.35 {
                    let deficit = desired_vy - vel.y;
                    // Prefer sustainable neutral flaps (`flap_y = 0`) unless we
                    // need a real burst climb AND have comfortable energy reserve.
                    if deficit > max_up * 0.60 && energy >= 0.38 {
                        flap_y = 1.0;
                    } else if deficit > max_up * 0.42 && energy >= 0.30 {
                        flap_y = 0.50;
                    } else {
                        flap_y = 0.0;
                    }
                    flap = true;
                } else if dy < -pitch * 2.5
                    && vel.y > desired_vy + pitch * 1.8
                    && energy >= 0.45
                    && !near_perch
                    && (in_chute || center.y < digit_bot_y)
                {
                    // Active downward stoop dive-flap in clear vertical space.
                    flap_y = -0.90;
                    flap = true;
                }
            }
        }

        self.script_prev_flap = flap;
        self.script_prev_peck = peck;
        CrowControls {
            move_x_milli: (move_x * 1000.0).round() as i16,
            flap_y_milli: (flap_y * 1000.0).round() as i16,
            flap,
            peck,
        }
    }
}

fn crow_center(feet: Vec2, layout: Layout) -> Vec2 {
    feet + Vec2::new(0.0, layout.pitch * RADIUS_PITCH)
}

fn collect_perches(state: &ClockState, layout: Layout) -> Vec<Perch> {
    super::perches(layout, &state.segments, None)
        .into_iter()
        .flatten()
        .collect()
}

fn pick_side_perch(perches: &[Perch], side: f32, rng: &mut StdRng, avoid_x: Option<f32>) -> Perch {
    let min_gap = 6.0 * crate::layout::PITCH;
    let preferred: Vec<Perch> = perches
        .iter()
        .copied()
        .filter(|p| {
            p.feet.x * side >= crate::layout::PITCH * 1.5
                && avoid_x.is_none_or(|x| (p.feet.x - x).abs() >= min_gap)
        })
        .collect();
    if !preferred.is_empty() {
        return preferred[rng.random_range(0..preferred.len())];
    }
    let fallback: Vec<Perch> = perches
        .iter()
        .copied()
        .filter(|p| avoid_x.is_none_or(|x| (p.feet.x - x).abs() >= min_gap * 0.5))
        .collect();
    if !fallback.is_empty() {
        return fallback[rng.random_range(0..fallback.len())];
    }
    perches[rng.random_range(0..perches.len())]
}

fn build_stages(
    pattern: ClockCrowCoursePattern,
    layout: Layout,
    perches: &[Perch],
    spawn: Perch,
    side: f32,
    rng: &mut StdRng,
) -> Vec<StageGoal> {
    let pitch = layout.pitch;
    let radius = pitch * RADIUS_PITCH;
    let exit_x = -side * (layout.bounds_max.x - layout.frame_width - pitch * 2.6);
    let exit_y =
        (layout.face_origin.y + 9.0 * pitch + pitch * 2.6).min(layout.canopy_y - radius * 3.0);
    let exit = StageGoal {
        kind: StageKind::Exit,
        target: Vec2::new(exit_x, exit_y),
        on_floor: false,
        midair: true,
    };

    match pattern {
        ClockCrowCoursePattern::CrowPerches => {
            let p1 = pick_side_perch(perches, -side, rng, Some(spawn.feet.x));
            let p2 = pick_side_perch(perches, side, rng, Some(p1.feet.x));
            vec![
                StageGoal {
                    kind: StageKind::Perch,
                    target: p1.feet,
                    on_floor: false,
                    midair: false,
                },
                StageGoal {
                    kind: StageKind::Perch,
                    target: p2.feet,
                    on_floor: false,
                    midair: false,
                },
                exit,
            ]
        }
        ClockCrowCoursePattern::CrowDigits => {
            // Stage 0: floor perch beneath the opposite side of the digit face.
            let floor_x = -side * pitch * rng.random_range(3.0..11.0);
            let high_perch = pick_side_perch(perches, side, rng, Some(floor_x));
            vec![
                StageGoal {
                    kind: StageKind::Perch,
                    target: Vec2::new(floor_x, layout.floor_y),
                    on_floor: true,
                    midair: false,
                },
                StageGoal {
                    kind: StageKind::Perch,
                    target: high_perch.feet,
                    on_floor: false,
                    midair: false,
                },
                exit,
            ]
        }
        ClockCrowCoursePattern::CrowForage => {
            // Stage 0: ground forage peck on the opposite side of the floor.
            let ground_x = -side * pitch * rng.random_range(4.0..12.0);
            let ground_peck = StageGoal {
                kind: StageKind::Peck,
                target: Vec2::new(ground_x, layout.floor_y + radius * 1.1),
                on_floor: true,
                midair: false,
            };
            // Stage 1: 50% midair hover-peck above a digit gap, 50% digit-top peck.
            let second_peck = if rng.random_bool(0.5) {
                let mid_x = side * pitch * rng.random_range(1.5..8.5);
                let mid_y = (layout.face_origin.y + 9.0 * pitch + pitch * 2.2)
                    .min(layout.canopy_y - radius * 3.5);
                StageGoal {
                    kind: StageKind::Peck,
                    target: Vec2::new(mid_x, mid_y),
                    on_floor: false,
                    midair: true,
                }
            } else {
                let target_perch = pick_side_perch(perches, side, rng, Some(ground_x));
                StageGoal {
                    kind: StageKind::Peck,
                    target: target_perch.feet + Vec2::new(0.0, radius * 1.1),
                    on_floor: false,
                    midair: false,
                }
            };
            let settle_perch = pick_side_perch(perches, -side, rng, Some(second_peck.target.x));
            vec![
                ground_peck,
                second_peck,
                StageGoal {
                    kind: StageKind::Perch,
                    target: settle_perch.feet,
                    on_floor: false,
                    midair: false,
                },
                exit,
            ]
        }
    }
}

fn path_hits_any_cell(a: Vec2, b: Vec2, pad: f32, cells: &[(Vec2, Vec2)]) -> bool {
    cells
        .iter()
        .any(|(min, max)| segment_hits_aabb(a, b, *min - Vec2::splat(pad), *max + Vec2::splat(pad)))
}

fn segment_hits_aabb(a: Vec2, b: Vec2, min: Vec2, max: Vec2) -> bool {
    let d = b - a;
    let mut t_min = 0.0_f32;
    let mut t_max = 1.0_f32;
    for (start, delta, lo, hi) in [(a.x, d.x, min.x, max.x), (a.y, d.y, min.y, max.y)] {
        if delta.abs() < 1e-6 {
            if start < lo || start > hi {
                return false;
            }
        } else {
            let inv = 1.0 / delta;
            let mut t0 = (lo - start) * inv;
            let mut t1 = (hi - start) * inv;
            if t0 > t1 {
                std::mem::swap(&mut t0, &mut t1);
            }
            t_min = t_min.max(t0);
            t_max = t_max.min(t1);
            if t_min > t_max {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripted_joust_crow_solves_all_three_tiers_in_both_mirrored_directions() {
        for pattern in ClockCrowCoursePattern::CURRICULUM {
            let mut solved = 0usize;
            let mut total = 0usize;
            let mut failures = Vec::new();
            for seed in 1..=24 {
                for entrance_right in [false, true] {
                    total += 1;
                    let case = CrowCase::seeded(seed, pattern, entrance_right);
                    let mut ep = CrowEpisode::new(case, CrowDriver::Scripted).unwrap();
                    let progress = loop {
                        let p = ep.step(CrowControls::default());
                        if p.outcome.is_some() {
                            break p;
                        }
                    };
                    if progress.outcome == Some(ClockDuckOutcome::Exited) {
                        solved += 1;
                    } else {
                        failures.push((
                            seed,
                            entrance_right,
                            progress.crossings,
                            progress.crossing_milli,
                            ep.tick_sample(),
                        ));
                    }
                }
            }
            assert_eq!(
                solved,
                total,
                "{pattern:?}: scripted Joust crow solved {solved}/{total}; first failures: {:?}",
                &failures[..failures.len().min(4)]
            );
        }
    }

    #[test]
    fn crow_polar_observation_populates_extra_channels_and_renders() {
        let case = CrowCase::seeded(11, ClockCrowCoursePattern::CrowForage, false);
        let mut ep = CrowEpisode::new(case, CrowDriver::External).unwrap();
        let sensor = ep.shared_sensor().unwrap();
        let mut obs = CreatureObservation::default();
        ep.observation_into(&sensor, &mut obs).unwrap();
        assert_eq!(obs.crow_extras[0], 1.0, "stroke ready at start");
        assert_eq!(obs.crow_extras[2], 0.0, "wings folded while perched");
        assert_eq!(obs.crow_extras[3], 1.0, "peck ready at start");
        assert_eq!(obs.crow_extras[5], 1.0, "forage stage 0 is a peck goal");
        assert_eq!(obs.crow_extras[4], 0.0);
        assert_eq!(obs.crow_extras[6], 0.0);
        let frame = ep.render_frame();
        assert!(frame.layers.iter().any(|l| !l.primitives.is_empty()));
        // Step with a grounded jump and verify previous control slots match crow_controls_v1.
        ep.step(CrowControls {
            move_x_milli: 500,
            flap_y_milli: -750,
            flap: true,
            peck: false,
        });
        ep.observation_into(&sensor, &mut obs).unwrap();
        assert!((obs.self_goal[27] - 0.5).abs() < 1e-4);
        assert!((obs.self_goal[28] + 0.75).abs() < 1e-4);
        assert_eq!(obs.self_goal[29], 1.0);
        assert_eq!(obs.self_goal[30], 0.0);
    }
}
