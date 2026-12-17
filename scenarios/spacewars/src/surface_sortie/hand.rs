//! The surface pilot's one hand. Held debris stays in the terrain lifecycle.
use super::*;
use engine_rapier::spaceling::grip::HandAction;
pub use engine_rapier::spaceling::grip::HandObservation as SurfaceHand;
use engine_rapier::world::ColliderId;

fn handles(
    fragments: &std::collections::BTreeSet<u64>,
    terrain: &terrain::TerrainState,
) -> impl Fn(ColliderId) -> bool {
    move |id| fragments.contains(&id.entity.value()) || terrain.wood.contains_key(&id.entity)
}

impl SurfaceSortieAction {
    /// Map a hand task's controls while the pilot is on foot. The same
    /// buttons have different meanings after boarding.
    pub fn from_hand(input: HandAction) -> Self {
        Self {
            horizontal: input.walk,
            primary_held: input.jump_held,
            brake_held: input.toggle,
            ..Default::default()
        }
    }
}

impl SurfacePilot {
    pub(super) fn control_hand(&mut self, world: &mut SpacewarsState, input: SurfaceSortieAction) {
        // Consume the raw edge even when a transfer, the recovery chord or
        // the release gate suppressed this tick's effective controls.
        let toggle = input.brake_held && !self.brake_was_held && !input.interact_held;
        self.brake_was_held = self.input.brake_held;
        let Occupancy::OnFoot(body) = &mut self.occupancy else {
            engine_rapier::spaceling::turn_with_walk(&mut self.facing, input.horizontal);
            return;
        };
        let physics = &mut world.physics;
        let releasing = toggle && body.grip(&physics.world).is_some();
        body.control_grip(
            &mut physics.world,
            &mut self.facing,
            input.horizontal,
            toggle && (releasing || !physics.material_queries_dirty),
            handles(&physics.terrain_fragments, &world.terrain),
        );
        if toggle {
            self.missed_grip =
                (!releasing && body.grip(&physics.world).is_none()).then_some(world.tick);
        }
    }
}

impl SurfaceSortieState {
    /// Look for a piece to bring back. Only pilots actively looking for
    /// material need this scan, so normal match observations stay cheap.
    pub fn visible_material(&self, player: usize) -> Vec<(u64, Vec2)> {
        let physics = &self.world.physics;
        let Some(body) = self.pilots.get(player).and_then(SurfacePilot::body) else {
            return Vec::new();
        };
        if physics.material_queries_dirty {
            return Vec::new();
        }
        body.visible_material(
            &physics.world,
            handles(&physics.terrain_fragments, &self.world.terrain),
        )
    }

    pub fn hand(&self, player: usize) -> Option<SurfaceHand> {
        let pilot = self.pilots.get(player)?;
        let body = pilot.body()?;
        let physics = &self.world.physics;
        let targets = !physics.material_queries_dirty
            && (!physics.terrain_fragments.is_empty() || !self.world.terrain.wood.is_empty());
        body.observe_hand(
            &physics.world,
            pilot.facing,
            targets.then(|| handles(&physics.terrain_fragments, &self.world.terrain)),
        )
        .or_else(|| {
            pilot
                .missed_grip
                .filter(|tick| self.world.tick.saturating_sub(*tick) < 60)
                .map(|_| SurfaceHand::Missed)
        })
    }
}
