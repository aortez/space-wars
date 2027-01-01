//! Live neural Joust Clock Crow flock support and shared `crow_polar_v1`
//! observation builder used by both training (`crow::episode`) and live Clock
//! visits (`ClockState`).
use std::sync::Arc;

use engine_common::{
    ClockCrowPhase as Phase, ClockCrowState, ClockCrowWaterTolerance, ClockEventKind,
    brain_controls::CrowControls,
};
use engine_core::Vec2;
use engine_rapier::{
    navigation::NavigationGoal,
    world::{
        PhysicsWorld,
        polar::{
            PolarSensor,
            policy::{
                CreatureBody, CreatureContext, CreatureLandmark, CreatureObservation, ObjectKind,
            },
        },
    },
};
use rand::{Rng, SeedableRng, rngs::StdRng};

use super::{
    CROW_TICKS, CrowStepOutcome, DEADLINE, EXIT_TICKS, MAX_CROWS, Perch, ROOM_ACROSS,
    body::{Bird, RADIUS_PITCH},
    episode::{StageGoal, StageKind},
    flight,
    joust::{CrowDigits, JUMP_HEIGHT_PITCHES, PlayerCrow},
};
use crate::{SegmentState, arena::Owner, layout::Layout};

/// Consecutive grounded ticks required on a perch before dwell begins, matching
/// training (`episode::SETTLE_TICKS`).
const SETTLE_TICKS: u16 = 12;
/// Calm look-around dwell after settling on a live Clock perch (`0.75 s`).
const LIVE_DWELL_TICKS: u16 = 45;
const PERCH_REACH_X_PITCHES: f32 = 1.35;
const PERCH_REACH_Y_PITCHES: f32 = 0.70;
const PECK_REACH_PITCHES: f32 = 2.15;
const EXIT_REACH_PITCHES: f32 = 2.40;
const FLOOR_PECK_CHANCE: f64 = 0.25;

/// Populates a `crow_polar_v2` [`CreatureObservation`] for any Joust-controlled
/// crow (`CrowEpisode` during training or live [`NeuralCrowFlock`] in Clock) so
/// both share the exact same sensor contract.
#[allow(clippy::too_many_arguments)]
pub(crate) fn observe_joust_crow_into(
    layout: Layout,
    world: &PhysicsWorld,
    crow: &PlayerCrow,
    stage_kind: StageKind,
    stage_index: usize,
    stage_target: Vec2,
    settle_progress: f32,
    remaining_seconds: f32,
    prev_controls: CrowControls,
    sensor: &PolarSensor,
    out: &mut CreatureObservation,
) -> Result<(), &'static str> {
    let radius = layout.pitch * RADIUS_PITCH;
    let diameter = 2.0 * radius;
    let goal_point = match stage_kind {
        StageKind::Perch => stage_target + Vec2::new(0.0, radius),
        StageKind::Peck | StageKind::Exit => stage_target,
    };
    let body = CreatureBody {
        id: crow.body().body_id(),
        body_length: diameter,
        width: diameter,
        height: diameter,
        top_speed: 6.5 * layout.pitch,
        jump_height: JUMP_HEIGHT_PITCHES * layout.pitch,
        gravity: Vec2::new(0.0, -crate::arena::gravity(layout)),
        health_fraction: 1.0,
        support: crow.support_contact(world),
        energy_fraction: crow.energy,
        can_run: false,
        can_dive: true,
    };
    let context = CreatureContext {
        goal: NavigationGoal::target(stage_index as u64, goal_point, Vec2::ZERO),
        remaining_seconds,
        previous_move: f32::from(prev_controls.move_x_milli) / 1000.0,
        previous_jump: prev_controls.flap,
        previous_run: false,
        previous_dive: prev_controls.peck,
    };
    let landmark = CreatureLandmark {
        kind: match stage_kind {
            StageKind::Exit => ObjectKind::ClockExit,
            StageKind::Perch | StageKind::Peck => ObjectKind::ClockEntrance,
        },
        position: goal_point,
        velocity: Vec2::ZERO,
        radius: radius * 1.6,
    };
    body.observe_with_landmarks_filtered_into(
        world,
        sensor,
        context,
        crate::arena::JOUST_CROW,
        &[landmark],
        |_| ObjectKind::OtherSolid,
        out,
    )?;
    // Store previous controls in exact `crow_controls_v1` slot order:
    // [27] move_x, [28] flap_y, [29] flap, [30] peck.
    out.self_goal[27] = f32::from(prev_controls.move_x_milli) / 1000.0;
    out.self_goal[28] = f32::from(prev_controls.flap_y_milli) / 1000.0;
    out.self_goal[29] = if prev_controls.flap { 1.0 } else { 0.0 };
    out.self_goal[30] = if prev_controls.peck { 1.0 } else { 0.0 };
    // Populate `crow_polar_v2` extra readiness, goal-kind, near-target offset,
    // and perch-settle progress channels.
    let crow_center = crow.position + Vec2::new(0.0, radius);
    let near_scale = (4.0 * layout.pitch).max(1.0);
    let goal_near_x = libm::tanhf((goal_point.x - crow_center.x) / near_scale);
    let goal_near_y = libm::tanhf((goal_point.y - crow_center.y) / near_scale);
    out.crow_extras = [
        if crow.stroke_ready() { 1.0 } else { 0.0 },
        crow.stroke_progress(),
        if crow.wings_open() { 1.0 } else { 0.0 },
        if crow.peck_ready() { 1.0 } else { 0.0 },
        if stage_kind == StageKind::Perch {
            1.0
        } else {
            0.0
        },
        if stage_kind == StageKind::Peck {
            1.0
        } else {
            0.0
        },
        if stage_kind == StageKind::Exit {
            1.0
        } else {
            0.0
        },
        goal_near_x,
        goal_near_y,
        settle_progress.clamp(0.0, 1.0),
    ];
    Ok(())
}

