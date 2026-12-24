//! Try the opening in both directions. If the roof gives way, take the
//! same route but keep going beyond the reach of the falling timber.
use super::*;

// A draining pool can keep a film on the soles for a long time.
// Two percent of the upright capsule is below the boot rim.
const WADING_FRACTION: f32 = 0.02;

impl ShelterSite {
    /// A missing ground peg is repairable if the wall and beam still
    /// form one assembly, level and at rest on the new ground. Never
    /// walk under a loose beam or overwrite a failed connection.
    fn can_reanchor(self, world: &PhysicsWorld, up: Vec2) -> bool {
        self.standing_roof(world) && self.base.standing(world, up, self.wall_joint)
    }

    /// The wall and beam of a ground-level shelter are still joined.
    /// A pilot must inspect the footing separately before entering.
    pub fn standing_roof(self, world: &PhysicsWorld) -> bool {
        self.floor.is_none()
            && self.inside_foot.is_none()
            && world
                .connection(self.wall_joint)
                .is_some_and(|j| j.root_body == self.base.timber.body)
            && self.roof_up(world)
    }

    /// After working at the post, wait nearer the exit. Keep at least
    /// half a boot radius on the board and the whole helmet under
    /// cover, with half a plank's thickness to spare for sway.
    fn by_door(self, v: &SiteView, world: &PhysicsWorld, radius: f32) -> Option<f32> {
        let board = self.floor?;
        if !self.reinforced(world) {
            return None;
        }
        let center = world.motion(board.timber.body)?.position;
        let lip = (center - v.origin).dot(v.out) - 0.5 * board.size(world, v.up)?.x;
        let eave = v.load.x - v.half_length;
        Some((lip + 0.5 * radius).max(eave + radius + 0.5 * v.thickness))
    }

    /// Test the actual silhouettes along the gravity tangent. An
    /// unpinned end can still be floating over the swimmer's head.
    fn kick_clear(
        self,
        world: &PhysicsWorld,
        suit: &SpacelingSnapshot,
        spec: SpacelingSpec,
    ) -> bool {
        let along = right(suit.up);
        let tilt = Vec2::Y.rotate_radians(suit.motion.angle).dot(along).abs();
        let radius = spec.radius + spec.half_segment * tilt;
        self.roof.pieces().all(|piece| {
            let Some(board) = world.motion(piece.body) else {
                return true;
            };
            let offset = board.position - suit.motion.position;
            let tangent = along.rotate_radians(-board.angle);
            let width = tangent.x.abs() * piece.half.x + tangent.y.abs() * piece.half.y;
            let height = tangent.y.abs() * piece.half.x + tangent.x.abs() * piece.half.y;
            offset.dot(suit.up) < -height || offset.dot(along).abs() > radius + width
        })
    }

