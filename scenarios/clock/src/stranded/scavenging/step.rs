//! Carry a step up the side of a sheltered digit and climb onto it.
use super::*;
use engine_rapier::spaceling::{jetpack, shelter::Protection};

/// Keep watch long enough for the next event even at Calm's longest pause.
const WATCH_TICKS: u64 = 75 * SECOND;
const LANDING_OFFSET: f32 = 0.4;
/// Space for the pilot and the suspended load beyond the near edge.
const EDGE_GAP: f32 = 1.1;
// About 0.4 seconds in the air from a short tap at surface gravity.
const CLIMB_SPEED: f32 = 2.;
const CLIMB_REACH: f32 = 0.4 * CLIMB_SPEED;

fn edge(site: Block, way: f32, pitch: f32) -> f32 {
    site.feet.x - way * (CELL_HALF * pitch + EDGE_GAP)
}

fn boots(goal: f32, way: f32, spec: SpacelingSpec) -> f32 {
    goal + way * (HAND_OFFSET + spec.radius)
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
            .find_map(|tree| tree.offcut(world, self.wood, Crosscut::Quarter))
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
        let layout = pilot.layout;
        let spec = pilot.spaceling.spec();
        let Some(mass) = world.body_mass(body()) else {
            return false;
        };
        let gravity = world.gravity().length();
        if !Carry::can_lift(load, gravity) {
            return false;
        }
        // Only a repair can have a site already. If the glyph changed,
        // try the same mark in a matching recess until fresh runoff
        // measurements supersede it.
        let previous = self
            .site
            .filter(|&b| !pilot.shelter.measured(b))
            .map(|b| (b, self.goal));
        let measured = sites.iter().filter_map(|&b| {
            let side = pilot.shelter.step_side(b, height)?;
            Some((b, b.feet.x + side * LANDING_OFFSET))
        });
        let flights: Vec<_> = previous
            .into_iter()
            .chain(measured)
            .filter_map(|(b, goal)| {
                // A fresh cut has a fixed approach side. A recovered piece
                // can be picked up on either side, even below the lip.
                let way = (goal - self.at).signum();
                let approach = edge(b, way, layout.pitch);
                let below = (approach - self.at) * way < 0.;
                if matches!(self.plan, Plan::FirstPickup) && (way != self.way() || below) {
                    return None;
                }
                let from = boots(self.at, way, spec);
                let x = boots(goal, way, spec);
                let rise = b.feet.y - layout.floor_y;
                let energy =
                    Carry::ascent_energy(x - from, rise, approach - x, gravity, load / mass);
                if energy + flight::RESERVE > 1. {
                    return None;
                }
                let start = if below { approach } else { self.at };
                let proposed = Trip {
                    site: Some(b),
                    goal,
                    ..*self
                };
                proposed
                    .lift_clear(world, layout.floor_y, start)
                    .then_some((b, goal, energy))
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

    fn level_top(&self, world: &PhysicsWorld, motion: BodyMotion) -> Option<Vec2> {
        let (_, high) = world.body_solid_bounds(self.wood)?;
        let top = world.cast_ray(
            Vec2::new(motion.position.x, high.y + LANDING_GAP),
            -Vec2::Y,
            RayCastOptions {
                max_distance: high.y - motion.position.y + LANDING_GAP,
                exclude_entity: Some(body().entity),
                ..Default::default()
            },
        )?;
        (top.collider == solid(self.wood) && top.normal.y >= 0.98).then_some(top.point)
    }

    pub(super) fn supported(&self, world: &PhysicsWorld, motion: BodyMotion) -> bool {
        (self.at - self.goal).abs() < TOLERANCE
            && if self.site.is_some() {
                still(motion) && ledges::supports(world, perch(), self.wood)
            } else {
                resting(world, self.wood, motion)
            }
    }
}

impl Stranded {
    pub(in crate::stranded) fn step_site(&self) -> Option<Block> {
        self.trip.filter(Trip::active)?.site
    }

    /// An interrupted climb can still leave a working step. Only the
    /// offcut supporting the suit on this very perch counts.
    pub(in crate::stranded) fn supporting_step(
        &self,
        world: &PhysicsWorld,
        site: Block,
        support: ColliderId,
    ) -> Option<BodyId> {
        let trip = self.trip?;
        (matches!(trip.plan, Plan::FlyBase { .. })
            && trip.site == Some(site)
            && support == solid(trip.wood)
            && ledges::supports(world, perch(), trip.wood))
        .then_some(trip.wood)
    }

    /// The step can shift after takeoff. Look for a level top on the
    /// same piece and real support underneath it before committing and
    /// throughout the return flight.
    pub(in crate::stranded) fn find_step(
        &self,
        world: &PhysicsWorld,
        blocks: &[Block],
        around: Surroundings<'_>,
    ) -> Option<(Block, ColliderId, Vec2)> {
        let trip = self.trip?;
        let built = trip.site?;
        // Keep the job record intact. Standing dry on this piece in
        // real rain can prove its value even if the job was interrupted.
        let protection = self.shelter.protection(built, Some(trip.wood));
        if trip.stage != Stage::Delivered
            && !(trip.stage == Stage::Abandoned && protection == Protection::Proven)
        {
            return None;
        }
        let site = *blocks
            .iter()
            .find(|b| b.surface == built.surface && b.key == built.key && b.covered)?;
        if around.bars_falling() || around.near_crow(site.feet, self.layout.pitch) {
            return None;
        }
        let motion = world.motion(trip.wood)?;
        let support = if self.perch.is_some_and(|b| b.surface == site.surface) {
            perch()
        } else {
            site.ledge()
        };
        if !still(motion) || !ledges::supports(world, support, trip.wood) {
            return None;
        }
        let top = trip.level_top(world, motion)?;
        if (top.x - site.feet.x).abs() + self.spaceling.spec().radius
            > CELL_HALF * self.layout.pitch
            || around.wet(top)
            || around
                .rain_step
                .is_some_and(|rain| site.wet_boot(rain, top, 0.))
        {
            return None;
        }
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
        Some((site, solid(trip.wood), top))
    }

    pub(super) fn lift(&mut self, trip: Trip) {
        let x = boots(trip.goal, trip.way(), self.spaceling.spec());
        if let Some(site) = trip.site {
            let approach = edge(site, trip.way(), self.layout.pitch) - x;
            self.carry_to_ledge(site, x, approach);
        } else {
            let to = Place::Floor(Vec2::new(x, self.layout.floor_y));
            self.start_flight(to, Some(Carry::default()));
        }
    }

    pub(super) fn climb_step(
        &mut self,
        world: &mut PhysicsWorld,
        suit: SpacelingSnapshot,
        motion: BodyMotion,
    ) {
        let trip = self.trip.as_mut().expect("climbing with a trip");
        let aboard = suit.support.is_some_and(|s| s.collider == solid(trip.wood));
        if trip.rested(aboard && self.still > 0 && trip.supported(world, motion)) {
            trip.stage = Stage::Delivered;
            self.settle(false, false);
            self.until = self.age + WATCH_TICKS;
        } else if self.age - self.since > SETTLE_TICKS {
            self.abandon_wood(world);
        } else if !suit.grounded() {
            let dx = trip.at - self.feet.x;
            self.control.walk = (8. * dx).clamp(-CLIMB_SPEED, CLIMB_SPEED) / jetpack::AIR_SPEED;
        } else if self.still >= STAND_TICKS
            && self.age - self.since <= SETTLE_TICKS - SECOND
            && self.age - trip.started <= LIMIT - SECOND
            && suit.support.is_some_and(|s| s.collider.entity == perch())
            && trip
                .first_foothold
                .is_some_and(|x| (x - trip.at).abs() > self.spaceling.spec().radius)
            && (trip.at - self.feet.x).abs() <= CLIMB_REACH
            && trip.supported(world, motion)
            && trip.level_top(world, motion).is_some()
        {
            // A tilted step can roll under the boots. Try the new
            // foothold once if there's still time to land and balance.
            trip.first_foothold = None;
            self.control.jump_held = true;
        }
    }
}
