use super::*;
use crate::navigation::NavigationGoal;

/// The first sixteen columns are the shared motion block. Distances and speeds
/// in that block use the local sensor scales. Body dimensions and jump height
/// are in body lengths. The four previous outputs follow creature profile order.
pub const CREATURE_SELF_FEATURES: [&str; 31] = [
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
];

/// Extra crow-specific readiness, goal-kind, and near-target approach features
/// appended after `CREATURE_SELF_FEATURES` under the `crow_polar_v2` schema
/// (`31 + 10 = 41`).
pub const CROW_EXTRA_FEATURES: [&str; 10] = [
    "stroke_ready",
    "stroke_progress",
    "wings_open",
    "peck_ready",
    "goal_is_perch",
    "goal_is_peck",
    "goal_is_exit",
    "goal_near_x",
    "goal_near_y",
    "settle_progress",
];

/// Extra tank-specific hull, wheel, turret, reload, combat-readiness and optional
/// move/fire order flags appended after `CREATURE_SELF_FEATURES` under the
/// `tank_polar_v5` schema (`31 + 21 = 52`).
pub const TANK_EXTRA_FEATURES: [&str; 21] = [
    "barrel_world_sin",
    "barrel_world_cos",
    "power_fraction",
    "reload_ready",
    "reload_progress",
    "target_health_fraction",
    "own_shells_fraction",
    "enemy_shells_fraction",
    "last_shot_age",
    "took_hit_recently",
    "has_move_goal",
    "has_fire_target",
    "hull_pitch_sin",
    "hull_pitch_cos",
    "left_wheel_contact",
    "right_wheel_contact",
    "own_impact_x",
    "own_impact_y",
    "own_impact_recently",
    "goal_near_y",
    "goal_near_x",
];

/// Extra spaceling-specific suit, water, executive-order, and physical-hand
/// features appended after `CREATURE_SELF_FEATURES` under the
/// `spaceling_polar_v1` schema (`31 + 10 = 41`).
pub const SPACELING_EXTRA_FEATURES: [&str; 10] = [
    "has_jetpack",
    "jetpack_active",
    "knockdown_state",
    "submerged_fraction",
    "goal_is_dwell",
    "dwell_progress",
    "hand_reachable",
    "hand_holding",
    "hand_stalled",
    "goal_is_grip_target",
];

/// Extra Spacewars ship flight, landing, armament, and independent nav/combat
/// order features appended after `CREATURE_SELF_FEATURES` under the
/// `ship_polar_v2` schema (`31 + 22 = 53`).
pub const SHIP_EXTRA_FEATURES: [&str; 22] = [
    "goal_near_x",
    "goal_near_y",
    "wing_sweep",
    "supported_feet_fraction",
    "settle_progress",
    "solar_exposure",
    "rounds_loaded_fraction",
    "reload_progress",
    "laser_recharging",
    "previous_cannon",
    "previous_laser",
    "took_hit_recently",
    "has_nav_goal",
    "want_land",
    "weapons_free",
    "fire_target_x",
    "fire_target_y",
    "fire_target_rel_vx",
    "fire_target_rel_vy",
    "fire_target_health",
    "goal_vel_near_x",
    "goal_vel_near_y",
];

/// Extra Contra-specific body, weapon, and stage-mode features appended after
/// `CREATURE_SELF_FEATURES` under the `contra_polar_v1` schema (`31 + 12 = 43`).
pub const CONTRA_EXTRA_FEATURES: [&str; 12] = [
    "aim_dir_x",
    "aim_dir_y",
    "is_prone",
    "in_water",
    "invincible",
    "weapon_auto",
    "weapon_spread",
    "rapid_fire",
    "is_indoor",
    "is_vertical",
    "indoor_cleared",
    "boss_active",
];

/// Extra Super Mario Bros. 2 body, carry/charge/float, character-trait, and
/// multi-area/boss state features appended after `CREATURE_SELF_FEATURES` under
/// the `smb2_polar_v1` schema (`31 + 14 = 45`).
pub const SMB2_EXTRA_FEATURES: [&str; 14] = [
    "holding_item",
    "crouch_charge",
    "float_remaining",
    "is_climbing",
    "is_ducking",
    "in_quicksand",
    "is_horizontal",
    "in_subspace_or_jar",
    "has_key",
    "boss_active",
    "boss_beaten",
    "hawkmouth_open",
    "char_float_ability",
    "facing_x",
];

