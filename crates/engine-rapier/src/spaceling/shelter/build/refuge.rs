//! Try the opening in both directions. If the roof gives way, take the
//! same route but keep going beyond the reach of the falling timber.
use super::*;

impl ShelterSite {
    /// Floodwater can throw wood past the edge of the collapse. Only
    /// step away from a visible piece descending over the suit.
    pub(super) fn falling_timber(self, pilot: &SpacelingAssembly, world: &PhysicsWorld) -> bool {
        let Some(suit) = pilot.snapshot(world) else {
            return false;
        };
        let pieces = || {
            [self.base.timber.body, self.block.body, self.branch.body]
                .into_iter()
                .chain(self.floor.map(|board| board.timber.body))
        };
        pilot
            .visible_material(world, |id| pieces().any(|b| b.entity == id.entity))
            .into_iter()
            .any(|(id, point)| {
                let offset = point - suit.motion.position;
                if offset.dot(suit.up) <= 0. || offset.dot(right(suit.up)).abs() > REACH {
                    return false;
                }
                let Some(body) = pieces().find(|b| b.entity.value() == id) else {
                    return false;
                };
                world
                    .velocity_at_point(body, point)
                    .is_some_and(|v| (v - suit.motion.linear_velocity).dot(suit.up) < -0.5)
            })
    }
}

impl ShelterBuilder {
    pub(super) fn unsafe_roof(
        &mut self,
        site: ShelterSite,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
    ) -> bool {
        if !site.intact(world) {
            return true;
        }
        let Some((_, side)) = self.start else {
            return true;
        };
        let floor = world
            .collider_body(site.base.support)
            .and_then(|b| world.motion(b));
        let Some((ground, roof)) = floor.zip(world.motion(site.branch.body)) else {
            return true;
        };
        let Some(suit) = pilot.snapshot(world) else {
            return true;
        };
        let Some(base) = site.base.size(world, suit.up) else {
            return true;
        };
        let floor = match site.floor {
            Some(board) => {
                let Some(size) = board.size(world, suit.up) else {
                    return true;
                };
                size.y
            }
            None => 0.,
        };
        let headroom = base.y + 2. * site.block.half.y - 2. * pilot.spec().half_height() - floor;
        // A swaying wall can pause at the top of a swing. Remember
        // the height of the open end above the foot of the post. An
        // excursion larger than the headroom is dangerous on rebound.
        let Some((foot, _)) = world.connection_pose(site.base.foot) else {
            return true;
        };
        let span = site.branch.half.x;
        let axis = Vec2::from_radians(roof.angle);
        let end = roof.position - foot - axis * (axis.dot(right(suit.up) * side).signum() * span);
        let height = end.dot(suit.up);
        let swing = height - *self.eave_height.get_or_insert(height);
        // Also leave if the moving eave could close the gap in the
        // time it takes to walk half the span, relative to the ground.
        let edge_speed = (roof.angular_velocity - ground.angular_velocity).abs() * span;
        let escape_time = span / pilot.spec().walk_speed;
        swing.abs() >= headroom || edge_speed * escape_time >= headroom
    }

    pub(super) fn check_door(
        &mut self,
        v: &SiteView,
        overhang: f32,
        inside: f32,
        floor: f32,
    ) -> HandAction {
        let target = if self.stage == Leave {
            v.load.x - overhang - 0.3
        } else {
            inside
        };
        self.aim(
            v,
            target,
            if self.stage == Leave {
                floor
            } else {
                floor + v.deck_height
            },
        );
        // Once under cover, let a springy wall sway a few centimetres
        // without shuffling the pilot back and forth in every gust.
        let standing = v
            .suit
            .support
            .is_some_and(|s| s.collider == v.deck.unwrap_or(v.support));
        if self.stage == Inside && standing && (target - v.here.x).abs() < 0.08 {
            return HandAction::default();
        }
        if !v.there(target) {
            let mut step = v.walk(target);
            // Ease off the board while testing the doorway. Rushing
            // off the edge can tip the suit as the last boot lands.
            if self.stage == Leave && v.deck.is_some() {
                step.walk = step.walk.clamp(-0.15, 0.15);
            }
            return step;
        }
        if self.stage == Leave && self.elapsed > 1.5 {
            self.begin(Return);
        } else if self.stage == Return && standing {
            self.begin(Inside);
        } else if self.stage != Leave && !standing {
            self.goal = None;
            self.begin(Evacuate);
        }
        HandAction::default()
    }

    /// The escape route belongs to the footing. It stays useful even
    /// after a piece breaks free, drifts or disappears from the world.
    pub(super) fn retreat(
        &mut self,
        site: ShelterSite,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
    ) -> Option<HandAction> {
        let (point, side) = self.start?;
        let suit = pilot.snapshot(world)?;
        if self.elapsed > 3. || suit.needs_get_up() || suit.swimming || pilot.grip(world).is_some()
        {
            return None;
        }
        let support = site.base.support;
        let floor = world.collider_body(support)?;
        let origin = world.body_point_to_world(floor, point)?;
        let along = right(suit.up);
        let reach = 2. * (site.base.timber.half.y + site.block.half.y + site.branch.half.x)
            + pilot.spec().radius
            + self.setback;
        let feet = origin - along * (side * reach);
        // Leave the outer boot a margin at the edge of the floor.
        let edge = feet - along * (side * pilot.spec().radius);
        let (ground, _) = world.nearest_boundary_point(support, edge)?;
        if ground.distance_to(edge) > 0.05 {
            return None;
        }
        let goal = feet + suit.up * pilot.spec().half_height();
        self.goal = Some(NavigationGoal::target(
            self.stage as u64 + 32,
            goal,
            world.velocity_at_point(floor, goal)?,
        ));
        let dx = (goal - suit.motion.position).dot(along);
        if dx.abs() < 0.03
            && suit.relative_speed.abs() < 0.1
            && suit.support.is_some_and(|s| s.collider == support)
        {
            self.begin(Outside);
            self.goal = None;
            return Some(HandAction::default());
        }
        Some(HandAction {
            walk: (dx * 2.8).clamp(-1., 1.),
            ..Default::default()
        })
    }
}
