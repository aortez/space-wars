//! The surface pilot's one hand. Held debris stays in the terrain lifecycle.
use super::*;
use engine_rapier::spaceling::grip::{GripLoss, GripMotion};
use engine_rapier::world::ColliderId;

fn handles(
    fragments: &std::collections::BTreeSet<u64>,
    terrain: &terrain::TerrainState,
) -> impl Fn(ColliderId) -> bool {
    move |id| fragments.contains(&id.entity.value()) || terrain.wood.contains_key(&id.entity)
}

/// Both pilot controllers and the HUD see the reachable point or the actual
/// hold. The object number identifies a loose body, never a solver handle.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub enum SurfaceHand {
    Reachable {
        object: u64,
        point: Vec2,
    },
    Holding {
        object: u64,
        point: Vec2,
        side: f32,
        force: f32,
        motion: GripMotion,
    },
    Lost(GripLoss),
    Missed,
}

impl SurfacePilot {
    pub(super) fn control_hand(&mut self, world: &mut SpacewarsState, input: SurfaceSortieAction) {
        // Consume the raw edge even when a transfer, the recovery chord or
        // the release gate suppressed this tick's effective controls.
        let toggle = input.brake_held && !self.brake_was_held && !input.interact_held;
        self.brake_was_held = self.input.brake_held;
        let Occupancy::OnFoot(body) = &mut self.occupancy else {
            if input.horizontal.abs() > 0.01 {
                self.facing = input.horizontal.signum();
            }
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
    pub fn hand(&self, player: usize) -> Option<SurfaceHand> {
        let pilot = self.pilots.get(player)?;
        let body = pilot.body()?;
        let physics = &self.world.physics;
        if let Some(grip) = body.grip(&physics.world) {
            return Some(SurfaceHand::Holding {
                object: grip.collider.entity.value(),
                point: grip.point,
                side: grip.side,
                force: grip.force,
                motion: grip.motion,
            });
        }
        if let Some(loss) = body.grip_loss() {
            return Some(SurfaceHand::Lost(loss));
        }
        if !physics.material_queries_dirty
            && (!physics.terrain_fragments.is_empty() || !self.world.terrain.wood.is_empty())
            && let Some((id, point)) = body.grip_target(
                &physics.world,
                pilot.facing,
                handles(&physics.terrain_fragments, &self.world.terrain),
            )
        {
            return Some(SurfaceHand::Reachable {
                object: id.entity.value(),
                point,
            });
        }
        pilot
            .missed_grip
            .filter(|tick| self.world.tick.saturating_sub(*tick) < 60)
            .map(|_| SurfaceHand::Missed)
    }
}
