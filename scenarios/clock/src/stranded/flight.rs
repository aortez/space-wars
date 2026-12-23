//! The Clock chooses the foothold. The suit flies there with ordinary walk
//! and jump inputs, including cutting thrust to coast and braking to land.
use super::*;
use engine_rapier::{
    navigation::{ArrivalCriteria, NavigationGoal},
    spaceling::{JUMP_TAKEOFF_ENERGY, jetpack, shelter::Protection},
};

/// Space for the boots to clear the near edge while crossing onto a perch.
pub(super) const CLEARANCE: f32 = 0.65;
/// Use less than the available acceleration to leave room for one more step.
const BRAKING: f32 = 0.8;
/// Horizontal distance needed to brake from full airspeed.
const STOPPING_DISTANCE: f32 =
    jetpack::AIR_SPEED * jetpack::AIR_SPEED / (2. * BRAKING * jetpack::AIR_ACCELERATION);
/// Keep enough energy to arrest a fall or meet a returning ledge.
pub(super) const RESERVE: f32 = 0.06;
/// A stalled trip cannot keep the visitor pushing against a wall indefinitely.
pub(super) const TRIP_TICKS: u64 = 12 * SECOND;

// Cross loose wood above head height and start dropping as the landing
// draws near. Use the same height when checking a route over the pile.
fn floor_clearance(across: f32) -> f32 {
    (across.abs() * 0.4).clamp(CLEARANCE, 3.0)
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Flight {
    goal: NavigationGoal,
    /// A return to a built step must finish on the actual offcut.
    pub(super) step: Option<ColliderId>,
    /// Recheck the step after touching down at a recharge stop.
    continue_to_step: bool,
    /// The jump already clears the ledge it starts on.
    departure: Option<SurfaceId>,
    /// Which side to climb on when the destination itself is overhead.
    side: f32,
    /// Higher cruising height for an empty-handed crossing over fallen wood.
    overflight: Option<f32>,
    pub(super) launched: bool,
    pub(super) carry: Option<jetpack::Carry>,
}

impl Flight {
    fn goal(id: u32, position: Vec2, hover: bool) -> NavigationGoal {
        NavigationGoal {
            id: u64::from(id),
            position,
            velocity: Vec2::ZERO,
            arrival: Some(ArrivalCriteria {
                require_grounded: !hover,
                require_balanced: true,
                max_speed: Some(0.65),
                ..ArrivalCriteria::within(0.18)
            }),
            deadline_ticks: Some(TRIP_TICKS as u32),
        }
    }

    fn new(pilot: &Stranded, place: Place, carry: Option<jetpack::Carry>) -> Self {
        let goal = Self::goal(
            pilot.flights,
            place.feet() + Vec2::Y * pilot.spaceling.spec().half_height(),
            matches!(place, Place::Air(_)),
        );
        Self {
            goal,
            step: None,
            continue_to_step: false,
            departure: pilot.perch.map(|b| b.surface),
            side: (pilot.feet.x - goal.position.x).signum(),
            overflight: None,
            launched: false,
            carry,
        }
    }

    /// A lower bound for comparing a passing shower with a trip to another digit.
    pub(super) fn crossing_ticks(offset: Vec2) -> u64 {
        let seconds = (offset.x.abs() / jetpack::AIR_SPEED).max(offset.y / jetpack::RISE_SPEED);
        (seconds * FIXED_HZ as f32).ceil() as u64
    }

    fn on_target(&self, pilot: &Stranded, suit: SpacelingSnapshot) -> bool {
        match pilot.place {
            Place::Block(block) if self.carry.is_some() => {
                pilot.perch == Some(block)
                    && suit
                        .support
                        .zip(pilot.trip)
                        .is_some_and(|(s, trip)| s.collider.entity == trip.load_support())
            }
            Place::Block(block) => {
                pilot.perch == Some(block)
                    && suit
                        .support
                        .is_some_and(|s| self.step.is_none_or(|c| c == s.collider))
            }
            Place::Floor(_) if self.carry.is_some() => suit
                .support
                .is_some_and(|s| canonical::ARENA_FLOOR.contains(&s.collider.entity.value())),
            Place::Floor(_) => suit
                .support
                .is_some_and(|s| pilot.boarding().is_none_or(|(b, _)| s.collider == b)),
            Place::Air(_) => !suit.grounded(),
            Place::Water(_) => false,
        }
    }

    fn command(
        &mut self,
        pilot: &Stranded,
        world: &PhysicsWorld,
        suit: SpacelingSnapshot,
    ) -> SpacelingControl {
        // While tilted a fresh press means "get up". Release until the
        // stabilizer has righted the suit and a press can relight the pack.
        if suit.needs_get_up() && !pilot.control.jump_held {
            return SpacelingControl::default();
        }
        let spec = pilot.spaceling.spec();
        let pack = pilot.spaceling.jetpack().expect("the visitor's jetpack");
        if let Some(carry) = &mut self.carry {
            let input = carry.control(&suit, pack, self.goal, DT);
            self.launched = carry.launched();
            return input;
        }
        let up = suit.up;
        let right = Vec2::new(up.y, -up.x);
        let offset = self.goal.position - suit.motion.position;
        let across = offset.dot(right);
        let rise = offset.dot(up);
        let velocity = suit.motion.linear_velocity - self.goal.velocity;
        let climbing = velocity.dot(up);

        if suit.grounded() {
            // Rest on a fallen bar above the intended landing until
            // it drops away. Jumping at it cannot get the suit through.
            if self.launched && rise < -0.2 && across.abs() < 0.45 {
                return SpacelingControl::default();
            }
            // Finish a landing underfoot, without another launch press.
            // A short surveyed crossing can still have a board
            // or a tool between two spots on the very same floor.
            if self.on_target(pilot, suit)
                && rise.abs() < 0.2
                && across.abs() < pilot.layout.pitch * CELL_HALF
                && (self.launched
                    || self.overflight.is_none()
                    || pilot.clear_crossing(world, pilot.place.feet()))
            {
                return SpacelingControl {
                    walk: (across * 3.0 / spec.walk_speed).clamp(-1., 1.),
                    jump_held: false,
                };
            }
        }
        // A change of scene can replace the floor and briefly clear its
        // contacts. Give the boots a step to find it before spending the
        // last of a low charge. An actual fall needs thrust immediately.
        let resting =
            suit.grounded() || (!self.launched && pilot.age == pilot.since && climbing.abs() < 0.5);
        if resting {
            let mut charge = pilot.departure_energy(offset);
            // A step can float away during the climb. At a
            // covered stop, budget for a turn back when the round
            // trip fits in one pack. A level crossing can land short.
            if rise > CLEARANCE
                && self.step.is_some()
                && !self.launched
                && suit.support.is_some_and(|s| s.collider.entity == perch())
                && pilot.perch.is_some_and(|block| block.covered)
            {
                let both = charge + pilot.flight_charge(-offset, None);
                if both <= 1. {
                    charge = both;
                }
            }
            if let Some((_, refuge)) = pilot.boarding() {
                // The floor can flood mid-hop. Allow a diversion to
                // shelter without another chance to charge on the wood.
                charge += pilot.flight_charge(refuge.feet - pilot.place.feet(), None);
            }
            if suit.energy < charge.min(1.) || pilot.control.jump_held {
                return SpacelingControl::default();
            }
        }

        // Climb beside the square, then move over its top. A vertical approach
        // directly below the destination would drive the helmet into its base.
        let mut lateral = across;
        if let Some(block) = pilot.place.block()
            && rise > 0.05
        {
            // A step can be off center. Climb outside the actual square.
            lateral = (block.feet - suit.motion.position).dot(right)
                + self.side * (CELL_HALF * pilot.layout.pitch + spec.radius + 0.45);
            // A branch can trap the helmet. Check the next stopping
            // distance at full airspeed, then look again next tick.
            let ahead = lateral.clamp(-STOPPING_DISTANCE, STOPPING_DISTANCE);
            // A diversion from the floor can start among fallen
            // branches. Climb clear before moving sideways. Higher
            // up, waiting can spend the landing reserve, so only
            // do this on the way across to a step.
            let pitch = pilot.layout.pitch;
            let leaving_floor =
                pilot.feet.y < pilot.layout.floor_y + pitch && rise > pitch + CLEARANCE;
            if (leaving_floor || (self.step.is_some() && lateral * self.side < 0.))
                && !pilot.clear_crossing(world, pilot.feet + Vec2::new(ahead, rise))
                && pilot.clear_crossing(world, pilot.feet + Vec2::Y * rise)
            {
                lateral = 0.;
            }
        }
        let speed = (2. * BRAKING * jetpack::AIR_ACCELERATION * lateral.abs()).sqrt();
        // Cross the board before dropping onto the narrow end of
        // its log. A slow last metre can put a boot on the load.
        let over_log = self.overflight.is_some()
            && pilot
                .workshop
                .as_ref()
                .is_some_and(|s| s.landing_log().is_some());
        let response = if over_log { 6. } else { 4. };
        let desired = (lateral * response).clamp(-speed, speed);
        let frame = (self.goal.velocity - pack.reference_velocity).dot(right);
        let walk = ((desired + frame) / jetpack::AIR_SPEED).clamp(-1., 1.);

        let above = across.abs() > 0.45 && !matches!(pilot.place, Place::Air(_));
        let clearance = match pilot.place {
            // On the higher route, start descending one meter out per meter of height.
            Place::Floor(_) => self.overflight.map_or_else(
                || floor_clearance(across),
                |height| height.min(across.abs()),
            ),
            _ => CLEARANCE,
        };
        let mut height = rise + if above { clearance } else { 0. };
        // A falling bar or a tree may have filled the landing zone. Brake
        // for the first solid surface under the boots, even on a floor trip.
        if height < 0.
            && climbing < 0.
            && let Some(hit) = world.cast_ray(
                suit.motion.position,
                -up,
                RayCastOptions {
                    max_distance: spec.half_height() - height,
                    exclude_entity: Some(pilot.spaceling.body().entity),
                    ..Default::default()
                },
            )
        {
            height = spec.half_height() - hit.distance;
        }
        // A ray straight down can first see a second shelf too late
        // to stop the fall. Brake above the wood until past its edge.
        if above && height < 0. && climbing < 0. {
            let edge = CELL_HALF * pilot.layout.pitch + spec.radius;
            for (wood, site) in pilot.shelter.steps() {
                let ahead = (site.feet.x - pilot.feet.x) * across.signum();
                if Some(site.surface) != self.departure
                    && ahead > -edge
                    && ahead + edge < across.abs()
                    && site.feet.y > self.goal.position.y
                    && site.feet.y <= pilot.feet.y + LANDING_GAP
                    && world.contains_body(BodyId::new(site.ledge(), BodyRole::PRIMARY))
                    && let Some(top) = site.wood_top(world, wood, pilot.layout.pitch)
                {
                    height = height.max(top - pilot.feet.y + CLEARANCE);
                }
            }
        }
        let landing = !above && !matches!(pilot.place, Place::Air(_));
        let burn = pilot.vertical_burn(height, climbing, landing.then_some(rise));
        // When the bars break loose, climb clear of the ones beside
        // the takeoff block before dropping toward a bank.
        let escape = pilot
            .bars_since
            .is_some_and(|since| pilot.age - since < SECOND / 2);
        let launch = !self.launched || suit.grounded();
        self.launched = true;
        SpacelingControl {
            walk,
            jump_held: launch || escape || burn,
        }
    }
}

impl Stranded {
    /// Coast the last few centimetres of a soft landing. A fast
    /// descent still needs thrust all the way down.
    pub(super) fn vertical_burn(&self, height: f32, climbing: f32, landing: Option<f32>) -> bool {
        if landing.is_some_and(|rise| rise.abs() < 0.08) && climbing > -2.0 {
            return false;
        }
        if height > 0. {
            // Stop thrust when the remaining rise can be coasted under gravity.
            climbing < (2. * self.fall * height).sqrt()
        } else {
            // The pack has to overcome gravity before it can slow a descent.
            let brake = (jetpack::THRUST - self.fall) * BRAKING;
            climbing < -(2. * brake * -height).sqrt()
        }
    }

    /// Fraction of a full pack needed after launch. Horizontal steering
    /// and braking can overlap, so budget for the larger upward impulse.
    /// A fresh departure gets a jump. An airborne diversion has only
    /// the velocity the suit already has.
    fn flight_charge(&self, offset: Vec2, airborne: Option<Vec2>) -> f32 {
        let velocity = airborne.unwrap_or(Vec2::ZERO);
        // Cancel any drift away from the destination before crossing
        // the original gap plus the distance covered during the turn.
        let away = if velocity.x * offset.x < 0. {
            velocity.x.abs()
        } else {
            0.
        };
        let turn = away / jetpack::AIR_ACCELERATION;
        let distance = offset.x.abs() + 0.5 * away * turn;
        let crossing =
            turn + distance / jetpack::AIR_SPEED + jetpack::AIR_SPEED / jetpack::AIR_ACCELERATION;
        // Even on the way to a lower ledge the boots must arrest the
        // fall. That costs impulse in addition to fighting gravity.
        let down = (-velocity.y).max(0.);
        let across = self.fall * crossing + down;

        // Even a lower ledge can need a climb if the pilot will
        // drop past it before the pack can arrest the descent.
        let brake = down / (jetpack::THRUST - self.fall);
        let rise = offset.y + 0.5 * down * brake;
        let vertical = if rise > 0. {
            let height = rise + CLEARANCE;
            let cruise = self.fall * (height / jetpack::RISE_SPEED);
            let climb = if airborne.is_some() {
                // A dive ends at rest. A hovering suit can also have
                // much less upward speed than a takeoff jump provides.
                cruise.max(self.climb_impulse(height, velocity.y.max(0.)))
            } else {
                cruise
            };
            climb + jetpack::THRUST * brake
        } else {
            // Coast, then brake to rest at the landing. Starting
            // with downward speed takes more impulse than starting
            // from rest, even when there is room to stop.
            let free_fall_squared = down * down - 2. * self.fall * offset.y;
            (free_fall_squared * jetpack::THRUST / (jetpack::THRUST - self.fall)).sqrt()
        };
        across.max(vertical) / (jetpack::THRUST * jetpack::BURN_SECONDS)
    }

    /// Allow for gaining speed, cruising and coasting back to rest.
    /// On a short rise the two arcs meet below the pack's speed cap.
    fn climb_impulse(&self, height: f32, rising: f32) -> f32 {
        let net = jetpack::THRUST - self.fall;
        // Extend the powered arc back to zero speed. Then deduct the
        // impulse needed to reach the speed the pilot already has.
        let elapsed = rising / net;
        let rise = height + 0.5 * rising * elapsed;
        let ramp = net.recip() + self.fall.recip();
        let peak = jetpack::RISE_SPEED.min((2. * rise / ramp).sqrt());
        let duration = rise / peak + 0.5 * peak * ramp;
        (self.fall * duration - jetpack::THRUST * elapsed).max(0.)
    }

    pub(super) fn departure_energy(&self, offset: Vec2) -> f32 {
        JUMP_TAKEOFF_ENERGY + RESERVE + self.flight_charge(offset, None)
    }

    /// Finish a low crossing from the bank, or the last braking
    /// manoeuvre from a digit. A turn up to cover can empty the pack.
    /// Keep checking the landing through the first tick on the bank.
    pub(super) fn dry_landing(&self, around: Surroundings<'_>) -> Option<Vec2> {
        let Place::Floor(at) = self.place else {
            return None;
        };
        let close = (self.feet.x - at.x).abs() <= STOPPING_DISTANCE;
        let committed = match self.flight {
            Some(f) => f.launched && f.carry.is_none() && (f.overflight.is_some() || close),
            None => self.phase == Phase::Standing && close,
        };
        (around.rain_panels && committed && self.feet.y >= at.y - 0.05 && !around.wet(at))
            .then_some(at)
    }

    /// Check the actual log for rolling and flooding on every step.
    pub(super) fn landing_on_log(&self, world: &PhysicsWorld, around: Surroundings<'_>) -> bool {
        let Some(at) = self.dry_landing(around).filter(|_| self.flight.is_some()) else {
            return false;
        };
        let Some(log) = self.workshop.as_ref().and_then(|shop| shop.landing_log()) else {
            return false;
        };
        let Some(body) = world.collider_body(log) else {
            return false;
        };
        world
            .nearest_boundary_point(log, at)
            .is_some_and(|(p, _)| p.distance_to(at) < 0.05)
            && world.surface_contacts(log).any(|s| {
                around.floor_surface(s.collider)
                    && s.normal.y > 0.99
                    && world
                        .velocity_at_point(body, at)
                        .is_some_and(|v| (v - s.velocity).length() < 0.1)
            })
    }

    pub(super) fn reachable(&self, world: &PhysicsWorld, feet: Vec2) -> bool {
        if self.age > 0
            && self.phase != Phase::Swimming
            && !self.flight.is_some_and(|flight| flight.launched)
        {
            return self.departure_energy(feet - self.feet) <= 1.;
        }
        self.can_divert_to(world, feet)
    }

    /// A builder can already be airborne before handing the suit
    /// back to Clock. Budget the turn with the actual charge and speed.
    pub(super) fn can_divert_to(&self, world: &PhysicsWorld, feet: Vec2) -> bool {
        let offset = feet - self.feet;
        let velocity = world
            .motion(self.spaceling.body())
            .expect("visitor")
            .linear_velocity;
        // Can full thrust stop the fall before the boots cross the
        // landing height? If not, only a distant ledge leaves room
        // to dip below it and climb back up beside it.
        let brake = jetpack::THRUST - self.fall;
        let impact_squared = velocity.y * velocity.y + 2. * brake * offset.y;
        if offset.y < 0. && velocity.y < 0. && impact_squared > 0. {
            let seconds = (-velocity.y - impact_squared.sqrt()) / brake;
            let edge = CELL_HALF * self.layout.pitch + self.spaceling.spec().radius;
            if offset.x.abs() < edge + jetpack::AIR_SPEED * seconds {
                return false;
            }
        }
        RESERVE + self.flight_charge(offset, Some(velocity)) <= self.spaceling.energy()
    }

    /// A bough can occupy a digit even when the face is at rest. Check
    /// the approach above it. Other visitors can supply the same surface.
    pub(super) fn clear_perch(&self, world: &PhysicsWorld, block: &Block) -> bool {
        self.clear_landing(world, block.feet)
    }

    pub(super) fn clear_landing(&self, world: &PhysicsWorld, feet: Vec2) -> bool {
        let side = self.layout.pitch * CELL_HALF;
        let spec = self.spaceling.spec();
        let above = spec.half_height() + CLEARANCE / 2.;
        world.current_cuboid_is_clear(
            feet + Vec2::Y * (above + LANDING_GAP),
            0.,
            Vec2::new(side + spec.radius + CLEARANCE, above),
            crate::arena::FRAME,
            &[body().entity, perch()],
        )
    }

    /// Optional trips can wait if a tree or an event has filled the
    /// space between here and the landing. Allow some contact slop below
    /// the boots and room to cross over the lip of the destination.
    pub(super) fn clear_crossing(&self, world: &PhysicsWorld, to: Vec2) -> bool {
        self.clear_crossing_at(world, to, 0.)
    }

    /// A low bank can block the first cell at boot height. Check the
    /// crossing above it. The pilot needs either a clear vertical climb
    /// or room to brake before the bank while climbing under a shelf.
    pub(super) fn clear_step_launch(&self, world: &PhysicsWorld, offset: Vec2) -> bool {
        let pitch = self.layout.pitch;
        let first = self.feet + Vec2::new(offset.x.clamp(-pitch, pitch), pitch);
        if self.clear_crossing(world, first) {
            return true;
        }
        let ahead = offset.x.clamp(-STOPPING_DISTANCE, STOPPING_DISTANCE);
        offset.y > pitch
            && self.clear_crossing_at(world, first, self.crossing_height())
            && (self.clear_crossing(world, self.feet + Vec2::Y * offset.y)
                || self.clear_crossing(world, self.feet + Vec2::new(ahead, pitch)))
    }

    fn crossing_height(&self) -> f32 {
        2. * self.spaceling.spec().half_height() + CLEARANCE
    }

    /// Try a second path one suit and its headroom above a blocked crossing.
    /// A pilot at a recharge stop needs a clear path over the log before
    /// committing to a landing on the far side.
    pub(super) fn approach_wood(
        &mut self,
        world: &PhysicsWorld,
        to: Vec2,
        require_clear: bool,
    ) -> bool {
        let delta = to - self.feet;
        let standard = floor_clearance(delta.x);
        let extra = self.crossing_height();
        let higher = standard + extra;
        let climb = extra / (jetpack::RISE_SPEED * jetpack::BURN_SECONDS);
        // Leave room to climb and descend, and keep the landing reserve.
        let can_climb = delta.y.abs() < CLEARANCE
            && delta.x.abs() >= 2. * higher
            && self.departure_energy(delta) + climb <= self.spaceling.energy();
        let mut overflight = None;
        if (require_clear || can_climb) && !self.clear_crossing_at(world, to, standard) {
            if can_climb && self.clear_crossing_at(world, to, higher) {
                overflight = Some(higher);
            } else if require_clear {
                // The destination can itself be above the low route.
                // Check space for the jump and the crossing at the
                // height the pilot actually aims for over the block.
                let up = self.feet + Vec2::Y * delta.y;
                if delta.y <= 0.
                    || !self.clear_crossing(world, up)
                    || !self.clear_crossing_at(world, to, standard + delta.y)
                {
                    return false;
                }
            }
        }
        self.fly(Place::Floor(to));
        self.flight.as_mut().expect("just launched").overflight = overflight;
        true
    }

    /// A sled may have passed under a gate just short of the landing.
    /// Stay at the surveyed height until the steeper final descent.
    pub(super) fn cross_gate(&mut self, to: Vec2) {
        if let Some(flight) = self.flight.as_mut() {
            flight
                .overflight
                .get_or_insert(floor_clearance(to.x - self.feet.x));
        }
    }

    fn clear_crossing_at(&self, world: &PhysicsWorld, to: Vec2, rise: f32) -> bool {
        let spec = self.spaceling.spec();
        let low = self.feet.y.min(to.y) + rise + LANDING_GAP;
        let high = self.feet.y.max(to.y) + rise + 2. * spec.half_height() + CLEARANCE;
        world.current_cuboid_is_clear(
            Vec2::new((self.feet.x + to.x) * 0.5, (low + high) * 0.5),
            0.,
            Vec2::new(
                (self.feet.x - to.x).abs() * 0.5 + spec.radius,
                (high - low) * 0.5,
            ),
            CollisionGroups::ALL,
            &[body().entity, perch()],
        )
    }

    pub(super) fn fly(&mut self, to: Place) {
        self.start_flight(to, None);
    }

    pub(super) fn start_flight(&mut self, to: Place, carry: Option<jetpack::Carry>) {
        let across = to.feet().x - self.feet.x;
        // A loaded pilot backs away, still facing the occupied hand.
        if carry.is_none() && across.abs() > f32::EPSILON {
            self.facing = across.signum();
        }
        self.flights += 1;
        self.flight = Some(Flight::new(self, to, carry));
        self.place = to;
        self.enter(Phase::Flying);
    }

    /// The landing mark for the boots is offset from the center of
    /// the supporting block. Keep the perch itself under the whole cell.
    pub(super) fn carry_to_ledge(&mut self, site: Block, mark: Vec2, approach: f32) {
        self.fly_to_mark(site, mark, Some(jetpack::Carry::over_ledge(approach)));
    }

    pub(super) fn fly_to_mark(&mut self, site: Block, mark: Vec2, load: Option<jetpack::Carry>) {
        self.start_flight(Place::Block(site), load);
        self.flight.as_mut().expect("just launched").goal.position = self.middle(mark, 0.);
    }

    pub(super) fn return_to_step(
        &mut self,
        world: &PhysicsWorld,
        blocks: &[Block],
        around: Surroundings<'_>,
    ) -> bool {
        let Some((site, wood, feet)) = self.find_step(world, blocks, around) else {
            return false;
        };
        let position = self.middle(feet, 0.);
        if let Some(flight) = &mut self.flight
            && flight.step == Some(wood)
        {
            flight.goal.position = position;
            return true;
        }
        // Rain can start before takeoff, or just as the pilot steps
        // off the wood. A last toe contact while walking off the edge
        // doesn't count as a landing. Use the usual arrival criteria.
        let goal = Flight::goal(self.flights, position, false);
        if self.perch == Some(site)
            && self.spaceling.snapshot(world).is_some_and(|s| {
                s.support.is_some_and(|c| c.collider == wood)
                    && goal.qualifies(s.navigation_sample(self.facing))
            })
        {
            self.flight = None;
            self.place = Place::Block(site);
            self.enter(Phase::Sheltering);
            return true;
        }
        if !self.reachable(world, feet) {
            // Finish the landing and recharge if that puts a proven
            // step back in reach. Recheck the wood on the next tick.
            let piece = BodyId::new(wood.entity, BodyRole::PRIMARY);
            let proven = self.shelter.protection(site, Some(piece)) == Protection::Proven;
            if proven
                && self
                    .recharge_stop(world, around)
                    .is_some_and(|stop| self.departure_energy(feet - stop) <= 1.)
            {
                return true;
            }
            let Some(stop) = self.stop_toward_step(world, blocks, around, site, feet, proven)
            else {
                return false;
            };
            self.fly(Place::Block(stop));
            self.flight
                .as_mut()
                .expect("just launched")
                .continue_to_step = true;
            return true;
        }
        self.fly_to_step(site, wood, feet);
        true
    }

    /// A new digit can light a fresh block directly under both boots.
    /// Finishing the same descent takes less charge than a diversion.
    pub(super) fn replacement_below(
        &self,
        world: &PhysicsWorld,
        blocks: &[Block],
        around: Surroundings<'_>,
    ) -> Option<Block> {
        let old = self.place.block()?;
        let offset = self.feet - old.feet;
        if !self.flight?.launched
            || self.perch != Some(old)
            || around.bars_falling()
            || offset.y < 0.
            || offset.x.abs() + self.spaceling.spec().radius > CELL_HALF * self.layout.pitch
            || around.near_crow(old.feet, self.layout.pitch)
            || around.wet(old.feet)
        {
            return None;
        }
        blocks
            .iter()
            .copied()
            .find(|b| b.surface != old.surface && b.feet == old.feet && self.clear_perch(world, b))
    }

    /// The wood moved or the digit changed under the landing. Keep
    /// the launch, approach side and time in flight. If the wood still
    /// catches the boots, check_flight measures arrival on its top.
    pub(super) fn land_on_ledge(&mut self) {
        let center = self.middle(self.place.feet(), 0.);
        if let Some(flight) = &mut self.flight {
            flight.step = None;
            flight.goal.position = center;
        }
    }

    pub(super) fn fly_to_step(&mut self, site: Block, wood: ColliderId, feet: Vec2) {
        self.fly_to_mark(site, feet, None);
        self.flight.as_mut().expect("just launched").step = Some(wood);
    }

    /// A diversion in midair can land short on the same row of the
    /// destination digit. Planning two whole flights from the ground
    /// is only worth it for a step that has actually kept the suit dry.
    fn stop_toward_step(
        &self,
        world: &PhysicsWorld,
        blocks: &[Block],
        around: Surroundings<'_>,
        site: Block,
        feet: Vec2,
        proven: bool,
    ) -> Option<Block> {
        let airborne = self.flight.is_some_and(|f| f.launched);
        if !around.raining()
            || (!airborne && !proven)
            || self
                .rain_cover(world, blocks, around)
                .is_some_and(|b| self.shelter.protection(b, None) == Protection::Proven)
        {
            return None;
        }
        let distance = self.feet.distance_to(feet);
        blocks
            .iter()
            .copied()
            .filter_map(|stop| {
                let same_row = stop.key[0] == site.key[0] && stop.key[2] == site.key[2];
                if stop == site
                    || (airborne && !same_row)
                    || feet.distance_to(stop.feet) >= distance
                    || !self.accessible_cover(world, &stop, around)
                {
                    return None;
                }
                let onward = self.departure_energy(feet - stop.feet);
                // In flight, minimize the remaining hop. With a choice
                // of both legs, leave the most charge on the harder one.
                let cost = if airborne {
                    onward
                } else {
                    onward.max(self.departure_energy(stop.feet - self.feet))
                };
                (cost <= 1.).then_some((stop, cost))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(stop, _)| stop)
    }

    pub(super) fn hover(&mut self, world: &mut PhysicsWorld) {
        if self.spaceling.energy() <= RESERVE {
            self.leave(world, Departure::NoPlace);
        } else if !matches!(self.place, Place::Air(_)) {
            self.fly(Place::Air(self.feet + Vec2::Y * HOVER_RISE));
        }
    }

    pub(super) fn steer(&mut self, world: &PhysicsWorld) {
        let Some(mut flight) = self.flight else {
            return;
        };
        let suit = self.spaceling.snapshot(world).expect("visitor");
        self.control = flight.command(self, world, suit);
        self.flight = Some(flight);
    }

    pub(super) fn check_flight(
        &mut self,
        world: &mut PhysicsWorld,
        suit: SpacelingSnapshot,
        around: Surroundings<'_>,
        flagged: bool,
    ) {
        let Some(mut flight) = self.flight else {
            return;
        };
        // A loose motor can roll under the landing mark. If the boots
        // actually land on it, aim for its top so the pilot can step off
        // and approach the nozzle. Keep a cleat's own boarding check.
        if matches!(self.place, Place::Floor(_))
            && self.boarding().is_none()
            && let Some(support) = suit.support
            && (around.floor_surface(support.collider)
                || self.workshop.as_ref().is_some_and(|shop| {
                    shop.stage == workshop::Stage::Fetching
                        && support.collider == shop.jet.collider()
                }))
            && (suit.motion.position.x - flight.goal.position.x).abs()
                < CELL_HALF * self.layout.pitch
        {
            flight.goal.position.y = support.position.y + self.spaceling.spec().half_height();
            flight.goal.velocity = support.velocity;
            self.flight = Some(flight);
        } else if flight.step.is_none()
            && flight.carry.is_none()
            && let Some((_, top)) = self.step_underfoot(world, suit)
        {
            // Check arrival on the wood actually supporting the suit.
            // The center of the block underneath is no longer reachable.
            flight.goal.position = self.middle(top, 0.);
        }
        // An airborne suit can right a brief tilt. A real knockdown
        // disables the pack and requires a recovery on support.
        if suit.balance != SpacelingBalance::Balanced || (suit.grounded() && suit.needs_get_up()) {
            self.flight = None;
            self.abandon_work(world);
            self.knockdowns += 1;
            self.pressed = None;
            self.enter(Phase::GettingUp);
        } else if self.phase == Phase::Flying
            && flight.on_target(self, suit)
            && flight.goal.qualifies(suit.navigation_sample(self.facing))
        {
            if !matches!(self.place, Place::Air(_)) {
                self.flight = None;
            }
            self.settle(around.raining(), flagged);
            if let Some(wood) = flight.step {
                self.resume_watch(wood);
            }
            if flight.continue_to_step && around.raining() {
                // Check the wood again. The next launch still needs
                // grounded charge and a current landing mark.
                self.return_to_step(world, &blocks(self.layout, around.surfaces), around);
            }
        } else if suit.energy <= RESERVE
            && flight.launched
            && !suit.grounded()
            && flight.goal.position.y - suit.motion.position.y > CLEARANCE
            && suit.motion.linear_velocity.dot(suit.up) <= 0.
        {
            // Stalled below the ledge, with only the landing reserve left.
            self.leave(world, Departure::NoPlace);
        } else if self.phase == Phase::Flying
            && flight
                .goal
                .deadline_ticks
                .is_some_and(|n| self.age - self.since >= u64::from(n))
        {
            self.abandon_work(world);
            self.flight = None;
            // Snow and fallen branches can keep the boots off the exact
            // mark. A sound footing is still better than calling the beam.
            if suit.grounded()
                && around.floor
                && (self.feet.y - self.layout.floor_y).abs() < self.layout.pitch
            {
                self.pause_on_floor();
            } else if suit.grounded()
                && self.place.block().is_some()
                && (self.feet.y - self.place.feet().y).abs() < 0.2
                && (self.feet.x - self.place.feet().x).abs() < CELL_HALF * self.layout.pitch
            {
                self.settle(around.raining(), flagged);
            } else if !around.bars_falling()
                && let Some(support) = suit.support
                && let Some(block) = blocks(self.layout, around.surfaces)
                    .into_iter()
                    .find(|b| b.ledge() == support.collider.entity)
            {
                // A step on another digit keeps its own ledge solid.
                // The boots can come to rest on it en route to the floor.
                self.place = Place::Block(block);
                self.settle(around.raining(), flagged);
            } else {
                self.leave(world, Departure::NoPlace);
            }
        }
    }
}
