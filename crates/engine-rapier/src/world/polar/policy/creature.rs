use super::*;
use crate::navigation::NavigationGoal;

/// Shared index ranges into [`CREATURE_SELF_FEATURES`] so encoders, analysis,
/// and the Brain Inspector all reference one authoritative feature layout.
pub const SELF_GOAL_RANGE: std::ops::Range<usize> = 0..2;
pub const SELF_PREV_CTRL_RANGE: std::ops::Range<usize> = 27..31;
pub const SELF_TOUCH_RANGE: std::ops::Range<usize> = 31..39;
pub const SELF_LEDGE_GRIP_INDEX: usize = 39;
pub const SELF_SUBMERGED_INDEX: usize = 40;
pub const SELF_DIVE_RESERVE_INDEX: usize = 41;
pub const SELF_DIVE_RECHARGING_INDEX: usize = 42;
pub const SELF_WATER_RANGE: std::ops::Range<usize> = 40..43;

/// The first sixteen columns are the shared motion block. Distances and speeds
/// in that block use the local sensor scales. Body dimensions and jump height
/// are in body lengths. Indices `27..31` are the four previous outputs in
/// creature profile order. Indices `31..39` are an 8-sector polar body-surface
/// touch ring (`E, NE, N, NW, W, SW, S, SE` in the gravity-upright local frame,
/// pointing from the body toward the touched surface), index `39` is
/// `ledge_grip` (`-1` left ledge, `0` none, `+1` right ledge), and indices
/// `40..43` are water body state (`submerged_fraction`, `dive_reserve_fraction`,
/// and `dive_recharging`).
pub const CREATURE_SELF_FEATURES: [&str; 43] = [
    "goal_com_x",
    "goal_com_y",
    "target_minus_com_velocity_x",
    "target_minus_com_velocity_y",
    "com_world_velocity_x",
    "com_world_velocity_y",
    "origin_world_velocity_x",
    "origin_world_velocity_y",
    "com_offset_x",
    "com_offset_y",
    "spin",
    "gravity_x",
    "gravity_y",
    "control_frame_velocity_x",
    "control_frame_velocity_y",
    "control_frame_spin",
    "remaining_time",
    "health_fraction",
    "grounded",
    "energy_fraction",
    "body_width",
    "body_height",
    "top_speed",
    "jump_height",
    "gravity_magnitude",
    "can_run",
    "can_dive",
    "previous_move",
    "previous_jump",
    "previous_run",
    "previous_dive",
    "touch_e",
    "touch_ne",
    "touch_n",
    "touch_nw",
    "touch_w",
    "touch_sw",
    "touch_s",
    "touch_se",
    "ledge_grip",
    "submerged_fraction",
    "dive_reserve_fraction",
    "dive_recharging",
];

const OBJECT_MOTION_START: usize = 1 + ObjectKind::ClockExit as usize;
/// Presence, the object-kind vocabulary, then eleven motion/extent features.
pub const CREATURE_OBJECT_WIDTH: usize = OBJECT_MOTION_START + 11;

/// Goal and applied controls supplied by the controller host at decision time.
#[derive(Debug, Clone, Copy)]
pub struct CreatureContext {
    /// The creature schema exposes only the target point and its velocity to the network.
    pub goal: NavigationGoal,
    /// The enclosing task's clock. A change of waypoint does not restart it.
    pub remaining_seconds: f32,
    pub previous_move: f32,
    pub previous_jump: bool,
    pub previous_run: bool,
    pub previous_dive: bool,
}

/// Body measurements in world units and seconds, including effective gravity.
pub struct CreatureBody {
    pub id: BodyId,
    pub body_length: f32,
    pub width: f32,
    pub height: f32,
    pub top_speed: f32,
    pub jump_height: f32,
    pub gravity: Vec2,
    pub health_fraction: f32,
    pub support: Option<SurfaceContact>,
    /// Remaining regenerating organism energy from 0 (exhausted) to 1 (full).
    /// Drives running/jumping/ledge-hang stamina on Clock Duck and jumping plus
    /// jetpack reserve on Spaceling.
    pub energy_fraction: f32,
    /// Active ledge-hang attachment in the creature's upright local X axis:
    /// `-1.0` when gripping a ledge on the left, `+1.0` on the right, `0.0` none.
    pub ledge_grip: f32,
    /// Post-step fraction of the creature's hull submerged in enterable water (`0.0..=1.0`).
    pub submerged_fraction: f32,
    /// Pace-adjusted remaining dive budget (`0.0..=1.0`; `0.0` when `!can_dive`).
    pub dive_reserve_fraction: f32,
    /// True when diving is locked out until surface recovery refills the budget.
    pub dive_recharging: bool,
    pub can_run: bool,
    pub can_dive: bool,
}

