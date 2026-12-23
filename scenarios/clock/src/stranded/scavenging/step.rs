//! Carry a step up the side of a sheltered digit and climb onto it.
mod backup;
mod brace;
mod relocate;
mod riser;
mod storage;

use super::*;
use engine_rapier::spaceling::{jetpack, shelter::Protection};

/// Keep watch long enough for the next event even at Calm's longest pause.
const WATCH_TICKS: u64 = 75 * SECOND;
const LANDING_OFFSET: f32 = 0.4;
/// Space for the pilot and the suspended load beyond the near edge.
pub(super) const EDGE_GAP: f32 = 1.1;
// About 0.4 seconds in the air from a short tap at surface gravity.
const CLIMB_SPEED: f32 = 2.;
const CLIMB_REACH: f32 = 0.4 * CLIMB_SPEED;

fn edge(site: Block, way: f32, pitch: f32) -> f32 {
    site.feet.x - way * (CELL_HALF * pitch + EDGE_GAP)
}

fn boots(goal: f32, way: f32, spec: SpacelingSpec) -> f32 {
    goal + way * (HAND_OFFSET + spec.radius)
}

pub(super) fn level_top(world: &PhysicsWorld, wood: BodyId, motion: BodyMotion) -> Option<Vec2> {
    let (_, high) = world.body_solid_bounds(wood)?;
    let top = world.cast_ray(
        Vec2::new(motion.position.x, high.y + LANDING_GAP),
        -Vec2::Y,
        RayCastOptions {
            max_distance: high.y - motion.position.y + LANDING_GAP,
            exclude_entity: Some(body().entity),
            ..Default::default()
        },
    )?;
    (top.collider == solid(wood) && top.normal.y >= 0.98).then_some(top.point)
}

impl Trip {
    pub(super) fn plan_step(
        &mut self,
        world: &PhysicsWorld,
        grove: &[Evergreen],
        pilot: &Stranded,
        sites: &[Block],
    ) {
        if sites.is_empty() {
            return;
        }
        let Some(cut) = grove
            .iter()
            .find_map(|tree| tree.offcut(world, self.wood, Cut::Log(Crosscut::Quarter)))
        else {
            return;
        };
        self.plan_lift(
            world,
            pilot,
            cut.mass.mass,
            cut.length.min(cut.width),
            sites,
        );
    }

    pub(super) fn plan_lift(
        &mut self,
        world: &PhysicsWorld,
        pilot: &Stranded,
        load: f32,
        height: f32,
        sites: &[Block],
    ) -> bool {
        // Only a repair can have a site already. If the glyph changed,
        // try the same mark in a matching recess until fresh runoff
        // measurements supersede it.
        let previous = self
            .site
            .filter(|&b| {
                !pilot.shelter.measured(b)
                    || (matches!(self.plan, Plan::Salvage { .. })
                        && pilot.shelter.depths(b).is_none())
            })
            .map(|b| (b, self.goal));
        let measured = sites.iter().filter_map(|&b| {
            let side = pilot.shelter.step_side(b, height)?;
            Some((b, b.feet.x + side * LANDING_OFFSET))
        });
        let flights: Vec<_> = previous
            .into_iter()
            .chain(measured)
            .filter_map(|(b, goal)| {
                // A fresh cut must leave from the exposed end of the log.
                // Check the approach before replacing the original haul goal.
                if matches!(self.plan, Plan::FirstPickup) && (goal - self.at).signum() != self.way()
                {
                    return None;
                }
                let proposed = Trip {
                    site: Some(b),
                    goal,
                    ..*self
                };
                let energy = proposed.lift_cost(world, pilot, load, pilot.layout.floor_y)?;
                Some((b, goal, energy))
            })
            .collect();
        // A better shelter can justify a small detour. Every option
        // above still leaves the landing reserve in the tank.
        let Some(cheapest) = flights.iter().map(|f| f.2).min_by(f32::total_cmp) else {
            return false;
        };
        let rank = |site| pilot.shelter.build_preference(site, self.wood);
        let choice = flights
            .into_iter()
            .filter(|f| f.2 <= cheapest + shelter::DETOUR_ENERGY)
            .min_by(|a, b| {
                rank(b.0)
                    .cmp(&rank(a.0))
                    .then_with(|| a.2.total_cmp(&b.2))
                    .then_with(|| (self.site != Some(a.0)).cmp(&(self.site != Some(b.0))))
            });
        if let Some((site, goal, _)) = choice {
            self.site = Some(site);
            self.goal = goal;
            return true;
        }
        false
    }

