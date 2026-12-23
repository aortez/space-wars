//! A flood can leave one board beyond the reach of a loaded flight.
//! Find one place to recharge with the same board still in hand.
//! On either trip, rain can force an earlier stop on the bank.
use super::*;
use crate::world::{BodyKind, PhysicsId};

/// A fixed bank can be exchanged for two drain panels during the flight.
/// Keep that mark in the world. On a moving bank it travels with the body.
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub(super) enum Route {
    #[default]
    Direct,
    ViaFixed {
        ground: ColliderId,
        height: f32,
        at: Vec2,
    },
    ViaMoving {
        ground: ColliderId,
        height: f32,
        local: Vec2,
    },
}

impl Route {
    pub(super) fn ground(self) -> Option<ColliderId> {
        match self {
            Self::Direct => None,
            Self::ViaFixed { ground, .. } | Self::ViaMoving { ground, .. } => Some(ground),
        }
    }

    fn height(self) -> f32 {
        match self {
            Self::Direct => CLEARANCE,
            Self::ViaFixed { height, .. } | Self::ViaMoving { height, .. } => height,
        }
    }

    fn landing(self, world: &PhysicsWorld) -> Option<(Vec2, Vec2)> {
        match self {
            Self::Direct => None,
            Self::ViaFixed { at, .. } => Some((at, Vec2::ZERO)),
            Self::ViaMoving { ground, local, .. } => {
                let body = world.collider_body(ground)?;
                let at = world.body_point_to_world(body, local)?;
                Some((at, world.velocity_at_point(body, at)?))
            }
        }
    }
}

/// Height of the pilot's centre above the bank during the crossing.
const CLEARANCE: f32 = 1.8;
/// Keep the two metres around the landing free for boots and swinging wood.
const MARGIN: f32 = 1.;
/// Brake early enough for the load to swing forward before touchdown.
const BRAKING: f32 = jetpack::AIR_ACCELERATION * 0.75;

pub(super) fn approach_speed(distance: f32) -> f32 {
    let stop = (distance - recovery::FINAL).max(0.);
    (SPEED * SPEED + 2. * BRAKING * stop)
        .sqrt()
        .min(recovery::CRUISE)
}

struct Bank<'a> {
    world: &'a PhysicsWorld,
    pilot: &'a SpacelingAssembly,
    ground: ColliderId,
    exclude: &'a [PhysicsId],
    up: Vec2,
    out: Vec2,
}

impl Bank<'_> {
    fn clear(&self, center: Vec2, half: Vec2) -> bool {
        self.world.current_cuboid_is_clear(
            center,
            -self.out.angle_radians(),
            half,
            self.pilot.spec().collision_groups,
            self.exclude,
        )
    }

    fn stop_at(&self, at: Vec2, height: f32) -> Option<Route> {
        // A flat footing under the pilot and both ends of the load.
        // Check from just clear of the ground to above the helmet.
        let flat = [-MARGIN, 0., MARGIN].into_iter().all(|d| {
            let end = at + self.out * d;
            self.world
                .nearest_boundary_point(self.ground, end)
                .is_some_and(|(p, _)| p.distance_to(end) < 0.02)
        });
        if !flat || !self.clear(at + self.up * 1.25, Vec2::new(MARGIN, 1.22)) {
            return None;
        }
        let body = self.world.collider_body(self.ground)?;
        Some(if self.world.body_kind(body)? == BodyKind::Fixed {
            Route::ViaFixed {
                ground: self.ground,
                height,
                at,
            }
        } else {
            Route::ViaMoving {
                ground: self.ground,
                height,
                local: self.world.world_point_to_body(body, at)?,
            }
        })
    }

    fn clear_launch(&self, feet: Vec2, rise: f32, span: f32) -> bool {
        let spec = self.pilot.spec();
        let up = self.up;
        let out = self.out;
        // The suit steers as it rises. Check the first half and full
        // metre separately so the jump can clear low tools and logs.
        let half = spec.half_height() + 0.05;
        let height = rise + approach::APPROACH_HEIGHT;
        let mut low = 0.02;
        for lift in [half, 2. * half, height] {
            let seconds = lift / spec.jump_speed.min(jetpack::RISE_SPEED);
            let run = (0.5 * jetpack::AIR_ACCELERATION * seconds * seconds)
                .min(jetpack::AIR_SPEED * seconds)
                .min(span - LIP_CLEAR);
            let high = height + half;
            if !self.clear(
                feet + up * ((low + high) * 0.5) - out * (run * 0.5),
                Vec2::new(run * 0.5 + spec.radius, (high - low) * 0.5),
            ) {
                return false;
            }
            low = lift;
        }
        let reach = (span - LIP_CLEAR) * 0.5;
        self.clear(
            feet + up * height - out * reach,
            Vec2::new(reach + spec.radius, half),
        )
    }

    /// A turn in midair gets no free jump. Include the drift while
    /// braking and the drop before the pack can arrest a descent.
    fn clear_turn(
        &self,
        suit: SpacelingSnapshot,
        relative: Vec2,
        feet: Vec2,
        rise: f32,
        span: f32,
    ) -> bool {
        let outward = relative.dot(self.out).max(0.);
        let turn = outward / jetpack::AIR_ACCELERATION;
        let drift = 0.5 * outward * turn;
        let vertical = relative.dot(self.up);
        let fall = (-vertical).max(0.);
        let brake = fall / (jetpack::THRUST - crate::SURFACE_GRAVITY);
        let dip = 0.5 * fall * brake;
        let crossing = turn + recovery::crossing_time(span + drift);
        let Some(cost) = site::flight_cost(self.world, self.pilot, rise + dip, crossing, 0.) else {
            return false;
        };
        if cost + brake / jetpack::BURN_SECONDS + site::LANDING_RESERVE > suit.energy {
            return false;
        }

        // Check the whole turn from the farthest drift back to the lip.
        let spec = self.pilot.spec();
        let coast = vertical.max(0.).powi(2) / (2. * crate::SURFACE_GRAVITY);
        let low = (-dip).min(rise + approach::APPROACH_HEIGHT - spec.half_height());
        let high = (rise + approach::APPROACH_HEIGHT + spec.half_height())
            .max(coast + 2. * spec.half_height())
            + 0.05;
        let height = high - low;
        let bottom = feet + self.up * low;
        let inward = span - LIP_CLEAR;
        self.clear(
            bottom + self.up * (height * 0.5) + self.out * ((drift - inward) * 0.5),
            Vec2::new((drift + inward) * 0.5 + spec.radius, height * 0.5),
        )
    }
}