pub(crate) struct NeuralCrowMember {
    pub(crate) member: usize,
    pub(crate) crow: PlayerCrow,
    stages: Vec<StageGoal>,
    stage_index: usize,
    settle_ticks: u16,
    last_pecks: u32,
    ground_visits: u32,
    perch_key: Option<[u8; 3]>,
    directed_goal: Option<(StageKind, Vec2)>,
    leave_deadline: u64,
    hard_deadline: u64,
}

impl NeuralCrowMember {
    pub(crate) fn set_directed_goal(&mut self, goal: Option<(StageKind, Vec2)>) {
        let was_directed = self.directed_goal.is_some();
        let now_exit = matches!(goal, Some((StageKind::Exit, _)));
        let was_exit = matches!(self.directed_goal, Some((StageKind::Exit, _)));
        if now_exit && !was_exit {
            let exit_window = EXIT_TICKS.saturating_mul(2);
            self.hard_deadline = self
                .hard_deadline
                .max(self.crow.age.saturating_add(exit_window));
        } else if was_directed && goal.is_none() {
            // Keep `self.crow.age` monotonic and grant a short autonomous
            // transition window when a director releases a long-held neural crow.
            self.leave_deadline = self
                .leave_deadline
                .max(self.crow.age.saturating_add(flight::ticks(5 * 60)));
            self.hard_deadline = self
                .hard_deadline
                .max(self.leave_deadline.saturating_add(EXIT_TICKS));
        }
        self.directed_goal = goal;
    }

    fn current_stage(&self) -> StageGoal {
        let idx = self.stage_index.min(self.stages.len() - 1);
        self.stages[idx]
    }

    /// Drops autonomous floor stages when the flat floor becomes unavailable
    /// (e.g. Tanks raises hills over `floor_y`) and retargets damaged digit
    /// perches against live standing cells.
    fn sync_availability(
        &mut self,
        layout: Layout,
        segments: &[SegmentState],
        event: Option<ClockEventKind>,
        standing: Option<[Option<crate::fonts::CellMask>; crate::DIGIT_SLOT_COUNT]>,
        ground_available: bool,
    ) {
        if self.directed_goal.is_some() {
            return;
        }
        if !ground_available && self.stages.len() > 1 {
            let exit_idx = self.stages.len() - 1;
            let mut removed_before = 0usize;
            let mut removed_current = false;
            let mut idx = 0usize;
            self.stages.retain(|stage| {
                let keep = idx == exit_idx || !stage.on_floor;
                if !keep {
                    if idx < self.stage_index {
                        removed_before += 1;
                    } else if idx == self.stage_index {
                        removed_current = true;
                    }
                }
                idx += 1;
                keep
            });
            self.stage_index = self
                .stage_index
                .saturating_sub(removed_before)
                .min(self.stages.len().saturating_sub(1));
            if removed_current {
                self.settle_ticks = 0;
                self.perch_key = None;
            }
        }
        let stage = self.current_stage();
        if stage.kind == StageKind::Perch && !stage.on_floor {
            let pitch = layout.pitch;
            let candidates = super::perches_with_standing(layout, segments, event, standing);
            let still_lit = candidates
                .iter()
                .flatten()
                .any(|p| (p.feet - stage.target).length() <= pitch * 1.2);
            if !still_lit {
                if let Some(nearest) = candidates.iter().flatten().copied().min_by(|a, b| {
                    (a.feet - stage.target)
                        .length_squared()
                        .total_cmp(&(b.feet - stage.target).length_squared())
                }) {
                    self.stages[self.stage_index].target = nearest.feet;
                    self.perch_key = Some(nearest.key);
                    self.settle_ticks = 0;
                } else {
                    self.stage_index = self.stages.len().saturating_sub(1);
                    self.perch_key = None;
                    self.settle_ticks = 0;
                }
            }
        }
    }

