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

impl Stranded {
    pub(in crate::stranded::scavenging) fn relocate_step(
        &self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        old: Trip,
    ) -> Option<Trip> {
        let (Stage::Delivered, Some(source), Plan::FlyBase { log }) =
            (old.stage, old.site, old.plan)
        else {
            return None;
        };
        if self.shelter.protection(source, Some(old.wood)) != Protection::RepeatedlyExposed
            || self.perch != Some(source)
            || self.place.block() != Some(source)
            || self.still < STAND_TICKS
            || self.spaceling.snapshot(world)?.support?.collider != solid(old.wood)
            || !ledges::supports(world, perch(), old.wood)
        {
            return None;
        }
        let motion = world.motion(old.wood).filter(|&m| still(m))?;
        let at = old.level_top(world, motion)?.x;
        let load = world.body_mass(old.wood)?;
        let sites = blocks(self.layout, around.surfaces);
        // There is no need to risk the wood if another roof has
        // already kept the pilot dry and is easy to reach.
        if sites.iter().any(|b| {
            b.headroom <= source.headroom
                && self.shelter.protection(*b, None) == Protection::Proven
                && self.accessible_cover(world, b, around)
        }) {
            return None;
        }
        sites
            .into_iter()
            .filter_map(|site| {
                let (side, saved) = self.shelter.improvement(source, site)?;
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
                let goal = site.feet.x + side * LANDING_OFFSET;
                let spec = self.spaceling.spec();
                let stand = beside(at, (goal - at).signum(), spec);
                if (stand - source.feet.x).abs() + spec.radius > self.layout.pitch * CELL_HALF {
                    return None;
                }
                let mut trip = Trip {
                    plan: Plan::MoveStep {
                        log,
                        source,
                        from: old.from,
                        goal: old.goal,
                    },
                    site: Some(site),
                    goal,
                    from: at,
                    started: self.age,
                    resting: 0,
                    ..old
                };
                trip.approach(self.age, at);
                let cost = trip.lift_cost(world, self, load, source.feet.y)?;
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