impl Loft {
    pub(super) fn route(
        self,
        world: &PhysicsWorld,
        pilot: &SpacelingAssembly,
        board: TimberPeg,
        up: Vec2,
    ) -> Option<Route> {
        let out = right(up) * self.side;
        let load = world.body_mass(board.timber.body)?;
        let wood = world.motion(board.timber.body)?.position;
        let goal = top(world, board.support, up)?;
        let span = (wood - goal).dot(out);
        if span < 0. {
            return None;
        }
        if recovery::can_deliver(world, pilot, (goal - wood).dot(up), span, load) {
            return Some(Route::Direct);
        }

        // Only split a long crossing. A stop cannot make an excessive
        // load or a climb beyond the pack's range possible.
        let ground = self.ground;
        let (here, _) = world.nearest_boundary_point(ground, wood)?;
        if span <= recovery::LONG_HAUL
            || (here - wood).dot(out).abs() > 0.03
            || here.distance_to(wood) > 1.
        {
            return None;
        }
        let bank = Bank {
            world,
            pilot,
            ground,
            exclude: &[pilot.body().entity, board.timber.body.entity],
            up,
            out,
        };
        let rise = (goal - here).dot(up);
        // Start halfway. Try the neighbouring metres on either side
        // if timber occupies the landing or the climb needs more fuel.
        // Only raise the flight for a second pass. A fallen log
        // can stack on another and obstruct an otherwise clear route.
        // Budget the climb and survey the full height of the load.
        for lift in [0., 0.5] {
            let height = CLEARANCE + lift;
            for offset in [0., 1., -1., 2., -2., 3., -3., 4., -4.] {
                let leg = span * 0.5 + offset;
                let at = here - out * leg;
                // Leave room below the flight for the swinging end.
                if recovery::can_deliver(world, pilot, height, leg + PICKUP, load)
                    && recovery::can_deliver(world, pilot, rise, span - leg + PICKUP, load)
                    && let Some(stop) = bank.stop_at(at, height)
                    && bank.clear(
                        (at + here) * 0.5 + up * (1.72 + lift),
                        Vec2::new(leg * 0.5, 0.93),
                    )
                {
                    return Some(stop);
                }
            }
        }
        None
    }
}