    /// The same loaded crossing from the floor or a previous build.
    pub(super) fn lift_cost(
        &self,
        world: &PhysicsWorld,
        pilot: &Stranded,
        load: f32,
        floor: f32,
    ) -> Option<f32> {
        let site = self.site?;
        let floor = match self.plan {
            Plan::Salvage { block, .. } => salvage::work_surface(world, block, floor)?.1,
            _ => floor,
        };
        let gravity = world.gravity().length();
        if !Carry::can_lift(load, gravity) {
            return None;
        }
        // The pilot can pick up an existing piece below the lip.
        let way = match self.plan {
            Plan::Salvage { .. } | Plan::Brace { lip: Some(_), .. } | Plan::Riser { .. } => {
                self.way()
            }
            _ => (self.goal - self.at).signum(),
        };
        let approach = edge(site, way, pilot.layout.pitch);
        let below = (approach - self.at) * way < 0.;
        if self.needs_cut() && below {
            return None;
        }
        let spec = pilot.spaceling.spec();
        let from = boots(self.at, way, spec);
        let mark = self.set_down(site, spec);
        let x = mark.x;
        let rise = mark.y - floor;
        let energy = Carry::ascent_energy(
            x - from,
            rise,
            approach - x,
            gravity,
            load / world.body_mass(body())?,
        );
        let start = if below { approach } else { self.at };
        (energy + flight::RESERVE <= 1. && self.lift_clear(world, floor, start)).then_some(energy)
    }

    pub(super) fn supported(&self, world: &PhysicsWorld, motion: BodyMotion) -> bool {
        if (self.at - self.goal).abs() >= TOLERANCE {
            return false;
        }
        if self.site.is_none() {
            return resting(world, self.wood, motion);
        }
        still(motion)
            && match self.plan {
                Plan::Riser { cleat, lip, .. } => {
                    self.on_cleat(world, motion, cleat, lip).is_some()
                }
                _ => ledges::supports(world, perch(), self.wood),
            }
    }
}

impl Stranded {
    pub(in crate::stranded) fn steer_climb(&mut self, dx: f32, drift: f32) {
        self.control.walk = (drift + 8. * dx).clamp(-CLIMB_SPEED, CLIMB_SPEED) / jetpack::AIR_SPEED;
    }

    pub(in crate::stranded) fn plank_edge(&self, site: Block, way: f32) -> f32 {
        edge(site, way, self.layout.pitch)
    }