/// Projects a contact direction (pointing from the body toward the touched
/// solid in the gravity-upright local frame) into the 8 compass touch sectors
/// (`E, NE, N, NW, W, SW, S, SE`) using continuous linear angular tent weights
/// and per-sector max so opposing contacts (e.g. a narrow chimney) stay distinct.
fn accumulate_touch_sector(touch: &mut [f32; 8], local_dir: Vec2) {
    let len_sq = local_dir.length_squared();
    if len_sq <= 1e-12 || !len_sq.is_finite() {
        return;
    }
    let mut angle = libm::atan2f(local_dir.y, local_dir.x);
    if angle < 0.0 {
        angle += std::f32::consts::TAU;
    }
    let pos = angle * (8.0 / std::f32::consts::TAU);
    let base = pos.floor();
    let idx0 = (base as usize) & 7;
    let idx1 = (idx0 + 1) & 7;
    let frac = (pos - base).clamp(0.0, 1.0);
    touch[idx0] = touch[idx0].max(1.0 - frac);
    touch[idx1] = touch[idx1].max(frac);
}

/// An observable non-solid landmark (such as an open magic door portal)
/// included in the creature object list without adding a solid ray collider.
#[derive(Debug, Clone, Copy)]
pub struct CreatureLandmark {
    pub kind: ObjectKind,
    pub position: Vec2,
    pub velocity: Vec2,
    pub radius: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CreatureObservation {
    pub self_goal: [f32; CREATURE_SELF_FEATURES.len()],
    pub geometry: PolicyGeometry,
    /// Presence, six kind flags in ObjectKind order, then the eleven object
    /// motion/extent values. Empty rows are zero including their presence.
    pub objects: [[f32; CREATURE_OBJECT_WIDTH]; OBJECT_CAPACITY],
    /// Body associated with each present row, for inspecting a replay.
    pub object_sources: [Option<BodyId>; OBJECT_CAPACITY],
}

impl Default for CreatureObservation {
    fn default() -> Self {
        Self {
            self_goal: [0.0; CREATURE_SELF_FEATURES.len()],
            geometry: PolicyGeometry::default(),
            objects: [[0.0; CREATURE_OBJECT_WIDTH]; OBJECT_CAPACITY],
            object_sources: [None; OBJECT_CAPACITY],
        }
    }
}

impl CreatureBody {
    pub fn observe(
        &self,
        world: &PhysicsWorld,
        sensor: &PolarSensor,
        context: CreatureContext,
        classify: impl Fn(BodyId) -> ObjectKind,
    ) -> Result<CreatureObservation, &'static str> {
        self.observe_with_landmarks(world, sensor, context, &[], classify)
    }

