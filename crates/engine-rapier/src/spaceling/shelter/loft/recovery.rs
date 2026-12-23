//! Inspect a loose board after leaving a delivery unfinished. Keep
//! the real peg and board identities even when the bank has shifted.
use super::*;

/// What the next delivery needs, in the frame of the current bank.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BoardWork {
    /// Fly up empty-handed to fasten a board that stayed on its ledge.
    Fasten,
    /// Approach from the stock side. The mark is at boot height.
    Fetch(Vec2),
    /// Grip the other end first to make room for the launch.
    PullFree(Vec2),
    /// Land directly beside the board on a grounded log.
    FromLog { support: ColliderId, feet: Vec2 },
    /// The original board no longer has a usable pickup.
    Replace,
}

fn rests(world: &PhysicsWorld, peg: TimberPeg, support: ColliderId, up: Vec2) -> bool {
    let solid = ColliderId::new(peg.timber.body.entity, ColliderRole::PRIMARY, 0);
    world
        .surface_contacts(solid)
        .any(|c| c.collider == support && c.normal.dot(up) > 0.99)
}

impl Loft {
    /// The lower ledge can catch the falling roof. Two identical
    /// unfastened boards can trade jobs without moving either one.
    /// Keep each peg with its piece of wood.
    pub fn reassign(&mut self, pilot: &SpacelingAssembly, world: &PhysicsWorld) {
        let Some(suit) = pilot.snapshot(world) else {
            return;
        };
        if pilot.grip(world).is_none()
            && self.deck.timber.half == self.roof.timber.half
            && self.deck.timber.rounded == self.roof.timber.rounded
            && rests(world, self.roof, self.deck.support, suit.up)
            && rests(world, self.deck, self.ground, suit.up)
            && world.joints_on(self.roof.timber.body).next().is_none()
            && world.joints_on(self.deck.timber.body).next().is_none()
        {
            std::mem::swap(&mut self.deck.timber, &mut self.roof.timber);
            std::mem::swap(&mut self.deck.foot, &mut self.roof.foot);
        }
    }

    pub(super) fn deck_on_ledge(self, world: &PhysicsWorld, up: Vec2) -> bool {
        rests(world, self.deck, self.deck.support, up)
    }

    pub fn next_board(self, world: &PhysicsWorld) -> TimberPeg {
        if self.roof.anchored(world) {
            self.deck
        } else {
            self.roof
        }
    }

    /// Read the current contacts after the water recedes. A roof
    /// delivery commits the pilot to descending to the deck stock.
    /// Check that leg too, even if the roof is already on the ledge.
    pub fn inspect(self, pilot: &SpacelingAssembly, world: &PhysicsWorld) -> Option<BoardWork> {
        let up = pilot.snapshot(world)?.up;
        let out = right(up) * self.side;
        let ready = |peg: TimberPeg| {
            let at = world.motion(peg.timber.body)?.position;
            let delta = top(world, peg.support, up)? - at;
            let span = -delta.dot(out);
            (span >= 1.5
                && can_deliver(
                    world,
                    pilot,
                    delta.dot(up),
                    span,
                    world.body_mass(peg.timber.body)?,
                ))
            .then_some(())
        };
        if !self.roof.anchored(world) {
            if world.joints_on(self.deck.timber.body).next().is_some() {
                return None;
            }
            if rests(world, self.deck, self.ground, up) {
                ready(self.deck)?;
            } else if !self.deck_on_ledge(world, up) {
                return None;
            }
        }
        let peg = self.next_board(world);
        let seat = top(world, peg.support, up)?;
        let Some(wood) = world.motion(peg.timber.body) else {
            return Some(BoardWork::Replace);
        };
        if world.joints_on(peg.timber.body).next().is_some() {
            return None;
        }
        // A board on a neighbouring branch at the same height may
        // still have a reachable end. Never lay a second one over it.
        let delta = wood.position - seat;
        let across = delta.dot(out).abs();
        let solid = ColliderId::new(peg.timber.body.entity, ColliderRole::PRIMARY, 0);
        let alongside = delta.dot(up).abs() < 0.1
            && across < 0.86
            && world
                .surface_contacts(solid)
                .any(|c| c.normal.dot(up) > 0.99);
        if rests(world, peg, peg.support, up) || alongside {
            return (across < 0.86).then_some(BoardWork::Fasten);
        }
        if !rests(world, peg, self.ground, up) {
            if let Some(pickup) = self.log_pickup(world, pilot, peg, up)
                && ready(peg).is_some()
            {
                return Some(pickup);
            }
            return Some(BoardWork::Replace);
        }
        ready(peg)?;
        let feet = world.nearest_boundary_point(self.ground, wood.position)?.0;
        // Allow a landing beside the board and a short step into
        // position. A backwards pull also needs space for the heel.
        let room = FLOORBOARD_HALF.y + 2. * pilot.spec().radius + 0.25;
        if space(world, pilot, peg, feet, up, out, room) {
            Some(BoardWork::Fetch(feet + out * PICKUP))
        } else if space(world, pilot, peg, feet, up, -out, room + 0.10) {
            Some(BoardWork::PullFree(feet - out * PICKUP))
        } else {
            Some(BoardWork::Replace)
        }
    }

