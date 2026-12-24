//! Seeded flat-course Spaceling training episodes using Spacewars' canonical
//! `engine_rapier::spaceling` physics and shared `PolarSensor` creature senses.

use std::sync::Arc;

use engine_common::{
    ClockDuckOutcome, RenderFrame, SpacelingCoursePattern, brain_controls::CreatureControls,
};
use engine_core::Vec2;
use engine_rapier::{
    SURFACE_GRAVITY,
    navigation::{ArrivalCriteria, NavigationGoal},
    spaceling::{
        SpacelingAssembly, SpacelingBalance, SpacelingControl, SpacelingSpec, turn_with_walk,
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
use serde::{Deserialize, Serialize};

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
const WALL_ENTITY_LEFT: PhysicsId = PhysicsId::new(10);
const WALL_ENTITY_RIGHT: PhysicsId = PhysicsId::new(11);
const CEILING_ENTITY: PhysicsId = PhysicsId::new(12);
/// Horizontal/vertical capture radius for reaching the far beacon or exit portal, m.
const GOAL_CAPTURE_RADIUS: f32 = 1.15;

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
    /// `0` outbound, `1` far beacon reached (return leg), `2` exited.
    pub crossings: u32,
    /// Monotonic horizontal progress toward the active leg's goal (`0..=1000`).
    pub crossing_milli: u32,
    /// Total gaps/obstacles cleared across both legs.
    pub cleared: u32,
    /// Segments/obstacles cleared on the current leg (resets on leg switch).
    pub crossing_cleared: u32,
    /// True once the spaceling has approached the next gap/obstacle on this leg.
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
}

pub struct SpacelingEpisode {
    pub(super) case: SpacelingCase,
    pub(super) course: FlatCourse,
    pub(super) spec: SpacelingSpec,
    driver: SpacelingDriver,
    pub(super) physics: PhysicsWorld,
    pub(super) spaceling: SpacelingAssembly,
    pub(super) progress: SpacelingProgress,
    controls: CreatureControls,
    pub(super) facing: f32,
    pub(super) gait_phase: f32,
    was_grounded: bool,
    leg_start_x: f32,
    furthest_seg: usize,
    shoves_fired: Vec<bool>,
    pub(super) last_shove: Option<(u64, Vec2, f32)>,
    script_jump_cooldown: u8,
    script_recharging: bool,
}

impl SpacelingEpisode {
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

        let mut spaceling =
            SpacelingAssembly::insert(&mut physics, SPACELING_BODY_ID, course.spawn, 0.0, spec)
                .ok_or("failed to spawn spaceling")?;
        if course.jetpack {
            spaceling.equip_jetpack(1.0);
        }
        // Settle onto the starting deck so grounded contacts are active on tick 0.
        for _ in 0..4 {
            physics.step(DT);
        }

        let facing = if course.entrance_right { -1.0 } else { 1.0 };
        let shoves_fired = vec![false; course.shoves.len()];

        Ok(Self {
            case,
            course,
            spec,
            driver,
            physics,
            spaceling,
            progress: SpacelingProgress::default(),
            controls: CreatureControls::default(),
            facing,
            gait_phase: 0.0,
            was_grounded: true,
            leg_start_x: if case.entrance_right { 12.2 } else { -12.2 },
            furthest_seg: 0,
            shoves_fired,
            last_shove: None,
            script_jump_cooldown: 0,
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
        if self.progress.crossings == 0 {
            self.course.waypoint
        } else {
            self.course.exit
        }
    }

    /// A crossing requires entering the capture circle, at any speed.
    pub fn navigation_goal(&self) -> NavigationGoal {
        let position = self.goal();
        let velocity = Vec2::ZERO;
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
        let mut landmarks = [CreatureLandmark {
            kind: ObjectKind::ClockEntrance,
            position: self.course.entrance,
            velocity: Vec2::ZERO,
            radius: 0.75,
        }; 2];
        let mut landmark_count = 1usize;
        if self.progress.crossings >= 1 {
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
            |_id| ObjectKind::OtherSolid,
            out,
        )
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
        render::render_episode(self)
    }

    pub fn step(&mut self, external: CreatureControls) -> SpacelingProgress {
        if self.progress.outcome.is_some() {
            return self.progress;
        }
        let applied = match self.driver {
            SpacelingDriver::External => CreatureControls {
                move_milli: external.move_milli.clamp(-1000, 1000),
                jump: external.jump,
                run: false,
                dive: false,
            },
            SpacelingDriver::Scripted => self.scripted_controls(),
        };
        self.controls = applied;

        let walk = f32::from(applied.move_milli) / 1000.0;
        turn_with_walk(&mut self.facing, walk);

        // Apply seeded Tier 3 shove impulse once when safely grounded on the target segment.
        self.maybe_apply_shove();

        let _ = self.spaceling.apply_control(
            &mut self.physics,
            SpacelingControl {
                walk,
                jump_held: applied.jump,
            },
            GRAVITY,
            DT,
        );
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
            // Verify safe clearance from segment cliff edges so knockdown is recoverable.
            let Some(seg_idx) = self.course.segment_at(pos.x) else {
                continue;
            };
            let seg = self.course.segments[seg_idx];
            if pos.x - seg.x0 < 1.2 || seg.x1 - pos.x < 1.2 {
                continue;
            }
            let mass = self.physics.body_mass(self.spaceling.body()).unwrap_or(1.0);
            // Off-center lateral + upward impulse at the top of the capsule exceeds
            // knockdown_angular_speed (~33 rad/s) while keeping lateral travel compact.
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
        if pos.y < FALL_Y {
            self.progress.outcome = Some(ClockDuckOutcome::Fell);
            return;
        }
        let request = self.navigation_goal();
        let goal = request.position;
        let leg_dir = (goal.x - self.leg_start_x).signum();
        let leg_span = (goal.x - self.leg_start_x).abs().max(1.0);
        let frac = (((pos.x - self.leg_start_x) * leg_dir) / leg_span).clamp(0.0, 1.0);
        let milli = (frac * 1000.0).round() as u32;
        if milli > self.progress.crossing_milli {
            self.progress.crossing_milli = milli;
        }

        // Track segment advances (gaps/steps cleared) on the active leg.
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

        // Check goal / exit capture.
        if request.qualifies(snap.navigation_sample(self.facing)) {
            if self.progress.crossings == 0 {
                self.progress.crossings = 1;
                self.progress.crossing_milli = 0;
                self.progress.crossing_cleared = 0;
                self.progress.gap_reached = false;
                self.leg_start_x = pos.x;
                self.furthest_seg = 0;
            } else {
                self.progress.crossings = 2;
                self.progress.outcome = Some(ClockDuckOutcome::Exited);
            }
        }
    }

    fn scripted_controls(&mut self) -> CreatureControls {
        let Some(snap) = self.spaceling.snapshot(&self.physics) else {
            return CreatureControls::default();
        };
        if self.script_jump_cooldown > 0 {
            self.script_jump_cooldown -= 1;
        }

        // 1. Knockdown recovery: release until settled, then tap jump to stand up.
        if snap.needs_get_up() {
            let ready = snap.grounded()
                && snap.settled_seconds >= self.spec.balance.settle_seconds
                && self.script_jump_cooldown == 0;
            if ready {
                self.script_jump_cooldown = 16;
                return CreatureControls {
                    move_milli: 0,
                    jump: true,
                    run: false,
                    dive: false,
                };
            }
            return CreatureControls::default();
        }

        let pos = snap.motion.position;
        let vel = snap.motion.linear_velocity;
        let goal = self.goal();
        let dx = goal.x - pos.x;
        let dir = if dx >= 0.0 { 1.0_f32 } else { -1.0 };

        // 2. Pause briefly on ground to recharge unified energy before big gaps
        //    (jetpack chasms) or when too depleted for a full-strength jump.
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
                    return CreatureControls::default();
                }
            } else if self.spaceling.jetpack().is_some()
                && energy < 0.85
                && let Some((dist, width, next_y)) = self.course.next_gap_ahead(pos.x, dir)
                && dist > 1.0
                && dist < 6.5
                && (width > 3.2 || next_y > pos.y + 0.8)
            {
                self.script_recharging = true;
                return CreatureControls::default();
            } else if energy < 0.25 {
                self.script_recharging = true;
                return CreatureControls::default();
            }
        }

        let mut walk_milli = (dir * 1000.0) as i16;
        let mut jump = false;

        if snap.grounded() {
            let feet_y = pos.y - self.spec.half_height();
            let mut need_jump = false;
            // Jump before any gap or upward step ahead.
            if let Some((dist, width, next_y)) = self.course.next_gap_ahead(pos.x, dir) {
                let takeoff = if width > 3.5 { 0.85 } else { 0.72 };
                let step_up = next_y > feet_y + 0.12;
                if (width > 0.3 && dist <= takeoff) || (step_up && dist <= 1.25) {
                    need_jump = true;
                }
            }
            // Jump over any boulder in the way.
            if let Some((dist, _)) = self.course.next_boulder_ahead(pos.x, feet_y, dir)
                && dist <= 0.90
            {
                need_jump = true;
            }
            // Fresh rising edge only (release when cooldown > 0 or previous jump held).
            if need_jump && !self.controls.jump && self.script_jump_cooldown == 0 {
                jump = true;
                self.script_jump_cooldown = 4;
            }
        } else if self.spaceling.jetpack().is_none() {
            // Without a jetpack, hold Jump through ascent so gap/boulder jumps
            // reach full ballistic height instead of cutting short.
            if vel.y > 0.0 && self.progress.tick > 5 {
                jump = true;
            }
        } else if let Some(pack) = self.spaceling.jetpack()
            && pack.charge > 0.04
            && (self.progress.tick > 5)
        {
            // Determine the clearance altitude needed to clear upcoming ledges and boulders.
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
            let over_gap = self.course.segment_at(pos.x).is_none();
            let need_lift = (pos.y < target_y && vel.y < 3.5) || (over_gap && vel.y < 0.8);
            if need_lift {
                jump = true;
            }
            // Slow slightly when hovering over the destination deck so we land cleanly.
            if dx.abs() < 1.2 {
                walk_milli = ((dx / 1.2).clamp(-1.0, 1.0) * 600.0) as i16;
            }
        }

        CreatureControls {
            move_milli: walk_milli,
            jump,
            run: false,
            dive: false,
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
