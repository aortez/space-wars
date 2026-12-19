//! A shower can leave the two loose boards a few centimeters apart.
//! Work from the block so a single pull brings the step toward it.
use super::*;

impl Trip {
    pub(super) fn cleat(self, grove: &[Evergreen], base: PhysicsId) -> Option<Cleat> {
        let Plan::Brace { step, .. } = self.plan else {
            return None;
        };
        Some(Cleat {
            step: offcut(grove, step)?,
            block: offcut(grove, self.wood)?,
            support: ColliderId::new(base, ColliderRole::PRIMARY, 0),
        })
    }
}

impl Stranded {
    pub(in crate::stranded::scavenging) fn resume_fitting(
        &mut self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        mut job: Trip,
    ) -> bool {
        let Plan::Brace {
            step,
            reclaimed: Some(Reclaim::Interrupted(at)),
            ..
        } = job.plan
        else {
            return false;
        };
        let Some(site) = job.site else {
            return false;
        };
        if job.stage != Stage::Abandoned
            || self.age - at >= WATCH_TICKS
            || self.perch == Some(site)
            || !self.shelter.knows_step(step, site)
        {
            return false;
        }

        // Check the taller step for clearance over both pieces. Aim
        // for the center of the shorter block on that same ledge.
        let Some(pair) = job.cleat(around.grove, site.ledge()) else {
            return false;
        };
        let Some(offset) = pair.pull_offset(world, Vec2::Y) else {
            return false;
        };
        let Some(top) = world
            .motion(job.wood)
            .and_then(|pose| level_top(world, job.wood, pose))
        else {
            return false;
        };
        let cells = blocks(self.layout, around.surfaces);
        if (top.x - site.feet.x).abs() + self.spaceling.spec().radius
            > CELL_HALF * self.layout.pitch
            || self
                .step_landing(world, &cells, around, site, step)
                .is_none()
            || around.wet(top)
            || around.near_crow(top, self.layout.pitch)
            || !self.reachable(world, top)
        {
            return false;
        }
        if let Plan::Brace { reclaimed, .. } = &mut job.plan {
            *reclaimed = Some(Reclaim::Positioning(offset.x));
        }
        job.stage = Stage::Aligning;
        job.started = self.age;
        self.trip = Some(job);
        self.fly_to_mark(site, top, None);
        true
    }

    pub(in crate::stranded::scavenging) fn align_step(
        &mut self,
        world: &mut PhysicsWorld,
        suit: SpacelingSnapshot,
        grove: &[Evergreen],
    ) -> bool {
        let job = self.trip.as_mut().expect("aligning a block");
        let Some(pair) = job.cleat(grove, perch()) else {
            return false;
        };
        let Plan::Brace {
            reclaimed: Some(work),
            ..
        } = &mut job.plan
        else {
            return false;
        };
        if self.age - self.since > SETTLE_TICKS
            || self.perch != job.site
            || suit
                .support
                .is_none_or(|foot| foot.collider != solid(job.wood))
            || !ledges::supports(world, perch(), job.wood)
        {
            return false;
        }
        let Some(step) = world.motion(pair.step.body) else {
            return false;
        };
        self.facing = (step.position.x - self.feet.x).signum();
        // One tick on the grip. Holding on lifts the step off the shelf.
        let offset = match *work {
            Reclaim::Positioning(x) => x,
            Reclaim::Pulled(at) => {
                if job.hand.take().is_some() {
                    self.spaceling.release_grip(world);
                }
                if self.age - at < SECOND / 6 {
                    return true;
                }
                0.
            }
            _ => return false,
        };
        if self.still >= STAND_TICKS
            && pair
                .fitting_point(&self.spaceling, world, self.facing)
                .is_some()
        {
            job.stage = Stage::Fitting;
            self.enter(Phase::Standing);
            self.fit_cleat(world, grove);
            return true;
        }

        // Approach the grip slowly. After release, walk back toward
        // the center of the block to let its far edge settle.
        let dx = job.at + offset - self.feet.x;
        if dx.abs() > 0.006 {
            self.control.walk = (8. * dx).clamp(-0.35, 0.35) / self.spaceling.spec().walk_speed;
        } else if self.still >= STAND_TICKS && matches!(work, Reclaim::Positioning(_)) {
            if !still(step)
                || offset * self.facing >= 0.
                || !ledges::supports(world, perch(), pair.step.body)
                || !self
                    .spaceling
                    .try_grip(world, solid(pair.step.body), self.facing)
            {
                return false;
            }
            *work = Reclaim::Pulled(self.age);
            job.hand = self.spaceling.grip(world).map(|grip| grip.point);
            return job.hand.is_some();
        }
        true
    }
}
