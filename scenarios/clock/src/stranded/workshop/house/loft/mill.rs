//! An empty-handed stop on the way to a deck. Even if the deck washes
//! away, keeping the motor and the last cut together leaves a spare.
mod clearance;

use super::*;
use engine_rapier::spaceling::grip::Haul;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum MillStop {
    Secure,
    Refasten,
    Uncover {
        log: BodyId,
        limit: f32,
        past: f32,
        next: Option<BodyId>,
    },
    CrossLog(Option<BodyId>),
    Clear {
        limit: f32,
    },
    Settle,
    Leave,
}

/// Both ends must be accessible in turn. The motor can be on either
/// side of the block, well away from its original place after a flood.
pub(super) struct Mill<'a> {
    view: MillView<'a>,
    nozzle: Vec2,
    out: f32,
    floor: f32,
}

impl<'a> Mill<'a> {
    pub(super) fn survey(view: MillView<'a>, world: &PhysicsWorld, floor: f32) -> Option<Self> {
        let block = view.stand.timber.body;
        let nozzle = world.motion(view.jet.body())?.position;
        let out = (nozzle.x - world.motion(block)?.position.x).signum();
        (view.stand.clamped(world, view.jet) && (nozzle.y - floor).abs() <= 0.5).then_some(Self {
            view,
            nozzle,
            out,
            floor,
        })
    }

    fn lane(&self, world: &PhysicsWorld, room: f32) -> bool {
        scavenging::lane_clear(
            world,
            &[
                body().entity,
                self.view.stand.timber.body.entity,
                self.view.jet.body().entity,
            ],
            self.nozzle.x,
            self.nozzle.x + self.out * room,
            self.floor,
            2.,
        )
    }

    // A spent block still carries a motor worth saving. Only the
    // original stop on the way to a deck requires another usable cut.
    pub(super) fn has_spare(&self, world: &PhysicsWorld, around: Surroundings<'_>) -> bool {
        around
            .grove
            .iter()
            .any(|t| t.can_saw_floor(world, self.view.stand.timber.body))
    }

    pub(super) fn bare_end(&self, pilot: &Stranded, world: &PhysicsWorld) -> Option<f32> {
        Some(
            self.view
                .stand
                .mill_stance(&pilot.spaceling, world, self.view.jet)?
                .x,
        )
    }

    pub(super) fn nearby(
        &self,
        pilot: &Stranded,
        world: &PhysicsWorld,
        pickup: Vec2,
    ) -> Option<f32> {
        if self.view.stand.anchored(world) {
            return None;
        }
        let x = self.bare_end(pilot, world)?;
        ((x - pickup.x).abs() < 4.).then_some(x)
    }

    pub(super) fn for_spare(
        &self,
        pilot: &Stranded,
        world: &PhysicsWorld,
        tried: bool,
    ) -> Option<(Landing, f32)> {
        let clear = self.lane(world, 1.5);
        if clear && !self.view.stand.anchored(world) {
            return Some((Landing::Direct, self.nozzle.x + self.out * 0.6));
        }
        let x = self.bare_end(pilot, world)?;
        // Check the whole retreat before attempting a pull. Keep its
        // far end as a stopping point in case the load sticks.
        let limit = x - self.out * 3.;
        let [left, right] = pilot.floor_span();
        if tried
            || (!clear
                && (!(left..=right).contains(&limit)
                    || !scavenging::lane_clear(world, &[body().entity], x, limit, self.floor, 2.)))
        {
            return None;
        }
        Some((Landing::Mill(MillStop::Clear { limit }), x))
    }
}

impl MillStop {
    pub(super) fn clearing(self) -> bool {
        matches!(self, Self::Uncover { .. } | Self::CrossLog(_))
    }

    pub(super) fn maintenance(self) -> bool {
        self == Self::Refasten || self.clearing()
    }