    /// Start with the near end in a relaxed hand. The shared flight can
    /// steer toward the edge while climbing. Check the whole approach,
    /// including the wood below the hand and the return landing beside it.
    pub(in crate::stranded) fn plank_takeoff(
        &self,
        world: &PhysicsWorld,
        site: Block,
        plank: LooseWood,
        mark: Vec2,
        mass: f32,
        remount: Option<PhysicsId>,
    ) -> Option<Vec2> {
        let gravity = world.gravity().length();
        let floor = self.layout.floor_y;
        let way = (site.feet.x - mark.x).signum();
        let half = plank.half.x.max(plank.half.y);
        let pickup = mark.x + way * (half + HAND_OFFSET);
        let lip = self.plank_edge(site, way);
        let spec = self.spaceling.spec();
        let goal = boots(site.feet.x, way, spec);
        let rise = site.feet.y - floor;
        let energy = Carry::ascent_energy(
            goal - pickup,
            rise,
            lip - goal,
            gravity,
            mass / world.body_mass(body())?,
        );
        let [lo, hi] = self.floor_span();
        let swing = floor + rise - Carry::RISE;
        let back = mark.x - way * half;
        let landing = pickup + way * (half + spec.radius);
        let bottom = mark.y - 0.5 * engine_rapier::spaceling::joinery::PLANK_THICKNESS;
        let top = site.feet.y + Carry::RISE + 1.5;
        // An upright casing can touch the proposed cut. Before pickup
        // it must be moved below the saw. Check its real pose again then.
        let clear: &[PhysicsId] = match remount {
            Some(motor) => &[body().entity, perch(), plank.body.entity, motor],
            None => &[body().entity, perch(), plank.body.entity],
        };
        (site.covered
            && (lo..=hi).contains(&landing)
            && (pickup - lip) * way + spec.radius < EDGE_GAP
            && Carry::can_lift(mass, gravity)
            && energy + flight::RESERVE <= 1.
            && self.clear_perch(world, &site)
            && lane_clear(
                world,
                clear,
                pickup - way * spec.radius,
                landing,
                floor,
                WALK_HEIGHT,
            )
            && lane_clear(world, clear, back, landing, bottom, top - bottom)
            && lane_clear(
                world,
                clear,
                back,
                lip + way * EDGE_GAP,
                floor + flight::CLEARANCE,
                top - floor - flight::CLEARANCE,
            )
            && lane_clear(
                world,
                clear,
                lip,
                site.feet.x + way * ROOM_BEYOND,
                swing,
                top - swing,
            ))
        .then_some(Vec2::new(pickup, floor))
    }

    /// The grip has to work at the surveyed takeoff. Once closed,
    /// use the ordinary loaded ascent, set-down, climb and shelter memory.
    pub(in crate::stranded) fn take_plank(
        &mut self,
        world: &mut PhysicsWorld,
        site: Block,
        wood: BodyId,
        pickup: Vec2,
    ) -> Option<()> {
        let old = self.trip?;
        let Plan::FlyBase { log } = old.plan else {
            return None;
        };
        if old.wood != wood || old.stage != Stage::Delivered || old.site.is_some() {
            return None;
        }
        let motion = world.motion(wood)?;
        let mut trip = Trip::pickup(wood, motion.position.x, site.feet.x, pickup, self.age);
        trip.plan = Plan::FlyBase { log };
        trip.site = Some(site);
        self.facing = -trip.way();
        self.pick_up(world, trip, motion).then_some(())
    }

    pub(in crate::stranded) fn lost_step_site(
        &self,
        world: &PhysicsWorld,
        blocks: &[Block],
    ) -> bool {
        let Some(trip) = self.trip.filter(Trip::active) else {
            return false;
        };
        let Some(site) = trip.site else {
            return false;
        };
        if let Plan::Riser { step, cleat, .. } = trip.plan
            && site.bracing_cleat(world, step) != Some(cleat)
        {
            return true;
        }
        if !blocks.contains(&site) {
            return true;
        }
        // Don't spend a cut or take off for a step that has shifted
        // since the survey. Once in flight, the perch can take over
        // the support. Check the fit again after setting the block down.
        if let Plan::Brace { step, center, .. } | Plan::Riser { step, center, .. } = trip.plan
            && matches!(
                trip.stage,
                Stage::Approaching | Stage::Cutting | Stage::Pulling
            )
        {
            return !ledges::supports(
                world,
                if self.perch == Some(site) {
                    perch()
                } else {
                    site.ledge()
                },
                step,
            ) || world
                .motion(step)
                .is_none_or(|m| !still(m) || m.position.distance_to(center) > LANDING_GAP);
        }
        false
    }

