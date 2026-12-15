//! Shared `creature_polar_v2` observation seam for an on-foot Spacewars pilot.
//!
//! Lets any trained C3 creature brain (Spaceling or Clock Duck) drive an
//! on-foot Spacewars pilot through ordinary [`SurfaceSortieAction`] inputs
//! while keeping scenario code independent of neural network crates.

use super::*;
use engine_common::brain_controls::CreatureControls;
use engine_rapier::world::polar::{
    PolarSensor,
    policy::{CreatureBody, CreatureContext, CreatureLandmark, CreatureObservation, ObjectKind},
};
use std::sync::Arc;

impl SurfaceSortieState {
    /// Cached immutable polar sensor sized to the canonical 0.9 m Spacewars spaceling.
    pub fn pilot_creature_sensor_shared(&self) -> Result<Arc<PolarSensor>, &'static str> {
        let spec = self
            .pilots
            .iter()
            .find_map(|pilot| pilot.body().map(SpacelingAssembly::spec))
            .unwrap_or_else(Self::spec);
        PolarSensor::shared_for_body_length(2.0 * spec.half_height())
    }

    /// Natural on-foot surface waypoint for `player`:
    /// 1. Unowned outpost terminal on the current planet (`surface-sortie`).
    /// 2. Enemy flag on the current planet (`surface-expedition` / `spacewars-terrain`).
    /// 3. Landed ship hatch once the planet is owned and the ship is settled.
    /// 4. Current position while raising a neutral flag.
    pub fn pilot_on_foot_goal(&self, player: usize) -> Option<Vec2> {
        let pilot = self.pilots.get(player)?;
        let body = pilot.body()?;
        let snap = body.snapshot(&self.world.physics.world)?;
        let planet_index = pilot.planet;
        let planet = self.world.planets.get(planet_index)?;

        if let Some(outpost) = self
            .outposts
            .iter()
            .find(|o| o.planet == planet_index && o.owner != Some(pilot.owner))
        {
            return Some(outpost.position(planet));
        }
        if let Some(claim) = self.claim_observation(player, planet_index) {
            if let Some(flag) = claim.flag
                && claim.owner != Some(pilot.owner)
            {
                return Some(flag.position);
            }
            if claim.owner == Some(pilot.owner) && self.vehicle_settled(player) {
                return Some(self.access_position(player));
            }
        } else if self
            .outposts
            .iter()
            .any(|o| o.planet == planet_index && o.owner == Some(pilot.owner))
            && self.vehicle_settled(player)
        {
            return Some(self.access_position(player));
        }
        Some(snap.motion.position)
    }

    /// Emits a gravity-aligned `creature_polar_v2` observation for an on-foot
    /// pilot on a rotating Spacewars planet.
    pub fn pilot_creature_observation_into(
        &self,
        player: usize,
        sensor: &PolarSensor,
        goal_override: Option<Vec2>,
        previous: CreatureControls,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let pilot = self.pilots.get(player).ok_or("invalid pilot seat")?;
        let body = pilot.body().ok_or("pilot is not on foot")?;
        let snap = body
            .snapshot(&self.world.physics.world)
            .ok_or("pilot physics body missing")?;
        let spec = body.spec();
        let planet = self
            .world
            .planets
            .get(pilot.planet)
            .ok_or("pilot planet missing")?;
        let gravity = if pilot.gravity.length_squared() > 1e-6 {
            pilot.gravity
        } else {
            let radial = (planet.position - snap.motion.position).normalized();
            radial * engine_rapier::SURFACE_GRAVITY
        };
        let gravity_mag = gravity.length().max(1.0);
        let height = 2.0 * spec.half_height();
        let jump_height = (spec.jump_speed * spec.jump_speed) / (2.0 * gravity_mag);
        let goal = goal_override
            .or_else(|| self.pilot_on_foot_goal(player))
            .unwrap_or(snap.motion.position);
        let goal_velocity = planet_surface_velocity(planet, goal);

        let creature = CreatureBody {
            id: body.body(),
            body_length: height,
            width: 2.0 * spec.radius,
            height,
            top_speed: spec.walk_speed,
            jump_height,
            gravity,
            health_fraction: match snap.balance {
                SpacelingBalance::Balanced => 1.0,
                SpacelingBalance::Recovering => 0.65,
                SpacelingBalance::KnockedDown => 0.25,
            },
            support: snap.support,
            grip_fraction: body.jetpack().map_or(1.0, |p| p.charge),
            can_run: false,
            can_dive: false,
        };
        let context = CreatureContext {
            goal,
            goal_velocity,
            remaining_seconds: 30.0,
            previous_move: f32::from(previous.move_milli) / 1000.0,
            previous_jump: previous.jump,
            previous_run: false,
            previous_dive: false,
        };
        let landmarks = [CreatureLandmark {
            kind: ObjectKind::ClockExit,
            position: goal,
            velocity: goal_velocity,
            radius: 0.9,
        }];
        let planet_entity = self.world.physics.planet_body(pilot.planet).entity;
        creature.observe_with_landmarks_into(
            &self.world.physics.world,
            sensor,
            context,
            &landmarks,
            |id| {
                if id.entity == planet_entity {
                    ObjectKind::Planet
                } else {
                    ObjectKind::OtherSolid
                }
            },
            out,
        )
    }
}