/// Extra Bubble Bobble body, bubble-action, power-up, stage airflow, round/boss
/// pressure, and 2P co-op twin features appended after `CREATURE_SELF_FEATURES`
/// under the `bubble_bobble_polar_v1` schema (`31 + 17 = 48`).
pub const BUBBLE_BOBBLE_EXTRA_FEATURES: [&str; 17] = [
    "facing_x",
    "bubble_cooldown",
    "on_bubble",
    "invuln_fraction",
    "shoe_speed",
    "rapid_fire",
    "special_breath",
    "airflow_x",
    "airflow_y",
    "trapped_ratio",
    "remaining_ratio",
    "hurry_pressure",
    "goal_is_pop_or_pickup",
    "is_boss_stage",
    "partner_alive",
    "partner_dx",
    "partner_dy",
];

/// Extra Super Mario Bros. 3 body, suit/P-meter/flight, carry/swim/climb/slide,
/// autoscroll/vertical/P-switch, and boss/facing state features appended after
/// `CREATURE_SELF_FEATURES` under the `smb3_polar_v1` schema (`31 + 17 = 48`).
pub const SMB3_EXTRA_FEATURES: [&str; 17] = [
    "power_level",
    "can_fly",
    "has_projectile",
    "p_meter",
    "fly_time",
    "holding_item",
    "is_swimming",
    "is_climbing",
    "is_ducking_or_sliding",
    "invincible",
    "in_kuribo_shoe",
    "is_autoscroll",
    "is_vertical",
    "p_switch_active",
    "boss_active",
    "boss_hp_fraction",
    "facing_x",
];

/// Extra Life Force scroll-mode, Gradius power-up bar, ship armament/shield,
/// boss state, and 2P co-op partner features appended after
/// `CREATURE_SELF_FEATURES` under the `life_force_polar_v1` schema (`31 + 18 = 49`).
pub const LIFE_FORCE_EXTRA_FEATURES: [&str; 18] = [
    "is_vertical",
    "scroll_locked",
    "scroll_speed",
    "stage_progress",
    "power_meter_slot",
    "power_slot_available",
    "speed_level",
    "missile_level",
    "weapon_ripple",
    "weapon_laser",
    "option_count",
    "force_field_hp",
    "invincible",
    "boss_active",
    "boss_hp_fraction",
    "partner_alive",
    "partner_dx",
    "partner_dy",
];

const OBJECT_MOTION_START: usize = 1 + ObjectKind::ClockExit as usize;
/// Presence, the object-kind vocabulary, then eleven motion/extent features.
pub const CREATURE_OBJECT_WIDTH: usize = OBJECT_MOTION_START + 11;

