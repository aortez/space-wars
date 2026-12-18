//! Recover a joined pair after the digit supporting it disappears.
//! One hand means two trips. Lift the step from the short block, then
//! return for the block if the pilot can still use the second refuge.
use super::*;
use engine_rapier::spaceling::joinery::Cleat;

/// Maximum error when centering the boots for a lift off the block.
const CENTER_TOLERANCE: f32 = 0.035;

impl Stranded {
    /// Look for the missing footing at the next watch. Finish a flight
    /// or walk in progress before deciding where to search.
    pub(in crate::stranded) fn notice_fall(&mut self) {
        if self.phase == Phase::Standing
            && self
                .fastened
                .is_some_and(|(step, _)| !self.shelter.knows_step(step.wood, step.site))
        {
            self.until = self.until.min(self.age + WORK_PAUSE);
        }
    }

    /// A floor search only makes sense if the pair could have stayed
    /// below the old cell. A downpour or deep water erases the trail.
    pub(in crate::stranded) fn forget_washed_pair(&mut self, around: Surroundings<'_>) {
        if let Some((step, _)) = self.fastened
            && !self.shelter.knows_step(step.wood, step.site)
            && (around
                .rain_step
                .is_some_and(|r| r.tick < crate::rain::RAINING_TICKS)
                || around.wet(Vec2::new(
                    step.at,
                    self.layout.floor_y + self.spaceling.spec().half_height(),
                )))
        {
            self.fastened = None;
        }
    }

    /// Only remember a place to look. The old cell and its readings
    /// have already gone. Commit to at most one search for the pair.
    pub(super) fn seek_pair(&mut self, world: &PhysicsWorld, around: Surroundings<'_>) -> bool {
        let Some((step, block)) = self.fastened else {
            return false;
        };
        if self.shelter.knows_step(step.wood, step.site) || world.contains_joint(step.site.anchor())
        {
            return false;
        }
        self.fastened = None;
        self.repair_step(world, around, step, Some(block))
    }

    /// Rain can catch the pilot on the loose step on either side of
    /// the return trip. Keep an escape route until the fit succeeds.
    pub(in crate::stranded) fn salvaged(&self, wood: BodyId) -> bool {
        self.restored_step() == Some(wood)
            || self.trip.is_some_and(|job| {
                matches!(job.plan,
                Plan::Brace { reclaimed: Some(_), step, .. } if step == wood)
            })
    }

    pub(in crate::stranded) fn restored_step(&self) -> Option<BodyId> {
        let job = self.trip?;
        (matches!(job.plan, Plan::Salvage { .. }) && job.stage == Stage::Delivered)
            .then_some(job.wood)
    }

    /// Check the block on the return trip before closing the hand.
    /// Both the timber and the route home may have moved.
    pub(super) fn can_reclaim(&self, world: &PhysicsWorld, job: Trip, motion: BodyMotion) -> bool {
        resting(world, job.wood, motion)
            && !self
                .spaceling
                .visible_material(world, |id| id == solid(job.wood))
                .is_empty()
            && world
                .body_mass(job.wood)
                .and_then(|mass| job.lift_cost(world, self, mass, self.layout.floor_y))
                .is_some()
    }

    /// The block to land on and the refuge to keep in reach if rain
    /// cuts off the approach. A lost pair can leave one other step.
    pub(in crate::stranded) fn boarding(&self) -> Option<(ColliderId, Block)> {
        let job = self.trip?;
        let (Stage::Approaching, Plan::Salvage { block, .. }) = (job.stage, job.plan) else {
            return None;
        };
        let refuge = self
            .shelter
            .steps()
            .next()
            .map(|(_, site)| site)
            .or(job.site)?;
        Some((solid(block), refuge))
    }

