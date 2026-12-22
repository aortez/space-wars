//! Stage 1B curved rotating-planet Spaceling training episodes using
//! `engine_rapier::rover::PlanetAssembly`, `engine_gravity::GravitySolver`,
//! canonical `0.9 m` `SpacelingAssembly`, and gravity-aligned `PolarSensor`.

use std::sync::Arc;

use engine_common::{
    ClockDuckOutcome, RenderFrame, SpacelingPlanetCoursePattern, brain_controls::CreatureControls,
};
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
        SpacelingAssembly, SpacelingBalance, SpacelingControl, SpacelingSpec, turn_with_walk,
    },
    world::{
        PhysicsId, PhysicsWorld, PhysicsWorldConfig,
        polar::{
            PolarSensor,
            policy::{
                CreatureBody, CreatureContext, CreatureLandmark, CreatureObservation, ObjectKind,
            },
        },
    },
};
use serde::{Deserialize, Serialize};

use crate::training::{SpacelingDriver, SpacelingProgress, SpacelingTickSample};

pub mod courses;
mod render;

#[cfg(test)]
mod tests;

use courses::PlanetCourse;

pub const FIXED_HZ: u32 = 60;
const DT: f32 = 1.0 / FIXED_HZ as f32;
/// 30-second visit budget at 60 Hz (`1,800` scored ticks).
pub const VISIT_TICKS: u64 = 30 * FIXED_HZ as u64;
const PLANET_ID: PhysicsId = PhysicsId::new(1);
const SPACELING_ID: PhysicsId = PhysicsId::new(2);
/// World-space capture radius around the far turnaround beacon or exit portal, m.
const GOAL_CAPTURE_RADIUS: f32 = 1.45;
/// Radial escape distance above the planet surface before counting as a fall into space, m.
const ESCAPE_ALTITUDE: f32 = 22.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpacelingPlanetCase {
    pub seed: u64,
    pub pattern: SpacelingPlanetCoursePattern,
    pub entrance_right: bool,
    pub width: u16,
    pub height: u16,
}

impl SpacelingPlanetCase {
    pub fn seeded(seed: u64, pattern: SpacelingPlanetCoursePattern, entrance_right: bool) -> Self {
        Self {
            seed,
            pattern,
            entrance_right,
            width: 800,
            height: 480,
        }
    }
}

pub struct SpacelingPlanetEpisode {
    pub(super) course: PlanetCourse,
    pub(super) spec: SpacelingSpec,
    driver: SpacelingDriver,
    pub(super) physics: PhysicsWorld,
    planet: PlanetAssembly,
    pub(super) planet_angle: f32,
    gravity_solver: GravitySolver,
    gravity: Vec2,
    pub(super) spaceling: SpacelingAssembly,
    pub(super) progress: SpacelingProgress,
    controls: CreatureControls,
    pub(super) facing: f32,
    pub(super) gait_phase: f32,
    was_grounded: bool,
    furthest_bump: usize,
    shoves_fired: Vec<bool>,
    pub(super) last_shove: Option<(u64, Vec2, f32)>,
    script_jump_cooldown: u8,
    script_jetpack_ticks: u8,
    script_recharging: bool,
}