/// Goal and applied controls supplied by the controller host at decision time.
#[derive(Debug, Clone, Copy)]
pub struct CreatureContext {
    /// v2 exposes only the target point and its velocity to the network.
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
    pub can_run: bool,
    pub can_dive: bool,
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

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CreatureObservation {
    pub self_goal: [f32; CREATURE_SELF_FEATURES.len()],
    /// Populated for `crow_polar_v2` (`stroke_ready`, `stroke_progress`,
    /// `wings_open`, `peck_ready`, `goal_is_perch`, `goal_is_peck`,
    /// `goal_is_exit`, `goal_near_x`, `goal_near_y`, `settle_progress`).
    /// Ignored by non-crow encoders.
    pub crow_extras: [f32; CROW_EXTRA_FEATURES.len()],
    /// Populated for `tank_polar_v5` (`barrel_world_sin`, `barrel_world_cos`,
    /// `power_fraction`, `reload_ready`, `reload_progress`,
    /// `target_health_fraction`, `own_shells_fraction`, `enemy_shells_fraction`,
    /// `last_shot_age`, `took_hit_recently`, `has_move_goal`, `has_fire_target`,
    /// hull pitch sine and cosine, left and right tire contact, the latest
    /// own impact position and recency, and fine-scale goal displacement).
    /// Ignored by non-tank encoders.
    pub tank_extras: [f32; TANK_EXTRA_FEATURES.len()],
    /// Populated for `spaceling_polar_v1` (`has_jetpack`, `jetpack_active`,
    /// `knockdown_state`, `submerged_fraction`, `goal_is_dwell`,
    /// `dwell_progress`, `hand_reachable`, `hand_holding`, `hand_stalled`,
    /// `goal_is_grip_target`). Ignored by non-spaceling encoders.
    pub spaceling_extras: [f32; SPACELING_EXTRA_FEATURES.len()],
    /// Populated for `ship_polar_v2` (fine goal position & origin-frame relative
    /// velocity, wing sweep, landing support, settle progress, solar heat,
    /// rocket/laser supply, damage recency, and independent nav/land/weapons
    /// orders). Ignored by non-ship encoders.
    pub ship_extras: [f32; SHIP_EXTRA_FEATURES.len()],
    /// Populated for `contra_polar_v1` (aim unit vector, prone/water/invincible
    /// state, weapon mode flags, and outdoor/vertical/indoor/boss mode flags).
    /// Ignored by non-Contra encoders.
    pub contra_extras: [f32; CONTRA_EXTRA_FEATURES.len()],
    /// Populated for `smb2_polar_v1` (carry/crouch-charge/float state, climbing/ducking/quicksand,
    /// area orientation, subspace/jar, key/boss/Hawkmouth flags, and character traits).
    /// Ignored by non-SMB2 encoders.
    pub smb2_extras: [f32; SMB2_EXTRA_FEATURES.len()],
    /// Populated for `bubble_bobble_polar_v1` (facing, bubble cooldown/contact,
    /// power-ups, stage air current, trapped/remaining/hurry pressure, boss flag,
    /// and 2P co-op twin partner state). Ignored by non-Bubble-Bobble encoders.
    pub bb_extras: [f32; BUBBLE_BOBBLE_EXTRA_FEATURES.len()],
    /// Populated for `smb3_polar_v1` (suit tier, flight/projectile capabilities,
    /// P-meter, flight time, carry/swim/climb/duck-slide/invuln/shoe state,
    /// autoscroll/vertical/P-switch stage flags, boss active/HP, and facing).
    /// Ignored by non-SMB3 encoders.
    pub smb3_extras: [f32; SMB3_EXTRA_FEATURES.len()],
    /// Populated for `life_force_polar_v1` (scroll orientation/lock/speed/progress,
    /// Gradius power-up bar cursor/availability, speed/missile/weapon/option/shield
    /// armament, invulnerability, boss active/HP, and 2P co-op partner state).
    /// Ignored by non-Life-Force encoders.
    pub lf_extras: [f32; LIFE_FORCE_EXTRA_FEATURES.len()],
    pub geometry: PolicyGeometry,
    /// Presence, six kind flags in ObjectKind order, then the eleven object
    /// motion/extent values. Empty rows are zero including their presence.
    pub objects: [[f32; CREATURE_OBJECT_WIDTH]; OBJECT_CAPACITY],
    /// Body associated with each present row, for inspecting a replay.
    pub object_sources: [Option<BodyId>; OBJECT_CAPACITY],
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
        self.observe_with_landmarks_filtered_into(
            world,
            sensor,
            context,
            crate::world::CollisionGroups::ALL,
            landmarks,
            classify,
            out,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn observe_with_landmarks_filtered_into(
        &self,
        world: &PhysicsWorld,
        sensor: &PolarSensor,
        context: CreatureContext,
        groups: crate::world::CollisionGroups,
        landmarks: &[CreatureLandmark],
        classify: impl Fn(BodyId) -> ObjectKind,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        if !(0.0..=1.0).contains(&self.health_fraction)
            || !(0.0..=1.0).contains(&self.energy_fraction)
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
        let mut self_goal = [0.0; CREATURE_SELF_FEATURES.len()];
        self_goal[..shared.len()].copy_from_slice(&shared);
        self_goal[shared.len()..].copy_from_slice(&[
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
        observer.observe_into(
            world,
            sensor,
            PolarFilter {
                excluded: &[self.id.entity],
                groups,
                ..Default::default()
            },
            &mut out.geometry,
        )?;

        enum ObjectSource {
            Body(BodyMotionRecord, bool),
            Landmark(usize, CreatureLandmark),
        }
        let mut candidates = Vec::with_capacity(landmarks.len() + 16);
        for (record, radius, is_fixed) in world.solid_body_motions_filtered(self.id.entity, groups)
        {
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
            && (out.geometry.hazard_cells.is_empty()
                || (out.geometry.hazard_cells.len() == POLAR_CELL_COUNT
                    && super::super::all_finite(&out.geometry.hazard_cells)))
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
        self.self_goal
            .iter()
            .chain(self.geometry.cells.iter().flatten())
            .chain(self.geometry.hazard_cells.iter())
            .chain(self.geometry.rays.iter().flatten())
            .chain(&self.geometry.nearest)
            .chain(self.objects.iter().flatten())
            .copied()
    }
}
