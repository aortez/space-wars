//! An unoccupied step can float long before the other shelf floods.
//! Bring a smaller block beside it and work from that block to secure it.
use super::*;
use engine_rapier::{buoyancy::BuoyancyConfig, spaceling::joinery::Cleat};

/// Let the block settle back toward the step as the grip opens. The
/// carpenter must still get both faces together before making a joint.
const RELEASE_GAP: f32 = 0.1;
/// Aim for the first centimeter inside the edge. Further in, the
/// load can settle on top of the step instead of tipping off it.
const TIP_INSET: f32 = 0.01;
const FIT_TICKS: u64 = SECOND;

impl Trip {
    // Aim toward the far edge, then judge the drop from the actual
    // suspended center. The block needs to pivot on the near edge.
    pub(super) fn set_down(&self, site: Block, spec: SpacelingSpec) -> Vec2 {
        if let Plan::Brace {
            center,
            lip: Some(lip),
            ..
        } = self.plan
        {
            return Vec2::new(2. * center.x - lip.x - self.way() * LANDING_GAP, lip.y);
        }
        Vec2::new(boots(self.goal, self.way(), spec), site.feet.y)
    }

    pub(in crate::stranded) fn load_support(&self) -> PhysicsId {
        match self.plan {
            Plan::Brace {
                step, lip: Some(_), ..
            } => step.entity,
            _ => perch(),
        }
    }

    /// A stopped walk means open the hand. No safe footing means abort.
    pub(in crate::stranded::scavenging) fn release_walk(
        &self,
        world: &PhysicsWorld,
        suit: SpacelingSnapshot,
        spec: SpacelingSpec,
    ) -> Option<f32> {
        let support = suit.support?.collider.entity;
        if (self.at - self.goal).abs() > TOLERANCE
            || (self.site.is_some() && support != self.load_support())
        {
            return None;
        }
        let Plan::Brace {
            step,
            center,
            lip: Some(lip),
            ..
        } = self.plan
        else {
            return Some(0.);
        };
        let edge = world.motion(step)?.position.x + (lip.x - center.x);
        let inset = self.way() * (self.at - edge);
        if (0.0..=TIP_INSET).contains(&inset) {
            return Some(0.);
        }
        Some(self.way() * ((TIP_INSET - inset) * 6.).clamp(-0.2, 0.2) / spec.walk_speed)
    }
}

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
        // Leave room for both the pilot and the load to miss a
        // little. If the outside is too narrow, land on the old step
        // and let the block tip off its near edge instead.
        let room = (boots(goal, way, spec) - home.feet.x).abs() + spec.radius + TOLERANCE;
        let (goal, lip) = if room <= edge {
            (goal, None)
        } else {
            let lip = top - Vec2::X * (way * width * 0.5);
            if width < HAND_OFFSET + LANDING_GAP || (top.x - home.feet.x).abs() + width * 0.5 > edge
            {
                return None;
            }
            (lip.x - way * half, Some(lip))
        };
        if (goal - from) * way <= 0.
            || (goal - home.feet.x).abs() + half + TOLERANCE > edge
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
                lip,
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
        let (Some(first), Some(block), Some(target)) =
            (piece(step), piece(trip.wood), world.motion(step))
        else {
            return self.abandon_wood(world);
        };
        let cleat = Cleat {
            step: first,
            block,
            support: ColliderId::new(perch(), ColliderRole::PRIMARY, 0),
        };
        // Turn back toward the step after hopping onto the block.
        self.facing = (target.position.x - self.feet.x).signum();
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
    pub(in crate::stranded) fn return_from_build(
        &mut self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        trip: Trip,
    ) -> bool {
        let Plan::Brace {
            refuge,
            watch_until,
            ..
        } = trip.plan
        else {
            return false;
        };
        // Rain can catch the pilot on the work site. Once steady,
        // resume the watch upstairs even if the cut or fit was lost.
        let interrupted =
            around.raining() && trip.stage == Stage::Abandoned && self.age < watch_until;
        if (trip.stage != Stage::Delivered && !interrupted)
            || self.perch != trip.site
            || self.still < STAND_TICKS
        {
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
