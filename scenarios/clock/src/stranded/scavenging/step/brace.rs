//! An unoccupied step can float long before the other shelf floods.
//! Bring a smaller block beside it and work from that block to secure it.
use super::*;
use engine_rapier::{buoyancy::BuoyancyConfig, spaceling::joinery::Cleat};

/// Let the block settle back toward the step as the grip opens. The
/// carpenter must still get both faces together before making a joint.
const RELEASE_GAP: f32 = 0.1;
const FIT_TICKS: u64 = SECOND;

impl Stranded {
    pub(super) fn brace_step(
        &mut self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        home: Block,
        step: BodyId,
        refuge: Trip,
    ) -> bool {
        let Some(upper) = refuge.site else {
            return false;
        };
        if upper.feet.y <= home.feet.y
            || upper.key[0] == home.key[0]
            || self.shelter.protection(home, Some(step)) == Protection::RepeatedlyExposed
            || world.connection(ledges::seam(step)).is_some()
            || world.connection(home.anchor()).is_some()
            || around.near_crow(home.feet, self.layout.pitch)
        {
            return false;
        }
        let Some(job) = self.plan_cleat(world, around, home, step, refuge.wood) else {
            return false;
        };
        self.send_for_wood(world, around, job)
    }

    fn plan_cleat(
        &self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        home: Block,
        step: BodyId,
        refuge: BodyId,
    ) -> Option<Trip> {
        // Compare the lightest possible flooding here with the water
        // needed to lift the unloaded step. Only brace a level step.
        let [left, right] = self.shelter.depths(home)?;
        let (low, high) = world.body_solid_bounds(step)?;
        let width = high.x - low.x;
        let draft = world.body_mass(step)? / (width * BuoyancyConfig::default().density);
        let pose = world.motion(step)?;
        if left.min(right) <= draft || !still(pose) || high.y - low.y > width {
            return None;
        }
        let top = level_top(world, step, pose)?;
        let Plan::FlyBase { log } = self.shelter.delivery(step)?.plan else {
            return None;
        };
        let stock = around
            .grove
            .iter()
            .find_map(|tree| tree.offcut(world, log, Cut::Cleat(step)))?;
        let motion = world.motion(log)?;
        let from = motion.position.x;
        let way = (top.x - from).signum();
        let half = stock.width.max(stock.length) * 0.5;
        let goal = top.x + way * (width * 0.5 + half + RELEASE_GAP);
        let floor = self.layout.floor_y;
        let landing = Vec2::new(from + way * 1.7, floor);
        let spec = self.spaceling.spec();
        let edge = CELL_HALF * self.layout.pitch;
        let [min, max] = self.floor_span();
        if (goal - home.feet.x).abs() + half > edge
            // Leave the pilot the same landing error allowed for the load.
            || (boots(goal, way, spec) - home.feet.x).abs() + spec.radius + TOLERANCE > edge
            || !(min..=max).contains(&landing.x)
            || around.near_crow(landing, self.layout.pitch)
        {
            return None;
        }
        let job = Trip {
            plan: Plan::Brace {
                log,
                step,
                center: pose.position,
                refuge,
                watch_until: self.until,
            },
            site: Some(home),
            ..Trip::pickup(log, from, goal, landing, self.age)
        };
        job.lift_cost(world, self, stock.mass.mass, floor)?;
        job.can_cut(world, around.grove, floor, motion)
            .then_some(job)
    }

    pub(in crate::stranded::scavenging) fn fit_cleat(
        &mut self,
        world: &mut PhysicsWorld,
        grove: &[Evergreen],
    ) {
        let trip = self.trip.as_mut().expect("fitting a delivered cleat");
        let Plan::Brace { step, .. } = trip.plan else {
            unreachable!()
        };
        let site = trip.site.expect("fitting on a ledge");
        let piece = |id| {
            grove
                .iter()
                .flat_map(Evergreen::offcuts)
                .find(|p| p.body == id)
                .copied()
        };
        let (Some(first), Some(block)) = (piece(step), piece(trip.wood)) else {
            return self.abandon_wood(world);
        };
        let cleat = Cleat {
            step: first,
            block,
            support: ColliderId::new(perch(), ColliderRole::PRIMARY, 0),
        };
        trip.hand = cleat.fitting_point(&self.spaceling, world, self.facing);
        if trip.hand.is_none() || self.perch != Some(site) || world.contains_entity(site.ledge()) {
            return self.abandon_wood(world);
        }
        if self.age - self.since < FIT_TICKS {
            return;
        }
        if !cleat.fasten(
            &self.spaceling,
            world,
            self.facing,
            site.anchor(),
            ledges::seam(step),
        ) {
            return self.abandon_wood(world);
        }
        site.keep_anchor(world, self.layout.pitch);
        trip.hand = None;
        trip.stage = Stage::Delivered;
        self.settle(false, false);
        self.until = self.age + 2 * SECOND;
    }

    /// Correct a slow drift with an ordinary walk while the timber
    /// is anchored. Pushing on a loose log could roll it out from under us.
    pub(in crate::stranded) fn balance_on_step(
        &mut self,
        world: &PhysicsWorld,
        suit: SpacelingSnapshot,
    ) {
        let (Some(site), Some(foot)) = (self.perch, suit.support) else {
            return;
        };
        let step = BodyId::new(foot.collider.entity, BodyRole::PRIMARY);
        if self.shelter.knows_step(step, site)
            && site.braced(world, step)
            && let Some(motion) = world.motion(step)
        {
            let spec = self.spaceling.spec();
            let dx = motion.position.x - self.feet.x;
            if dx.abs() > spec.radius * 0.5 {
                self.control.walk = (dx * 2.).clamp(-0.5, 0.5) / spec.walk_speed;
            }
        }
    }

    /// Leave the secured piece on its own. Check the higher refuge
    /// again in case the digit or the wood moved while we were away.
    pub(in crate::stranded::scavenging) fn return_from_build(
        &mut self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        trip: Trip,
    ) -> bool {
        let Plan::Brace { refuge, .. } = trip.plan else {
            return false;
        };
        if trip.stage != Stage::Delivered || self.perch != trip.site || self.still < STAND_TICKS {
            return false;
        }
        let Some(there) = self.shelter.delivery(refuge).and_then(|job| job.site) else {
            return false;
        };
        let blocks = blocks(self.layout, around.surfaces);
        let Some((site, wood, top)) = self.step_landing(world, &blocks, around, there, refuge)
        else {
            return false;
        };
        if !self.reachable(world, top) {
            return false;
        }
        self.fly_to_step(site, wood, top);
        true
    }

    /// Count the work against the original watch. Keep the upstairs
    /// delivery available for repair if it subsequently washes away.
    pub(in crate::stranded) fn resume_watch(&mut self, wood: ColliderId) {
        if let Some(Trip {
            stage: Stage::Delivered,
            plan:
                Plan::Brace {
                    refuge,
                    watch_until,
                    ..
                },
            ..
        }) = self.trip
            && wood == solid(refuge)
            && let Some(delivery) = self.shelter.delivery(refuge)
        {
            self.trip = Some(delivery);
            if self.phase == Phase::Standing {
                self.until = self.until.max(watch_until);
            }
        }
    }
}
