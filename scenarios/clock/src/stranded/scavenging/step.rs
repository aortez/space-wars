//! Carry a step up the side of a sheltered digit and climb onto it.
use super::*;
use engine_rapier::spaceling::jetpack;

/// Keep watch long enough for the next event even at Calm's longest pause.
const WATCH_TICKS: u64 = 75 * SECOND;
const LANDING_OFFSET: f32 = 0.4;
/// Space for the pilot and the suspended load beyond the near edge.
const EDGE_GAP: f32 = 1.1;

fn edge(site: Block, way: f32, pitch: f32) -> f32 {
    site.feet.x - way * (CELL_HALF * pitch + EDGE_GAP)
}

fn boots(goal: f32, way: f32, spec: SpacelingSpec) -> f32 {
    goal + way * (HAND_OFFSET + spec.radius)
}

fn on_ledge(world: &PhysicsWorld, wood: BodyId) -> bool {
    world
        .surface_contacts(solid(wood))
        .any(|c| c.collider.entity == perch() && c.normal.y > 0.8)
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
        let layout = pilot.layout;
        let spec = pilot.spaceling.spec();
        let Some(cut) = grove
            .iter()
            .find_map(|tree| tree.offcut(world, self.wood, Crosscut::Quarter))
        else {
            return;
        };
        let Some(mass) = world.body_mass(body()) else {
            return;
        };
        let gravity = world.gravity().length();
        if !Carry::can_lift(cut.mass.mass, gravity) {
            return;
        }
        let way = self.way();
        let from = boots(self.at, way, spec);
        let choice = sites
            .iter()
            .copied()
            .filter_map(|b| {
                let side = pilot.shelter.step_side(b, cut.length.min(cut.width))?;
                // Aim inside one half of the pool. Keep the pilot on the
                // far side of the load from the approach to the landing.
                let goal = b.feet.x + side * LANDING_OFFSET;
                let x = boots(goal, way, spec);
                let approach = edge(b, way, layout.pitch);
                let rise = b.feet.y - layout.floor_y;
                let energy = Carry::ascent_energy(
                    x - from,
                    rise,
                    approach - x,
                    gravity,
                    cut.mass.mass / mass,
                );
                if (approach - self.at) * way < 0. || energy + flight::RESERVE > 1. {
                    return None;
                }
                let proposed = Trip {
                    site: Some(b),
                    goal,
                    ..*self
                };
                proposed
                    .lift_clear(world, layout.floor_y)
                    .then_some((b, goal, energy))
            })
            .min_by(|a, b| a.2.total_cmp(&b.2));
        if let Some((site, goal, _)) = choice {
            self.site = Some(site);
            self.goal = goal;
        }
    }

    pub(super) fn supported(&self, world: &PhysicsWorld, motion: BodyMotion) -> bool {
        (self.at - self.goal).abs() < TOLERANCE
            && if self.site.is_some() {
                still(motion) && on_ledge(world, self.wood)
            } else {
                resting(world, self.wood, motion)
            }
    }
}

impl Stranded {
    pub(in crate::stranded) fn step_site(&self) -> Option<Block> {
        self.trip.filter(Trip::active)?.site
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
            self.control.walk = (8. * dx).clamp(-2., 2.) / jetpack::AIR_SPEED;
        }
    }
}