    /// An interrupted climb can still leave a working step. Only the
    /// offcut supporting the suit on this very perch counts.
    pub(in crate::stranded) fn supporting_step(
        &self,
        world: &PhysicsWorld,
        site: Block,
        support: ColliderId,
    ) -> Option<BodyId> {
        let wood = BodyId::new(support.entity, BodyRole::PRIMARY);
        let known = self.shelter.knows_step(wood, site);
        let building = self.trip.is_some_and(|trip| {
            matches!(
                trip.plan,
                Plan::FlyBase { .. } | Plan::MoveStep { .. } | Plan::Salvage { .. }
            ) && trip.site == Some(site)
                && trip.wood == wood
        });
        ((known || building)
            && support == solid(wood)
            && (ledges::supports(world, perch(), wood) || site.braced(world, wood)))
        .then_some(wood)
    }

    /// A ledge landing can finish on one of our steps even when
    /// runoff made us abandon the original target on approach.
    pub(in crate::stranded) fn step_underfoot(
        &self,
        world: &PhysicsWorld,
        suit: SpacelingSnapshot,
    ) -> Option<(BodyId, Vec2)> {
        let site = self.perch?;
        if self.place.block() != Some(site) {
            return None;
        }
        let wood = self.supporting_step(world, site, suit.support?.collider)?;
        let motion = world.motion(wood).filter(|&m| still(m))?;
        Some((wood, level_top(world, wood, motion)?))
    }

    /// An empty step can float away while we recharge on the other
    /// one. From the floor, keep a proven refuge in the running if
    /// we can launch now. Check the first cell toward it. The flight
    /// controller steers around the step overhead during the climb.
    fn can_skip_recharge(
        &self,
        world: &PhysicsWorld,
        site: Block,
        wood: BodyId,
        top: Vec2,
    ) -> bool {
        let offset = top - self.feet;
        self.shelter.protection(site, Some(wood)) == Protection::Proven
            && self.spaceling.energy() >= self.departure_energy(offset)
            && self
                .spaceling
                .snapshot(world)
                .and_then(|s| s.support)
                .is_some_and(|s| canonical::ARENA_FLOOR.contains(&s.collider.entity.value()))
            && self.clear_step_launch(world, offset)
    }

    /// Prefer a direct return. Among reachable steps, compare actual
    /// protection, the need for ballast and flight cost. Keep following
    /// the chosen body in flight as the distances change.
    pub(in crate::stranded) fn find_step(
        &self,
        world: &PhysicsWorld,
        blocks: &[Block],
        around: Surroundings<'_>,
    ) -> Option<(Block, ColliderId, Vec2)> {
        if around.bars_falling() {
            return None;
        }
        let returning = self.flight.and_then(|f| f.step);
        let stop = self.stop_at_worksite();
        let choices = self
            .shelter
            .steps()
            .filter_map(|(wood, built)| self.step_landing(world, blocks, around, built, wood));
        let body = |piece: ColliderId| BodyId::new(piece.entity, BodyRole::PRIMARY);
        let rank = |&(site, piece, top): &(Block, ColliderId, Vec2)| {
            (
                Some(piece) == returning,
                self.perch == Some(site),
                self.reachable(world, top),
                stop.is_some_and(|work| {
                    work == piece || self.can_skip_recharge(world, site, body(piece), top)
                }),
            )
        };
        // One wet shower can make an untried lower step look better.
        // If the peg can hold it, give the loose upper step another
        // chance before risking both shelters on that comparison.
        let guard = |&(high, loose, _): &(Block, ColliderId, Vec2),
                     &(low, fixed, _): &(Block, ColliderId, Vec2)| {
            high.feet.y > low.feet.y
                && self.shelter.protection(high, Some(body(loose))) == Protection::Exposed
                && self.shelter.protection(low, Some(body(fixed))) == Protection::Untested
                && !high.braced(world, body(loose))
                && low.braced(world, body(fixed))
        };
        let energy = |feet| self.departure_energy(feet - self.feet);
        choices.max_by(|a, b| {
            rank(a)
                .cmp(&rank(b))
                .then_with(|| guard(a, b).cmp(&guard(b, a)))
                .then_with(|| self.shelter.compare_steps(body(a.1), body(b.1)))
                // With equally good footing, put the pilot's weight
                // on the loose piece. The peg can hold the other one.
                .then_with(|| {
                    b.0.braced(world, body(b.1))
                        .cmp(&a.0.braced(world, body(a.1)))
                })
                .then_with(|| energy(b.2).total_cmp(&energy(a.2)))
        })
    }