    // A board can ride a log down the bank. Wait for the log to
    // settle and require one face under both the load and the boots.
    fn log_pickup(
        self,
        world: &PhysicsWorld,
        pilot: &SpacelingAssembly,
        peg: TimberPeg,
        up: Vec2,
    ) -> Option<BoardWork> {
        let solid = ColliderId::new(peg.timber.body.entity, ColliderRole::PRIMARY, 0);
        let out = right(up) * self.side;
        let spec = pilot.spec();
        world.surface_contacts(solid).find_map(|contact| {
            let support = contact.collider;
            let log = world.collider_body(support)?;
            let settled = world.surface_contacts(support).any(|base| {
                base.collider == self.ground
                    && base.normal.dot(up) > 0.99
                    && world
                        .velocity_at_point(log, base.position)
                        .is_some_and(|v| (v - base.velocity).length() < 0.1)
            });
            if !settled || contact.normal.dot(up) < 0.99 {
                return None;
            }
            let at = TimberPeg { support, ..peg }.floor_contact(world, up)?;
            let feet = at + out * PICKUP;
            let sole = 0.10;
            let heel = feet + out * sole;
            let (edge, _) = world.nearest_boundary_point(support, heel)?;
            // Another log level with this one can catch a boot on
            // landing. Require a single footing below the suit too.
            (edge.distance_to(heel) < crate::spaceling::joinery::GAP
                && world.current_cuboid_is_clear(
                    feet,
                    -out.angle_radians(),
                    Vec2::new(sole, 0.03),
                    spec.collision_groups,
                    &[pilot.body().entity, log.entity],
                )
                && space(world, pilot, peg, at, up, out, PICKUP + spec.radius + 0.05))
            .then_some(BoardWork::FromLog { support, feet })
        })
    }
}

// Check the full width of the stance beside the board. Ignore
// just the load and the suit when measuring the gap.
fn space(
    world: &PhysicsWorld,
    pilot: &SpacelingAssembly,
    peg: TimberPeg,
    feet: Vec2,
    up: Vec2,
    side: Vec2,
    extent: f32,
) -> bool {
    let spec = pilot.spec();
    let mid = (FLOORBOARD_HALF.y + extent) * 0.5;
    world.current_cuboid_is_clear(
        feet + side * mid + up * spec.half_height(),
        -side.angle_radians(),
        Vec2::new(extent - mid, spec.half_height() - 0.03),
        spec.collision_groups,
        &[pilot.body().entity, peg.timber.body.entity],
    )
}

