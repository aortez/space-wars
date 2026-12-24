//! Inspect a loose board after leaving a delivery unfinished. Keep
//! the real peg and board identities even when the bank has shifted.
use super::*;

/// Room beyond the board for the pilot to jump over it and turn.
const TURN_ROOM: f32 = 0.84;

/// What the next delivery needs, in the frame of the current bank.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BoardWork {
    /// Fly up empty-handed to fasten a board that stayed on its ledge.
    Fasten,
    /// Approach from the stock side. The mark is at boot height.
    Fetch(Vec2),
    /// Bring the exposed deck up to its shelf before fixing a loose roof.
    StoreDeck(Vec2),
    /// Grip the other end first to make room for the launch.
    PullFree(Vec2),
    /// Stand at the end of a loose log covering the deck.
    Uncover(Vec2),
    /// Land beside the board on a grounded log. From the near end
    /// the pilot must pull it down to the bank before changing ends.
    FromLog {
        support: ColliderId,
        feet: Vec2,
        pull: bool,
    },
    /// The original board no longer has a usable pickup.
    Replace,
}

pub(super) fn rests(world: &PhysicsWorld, peg: TimberPeg, support: ColliderId, up: Vec2) -> bool {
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

    // The flood can stack the roof on the deck. With both boards
    // settled the pilot can reach the upper one from the bank.
    pub(super) fn can_lift(
        self,
        world: &PhysicsWorld,
        peg: TimberPeg,
        ground: ColliderId,
        up: Vec2,
    ) -> bool {
        rests(world, peg, ground, up)
            || (ground == self.ground
                && peg.timber.body == self.roof.timber.body
                && self.stock_peg().floor_contact(world, up).is_some()
                && TimberPeg {
                    support: self.floor(),
                    ..peg
                }
                .balanced_contact(world, up)
                .is_some())
    }

    /// The next board to fasten. A storage trip leaves both pegs free.
    pub fn next_board(self, world: &PhysicsWorld) -> TimberPeg {
        if self.roof.anchored(world) {
            self.deck
        } else {
            self.roof
        }
    }

    /// Inspect both loads before committing to the next trip.
    /// When the roof is already aloft, a flight to distant stock
    /// can save a whole crossing and keep the deck out of the water.
    pub fn inspect(self, pilot: &SpacelingAssembly, world: &PhysicsWorld) -> Option<BoardWork> {
        let up = pilot.snapshot(world)?.up;
        let out = right(up) * self.side;
        let ready = |peg: TimberPeg| {
            let at = world.motion(peg.timber.body)?.position;
            let delta = top(world, peg.support, up)? - at;
            let span = -delta.dot(out);
            if span < 1.5 {
                return None;
            }
            self.route(world, pilot, peg, up)
        };
        let roof_fixed = self.roof.anchored(world);
        let stored = |peg: TimberPeg| {
            self.on_bank(peg).anchored(world) && world.joints_on(peg.timber.body).eq([peg.foot])
        };
        // After fastening the roof the empty descent to the waiting
        // deck still has to fit in one flight.
        let on_return = || ready(self.deck).filter(|flight| *flight == Route::Direct);
        let deck_on_bank = if roof_fixed {
            false
        } else if stored(self.deck) {
            on_return()?;
            false
        } else if world.joints_on(self.deck.timber.body).next().is_some() {
            return None;
        } else if rests(world, self.deck, self.ground, up) {
            on_return()?;
            true
        } else if self.deck_on_ledge(world, up) {
            false
        } else {
            return None;
        };
        // Enough room for a landing beside a board and a step to the grip.
        let room = FLOORBOARD_HALF.y + 2. * pilot.spec().radius + 0.25;
        let peg = self.next_board(world);
        let seat = top(world, peg.support, up)?;
        let Some(wood) = world.motion(peg.timber.body) else {
            return Some(BoardWork::Replace);
        };
        // A peg holds the board without a contact manifold. A return
        // still needs a clear stance on the correct side for the lift.
        if stored(peg) {
            ready(peg)?;
            let feet = world.nearest_boundary_point(self.ground, wood.position)?.0;
            if space(world, pilot, peg, feet, up, out, room) {
                return Some(BoardWork::Fetch(feet + out * PICKUP));
            }
            // The roof may still be wedged against the motor. The
            // pilot can pull its peg from the same end used to fit it.
            return (!roof_fixed && space(world, pilot, peg, feet, up, -out, room + 0.10))
                .then_some(BoardWork::PullFree(feet - out * PICKUP));
        }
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
            if across >= 0.86 {
                return None;
            }
            if deck_on_bank
                && let Some(at) = self.stock_peg().floor_contact(world, up)
                && space(world, pilot, self.deck, at, up, out, room)
            {
                return Some(BoardWork::StoreDeck(at + out * PICKUP));
            }
            return Some(BoardWork::Fasten);
        }
        if !self.can_lift(world, peg, self.ground, up) {
            if let Some(pickup) = self.log_pickup(world, pilot, peg, up)
                && ready(peg).is_some()
            {
                return Some(pickup);
            }
            return Some(BoardWork::Replace);
        }
        ready(peg)?;
        let feet = world.nearest_boundary_point(self.ground, wood.position)?.0;
        // A backwards pull also needs space for the heel.
        if space(world, pilot, peg, feet, up, out, room) {
            Some(BoardWork::Fetch(feet + out * PICKUP))
        } else if space(world, pilot, peg, feet, up, -out, room + 0.10) {
            Some(BoardWork::PullFree(feet - out * PICKUP))
        } else if let Some((_, stance)) = self.obstruction(pilot, world, up) {
            Some(BoardWork::Uncover(stance))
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
            let plank = TimberPeg { support, ..peg };
            let sole = 0.10;
            // A boot brushing the edge on landing can tip an overhanging
            // board. Land one extra half-sole away, then walk to the grip.
            let (at, setback) = match plank.floor_contact(world, up) {
                Some(at) => (at, PICKUP),
                None => (plank.balanced_contact(world, up)?, PICKUP + sole),
            };
            let stand = |side: Vec2, pull| {
                let feet = at + side * setback;
                let heel = feet + side * sole;
                let (edge, _) = world.nearest_boundary_point(support, heel)?;
                // A neighbouring log can catch a boot during landing.
                // Both boots must fit on this one.
                (edge.distance_to(heel) < crate::spaceling::joinery::GAP
                    && world.current_cuboid_is_clear(
                        feet,
                        -side.angle_radians(),
                        Vec2::new(sole, 0.03),
                        spec.collision_groups,
                        &[pilot.body().entity, log.entity],
                    )
                    && space(
                        world,
                        pilot,
                        peg,
                        at,
                        up,
                        side,
                        setback + spec.radius + 0.05,
                    ))
                .then_some(BoardWork::FromLog {
                    support,
                    feet,
                    pull,
                })
            };
            if let Some(lift) = stand(out, false) {
                return Some(lift);
            }
            let pull = stand(-out, true)?;
            // On the other end the load would trail the pilot on the
            // way to the branch. Survey the step down and the room to
            // put it down and get round to the usual grip.
            let lip = world.nearest_boundary_point(support, at - out * 2.)?.0;
            let run = TURN_ROOM + PICKUP + spec.radius;
            let heel = lip - out * run;
            let floor = world.nearest_boundary_point(self.ground, heel)?.0;
            let drop = (heel - floor).dot(up);
            let half = spec.half_height() + drop * 0.5;
            ((0.0..=2. * spec.half_height()).contains(&drop)
                && (floor - heel).dot(out).abs() < 0.02
                && world.current_cuboid_is_clear(
                    floor + out * (run * 0.5) + up * half,
                    -out.angle_radians(),
                    Vec2::new(run * 0.5, half - 0.03),
                    spec.collision_groups,
                    &[pilot.body().entity, log.entity, peg.timber.body.entity],
                ))
            .then_some(pull)
        })
    }
}

