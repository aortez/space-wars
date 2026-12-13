use super::*;
use engine_rapier::world::polar::{
    PolarSensor,
    policy::{CreatureBody, CreatureContext, CreatureLandmark, CreatureObservation, ObjectKind},
};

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
        let support = world.surface_contacts(DUCK_COLLIDER).find(|contact| {
            !duck.ledge_attached()
                && contact.normal.y > 0.7
                && contact.separation <= duck.radius * 0.05
        });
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
            grip_fraction: duck.grip_fraction(),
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
        )
    }
}
