//! A single opt-in visit to an owned tank in the control lab. Both flight
//! policies use these same ground decisions and the ordinary player inputs.
use super::*;
use scenario_spacewars::{
    surface_sortie::{SurfaceTankAction, TransferResult, pilot::PilotObservationV1},
    tanks::{TankId, TankLease},
};

#[derive(Clone, Copy, Debug)]
pub(super) struct TankTrip {
    id: TankId,
    started: Option<u64>,
    stage: Stage,
}

#[derive(Clone, Copy, Debug)]
enum Stage {
    LeaveShip,
    Approach,
    Drive { since: u64 },
    Return,
}

impl MaterialMissionPilot {
    /// Request one demonstration at a named tank. The seat must start in its
    /// ship. A reset forgets the request and normal matches never issue one.
    pub fn request_tank_trip(&mut self, id: TankId) {
        self.tank_trip = Some(TankTrip {
            id,
            started: None,
            stage: Stage::LeaveShip,
        });
    }

    pub(super) fn tank_trip_intent(&mut self, o: &MissionObservationV1) -> Option<CombatIntent> {
        let p = &o.local.combat.recovery.flight.pilot;
        let trip = self.tank_trip.as_mut()?;
        let start = *trip.started.get_or_insert(p.tick);
        let intent = trip.next(o, p.tick.saturating_sub(start));
        if let Some(intent) = intent {
            self.goal(MissionGoal::TankTrip, p.tick);
            Some(intent)
        } else {
            self.tank_trip = None;
            self.event(p.tick, "tank_trip_ended", None);
            self.goal(MissionGoal::Select, p.tick);
            Some(CombatIntent::default())
        }
    }
}

impl TankTrip {
    fn next(&mut self, o: &MissionObservationV1, elapsed: u64) -> Option<CombatIntent> {
        let p = &o.local.combat.recovery.flight.pilot;
        let mut intent = CombatIntent::default();
        let input = &mut intent.flight.controls;
        let tank = o.tanks.iter().find(|t| t.id == self.id)?;
        let station = tank.station?;
        // Losing the ship on foot or losing the tank during the drive hands
        // the survivor back to ordinary recovery. A driver must first exit.
        if let PilotLocation::InTank(id) = p.location {
            if id != self.id || tank.lease != TankLease::Crewed(p.spaceling) {
                return None;
            }
            let control = intent.tank.insert(SurfaceTankAction::default());
            if !p.controls_armed {
                return Some(intent);
            }
            let since = match self.stage {
                Stage::Drive { since } => since,
                _ => {
                    self.stage = Stage::Drive { since: p.tick };
                    p.tick
                }
            };
            // A short run away from the ship. Pan and adjust power against
            // the observed settings, then brake and wait for a clear exit.
            if p.ship_available && p.tick - since < 60 {
                let forward = Vec2::X.rotate_radians(tank.motion.angle);
                control.drive = (tank.motion.position - p.ship.position)
                    .dot(forward)
                    .signum();
                control.aim = if station.facing < 0.0 {
                    1.0
                } else {
                    ((station.elevation.to_degrees() - 60.0) * 1.5).clamp(-1.0, 1.0)
                };
                control.power = ((34.0 - station.power) * 5.0).clamp(-1.0, 1.0);
            } else {
                control.brake = true;
                input.interact_held = p.queries_ready && p.transfer == TransferResult::Ready;
            }
            return Some(intent);
        }
        if elapsed > 30 * 60 || !p.ship_available {
            return None;
        }
        if !p.controls_armed || !p.queries_ready {
            return Some(intent);
        }
        match p.location {
            PilotLocation::Aboard(_) => {
                if !matches!(self.stage, Stage::LeaveShip) || tank.lease != TankLease::Ai {
                    return None;
                }
                input.interact_held = p.transfer == TransferResult::Ready
                    && station
                        .hatches
                        .iter()
                        .flatten()
                        .any(|h| h.distance_to(p.ship.position) < 32.0);
            }
            PilotLocation::OnFoot => {
                if matches!(self.stage, Stage::Drive { .. }) {
                    self.stage = Stage::Return;
                }
                if matches!(self.stage, Stage::Return) {
                    approach(p, p.boarding_hatches, None, input);
                    // The first clear hatch can put us on the far side of the
                    // tank. Jump over it instead of walking into its wheel.
                    if let Some(actor) = p.actor {
                        let right = Vec2::new(p.actor_up.y, -p.actor_up.x);
                        let ahead =
                            (tank.motion.position - actor.position).dot(right) * input.horizontal;
                        if p.supported_planet.is_some() {
                            input.primary_held =
                                (0.0..4.0).contains(&ahead) && input.horizontal != 0.0;
                        } else if actor.velocity.dot(p.actor_up) > 0.0 && ahead > -1.5 {
                            input.primary_held = true;
                        }
                    }
                } else {
                    self.stage = Stage::Approach;
                    match tank.lease {
                        TankLease::Ai => approach(p, station.hatches, Some(self.id), input),
                        // Another press would cancel the boarding request.
                        TankLease::Boarding(id) if id == p.spaceling => {}
                        _ => return None,
                    }
                }
            }
            PilotLocation::InTank(_) => unreachable!(),
        }
        Some(intent)
    }
}

fn approach(
    p: &PilotObservationV1,
    floors: [Option<Vec2>; 2],
    target: Option<TankId>,
    input: &mut SurfaceSortieAction,
) {
    let Some(actor) = p.actor else { return };
    let Some(delta) = floors
        .into_iter()
        .flatten()
        .map(|point| point - actor.position)
        .min_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
    else {
        return;
    };
    if delta.length() > 1.5 || p.transfer_tank != target {
        let right = Vec2::new(p.actor_up.y, -p.actor_up.x);
        input.horizontal = delta.dot(right).signum();
    } else if p.transfer == TransferResult::Ready
        || target.is_some() && p.transfer == TransferResult::TankNotSettled
    {
        input.interact_held = true;
    }
}

#[cfg(test)]
mod tests;