impl LoftBuilder {
    /// Fly straight back empty-handed from a distant part of the bank
    /// or turn around during the outward flight. If the way is blocked
    /// the host can still find a closer landing and call `revisit` there.
    pub fn return_across_bank(
        &mut self,
        loft: Loft,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
    ) -> bool {
        let Some(suit) = pilot.snapshot(world) else {
            return false;
        };
        let up = suit.up;
        let Some(goal) = top(world, loft.deck.support, up) else {
            return false;
        };
        let out = right(up) * loft.side;
        let spec = pilot.spec();
        let feet = suit.motion.position - up * spec.half_height();
        let span = (feet - goal).dot(out);
        let rise = (goal - feet).dot(up);
        if suit.needs_get_up()
            || suit.swimming
            || pilot.jetpack().is_none()
            || pilot.grip(world).is_some()
            || span < LIP_CLEAR
            || loft.berth(world, up, spec, 0.).is_none()
        {
            return false;
        }
        let bank = Bank {
            world,
            pilot,
            ground: loft.ground,
            exclude: &[pilot.body().entity],
            up,
            out,
        };
        let clear = if let Some(support) = suit.support {
            support.collider == loft.ground
                && suit.energy >= 0.99
                && span > recovery::LONG_HAUL
                && rise > 0.
                && site::can_fly(world, pilot, rise, recovery::crossing_time(span), 0.)
                && bank.clear_launch(feet, rise, span)
        } else {
            world
                .collider_body(loft.deck.support)
                .and_then(|body| world.velocity_at_point(body, goal))
                .is_some_and(|v| {
                    bank.clear_turn(suit, suit.motion.linear_velocity - v, feet, rise, span)
                })
        };
        if !clear || !self.revisit(loft, world) {
            return false;
        }
        self.cruise = true;
        true
    }

    /// Cover is out of reach. Shorten the flight to the first clear
    /// spot along the surveyed path, leaving enough room to brake.
    /// Supply the current floor colliders, which can have changed
    /// since the pilot took off. Their order does not affect distance.
    pub fn land_early(
        &mut self,
        loft: Loft,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        floors: impl IntoIterator<Item = ColliderId>,
    ) {
        let Some(suit) = pilot.snapshot(world) else {
            return;
        };
        if suit.grounded() {
            return;
        }
        let up = suit.up;
        let out = right(up) * loft.side;
        let board = self.board(loft);
        let ignore = [pilot.body().entity, board.timber.body.entity];
        // Measure from the intended landing back toward the pilot.
        let (stop, back, speed, exclude) = match self.stage {
            BankFlight => {
                let Some((stop, _)) = self.route.landing(world) else {
                    return;
                };
                (stop, out, recovery::CRUISE, &ignore[..])
            }
            Descend => {
                // Returning empty, the deck marks the far end of the
                // search. Only exclude the pilot from the clearance check.
                let Some(deck) = world.motion(loft.deck.timber.body) else {
                    return;
                };
                let stop = deck.position - up * FLOORBOARD_HALF.x + out * PICKUP;
                (stop, -out, jetpack::AIR_SPEED, &ignore[..1])
            }
            _ => return,
        };
        let span = (suit.motion.position - stop).dot(back);
        let brake = speed.powi(2) / (2. * BRAKING);
        // The workshop slab can have just been replaced by drain
        // panels. Check the current shapes, even before the next
        // physics step puts them in the spatial index.
        let mut best = span - MARGIN * 0.5;
        let mut updated = false;
        let needs_rebind = self.stage == BankFlight
            && self
                .route
                .ground()
                .is_some_and(|g| world.collider_body(g).is_none());
        let mut rebound = None;
        for ground in floors {
            let bank = Bank {
                world,
                pilot,
                ground,
                exclude,
                up,
                out,
            };
            if needs_rebind && rebound.is_none() {
                rebound = bank.stop_at(stop, self.route.height());
            }
            for offset in 0..12 {
                let distance = brake + offset as f32;
                if distance >= best {
                    break;
                }
                let at = stop + back * (span - distance);
                if let Some(nearer) = bank.stop_at(at, self.route.height()) {
                    self.route = nearer;
                    best = distance;
                    updated = true;
                    break;
                }
            }
        }
        if !updated && let Some(route) = rebound {
            self.route = route;
        }
    }

    pub(super) fn fly_to_bank(
        &mut self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        view: &mut ApproachView,
    ) -> Option<HandAction> {
        let (at, velocity) = self.route.landing(world)?;
        let x = view.across(at);
        let distance = view.x - x;
        if let Some(support) = view.suit.support {
            if support.collider != self.route.ground()?
                || distance.abs() > MARGIN - pilot.spec().radius
            {
                return None;
            }
            self.begin(if self.stage == Descend {
                Outside
            } else {
                BankRecharge
            });
            return Some(HandAction::default());
        }
        if view.suit.energy <= 0.01 {
            return None;
        }
        view.velocity = velocity;
        if self.stage == Descend {
            let speed = (2. * BRAKING * distance.abs())
                .sqrt()
                .min(jetpack::AIR_SPEED);
            let height = if distance.abs() > recovery::FINAL {
                CLEARANCE
            } else {
                pilot.spec().half_height() - 0.04
            };
            return Some(view.fly(x, view.height(at) + height, speed, 8.));
        }
        let height = if distance > 1.5 {
            self.route.height()
        } else {
            pilot.spec().half_height() - 0.04
        };
        let input = view.fly(x, view.height(at) + height, approach_speed(distance), 5.);
        Some(approach::swing(input, self.elapsed))
    }
}
