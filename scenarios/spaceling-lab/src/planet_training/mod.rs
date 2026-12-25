//! Curved rotating-planet backend for the unified Spaceling trainer
//! (`spaceling_controls_v1` + `spaceling_polar_v1`), using
//! `engine_rapier::rover::PlanetAssembly`, `engine_gravity::GravitySolver`,
//! canonical `0.9 m` `SpacelingAssembly`, balanced Dwell stops, and T4 dynamic
//! radial-gravity cargo hauling.

use std::sync::Arc;

use engine_common::{ClockDuckOutcome, RenderFrame, brain_controls::SpacelingControls};
use engine_core::Vec2;
use engine_gravity::{
    GravityBackend, GravityConfig, GravityId, GravityParticipant, GravitySolver,
    GravitySourcePolicy, GravitySourceShape,
};
use engine_rapier::{
    SURFACE_GRAVITY,
    navigation::{ArrivalCriteria, NavigationGoal},
    rover::PlanetAssembly,
    spaceling::{
        SpacelingAssembly, SpacelingBalance, SpacelingControl, SpacelingSpec,
        grip::{GripLoss, GripMotion, HandObservation},
        turn_with_walk,
    },
    world::{
        BodyId, BodyKind, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec, PhysicsId,
        PhysicsWorld, PhysicsWorldConfig,
        polar::{
            PolarSensor,
            policy::{
                CreatureBody, CreatureContext, CreatureLandmark, CreatureObservation, ObjectKind,
            },
        },
    },
};

use crate::training::{
    CARGO_ENTITY_ID, FIXED_HZ, SpacelingCase, SpacelingDriver, SpacelingProgress,
    SpacelingTickSample, VISIT_TICKS,
};

pub mod courses;
mod render;

use courses::PlanetCourse;

const DT: f32 = 1.0 / FIXED_HZ as f32;
const PLANET_ID: PhysicsId = PhysicsId::new(1);
const SPACELING_ID: PhysicsId = PhysicsId::new(2);
const GOAL_CAPTURE_RADIUS: f32 = 1.45;
const CARGO_DROP_RADIUS: f32 = 1.65;
const ESCAPE_ALTITUDE: f32 = 22.0;
const DWELL_MAX_SPEED: f32 = 1.45;

pub(crate) struct PlanetEpisode {
    pub(crate) course: PlanetCourse,
    pub(super) spec: SpacelingSpec,
    driver: SpacelingDriver,
    pub(super) physics: PhysicsWorld,
    planet: PlanetAssembly,
    pub(super) planet_angle: f32,
    gravity_solver: GravitySolver,
    gravity: Vec2,
    pub(super) spaceling: SpacelingAssembly,
    pub(super) cargo_body: Option<BodyId>,
    pub(super) progress: SpacelingProgress,
    pub(super) controls: SpacelingControls,
    prev_grip: bool,
    pub(super) facing: f32,
    pub(super) gait_phase: f32,
    was_grounded: bool,
    furthest_bump: usize,
    pub(super) dwell_ticks: u32,
    shoves_fired: Vec<bool>,
    pub(super) last_shove: Option<(u64, Vec2, f32)>,
    script_jump_cooldown: u8,
    script_grip_cooldown: u8,
    script_jetpack_ticks: u8,
    script_recharging: bool,
    cargo_initial_arc: f32,
    crate_drop_initial_arc: f32,
}

