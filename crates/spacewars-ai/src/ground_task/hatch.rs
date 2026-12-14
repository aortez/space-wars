//! Try one local repair before routing to a farther entrance. The same
//! controller can work on either side of a ship or an escape pod.
use super::*;
use engine_rapier::spaceling::clearance::Clearance;
use scenario_spacewars::surface_sortie::{SurfaceHand, pilot::PilotObservationV1};

#[derive(Debug, Clone)]
pub(super) struct HatchWork {
    side: usize,
    attempt: Clearance,
    approach_since: Option<u64>,
}

impl HatchWork {
    fn start(p: &PilotObservationV1, actor: Vec2) -> Option<Self> {
        let SurfaceHand::Reachable { object, point } = p.hand? else {
            return None;
        };
        // Only try something between us and a nearby, obstructed door.
        let right = Vec2::new(p.actor_up.y, -p.actor_up.x);
        let (side, door) = p
            .hatch_positions()
            .into_iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| actor.distance_to(*a).total_cmp(&actor.distance_to(*b)))?;
        let away = (actor - door).dot(right);
        if p.boarding_hatches[side].is_some()
            || p.transfer_tank.is_some()
            || !matches!(
                p.transfer,
                TransferResult::TooFar | TransferResult::ExitBlocked
            )
            || (point - door).dot(right).abs() > HATCH_APPROACH_RANGE
            || (actor - door).dot(p.actor_up).abs() > HATCH_APPROACH_RANGE + HALF_HEIGHT
            || (actor - point).dot(right) * away <= 0.
        {
            return None;
        }
        Some(Self {
            side,
            attempt: Clearance::new(object, away),
            approach_since: None,
        })
    }
}

impl GroundNavigationTask {
    pub(super) fn clear_hatch(
        &mut self,
        p: &PilotObservationV1,
        actor: Vec2,
    ) -> Option<SurfaceSortieAction> {
        let grounded = p.supported_planet == Some(p.planet.index) && p.balanced;
        let landed = p.ship_available
            && p.landing.phase == LandingPhase::Landed
            && p.landing.planet == Some(p.planet.index);
        if self.hatch.is_none() && grounded && landed {
            self.hatch = Some(HatchWork::start(p, actor)?);
            self.clear_route();
            self.map = None;
            self.telemetry.target = None;
        }
        let hatch = self.hatch.as_mut()?;
        // If the ship moved just as we took hold, the button must come
        // up for a tick before the hand can release the load.
        if hatch.attempt.finished() && !matches!(p.hand, Some(SurfaceHand::Holding { .. })) {
            // Jetpack surveys omit the crossing while the hull rocks. Let
            // it settle before committing to a walk around the whole planet.
            if grounded
                && self.telemetry.path.is_empty()
                && p.landing.phase == LandingPhase::Settling
                && p.transfer == TransferResult::ShipNotSettled
                && p.tick
                    .saturating_sub(*self.hatch_unsettled_since.get_or_insert(p.tick))
                    < 4 * 60
            {
                self.telemetry.goal = GroundGoal::WaitForShip;
                return Some(SurfaceSortieAction::default());
            }
            // Often the first opening is just out of reach. A step back
            // toward the door can avoid a long route across the hull.
            let target = p.boarding_hatches[hatch.side]?;
            let dx = (target - actor).dot(Vec2::new(p.actor_up.y, -p.actor_up.x));
            if landed
                && grounded
                && p.transfer == TransferResult::TooFar
                && actor.distance_to(target) < HATCH_APPROACH_RANGE + 1.
                && p.tick
                    .saturating_sub(*hatch.approach_since.get_or_insert(p.tick))
                    < 30
            {
                self.telemetry.goal = GroundGoal::Walk;
                return Some(SurfaceSortieAction {
                    horizontal: dx.signum() * 0.2,
                    ..Default::default()
                });
            }
            return None;
        }
        let along = (actor - p.ship.position).rotate_radians(-p.ship.angle).x;
        let clear = p.boarding_hatches[hatch.side].is_some() || p.ship_transfer_ready();
        if !p.ship_available
            || p.landing.planet != Some(p.planet.index)
            || !matches!(
                p.landing.phase,
                LandingPhase::Landed | LandingPhase::Settling
            )
        {
            hatch.attempt.abandon();
        }
        let input = hatch
            .attempt
            .decide(p.hand, clear, grounded, along, 1. / 60.);
        let step = hatch.attempt.step();
        if self.telemetry.clearance != Some(step) {
            self.telemetry.last_progress_tick = p.tick;
            self.telemetry.clearance = Some(step);
        }
        self.telemetry.goal = GroundGoal::ClearHatch;
        Some(SurfaceSortieAction {
            horizontal: input.walk,
            brake_held: input.toggle,
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests;