    /// The step can shift after takeoff. Look for a level top on the
    /// same piece and real support underneath it before committing and
    /// throughout the return flight.
    pub(in crate::stranded) fn step_landing(
        &self,
        world: &PhysicsWorld,
        blocks: &[Block],
        around: Surroundings<'_>,
        built: Block,
        wood: BodyId,
    ) -> Option<(Block, ColliderId, Vec2)> {
        let site = *blocks
            .iter()
            .find(|b| b.surface == built.surface && b.key == built.key && b.covered)?;
        if around.near_crow(site.feet, self.layout.pitch) {
            return None;
        }
        let motion = world.motion(wood)?;
        let support = if self.perch.is_some_and(|b| b.surface == site.surface) {
            perch()
        } else {
            site.ledge()
        };
        let top = level_top(world, wood, motion)?;
        if site.braced(world, wood) {
            // A landing can briefly flex the joints under the boots.
            // Keep aiming at that same step through the impact. The
            // usual balance and arrival checks still have to pass.
            if world.velocity_at_point(wood, top)?.length() >= STILL_SPEED {
                let touching_down = self.perch == Some(site)
                    && self.flight.is_some_and(|f| f.step == Some(solid(wood)))
                    && self
                        .spaceling
                        .snapshot(world)?
                        .support
                        .is_some_and(|s| s.collider == solid(wood));
                if !touching_down {
                    return None;
                }
            }
        } else if !still(motion) || !ledges::supports(world, support, wood) {
            return None;
        }
        if (top.x - site.feet.x).abs() + self.spaceling.spec().radius
            > CELL_HALF * self.layout.pitch
            || around.wet(top)
            || around
                .rain_step
                .is_some_and(|rain| site.wet_boot(rain, top, 0.))
            || !self.clear_landing(world, top)
        {
            return None;
        }
        let protection = self.shelter.protection(site, Some(wood));
        // Before committing, a proven roof can beat a step that flooded
        // twice. Keep the landing if already aboard or on the way back.
        if protection == Protection::RepeatedlyExposed
            && self.perch != Some(site)
            && self.flight.is_none_or(|f| f.step.is_none())
            && let Some(roof) = self.rain_cover(world, blocks, around)
            && roof.headroom <= site.headroom
            && self.shelter.protection(roof, None) == Protection::Proven
            && self.departure_energy(roof.feet - self.feet)
                <= self.departure_energy(top - self.feet) + shelter::DETOUR_ENERGY
        {
            return None;
        }
        Some((site, solid(wood), top))
    }

    pub(super) fn lift(&mut self, trip: Trip) {
        if let Some(site) = trip.site {
            let mark = trip.set_down(site, self.spaceling.spec());
            let approach = edge(site, trip.way(), self.layout.pitch) - mark.x;
            self.carry_to_ledge(site, mark, approach);
        } else {
            let x = boots(trip.goal, trip.way(), self.spaceling.spec());
            let to = Place::Floor(Vec2::new(x, self.layout.floor_y));
            self.start_flight(to, Some(Carry::default()));
        }
    }

    pub(super) fn start_climb(&mut self) {
        let trip = self.trip.as_mut().expect("a step to board");
        trip.resting = 0;
        trip.hand = None;
        trip.first_foothold = Some(trip.at);
        trip.stage = Stage::Climbing;
        self.enter(Phase::Standing);
        self.control.jump_held = true;
    }

