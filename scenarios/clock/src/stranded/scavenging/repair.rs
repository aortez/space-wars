//! A fallen step is worth a look below the old perch. Walk a short
//! stretch in both directions and only act on wood seen from the floor.
use super::*;
use engine_rapier::spaceling::{fetch::FetchStep, shelter::Protection};

mod memory;
pub(super) use memory::Recall;

impl Stranded {
    fn matching_ledge(
        &self,
        sites: &[Block],
        around: Surroundings<'_>,
        old: Block,
    ) -> Option<Block> {
        sites.iter().copied().find(|b| {
            b.key == old.key
                && b.covered
                && b.headroom == old.headroom
                && !around.near_crow(b.feet, self.layout.pitch)
        })
    }

    pub(super) fn repair_step(
        &mut self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        old: StepMark,
        block: Option<BodyId>,
    ) -> bool {
        let StepMark { site, log, .. } = old;
        if (block.is_none() && world.contains_joint(ledges::seam(old.wood)))
            || site.overlaps(world, old.wood, self.layout.pitch)
        {
            return false;
        }
        // Skip a search for a step that failed twice if a dry roof
        // is already within reach.
        let sites = blocks(self.layout, around.surfaces);
        if self.shelter.protection(site, Some(old.wood)) == Protection::RepeatedlyExposed
            && self.has_proven_roof(world, around, &sites, site)
        {
            return false;
        }
        // A new glyph may offer the same recess. Keep the location, never
        // the old support or its water readings.
        let niche = self.matching_ledge(&sites, around, site);
        if niche.is_none() && self.shelter.step_sites(self.layout, around).is_empty() {
            return false;
        }
        let [left, right] = self.floor_span();
        // Leave room beside a fallen piece even if the ray between the
        // boots missed it. A visitor may still have a solid digit here.
        let Some(landing) = [0., -1.2, 1.2, -2., 2.]
            .into_iter()
            .map(|dx| old.at + dx)
            .find_map(|x| self.pickup_spot(world, around, x, site.feet.y + WALK_HEIGHT))
        else {
            return false;
        };
        // Look one cell either side. Fetch only considers sightings in
        // this interval, even when the hand can see farther.
        let left = (old.at - self.layout.pitch).max(left);
        let right = (old.at + self.layout.pitch).min(right);
        // Sweep toward the bank where this piece last washed up first.
        // Neither the extent nor the time allowed for the walk changes.
        let search = if block.is_none()
            && self.trip.is_some_and(|trip| {
                trip.wood == old.wood
                    && trip.recall.is_some()
                    && trip.storage().is_none()
                    && trip.from < old.at
            }) {
            Fetch::new(right, left)
        } else {
            Fetch::new(left, right)
        };
        let trip = Trip {
            plan: Plan::FindBase {
                log,
                search,
                block,
                original: site,
            },
            site: niche,
            ..Trip::pickup(old.wood, old.at, old.goal, landing, self.age)
        };
        if !self.send_for_wood(world, around, trip) {
            return false;
        }
        if niche == Some(site) {
            self.shelter.lost_step(site);
        }
        true
    }

    pub(super) fn pickup_spot(
        &self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        x: f32,
        top: f32,
    ) -> Option<Vec2> {
        let [left, right] = self.floor_span();
        if !(left..=right).contains(&x) {
            return None;
        }
        let at = self.ground(world, around, x)?;
        let pitch = self.layout.pitch;
        let half = (top - at.y) * 0.5;
        (!around.wet(at)
            && !around.near_crow(at, pitch)
            && world.current_cuboid_is_clear(
                at + Vec2::Y * half,
                0.,
                Vec2::new(self.spaceling.spec().radius + TOLERANCE, half - FLOOR_GAP),
                CollisionGroups::ALL,
                &[body().entity, perch()],
            ))
        .then_some(at)
    }

    /// Check for a higher foothold overhead or on the way to the
    /// search area. The pilot has to land there and pay for both legs.
    pub(super) fn stop_above_search(
        &mut self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        landing: Vec2,
    ) -> bool {
        let pitch = self.layout.pitch;
        let blocks = blocks(self.layout, around.surfaces);
        let stop = self.shelter.steps().find_map(|(wood, site)| {
            let first = site.feet.x - self.feet.x;
            let next = landing.x - site.feet.x;
            let overhead = first.abs() <= CELL_HALF * pitch && next.abs() > pitch;
            if self.perch == Some(site) || (first * next <= 0. && !overhead) {
                return None;
            }
            self.step_landing(world, &blocks, around, site, wood)
                .filter(|&(_, _, top)| {
                    self.reachable(world, top) && self.departure_energy(landing - top) <= 1.
                })
        });
        let Some((site, wood, top)) = stop else {
            return false;
        };
        self.fly_to_step(site, wood, top);
        true
    }

