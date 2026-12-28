//! Zero-physics-query canonical-meter scene snapshot for Spacewars surface
//! matches and labs. Used by `scene state` and `scene wait` without triggering
//! terrain or landing surveys.

use super::*;

#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceScenePlanet {
    pub id: usize,
    pub pos: [f32; 2],
    pub vel: [f32; 2],
    pub radius: f32,
    pub owner: Option<usize>,
    pub flag_pos: Option<[f32; 2]>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceSceneSeat {
    pub seat: usize,
    pub side: usize,
    pub owned_planets: usize,
    pub pilot_alive: bool,
    pub pilot_health: Option<f32>,
    pub location: PilotLocation,
    /// True when a full starship (not an escape pod) is intact for this seat.
    pub ship_available: bool,
    /// True when either the full starship or its escape pod is still alive.
    pub ship_alive: bool,
    pub ship_form: ShipForm,
    pub ship_pos: [f32; 2],
    pub ship_vel: [f32; 2],
    pub ship_health: f32,
    pub ship_landing_phase: LandingPhase,
    pub pilot_pos: [f32; 2],
    pub pilot_vel: [f32; 2],
    pub pilot_posture: &'static str,
    pub pilot_goal: Option<[f32; 2]>,
    pub ship_orders: Option<ship_episode::ShipOrders>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceSceneSnapshot {
    pub tick: u64,
    pub planets: Vec<SurfaceScenePlanet>,
    pub seats: Vec<SurfaceSceneSeat>,
    pub match_over: bool,
    pub winner: Option<String>,
}

impl SurfaceSortieState {
    /// Captures a compact canonical-meter snapshot of planets, ships, pilots,
    /// and match scores directly from synced physics motions (zero queries).
    pub fn scene_snapshot(&self) -> SurfaceSceneSnapshot {
        let planets = self
            .world
            .planets
            .iter()
            .enumerate()
            .map(|(id, planet)| {
                let frame = motion::SurfaceFrame::read(&self.world.physics, id);
                let flag_pos = self
                    .claims
                    .iter()
                    .find(|claim| claim.planet == id)
                    .and_then(|claim| claim.flag_world_position(frame))
                    .map(|p| [p.x, p.y]);
                SurfaceScenePlanet {
                    id,
                    pos: [frame.position.x, frame.position.y],
                    vel: [frame.linear_velocity.x, frame.linear_velocity.y],
                    radius: planet.radius * BODY_BOUNDS_RADIUS_SCALE,
                    owner: planet.owner_id,
                    flag_pos,
                }
            })
            .collect();

        let seat_owned = self.seat_owned_planet_counts();
        let seats = self
            .pilots
            .iter()
            .enumerate()
            .map(|(seat, pilot)| {
                let ship = &self.world.ships[pilot.vehicle.0];
                let ship_body = self.world.physics.ship_body(pilot.vehicle.0);
                let (ship_pos, ship_vel) = self
                    .world
                    .physics
                    .world
                    .motion(ship_body)
                    .map_or((ship.position, ship.velocity), |m| {
                        (m.position, m.linear_velocity)
                    });
                let ship_alive = !ship.dead && ship.owner_id == pilot.owner.index();
                let ship_health = if ship_alive && ship.life_max > 0.0 {
                    (ship.life / ship.life_max).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let location = self.location(seat);
                let pilot_alive = pilot.vitals.is_none_or(|v| v.alive());
                let pilot_health = pilot
                    .vitals
                    .map(|v| (v.health / match_rules::PILOT_HEALTH).clamp(0.0, 1.0));
                let snapshot = self.spaceling_snapshot(seat);
                let tank = pilot.tank();
                let chassis = tank.and_then(|t| self.tank_chassis(t));
                let (pilot_pos, pilot_vel, pilot_posture) = if !pilot_alive {
                    let pos = snapshot.map_or(ship_pos, |s| s.motion.position);
                    ([pos.x, pos.y], [0.0, 0.0], "dead")
                } else if let Some(s) = snapshot {
                    let posture = match s.balance {
                        SpacelingBalance::KnockedDown => "knocked_down",
                        SpacelingBalance::Recovering => "recovering",
                        SpacelingBalance::Balanced if s.grounded() => "grounded",
                        SpacelingBalance::Balanced => "airborne",
                    };
                    (
                        [s.motion.position.x, s.motion.position.y],
                        [s.motion.linear_velocity.x, s.motion.linear_velocity.y],
                        posture,
                    )
                } else if let Some(c) = chassis {
                    (
                        [c.position.x, c.position.y],
                        [c.linear_velocity.x, c.linear_velocity.y],
                        "in_tank",
                    )
                } else {
                    ([ship_pos.x, ship_pos.y], [ship_vel.x, ship_vel.y], "aboard")
                };

                let pilot_goal = (location == PilotLocation::OnFoot)
                    .then(|| self.pilot_on_foot_goal(seat))
                    .flatten()
                    .map(|g| [g.position.x, g.position.y]);
                let ship_orders = matches!(location, PilotLocation::Aboard(_))
                    .then(|| self.ship_live_orders(seat))
                    .flatten();

                SurfaceSceneSeat {
                    seat,
                    side: self.world.seat_side(seat).index(),
                    owned_planets: seat_owned.get(seat).copied().unwrap_or(0),
                    pilot_alive,
                    pilot_health,
                    location,
                    ship_available: self.vehicle_available(seat),
                    ship_alive,
                    ship_form: ship.form,
                    ship_pos: [ship_pos.x, ship_pos.y],
                    ship_vel: [ship_vel.x, ship_vel.y],
                    ship_health,
                    ship_landing_phase: pilot.landing.phase,
                    pilot_pos,
                    pilot_vel,
                    pilot_posture,
                    pilot_goal,
                    ship_orders,
                }
            })
            .collect();

        SurfaceSceneSnapshot {
            tick: self.world.tick,
            planets,
            seats,
            match_over: self.match_outcome().is_some(),
            winner: self.match_result_message(),
        }
    }
}
