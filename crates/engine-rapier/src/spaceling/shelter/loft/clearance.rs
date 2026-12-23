//! Runoff can leave a loose log across the deck. If the hand cannot
//! reach the plank, lift the near end of the log and walk it forward.
use super::*;
use crate::spaceling::grip::{HAND_OFFSET, Haul};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(super) enum Stance {
    #[default]
    Near,
    Wide,
    AfterPush,
    /// Walk backwards off this log before changing ends on the bank.
    OnLog(ColliderId),
}

// Measure from outside the log in the direction of the approach.
// The bank may be moving and the log may tilt during the push.
fn near_end(world: &PhysicsWorld, log: ColliderId, out: Vec2) -> Option<Vec2> {
    let centre = world.motion(world.collider_body(log)?)?.position;
    Some(world.nearest_boundary_point(log, centre + out * 2.)?.0)
}

impl Loft {
    /// Use an off-centre grip only on a loose load resting on the deck.
    /// Check the sweep on the far side as well as the landing.
    pub(super) fn obstruction(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        up: Vec2,
    ) -> Option<(ColliderId, Vec2)> {
        if !self.roof.anchored(world)
            || world.joints_on(self.deck.timber.body).next().is_some()
            || !recovery::rests(world, self.deck, self.ground, up)
        {
            return None;
        }
        let at = world.motion(self.deck.timber.body)?.position;
        let base = world.nearest_boundary_point(self.ground, at)?.0;
        let out = right(up) * self.side;
        let (cover, log) = world
            .surface_contacts(self.floor())
            .filter_map(|c| {
                if !c.impulses_enabled
                    || c.normal.dot(up) >= -0.98
                    || c.collider.entity == pilot.body().entity
                {
                    return None;
                }
                let log = world.collider_body(c.collider)?;
                Haul::can_drag_end(world, log, crate::SURFACE_GRAVITY).then_some((c.collider, log))
            })
            .min_by_key(|(collider, _)| *collider)?;
        let edge = (near_end(world, cover, out)? - base).dot(out);
        let target = edge + HAND_OFFSET;
        let spec = pilot.spec();
        let start = target + spec.radius + 0.25;
        let back = 2. * world.body_solid_radius(log)? + spec.radius;
        if edge <= 0.
            || edge > 1.
            || ![-back, start].into_iter().all(|offset| {
                let foot = base + out * offset;
                world
                    .nearest_boundary_point(self.ground, foot)
                    .is_some_and(|(point, _)| {
                        point.distance_to(foot) < crate::spaceling::joinery::GAP
                    })
            })
            || !world.current_cuboid_is_clear(
                base + out * ((start - back) * 0.5) + up * spec.half_height(),
                -out.angle_radians(),
                Vec2::new((start + back) * 0.5, spec.half_height() - 0.03),
                spec.collision_groups,
                &[
                    pilot.body().entity,
                    log.entity,
                    self.deck.timber.body.entity,
                ],
            )
        {
            return None;
        }
        Some((cover, base + out * target))
    }
}

impl LoftBuilder {
    pub(super) fn uncover(
        &mut self,
        loft: Loft,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
        eligible: impl Fn(ColliderId) -> bool,
        view: &mut ApproachView,
    ) -> Option<HandAction> {
        let suit = view.suit;
        if suit.support?.collider != loft.ground {
            return None;
        }
        let mut input = HandAction::default();
        if self.stage == ReachLog {
            let (log, feet) = loft.obstruction(pilot, world, suit.up)?;
            if let Some(walk) = view.stand_at(view.across(feet), 1., facing * loft.side) {
                input.walk = walk;
            } else if pilot.grip_target(world, facing, eligible)?.0 == log {
                input.toggle = true;
                self.begin(PushAside);
            } else {
                return None;
            }
        } else {
            let log = pilot.grip(world)?.collider;
            let end = near_end(world, log, right(suit.up) * loft.side)?;
            let x = view.across(world.motion(loft.deck.timber.body)?.position);
            // Release when half the plank shows or the hand is over
            // its middle. Continuing would shove both pieces along.
            if view.across(end) - x <= FLOORBOARD_HALF.x
                || view.x - x <= HAND_OFFSET
                || self.elapsed >= 1.5
            {
                input.toggle = true;
                self.stance = Stance::AfterPush;
                self.begin(Approach);
            } else {
                input.walk = view.walk(x);
            }
        }
        Some(input)
    }
}
