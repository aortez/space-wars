//! Reuse an intact step between storms. Step off before picking it up.
use super::*;
use engine_rapier::navigation::{ArrivalCriteria, Facing, NavigationGoal};

const ALIGNMENT: f32 = 0.03;
const STEP_OFF_SPEED: f32 = 1.5;

/// Aim just outside the normal landing stance, so that even the
/// near edge of the arrival circle leaves room to turn and grip.
fn beside(at: f32, way: f32, spec: SpacelingSpec) -> f32 {
    boots(at, way, spec) + way * ALIGNMENT
}

impl Trip {
    /// Check the stance and the loaded flight. Before cutting a second
    /// log the pilot can estimate this leg from the intended drop mark.
    /// Actually taking it requires a new check from the settled piece.
    pub(super) fn move_to(
        self,
        pilot: &Stranded,
        world: &PhysicsWorld,
        site: Block,
        side: f32,
        load: f32,
    ) -> Option<(Self, f32)> {
        let source = self.site?;
        let (log, at) = match self.plan {
            Plan::FirstPickup => (self.wood, self.goal),
            Plan::FlyBase { log } => (log, self.at),
            _ => return None,
        };
        let goal = site.feet.x + side * LANDING_OFFSET;
        let spec = pilot.spaceling.spec();
        let stand = beside(at, (goal - at).signum(), spec);
        if (stand - source.feet.x).abs() + spec.radius > pilot.layout.pitch * CELL_HALF {
            return None;
        }
        let mut trip = Trip {
            plan: Plan::MoveStep {
                log,
                source,
                from: self.from,
                goal: self.goal,
            },
            site: Some(site),
            goal,
            from: at,
            started: pilot.age,
            resting: 0,
            ..self
        };
        trip.approach(pilot.age, at);
        let cost = trip.lift_cost(world, pilot, load, source.feet.y)?;
        Some((trip, cost))
    }
}

impl Stranded {
    /// Read back where the step settled before planning another job.
    pub(super) fn occupied_step(&self, world: &PhysicsWorld) -> Option<Trip> {
        if self.still < STAND_TICKS {
            return None;
        }
        let (wood, top) = self.step_underfoot(world, self.spaceling.snapshot(world)?)?;
        let mut old = self.shelter.delivery(wood)?;
        if old.site != self.perch {
            return None;
        }
        old.at = top.x;
        Some(old)
    }

    pub(in crate::stranded::scavenging) fn relocate_step(
        &self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
    ) -> Option<Trip> {
        let old = self.occupied_step(world)?;
        let source = old.site?;
        if world.contains_joint(ledges::seam(old.wood))
            || self.shelter.protection(source, Some(old.wood)) != Protection::RepeatedlyExposed
        {
            return None;
        }
        let load = world.body_mass(old.wood)?;
        let sites = blocks(self.layout, around.surfaces);
        // There is no need to risk the wood if another roof has
        // already kept the pilot dry and is easy to reach.
        if self.has_proven_roof(world, around, &sites, source) {
            return None;
        }
        sites
            .into_iter()
            .filter_map(|site| {
                let (side, saved) = self.shelter.improvement(old.wood, site)?;
                let (stable, protection) = self.shelter.build_preference(site, old.wood);
                if !stable
                    || protection < Protection::Untested
                    || saved <= Flight::crossing_ticks(site.feet - source.feet)
                    || site.feet.y < source.feet.y
                    || site.headroom > source.headroom
                    || !self.accessible_cover(world, &site, around)
                {
                    return None;
                }
                let (trip, cost) = old.move_to(self, world, site, side, load)?;
                Some((trip, saved, cost))
            })
            .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.2.total_cmp(&a.2)))
            .map(|(trip, ..)| trip)
    }

    pub(in crate::stranded::scavenging) fn take_up_step(
        &mut self,
        world: &mut PhysicsWorld,
        suit: SpacelingSnapshot,
        mut trip: Trip,
        motion: BodyMotion,
        around: Surroundings<'_>,
    ) {
        let Plan::MoveStep { source, .. } = trip.plan else {
            unreachable!()
        };
        let spec = self.spaceling.spec();
        let x = beside(trip.at, trip.way(), spec);
        if self.age - trip.started > APPROACH_TICKS
            || self.perch != Some(source)
            || !ledges::supports(world, perch(), trip.wood)
            || (x - source.feet.x).abs() + spec.radius > self.layout.pitch * CELL_HALF
            || (trip.at - trip.from).abs() > TOLERANCE
            || !trip
                .site
                .is_some_and(|b| self.accessible_cover(world, &b, around))
        {
            self.abandon_wood(world);
            return;
        }

        let goal = NavigationGoal {
            id: trip.started,
            position: Vec2::new(x, source.feet.y + spec.half_height()),
            velocity: Vec2::X * motion.linear_velocity.x,
            arrival: Some(ArrivalCriteria {
                max_speed: Some(REST_SPEED),
                require_grounded: true,
                require_balanced: true,
                facing: Some(Facing {
                    direction: Vec2::X * -trip.way(),
                    min_dot: 0.9,
                }),
                ..ArrivalCriteria::within(ALIGNMENT)
            }),
            deadline_ticks: Some(APPROACH_TICKS as u32),
        };
        if self.still < STAND_TICKS
            || !goal.qualifies(suit.navigation_sample(self.facing))
            || !suit.support.is_some_and(|s| s.collider.entity == perch())
        {
            let speed = if suit.grounded() {
                spec.walk_speed
            } else {
                jetpack::AIR_SPEED
            };
            self.control.walk =
                ((x - self.feet.x) * 7.).clamp(-STEP_OFF_SPEED, STEP_OFF_SPEED) / speed;
            return;
        }

        if !still(motion)
            || !trip.lift_clear(world, source.feet.y, trip.at)
            || !self
                .spaceling
                .try_grip(world, solid(trip.wood), self.facing)
        {
            self.abandon_wood(world);
            return;
        }
        trip.hand = self.spaceling.grip(world).map(|g| g.point);
        trip.stage = Stage::Carrying;
        self.trip = Some(trip);
        self.lift(trip);
    }
}