impl LoftBuilder {
    pub(super) fn seat_board(
        &mut self,
        loft: Loft,
        peg: TimberPeg,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        face: f32,
        view: &mut ApproachView,
    ) -> Option<HandAction> {
        let at = world.motion(peg.timber.body)?.position;
        let x = view.across(at);
        let suit = view.suit;
        let support = suit.support.map(|s| s.collider);
        let mut input = HandAction::default();
        // A long pull across branches needs time for the swing to
        // settle. For a small correction on the same bearing, let go
        // while the lower end is still swinging across the middle.
        // Waiting for it to hang straight down can stand it on end.
        let (mark, wait) = if self.realigned {
            (0.32, 0.32)
        } else {
            (0.35, 2.)
        };
        let stance = -face * mark;
        if self.stage == Rejoin {
            // Leave space for the boots on the longer side of the ledge.
            let to = x + if x > 0.07 { -0.398 } else { 0.398 };
            if support == Some(loft.ground) {
                input = view.launch_empty();
            } else if support.is_some_and(|s| s.entity == peg.timber.body.entity) {
                input.walk = view.walk(to);
            } else if !suit.grounded() {
                // Coming down from the roof, clear the edge overhead
                // before turning in toward the lower board.
                input = if self.deck && view.x > 0.85 && view.y > 1.2 {
                    view.fly(1., 0.8, 3., 5.)
                } else {
                    view.climb_empty(to, 0.41)
                };
            } else {
                self.begin(if x.abs() > 0.10 || view.height(at) > 0.20 {
                    Align
                } else {
                    Settle
                });
            }
        } else if support != Some(peg.support) {
            return None;
        } else if self.stage == Align {
            let stance = (view.x - x).signum();
            if let Some(walk) = view.line_up(x, stance, face) {
                input.walk = walk;
            } else if self.deck
                && loft.berth(world, suit.up, pilot.spec(), SWAY).is_some()
                && peg.floor_point(pilot, world, face * loft.side).is_some()
            {
                // A deck off the centre of its branch can be right
                // under the roof. Leave that fit alone.
                self.begin(Settle);
            } else {
                input.toggle = true;
                self.begin(Slide);
            }
        } else if self.elapsed > wait
            && (view.x - stance).abs() < 0.015
            && suit.relative_speed.abs() < 0.1
        {
            input.toggle = true;
            self.begin(Settle);
        } else {
            input.walk = view.walk(stance);
        }
        Some(input)
    }

    pub(super) fn free_board(
        &mut self,
        loft: Loft,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        face: f32,
        view: &mut ApproachView,
    ) -> Option<HandAction> {
        let suit = view.suit;
        let peg = loft.next_board(world);
        let at = world.motion(peg.timber.body)?.position;
        let x = view.across(at);
        let mut input = HandAction::default();
        let ground = suit.support.is_some_and(|s| s.collider == loft.ground);
        match self.stage {
            ReachAround if ground => {
                if let Some(walk) = view.line_up(x, -1., face) {
                    input.walk = walk;
                } else {
                    input.toggle = true;
                    self.begin(PullFree);
                }
            }
            PullFree if ground => {
                let out = right(suit.up) * loft.side;
                // Check for the low nozzle at boot height, even when
                // the hand has lifted the board over it.
                let feet = world.nearest_boundary_point(loft.ground, at)?.0;
                if self.elapsed > 0.24 && space(world, pilot, peg, feet, suit.up, out, 0.84) {
                    input.toggle = true;
                    self.begin(ChangeSides);
                } else {
                    input.walk = -loft.side * 0.18;
                }
            }
            ChangeSides => {
                let to = x + PICKUP;
                if !suit.grounded() {
                    // A board can land on end after the pull. Clear
                    // its height on the way over, then aim for the
                    // ground so the boots settle beside the board.
                    let y = if (view.x - to).abs() > 0.08 {
                        view.height(at) + 1.35
                    } else {
                        let floor = world.nearest_boundary_point(loft.ground, at)?.0;
                        view.height(floor) + pilot.spec().half_height() - 0.045
                    };
                    input = view.fly(to, y, 2., 5.);
                } else if view.x > x && ground {
                    self.begin(Approach);
                } else if ground && self.elapsed < 0.70 && x - view.x < 0.55 {
                    // Leave room for a board leaning against the boots
                    // to topple before jumping over it.
                    input.walk = -loft.side * 0.14;
                } else if self.elapsed > 0.55
                    && suit.energy >= 0.99
                    && suit.relative_speed.abs() < 0.1
                {
                    input.jump_held = true;
                }
            }
            _ => return None,
        }
        Some(input)
    }
}

// A longer flight crosses at cruise speed and slows down before
// entering the last part of the approach. A short carry stays slow.
pub(super) const LONG_HAUL: f32 = 11.;
pub(super) const CRUISE: f32 = 9.;
pub(super) const FINAL: f32 = 2.;

pub(super) fn can_deliver(
    world: &PhysicsWorld,
    pilot: &SpacelingAssembly,
    rise: f32,
    span: f32,
    load: f32,
) -> bool {
    if span <= LONG_HAUL {
        return site::within_charge(world, pilot, rise, span, load);
    }
    let crossing =
        (span - FINAL).max(0.) / CRUISE + FINAL / SPEED + CRUISE / jetpack::AIR_ACCELERATION;
    site::can_fly(world, pilot, rise, crossing, load)
}