impl PlanetEpisode {
    pub fn new(case: SpacelingCase, driver: SpacelingDriver) -> Result<Self, &'static str> {
        if case.width == 0 || case.height == 0 {
            return Err("invalid spaceling case dimensions");
        }
        let course = PlanetCourse::generate(case.seed, case.pattern, case.entrance_right);
        let spec = SpacelingSpec::default();
        let mut physics = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            ..Default::default()
        });

        let planet = PlanetAssembly::insert(&mut physics, PLANET_ID, course.planet, &course.bumps)
            .ok_or("failed to insert training planet")?;

        let spawn_pos =
            course.world_surface_point(0.0, course.start_angle, spec.half_height() + 0.08);
        let mut spaceling =
            SpacelingAssembly::insert(&mut physics, SPACELING_ID, spawn_pos, 0.0, spec)
                .ok_or("failed to insert planet spaceling")?;
        if course.jetpack {
            spaceling.equip_jetpack(1.0);
        }
        let r_vec = spawn_pos - course.planet.center;
        let surface_vel = Vec2::new(-r_vec.y, r_vec.x) * course.omega;
        let _ = physics.set_velocity(spaceling.body(), surface_vel, course.omega, true);

        let cargo_body = if let Some(c) = course.cargo {
            let pos = course.world_surface_point(0.0, c.spawn_angle, c.half_size + 0.04);
            let rot = c.spawn_angle - std::f32::consts::FRAC_PI_2;
            let body = BodyId::new(CARGO_ENTITY_ID, BodyRole::PRIMARY);
            let mut col = ColliderSpec::cuboid(
                ColliderId::new(CARGO_ENTITY_ID, ColliderRole::PRIMARY, 0),
                c.half_size,
                c.half_size,
            );
            col.density = c.density;
            col.friction = 0.35;
            col.restitution = 0.0;
            if !physics.insert_body(
                body,
                BodySpec {
                    kind: BodyKind::Dynamic,
                    position: pos,
                    angle: rot,
                    ccd_enabled: true,
                    linear_damping: 0.4,
                    angular_damping: 2.0,
                    ..Default::default()
                },
                &[col],
            ) {
                return Err("failed to spawn planet cargo crate");
            }
            let cr = pos - course.planet.center;
            let cvel = Vec2::new(-cr.y, cr.x) * course.omega;
            let _ = physics.set_velocity(body, cvel, course.omega, true);
            Some(body)
        } else {
            None
        };

        let initial_gravity = (course.planet.center - spawn_pos).normalized() * SURFACE_GRAVITY;
        let shove_count = course.shoves.len();
        let (cargo_initial_arc, crate_drop_initial_arc) = course.cargo.map_or((0.2, 0.2), |c| {
            let sp_arc = course.outbound_arc_of(0.0, spawn_pos);
            let cr_pos = course.world_surface_point(0.0, c.spawn_angle, c.half_size);
            let dr_pos = course.world_surface_point(0.0, c.drop_angle, 0.5);
            let cr_arc = course.outbound_arc_of(0.0, cr_pos);
            let dr_arc = course.outbound_arc_of(0.0, dr_pos);
            (
                (cr_arc - sp_arc).abs().max(0.05),
                (dr_arc - cr_arc).abs().max(0.05),
            )
        });

        Ok(Self {
            course,
            spec,
            driver,
            physics,
            planet,
            planet_angle: 0.0,
            gravity_solver: GravitySolver::new(),
            gravity: initial_gravity,
            spaceling,
            cargo_body,
            progress: SpacelingProgress::default(),
            controls: SpacelingControls::default(),
            prev_grip: false,
            facing: if case.entrance_right { -1.0 } else { 1.0 },
            gait_phase: 0.0,
            was_grounded: true,
            furthest_bump: 0,
            dwell_ticks: 0,
            shoves_fired: vec![false; shove_count],
            last_shove: None,
            script_jump_cooldown: 0,
            script_grip_cooldown: 0,
            script_jetpack_ticks: 0,
            script_recharging: false,
            cargo_initial_arc,
            crate_drop_initial_arc,
        })
    }

    pub fn progress(&self) -> SpacelingProgress {
        self.progress
    }

    pub fn polar_sensor_shared(&self) -> Result<Arc<PolarSensor>, &'static str> {
        PolarSensor::shared_for_body_length(2.0 * self.spec.half_height())
    }

    fn hand_state(&self) -> (bool, bool, bool) {
        if self.cargo_body.is_none() {
            return (false, false, false);
        }
        let obs = self.spaceling.observe_hand(
            &self.physics,
            self.facing,
            Some(|id: ColliderId| id.entity == CARGO_ENTITY_ID),
        );
        let reachable = matches!(obs, Some(HandObservation::Reachable { .. }));
        let holding = matches!(obs, Some(HandObservation::Holding { .. }));
        let stalled = matches!(
            obs,
            Some(
                HandObservation::Holding {
                    motion: GripMotion::Stalled,
                    ..
                } | HandObservation::Lost(GripLoss::Slipped)
            )
        );
        (reachable, holding, stalled)
    }

    pub(super) fn cargo_position(&self) -> Option<Vec2> {
        self.cargo_body
            .and_then(|b| self.physics.motion(b).map(|m| m.position))
    }

    pub(super) fn goal_is_dwell(&self) -> bool {
        self.course.cargo.is_none() && self.progress.crossings == 0 && self.course.dwell_ticks > 0
    }

    pub(super) fn dwell_progress(&self) -> f32 {
        if self.course.dwell_ticks == 0 {
            0.0
        } else {
            (self.dwell_ticks as f32 / self.course.dwell_ticks as f32).clamp(0.0, 1.0)
        }
    }

    pub fn goal(&self) -> Vec2 {
        if let Some(cargo) = self.course.cargo {
            let (_, holding, _) = self.hand_state();
            if holding {
                return self.course.world_surface_point(
                    self.planet_angle,
                    cargo.drop_angle,
                    self.spec.half_height() + 0.15,
                );
            }
            return self.cargo_position().unwrap_or_else(|| {
                self.course.world_surface_point(
                    self.planet_angle,
                    cargo.spawn_angle,
                    cargo.half_size,
                )
            });
        }
        let local_angle = if self.progress.crossings == 0 {
            self.course.waypoint_angle
        } else {
            self.course.start_angle
        };
        self.course.world_surface_point(
            self.planet_angle,
            local_angle,
            self.spec.half_height() + 0.15,
        )
    }

    pub fn navigation_goal(&self) -> NavigationGoal {
        let position = self.goal();
        let offset = position - self.course.planet.center;
        let velocity = Vec2::new(-offset.y, offset.x) * self.course.omega;
        NavigationGoal {
            arrival: Some(ArrivalCriteria::within(GOAL_CAPTURE_RADIUS)),
            ..NavigationGoal::target(u64::from(self.progress.crossings), position, velocity)
        }
    }

    pub fn tick_sample(&self) -> Option<SpacelingTickSample> {
        let snap = self.spaceling.snapshot(&self.physics)?;
        let pack = self.spaceling.jetpack();
        let (_, holding, _) = self.hand_state();
        Some(SpacelingTickSample {
            position: snap.motion.position,
            velocity: snap.motion.linear_velocity,
            goal: self.goal(),
            radius: self.spec.half_height(),
            grounded: snap.grounded(),
            knocked_down: snap.balance != SpacelingBalance::Balanced,
            jetpack_active: pack.is_some_and(|p| p.active),
            jetpack_charge: self.spaceling.energy(),
            submerged_fraction: 0.0,
            holding_cargo: holding,
            dwell_progress: self.dwell_progress(),
        })
    }

    pub fn polar_observation_into(
        &self,
        sensor: &PolarSensor,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let snap = self
            .spaceling
            .snapshot(&self.physics)
            .ok_or("spaceling missing")?;
        let gravity_mag = self.gravity.length().max(1.0);
        let height = 2.0 * self.spec.half_height();
        let jump_height = (self.spec.jump_speed * self.spec.jump_speed) / (2.0 * gravity_mag);
        let body = CreatureBody {
            id: self.spaceling.body(),
            body_length: height,
            width: 2.0 * self.spec.radius,
            height,
            top_speed: self.spec.walk_speed,
            jump_height,
            gravity: self.gravity,
            health_fraction: 1.0,
            support: snap.support,
            energy_fraction: self.spaceling.energy(),
            can_run: false,
            can_dive: false,
        };
        let remaining_seconds = VISIT_TICKS.saturating_sub(self.progress.tick) as f32 * DT;
        let context = CreatureContext {
            goal: self.navigation_goal(),
            remaining_seconds,
            previous_move: f32::from(self.controls.move_milli) / 1000.0,
            previous_jump: self.controls.jump,
            previous_run: false,
            previous_dive: false,
        };
        let (hand_reachable, hand_holding, hand_stalled) = self.hand_state();
        let goal_is_grip_target = self.course.cargo.is_some() && !hand_holding;

        let start_pos =
            self.course
                .world_surface_point(self.planet_angle, self.course.start_angle, 0.75);
        let start_r = start_pos - self.course.planet.center;
        let start_vel = Vec2::new(-start_r.y, start_r.x) * self.course.omega;
        let mut landmarks = [CreatureLandmark {
            kind: ObjectKind::ClockEntrance,
            position: start_pos,
            velocity: start_vel,
            radius: 0.9,
        }; 2];
        let mut landmark_count = 1usize;
        if let Some(cargo) = self.course.cargo {
            if hand_holding {
                let drop_pos =
                    self.course
                        .world_surface_point(self.planet_angle, cargo.drop_angle, 0.75);
                let dr = drop_pos - self.course.planet.center;
                let dvel = Vec2::new(-dr.y, dr.x) * self.course.omega;
                landmarks[1] = CreatureLandmark {
                    kind: ObjectKind::ClockExit,
                    position: drop_pos,
                    velocity: dvel,
                    radius: 0.9,
                };
                landmark_count = 2;
            }
        } else if self.progress.crossings >= 1 {
            landmarks[1] = CreatureLandmark {
                kind: ObjectKind::ClockExit,
                position: start_pos,
                velocity: start_vel,
                radius: 0.9,
            };
            landmark_count = 2;
        }
        body.observe_with_landmarks_into(
            &self.physics,
            sensor,
            context,
            &landmarks[..landmark_count],
            |id| {
                if goal_is_grip_target && id.entity == CARGO_ENTITY_ID {
                    ObjectKind::ClockExit
                } else if id.entity == PLANET_ID {
                    ObjectKind::Planet
                } else {
                    ObjectKind::OtherSolid
                }
            },
            out,
        )?;

        // Store previous controls in exact `spaceling_controls_v1` slot order.
        out.self_goal[27] = f32::from(self.controls.move_milli) / 1000.0;
        out.self_goal[28] = if self.controls.jump { 1.0 } else { 0.0 };
        out.self_goal[29] = if self.controls.grip { 1.0 } else { 0.0 };
        out.self_goal[30] = if self.controls.tool { 1.0 } else { 0.0 };

        let pack = self.spaceling.jetpack();
        out.spaceling_extras = [
            if pack.is_some() { 1.0 } else { 0.0 },
            if pack.is_some_and(|p| p.active) {
                1.0
            } else {
                0.0
            },
            match snap.balance {
                SpacelingBalance::Balanced => 0.0,
                SpacelingBalance::Recovering => 0.5,
                SpacelingBalance::KnockedDown => 1.0,
            },
            0.0,
            if self.goal_is_dwell() { 1.0 } else { 0.0 },
            self.dwell_progress(),
            if hand_reachable { 1.0 } else { 0.0 },
            if hand_holding { 1.0 } else { 0.0 },
            if hand_stalled { 1.0 } else { 0.0 },
            if goal_is_grip_target { 1.0 } else { 0.0 },
        ];
        Ok(())
    }

    pub fn render_frame(&self) -> RenderFrame {
        render::render_episode(self)
    }

    pub fn step(&mut self, external_controls: SpacelingControls) -> SpacelingProgress {
        if self.progress.outcome.is_some() {
            return self.progress;
        }
        let controls = match self.driver {
            SpacelingDriver::External => SpacelingControls {
                move_milli: external_controls.move_milli.clamp(-1000, 1000),
                jump: external_controls.jump,
                grip: external_controls.grip,
                tool: external_controls.tool,
            },
            SpacelingDriver::Scripted => self.scripted_controls(),
        };
        self.controls = controls;

        let walk = f32::from(controls.move_milli) / 1000.0;
        let grip_toggle = controls.grip && !self.prev_grip;
        self.prev_grip = controls.grip;

        if self.cargo_body.is_some() {
            self.spaceling.control_grip(
                &mut self.physics,
                &mut self.facing,
                walk,
                grip_toggle,
                |id| id.entity == CARGO_ENTITY_ID,
            );
        } else {
            turn_with_walk(&mut self.facing, walk);
        }

        self.planet_angle =
            (self.planet_angle + self.course.omega * DT).rem_euclid(std::f32::consts::TAU);
        self.planet.set_next_pose(
            &mut self.physics,
            self.course.planet.center,
            self.planet_angle,
        );
        self.physics.clear_forces();

        let pos = self
            .spaceling
            .snapshot(&self.physics)
            .map_or(Vec2::ZERO, |s| s.motion.position);
        let ref_r = self.course.planet.radius + self.spec.half_height();
        let source = GravityParticipant {
            id: GravityId::new(1),
            position: self.course.planet.center,
            source_mass: SURFACE_GRAVITY * ref_r * ref_r,
            response_scale: 0.0,
            source_policy: GravitySourcePolicy::Direct,
            source_shape: GravitySourceShape::Point,
        };
        let cfg = GravityConfig {
            backend: GravityBackend::Exact,
            softening: 0.05,
            interaction_scale: DT,
        };
        if let Some(cargo_body) = self.cargo_body
            && let Some(cpos) = self.cargo_position()
        {
            let participants = [
                source,
                GravityParticipant::target(GravityId::new(2), pos, 1.0),
                GravityParticipant::target(GravityId::new(3), cpos, 1.0),
            ];
            let solved = self
                .gravity_solver
                .solve(&participants, cfg)
                .expect("valid planet gravity");
            let gravity_delta = solved[1].velocity_delta;
            self.gravity = gravity_delta / DT;
            let _ = self
                .physics
                .apply_velocity_delta(self.spaceling.body(), gravity_delta, true);
            let _ = self
                .physics
                .apply_velocity_delta(cargo_body, solved[2].velocity_delta, true);
        } else {
            let participants = [
                source,
                GravityParticipant::target(GravityId::new(2), pos, 1.0),
            ];
            let solved = self
                .gravity_solver
                .solve(&participants, cfg)
                .expect("valid planet gravity");
            let gravity_delta = solved[1].velocity_delta;
            self.gravity = gravity_delta / DT;
            let _ = self
                .physics
                .apply_velocity_delta(self.spaceling.body(), gravity_delta, true);
        }

        self.spaceling.apply_control(
            &mut self.physics,
            SpacelingControl {
                walk,
                jump_held: controls.jump,
            },
            self.gravity,
            DT,
        );
        self.physics.step(DT);
        self.progress.tick += 1;

        self.maybe_apply_shove();
        self.update_progress();
        self.progress
    }

    fn maybe_apply_shove(&mut self) {
        if self.course.shoves.is_empty() {
            return;
        }
        let Some(snap) = self.spaceling.snapshot(&self.physics) else {
            return;
        };
        if !snap.grounded() || snap.balance != SpacelingBalance::Balanced {
            return;
        }
        let arc = self
            .course
            .outbound_arc_of(self.planet_angle, snap.motion.position);
        let leg_fraction = if self.progress.crossings == 0 {
            (arc / self.course.arc_span).clamp(0.0, 1.0)
        } else {
            ((self.course.arc_span - arc) / self.course.arc_span).clamp(0.0, 1.0)
        };
        for (i, trig) in self.course.shoves.iter().enumerate() {
            if self.shoves_fired[i] || u32::from(trig.leg) != self.progress.crossings {
                continue;
            }
            if leg_fraction >= trig.trigger_fraction {
                let up = snap.up;
                let right = Vec2::new(up.y, -up.x);
                let travel_sign = if snap.relative_speed.abs() > 0.5 {
                    -snap.relative_speed.signum()
                } else {
                    trig.tangent_sign
                };
                let delta = right * (travel_sign * 9.0) + up * 3.5;
                let _ = self.physics.set_velocity(
                    self.spaceling.body(),
                    snap.motion.linear_velocity + delta,
                    trig.tangent_sign * 20.0,
                    true,
                );
                self.shoves_fired[i] = true;
                self.last_shove =
                    Some((self.progress.tick, snap.motion.position, trig.tangent_sign));
                break;
            }
        }
    }

    fn update_progress(&mut self) {
        let Some(snap) = self.spaceling.snapshot(&self.physics) else {
            self.progress.outcome = Some(ClockDuckOutcome::Fell);
            return;
        };
        let pos = snap.motion.position;
        if snap.grounded() {
            if !self.was_grounded {
                self.progress.landings += 1;
            }
            self.gait_phase += snap.relative_speed.abs() * DT * 3.0;
        }
        self.was_grounded = snap.grounded();

        let altitude = pos.distance_to(self.course.planet.center) - self.course.planet.radius;
        if altitude > ESCAPE_ALTITUDE {
            self.progress.outcome = Some(ClockDuckOutcome::Fell);
            return;
        }

        // Tier 4 Hand & Carry on rotating planet.
        if let Some(cargo) = self.course.cargo {
            let Some(crate_pos) = self.cargo_position() else {
                self.progress.outcome = Some(ClockDuckOutcome::Fell);
                return;
            };
            let (_, holding, _) = self.hand_state();
            if holding && self.progress.crossings == 0 {
                self.progress.crossings = 1;
                self.progress.crossing_milli = 0;
                self.progress.cleared = self.progress.cleared.max(1);
                self.progress.crossing_cleared = 0;
                self.progress.gap_reached = false;
            }
            let drop_pos = self.course.world_surface_point(
                self.planet_angle,
                cargo.drop_angle,
                cargo.half_size,
            );
            if self.progress.crossings == 0 {
                let d_arc = (self.course.outbound_arc_of(self.planet_angle, crate_pos)
                    - self.course.outbound_arc_of(self.planet_angle, pos))
                .abs();
                let frac = (1.0 - d_arc / self.cargo_initial_arc).clamp(0.0, 1.0);
                self.progress.crossing_milli = self
                    .progress
                    .crossing_milli
                    .max((frac * 999.0).round() as u32);
                if pos.distance_to(crate_pos) <= 1.25 {
                    self.progress.gap_reached = true;
                }
            } else {
                let d_arc = (self.course.outbound_arc_of(self.planet_angle, drop_pos)
                    - self.course.outbound_arc_of(self.planet_angle, crate_pos))
                .abs();
                let frac = (1.0 - d_arc / self.crate_drop_initial_arc).clamp(0.0, 1.0);
                self.progress.crossing_milli = self
                    .progress
                    .crossing_milli
                    .max((frac * 999.0).round() as u32);
                let dist = crate_pos.distance_to(drop_pos);
                if dist <= 2.6 {
                    self.progress.gap_reached = true;
                }
                if dist <= CARGO_DROP_RADIUS {
                    self.progress.crossings = 2;
                    self.progress.crossing_milli = 1000;
                    self.progress.outcome = Some(ClockDuckOutcome::Exited);
                    return;
                }
            }
            if self.progress.tick >= VISIT_TICKS {
                self.progress.outcome = Some(ClockDuckOutcome::TimedOut);
            }
            return;
        }

        let arc = self.course.outbound_arc_of(self.planet_angle, pos);
        let bumps_len = self.course.bump_offsets.len();

        if self.progress.crossings == 0 {
            let frac = (arc / self.course.arc_span).clamp(0.0, 1.0);
            let is_dwell = self.goal_is_dwell();
            if is_dwell {
                let goal_pos = self.goal();
                let in_zone = pos.distance_to(goal_pos) <= GOAL_CAPTURE_RADIUS + 0.40
                    && snap.grounded()
                    && snap.balance == SpacelingBalance::Balanced
                    && snap.relative_speed.abs() <= DWELL_MAX_SPEED;
                if in_zone {
                    self.dwell_ticks = (self.dwell_ticks + 1).min(self.course.dwell_ticks);
                } else {
                    self.dwell_ticks = self.dwell_ticks.saturating_sub(2);
                }
                let milli = if self.dwell_ticks > 0 {
                    800 + (self.dwell_progress() * 199.0).round() as u32
                } else {
                    (frac * 800.0).round() as u32
                };
                self.progress.crossing_milli = self.progress.crossing_milli.max(milli.min(999));
            } else {
                self.progress.crossing_milli =
                    self.progress.crossing_milli.max((frac * 1000.0) as u32);
            }
            while self.furthest_bump < bumps_len {
                let b_off = self.course.bump_offsets[self.furthest_bump];
                let half_ang =
                    self.course.bumps[self.furthest_bump].half_width / self.course.planet.radius;
                if arc >= b_off - half_ang - 2.2 / self.course.planet.radius {
                    self.progress.gap_reached = true;
                }
                if arc >= b_off + half_ang && snap.grounded() {
                    self.furthest_bump += 1;
                    self.progress.cleared += 1;
                    self.progress.crossing_cleared += 1;
                    self.progress.gap_reached = false;
                } else {
                    break;
                }
            }
            let captured = if is_dwell {
                self.dwell_ticks >= self.course.dwell_ticks
            } else {
                self.navigation_goal()
                    .qualifies(snap.navigation_sample(self.facing))
            };
            if captured {
                let remaining = bumps_len.saturating_sub(self.furthest_bump) as u32;
                self.progress.cleared += remaining;
                self.progress.crossings = 1;
                self.progress.crossing_cleared = 0;
                self.progress.crossing_milli = 0;
                self.progress.gap_reached = false;
                self.dwell_ticks = 0;
                self.furthest_bump = bumps_len;
            }
        } else if self.progress.crossings == 1 {
            let frac = ((self.course.arc_span - arc) / self.course.arc_span).clamp(0.0, 1.0);
            self.progress.crossing_milli = self.progress.crossing_milli.max((frac * 1000.0) as u32);
            while self.furthest_bump > 0 {
                let idx = self.furthest_bump - 1;
                let b_off = self.course.bump_offsets[idx];
                let half_ang = self.course.bumps[idx].half_width / self.course.planet.radius;
                if arc <= b_off + half_ang + 2.2 / self.course.planet.radius {
                    self.progress.gap_reached = true;
                }
                if arc <= b_off - half_ang && snap.grounded() {
                    self.furthest_bump -= 1;
                    self.progress.cleared += 1;
                    self.progress.crossing_cleared += 1;
                    self.progress.gap_reached = false;
                } else {
                    break;
                }
            }
            if self
                .navigation_goal()
                .qualifies(snap.navigation_sample(self.facing))
            {
                self.progress.cleared += self.furthest_bump as u32;
                self.progress.crossings = 2;
                self.progress.crossing_cleared = 0;
                self.progress.crossing_milli = 0;
                self.progress.gap_reached = false;
                self.progress.outcome = Some(ClockDuckOutcome::Exited);
                return;
            }
        }

        if self.progress.tick >= VISIT_TICKS {
            self.progress.outcome = Some(ClockDuckOutcome::TimedOut);
        }
    }

    fn scripted_controls(&mut self) -> SpacelingControls {
        let Some(snap) = self.spaceling.snapshot(&self.physics) else {
            return SpacelingControls::default();
        };
        if self.script_jump_cooldown > 0 {
            self.script_jump_cooldown -= 1;
        }
        if self.script_grip_cooldown > 0 {
            self.script_grip_cooldown -= 1;
        }
        if snap.balance != SpacelingBalance::Balanced {
            self.script_jetpack_ticks = 0;
            let press_get_up = snap.needs_get_up() && !self.controls.jump;
            return SpacelingControls {
                move_milli: 0,
                jump: press_get_up,
                grip: false,
                tool: false,
            };
        }

        // Tier 4 Hand & Carry on rotating planet.
        if let Some(cargo) = self.course.cargo {
            let r = self.course.planet.radius;
            let sp_arc = self
                .course
                .outbound_arc_of(self.planet_angle, snap.motion.position);
            let crate_pos = self.cargo_position().unwrap_or_else(|| {
                self.course.world_surface_point(
                    self.planet_angle,
                    cargo.spawn_angle,
                    cargo.half_size,
                )
            });
            let cr_arc = self.course.outbound_arc_of(self.planet_angle, crate_pos);
            let (reachable, holding, _) = self.hand_state();
            if !holding {
                if reachable && !self.prev_grip && self.script_grip_cooldown == 0 {
                    self.script_grip_cooldown = 12;
                    return SpacelingControls {
                        move_milli: 0,
                        jump: false,
                        grip: true,
                        tool: false,
                    };
                }
                let d_m = (cr_arc - sp_arc) * r;
                let dir = if d_m >= 0.0 {
                    self.course.outbound_walk
                } else {
                    -self.course.outbound_walk
                };
                let speed = if d_m.abs() > 1.2 {
                    0.85
                } else if d_m.abs() > 0.30 {
                    0.35
                } else {
                    0.12
                };
                return SpacelingControls {
                    move_milli: (dir * speed * 1000.0).round() as i16,
                    jump: false,
                    grip: false,
                    tool: false,
                };
            }
            let drop_pos = self.course.world_surface_point(
                self.planet_angle,
                cargo.drop_angle,
                cargo.half_size,
            );
            let dr_arc = self.course.outbound_arc_of(self.planet_angle, drop_pos);
            let d_m = (dr_arc - cr_arc) * r;
            let dir = if d_m >= 0.0 {
                self.course.outbound_walk
            } else {
                -self.course.outbound_walk
            };
            let mag = (d_m.abs() / 1.0).clamp(0.15, 0.90);
            return SpacelingControls {
                move_milli: (dir * mag * 1000.0).round() as i16,
                jump: false,
                grip: false,
                tool: false,
            };
        }

        let arc = self
            .course
            .outbound_arc_of(self.planet_angle, snap.motion.position);
        let r = self.course.planet.radius;
        let going_out = self.progress.crossings == 0;
        let target_arc = if going_out { self.course.arc_span } else { 0.0 };
        let remaining_arc = target_arc - arc;
        let step_outward = remaining_arc >= 0.0;
        let dir = if step_outward {
            self.course.outbound_walk
        } else {
            -self.course.outbound_walk
        };
        let dist_to_goal_m = remaining_arc.abs() * r;

        // Hold still & balanced inside Dwell zone.
        if self.goal_is_dwell() && dist_to_goal_m < GOAL_CAPTURE_RADIUS && snap.grounded() {
            let trim = if dist_to_goal_m > 0.35 {
                dir * (dist_to_goal_m / 1.8).clamp(0.0, 0.28)
            } else {
                0.0
            };
            return SpacelingControls {
                move_milli: (trim * 1000.0).round() as i16,
                jump: false,
                grip: false,
                tool: false,
            };
        }

        // Brief ground recharge if unified energy runs low.
        let energy = self.spaceling.energy();
        let low_thresh = if self.spaceling.jetpack().is_some() {
            0.35
        } else {
            0.25
        };
        let high_thresh = if self.spaceling.jetpack().is_some() {
            0.72
        } else {
            0.60
        };
        if snap.grounded() && energy < low_thresh {
            self.script_recharging = true;
        } else if energy > high_thresh {
            self.script_recharging = false;
        }
        if self.script_recharging && snap.grounded() {
            return SpacelingControls::default();
        }

        let upcoming = self
            .course
            .bump_offsets
            .iter()
            .zip(&self.course.bumps)
            .filter_map(|(&off, bump)| {
                let d_ang = if step_outward { off - arc } else { arc - off };
                let dist_m = d_ang * r - bump.half_width;
                (dist_m > -bump.half_width && dist_m < 3.6).then_some((dist_m, bump.half_height))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));

        let surface_r = snap.motion.position - self.course.planet.center;
        let surface_vel = Vec2::new(-surface_r.y, surface_r.x) * self.course.omega;
        let outward_vel = (snap.motion.linear_velocity - surface_vel).dot(snap.up);

        let mut jump = false;
        if snap.grounded() {
            self.script_jetpack_ticks = 0;
            let blocked = snap.relative_speed.abs() < 1.2 && self.progress.tick > 15;
            if self.script_jump_cooldown == 0
                && !self.controls.jump
                && (upcoming.is_some_and(|(d, h)| d < 2.2 && h >= 0.30) || blocked)
            {
                jump = true;
                self.script_jump_cooldown = 18;
                if self.course.jetpack && (upcoming.is_some_and(|(_, h)| h >= 0.85) || blocked) {
                    self.script_jetpack_ticks = 12;
                }
            }
        } else if self.script_jetpack_ticks > 0 {
            jump = true;
            self.script_jetpack_ticks -= 1;
        } else if !self.course.jetpack && outward_vel > 0.0 && self.controls.jump {
            jump = true;
        }

        let move_scale = if self.goal_is_dwell() && dist_to_goal_m < 2.4 {
            (dist_to_goal_m / 2.4).clamp(0.25, 0.70)
        } else if !snap.grounded() && dist_to_goal_m < 2.0 {
            0.35
        } else {
            1.0
        };
        SpacelingControls {
            move_milli: (dir * move_scale * 1000.0).round() as i16,
            jump,
            grip: false,
            tool: false,
        }
    }
}