    /// Called only after a sighting on the ground. Check the joint and
    /// the loaded route before spending charge to get onto the block.
    pub(super) fn board_pair(
        &mut self,
        world: &PhysicsWorld,
        mut trip: Trip,
        block: BodyId,
        load: f32,
        height: f32,
        sites: &[Block],
    ) -> bool {
        let Plan::FlyBase { log } = trip.plan else {
            return false;
        };
        let seam = ledges::seam(trip.wood);
        let Some(joint) = world.connection(seam) else {
            return false;
        };
        if joint.failure.is_some() || joint.body != trip.wood || joint.root_body != block {
            return false;
        }
        let Some(motion) = world.motion(block).filter(|&m| still(m)) else {
            return false;
        };
        let Some(top) = step::level_top(world, block, motion) else {
            return false;
        };
        let side = (top.x - trip.at).signum();
        trip.plan = Plan::Salvage {
            log,
            block,
            side,
            stance: self.spaceling.spec().radius + CENTER_TOLERANCE,
        };
        if !trip.plan_lift(world, self, load, height, sites)
            || !self.approach_wood(world, top, true)
        {
            return false;
        }
        trip.landing = top;
        self.trip = Some(trip);
        true
    }

    /// Keep a free hand at the seam for a full second. Recheck the route
    /// and the live joint before exchanging the weld for a real grip.
    pub(super) fn work_seam(
        &mut self,
        world: &mut PhysicsWorld,
        suit: SpacelingSnapshot,
        grove: &[Evergreen],
    ) -> Option<Trip> {
        let mut trip = self.trip?;
        let Plan::Salvage { block, .. } = trip.plan else {
            return None;
        };
        let pair = resting_pair(world, grove, trip.wood, block, self.layout.floor_y)?;
        if suit.support?.collider != solid(block) {
            return None;
        }
        let here = world.motion(block)?.position.x;
        if (trip.at - trip.from).abs() > TOLERANCE {
            return None;
        }
        let seam = ledges::seam(trip.wood);
        let hand = pair.dismantling_point(&self.spaceling, world, self.facing, seam);
        if trip.stage == Stage::Approaching {
            if self.age - self.since > SETTLE_TICKS {
                return None;
            }
            // Walk to the middle of the block before reaching down.
            let dx = here - self.feet.x;
            if dx.abs() > CENTER_TOLERANCE {
                self.control.walk = (6. * dx).clamp(-0.5, 0.5) / self.spaceling.spec().walk_speed;
                return Some(trip);
            }
            if self.still < STAND_TICKS || hand.is_none() {
                return Some(trip);
            }
            trip.stage = Stage::Dismantling;
            self.enter(Phase::Standing);
        }
        trip.hand = Some(hand?);
        if self.age - self.since >= CUT_TICKS {
            trip.lift_cost(
                world,
                self,
                world.body_mass(trip.wood)?,
                self.layout.floor_y,
            )?;
            if !pair.dismantle(&self.spaceling, world, self.facing, seam)
                || !self
                    .spaceling
                    .try_grip(world, solid(trip.wood), self.facing)
            {
                return None;
            }
            trip.hand = Some(self.spaceling.grip(world)?.point);
            trip.stage = Stage::Carrying;
            self.lift(trip);
        }
        Some(trip)
    }
}

/// Both pieces can land on a low bank. Only trust a level surface
/// resting on the arena floor. The hand checks the shared support
/// again at the seam before it can undo the joint.
pub(super) fn work_surface(
    world: &PhysicsWorld,
    wood: BodyId,
    floor: f32,
) -> Option<(ColliderId, f32)> {
    let contact = world
        .surface_contacts(solid(wood))
        .find(|c| c.normal.y > 0.8)?;
    let support = contact.collider;
    if canonical::ARENA_FLOOR.contains(&support.entity.value()) {
        return Some((support, floor));
    }
    let base = world.collider_body(support)?;
    let (_, top) = world.body_solid_bounds(base)?;
    (contact.normal.y > 0.98
        && (top.y - contact.position.y).abs() <= FLOOR_GAP
        && top.y > floor
        && top.y <= floor + flight::CLEARANCE
        && resting(world, base, world.motion(base)?))
    .then_some((support, top.y))
}

fn resting_pair(
    world: &PhysicsWorld,
    grove: &[Evergreen],
    step: BodyId,
    block: BodyId,
    floor: f32,
) -> Option<Cleat> {
    let (support, _) = work_surface(world, block, floor)?;
    Some(Cleat {
        step: offcut(grove, step)?,
        block: offcut(grove, block)?,
        support,
    })
}
