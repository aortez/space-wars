//! Shared `creature_polar_v2` observation seam for an on-foot Spacewars pilot.
//!
//! Lets any trained C3 creature brain (Spaceling or Clock Duck) drive an
//! on-foot Spacewars pilot through ordinary [`SurfaceSortieAction`] inputs
//! while keeping scenario code independent of neural network crates.

use super::*;
use engine_common::brain_controls::SpacelingControls;
use engine_rapier::navigation::NavigationGoal;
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

    /// Natural on-foot surface waypoint for `player`. Capture, claiming and
    /// boarding each use the scenario's own interaction checks.
    /// 1. Unowned outpost terminal on the current planet (`surface-sortie`).
    /// 2. Enemy flag on the current planet (`surface-expedition` / `spacewars-terrain`).
    /// 3. Landed ship hatch once the planet is owned and the ship is settled.
    /// 4. Current position while raising a neutral flag.
    pub fn pilot_on_foot_goal(&self, player: usize) -> Option<NavigationGoal> {
        let pilot = self.pilots.get(player)?;
        let body = pilot.body()?;
        let planet_index = pilot.planet;
        let planet = self.world.planets.get(planet_index)?;
        // Local to this pilot's visit, independent of the planet's rotation.
        const HOLD: u64 = 0;
        const HATCH: u64 = 1;
        const FLAG: u64 = 2;
        const OUTPOST: u64 = 3;
        let goal = |id, position| {
            Some(NavigationGoal::target(
                id,
                position,
                planet_surface_velocity(planet, position),
            ))
        };

        if let Some((i, outpost)) = self
            .outposts
            .iter()
            .enumerate()
            .find(|(_, o)| o.planet == planet_index && o.owner != Some(pilot.owner))
        {
            return goal(OUTPOST + i as u64, outpost.position(planet));
        }
        if let Some(claim) = self.claim_observation(player, planet_index) {
            if let Some(flag) = claim.flag
                && claim.owner != Some(pilot.owner)
            {
                return goal(FLAG, flag.position);
            }
            if claim.owner == Some(pilot.owner) && self.vehicle_settled(player) {
                return goal(HATCH, self.access_position(player));
            }
        } else if self
            .outposts
            .iter()
            .any(|o| o.planet == planet_index && o.owner == Some(pilot.owner))
            && self.vehicle_settled(player)
        {
            return goal(HATCH, self.access_position(player));
        }
        goal(
            HOLD,
            body.snapshot(&self.world.physics.world)?.motion.position,
        )
    }

    /// Emits a gravity-aligned `spaceling_polar_v1` observation for an on-foot
    /// pilot on a rotating Spacewars planet.
    pub fn pilot_creature_observation_into(
        &self,
        player: usize,
        sensor: &PolarSensor,
        goal_override: Option<NavigationGoal>,
        previous: SpacelingControls,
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
            .ok_or("pilot waypoint unavailable")?;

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
            energy_fraction: body.energy(),
            can_run: false,
            can_dive: false,
        };
        let context = CreatureContext {
            goal,
            remaining_seconds: 30.0,
            previous_move: f32::from(previous.move_milli) / 1000.0,
            previous_jump: previous.jump,
            previous_run: false,
            previous_dive: false,
        };
        let landmarks = [CreatureLandmark {
            kind: ObjectKind::ClockExit,
            position: goal.position,
            velocity: goal.velocity,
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
        )?;
        out.self_goal[27] = f32::from(previous.move_milli) / 1000.0;
        out.self_goal[28] = if previous.jump { 1.0 } else { 0.0 };
        out.self_goal[29] = if previous.grip { 1.0 } else { 0.0 };
        out.self_goal[30] = if previous.tool { 1.0 } else { 0.0 };
        let pack = body.jetpack();
        let grip = body.grip(&self.world.physics.world);
        let hand_holding = grip.is_some();
        let hand_stalled = grip.is_some_and(|g| {
            matches!(
                g.motion,
                engine_rapier::spaceling::grip::GripMotion::Stalled
            )
        });
        out.spaceling_extras = [
            if pack.is_some() { 1.0 } else { 0.0 },
            if pack.is_some_and(|p| p.active) {
                1.0
            } else {
                0.0
            },
            match snap.balance {
                SpacelingBalance::Balanced => 0.0,
                SpacelingBalance::Recovering => 0.5,
                SpacelingBalance::KnockedDown => 1.0,
            },
            0.0,
            0.0,
            0.0,
            0.0,
            if hand_holding { 1.0 } else { 0.0 },
            if hand_stalled { 1.0 } else { 0.0 },
            0.0,
        ];
        Ok(())
    }
}