    pub(super) fn find_wood(
        &mut self,
        world: &mut PhysicsWorld,
        snapshot: &SpacelingSnapshot,
        around: Surroundings<'_>,
    ) -> bool {
        let Some(trip) = self.trip.as_mut().filter(|t| t.active()) else {
            return false;
        };
        let Plan::FindBase {
            log, search, block, ..
        } = &mut trip.plan
        else {
            return false;
        };
        if self.phase == Phase::Standing && self.place != Place::Floor(trip.landing) {
            let next = *trip;
            if !self.send_for_wood(world, around, next) {
                self.abandon_wood(world);
            }
            return true;
        }
        if self.phase == Phase::Standing && self.still < STAND_TICKS {
            return true;
        }
        // One check from the ground. An empty spot ends the return
        // without starting another sweep or cutting a replacement.
        if matches!(trip.recall, Some(Recall::Returning { .. })) {
            let job = Trip {
                plan: Plan::FlyBase { log: *log },
                ..*trip
            };
            if self.phase != Phase::Standing
                || !job.visible(world, &self.spaceling)
                || !self.recover(world, around, job, None)
            {
                self.abandon_wood(world);
            }
            return true;
        }
        if self.phase == Phase::Standing {
            self.enter(Phase::Walking);
            return true;
        }
        let mut seen = false;
        let action = search.decide(
            snapshot,
            None,
            || {
                let nearby = self
                    .spaceling
                    .visible_material(world, |id| id == solid(trip.wood));
                seen = !nearby.is_empty();
                nearby
            },
            |p| p.x,
            1. / SECOND as f32,
        );
        let started = trip.started;
        let block = *block;
        if search.target().is_some() {
            let found = Trip {
                plan: Plan::FlyBase { log: *log },
                recall: None,
                ..*trip
            };
            if self.recover(world, around, found, block) {
                return true;
            }
        } else if search.step() != FetchStep::Exhausted {
            // The eye can see past the end of the walk. Keep the
            // sighting for later without extending this search.
            if seen && block.is_none() {
                trip.saw_step(world, around.grove);
            }
            self.control.walk = action.walk;
            if action.walk != 0. {
                self.facing = action.walk.signum();
            }
            return true;
        }
        // The second shelter is a backup. A missed pair is no
        // reason to cut up another log.
        if block.is_some() {
            self.abandon_wood(world);
            return true;
        }
        // Keep the repair's deadline even after a fruitless walk. Never
        // turn the search into an unrelated floor delivery.
        if let Some(mut replacement) = self.pick_wood(world, around).filter(|t| t.site.is_some()) {
            replacement.started = started;
            if self.send_for_wood(world, around, replacement) {
                return true;
            }
        }
        self.abandon_wood(world);
        true
    }

    fn recover(
        &mut self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        mut trip: Trip,
        block: Option<BodyId>,
    ) -> bool {
        let Some(motion) = world.motion(trip.wood).filter(|&m| match block {
            Some(_) => {
                still(m) && salvage::work_surface(world, trip.wood, self.layout.floor_y).is_some()
            }
            None => resting(world, trip.wood, m),
        }) else {
            return false;
        };
        let Some(piece) = offcut(around.grove, trip.wood) else {
            return false;
        };
        let Some(load) = world.body_mass(trip.wood) else {
            return false;
        };
        let height = piece.half.x.min(piece.half.y) * 2.;
        let sites = self.shelter.step_sites(self.layout, around);
        trip.from = motion.position.x;
        trip.approach(self.age, trip.from);
        if let Some(block) = block {
            return self.board_pair(world, trip, block, load, height, &sites);
        }
        if let Some(roof) = trip.storage() {
            // The floor sighting and the eventual pickup can be far apart.
            if trip.storage_cost(self, world, roof, load, &sites).is_none() {
                return false;
            }
        } else if !trip.plan_lift(world, self, load, height, &sites) {
            return false;
        }
        let way = trip.way();
        if (self.feet.x - trip.at) * way < 0. {
            let Some(landing) = self.pickup_spot(
                world,
                around,
                trip.at + way * ROOM_BEYOND,
                self.layout.floor_y + WALK_HEIGHT,
            ) else {
                return false;
            };
            if !self.approach_wood(world, landing, true) {
                return false;
            }
            trip.landing = landing;
        } else {
            trip.landing = self.feet;
            self.place = Place::Floor(self.feet);
            self.enter(Phase::Standing);
        }
        self.trip = Some(trip);
        true
    }
}
