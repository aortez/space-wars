use super::*;
use engine_rapier::navigation::NavigationGoal;
use engine_rapier::world::polar::{
    PolarSensor,
    policy::{CreatureBody, CreatureContext, CreatureLandmark, CreatureObservation, ObjectKind},
};

impl DuckEvent {
    /// Course order, independent of which edge the duck entered from.
    pub(super) fn wall_targets(&self) -> [Vec2; 3] {
        let at = |x| self.render_position(Vec2::new(x, self.terrain.door_floor(x) + self.radius));
        [
            at(3. * self.radius),
            at(self.width - 3. * self.radius),
            at(self.width + 2. * self.radius),
        ]
    }

    /// The episode can ask for a return leg. Live visits use their own exit timer.
    /// Wall zones and the platform side of a portal remain visit rules.
    pub(super) fn navigation_goal(&self, returning: bool) -> NavigationGoal {
        if let Some(target) = self.portal_goal_world() {
            return NavigationGoal::target(self.active_waypoint() as u64, target, Vec2::ZERO);
        }
        let [entrance, far, exit] = self.wall_targets();
        let (leg, point) = if self.exit_visible() {
            (2, exit)
        } else if returning {
            (1, entrance)
        } else {
            (0, far)
        };
        NavigationGoal::target(leg, point, Vec2::ZERO)
    }
}