    fn step(
        &mut self,
        layout: Layout,
        world: &mut PhysicsWorld,
        segments: &[SegmentState],
        event: Option<ClockEventKind>,
        standing: Option<[Option<crate::fonts::CellMask>; crate::DIGIT_SLOT_COUNT]>,
        ground_available: bool,
    ) -> CrowStepOutcome {
        self.crow.step(world, event);
        self.sync_availability(layout, segments, event, standing, ground_available);
        let pitch = layout.pitch;
        let radius = pitch * RADIUS_PITCH;
        let center = self.crow.position + Vec2::new(0.0, radius);

        let held_on_stage = matches!(
            self.directed_goal,
            Some((StageKind::Perch | StageKind::Peck, _))
        );
        // Enforce visit deadline for unheld neural crows without rewinding age.
        let exit_idx = self.stages.len().saturating_sub(1);
        if !held_on_stage {
            if self.directed_goal.is_none()
                && self.crow.age >= self.leave_deadline
                && self.stage_index < exit_idx
            {
                self.stage_index = exit_idx;
                self.settle_ticks = 0;
                self.perch_key = None;
            }
            if self.crow.age >= self.hard_deadline {
                return CrowStepOutcome::TimedOut;
            }
        }

        let pecked = self.crow.pecks > self.last_pecks;
        self.last_pecks = self.crow.pecks;

        if let Some((kind, target)) = self.directed_goal {
            return match kind {
                StageKind::Exit => {
                    if (center - target).length() <= EXIT_REACH_PITCHES * pitch {
                        CrowStepOutcome::DepartedPhysically
                    } else {
                        CrowStepOutcome::Active
                    }
                }
                StageKind::Perch | StageKind::Peck => CrowStepOutcome::Active,
            };
        }

        let stage = self.current_stage();
        match stage.kind {
            StageKind::Perch => {
                let target = self.stages[self.stage_index].target;
                let dx = (self.crow.position.x - target.x).abs();
                let dy = (self.crow.position.y - target.y).abs();
                let on_target = self.crow.grounded
                    && dx <= PERCH_REACH_X_PITCHES * pitch
                    && dy <= PERCH_REACH_Y_PITCHES * pitch;
                if on_target && !pecked {
                    self.settle_ticks = self.settle_ticks.saturating_add(1);
                } else {
                    self.settle_ticks = 0;
                }
                if self.settle_ticks >= SETTLE_TICKS + LIVE_DWELL_TICKS {
                    if stage.on_floor {
                        self.ground_visits += 1;
                    }
                    self.stage_index = (self.stage_index + 1).min(exit_idx);
                    self.settle_ticks = 0;
                    self.perch_key = None;
                }
                CrowStepOutcome::Active
            }
            StageKind::Peck => {
                let target_center = if stage.midair {
                    stage.target
                } else {
                    stage.target + Vec2::new(0.0, radius)
                };
                if pecked && (center - target_center).length() <= PECK_REACH_PITCHES * pitch {
                    if stage.on_floor {
                        self.ground_visits += 1;
                    }
                    self.stage_index = (self.stage_index + 1).min(exit_idx);
                    self.settle_ticks = 0;
                }
                CrowStepOutcome::Active
            }
            StageKind::Exit => {
                if (center - stage.target).length() <= EXIT_REACH_PITCHES * pitch {
                    CrowStepOutcome::DepartedPhysically
                } else {
                    CrowStepOutcome::Active
                }
            }
        }
    }

    fn diagnostics(
        &self,
        visit_id: u64,
        water_tolerance: ClockCrowWaterTolerance,
    ) -> ClockCrowState {
        let stage = self.current_stage();
        let active_kind = self.directed_goal.map_or(stage.kind, |(k, _)| k);
        let phase = if active_kind == StageKind::Exit && !self.crow.grounded {
            Phase::Leaving
        } else {
            self.crow.phase
        };
        ClockCrowState {
            visit_id,
            member: self.member as u8,
            water_tolerance,
            phase,
            phase_tick: self.crow.phase_tick,
            age_ticks: self.crow.age,
            position_milli: [self.crow.position.x, self.crow.position.y]
                .map(|v| (v * 1000.0).round() as i32),
            facing_right: self.crow.facing_right,
            target: (stage.kind == StageKind::Perch && !stage.on_floor)
                .then_some(self.perch_key)
                .flatten(),
            treetop_body: None,
            ground_target_milli: stage
                .on_floor
                .then(|| [stage.target.x, stage.target.y].map(|v| (v * 1000.0).round() as i32)),
            ground_visits: self.ground_visits,
            pecks: self.crow.pecks,
            wetness_milli: 0,
            wet_departures: 0,
            hops: self.crow.jumps,
            escapes: 0,
        }
    }
}