impl SpacelingPlanetEpisode {
    pub fn new(case: SpacelingPlanetCase, driver: SpacelingDriver) -> Result<Self, &'static str> {
        if case.width == 0 || case.height == 0 {
            return Err("invalid spaceling planet case dimensions");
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
        // Match initial rotating surface tangent velocity so tick 0 starts settled.
        let r_vec = spawn_pos - course.planet.center;
        let surface_vel = Vec2::new(-r_vec.y, r_vec.x) * course.omega;
        let _ = physics.set_velocity(spaceling.body(), surface_vel, course.omega, true);

        let initial_gravity = (course.planet.center - spawn_pos).normalized() * SURFACE_GRAVITY;
        let shove_count = course.shoves.len();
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
            progress: SpacelingProgress::default(),
            controls: CreatureControls::default(),
            facing: if case.entrance_right { -1.0 } else { 1.0 },
            gait_phase: 0.0,
            was_grounded: true,
            furthest_bump: 0,
            shoves_fired: vec![false; shove_count],
            last_shove: None,
            script_jump_cooldown: 0,
            script_jetpack_ticks: 0,
            script_recharging: false,
        })
    }

    pub fn progress(&self) -> SpacelingProgress {
        self.progress
    }

    pub fn controls_active(&self) -> bool {
        self.progress.outcome.is_none()
    }

    pub fn polar_sensor_shared(&self) -> Result<Arc<PolarSensor>, &'static str> {
        PolarSensor::shared_for_body_length(2.0 * self.spec.half_height())
    }

    pub fn goal(&self) -> Vec2 {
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

    /// A crossing requires entering the capture circle, at any speed.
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
        Some(SpacelingTickSample {
            position: snap.motion.position,
            velocity: snap.motion.linear_velocity,
            goal: self.goal(),
            radius: self.spec.half_height(),
            grounded: snap.grounded(),
            knocked_down: snap.balance != SpacelingBalance::Balanced,
            jetpack_active: pack.is_some_and(|p| p.active),
            jetpack_charge: self.spaceling.energy(),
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
            health_fraction: match snap.balance {
                SpacelingBalance::Balanced => 1.0,
                SpacelingBalance::Recovering => 0.65,
                SpacelingBalance::KnockedDown => 0.25,
            },
            support: snap.support,
            energy_fraction: self.spaceling.energy(),
            ledge_grip: 0.0,
            submerged_fraction: 0.0,
            dive_reserve_fraction: 0.0,
            dive_recharging: false,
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
        if self.progress.crossings >= 1 {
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
                if id.entity == PLANET_ID {
                    ObjectKind::Planet
                } else {
                    ObjectKind::OtherSolid
                }
            },
            out,
        )
    }

    pub fn render_frame(&self) -> RenderFrame {
        render::render_episode(self)
    }

    pub fn step(&mut self, external_controls: CreatureControls) -> SpacelingProgress {
        if self.progress.outcome.is_some() {
            return self.progress;
        }
        let controls = match self.driver {
            SpacelingDriver::External => CreatureControls {
                move_milli: external_controls.move_milli.clamp(-1000, 1000),
                jump: external_controls.jump,
                run: false,
                dive: false,
            },
            SpacelingDriver::Scripted => self.scripted_controls(),
        };
        self.controls = controls;

        let walk = f32::from(controls.move_milli) / 1000.0;
        turn_with_walk(&mut self.facing, walk);

        // Advance kinematic rotating planet and solve exact inverse-square radial gravity.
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
        let participants = [
            GravityParticipant {
                id: GravityId::new(1),
                position: self.course.planet.center,
                source_mass: SURFACE_GRAVITY * ref_r * ref_r,
                response_scale: 0.0,
                source_policy: GravitySourcePolicy::Direct,
                source_shape: GravitySourceShape::Point,
            },
            GravityParticipant::target(GravityId::new(2), pos, 1.0),
        ];
        let solved = self
            .gravity_solver
            .solve(
                &participants,
                GravityConfig {
                    backend: GravityBackend::Exact,
                    softening: 0.05,
                    interaction_scale: DT,
                },
            )
            .expect("valid planet training gravity");
        let gravity_delta = solved[1].velocity_delta;
        self.gravity = gravity_delta / DT;

        let _ = self
            .physics
            .apply_velocity_delta(self.spaceling.body(), gravity_delta, true);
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
                // Shove against current travel (or mild tangential + upward + spin > 16 rad/s
                // knockdown threshold) so the impulse stays well below orbital speed (~16 m/s
                // on a 15 m planet) while guaranteeing a physical tumble on rotating ground.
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

        // Escaping far off the planet counts as a fall.
        let altitude = pos.distance_to(self.course.planet.center) - self.course.planet.radius;
        if altitude > ESCAPE_ALTITUDE {
            self.progress.outcome = Some(ClockDuckOutcome::Fell);
            return;
        }

        let arc = self.course.outbound_arc_of(self.planet_angle, pos);
        let bumps_len = self.course.bump_offsets.len();

        if self.progress.crossings == 0 {
            let frac = (arc / self.course.arc_span).clamp(0.0, 1.0);
            self.progress.crossing_milli = self.progress.crossing_milli.max((frac * 1000.0) as u32);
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
            if self
                .navigation_goal()
                .qualifies(snap.navigation_sample(self.facing))
            {
                let remaining = bumps_len.saturating_sub(self.furthest_bump) as u32;
                self.progress.cleared += remaining;
                self.progress.crossings = 1;
                self.progress.crossing_cleared = 0;
                self.progress.crossing_milli = 0;
                self.progress.gap_reached = false;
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

    fn scripted_controls(&mut self) -> CreatureControls {
        let Some(snap) = self.spaceling.snapshot(&self.physics) else {
            return CreatureControls::default();
        };
        if self.script_jump_cooldown > 0 {
            self.script_jump_cooldown -= 1;
        }
        // Knockdown recovery: wait until supported and settled, then tap Jump cleanly.
        if snap.balance != SpacelingBalance::Balanced {
            self.script_jetpack_ticks = 0;
            let press_get_up = snap.needs_get_up() && !self.controls.jump;
            return CreatureControls {
                move_milli: 0,
                jump: press_get_up,
                run: false,
                dive: false,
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
            return CreatureControls::default();
        }

        // Check nearest upcoming ridge along our travel direction.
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
                    // Tall curved ridge: brief jetpack burst clears up to ~3.0 m peak cleanly.
                    self.script_jetpack_ticks = 12;
                }
            }
        } else if self.script_jetpack_ticks > 0 {
            jump = true;
            self.script_jetpack_ticks -= 1;
        } else if !self.course.jetpack && outward_vel > 0.0 && self.controls.jump {
            // Hold Jump through ascent on unequipped jumps for full 1.78 m clearance.
            jump = true;
        }

        // Slow down slightly when flying right above the beacon so we touch down cleanly.
        let dist_to_goal_m = remaining_arc.abs() * r;
        let move_scale = if !snap.grounded() && dist_to_goal_m < 2.0 {
            0.35
        } else {
            1.0
        };
        CreatureControls {
            move_milli: (dir * move_scale * 1000.0).round() as i16,
            jump,
            run: false,
            dive: false,
        }
    }
}
