//! Physical admission for the normal match scheduler and manual fixtures.
//! Only the scheduler owns payment.

use super::{
    Allegiance, Duration, PlayerId, SurfaceSortieState, Vec2, physics,
    transfer_environment::TransferEnvironment,
};
use crate::{
    bases::{self, BaseId, BaseObservation},
    spaceling_geometry as pilot,
    tanks::{self, TankAssembly, TankId, TankLoss, TankPhase, TankSite, TankSnapshot},
};
use engine_rapier::rover::RoverSpawnPose;

pub const TANK_CANDIDATES: usize = 16;
pub const TANK_RETRY: Duration = Duration::from_millis(500);
/// Metered hull/wheel clearance traversal shared across the entire pass.
pub const TANK_SEARCH_WORK: usize = 131_072;
const FOOTPRINT_INTERVALS: usize = 12;
const SEARCH_HEIGHT: f32 = 4.0;
const DOOR_CLEARANCE: f32 = bases::RAMP_RUN + 2.0 * pilot::RADIUS + 0.1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TankAdmissionError {
    AutomaticProduction,
    InvalidDuration,
    BaseUnavailable,
    AlreadyAssigned,
    AtCapacity,
    RetryLater,
    QueriesStale,
    Unsupported,
    OutOfReach,
    Occupied,
    WorkLimit,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TankSearch {
    pub tick: u64,
    pub retry_in: Duration,
    /// Last completed pass, retained while the scheduler waits to retry.
    pub failure: Option<TankAdmissionError>,
    pub candidates: usize,
    pub ground_rays: usize,
    pub clearance_work: usize,
}

impl SurfaceSortieState {
    pub fn tank_snapshot(&self, tank: TankId) -> Option<TankSnapshot> {
        self.world.tank_snapshot(tank)
    }

    /// Each loss appears once, in the step that retired the actor.
    pub fn tank_losses(&self) -> &[TankLoss] {
        &self.world.tank_losses
    }

    /// A successful call commits just the physical actor. Its ID names the
    /// job through completion. A caller can check payment before this call
    /// and commit it on success in the same exclusive step. No queued work
    /// or automatic retry on failure.
    pub fn try_assemble_tank(
        &mut self,
        base: BaseId,
        owner: PlayerId,
        required: Duration,
    ) -> Result<TankId, TankAdmissionError> {
        if self.production.is_some() {
            return Err(TankAdmissionError::AutomaticProduction);
        }
        self.admit_tank(base, owner, required)
    }

    pub(super) fn admit_tank(
        &mut self,
        base: BaseId,
        owner: PlayerId,
        required: Duration,
    ) -> Result<TankId, TankAdmissionError> {
        use TankAdmissionError::*;
        if required.is_zero() {
            return Err(InvalidDuration);
        }
        let p = &self.world.physics;
        let (&home, _) = p
            .bases
            .live
            .iter()
            .find(|(_, b)| b.id == base)
            .ok_or(BaseUnavailable)?;
        if self.match_outcome().is_some()
            || !self
                .base_project(home)
                .is_some_and(|b| b.operational_for(owner))
        {
            return Err(BaseUnavailable);
        }
        if p.tanks.built_for(home) {
            return Err(AlreadyAssigned);
        }
        if p.tanks.len() >= tanks::MAX_TANKS || !self.room_for_ground_force() {
            return Err(AtCapacity);
        }
        if self
            .tank_search(home)
            .is_some_and(|s| !s.retry_in.is_zero())
        {
            return Err(RetryLater);
        }
        // Breakup can put fragments in play after Rapier's step. Wait for
        // the next reconciliation so even those pieces take part in clearance.
        if p.material_queries_dirty
            || self.world.debris.iter().any(|piece| {
                !piece.dead
                    && piece.kind == crate::DebrisKind::Fragment
                    && p.debris_kind(piece.physics_id).is_none()
            })
        {
            return Err(QueriesStale);
        }
        let mut search = TankSearch {
            tick: self.tick(),
            retry_in: TANK_RETRY,
            ..Default::default()
        };
        let result = search.probe(self, self.base(home).unwrap());
        search.failure = result.as_ref().err().copied();
        self.record_tank_search(home, search);
        let build = TankAssembly::new(TankSite { home, base }, required, self.tick());
        self.world
            .insert_ground_tank(
                result?,
                Some(home),
                Allegiance::Player(owner),
                TankPhase::Assembling(build),
            )
            .ok_or(AtCapacity)
    }

    pub(super) fn advance_tank_assemblies(&mut self, dt: Duration) {
        let builds: Vec<_> = self.world.physics.tanks.assembling().collect();
        for (id, site) in builds {
            let ready = self.world.advance_tank_assembly(
                id,
                self.base(site.home),
                self.committed_owner(site.home),
                dt,
            );
            // The chassis already owns its reservation. If the host has
            // overcommitted the registry, keep the paid build at full work.
            if ready && self.ground_force_slots_used() <= super::surface_forces::MAX_GROUND_FORCES {
                self.world.activate_tank_assembly(id);
            }
        }
    }
}

fn chassis_height() -> f32 {
    let spec = physics::tank_spec();
    spec.wheel_radius + tanks::PLACEMENT_GAP + spec.suspension_rest_length
        - spec.suspension_anchor_height
}

impl TankSearch {
    fn probe(
        &mut self,
        state: &SurfaceSortieState,
        base: BaseObservation,
    ) -> Result<RoverSpawnPose, TankAdmissionError> {
        use TankAdmissionError::*;
        let gravity = state.transfer_environment().map_err(|_| Unsupported)?;
        let spec = physics::tank_spec();
        // Alternate sides, nearest first. Leave a full pilot diameter past
        // each ramp even at the innermost site's nearest wheel.
        let start = DOOR_CLEARANCE + spec.wheel_offset + spec.wheel_radius + 0.1;
        // On level ground the height of the chassis already consumes
        // part of the reach. Still test the real distance after fitting.
        let height = chassis_height();
        let end = (TankAssembly::reach().powi(2) - height.powi(2)).sqrt();
        let mut reason = Unsupported;
        for i in 0..TANK_CANDIDATES {
            let side = if i.is_multiple_of(2) { 1.0 } else { -1.0 };
            let t = (i / 2) as f32 / (TANK_CANDIDATES / 2 - 1) as f32;
            let offset = side * (bases::WIDTH * 0.5 + start + (end - start) * t);
            self.candidates += 1;
            match self.candidate(state, base, &gravity, offset) {
                Ok(pose) => return Ok(pose),
                Err(WorkLimit) => return Err(WorkLimit),
                Err(Occupied) => reason = Occupied,
                Err(OutOfReach) if reason != Occupied => reason = OutOfReach,
                _ => {}
            }
        }
        Err(reason)
    }

    fn candidate(
        &mut self,
        state: &SurfaceSortieState,
        base: BaseObservation,
        gravity: &TransferEnvironment,
        offset: f32,
    ) -> Result<RoverSpawnPose, TankAdmissionError> {
        use TankAdmissionError::*;
        let p = &state.world.physics;
        let spec = physics::tank_spec();
        let from_base = |x| {
            base.motion.position
                + Vec2::new(x, -bases::HEIGHT * 0.5).rotate_radians(base.motion.angle)
        };
        let vertical = -gravity.gravity(from_base(offset)).normalized();
        let mut ground = |at, up: Vec2, height| {
            self.ground_rays += 1;
            p.material_ground_ray(base.home, at + up * height, -up, 2.0 * height)
                .filter(|h| {
                    bases::retained(h.collider, base.home)
                        && h.normal.dot(vertical) >= tanks::SUPPORT_NORMAL
                        && h.normal.dot(up) > tanks::SUPPORT_NORMAL
                })
                .map(|h| h.point)
                .ok_or(Unsupported)
        };
        let left = ground(
            from_base(offset - spec.wheel_offset),
            vertical,
            SEARCH_HEIGHT,
        )?;
        let right = ground(
            from_base(offset + spec.wheel_offset),
            vertical,
            SEARCH_HEIGHT,
        )?;
        let axis = (right - left).normalized();
        let up = Vec2::new(-axis.y, axis.x);
        let surface = (left + right) * 0.5;
        let height = chassis_height();
        let chassis = surface + up * height;
        if up.dot(-gravity.gravity(chassis).normalized()) < tanks::PLACEMENT_NORMAL {
            return Err(Unsupported);
        }
        if TankAssembly::distance_to(base, chassis) > TankAssembly::reach() {
            return Err(OutOfReach);
        }
        let half_span = spec.wheel_offset + spec.wheel_radius;
        // Slope and curvature can bring a corner closer to the door than
        // the candidate offset suggests. Test the fitted envelope as well.
        let away = Vec2::X.rotate_radians(base.motion.angle) * offset.signum();
        let top = height + spec.chassis_half_height;
        let nearest = (surface - base.motion.position).dot(away) - half_span * axis.dot(away).abs()
            + (top * up.dot(away)).min(0.0);
        if nearest < bases::WIDTH * 0.5 + DOOR_CLEARANCE {
            return Err(Occupied);
        }
        // The bearings above fitted the slope. Check the actual wheel
        // positions on it within suspension travel, plus the full span.
        for sign in [-1., 1.] {
            let at = surface + axis * (spec.wheel_offset * sign);
            let hit = ground(at, up, 1.)?;
            if (hit - at).dot(up).abs() > spec.suspension_travel {
                return Err(Unsupported);
            }
        }
        for i in 0..=FOOTPRINT_INTERVALS {
            let at =
                surface + axis * (half_span * (2.0 * i as f32 / FOOTPRINT_INTERVALS as f32 - 1.0));
            let hit = ground(at, up, 1.0)?;
            if (hit - at).dot(up).abs() > tanks::STEP_HEIGHT {
                return Err(Unsupported);
            }
        }
        if !p.world.current_cuboid_is_clear(
            surface + up * (top * 0.5),
            libm::atan2f(axis.y, axis.x),
            Vec2::new(half_span, top * 0.5),
            physics::tank_site_groups(),
            &[],
        ) {
            return Err(Occupied);
        }
        let mut remaining = TANK_SEARCH_WORK - self.clearance_work;
        let pose = state
            .world
            .clear_tank_pose(chassis, -up, surface, up, &mut remaining);
        self.clearance_work = TANK_SEARCH_WORK - remaining;
        pose.ok_or(if remaining == 0 { WorkLimit } else { Occupied })
    }
}