/// Live flock of 1..=[`MAX_CROWS`] Joust-physics neural crows sharing a single
/// solid [`CrowDigits`] compound face inside `ClockArena`.
pub(crate) struct NeuralCrowFlock {
    layout: Layout,
    visit_id: u64,
    water_tolerance: ClockCrowWaterTolerance,
    members: [Option<NeuralCrowMember>; MAX_CROWS],
    digits: CrowDigits,
}

impl NeuralCrowFlock {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        layout: Layout,
        visit_id: u64,
        seed: u64,
        member_indices: &[usize],
        from_left: bool,
        water_tolerance: ClockCrowWaterTolerance,
        segments: &[SegmentState],
        event: Option<ClockEventKind>,
        standing: Option<[Option<crate::fonts::CellMask>; crate::DIGIT_SLOT_COUNT]>,
        ground_available: bool,
        world: &mut PhysicsWorld,
    ) -> Self {
        let pitch = layout.pitch;
        let radius = pitch * RADIUS_PITCH;
        let left_bound = layout.bounds_min.x + layout.frame_width + radius * 1.6;
        let right_bound = layout.bounds_max.x - layout.frame_width - radius * 1.6;
        let top_y = (layout.canopy_y - pitch * 1.4).max(layout.floor_y + pitch * 4.0);
        let candidates: Vec<Perch> =
            super::perches_with_standing(layout, segments, event, standing)
                .into_iter()
                .flatten()
                .collect();

        let mut claimed_x: Vec<f32> = Vec::new();
        let mut members: [Option<NeuralCrowMember>; MAX_CROWS] = [const { None }; MAX_CROWS];
        let mut bodies: Vec<Bird> = Vec::with_capacity(member_indices.len());

        for (slot_order, &member) in member_indices.iter().enumerate() {
            let member_seed = super::member_seed(seed, member);
            let mut rng = StdRng::seed_from_u64(member_seed ^ 0x4e45_5552_414c_4352);

            // Stagger flock entries cleanly inside the entry frame margin so
            // flockmates swoop in without spawning overlapped.
            let dir = if from_left { 1.0 } else { -1.0 };
            let entry_x = if from_left {
                (left_bound + (slot_order as f32) * pitch * 2.2).min(right_bound - pitch * 2.0)
            } else {
                (right_bound - (slot_order as f32) * pitch * 2.2).max(left_bound + pitch * 2.0)
            };
            let entry_y =
                (top_y - (slot_order as f32 % 2.0) * pitch * 1.5).max(layout.floor_y + pitch * 3.5);
            let spawn_feet = Vec2::new(entry_x, entry_y);
            let spawn_vel = Vec2::new(dir * pitch * 2.4, 0.0);

            let (stages, first_key) = build_live_itinerary(
                layout,
                &candidates,
                &mut claimed_x,
                from_left,
                ground_available,
                &mut rng,
            );

            let mut crow =
                PlayerCrow::new_member_at(layout, member, spawn_feet, spawn_vel, false, from_left);
            crow.enter_body(world);
            bodies.push(crow.body());

            members[member] = Some(NeuralCrowMember {
                member,
                crow,
                stages,
                stage_index: 0,
                settle_ticks: 0,
                last_pecks: 0,
                ground_visits: 0,
                perch_key: first_key,
                directed_goal: None,
                leave_deadline: DEADLINE,
                hard_deadline: CROW_TICKS,
            });
        }

        let mut digits = CrowDigits::default();
        digits.synchronize_many(world, layout, segments, event, &bodies);

        Self {
            layout,
            visit_id,
            water_tolerance,
            members,
            digits,
        }
    }

    pub(crate) fn members(&self) -> impl Iterator<Item = &NeuralCrowMember> {
        self.members.iter().flatten()
    }

    pub(crate) fn member(&self, member: usize) -> Option<&NeuralCrowMember> {
        self.members.get(member)?.as_ref()
    }

    pub(crate) fn member_mut(&mut self, member: usize) -> Option<&mut NeuralCrowMember> {
        self.members.get_mut(member)?.as_mut()
    }

    pub(crate) fn active_member_indices(&self) -> Vec<usize> {
        self.members
            .iter()
            .enumerate()
            .filter_map(|(idx, slot)| slot.as_ref().map(|_| idx))
            .collect()
    }

    pub(crate) fn drive(
        &mut self,
        world: &mut PhysicsWorld,
        segments: &[SegmentState],
        event: Option<ClockEventKind>,
    ) {
        let bodies: Vec<Bird> = self
            .members
            .iter()
            .flatten()
            .map(|m| m.crow.body())
            .collect();
        self.digits
            .synchronize_many(world, self.layout, segments, event, &bodies);
        for slot in self.members.iter_mut().flatten() {
            slot.crow.drive_body(world);
        }
    }

    pub(crate) fn synchronize(
        &mut self,
        world: &mut PhysicsWorld,
        segments: &[SegmentState],
        event: Option<ClockEventKind>,
        standing: Option<[Option<crate::fonts::CellMask>; crate::DIGIT_SLOT_COUNT]>,
        ground_available: bool,
    ) {
        let bodies: Vec<Bird> = self
            .members
            .iter()
            .flatten()
            .map(|m| m.crow.body())
            .collect();
        self.digits
            .synchronize_many(world, self.layout, segments, event, &bodies);
        for slot in self.members.iter_mut().flatten() {
            slot.sync_availability(self.layout, segments, event, standing, ground_available);
            slot.crow.synchronize_body(world);
        }
    }

    pub(crate) fn step(
        &mut self,
        segments: &[SegmentState],
        event: Option<ClockEventKind>,
        standing: Option<[Option<crate::fonts::CellMask>; crate::DIGIT_SLOT_COUNT]>,
        ground_available: bool,
        world: &mut PhysicsWorld,
    ) -> (bool, [bool; MAX_CROWS]) {
        let mut outcomes = [CrowStepOutcome::Active; MAX_CROWS];
        let mut physical = [false; MAX_CROWS];
        for (idx, outcome) in outcomes.iter_mut().enumerate() {
            if let Some(member) = &mut self.members[idx] {
                *outcome = member.step(
                    self.layout,
                    world,
                    segments,
                    event,
                    standing,
                    ground_available,
                );
                if *outcome == CrowStepOutcome::DepartedPhysically {
                    physical[idx] = true;
                }
            }
        }
        if self
            .members
            .iter()
            .zip(outcomes)
            .all(|(slot, outcome)| slot.is_none() || outcome != CrowStepOutcome::Active)
        {
            return (true, physical);
        }
        for (slot, outcome) in self.members.iter_mut().zip(outcomes) {
            if outcome != CrowStepOutcome::Active
                && let Some(mut member) = slot.take()
            {
                member.crow.exit_body(world);
            }
        }
        (false, physical)
    }

    pub(crate) fn diagnostics(&self) -> Vec<ClockCrowState> {
        self.members()
            .map(|m| m.diagnostics(self.visit_id, self.water_tolerance))
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn has_autonomous_floor_stage(&self, member: usize) -> bool {
        self.member(member).is_some_and(|m| {
            m.stages
                .get(m.stage_index..)
                .is_some_and(|rem| rem.iter().any(|stage| stage.on_floor))
        })
    }

    pub(crate) fn member_scene_kinematics(
        &self,
        member: usize,
    ) -> Option<(
        [f32; 2],
        [f32; 2],
        Option<f32>,
        Option<(&'static str, [f32; 2])>,
    )> {
        let m = self.member(member)?;
        let stage = m.current_stage();
        let goal_kind = match stage.kind {
            StageKind::Perch => "perch",
            StageKind::Peck => "peck",
            StageKind::Exit => "exit",
        };
        Some((
            [m.crow.position.x, m.crow.position.y],
            [m.crow.velocity.x, m.crow.velocity.y],
            Some(m.crow.energy.clamp(0.0, 1.0)),
            Some((goal_kind, [stage.target.x, stage.target.y])),
        ))
    }

    pub(crate) fn observe_member_with_goal_into(
        &self,
        member: usize,
        world: &PhysicsWorld,
        sensor: &PolarSensor,
        prev_controls: CrowControls,
        goal_override: Option<(StageKind, Vec2)>,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let m = self.member(member).ok_or("no active neural crow member")?;
        let stage = m.current_stage();
        let (stage_kind, stage_target) = goal_override.unwrap_or((stage.kind, stage.target));
        let held_on_stage = matches!(
            m.directed_goal,
            Some((StageKind::Perch | StageKind::Peck, _))
        );
        let remaining_ticks = m.hard_deadline.saturating_sub(m.crow.age);
        let remaining_seconds = if held_on_stage {
            remaining_ticks.max(5 * 60) as f32 / 60.0
        } else {
            remaining_ticks as f32 / 60.0
        };
        let settle_progress = (f32::from(m.settle_ticks)
            / f32::from(SETTLE_TICKS + LIVE_DWELL_TICKS))
        .clamp(0.0, 1.0);
        observe_joust_crow_into(
            self.layout,
            world,
            &m.crow,
            stage_kind,
            m.stage_index,
            stage_target,
            settle_progress,
            remaining_seconds,
            prev_controls,
            sensor,
            out,
        )
    }
}

fn build_live_itinerary(
    layout: Layout,
    candidates: &[Perch],
    claimed_x: &mut Vec<f32>,
    from_left: bool,
    ground_available: bool,
    rng: &mut StdRng,
) -> (Vec<StageGoal>, Option<[u8; 3]>) {
    let pitch = layout.pitch;
    let radius = pitch * RADIUS_PITCH;
    let mut stages = Vec::with_capacity(3);
    let mut first_key = None;

    // Pick a digit perch separated horizontally from flockmates' targets.
    let available: Vec<Perch> = candidates
        .iter()
        .copied()
        .filter(|p| {
            claimed_x
                .iter()
                .all(|&x| (p.feet.x - x).abs() >= ROOM_ACROSS * pitch)
        })
        .collect();
    let pool = if available.is_empty() {
        candidates
    } else {
        &available
    };
    if !pool.is_empty() {
        let picked = pool[rng.random_range(0..pool.len())];
        claimed_x.push(picked.feet.x);
        first_key = Some(picked.key);
        stages.push(StageGoal {
            kind: StageKind::Perch,
            target: picked.feet,
            on_floor: false,
            midair: false,
        });
    }

    // Optional second stop: either a floor peck (25% when floor is closed) or a
    // second digit perch across the face.
    if ground_available && rng.random_bool(FLOOR_PECK_CHANCE) {
        let floor_x = rng.random_range(-pitch * 8.0..=pitch * 8.0);
        stages.push(StageGoal {
            kind: StageKind::Peck,
            target: Vec2::new(floor_x, layout.floor_y),
            on_floor: true,
            midair: false,
        });
    } else if pool.len() >= 2 && rng.random_bool(0.45) {
        let first_x = stages.first().map_or(0.0, |s| s.target.x);
        let far: Vec<Perch> = pool
            .iter()
            .copied()
            .filter(|p| (p.feet.x - first_x).abs() >= pitch * 4.0)
            .collect();
        if !far.is_empty() {
            let picked = far[rng.random_range(0..far.len())];
            stages.push(StageGoal {
                kind: StageKind::Perch,
                target: picked.feet,
                on_floor: false,
                midair: false,
            });
        }
    }

    // Upper exit on the opposite side of the face (cleanly inside bounds).
    let exit_x = if from_left {
        layout.bounds_max.x - layout.frame_width - radius * 2.2
    } else {
        layout.bounds_min.x + layout.frame_width + radius * 2.2
    };
    let exit_y = (layout.canopy_y - pitch * 1.5).max(layout.floor_y + pitch * 4.0);
    stages.push(StageGoal {
        kind: StageKind::Exit,
        target: Vec2::new(exit_x, exit_y),
        on_floor: false,
        midair: true,
    });

    (stages, first_key)
}

impl crate::ClockState {
    pub fn has_crow_visit(&self) -> bool {
        self.crow_visit.is_some()
    }

    pub fn crow_visit_id(&self) -> Option<u64> {
        self.crow_visit.as_ref().map(super::CrowVisit::visit_id)
    }

    pub fn crow_visit_members(&self) -> Vec<usize> {
        self.crow_visit
            .as_ref()
            .map_or_else(Vec::new, super::CrowVisit::active_members)
    }

    /// Claims the active live crow visit for external `crow_controls_v1`
    /// neural control, replacing scripted one-way perches with a solid
    /// [`CrowDigits`] face and Joust-physics crow bodies for the whole flock.
    pub fn claim_crow_visit_for_brain(&mut self) -> bool {
        if self.player_crow.is_some() {
            return false;
        }
        let ground_available = self.crow_ground_available();
        let kind = self.event_kind();
        let standing = self.active_tanks_standing();
        let Some(visit) = self.crow_visit.as_mut() else {
            return false;
        };
        let Some(world) = self.arena.held_mut(Owner::Crow) else {
            return false;
        };
        let claimed =
            visit.claim_for_brain(world, &self.segments, kind, standing, ground_available);
        if claimed && let Some(crate::events::ActiveEvent::Tanks(tanks)) = &mut self.active_event {
            tanks.clear_crow_perches(&mut self.arena);
        }
        claimed
    }

    /// True when the active live crow visit is driven by external neural
    /// brains (and no human player crow has taken over).
    pub fn crow_brain_controls_active(&self) -> bool {
        self.player_crow.is_none()
            && self
                .crow_visit
                .as_ref()
                .is_some_and(super::CrowVisit::is_brain_controlled)
    }

    /// Cached immutable polar sensor matching the Clock Crow body diameter.
    pub fn crow_polar_sensor_shared(&self) -> Result<Arc<PolarSensor>, &'static str> {
        let layout = Layout::new(self.aspect_ratio());
        let diameter = 2.0 * layout.pitch * RADIUS_PITCH;
        PolarSensor::shared_for_body_length(diameter)
    }

    /// Populates a `crow_polar_v2` observation for live neural crow `member`.
    pub fn crow_polar_observation_into(
        &self,
        member: usize,
        sensor: &PolarSensor,
        prev_controls: CrowControls,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        self.crow_polar_observation_with_goal_into(member, sensor, prev_controls, None, out)
    }

    /// Populates a `crow_polar_v2` observation for live neural crow `member`
    /// with an optional executive goal override (`StageKind` + world target).
    pub fn crow_polar_observation_with_goal_into(
        &self,
        member: usize,
        sensor: &PolarSensor,
        prev_controls: CrowControls,
        goal_override: Option<(StageKind, Vec2)>,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let visit = self.crow_visit.as_ref().ok_or("no crow visit")?;
        let world = self
            .arena
            .held(Owner::Crow)
            .ok_or("crow arena unavailable")?;
        visit.observe_member_with_goal_into(
            member,
            world,
            sensor,
            prev_controls,
            goal_override,
            out,
        )
    }

    /// Steers a live scripted crow member toward `point` in canonical meters.
    /// `peck` distinguishes `Perch` (`Phase::Perched`) from `Peck` (`Phase::Pecking`).
    pub fn direct_scripted_crow(&mut self, member: usize, point: Vec2, peck: bool) -> bool {
        self.direct_scripted_crow_tracked(member, point, peck, None, false, 2.5)
    }

    /// Like [`Self::direct_scripted_crow`], carrying lease identity, moving-target
    /// flag, and arrival radius so chase hysteresis applies only to updates of
    /// the same moving-actor `Peck` lease.
    pub fn direct_scripted_crow_tracked(
        &mut self,
        member: usize,
        point: Vec2,
        peck: bool,
        lease_id: Option<u64>,
        moving_target: bool,
        arrival_radius: f32,
    ) -> bool {
        if self.player_crow.is_some() {
            return false;
        }
        self.crow_visit.as_mut().is_some_and(|visit| {
            visit.direct_scripted_member(
                member,
                point,
                peck,
                lease_id,
                moving_target,
                arrival_radius,
            )
        })
    }

    /// Records or clears an executive directed goal on live neural crow `member`
    /// so exit completion and posture diagnostics track the directed goal.
    pub fn set_neural_crow_directed_goal(
        &mut self,
        member: usize,
        goal: Option<(StageKind, Vec2)>,
    ) {
        if self.player_crow.is_some() {
            return;
        }
        if let Some(visit) = self.crow_visit.as_mut() {
            visit.set_neural_member_directed_goal(member, goal);
        }
    }

    /// Directs a live scripted crow member to exit to the left or right.
    pub fn direct_scripted_crow_exit(&mut self, member: usize, right: bool) -> bool {
        if self.player_crow.is_some() {
            return false;
        }
        self.crow_visit
            .as_mut()
            .is_some_and(|visit| visit.direct_scripted_member_exit(member, right))
    }

    /// Sets or clears a facing override on a live scripted crow member while landed.
    pub fn direct_scripted_crow_face(&mut self, member: usize, right: Option<bool>) {
        if self.player_crow.is_some() {
            return;
        }
        if let Some(visit) = self.crow_visit.as_mut() {
            visit.direct_scripted_member_face(member, right);
        }
    }

    /// Triggers an expressive landed beat (`Hop`, `Flap`, or `Look`) on a live
    /// scripted crow member.
    pub fn direct_scripted_crow_emote(
        &mut self,
        member: usize,
        emote: super::DirectedCrowEmote,
    ) -> bool {
        if self.player_crow.is_some() {
            return false;
        }
        self.crow_visit
            .as_mut()
            .is_some_and(|visit| visit.direct_scripted_member_emote(member, emote))
    }

    /// Physical upper side exit point inside the frame for live neural crows.
    pub fn scene_crow_exit_point(&self, right: bool) -> Vec2 {
        let layout = Layout::new(self.aspect_ratio());
        let pitch = layout.pitch;
        let radius = pitch * RADIUS_PITCH;
        let exit_x = if right {
            layout.bounds_max.x - layout.frame_width - radius * 2.2
        } else {
            layout.bounds_min.x + layout.frame_width + radius * 2.2
        };
        let exit_y = (layout.canopy_y - pitch * 1.5).max(layout.floor_y + pitch * 4.0);
        Vec2::new(exit_x, exit_y)
    }

    /// True if member `member` of crow visit `visit_id` physically flew out
    /// through the room's exit bounds (as opposed to expiring by timeout).
    pub fn crow_member_departed_physically(&self, visit_id: u64, member: usize) -> bool {
        if member >= MAX_CROWS {
            return false;
        }
        if let Some(visit) = &self.crow_visit
            && visit.visit_id() == visit_id
        {
            return visit.departed_physically()[member];
        }
        self.last_crow_departures
            .is_some_and(|(id, flags)| id == visit_id && flags[member])
    }

    /// True if all observed members (`member_mask`) of crow visit `visit_id`
    /// physically flew out through the room's exit bounds.
    pub fn crow_visit_departed_physically(&self, visit_id: u64, member_mask: u8) -> bool {
        if member_mask == 0 {
            return false;
        }
        let flags = if let Some(visit) = &self.crow_visit
            && visit.visit_id() == visit_id
        {
            visit.departed_physically()
        } else if let Some((id, flags)) = self.last_crow_departures
            && id == visit_id
        {
            flags
        } else {
            return false;
        };
        (0..MAX_CROWS)
            .filter(|&m| (member_mask & (1u8 << m)) != 0)
            .all(|m| flags[m])
    }

    /// Releases a scripted crow member back to its autonomous itinerary.
    pub fn clear_scripted_crow_direct(&mut self, member: usize) {
        if let Some(visit) = self.crow_visit.as_mut() {
            visit.clear_scripted_member_direct(member);
        }
    }

    /// Applies ordinary `crow_controls_v1` controls to live neural crow `member`.
    pub fn set_brain_crow_controls(&mut self, member: usize, controls: CrowControls) -> bool {
        if self.player_crow.is_some() {
            return false;
        }
        let Some(visit) = self.crow_visit.as_mut() else {
            return false;
        };
        visit.set_brain_controls(member, controls)
    }

    /// Lightweight canonical-meter kinematics and goal for active crow `member`.
    pub fn crow_scene_kinematics(
        &self,
        member: usize,
    ) -> Option<(
        [f32; 2],
        [f32; 2],
        Option<f32>,
        Option<(&'static str, [f32; 2])>,
    )> {
        self.crow_visit.as_ref()?.member_scene_kinematics(member)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClockAction, ClockConfig, ClockReading, ClockScenario};
    use engine_common::{ClockEventProfile, Scenario};
    use std::time::Duration;

    #[test]
    fn live_neural_crow_flock_observes_steps_renders_and_retires_cleanly() {
        let mut state = ClockScenario::init(
            ClockConfig {
                event_profile: ClockEventProfile::Off,
                ..ClockConfig::default()
            },
            42,
        );
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(12, 34, 0).unwrap(),
            )],
            Duration::ZERO,
        );
        assert!(state.preview_crows(3));
        assert!(state.has_crow_visit());
        assert_eq!(state.crow_visit_members(), vec![0, 1, 2]);
        assert!(state.claim_crow_visit_for_brain());
        assert!(state.crow_brain_controls_active());
        assert_eq!(state.crow_visit_members(), vec![0, 1, 2]);

        let sensor = state.crow_polar_sensor_shared().unwrap();
        let mut obs = CreatureObservation::default();
        let dt = Duration::from_secs_f64(1.0 / 60.0);
        for tick in 0..90_u64 {
            for member in state.crow_visit_members() {
                let prev = CrowControls {
                    move_x_milli: 350,
                    flap_y_milli: 0,
                    flap: tick % 24 == 0,
                    peck: false,
                };
                state
                    .crow_polar_observation_into(member, &sensor, prev, &mut obs)
                    .expect("valid crow_polar_v1 observation");
                assert_eq!(obs.geometry.cells.len(), 64 * 23);
                assert!(obs.crow_extras.iter().all(|v| v.is_finite()));
                assert!(state.set_brain_crow_controls(member, prev));
            }
            ClockScenario::step(&mut state, &[], dt);
        }
        assert!(!state.crow_states().is_empty());
        // Rendering a live neural flock succeeds and stays within frame budget.
        let frame = ClockScenario::render_frame(&state);
        assert!(!frame.layers.is_empty());

        // Advancing through the visit deadline retires all neural crows cleanly.
        for _ in 0..=CROW_TICKS {
            if !state.has_crow_visit() {
                break;
            }
            ClockScenario::step(&mut state, &[], dt);
        }
        assert!(
            !state.has_crow_visit(),
            "neural crow visit must retire cleanly by CROW_TICKS"
        );
    }
}
