//! Find a place to stand at the mill after the flood. Start outside
//! the debris and work back toward the peg, one grip at a time.
use super::*;

struct Pull {
    log: BodyId,
    feet: Vec2,
    limit: f32,
}

impl Pull {
    fn stop(self, past: f32, next: Option<BodyId>) -> (MillStop, Vec2) {
        (
            MillStop::Uncover {
                log: self.log,
                limit: self.limit,
                past,
                next,
            },
            self.feet,
        )
    }

    fn room(&self, world: &PhysicsWorld, except: &[PhysicsId]) -> bool {
        scavenging::lane_clear(world, except, self.feet.x, self.limit, self.feet.y, 2.)
    }
}

impl Mill<'_> {
    pub(in super::super) fn clear_peg_stance(
        &self,
        pilot: &Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        stance: f32,
    ) -> Option<(MillStop, Vec2)> {
        let radius = pilot.spaceling.spec().radius;
        let inner = self.pull(pilot, world, around, stance - radius, stance + radius)?;
        if inner.room(world, &[body().entity]) {
            // Give the boots room to brake on the far side of the jump.
            let past = stance - self.out * (HAND_OFFSET + pilot.landing_radius());
            return Some(inner.stop(past, None));
        }
        // A second log can block the retreat. Check that moving just
        // that log would open it and there's room to do the first pull.
        let outer = self.pull(pilot, world, around, inner.feet.x, inner.limit)?;
        if !inner.room(world, &[body().entity, outer.log.entity])
            || !outer.room(world, &[body().entity])
        {
            return None;
        }
        let past = inner.limit - self.out * pilot.landing_radius();
        Some(outer.stop(past, Some(inner.log)))
    }

    /// Only plan against a single loose log resting across this interval.
    /// Approach the end away from the nozzle, facing the mill.
    fn pull(
        &self,
        pilot: &Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        from: f32,
        to: f32,
    ) -> Option<Pull> {
        let mut logs = around
            .grove
            .iter()
            .flat_map(|tree| tree.loose_segments(world))
            .filter_map(|log| {
                let (a, b) = world.body_solid_bounds(log)?;
                (a.x < from.max(to) && b.x > from.min(to) && a.y < self.floor + 0.1)
                    .then_some((log, if self.out < 0. { b.x } else { a.x }))
            });
        let (log, edge) = logs.next()?;
        if logs.next().is_some()
            || !Haul::can_drag_end(world, log, engine_rapier::SURFACE_GRAVITY)
            || !scavenging::resting(world, log, world.motion(log)?)
        {
            return None;
        }
        let x = edge - self.out * HAND_OFFSET;
        let feet = pilot.house_footing(world, around, x)?;
        let limit = x - self.out * RETREAT;
        pilot
            .safe_workshop_spot(Vec2::new(limit, feet.y), around)
            .then_some(Pull { log, feet, limit })
    }
}
