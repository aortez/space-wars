//! A floor search can fail before the pilot passes its missing step.
//! Keep a sighting while roaming. The next digit may restore the roof.
use super::*;

#[derive(Clone, Copy)]
pub(in crate::stranded::scavenging) enum Recall {
    /// The center is the trip's last seen position. Keep enough about
    /// the load to estimate a route without looking it up out of sight.
    Seen { height: f32, mass: f32 },
    /// One trip back to the mark, even if the wood has since moved.
    Returning {
        /// A steadier refuge may take a second lift after a recharge.
        storage: Option<Block>,
    },
    /// A missed placement still kept the pilot dry on this very piece.
    Sheltered,
}

impl Trip {
    pub(in crate::stranded) fn confirm_shelter(&mut self, wood: BodyId, site: Block) {
        if self.wood == wood
            && self.site == Some(site)
            && self.stage == Stage::Abandoned
            && matches!(self.plan, Plan::FlyBase { .. })
            && matches!(self.recall, Some(Recall::Returning { .. }))
        {
            self.recall = Some(Recall::Sheltered);
        }
    }

    pub(super) fn visible(&self, world: &PhysicsWorld, suit: &SpacelingAssembly) -> bool {
        !suit
            .visible_material(world, |c| c == solid(self.wood))
            .is_empty()
    }

    /// Only after a sighting. A moving load invalidates the old mark
    /// and needs another look once it settles.
    pub(super) fn saw_step(&mut self, world: &PhysicsWorld, grove: &[Evergreen]) {
        self.recall = None;
        if let Some(motion) = world
            .motion(self.wood)
            .filter(|&m| resting(world, self.wood, m))
            && let Some(piece) = offcut(grove, self.wood)
            && let Some(mass) = world.body_mass(self.wood)
        {
            self.at = motion.position.x;
            self.recall = Some(Recall::Seen {
                height: 2. * piece.half.x.min(piece.half.y),
                mass,
            });
        }
    }
}

impl Stranded {
    /// The walk can end before the pilot happens past the wood.
    /// Out of sight, only flooding at the remembered spot can erase it.
    pub(in crate::stranded) fn watch_for_step(
        &mut self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
    ) {
        let Some(trip) = &mut self.trip else { return };
        if trip.stage != Stage::Abandoned
            || !matches!(trip.plan, Plan::FindBase { block: None, .. })
            || matches!(trip.recall, Some(Recall::Returning { .. }))
        {
            return;
        }
        if let Some(Recall::Seen { height, .. }) = trip.recall
            && around.wet(Vec2::new(trip.at, self.layout.floor_y + height))
        {
            trip.recall = None;
            return;
        }
        if around.quiet_floor()
            && self.feet.y <= self.layout.floor_y + 2.
            && trip.visible(world, &self.spaceling)
        {
            trip.saw_step(world, around.grove);
        }
    }

    pub(in crate::stranded) fn revisit_step(
        &mut self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        sites: &[Block],
    ) -> bool {
        let Some(
            mut trip @ Trip {
                stage: Stage::Abandoned,
                plan: Plan::FindBase { original, .. },
                recall: Some(Recall::Seen { height, mass }),
                ..
            },
        ) = self.trip
        else {
            return false;
        };
        if self.phase != Phase::Standing
            || self.still < STAND_TICKS
            || self.flight.is_some()
            || !around.quiet_floor()
        {
            return false;
        }
        let niche = self
            .matching_ledge(sites, around, original)
            .filter(|&b| Some(b) != trip.site);
        // Look for a steadier home once when coming to rest. Keep
        // watching for a matching recess while the clock advances.
        let survey = self.still == STAND_TICKS
            && !self.shelter.build_preference(original, trip.wood).0
            && self.shelter.steps().all(|(id, _)| id == trip.wood);
        if !survey && niche.is_none() {
            return false;
        }
        trip.from = trip.at;
        trip.started = self.age;
        trip.approach(self.age, trip.at);
        let shelves = self.shelter.step_sites(self.layout, around);
        if survey && let Some(route) = trip.plan_storage(self, world, mass, height, &shelves) {
            trip = route;
        } else {
            let Some(site) = niche else { return false };
            trip.site = Some(site);
            trip.recall = Some(Recall::Returning { storage: None });
            if !trip.plan_lift(world, self, mass, height, &shelves) {
                return false;
            }
        }
        // Land a meter away on the side from which the load can fly.
        let Some(landing) = self.pickup_spot(
            world,
            around,
            trip.at + trip.way(),
            self.feet.y.max(self.layout.floor_y + WALK_HEIGHT),
        ) else {
            return false;
        };
        trip.landing = landing;
        self.send_for_wood(world, around, trip)
    }
}
