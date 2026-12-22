use super::*;
use engine_rapier::navigation::NavigationGoal;
use engine_rapier::world::polar::{
    PolarSensor,
    policy::{
        CreatureBody, CreatureContext, CreatureLandmark, CreatureObservation, ObjectKind, Observer,
    },
};

/// Samples swimmable water coverage (`0.0..=1.0` per polar cell) over `pools`,
/// matching [`engine_water::WaterWorld::sample_pools`] cell for cell while
/// rejecting empty pools and out-of-bounds bands/cells in L1 cache.
pub(crate) fn sample_water_coverage_into(
    sensor: &PolarSensor,
    origin: Vec2,
    angle: f32,
    pools: &[engine_water::Pool],
    out: &mut Vec<f32>,
) {
    if pools.is_empty() {
        out.clear();
        return;
    }
    let mut wet_pools: Vec<(&engine_water::Pool, [f32; 4])> = Vec::with_capacity(pools.len());
    let mut bounds: Vec<[f32; 4]> = Vec::with_capacity(pools.len());
    for pool in pools {
        if let Some(b) = pool.wet_bounds() {
            wet_pools.push((pool, b));
            bounds.push(b);
        }
    }
    if bounds.is_empty() {
        out.clear();
        return;
    }
    sensor.sample_point_coverage_into(
        origin,
        angle,
        &bounds,
        |pt| {
            wet_pools.iter().any(|&(pool, b)| {
                pt.x >= b[0]
                    && pt.x <= b[1]
                    && pt.y >= b[2]
                    && pt.y <= b[3]
                    && pool.contains_point(pt)
            })
        },
        out,
    );
}

impl DuckEvent {
    /// Course order, independent of which edge the duck entered from.
    pub(super) fn wall_targets(&self) -> [Vec2; 3] {
        let at = |x| self.render_position(Vec2::new(x, self.layout.floor_y + self.radius));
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
        self.duck_polar_observation_with_water_map_into(sensor, context, true, out)
    }

    /// Like [`Self::duck_polar_observation_into`], with an explicit toggle for
    /// sampling the polar `water_coverage` map (used by masked-vision A/B
    /// controls to share the exact v8 network shape while keeping immersion,
    /// dive reserve, and recharge state intact).
    pub fn duck_polar_observation_with_water_map_into(
        &self,
        sensor: &PolarSensor,
        context: CreatureContext,
        include_water_map: bool,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let duck = self.duck_visit.as_ref().ok_or("no duck visit")?;
        let world = self
            .arena
            .held(Owner::Visit)
            .ok_or("duck arena unavailable")?;
        let diameter = 2. * duck.radius;
        let support = duck.support_contact(world);
        let pools = self.duck_water_pools();
        let submerged_fraction = duck.submerged_fraction(world, pools);
        let (dive_reserve_fraction, dive_recharging) = duck.dive_reserve_state();
        let gravity = world.gravity()
            * world
                .gravity_scale(DUCK_BODY)
                .ok_or("duck has not spawned")?;
        let body = CreatureBody {
            id: DUCK_BODY,
            body_length: diameter,
            width: diameter,
            height: diameter,
            top_speed: duck.movement.speed(Gait::Sprint(1.0)),
            jump_height: duck.movement.jump_height,
            gravity,
            health_fraction: 1.0,
            support,
            energy_fraction: duck.energy_fraction(),
            ledge_grip: duck.ledge_grip_local(),
            submerged_fraction,
            dive_reserve_fraction,
            dive_recharging,
            can_run: true,
            can_dive: true,
        };
        let empty = CreatureLandmark {
            kind: ObjectKind::ClockEntrance,
            position: Vec2::ZERO,
            velocity: Vec2::ZERO,
            radius: 0.0,
        };
        let mut landmarks = [empty; 2];
        let mut landmark_count = 0usize;
        if let Some(course) = &duck.terrain.course
            && let Some(portals) = course.portals
        {
            let (ent_open, _) = duck.door_openness();
            if ent_open > 0.0 {
                let top = duck.layout.floor_y + course.surfaces[portals.entrance.surface].height;
                landmarks[landmark_count] = CreatureLandmark {
                    kind: ObjectKind::ClockEntrance,
                    position: duck
                        .render_position(Vec2::new(portals.entrance.x, top + duck.radius * 2.0)),
                    velocity: Vec2::ZERO,
                    radius: duck.radius * 1.8,
                };
                landmark_count += 1;
            }
            if duck.exit_visible() {
                let top = duck.layout.floor_y + course.surfaces[portals.exit.surface].height;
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
        body.observe_with_landmarks_into(
            world,
            sensor,
            context,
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
        )?;
        if include_water_map
            && !pools.is_empty()
            && let Some(motion) = world.motion(DUCK_BODY)
        {
            let angle = Observer::upright_angle(gravity);
            sample_water_coverage_into(
                sensor,
                motion.position,
                angle,
                pools,
                &mut out.geometry.water_cells,
            );
        }
        Ok(())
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