// Check the full width of the stance beside the board. Ignore
// just the load and the suit when measuring the gap.
pub(super) fn space(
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
        let exposed = || {
            // If the rain blows past the upwind edge of the deck,
            // move the roof even when there is room to stand inside.
            let axis = right(suit.up);
            let wind = loft.drift.dot(axis);
            !self.working_on_deck()
                && wind.abs() > SWAY
                && loft
                    .deck
                    .floor_contact(world, suit.up)
                    .is_some_and(|deck| (at + loft.drift - deck).dot(axis) * wind > 0.)
        };
        if self.stage == Rejoin {
            // Leave space for the boots on the longer side of the ledge.
            let to = x + if x > 0.07 { -0.398 } else { 0.398 };
            // A rocking board can share the load with its branch for
            // a few ticks. Keep crossing until the boots clear the end
            // before choosing the side to grip from.
            let crossing = self.pull == Pull::Opposite
                && support == Some(peg.support)
                && (view.x - x).abs() < peg.timber.half.y;
            if support == Some(loft.ground) {
                input = view.launch_empty();
            } else if crossing || support.is_some_and(|s| s.entity == peg.timber.body.entity) {
                input.walk = view.walk(to);
            } else if !suit.grounded() {
                // Coming down from the roof, clear the edge overhead
                // before turning in toward the lower board.
                input = if self.working_on_deck() && view.x > 0.85 && view.y > 1.2 {
                    view.fly(1., 0.8, 3., 5.)
                } else {
                    view.climb_empty(to, 0.41)
                };
            } else {
                self.begin(if x.abs() > 0.10 || view.height(at) > 0.20 || exposed() {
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
            } else {
                let flat = peg.floor_point(pilot, world, face * loft.side).is_some();
                if flat && exposed() {
                    self.pull = Pull::Upwind;
                } else if flat
                    && (self.working_on_deck() || loft.deck_on_ledge(world, suit.up))
                    && loft.berth(world, suit.up, pilot.spec(), SWAY).is_some()
                {
                    // Either board can be off centre and still fit.
                    self.begin(Settle);
                    return Some(input);
                }
                input.toggle = true;
                self.begin(Slide);
            }
        } else {
            // Let a long pull settle. On the same shelf, release during
            // the first swing or the board can land upright. On the
            // exposed side let go before backing off the edge.
            let (mark, wait) = match self.pull {
                Pull::Across | Pull::Opposite => (0.35, 2.),
                Pull::Retry => (0.32, 0.32),
                Pull::Upwind | Pull::Centre | Pull::Fit => (0.38, 0.32),
            };
            let stance = -face * mark;
            let distance = (view.x - stance).abs();
            let ready = if self.pull == Pull::Upwind {
                distance < 0.05 || self.elapsed > 0.36
            } else {
                distance < 0.015 && suit.relative_speed.abs() < 0.1
            };
            if self.elapsed > wait && ready {
                input.toggle = true;
                self.begin(Settle);
            } else {
                input.walk = view.walk(stance);
            }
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
        let support = suit.support.map(|s| s.collider);
        let ground = support == Some(loft.ground);
        let on_log = matches!(self.stance, Stance::OnLog(log) if support == Some(log));
        match self.stage {
            ReachAround if ground || on_log => {
                if loft.on_bank(peg).anchored(world) {
                    return self.free_stock(loft, pilot, world, face * loft.side, view);
                }
                if self.withdrawing && !rests(world, peg, loft.ground, suit.up) {
                    return Some(input);
                }
                if let Some(walk) = view.line_up(x, -1., face) {
                    input.walk = walk;
                } else {
                    input.toggle = true;
                    self.begin(PullFree);
                }
            }
            PullFree if !ground && matches!(self.stance, Stance::OnLog(_)) => {
                // Keep the grip through the short step off the log.
                // A different landing is outside the surveyed path.
                if (support.is_some() && !on_log) || self.elapsed > 1.5 {
                    return None;
                }
                input.walk = -loft.side * 0.18;
            }
            PullFree if ground => {
                self.stance = Stance::Near;
                let out = right(suit.up) * loft.side;
                // Check for the low nozzle at boot height, even when
                // the hand has lifted the board over it.
                let feet = world.nearest_boundary_point(loft.ground, at)?.0;
                if self.elapsed > 0.24 && space(world, pilot, peg, feet, suit.up, out, TURN_ROOM) {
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
                    let floor = world.nearest_boundary_point(loft.ground, at)?.0;
                    view.velocity =
                        world.velocity_at_point(world.collider_body(loft.ground)?, floor)?;
                    let y = if (view.x - to).abs() > 0.08 {
                        view.height(at) + 1.35
                    } else {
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

pub(super) fn crossing_time(span: f32) -> f32 {
    (span - FINAL).max(0.) / CRUISE
        + span.clamp(0., FINAL) / SPEED
        + CRUISE / jetpack::AIR_ACCELERATION
}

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
    site::can_fly(world, pilot, rise, crossing_time(span), load)
}
