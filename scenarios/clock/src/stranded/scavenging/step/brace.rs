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

/// An existing block or the expected yield of a fresh cut.
struct Stock {
    wood: BodyId,
    log: BodyId,
    from: f32,
    half: f32,
    mass: f32,
}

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
            reclaimed,
            ..
        } = self.plan
        else {
            return Some(0.);
        };
        let edge = world.motion(step)?.position.x + (lip.x - center.x);
        let inset = self.way() * (self.at - edge);
        if reclaimed {
            // A flat block picked up by a corner hangs the opposite
            // way to a fresh cut. Walk it out until the whole width
            // clears the edge by half a boot, then let it swing down.
            let half = (lip.x - self.goal).abs();
            return Some(if -inset >= half + spec.radius * 0.5 {
                0.
            } else {
                -self.way() * 0.5 / spec.walk_speed
            });
        }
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

    fn cleat_stock(
        &self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        home: Block,
        step: BodyId,
        width: f32,
    ) -> Option<Stock> {
        let log = self.shelter.delivery(step)?.step_mark()?.log;
        if let Some(Trip {
            plan: Plan::Salvage { block, .. },
            landing,
            started,
            ..
        }) = self
            .trip
            .filter(|t| t.wood == step && t.stage == Stage::Delivered)
        {
            // Start from the last sighting. A later shower can move
            // the block, so the pilot has to see it again on pickup.
            if self.age - started >= LIMIT {
                return None;
            }
            let piece = offcut(around.grove, block)?;
            return Some(Stock {
                wood: block,
                log,
                from: landing.x,
                half: piece.half.x.max(piece.half.y),
                mass: world.body_mass(block)?,
            });
        }
        // Only spend fresh stock when even the drier side of the
        // ledge saw enough water to lift the unloaded step.
        let [left, right] = self.shelter.depths(home)?;
        let draft = world.body_mass(step)? / (width * BuoyancyConfig::default().density);
        if left.min(right) <= draft {
            return None;
        }
        let cut = around
            .grove
            .iter()
            .find_map(|tree| tree.offcut(world, log, Cut::Cleat(step)))?;
        Some(Stock {
            wood: log,
            log,
            from: world.motion(log)?.position.x,
            half: cut.width.max(cut.length) * 0.5,
            mass: cut.mass.mass,
        })
    }

    fn plan_cleat(
        &self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        home: Block,
        step: BodyId,
        refuge: BodyId,
    ) -> Option<Trip> {
        let (low, high) = world.body_solid_bounds(step)?;
        let width = high.x - low.x;
        let pose = world.motion(step)?;
        if !still(pose) || high.y - low.y > width {
            return None;
        }
        let top = level_top(world, step, pose)?;
        let Stock {
            wood,
            log,
            from,
            half,
            mass,
        } = self.cleat_stock(world, around, home, step, width)?;
        let reclaimed = wood != log;
        let way = (top.x - from).signum();
        let spec = self.spaceling.spec();
        let floor = self.layout.floor_y;
        let edge = CELL_HALF * self.layout.pitch;
        let [min, max] = self.floor_span();
        let (way, landing) = if reclaimed {
            // Descend clear of the occupied cell. If a bank blocks
            // that side, approach from the other side and fit the
            // block to the opposite end of the step.
            [way, -way].into_iter().find_map(|side| {
                let offset = edge + HAND_OFFSET + 2. * spec.radius;
                let near = home.feet.x - side * offset;
                let far = home.feet.x + side * offset;
                let beside = from + side * 1.7;
                let x = if (beside - home.feet.x).abs() >= offset {
                    beside
                } else if (near - from) * side > 2. * HAND_OFFSET {
                    near
                } else {
                    far
                };
                self.pickup_spot(world, around, x, home.feet.y + WALK_HEIGHT)
                    .map(|landing| (side, landing))
            })?
        } else {
            (way, Vec2::new(from + way * 1.7, floor))
        };
        let goal = top.x + way * (width * 0.5 + half + RELEASE_GAP);
        // Leave room for both the pilot and the load to miss a
        // little. If the outside is too narrow, land on the old step
        // and let the block tip off its near edge instead.
        let room = (boots(goal, way, spec) - home.feet.x).abs() + spec.radius + TOLERANCE;
        let (goal, lip) = if !reclaimed && room <= edge {
            (goal, None)
        } else {
            let lip = top - Vec2::X * (way * width * 0.5);
            if width < HAND_OFFSET + LANDING_GAP || (top.x - home.feet.x).abs() + width * 0.5 > edge
            {
                return None;
            }
            (lip.x - way * half, Some(lip))
        };
        if (!reclaimed && (goal - from) * way <= 0.)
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
                reclaimed,
                refuge,
                watch_until: self.until,
            },
            site: Some(home),
            ..Trip::pickup(wood, from, goal, landing, self.age)
        };
        job.lift_cost(world, self, mass, floor)?;
        (reclaimed || job.can_cut(world, around.grove, floor, world.motion(log)?)).then_some(job)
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
        let (Some(first), Some(block), Some(target)) = (
            offcut(grove, step),
            offcut(grove, trip.wood),
            world.motion(step),
        ) else {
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
        self.fastened = self
            .shelter
            .delivery(step)
            .and_then(Trip::step_mark)
            .map(|mark| (mark, trip.wood));
        trip.hand = None;
        trip.stage = Stage::Delivered;
        self.settle(false, false);
        self.until = self.age + WORK_PAUSE;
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

    /// When the second trip is cut short below the work, the
    /// pilot needs to climb past the step before crossing to the
    /// higher shelter. Use that climb as a chance to recharge.
    pub(super) fn stop_at_worksite(&self) -> Option<ColliderId> {
        let trip = self.trip?;
        let Plan::Brace {
            step,
            reclaimed: true,
            watch_until,
            ..
        } = trip.plan
        else {
            return None;
        };
        (trip.stage == Stage::Abandoned
            && self.age < watch_until
            && self.feet.y < trip.site?.feet.y)
            .then_some(solid(step))
    }

    /// During a nearby repair the pilot can watch the higher step
    /// and still get back to the work site on one full charge.
    fn short_round_trip(&self, there: Block) -> bool {
        let hop = there.feet - self.feet;
        self.departure_energy(hop) + self.departure_energy(-hop) <= 1.
    }

    /// Resume the watch upstairs after fitting the block. Rain may
    /// also interrupt the work, leaving both steps loose. When the
    /// pilot is already holding one down, only risk a short trip
    /// or a return to a proven refuge.
    fn watch_after_build(
        &self,
        world: &PhysicsWorld,
        trip: Trip,
        raining: bool,
    ) -> Option<(BodyId, Block)> {
        let here = trip.site?;
        if self.perch != Some(here) || self.still < STAND_TICKS {
            return None;
        }
        let (refuge, loose) = match trip.plan {
            Plan::Brace { refuge, .. } if trip.stage == Stage::Delivered => (refuge, None),
            Plan::Brace {
                step,
                refuge,
                reclaimed,
                watch_until,
                ..
            } if raining && trip.stage == Stage::Abandoned && self.age < watch_until => {
                (refuge, reclaimed.then_some(step))
            }
            Plan::Salvage { .. }
                if raining && trip.stage == Stage::Delivered && self.age - trip.started < LIMIT =>
            {
                let (other, _) = self.shelter.steps().find(|&(wood, site)| {
                    wood != trip.wood && site.feet.y > here.feet.y && site.headroom <= here.headroom
                })?;
                (other, Some(trip.wood))
            }
            _ => return None,
        };
        let there = self.shelter.delivery(refuge)?.site?;
        if let Some(step) = loose
            && self
                .spaceling
                .snapshot(world)?
                .support
                .is_some_and(|foot| foot.collider == solid(step))
        {
            let past = self.shelter.protection(there, Some(refuge));
            if past == Protection::RepeatedlyExposed
                || (past != Protection::Proven && !self.short_round_trip(there))
            {
                return None;
            }
        }
        Some((refuge, there))
    }

    pub(in crate::stranded) fn return_from_build(
        &mut self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        trip: Trip,
    ) -> bool {
        let Some((refuge, there)) = self.watch_after_build(world, trip, around.raining()) else {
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