    pub(super) fn climb_step(
        &mut self,
        world: &mut PhysicsWorld,
        suit: SpacelingSnapshot,
        motion: BodyMotion,
        grove: &[Evergreen],
    ) {
        let trip = self.trip.as_mut().expect("climbing with a trip");
        let aboard = suit.support.is_some_and(|s| s.collider == solid(trip.wood));
        // A stopover only needs secure footing. The jump can roll the
        // piece off the mark. Recheck the next lift from its actual top.
        let staged = trip.storage_above().is_some()
            && trip.site.is_some_and(|site| {
                (trip.at - site.feet.x).abs() + self.spaceling.spec().radius
                    <= self.layout.pitch * CELL_HALF
            })
            && still(motion)
            && ledges::supports(world, perch(), trip.wood);
        if trip.rested(aboard && self.still > 0 && (staged || trip.supported(world, motion))) {
            if matches!(trip.plan, Plan::Brace { .. }) {
                trip.stage = Stage::Fitting;
                self.enter(Phase::Standing);
                return self.fit_cleat(world, grove);
            }
            trip.stage = Stage::Delivered;
            let site = trip.site.expect("climbing onto a ledge");
            // Keep the proven landing and repair record on the anchored
            // plank, even when the extra tread has been pinned.
            if !matches!(trip.plan, Plan::Riser { .. }) {
                let top = level_top(world, trip.wood, motion);
                if let Plan::MoveStep { log, .. } = trip.plan {
                    // This is still the original step. Keep the water marks
                    // from the shower it was built for.
                    trip.plan = Plan::FlyBase { log };
                } else {
                    self.shelter.remember_step(
                        trip.wood,
                        site,
                        top.map(|point| point.y - site.feet.y),
                    );
                }
                // The pilot remembers where it left the loose block for
                // the follow-up trip. The step itself is an ordinary delivery.
                let mut delivery = *trip;
                if let Plan::Salvage { log, .. } = trip.plan {
                    delivery.plan = Plan::FlyBase { log };
                }
                self.shelter.delivered(trip.wood, site, delivery, top);
            }
            self.settle(false, false);
            self.until = self.age + WATCH_TICKS;
        } else if self.age - self.since > SETTLE_TICKS {
            self.abandon_wood(world);
        } else if !suit.grounded() {
            let dx = trip.at - self.feet.x;
            // Regripping a flat step can leave it leaning against the
            // pilot. Follow the rolling top as it comes free on takeoff.
            let drift = if matches!(trip.plan, Plan::MoveStep { .. }) {
                motion.linear_velocity.x
            } else {
                0.
            };
            if matches!(trip.plan, Plan::Riser { .. })
                && let Some((_, high)) = world.body_solid_bounds(trip.wood)
            {
                let rise = high.y - self.feet.y;
                let climbing = suit.motion.linear_velocity.y;
                self.control.jump_held =
                    climbing < 0. && self.vertical_burn(rise.min(0.), climbing, Some(rise));
            }
            self.steer_climb(dx, drift);
        } else if self.still >= STAND_TICKS
            && self.age - self.since <= SETTLE_TICKS - SECOND
            && self.age - trip.started <= LIMIT - SECOND
            && suit.support.is_some_and(|s| s.collider.entity == perch())
            && trip
                .first_foothold
                .is_some_and(|x| (x - trip.at).abs() > self.spaceling.spec().radius)
            && (trip.at - self.feet.x).abs() <= CLIMB_REACH
            && trip.supported(world, motion)
            && level_top(world, trip.wood, motion).is_some()
        {
            // A tilted step can roll under the boots. Try the new
            // foothold once if there's still time to land and balance.
            trip.first_foothold = None;
            self.control.jump_held = true;
        }
    }
}
