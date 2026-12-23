//! A higher tread beside the anchored plank.
use super::*;
use engine_rapier::spaceling::{JUMP_CUT_VELOCITY_SCALE, joinery::TimberStack};

impl Stranded {
    pub(super) fn plan_riser(
        &self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        site: Block,
        trip: Trip,
        cleat: BodyId,
    ) -> Option<Trip> {
        let step = trip.wood;
        if self.shelter.protection(site, Some(step)) == Protection::RepeatedlyExposed
            || around.near_crow(site.feet, self.layout.pitch)
        {
            return None;
        }
        let [left, right] = self.shelter.depths(site)?;
        let peak = site.feet.y + left.max(right);
        let pose = world.motion(step)?;
        let top = level_top(world, step, pose)?;
        let base = world.motion(cleat)?;
        let seat = level_top(world, cleat, base)?;
        if !still(pose) || !still(base) || peak < top.y {
            return None;
        }

        // The last crosscut is worthwhile only if it could have
        // cleared the high water and can sit flat on this cleat.
        let log = trip.step_mark()?.log;
        let piece = around
            .grove
            .iter()
            .find_map(|tree| tree.offcut(world, log, Cut::Riser { plank: step, cleat }))?;
        let foot = offcut(around.grove, cleat)?;
        let plank = offcut(around.grove, step)?;
        let half = plank.half.x.max(plank.half.y);
        let stock = world.motion(log)?;
        let from = stock.position.x;
        let way = (top.x - from).signum();
        let lip = top - Vec2::X * (way * half);
        if seat.y + piece.length <= peak
            || (seat.x - from) * way <= 0.
            || piece.width > 2. * foot.half.x.max(foot.half.y)
            || half * 2. < HAND_OFFSET + LANDING_GAP
            || ((lip.x - seat.x) * way - piece.width * 0.5).abs() > LANDING_GAP
            || (seat.x - site.feet.x).abs() + piece.width * 0.5 > CELL_HALF * self.layout.pitch
        {
            return None;
        }

        let floor = self.layout.floor_y;
        let landing = self.pickup_spot(
            world,
            around,
            from + way * brace::PICKUP_OFFSET,
            top.y + WALK_HEIGHT,
        )?;
        let job = Trip {
            plan: Plan::Riser {
                log,
                step,
                cleat,
                center: pose.position,
                lip,
            },
            site: Some(site),
            ..Trip::pickup(log, from, seat.x, landing, self.age)
        };
        let launch = Trip {
            at: landing.x,
            ..job
        };
        launch.lift_cost(world, self, piece.mass.mass, floor)?;
        job.can_cut(world, around.grove, floor, stock)
            .then_some(job)
    }
}

impl Trip {
    pub(super) fn on_cleat(
        &self,
        world: &PhysicsWorld,
        motion: BodyMotion,
        cleat: BodyId,
        lip: Vec2,
    ) -> Option<Vec2> {
        let (low, high) = world.body_solid_bounds(self.wood)?;
        // Refuse an end-on landing or an overhang with the centre
        // of the block beyond the supporting face.
        let (left, right) = world.body_solid_bounds(cleat)?;
        if high.y - low.y >= high.x - low.x
            || !(left.x..=right.x).contains(&motion.position.x)
            || !ledges::stacked(world, cleat, self.wood)
        {
            return None;
        }
        level_top(world, self.wood, motion).filter(|top| top.y > lip.y)
    }
}

impl Stranded {
    /// Work from the secured plank before jumping. A pilot standing on
    /// the tread would press it into the cleat while fitting the pin.
    pub(in crate::stranded::scavenging) fn fit_riser(
        &mut self,
        world: &mut PhysicsWorld,
        suit: SpacelingSnapshot,
        grove: &[Evergreen],
    ) {
        let trip = self.trip.as_mut().expect("fitting the higher tread");
        let Plan::Riser { step, cleat, .. } = trip.plan else {
            unreachable!()
        };
        let site = trip.site.expect("a tread on a ledge");
        let (Some(lower), Some(upper), Some(plank)) = (
            offcut(grove, cleat),
            offcut(grove, trip.wood),
            world.motion(step),
        ) else {
            return self.abandon_wood(world);
        };
        if self.perch != Some(site)
            || site.bracing_cleat(world, step) != Some(cleat)
            || suit.support.is_none_or(|foot| foot.collider != solid(step))
            || !world
                .motion(trip.wood)
                .is_some_and(|m| trip.supported(world, m))
        {
            return self.abandon_wood(world);
        }
        let stack = TimberStack {
            lower,
            upper: upper.into(),
            support: site.anchor(),
        };
        self.facing = (trip.at - self.feet.x).signum();
        let spec = self.spaceling.spec();
        let dx = plank.position.x + self.facing * spec.radius / 3. - self.feet.x;
        if self.age - self.since < SETTLE_TICKS {
            if dx.abs() > 0.015 {
                trip.hand = None;
                trip.resting = 0;
                self.control.walk = (dx * 6.).clamp(-0.5, 0.5) / spec.walk_speed;
                return;
            }
            trip.hand = stack.fitting_point(&self.spaceling, world, self.facing);
            trip.resting = if trip.hand.is_some() {
                trip.resting + 1
            } else {
                0
            };
            if trip.resting < FIT_TICKS {
                return;
            }
            stack.fasten(&self.spaceling, world, self.facing, ledges::seam(trip.wood));
        }
        self.start_climb();
    }

    /// A shower may have interrupted the final climb. Judge both
    /// pieces by their contacts now, regardless of how the trip ended.
    pub(in crate::stranded) fn higher_tread(
        &self,
        world: &PhysicsWorld,
        site: Block,
        support: ColliderId,
    ) -> Option<(BodyId, Vec2)> {
        let trip = self.trip?;
        let Plan::Riser {
            step,
            cleat,
            lip,
            log,
            ..
        } = trip.plan
        else {
            return None;
        };
        let board = trip.wood;
        if support != solid(step)
            || trip.active()
            || board == log
            || trip.site != Some(site)
            || !self.shelter.knows_step(step, site)
            || site.bracing_cleat(world, step) != Some(cleat)
        {
            return None;
        }
        let lower = level_top(world, step, world.motion(step).filter(|&m| still(m))?)?;
        let loose = world.motion(board).filter(|&m| still(m))?;
        let upper = trip.on_cleat(world, loose, cleat, lip)?;
        // A loose board must be supported across its full width.
        // Landing on an overhang or raised corner can tear out the seam.
        let (low, high) = world.body_solid_bounds(board)?;
        let (left, right) = world.body_solid_bounds(cleat)?;
        if high.y - upper.y > LANDING_GAP
            || left.x - low.x > LANDING_GAP
            || high.x - right.x > LANDING_GAP
        {
            return None;
        }

        let spec = self.spaceling.spec();
        let tap = spec.jump_speed * JUMP_CUT_VELOCITY_SCALE;
        let height = upper.y - lower.y;
        (height > LANDING_GAP
            && height < tap * tap / (2. * self.fall)
            && (upper.x - self.feet.x).abs() <= CLIMB_REACH
            && lane_clear(
                world,
                &[body().entity, step.entity, board.entity],
                self.feet.x.min(upper.x) - spec.radius,
                self.feet.x.max(upper.x) + spec.radius,
                lower.y,
                height + 2. * spec.half_height() + flight::CLEARANCE,
            ))
        .then_some((board, upper))
    }
}