    pub fn observe_with_landmarks(
        &self,
        world: &PhysicsWorld,
        sensor: &PolarSensor,
        context: CreatureContext,
        landmarks: &[CreatureLandmark],
        classify: impl Fn(BodyId) -> ObjectKind,
    ) -> Result<CreatureObservation, &'static str> {
        let mut out = CreatureObservation::default();
        self.observe_with_landmarks_into(world, sensor, context, landmarks, classify, &mut out)?;
        Ok(out)
    }

    pub fn observe_with_landmarks_into(
        &self,
        world: &PhysicsWorld,
        sensor: &PolarSensor,
        context: CreatureContext,
        landmarks: &[CreatureLandmark],
        classify: impl Fn(BodyId) -> ObjectKind,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        if !(0.0..=1.0).contains(&self.health_fraction)
            || !(0.0..=1.0).contains(&self.energy_fraction)
            || !(-1.0..=1.0).contains(&self.ledge_grip)
            || !(0.0..=1.0).contains(&self.submerged_fraction)
            || !(0.0..=1.0).contains(&self.dive_reserve_fraction)
            || !(-1.0..=1.0).contains(&context.previous_move)
            || ![self.body_length, self.width, self.height]
                .into_iter()
                .all(|v| v.is_finite() && v > 0.)
            || ![self.top_speed, self.jump_height, context.remaining_seconds]
                .into_iter()
                .all(|v| v.is_finite() && v >= 0.)
            || !finite_vec2(self.gravity)
            || !context.goal.valid()
            || !landmarks.iter().all(|l| {
                finite_vec2(l.position)
                    && finite_vec2(l.velocity)
                    && l.radius.is_finite()
                    && l.radius >= 0.0
            })
        {
            return Err("invalid creature measurements or decision context");
        }
        let motion = world.motion(self.id).ok_or("missing creature body")?;
        let center = world
            .center_of_mass(self.id)
            .ok_or("missing creature center of mass")?;
        let observer = Observer {
            origin: motion.position,
            origin_velocity: world
                .velocity_at_point(self.id, motion.position)
                .ok_or("missing creature velocity")?,
            angle: Observer::upright_angle(self.gravity),
            body_length: self.body_length,
        };
        let shared = observer.motion_inputs(PolicyMotion {
            center,
            center_velocity: motion.linear_velocity,
            spin: motion.angular_velocity,
            gravity: self.gravity,
            frame_velocity: self.support.map_or(Vec2::ZERO, |c| c.velocity),
            frame_spin: self.support.map_or(0.0, |c| c.angular_velocity),
            goal: context.goal.position,
            goal_velocity: context.goal.velocity,
        });
        let mut touch = [0.0_f32; 8];
        let max_sep = self.body_length * 0.025;
        let touch_sep = self.body_length * 0.0075;
        let sep_vel_tol = self.body_length * 0.05;
        for contact in world.body_surface_contacts(self.id).chain(self.support) {
            if !contact.impulses_enabled || contact.separation > max_sep {
                continue;
            }
            let offset = contact.position - center;
            let point_vel =
                motion.linear_velocity + Vec2::new(-offset.y, offset.x) * motion.angular_velocity;
            let rel_n = (point_vel - contact.velocity).dot(contact.normal);
            // Reject separating contacts (including speculative contacts within `touch_sep`)
            // and require wider speculative contacts to be actively closing.
            if rel_n > sep_vel_tol {
                continue;
            }
            if contact.separation > touch_sep && rel_n >= -sep_vel_tol {
                continue;
            }
            accumulate_touch_sector(&mut touch, observer.local(-contact.normal));
        }

        let mut self_goal = [0.0; CREATURE_SELF_FEATURES.len()];
        self_goal[..shared.len()].copy_from_slice(&shared);
        self_goal[shared.len()..31].copy_from_slice(&[
            context.remaining_seconds / TIME_SCALE,
            self.health_fraction,
            f32::from(self.support.is_some()),
            self.energy_fraction,
            self.width / self.body_length,
            self.height / self.body_length,
            self.top_speed / (SPEED_SCALE * self.body_length),
            self.jump_height / self.body_length,
            self.gravity.length() / (ACCELERATION_SCALE * self.body_length),
            f32::from(self.can_run),
            f32::from(self.can_dive),
            context.previous_move,
            f32::from(context.previous_jump),
            f32::from(self.can_run && context.previous_run),
            f32::from(self.can_dive && context.previous_dive),
        ]);
        self_goal[SELF_TOUCH_RANGE].copy_from_slice(&touch);
        self_goal[SELF_LEDGE_GRIP_INDEX] = self.ledge_grip;
        self_goal[SELF_SUBMERGED_INDEX] = self.submerged_fraction;
        self_goal[SELF_DIVE_RESERVE_INDEX] = if self.can_dive {
            self.dive_reserve_fraction
        } else {
            0.0
        };
        self_goal[SELF_DIVE_RECHARGING_INDEX] = f32::from(self.can_dive && self.dive_recharging);
        observer.observe_into(
            world,
            sensor,
            PolarFilter {
                excluded: &[self.id.entity],
                ..Default::default()
            },
            &mut out.geometry,
        )?;

        enum ObjectSource {
            Body(BodyMotionRecord, bool),
            Landmark(usize, CreatureLandmark),
        }
        let mut candidates = Vec::with_capacity(landmarks.len() + 16);
        for (record, radius, is_fixed) in world.solid_body_motions(self.id.entity) {
            let kind = classify(record.id);
            let clearance = (record.motion.position - observer.origin).length() - radius;
            candidates.push((
                kind,
                clearance,
                radius,
                ObjectSource::Body(record, is_fixed),
            ));
        }
        for (index, &landmark) in landmarks.iter().enumerate() {
            let clearance = (landmark.position - observer.origin).length() - landmark.radius;
            candidates.push((
                landmark.kind,
                clearance,
                landmark.radius,
                ObjectSource::Landmark(index, landmark),
            ));
        }
        candidates.sort_by(|a, b| {
            (a.0 == ObjectKind::OtherSolid)
                .cmp(&(b.0 == ObjectKind::OtherSolid))
                .then_with(|| a.1.total_cmp(&b.1))
                .then_with(|| match (&a.3, &b.3) {
                    (ObjectSource::Body(ra, _), ObjectSource::Body(rb, _)) => ra.id.cmp(&rb.id),
                    (ObjectSource::Body(_, _), ObjectSource::Landmark(_, _)) => {
                        std::cmp::Ordering::Less
                    }
                    (ObjectSource::Landmark(_, _), ObjectSource::Body(_, _)) => {
                        std::cmp::Ordering::Greater
                    }
                    (ObjectSource::Landmark(ia, _), ObjectSource::Landmark(ib, _)) => ia.cmp(ib),
                })
        });
        let support = self.support.and_then(|c| world.collider_body(c.collider));
        let distance_scale = DISTANCE_SCALE * self.body_length;
        let mut objects = [[0.0; CREATURE_OBJECT_WIDTH]; OBJECT_CAPACITY];
        let mut object_sources = [None; OBJECT_CAPACITY];
        for (index, (kind, _, radius, source)) in
            candidates.into_iter().take(OBJECT_CAPACITY).enumerate()
        {
            let row = &mut objects[index];
            row[0] = 1.0;
            row[kind as usize] = 1.0;
            match source {
                ObjectSource::Body(record, is_fixed) => {
                    object_sources[index] = Some(record.id);
                    row[OBJECT_MOTION_START..].copy_from_slice(&observer.object_inputs_with_kind(
                        world,
                        record,
                        is_fixed,
                        ObjectExtent {
                            radius,
                            distance_scale,
                            hazard_radius: 0.,
                            hazard_enabled: false,
                            active_frame: Some(record.id) == support,
                        },
                    )?);
                }
                ObjectSource::Landmark(_, landmark) => {
                    let position =
                        observer.local(landmark.position - observer.origin) / distance_scale;
                    let velocity = observer.speed(landmark.velocity - observer.origin_velocity);
                    let angle = -observer.angle;
                    let (sin_a, cos_a) = if angle == 0.0 {
                        (0.0, 1.0)
                    } else {
                        libm::sincosf(angle)
                    };
                    row[OBJECT_MOTION_START..].copy_from_slice(&[
                        position.x,
                        position.y,
                        velocity.x,
                        velocity.y,
                        sin_a,
                        cos_a,
                        0.0,
                        radius / distance_scale,
                        0.0,
                        0.0,
                        0.0,
                    ]);
                }
            }
        }
        out.self_goal = self_goal;
        out.objects = objects;
        out.object_sources = object_sources;
        if !(super::super::all_finite(&out.self_goal)
            && super::super::all_finite(out.geometry.cells.as_flattened())
            && super::super::all_finite(&out.geometry.water_cells)
            && super::super::all_finite(out.geometry.rays.as_flattened())
            && super::super::all_finite(&out.geometry.nearest)
            && super::super::all_finite(out.objects.as_flattened()))
        {
            return Err("non-finite creature observation");
        }
        Ok(())
    }
}

impl CreatureObservation {
    pub fn values(&self) -> impl Iterator<Item = f32> + '_ {
        let cell_count = self.geometry.cells.len();
        self.self_goal
            .iter()
            .copied()
            .chain(self.geometry.cells.iter().flatten().copied())
            .chain(
                (0..cell_count).map(|i| self.geometry.water_cells.get(i).copied().unwrap_or(0.0)),
            )
            .chain(self.geometry.rays.iter().flatten().copied())
            .chain(self.geometry.nearest.iter().copied())
            .chain(self.objects.iter().flatten().copied())
    }
}