    /// Floodwater can throw wood past the edge of the collapse. Only
    /// step away from a visible piece descending over the suit.
    pub(super) fn falling_timber(self, pilot: &SpacelingAssembly, world: &PhysicsWorld) -> bool {
        let Some(suit) = pilot.snapshot(world) else {
            return false;
        };
        let pieces = || {
            [self.base.timber.body, self.block.body]
                .into_iter()
                .chain(self.roof.pieces().map(|wood| wood.body))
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
    /// Once the pilot sets down the beam, even an unfinished roof can
    /// be directly overhead. Clear it on foot before lighting the pack.
    pub fn in_doorway(&self) -> bool {
        matches!(
            self.stage,
            Leave | Return | Brace | Inside | Reanchor | Evacuate | SeekAir
        ) || (self.roof && matches!(self.stage, Land | Fit))
    }

    pub fn evacuate(&mut self) {
        if !matches!(self.stage, Evacuate | SeekAir) && self.in_doorway() {
            self.begin(Evacuate);
        }
    }

    /// A returning pilot starts outside the door after checking the
    /// standing timbers. Keep the original measure of a safe eave.
    pub fn revisit(&mut self, site: ShelterSite, world: &PhysicsWorld, up: Vec2) -> bool {
        if self.stage != Outside
            || (!site.intact(world) && !site.can_reanchor(world, up))
            || self.follow_support(site.base, world).is_none()
        {
            return false;
        }
        self.setback = 0.;
        self.begin(if site.intact(world) { Return } else { Reanchor });
        true
    }

    pub(super) fn brace(
        &mut self,
        v: &SiteView,
        site: ShelterSite,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
    ) -> HandAction {
        // Leave time for a full second at each hole after stepping in.
        const APPROACH: f32 = 0.4;
        let mut input = HandAction::default();
        let height = pilot.spec().half_height() + v.deck_height;
        if site.reinforced(world) || self.elapsed >= APPROACH + 2. {
            // A poor fit still leaves the original pin in service.
            self.begin(Inside);
        } else if facing * v.side < 0. {
            self.aim(v, v.wall.x, height);
            input.walk = v.side * 0.015;
        } else if self.elapsed <= APPROACH
            && let Some(board) = site.floor
            && site
                .base
                .inside_fit(board, pilot, world, facing, BraceHole::Wide)
                .is_none()
            && let Some(base) = world.motion(site.base.timber.body)
        {
            // Take a short step to reach farther under the post. Leave
            // 2.5 cm between the suit and the wall before pressing.
            let clearance = 0.5 * v.base_size.x + pilot.spec().radius + 0.025;
            let target = (base.position - v.origin).dot(v.out) - clearance;
            if v.here.x < target {
                self.aim(v, target, height);
                input.walk = v.side * ((target - v.here.x) * 2.2).clamp(0.015, 0.075);
            }
        }
        input
    }

    pub(super) fn unsafe_roof(
        &mut self,
        site: ShelterSite,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
    ) -> bool {
        let Some((start, side)) = self.start else {
            return true;
        };
        let floor = world
            .collider_body(site.base.support)
            .and_then(|b| world.motion(b));
        let Some((ground, roof)) = floor.zip(world.motion(site.roof.handle().body)) else {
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
        let foot = if site.intact(world) {
            world.connection_pose(site.base.foot).map(|p| p.0)
        } else if self.stage == Reanchor && site.can_reanchor(world, suit.up) {
            // The repair has no ground pin yet. Check the same clearance
            // against the landing before taking even one step under it.
            world
                .collider_body(site.base.support)
                .and_then(|b| world.body_point_to_world(b, start))
        } else {
            None
        };
        let Some(foot) = foot else {
            return true;
        };
        let span = site.roof.half_span();
        let axis = super::roof::along(site.roof.handle(), roof.angle);
        let end = roof.position
            - foot
            - axis
                * (axis.dot(right(suit.up) * side).signum()
                    * super::roof::length(site.roof.handle())
                    * 0.5);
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
        site: ShelterSite,
        world: &PhysicsWorld,
        inside: f32,
        spec: SpacelingSpec,
    ) -> HandAction {
        let floor = spec.half_height();
        let (target, tolerance) = match self.stage {
            Leave => (v.load.x - site.roof.half_span() - 0.3, 0.),
            _ => match site.by_door(v, world, spec.radius) {
                Some(wait) => (wait.min(inside), 0.01),
                None => (inside, 0.08),
            },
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
        let standing = v.deck.map_or(v.on_ground, |deck| {
            v.suit.support.is_some_and(|s| s.collider == deck)
        });
        if self.stage == Inside && standing && (target - v.here.x).abs() < tolerance {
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
            self.begin(if site.inside_foot.is_some() && !site.reinforced(world) {
                Brace
            } else {
                Inside
            });
        } else if self.stage != Leave && !standing {
            self.goal = None;
            self.begin(Evacuate);
        }
        HandAction::default()
    }

    /// The escape route belongs to the footing. It stays useful even
    /// after a piece breaks free, drifts or disappears from the world.
    fn landing(
        &self,
        site: ShelterSite,
        world: &PhysicsWorld,
        spec: SpacelingSpec,
        up: Vec2,
    ) -> Option<NavigationGoal> {
        let (point, side) = self.start?;
        let support = site.base.support;
        let floor = world.collider_body(support)?;
        let origin = world.body_point_to_world(floor, point)?;
        let out = right(up) * -side;
        let radius = spec.radius;
        // Aim beyond the whole fallen wall and roof. On a short ledge
        // still clear the full roof length, leaving a boot's radius
        // for braking beyond the outer boot. A second move away from
        // drifting timber must buy the extra distance too.
        let clear = 2. * site.roof.half_span() + radius + self.setback;
        let reach = clear + 2. * (site.base.timber.half.y + site.block.half.y);
        // Probe far enough to keep the full retreat on open ground.
        // Allow an extra suit width for drift while treading water.
        let drift = if self.stage == SeekAir {
            2. * radius
        } else {
            0.
        };
        let edge = origin + out * (reach + 2. * radius + drift);
        let (limit, _) = world.nearest_boundary_point(support, edge)?;
        let room = (limit - origin).dot(out) - 2. * radius;
        if room < clear || (limit - origin).dot(up).abs() > 0.05 {
            return None;
        }
        let feet = origin + out * (room - drift).clamp(clear, reach);
        let (ground, _) = world.nearest_boundary_point(support, feet)?;
        if ground.distance_to(feet) > 0.05 {
            return None;
        }
        let goal = feet + up * spec.half_height();
        Some(NavigationGoal::target(
            self.stage as u64 + 32,
            goal,
            world.velocity_at_point(floor, goal)?,
        ))
    }

    pub(super) fn retreat(
        &mut self,
        site: ShelterSite,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        dt: f32,
    ) -> Option<HandAction> {
        let suit = pilot.snapshot(world)?;
        let flood = self.stage == SeekAir;
        if (!flood && self.elapsed > 3.) || suit.needs_get_up() || pilot.grip(world).is_some() {
            return None;
        }
        let goal = self.landing(site, world, pilot.spec(), suit.up)?;
        self.goal = Some(goal);
        let along = right(suit.up);
        let dx = (goal.position - suit.motion.position).dot(along);
        if suit.swimming {
            self.steady = 0.;
            // A kick from the bottom is also a jump. Paddle out from
            // under the live eave first, even as the roof moves.
            let floor = world.collider_body(site.base.support)?;
            let drift = suit.motion.linear_velocity
                - world.velocity_at_point(floor, suit.motion.position)?;
            return Some(HandAction {
                walk: ((dx - 0.25 * drift.dot(along)) * 3.).clamp(-1., 1.),
                jump_held: pilot.swim.visor_submerged
                    && !suit.grounded()
                    && site.kick_clear(world, &suit, pilot.spec()),
                ..Default::default()
            });
        }
        let floor = world.collider_body(site.base.support)?;
        let settled = dx.abs() < 0.03
            && suit.relative_speed.abs() < 0.1
            && suit
                .support
                .is_some_and(|s| world.collider_body(s.collider) == Some(floor));
        if flood && !suit.grounded() {
            self.steady = 0.;
            return Some(HandAction {
                walk: (dx * 3.5).clamp(-3., 3.) / jetpack::AIR_SPEED,
                ..Default::default()
            });
        }
        if settled && (!flood || pilot.swim.submerged_fraction <= WADING_FRACTION) {
            self.steady += dt;
            if flood && self.steady < 0.5 {
                return Some(HandAction::default());
            }
            // The same job remembers the doorway and the original
            // eave height. Never walk back into a collapsed shelter.
            if flood && !self.unsafe_roof(site, pilot, world) {
                self.setback = 0.;
                self.begin(Return);
            } else {
                self.begin(Outside);
            }
            self.goal = None;
            return Some(HandAction::default());
        }
        self.steady = 0.;
        Some(HandAction {
            walk: (dx * 2.8).clamp(-1., 1.),
            ..Default::default()
        })
    }
}
