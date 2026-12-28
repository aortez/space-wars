//! Observational free flight uses the solver's silhouettes and quadratic impulse.
//! Only the occupied body crosses the sensor boundary. Future sweeps and
//! hypothetical opponents use the public vehicle design.
use super::*;
use crate::{
    atmosphere::{AtmosphereField, Profile},
    integrity::HealthMap,
};
use engine_rapier::world::drag::{Air, DragModel, DragSection, drag_impulse};

const DT: f32 = 1.0 / 60.0;

#[derive(Debug, Clone, PartialEq)]
pub struct AirBody {
    section: DragSection,
    center: Vec2,
    thickness: f32,
    mass: f32,
    sweep: Option<f32>,
}

impl AirBody {
    pub fn ship(sweep: f32) -> Self {
        let hull = physics::ship_collision_hull_for(ShipForm::Ship, MAX_WING_THETA * sweep);
        let (feet, r) = physics::surface_landing_geometry(ShipForm::Ship);
        Self {
            section: DragSection::polygon_with_discs(&hull, &feet.map(|p| (p, r))),
            center: flight::ship_local_center_of_mass(sweep),
            mass: SHIP_MASS,
            thickness: HealthMap::ship_hull(1.0).section.thickness,
            sweep: Some(sweep),
        }
    }

    /// Before disembarkation the crossing survey needs the standard
    /// unit-density capsule that will leave the hatch.
    pub(in crate::surface_sortie) fn spaceling() -> Self {
        let spec = SurfaceSortieState::spec();
        let ends = [Vec2::Y * spec.half_segment, -Vec2::Y * spec.half_segment];
        let pilot = HealthMap::pilot();
        Self {
            section: DragSection::polygon_with_discs(&ends, &ends.map(|p| (p, spec.radius))),
            center: Vec2::ZERO,
            mass: pilot.volume / pilot.section.thickness,
            thickness: pilot.section.thickness,
            sweep: None,
        }
    }

    fn cannon_round() -> Self {
        Self {
            section: DragSection::polygon_with_discs(&SHELL_BODY, &[]),
            center: Vec2::ZERO,
            mass: weapons::ROUND_MASS,
            thickness: integrity::THICKNESS,
            sweep: None,
        }
    }

    /// Change in linear velocity over a single free-flight step at the COM.
    pub fn delta(&self, air: Air, velocity: Vec2, angle: f32, dt: f32) -> Vec2 {
        if air.density == 0.0 {
            return Vec2::ZERO;
        }
        let area = self.section.projected_width(velocity - air.velocity, angle) * self.thickness;
        if area == 0.0 {
            return Vec2::ZERO;
        }
        drag_impulse(
            velocity,
            self.mass,
            air,
            area,
            DragModel::default().coefficient,
            dt,
        )
        .unwrap_or_default()
            / self.mass
    }