    pub(super) fn work(
        &mut self,
        mill: MillView<'_>,
        fastening: &mut Fastening,
        pilot: &Stranded,
        world: &mut PhysicsWorld,
        around: Surroundings<'_>,
        elapsed: u64,
    ) -> Option<(Stage, HandAction)> {
        let suit = &pilot.spaceling;
        let state = suit.snapshot(world)?;
        let secure = matches!(self, Self::Secure | Self::Refasten);
        let pegged = mill.stand.anchored(world);
        let mut action = HandAction::default();
        let leaving = *self == Self::Refasten && pegged;
        let weather = if leaving {
            Crossing::weather(pilot, around)
        } else {
            Crossing::Home
        };
        let unsafe_to_work = *self == Self::Leave
            || around.wet(pilot.feet + Vec2::Y * 0.03)
            || state.needs_get_up()
            || elapsed > 5 * SECOND
            || (self.clearing() && (pegged || !around.quiet_floor()))
            || weather == Crossing::Cover
            || (!leaving && around.raining() && (!secure || pegged || elapsed > 2 * SECOND));
        let Some(mill) = Mill::survey(mill, world, pilot.layout.floor_y)
            .filter(|m| !unsafe_to_work && (self.maintenance() || m.has_spare(world, around)))
        else {
            *fastening = Fastening::default();
            return Some((Stage::Away, action));
        };
        let side = mill.out;
        let block = mill.view.stand.timber.body;
        if secure != pegged {
            // Face the block from the bare end. Never start a cut here.
            // A short jump back over the log can land just out of reach.
            // Once the tool fits, let it keep checking the contact.
            // A small shift of the panel needn't restart the press.
            if *self == Self::Refasten
                && fastening.hand().is_none()
                && let Some(x) = mill.bare_end(pilot, world)
                && (x - pilot.feet.x) * side > 0.025
            {
                action.walk = ((x - pilot.feet.x) * 1.5).clamp(-0.16, 0.16);
            } else if pilot.facing != side {
                action.walk = side * 0.02;
            }
            let bare = (world.motion(block)?.position.x - pilot.feet.x) * side > 0.;
            fastening.work_mill(
                mill.view,
                suit,
                world,
                pilot.facing,
                bare && action.walk == 0.,
                DT,
            );
            return Some((Stage::Building, action));
        }

        *fastening = Fastening::default();
        if let Some(step) = self.drag(&mill, pilot, world, around, state.relative_speed) {
            return Some(step);
        }
        // Set the block down before hopping around to the nozzle.
        let ready = match *self {
            Self::Settle => {
                state.relative_speed.abs() < 0.10 && mill.bare_end(pilot, world).is_some()
            }
            Self::CrossLog(_) => state.relative_speed.abs() < 0.10 && suit.grip(world).is_none(),
            _ => true,
        };
        let stage = if elapsed > 0 && state.energy >= 0.99 && ready && weather == Crossing::Home {
            Stage::Returning
        } else {
            Stage::Building
        };
        Some((stage, action))
    }

    /// Either pull the mill away from an obstruction at the nozzle or
    /// pull a log away from the peg stance. A clear path with an empty
    /// hand lets the caller move on to the jump.
    fn drag(
        &mut self,
        mill: &Mill<'_>,
        pilot: &Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        speed: f32,
    ) -> Option<(Stage, HandAction)> {
        let suit = &pilot.spaceling;
        let grip = suit.grip(world);
        let side = mill.out;
        let mut action = HandAction::default();
        let leave = Some((Stage::Away, action));
        let (target, limit, clear, next) = match *self {
            Self::Clear { limit } => (
                mill.view.stand.timber.body,
                limit,
                mill.lane(world, if grip.is_some() { 1.7 } else { 1.5 }),
                Self::Settle,
            ),
            Self::Uncover {
                log,
                limit,
                past,
                next,
            } => {
                let Some((a, b)) = world.body_solid_bounds(log) else {
                    return leave;
                };
                let clear = if side < 0. { a.x > past } else { b.x < past };
                (log, limit, clear, Self::CrossLog(next))
            }
            _ => return None,
        };
        if grip.is_some_and(|held| held.collider.entity != target.entity) {
            return leave;
        }
        if clear {
            if grip.is_none() {
                if matches!(next, Self::CrossLog(_)) {
                    *self = next;
                }
                return None;
            }
            action.toggle = true;
            *self = next;
        } else if (pilot.feet.x - limit) * side <= suit.spec().radius
            || !pilot.safe_workshop_spot(Vec2::new(limit, mill.floor), around)
            || !scavenging::lane_clear(world, &[body().entity], pilot.feet.x, limit, mill.floor, 2.)
        {
            return leave;
        } else if grip.is_some() {
            action.walk = -side * 0.22;
        } else if pilot.facing != side {
            action.walk = side * 0.02;
        } else if speed.abs() < 0.10 {
            if (matches!(next, Self::CrossLog(_))
                && !Haul::can_drag_end(world, target, engine_rapier::SURFACE_GRAVITY))
                || suit
                    .grip_target(world, side, timber_handle)
                    .is_none_or(|(id, _)| id.entity != target.entity)
            {
                return leave;
            }
            action.toggle = true;
        }
        Some((Stage::Building, action))
    }
}
