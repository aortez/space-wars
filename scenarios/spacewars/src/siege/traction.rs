//! Resume a real Rockfall run with the ordinary motors. Only the crew in
//! this experiment can choose to drive when the route check calls for a stop.
use super::*;
use engine_rapier::world::{ColliderId, PhysicsWorld};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recovery {
    Exit,
    Roll,
    Cap,
}

impl Recovery {
    pub const ALL: [Self; 3] = [Self::Exit, Self::Roll, Self::Cap];

    pub fn direct(self, second: bool) -> bool {
        self != Self::Exit || second
    }

    /// Five seconds of drive followed by braking. Times are relative to
    /// the end of the original slide or the first squeeze under the cap.
    pub fn input(self, second: bool, tick: u64) -> SurfaceTankAction {
        let drive = match self {
            _ if !(1..=300).contains(&tick) => 0.,
            Self::Cap => {
                if second {
                    -0.6
                } else {
                    0.6
                }
            }
            Self::Roll if tick <= if second { 150 } else { 90 } => -1.,
            _ => 1.,
        };
        SurfaceTankAction {
            drive,
            brake: drive == 0.,
            ..Default::default()
        }
    }
}

impl Siege {
    pub fn recovery(seed: u64, run: Recovery, direct: bool) -> Self {
        let cap = run == Recovery::Cap;
        let (site, ticks) = if cap {
            (Site::Caprock, 150)
        } else {
            (Site::Slide, 420)
        };
        let mut game = Self::new(seed, site);
        for tick in 1..=ticks {
            let (ship, tank) = site.opening(cap, tick);
            game.step(ship, tank);
        }
        game.attach_drive(direct);
        game
    }

    pub(super) fn attach_drive(&mut self, direct: bool) {
        let ticks = self.tick();
        let pose = self
            .world
            .tank_snapshot(self.tank)
            .expect("surviving driver");
        self.world.physics.tanks.drive_probe = Some(tanks::DriveProbe {
            id: self.tank,
            direct,
            refused: false,
            motor: engine_rapier::rover::RoverControl {
                throttle: 0.,
                brake: true,
            },
        });
        let p = self.world.planets[0];
        let mut traction = Traction {
            start: ticks,
            origin: GrainRotation::Wide.rotate(
                pose.assembly.chassis.position - p.position,
                -p.wrapper_angle,
            ),
            direct,
            brake: true,
            ..Default::default()
        };
        traction.record(&self.world, self.tank, self.soil.is_some());
        self.traction = Some(traction);
    }

    /// The pressure meter keeps the original Rockfall clock.
    pub fn elapsed(&self) -> u64 {
        self.tick() - self.traction.as_ref().map_or(0, |r| r.start)
    }

    pub fn set_direct_drive(&mut self, direct: bool) {
        if let Some(meter) = &mut self.traction
            && let Some(probe) = &mut self.world.physics.tanks.drive_probe
        {
            probe.direct = direct;
            meter.direct = direct;
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Traction {
    pub start: u64,
    pub origin: Vec2,
    pub direct: bool,
    pub refused: bool,
    pub brake: bool,
    pub requested: f32,
    pub throttle: f32,
    pub refused_ticks: u64,
    pub powered_ticks: u64,
    /// Signed chassis displacement along the road in the planet's frame.
    pub travel: f32,
    /// Signed rim speeds relative to the hull, positive forward.
    pub rim: [f32; 2],
    /// Tangential speed difference at each wheel's strongest loaded
    /// contact. An airborne wheel has no slip reading.
    pub slip: [Option<f32>; 2],
    /// Mean absolute rim travel and accumulated sliding at both wheels.
    pub rolled: f32,
    pub slid: f32,
    pub tilt: f32,
    pub tipped: Option<u64>,
}

impl Traction {
    pub(crate) fn radial(angle: f32) -> Vec2 {
        GrainRotation::Wide.rotate(Vec2::X, angle).normalized()
    }

    pub(super) fn record(&mut self, state: &SpacewarsState, tank: TankId, tread: bool) {
        let Some(t) = state.tank_snapshot(tank) else {
            return;
        };
        let physics = &state.physics;
        let drive = physics.tanks.drive_probe.expect("traction instrument");
        self.requested = t.command.drive;
        self.throttle = drive.motor.throttle;
        self.brake = drive.motor.brake;
        self.refused = drive.refused;
        self.refused_ticks += u64::from(self.refused);
        self.powered_ticks += u64::from(!self.brake && self.throttle != 0.);
        let p = state.planets[0];
        let body = t.assembly.chassis;
        let pos = GrainRotation::Wide.rotate(body.position - p.position, -p.wrapper_angle);
        self.travel = pos.x - self.origin.x;
        let up = GrainRotation::Wide.rotate(Vec2::Y, body.angle - p.wrapper_angle);
        self.tilt = libm::atan2f(-up.x, up.y).to_degrees();
        if up.y < 0. {
            self.tipped.get_or_insert(state.tick - WARMUP - self.start);
        }
        let radius = physics::tank_spec().wheel_radius;
        self.rim = t
            .assembly
            .wheels
            .map(|w| (body.angular_velocity - w.angular_velocity) * radius);
        let wheels = physics.tanks.wheel_colliders(tank).unwrap();
        self.slip = wheels.map(|wheel| slip(&physics.world, wheel, tread));
        if state.tick - WARMUP == self.start {
            return;
        }
        let half_dt = 0.5 * STEP.as_secs_f32();
        self.rolled += half_dt * (self.rim[0].abs() + self.rim[1].abs());
        self.slid += half_dt * self.slip.into_iter().flatten().sum::<f32>();
    }
}

/// Evaluate both bodies at the same point of a contact that carried impulse.
/// In particular, a rolling stone has its own velocity here.
fn slip(world: &PhysicsWorld, wheel: ColliderId, tread: bool) -> Option<f32> {
    let event = world
        .contact_events()
        .iter()
        .filter(|e| {
            (e.collider_a == wheel || e.collider_b == wheel)
                && e.impulse_magnitude > 0.
                && e.point.is_some()
        })
        .max_by(|a, b| a.impulse_magnitude.total_cmp(&b.impulse_magnitude))?;
    // Keep the recovery experiment's original solver-point gauge.
    // Soil uses the end-of-step tire surface for both work and readout.
    if tread {
        return terrain::fracture::soil::rim_slip(world, event, wheel).map(f32::abs);
    }
    let point = event.point?;
    let velocity = |c| world.velocity_at_point(world.collider_body(c)?, point);
    let difference = velocity(event.collider_a)? - velocity(event.collider_b)?;
    let tangent = Vec2::new(event.normal.y, -event.normal.x).normalized();
    Some(difference.dot(tangent).abs())
}

#[cfg(test)]
mod tests;
