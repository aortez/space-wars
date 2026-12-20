//! The isolated moon binds only terrain. Use the same material regions,
//! work accounting and field-local contact as the duel, without tanks.
use super::*;
use engine_rapier::terrain::{GrainRotation, ImpactFractureConfig};

struct Rock<'a>(&'a Contacts);

impl ContactSurfaces for Rock<'_> {
    fn surface(&self, source: ContactSource) -> Option<ContactSurface> {
        let &Part::Ground { volume } = self.0.parts.get(&source.region)? else {
            return None;
        };
        stone_surface(volume, 1.)
    }
    fn absorb(&mut self, _: ContactSource, _: f32) {}
    fn protected(&self, _: ContactSource) -> bool {
        true
    }
}

impl Contacts {
    pub(crate) fn bind_masonry(&mut self, world: &mut PhysicsWorld, terrain: &[TerrainFragment]) {
        self.bind_parts(world, |_, c| {
            terrain
                .iter()
                .any(|p| p.id == c.entity)
                .then_some(Part::Ground {
                    volume: UNWORN_VOLUME,
                })
        });
    }

    // Only the strongest fresh collision in a substep can chip rock.
    // Keep both sides' work separate and locate them before either edit.
    pub(crate) fn masonry_impacts(
        &mut self,
        world: &mut PhysicsWorld,
        terrain: &[TerrainFragment],
    ) -> Vec<(PhysicsId, GroundImpact)> {
        if !world
            .loading_batches()
            .iter()
            .flat_map(|b| &b.events)
            .any(|e| e.transition == EpisodeTransition::Impact)
        {
            return Vec::new();
        }
        self.rock_volumes(world, terrain, terrain[0].id, 1.);
        let Ok(charges) = world.charge_contact_impacts(&mut Rock(self)) else {
            return Vec::new();
        };
        Self::rock_pair(world, terrain, &charges)
    }
    pub(super) fn rock_pair(
        world: &PhysicsWorld,
        terrain: &[TerrainFragment],
        charges: &[ContactCharge],
    ) -> Vec<(PhysicsId, GroundImpact)> {
        let Some((episode, sources, speed, work)) = charges
            .iter()
            .filter_map(|charge| {
                let ContactCharge::Charged {
                    episode,
                    sources,
                    closing_speed,
                    outcome,
                    ..
                } = charge
                else {
                    return None;
                };
                (*closing_speed > ImpactFractureConfig::default().yield_speed
                    && sources
                        .iter()
                        .all(|s| terrain.iter().any(|f| f.id == s.region.id.entity)))
                .then_some((*episode, *sources, *closing_speed, outcome.consumed))
            })
            .max_by(|a, b| (a.3[0] + a.3[1]).total_cmp(&(b.3[0] + b.3[1])))
        else {
            return Vec::new();
        };
        (0..2)
            .filter(|&i| work[i] > 0.)
            .filter_map(|side| {
                let target = sources[side].region.id.entity;
                let field = terrain.iter().find(|f| f.id == target)?;
                let strike = GroundStrike {
                    target,
                    episode,
                    side,
                    speed,
                    work: work[side],
                };
                Some((
                    target,
                    strike.on_field(world, field, 1., GrainRotation::Wide)?,
                ))
            })
            .collect()
    }
}