impl crate::ClockState {
    /// Prepare once for this visit, whose diameter depends on the case's aspect ratio.
    pub fn duck_polar_sensor(&self) -> Result<PolarSensor, &'static str> {
        let duck = self.duck_visit.as_ref().ok_or("no duck visit")?;
        PolarSensor::for_body_length(2. * duck.radius)
    }

    /// Cached immutable polar sensor for this visit's duck body diameter.
    pub fn duck_polar_sensor_shared(&self) -> Result<std::sync::Arc<PolarSensor>, &'static str> {
        let duck = self.duck_visit.as_ref().ok_or("no duck visit")?;
        PolarSensor::shared_for_body_length(2. * duck.radius)
    }

    /// Read the live actor and completed-step arena in world coordinates. A
    /// visit only has an observable body between spawn and the terminal outcome.
    pub fn duck_polar_observation(
        &self,
        sensor: &PolarSensor,
        context: CreatureContext,
    ) -> Result<CreatureObservation, &'static str> {
        let mut out = CreatureObservation::default();
        self.duck_polar_observation_into(sensor, context, &mut out)?;
        Ok(out)
    }

    /// Reuses the caller's observation buffers to avoid per-tick heap churn in
    /// closed-loop evaluation.
    pub fn duck_polar_observation_into(
        &self,
        sensor: &PolarSensor,
        context: CreatureContext,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let duck = self.duck_visit.as_ref().ok_or("no duck visit")?;
        let world = self
            .arena
            .held(Owner::Visit)
            .ok_or("duck arena unavailable")?;
        let diameter = 2. * duck.radius;
        let support = duck.support_contact(world);
        let body = CreatureBody {
            id: DUCK_BODY,
            body_length: diameter,
            width: diameter,
            height: diameter,
            top_speed: duck.movement.speed(Gait::Sprint(1.0)),
            jump_height: duck.movement.jump_height,
            gravity: world.gravity()
                * world
                    .gravity_scale(DUCK_BODY)
                    .ok_or("duck has not spawned")?,
            health_fraction: 1.0,
            support,
            energy_fraction: duck.energy_fraction(),
            can_run: true,
            can_dive: true,
        };
        let empty = CreatureLandmark {
            kind: ObjectKind::ClockEntrance,
            position: Vec2::ZERO,
            velocity: Vec2::ZERO,
            radius: 0.0,
        };
        let mut landmarks = [empty; 3];
        let mut landmark_count = 0usize;
        if let Some(course) = &duck.terrain.course
            && let Some(portals) = course.portals
        {
            let (ent_open, _) = duck.door_openness();
            if ent_open > 0.0
                && let Some(surface) = course.surfaces.get(portals.entrance.surface)
            {
                let top = duck.layout.floor_y + surface.height;
                landmarks[landmark_count] = CreatureLandmark {
                    kind: ObjectKind::ClockEntrance,
                    position: duck
                        .render_position(Vec2::new(portals.entrance.x, top + duck.radius * 2.0)),
                    velocity: Vec2::ZERO,
                    radius: duck.radius * 1.8,
                };
                landmark_count += 1;
            }
            if let Some(&wp) = course.waypoints.get(duck.active_waypoint())
                && let Some(surface) = course.surfaces.get(wp.surface)
            {
                let top = duck.layout.floor_y + surface.height;
                landmarks[landmark_count] = CreatureLandmark {
                    kind: ObjectKind::Planet,
                    position: duck.render_position(Vec2::new(wp.x, top + duck.radius * 1.5)),
                    velocity: Vec2::ZERO,
                    radius: duck.radius * 1.5,
                };
                landmark_count += 1;
            }
            if duck.exit_visible()
                && let Some(surface) = course.surfaces.get(portals.exit.surface)
            {
                let top = duck.layout.floor_y + surface.height;
                landmarks[landmark_count] = CreatureLandmark {
                    kind: ObjectKind::ClockExit,
                    position: duck
                        .render_position(Vec2::new(portals.exit.x, top + duck.radius * 2.0)),
                    velocity: Vec2::ZERO,
                    radius: duck.radius * 1.8,
                };
                landmark_count += 1;
            }
        }
        body.observe_with_landmarks_filtered_into(
            world,
            sensor,
            context,
            crate::arena::DUCK_COLLISION,
            &landmarks[..landmark_count],
            |id| {
                if id == flaps::body(0) {
                    ObjectKind::ClockEntrance
                } else if id == flaps::body(1) && duck.exit_visible() {
                    ObjectKind::ClockExit
                } else {
                    ObjectKind::OtherSolid
                }
            },
            out,
        )
    }

    /// Claims an automatic duck visit for an external neural brain while
    /// preserving ordinary physics, exit timing, and human `D`/North takeover.
    pub fn claim_duck_for_brain(&mut self) -> bool {
        let Some(duck) = self.duck_visit.as_mut() else {
            return false;
        };
        let world = self.arena.held_mut(Owner::Visit);
        duck.enable_brain_control(world)
    }

    /// Releases a brain-controlled duck visit back to the native scripted duck
    /// controller without touching a human player session.
    pub fn release_duck_from_brain(&mut self) -> bool {
        let Some(duck) = self.duck_visit.as_mut() else {
            return false;
        };
        let world = self.arena.held_mut(Owner::Visit);
        duck.disable_brain_control(world)
    }

    /// Lightweight canonical-meter motion snapshot for the active live duck
    /// visit: `(world_pos, vel, energy_fraction, submerged)`.
    pub fn duck_scene_motion(&self) -> Option<([f32; 2], [f32; 2], f32, bool)> {
        let duck = self.duck_visit.as_ref()?;
        let world = self.arena.held(Owner::Visit);
        let pos = duck.world_position(world?)?;
        let vel = duck.velocity(world).unwrap_or(Vec2::ZERO);
        Some((
            [pos.x, pos.y],
            [vel.x, vel.y],
            duck.energy_fraction(),
            duck.is_submerged(),
        ))
    }

    /// True when an active live duck visit is driven by an external brain and
    /// accepting movement controls (not opening, resetting, or human-owned).
    pub fn duck_brain_controls_active(&self) -> bool {
        self.duck_visit.as_ref().is_some_and(|duck| {
            duck.is_brain_controlled()
                && matches!(duck.phase, EventPhase::Running | EventPhase::Exiting)
        })
    }

    /// Visit-local tick counter for detecting when a fresh duck visit starts.
    pub fn duck_visit_tick(&self) -> Option<u64> {
        self.duck_visit.as_ref().map(|duck| duck.tick)
    }

    /// Live world-space navigation target for an external duck brain on the
    /// current Clock visit (active 2D waypoint/portal or 1D exit/far wall).
    pub fn duck_live_goal(&self) -> Option<NavigationGoal> {
        Some(self.duck_visit.as_ref()?.navigation_goal(false))
    }

    /// Holds or releases the automatic visit timeout for an active duck visit
    /// while an executive director lease keeps the duck on stage.
    pub fn set_duck_director_hold(&mut self, hold: bool) {
        if let Some(duck) = self.duck_visit.as_mut() {
            duck.set_director_hold(hold);
        }
    }

    /// Extends an active duck visit's automatic deadline so a directed `exit`
    /// has ample time to walk physically out of the stage without rewinding
    /// its visit tick.
    pub fn extend_duck_director_exit_window(&mut self) {
        if let Some(duck) = self.duck_visit.as_mut() {
            duck.extend_director_exit_window();
        }
    }

    /// Remaining seconds before the active duck visit's automatic deadline.
    pub fn duck_remaining_seconds(&self) -> Option<f32> {
        self.duck_visit
            .as_ref()
            .map(|duck| duck.remaining_seconds())
    }

    /// Which side the active duck visit's exit door opens on (`Some(true)` =
    /// right exit, `Some(false)` = left exit, `None` when no duck is visiting).
    pub fn duck_exit_side_right(&self) -> Option<bool> {
        self.duck_visit.as_ref().map(|duck| duck.exit_side_right())
    }

    /// Physical body radius of the active duck visit in canonical meters.
    pub fn duck_body_radius(&self) -> Option<f32> {
        self.duck_visit.as_ref().map(|duck| duck.radius)
    }

    /// Current world-space facing direction of the active duck visit
    /// (`Some(true)` = facing right in world coordinates).
    pub fn duck_facing_right(&self) -> Option<bool> {
        self.duck_visit
            .as_ref()
            .map(|duck| duck.facing() * duck.direction > 0.0)
    }

    /// Applies ordinary creature controls to a brain-controlled live duck visit.
    /// Returns `false` if no visit is active or a human has taken over.
    pub fn set_brain_duck_controls(
        &mut self,
        controls: engine_common::brain_controls::CreatureControls,
    ) -> bool {
        let Some(duck) = self.duck_visit.as_mut() else {
            return false;
        };
        if !duck.is_brain_controlled() {
            return false;
        }
        duck.set_controls(controls);
        true
    }
}