    fn center_motion(&self, motion: PilotMotion) -> (Vec2, Vec2) {
        let arm = self.center.rotate_radians(motion.angle);
        (
            motion.position + arm,
            motion.velocity + Vec2::new(-arm.y, arm.x) * motion.spin,
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PilotAtmosphere {
    /// V1 profiles by public planet index. Overlapping shells contribute together.
    pub profiles: Box<[Profile]>,
    pub density: f32,
    pub relative_velocity: Vec2,
    /// One tick's free-flight change in velocity divided by the tick duration.
    pub acceleration: Vec2,
    #[serde(skip)]
    pub field: AtmosphereField,
    #[serde(skip)]
    pub body: AirBody,
}

impl SurfaceSortieState {
    pub(in crate::surface_sortie) fn pilot_atmosphere(
        &self,
        player: usize,
    ) -> Option<Box<PilotAtmosphere>> {
        let profiles = self.atmosphere_profiles();
        if profiles.is_empty() {
            return None;
        }
        let pilot = &self.pilots[player];
        let id = self.occupied_body(pilot);
        let solver = &self.world.physics.world;
        let motion = solver.motion(id)?;
        let center = solver.center_of_mass(id)?;
        let field = self.atmosphere_field().ok()?;
        let air = field.sample(center).ok()?.air;
        let (thickness, sweep) = match self.location(player) {
            PilotLocation::Aboard(_) => {
                let ship = &self.world.ships[pilot.vehicle.0];
                (
                    ship.health_map().section.thickness,
                    (ship.form == ShipForm::Ship).then(|| flight::sweep(ship)),
                )
            }
            PilotLocation::OnFoot => (HealthMap::pilot().section.thickness, None),
            PilotLocation::InTank(_) => (HealthMap::tank_armor().section.thickness, None),
        };
        let body = AirBody {
            section: solver.drag_section(id).ok()?,
            center: (center - motion.position).rotate_radians(-motion.angle),
            mass: solver.body_mass(id)?,
            thickness,
            sweep,
        };
        Some(Box::new(PilotAtmosphere {
            profiles: profiles.into(),
            density: air.density,
            relative_velocity: motion.linear_velocity - air.velocity,
            acceleration: body.delta(air, motion.linear_velocity, motion.angle, DT) / DT,
            field,
            body,
        }))
    }
}

impl AirBody {
    /// Drag after applying the motor and before displacement. Rebuild the
    /// nominal hull only on a wing change, retaining the measured body otherwise.
    pub fn ship_step(&mut self, field: &AtmosphereField, motion: PilotMotion, sweep: f32) -> Vec2 {
        if self.sweep.is_some_and(|old| old != sweep) {
            *self = AirBody::ship(sweep);
        }
        let (point, velocity) = self.center_motion(motion);
        let air = field.sample(point).unwrap_or_default().air;
        self.delta(air, velocity, motion.angle, DT)
    }
}

impl PilotAtmosphere {
    /// Correct the existing one-second lead along a trial ray. The shooter
    /// supplies the observed target motion. No future target input or terrain
    /// query is available. A round that falls short gets no firing window.
    pub fn cannon_aim(&self, ship: PilotMotion, target: PilotMotion, trial: Vec2) -> Option<Vec2> {
        if self.field.layers().is_empty() {
            return Some(trial);
        }
        let direction = trial.normalized();
        let mut position = ship.position;
        let mut velocity = ship.velocity + direction * CANNON_SHELL_SPEED;
        let mut round = None;
        for tick in 0..60 {
            let t = tick as f32 * DT;
            let air = self.field.sample_after(position, t).ok()?.air;
            if air.density > 0.0 {
                let angle = -direction.angle_radians() + CANNON_SHELL_OMEGA * t;
                velocity += round
                    .get_or_insert_with(AirBody::cannon_round)
                    .delta(air, velocity, angle, DT);
            }
            let gap = target.position + target.velocity * t - position;
            let step = (velocity - target.velocity) * DT;
            if (gap - step).dot(direction) <= 0.0 {
                if round.is_none() {
                    return Some(trial);
                }
                let fraction = gap.dot(direction) / step.dot(direction).max(1.0e-6);
                let miss = gap - step * fraction.clamp(0.0, 1.0);
                return Some(direction * trial.length() + miss);
            }
            position += velocity * DT;
        }
        round.is_none().then_some(trial)
    }

    pub fn motor(&mut self) -> (&AtmosphereField, &mut AirBody) {
        (&self.field, &mut self.body)
    }

    pub fn refresh(&mut self, ship: PilotMotion, planets: &[PilotPlanetObservation]) {
        self.field.advance_storms(DT, 0.);
        self.field.reframe(|i| {
            let m = planets[i].motion;
            (m.position, m.velocity, m.spin)
        });
        let (point, velocity) = self.body.center_motion(ship);
        let air = self.field.sample(point).unwrap_or_default().air;
        self.density = air.density;
        self.relative_velocity = velocity - air.velocity;
        self.acceleration = self.body.delta(air, velocity, ship.angle, DT) / DT;
    }
}

impl PilotAtmosphere {
    /// Local estimate for a straight stop. Weight the current drag by
    /// one half as squared airspeed falls over the braking distance.
    /// Do not rely on continued air for hard clearance limits.
    pub(in crate::surface_sortie) fn stopping_distance(
        air: Option<&Self>,
        relative: Vec2,
        brake: f32,
    ) -> f32 {
        let mut deceleration = brake;
        if let Some(air) = air
            && air.density > 0.0
        {
            let opposing = -air.acceleration.dot(relative.normalized());
            deceleration += 0.5 * opposing.clamp(-brake, brake);
        }
        relative.length_squared() / (2.0 * deceleration)
    }
}

impl PilotObservationV1 {
    pub fn braking_distance(&self, relative: Vec2, brake: f32) -> f32 {
        let air = self
            .atmosphere
            .as_deref()
            .filter(|_| matches!(self.location, PilotLocation::Aboard(_)));
        PilotAtmosphere::stopping_distance(air, relative, brake)
    }

    pub fn flight_acceleration(&self) -> Vec2 {
        match &self.atmosphere {
            Some(air) if matches!(self.location, PilotLocation::Aboard(_)) => {
                self.gravity + air.acceleration
            }
            _ => self.gravity,
        }
    }
}
