//! Unified Spacewars-scale Spaceling training episodes (`spaceling_controls_v1`
//! + `spaceling_polar_v1`), mixing flat Spacewars/Clock decks and curved
//! rotating planets under one gravity-aligned motor brain.
//!
//! Tiers T0–T3 train Option A ("do this" movement & survival: steps/ridges,
//! balanced Dwell stops, lethal gaps & Clock-style overhangs, jetpack flight &
//! recharge, knockdown recovery, and real `engine_water` swimming). Tier T4
//! (`SpacelingCarry`) wires the Option B physical-hand grip strawman end-to-end.

use std::sync::Arc;

use engine_common::{
    ClockDuckOutcome, RenderFrame, SpacelingCoursePattern, brain_controls::SpacelingControls,
};
use engine_core::Vec2;
use engine_rapier::{
    SURFACE_GRAVITY,
    buoyancy::{BuoyancyConfig, BuoyantBody},
    navigation::{ArrivalCriteria, NavigationGoal},
    spaceling::{
        SpacelingAssembly, SpacelingBalance, SpacelingControl, SpacelingSpec,
        grip::{GripLoss, GripMotion, HandObservation},
        swimming::{AIR_SECONDS, SwimSample, visor_position},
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
use engine_water::{Boundary, PoolSpec, WaterConfig, WaterWorld};
use serde::{Deserialize, Serialize};

use crate::planet_training::PlanetEpisode;

pub mod courses;
mod render;

#[cfg(test)]
mod tests;

use courses::{ARENA_HALF_WIDTH, CEILING_Y, DECK_BOTTOM_Y, FALL_Y, FlatCourse};

pub const FIXED_HZ: u32 = 60;
const DT: f32 = 1.0 / FIXED_HZ as f32;
/// 30-second visit budget at 60 Hz (`1,800` scored ticks).
pub const VISIT_TICKS: u64 = 30 * FIXED_HZ as u64;
const GRAVITY: Vec2 = Vec2::new(0.0, -SURFACE_GRAVITY);
const SPACELING_BODY_ID: PhysicsId = PhysicsId::new(1);
const TERRAIN_ENTITY_BASE: u64 = 100;
const BOULDER_ENTITY_BASE: u64 = 200;
const OVERHANG_ENTITY_BASE: u64 = 250;
pub(crate) const CARGO_ENTITY_ID: PhysicsId = PhysicsId::new(300);
const WALL_ENTITY_LEFT: PhysicsId = PhysicsId::new(10);
const WALL_ENTITY_RIGHT: PhysicsId = PhysicsId::new(11);
const CEILING_ENTITY: PhysicsId = PhysicsId::new(12);
/// Horizontal/vertical capture radius for reaching beacons and drop zones, m.
const GOAL_CAPTURE_RADIUS: f32 = 1.25;
/// Capture radius for delivering a gripped cargo crate to its drop zone, m.
const CARGO_DROP_RADIUS: f32 = 1.45;
/// Maximum horizontal speed relative to support while accumulating Dwell credit.
const DWELL_MAX_SPEED: f32 = 1.35;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpacelingCase {
    pub seed: u64,
    pub pattern: SpacelingCoursePattern,
    pub entrance_right: bool,
    pub width: u16,
    pub height: u16,
}

impl SpacelingCase {
    pub fn seeded(seed: u64, pattern: SpacelingCoursePattern, entrance_right: bool) -> Self {
        Self {
            seed,
            pattern,
            entrance_right,
            width: 800,
            height: 480,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpacelingDriver {
    External,
    Scripted,
}

/// Progress snapshot structurally aligned with `DuckProgress` so the shared
/// 6-term lexicographic `Score`, `Fitness`, and charts work identically.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpacelingProgress {
    pub tick: u64,
    /// `0` outbound, `1` far waypoint/dwell/grip completed, `2` exited.
    pub crossings: u32,
    /// Monotonic progress toward the active leg's order (`0..=1000`).
    pub crossing_milli: u32,
    /// Total gaps/obstacles/milestones cleared across both legs.
    pub cleared: u32,
    /// Segments/obstacles cleared on the current leg (resets on leg switch).
    pub crossing_cleared: u32,
    /// True once the spaceling has approached the next gap/ridge/target on this leg.
    pub gap_reached: bool,
    pub landings: u32,
    pub outcome: Option<ClockDuckOutcome>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpacelingTickSample {
    pub position: Vec2,
    pub velocity: Vec2,
    pub goal: Vec2,
    pub radius: f32,
    pub grounded: bool,
    pub knocked_down: bool,
    pub jetpack_active: bool,
    pub jetpack_charge: f32,
    pub submerged_fraction: f32,
    pub holding_cargo: bool,
    pub dwell_progress: f32,
}

/// Deterministically selects curved rotating planet vs. flat Spacewars/Clock
/// deck from `(seed, pattern)` independent of `entrance_right` so mirrored
/// left/right doors always evaluate the exact same surface geometry.
pub fn case_uses_planet(seed: u64, pattern: SpacelingCoursePattern) -> bool {
    let h = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(19)
        ^ (u64::from(pattern.tier()) + 17).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let roll = (h >> 16) % 20;
    match pattern {
        SpacelingCoursePattern::SpacelingFooting => roll < 10, // 50% planet / 50% flat
        SpacelingCoursePattern::SpacelingGaps => roll < 7,     // 35% planet / 65% flat
        SpacelingCoursePattern::SpacelingJetpack => roll < 8,  // 40% planet / 60% flat
        SpacelingCoursePattern::SpacelingRecovery => roll < 7, // 35% planet / 65% flat (with water)
        SpacelingCoursePattern::SpacelingCarry => roll < 6,    // 30% planet / 70% flat
    }
}

enum EpisodeSurface {
    Flat(Box<FlatEpisode>),
    Planet(Box<PlanetEpisode>),
}

/// Unified Spacewars-scale Spaceling episode dispatching transparently to a
/// flat deck or curved rotating planet under one gravity-aligned contract.
pub struct SpacelingEpisode {
    surface: EpisodeSurface,
}

impl SpacelingEpisode {
    pub fn new(case: SpacelingCase, driver: SpacelingDriver) -> Result<Self, &'static str> {
        let surface = if case_uses_planet(case.seed, case.pattern) {
            EpisodeSurface::Planet(Box::new(PlanetEpisode::new(case, driver)?))
        } else {
            EpisodeSurface::Flat(Box::new(FlatEpisode::new(case, driver)?))
        };
        Ok(Self { surface })
    }

    pub fn is_planet(&self) -> bool {
        matches!(self.surface, EpisodeSurface::Planet(_))
    }

    pub fn facing(&self) -> f32 {
        match &self.surface {
            EpisodeSurface::Flat(ep) => ep.facing,
            EpisodeSurface::Planet(ep) => ep.facing,
        }
    }

    pub fn has_water(&self) -> bool {
        match &self.surface {
            EpisodeSurface::Flat(ep) => ep.water.is_some(),
            EpisodeSurface::Planet(_) => false,
        }
    }

    pub fn has_cargo(&self) -> bool {
        match &self.surface {
            EpisodeSurface::Flat(ep) => ep.course.cargo.is_some(),
            EpisodeSurface::Planet(ep) => ep.course.cargo.is_some(),
        }
    }

    pub fn dwell_required_ticks(&self) -> u32 {
        match &self.surface {
            EpisodeSurface::Flat(ep) => ep.course.dwell_ticks,
            EpisodeSurface::Planet(ep) => ep.course.dwell_ticks,
        }
    }

    pub fn progress(&self) -> SpacelingProgress {
        match &self.surface {
            EpisodeSurface::Flat(ep) => ep.progress(),
            EpisodeSurface::Planet(ep) => ep.progress(),
        }
    }

    pub fn controls_active(&self) -> bool {
        self.progress().outcome.is_none()
    }

    pub fn polar_sensor_shared(&self) -> Result<Arc<PolarSensor>, &'static str> {
        match &self.surface {
            EpisodeSurface::Flat(ep) => ep.polar_sensor_shared(),
            EpisodeSurface::Planet(ep) => ep.polar_sensor_shared(),
        }
    }

    pub fn tick_sample(&self) -> Option<SpacelingTickSample> {
        match &self.surface {
            EpisodeSurface::Flat(ep) => ep.tick_sample(),
            EpisodeSurface::Planet(ep) => ep.tick_sample(),
        }
    }

    pub fn polar_observation_into(
        &self,
        sensor: &PolarSensor,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        match &self.surface {
            EpisodeSurface::Flat(ep) => ep.polar_observation_into(sensor, out),
            EpisodeSurface::Planet(ep) => ep.polar_observation_into(sensor, out),
        }
    }

    pub fn polar_observation(
        &self,
        sensor: &PolarSensor,
    ) -> Result<CreatureObservation, &'static str> {
        let mut out = CreatureObservation::default();
        self.polar_observation_into(sensor, &mut out)?;
        Ok(out)
    }

    pub fn render_frame(&self) -> RenderFrame {
        match &self.surface {
            EpisodeSurface::Flat(ep) => ep.render_frame(),
            EpisodeSurface::Planet(ep) => ep.render_frame(),
        }
    }

    pub fn step(&mut self, external: SpacelingControls) -> SpacelingProgress {
        match &mut self.surface {
            EpisodeSurface::Flat(ep) => ep.step(external),
            EpisodeSurface::Planet(ep) => ep.step(external),
        }
    }
}

pub(super) struct FlatEpisode {
    pub(super) case: SpacelingCase,
    pub(super) course: FlatCourse,
    pub(super) spec: SpacelingSpec,
    driver: SpacelingDriver,
    pub(super) physics: PhysicsWorld,
    pub(super) water: Option<WaterWorld>,
    pub(super) spaceling: SpacelingAssembly,
    pub(super) cargo_body: Option<BodyId>,
    pub(super) progress: SpacelingProgress,
    pub(super) controls: SpacelingControls,
    prev_grip: bool,
    pub(super) facing: f32,
    pub(super) gait_phase: f32,
    was_grounded: bool,
    leg_start_x: f32,
    furthest_seg: usize,
    pub(super) dwell_ticks: u32,
    pub(super) submerged_fraction: f32,
    visor_submerged: bool,
    visor_submerged_ticks: u32,
    shoves_fired: Vec<bool>,
    pub(super) last_shove: Option<(u64, Vec2, f32)>,
    script_jump_cooldown: u8,
    script_grip_cooldown: u8,
    script_recharging: bool,
    cargo_initial_dist: f32,
    crate_drop_initial_dist: f32,
}

impl FlatEpisode {
    pub fn new(case: SpacelingCase, driver: SpacelingDriver) -> Result<Self, &'static str> {
        if case.width == 0 || case.height == 0 {
            return Err("invalid spaceling case dimensions");
        }
        let course = FlatCourse::generate(case.seed, case.pattern, case.entrance_right);
        let spec = SpacelingSpec::default();
        let mut physics = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: GRAVITY,
            ..Default::default()
        });

        // Side walls & ceiling.
        add_static_box(
            &mut physics,
            WALL_ENTITY_LEFT,
            Vec2::new(-ARENA_HALF_WIDTH - 1.0, 0.5 * (DECK_BOTTOM_Y + CEILING_Y)),
            Vec2::new(1.0, 0.5 * (CEILING_Y - DECK_BOTTOM_Y)),
        );
        add_static_box(
            &mut physics,
            WALL_ENTITY_RIGHT,
            Vec2::new(ARENA_HALF_WIDTH + 1.0, 0.5 * (DECK_BOTTOM_Y + CEILING_Y)),
            Vec2::new(1.0, 0.5 * (CEILING_Y - DECK_BOTTOM_Y)),
        );
        add_static_box(
            &mut physics,
            CEILING_ENTITY,
            Vec2::new(0.0, CEILING_Y + 0.5),
            Vec2::new(ARENA_HALF_WIDTH + 2.0, 0.5),
        );

        // Floor / platform segments.
        for (i, seg) in course.segments.iter().enumerate() {
            add_static_box(
                &mut physics,
                PhysicsId::new(TERRAIN_ENTITY_BASE + i as u64),
                seg.center(),
                seg.half_extents(),
            );
        }

        // Boulders.
        for (i, b) in course.boulders.iter().enumerate() {
            add_static_box(
                &mut physics,
                PhysicsId::new(BOULDER_ENTITY_BASE + i as u64),
                b.center(),
                b.half_extents(),
            );
        }

        // Clock-style overhead beams.
        for (i, oh) in course.overhangs.iter().enumerate() {
            add_static_box(
                &mut physics,
                PhysicsId::new(OVERHANG_ENTITY_BASE + i as u64),
                oh.center(),
                oh.half_extents(),
            );
        }

        // Optional real water basin (T3).
        let water = if let Some(w) = course.water {
            let cols = 32usize;
            let dx = f64::from(w.x1 - w.x0) / cols as f64;
            let bed: Vec<f64> = (0..cols)
                .map(|i| {
                    let cx = f64::from(w.x0) + (i as f64 + 0.5) * dx;
                    if cx < f64::from(w.x0 + w.step_width) || cx > f64::from(w.x1 - w.step_width) {
                        f64::from(w.step_y)
                    } else {
                        f64::from(w.bed_y)
                    }
                })
                .collect();
            let mut ww = WaterWorld::new(
                WaterConfig::default(),
                vec![PoolSpec {
                    left: f64::from(w.x0),
                    column_width: dx,
                    bed: bed.clone(),
                    boundaries: [Boundary::Closed; 2],
                }],
            )
            .map_err(|_| "failed to build training water basin")?;
            for (i, &b_y) in bed.iter().enumerate() {
                let depth = (f64::from(w.surface_y) - b_y).max(0.0);
                let cx = f64::from(w.x0) + (i as f64 + 0.5) * dx;
                let _ = ww.add_to_pool(0, cx, depth * dx);
            }
            Some(ww)
        } else {
            None
        };

        // Optional dynamic cargo crate (T4).
        let cargo_body = if let Some(c) = course.cargo {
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
                    position: c.spawn,
                    ccd_enabled: true,
                    linear_damping: 0.4,
                    angular_damping: 2.0,
                    ..Default::default()
                },
                &[col],
            ) {
                return Err("failed to spawn cargo crate");
            }
            Some(body)
        } else {
            None
        };

        let mut spaceling =
            SpacelingAssembly::insert(&mut physics, SPACELING_BODY_ID, course.spawn, 0.0, spec)
                .ok_or("failed to spawn spaceling")?;
        if course.jetpack {
            spaceling.equip_jetpack(1.0);
        }
        // Settle onto starting deck.
        for _ in 0..4 {
            physics.step(DT);
        }

        let facing = if course.entrance_right { -1.0 } else { 1.0 };
        let leg_start_x = course.spawn.x;
        let shoves_fired = vec![false; course.shoves.len()];
        let (cargo_initial_dist, crate_drop_initial_dist) = course.cargo.map_or((1.0, 1.0), |c| {
            (
                (c.spawn.x - course.spawn.x).abs().max(1.0),
                (c.drop_zone.x - c.spawn.x).abs().max(1.0),
            )
        });

        Ok(Self {
            case,
            course,
            spec,
            driver,
            physics,
            water,
            spaceling,
            cargo_body,
            progress: SpacelingProgress::default(),
            controls: SpacelingControls::default(),
            prev_grip: false,
            facing,
            gait_phase: 0.0,
            was_grounded: true,
            leg_start_x,
            furthest_seg: 0,
            dwell_ticks: 0,
            submerged_fraction: 0.0,
            visor_submerged: false,
            visor_submerged_ticks: 0,
            shoves_fired,
            last_shove: None,
            script_jump_cooldown: 0,
            script_grip_cooldown: 0,
            script_recharging: false,
            cargo_initial_dist,
            crate_drop_initial_dist,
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
                return cargo.drop_zone;
            }
            return self.cargo_position().unwrap_or(cargo.spawn);
        }
        if self.progress.crossings == 0 {
            self.course.waypoint
        } else {
            self.course.exit
        }
    }

    pub fn navigation_goal(&self) -> NavigationGoal {
        let position = self.goal();
        NavigationGoal {
            arrival: Some(ArrivalCriteria::within(GOAL_CAPTURE_RADIUS)),
            ..NavigationGoal::target(u64::from(self.progress.crossings), position, Vec2::ZERO)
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
            submerged_fraction: self.submerged_fraction,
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
        let height = 2.0 * self.spec.half_height();
        let jump_height = (self.spec.jump_speed * self.spec.jump_speed) / (2.0 * SURFACE_GRAVITY);
        let body = CreatureBody {
            id: self.spaceling.body(),
            body_length: height,
            width: 2.0 * self.spec.radius,
            height,
            top_speed: self.spec.walk_speed,
            jump_height,
            gravity: GRAVITY,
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

        let mut landmarks = [CreatureLandmark {
            kind: ObjectKind::ClockEntrance,
            position: self.course.entrance,
            velocity: Vec2::ZERO,
            radius: 0.75,
        }; 2];
        let mut landmark_count = 1usize;
        if let Some(cargo) = self.course.cargo {
            if hand_holding {
                landmarks[1] = CreatureLandmark {
                    kind: ObjectKind::ClockExit,
                    position: cargo.drop_zone,
                    velocity: Vec2::ZERO,
                    radius: 0.85,
                };
                landmark_count = 2;
            }
        } else if self.progress.crossings >= 1 {
            landmarks[1] = CreatureLandmark {
                kind: ObjectKind::ClockExit,
                position: self.course.exit,
                velocity: Vec2::ZERO,
                radius: 0.75,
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
                } else {
                    ObjectKind::OtherSolid
                }
            },
            out,
        )?;

        // Store previous controls in exact `spaceling_controls_v1` slot order:
        // [27] move, [28] jump, [29] grip, [30] tool.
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
            self.submerged_fraction.clamp(0.0, 1.0),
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

    pub fn step(&mut self, external: SpacelingControls) -> SpacelingProgress {
        if self.progress.outcome.is_some() {
            return self.progress;
        }
        let applied = match self.driver {
            SpacelingDriver::External => SpacelingControls {
                move_milli: external.move_milli.clamp(-1000, 1000),
                jump: external.jump,
                grip: external.grip,
                tool: external.tool,
            },
            SpacelingDriver::Scripted => self.scripted_controls(),
        };
        self.controls = applied;

        let walk = f32::from(applied.move_milli) / 1000.0;
        let grip_toggle = applied.grip && !self.prev_grip;
        self.prev_grip = applied.grip;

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

        // Apply seeded Tier 3 shove impulse once when safely grounded away from edges.
        self.maybe_apply_shove();

        let sp_ctrl = SpacelingControl {
            walk,
            jump_held: applied.jump,
        };
        self.physics.clear_forces();

        // Real water buoyancy, visor immersion, and swim stroke forces (T3).
        if let Some(water) = &self.water {
            if let Some(motion) = self.physics.motion(self.spaceling.body()) {
                let lift = BuoyantBody::apply_spaceling_forces(
                    &mut self.physics,
                    &self.spaceling,
                    water.pools(),
                    BuoyancyConfig::default(),
                    f64::from(DT),
                );
                let sub = lift
                    .map_or(0.0, |r| r.submerged_fraction as f32)
                    .clamp(0.0, 1.0);
                let visor = visor_position(self.spec, motion);
                let visor_sub = water.sample(visor).is_some();
                let w_vel = water
                    .sample(motion.position)
                    .map_or(Vec2::ZERO, |w| w.velocity);
                self.submerged_fraction = sub;
                self.visor_submerged = visor_sub;
                if visor_sub {
                    self.visor_submerged_ticks = self.visor_submerged_ticks.saturating_add(1);
                } else {
                    self.visor_submerged_ticks = self.visor_submerged_ticks.saturating_sub(4);
                }
                self.spaceling.update_water_immersion(
                    Some(SwimSample {
                        up: Vec2::Y,
                        submerged_fraction: sub,
                        visor_submerged: visor_sub,
                        water_velocity: w_vel,
                    }),
                    DT,
                );
                self.spaceling.apply_swim_forces(&mut self.physics, sp_ctrl);
            }
        } else {
            self.submerged_fraction = 0.0;
            self.visor_submerged = false;
        }

        let _ = self
            .spaceling
            .apply_control(&mut self.physics, sp_ctrl, GRAVITY, DT);
        self.physics.step(DT);
        self.progress.tick += 1;

        if let Some(snap) = self.spaceling.snapshot(&self.physics) {
            let grounded = snap.grounded();
            if grounded {
                self.gait_phase += snap.relative_speed.abs() * DT * 4.5;
                if !self.was_grounded {
                    self.progress.landings += 1;
                }
            }
            self.was_grounded = grounded;
            self.update_progress(snap);
        }

        if self.progress.outcome.is_none() && self.progress.tick >= VISIT_TICKS {
            self.progress.outcome = Some(ClockDuckOutcome::TimedOut);
        }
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
        let leg = self.progress.crossings.min(1) as u8;
        let pos = snap.motion.position;
        for (i, trigger) in self.course.shoves.iter().enumerate() {
            if self.shoves_fired[i] || trigger.leg != leg {
                continue;
            }
            if (pos.x - trigger.trigger_x).abs() > 0.75 {
                continue;
            }
            let Some(seg_idx) = self.course.segment_at(pos.x) else {
                continue;
            };
            let seg = self.course.segments[seg_idx];
            if pos.x - seg.x0 < 1.2 || seg.x1 - pos.x < 1.2 {
                continue;
            }
            let mass = self.physics.body_mass(self.spaceling.body()).unwrap_or(1.0);
            let dv = Vec2::new(4.5 * trigger.direction, 5.0);
            let point =
                pos + Vec2::new(0.0, self.spec.half_segment).rotate_radians(snap.motion.angle);
            self.physics
                .apply_impulse_at_point(self.spaceling.body(), dv * mass, point, true);
            self.shoves_fired[i] = true;
            self.last_shove = Some((self.progress.tick, point, trigger.direction));
            break;
        }
    }

    fn update_progress(&mut self, snap: engine_rapier::spaceling::SpacelingSnapshot) {
        let pos = snap.motion.position;
        let grounded = snap.grounded();
        if pos.y < FALL_Y || self.visor_submerged_ticks >= (AIR_SECONDS as u32) * FIXED_HZ {
            self.progress.outcome = Some(ClockDuckOutcome::Fell);
            return;
        }

        // Tier 4 Hand & Carry progression.
        if let Some(cargo) = self.course.cargo {
            let Some(crate_pos) = self.cargo_position() else {
                self.progress.outcome = Some(ClockDuckOutcome::Fell);
                return;
            };
            if crate_pos.y < FALL_Y {
                self.progress.outcome = Some(ClockDuckOutcome::Fell);
                return;
            }
            let (_, holding, _) = self.hand_state();
            if holding && self.progress.crossings == 0 {
                self.progress.crossings = 1;
                self.progress.crossing_milli = 0;
                self.progress.cleared = self.progress.cleared.max(1);
                self.progress.crossing_cleared = 0;
                self.progress.gap_reached = false;
            }
            if self.progress.crossings == 0 {
                let dist = (crate_pos.x - pos.x).abs();
                let frac = (1.0 - dist / self.cargo_initial_dist).clamp(0.0, 1.0);
                self.progress.crossing_milli = self
                    .progress
                    .crossing_milli
                    .max((frac * 999.0).round() as u32);
                if dist <= 1.2 {
                    self.progress.gap_reached = true;
                }
            } else {
                let drop_dist = (cargo.drop_zone.x - crate_pos.x).abs();
                let frac = (1.0 - drop_dist / self.crate_drop_initial_dist).clamp(0.0, 1.0);
                self.progress.crossing_milli = self
                    .progress
                    .crossing_milli
                    .max((frac * 999.0).round() as u32);
                if drop_dist <= 2.4 {
                    self.progress.gap_reached = true;
                }
                if drop_dist <= CARGO_DROP_RADIUS {
                    self.progress.crossings = 2;
                    self.progress.crossing_milli = 1000;
                    self.progress.outcome = Some(ClockDuckOutcome::Exited);
                }
            }
            return;
        }

        let request = self.navigation_goal();
        let goal = request.position;
        let leg_dir = (goal.x - self.leg_start_x).signum();
        let leg_span = (goal.x - self.leg_start_x).abs().max(1.0);
        let frac = (((pos.x - self.leg_start_x) * leg_dir) / leg_span).clamp(0.0, 1.0);

        let is_dwell = self.goal_is_dwell();
        if is_dwell {
            let approach_milli = (frac * 800.0).round() as u32;
            let in_zone = pos.distance_to(goal) <= GOAL_CAPTURE_RADIUS + 0.35
                && grounded
                && snap.balance == SpacelingBalance::Balanced
                && snap.relative_speed.abs() <= DWELL_MAX_SPEED;
            if in_zone {
                self.dwell_ticks = (self.dwell_ticks + 1).min(self.course.dwell_ticks);
            } else {
                self.dwell_ticks = self.dwell_ticks.saturating_sub(2);
            }
            let dwell_milli = if self.dwell_ticks > 0 {
                800 + (self.dwell_progress() * 199.0).round() as u32
            } else {
                approach_milli
            };
            self.progress.crossing_milli = self.progress.crossing_milli.max(dwell_milli.min(999));
        } else {
            let milli = (frac * 1000.0).round() as u32;
            if milli > self.progress.crossing_milli {
                self.progress.crossing_milli = milli;
            }
        }

        // Track segment advances on the active leg.
        if grounded
            && let Some(ord) = self.course.ordered_segment_index(pos.x, leg_dir)
            && ord > self.furthest_seg
        {
            let gained = (ord - self.furthest_seg) as u32;
            self.furthest_seg = ord;
            self.progress.crossing_cleared += gained;
            self.progress.cleared += gained;
            self.progress.gap_reached = false;
        }
        if !self.progress.gap_reached
            && let Some((dist, _, _)) = self.course.next_gap_ahead(pos.x, leg_dir)
            && dist <= 1.2
        {
            self.progress.gap_reached = true;
        }

        // Goal capture (with balanced Dwell requirement when active).
        let captured = if is_dwell {
            self.dwell_ticks >= self.course.dwell_ticks
        } else {
            request.qualifies(snap.navigation_sample(self.facing))
        };
        if captured {
            if self.progress.crossings == 0 {
                self.progress.crossings = 1;
                self.progress.crossing_milli = 0;
                self.progress.crossing_cleared = 0;
                self.progress.gap_reached = false;
                self.dwell_ticks = 0;
                self.leg_start_x = pos.x;
                self.furthest_seg = 0;
            } else {
                self.progress.crossings = 2;
                self.progress.outcome = Some(ClockDuckOutcome::Exited);
            }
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

        // 1. Knockdown recovery: release until settled, then tap jump to stand up.
        if snap.needs_get_up() && !self.spaceling.is_swimming() {
            let ready = snap.grounded()
                && snap.settled_seconds >= self.spec.balance.settle_seconds
                && self.script_jump_cooldown == 0;
            if ready {
                self.script_jump_cooldown = 16;
                return SpacelingControls {
                    move_milli: 0,
                    jump: true,
                    grip: false,
                    tool: false,
                };
            }
            return SpacelingControls::default();
        }

        let pos = snap.motion.position;
        let vel = snap.motion.linear_velocity;

        // 2. Tier 4 Hand & Carry scripted driver.
        if let Some(cargo) = self.course.cargo {
            let crate_pos = self.cargo_position().unwrap_or(cargo.spawn);
            let (reachable, holding, _) = self.hand_state();
            if !holding {
                let dx = crate_pos.x - pos.x;
                if reachable && !self.prev_grip && self.script_grip_cooldown == 0 {
                    self.script_grip_cooldown = 12;
                    return SpacelingControls {
                        move_milli: 0,
                        jump: false,
                        grip: true,
                        tool: false,
                    };
                }
                let walk = if dx.abs() > 1.2 {
                    dx.signum() * 0.85
                } else if dx.abs() > 0.30 {
                    dx.signum() * 0.35
                } else {
                    dx.signum() * 0.12
                };
                return SpacelingControls {
                    move_milli: (walk * 1000.0).round() as i16,
                    jump: false,
                    grip: false,
                    tool: false,
                };
            }
            // Holding crate: pull or push smoothly toward drop zone.
            let dx = cargo.drop_zone.x - crate_pos.x;
            let walk = (dx / 1.0).clamp(-0.9, 0.9);
            return SpacelingControls {
                move_milli: (walk * 1000.0).round() as i16,
                jump: false,
                grip: false,
                tool: false,
            };
        }

        let goal = self.goal();
        let dx = goal.x - pos.x;
        let dir = if dx >= 0.0 { 1.0_f32 } else { -1.0 };

        // 3. Balanced Dwell stop when inside the goal capture zone.
        if self.goal_is_dwell() && pos.distance_to(goal) <= GOAL_CAPTURE_RADIUS && snap.grounded() {
            let trim = if dx.abs() > 0.35 {
                (dx / 1.5).clamp(-0.30, 0.30)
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

        // 4. Water swimming & bank exit (T3 real water basin).
        if self.spaceling.is_swimming() {
            let bank_x = if let Some(w) = self.course.water {
                if dir > 0.0 { w.x1 } else { w.x0 }
            } else {
                goal.x
            };
            let dist_to_bank = (bank_x - pos.x) * dir;
            let on_shelf = dist_to_bank < 1.15;
            let kick = if snap.grounded() {
                // Fresh jump press off the wading shelf onto the dry bank.
                !self.controls.jump && self.script_jump_cooldown == 0
            } else if vel.y > 0.0 && self.controls.jump {
                // Hold Jump through ascent so early-release cut doesn't truncate the bank jump.
                true
            } else if self.spaceling.jetpack().is_some() && on_shelf && !self.visor_submerged {
                // Surface jetpack liftoff directly onto the dry bank.
                true
            } else if on_shelf {
                // Ease kick over the wading shelf so boots touch down for a jump.
                self.visor_submerged
            } else {
                // Open water: kick to keep visor clear and feet above the wading lip.
                self.visor_submerged || self.submerged_fraction > 0.55
            };
            if kick && snap.grounded() {
                self.script_jump_cooldown = 4;
            }
            return SpacelingControls {
                move_milli: (dir * 1000.0) as i16,
                jump: kick,
                grip: false,
                tool: false,
            };
        }

        // 5. Recharge unified energy before big chasms or when depleted.
        let energy = self.spaceling.energy();
        if snap.grounded() {
            if self.script_recharging {
                let target = if self.spaceling.jetpack().is_some() {
                    0.95
                } else {
                    0.60
                };
                if energy >= target {
                    self.script_recharging = false;
                } else {
                    return SpacelingControls::default();
                }
            } else if self.spaceling.jetpack().is_some()
                && energy < 0.85
                && let Some((dist, width, next_y)) = self.course.next_gap_ahead(pos.x, dir)
                && dist > 1.0
                && dist < 6.5
                && (width > 3.2 || next_y > pos.y + 0.8)
            {
                self.script_recharging = true;
                return SpacelingControls::default();
            } else if energy < 0.25 {
                self.script_recharging = true;
                return SpacelingControls::default();
            }
        }

        let mut walk_milli = (dir * 1000.0) as i16;
        let mut jump = false;
        let overhang_cap = self.course.lowest_overhang_in(
            (pos.x - 0.8).min(pos.x + 1.8 * dir),
            (pos.x + 0.8).max(pos.x + 1.8 * dir),
        );

        if snap.grounded() {
            let feet_y = pos.y - self.spec.half_height();
            let mut need_jump = false;
            if let Some((dist, width, next_y)) = self.course.next_gap_ahead(pos.x, dir) {
                let takeoff = if width > 3.5 { 0.85 } else { 0.72 };
                let step_up = next_y > feet_y + 0.12;
                // Do not jump off into a water basin intentionally unless crossing a dry pit.
                let stepping_into_water =
                    self.course.water.is_some() && next_y < feet_y - 0.15 && width < 0.2;
                if !stepping_into_water
                    && ((width > 0.3 && dist <= takeoff) || (step_up && dist <= 1.25))
                {
                    need_jump = true;
                }
            }
            if let Some((dist, _)) = self.course.next_boulder_ahead(pos.x, feet_y, dir)
                && dist <= 0.90
            {
                need_jump = true;
            }
            if need_jump && !self.controls.jump && self.script_jump_cooldown == 0 {
                jump = true;
                self.script_jump_cooldown = 4;
            }
            // Slow gently when approaching a Dwell zone.
            if self.goal_is_dwell() && dx.abs() < 2.2 {
                walk_milli = ((dx / 2.2).clamp(-1.0, 1.0) * 650.0).round() as i16;
            }
        } else if self.spaceling.jetpack().is_none() {
            let head_clear =
                overhang_cap.is_none_or(|oh_y| pos.y + self.spec.half_height() < oh_y - 0.45);
            if vel.y > 0.0 && self.progress.tick > 5 && head_clear {
                jump = true;
            }
        } else if let Some(pack) = self.spaceling.jetpack()
            && pack.charge > 0.04
            && self.progress.tick > 5
        {
            let mut target_y = goal.y;
            for seg in &self.course.segments {
                let ahead = if dir > 0.0 {
                    seg.x1 > pos.x - 0.5 && seg.x0 < pos.x + 8.0
                } else {
                    seg.x0 < pos.x + 0.5 && seg.x1 > pos.x - 8.0
                };
                if ahead && seg.top_y + 1.15 > target_y {
                    target_y = seg.top_y + 1.15;
                }
            }
            for b in &self.course.boulders {
                let ahead = if dir > 0.0 {
                    b.x1 > pos.x - 0.5 && b.x0 < pos.x + 6.0
                } else {
                    b.x0 < pos.x + 0.5 && b.x1 > pos.x - 6.0
                };
                if ahead && b.top_y + 0.95 > target_y {
                    target_y = b.top_y + 0.95;
                }
            }
            if let Some(oh_y) = overhang_cap {
                target_y = target_y.min(oh_y - self.spec.half_height() - 0.40);
            }
            let over_gap = self.course.segment_at(pos.x).is_none();
            let need_lift = (pos.y < target_y && vel.y < 3.5) || (over_gap && vel.y < 0.8);
            let head_clear =
                overhang_cap.is_none_or(|oh_y| pos.y + self.spec.half_height() < oh_y - 0.35);
            if need_lift && head_clear {
                jump = true;
            }
            if dx.abs() < 1.4 {
                walk_milli = ((dx / 1.4).clamp(-1.0, 1.0) * 500.0).round() as i16;
            }
        }

        SpacelingControls {
            move_milli: walk_milli,
            jump,
            grip: false,
            tool: false,
        }
    }
}

fn add_static_box(physics: &mut PhysicsWorld, id: PhysicsId, center: Vec2, half: Vec2) {
    let mut collider = ColliderSpec::cuboid(
        ColliderId::new(id, ColliderRole::PRIMARY, 0),
        half.x,
        half.y,
    );
    collider.friction = 0.7;
    assert!(physics.insert_body(
        BodyId::new(id, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: center,
            ..Default::default()
        },
        &[collider],
    ));
}
