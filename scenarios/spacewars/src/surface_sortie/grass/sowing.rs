//! A seed goes onto the soil currently supporting the pilot's feet.
//! A prepared strip can have been mined, flooded or occupied since setup.
use super::*;

struct Sowing<'a> {
    parent: plants::OrganismId,
    grass: Grass,
    ground: RootUptake<'a>,
}

impl Bed {
    pub(in crate::surface_sortie) fn lose_seed(&mut self, seed: CarriedSeed) {
        self.plants.lose_carried_grass_seed(seed.parent);
    }

    fn sowing<'a>(&self, world: &'a SpacewarsState, pilot: &SurfacePilot) -> Option<Sowing<'a>> {
        let seed = pilot.carried_seed?;
        if !pilot.controls_armed
            || world.physics.material_queries_dirty
            || pilot.vitals.is_some_and(|v| !v.alive())
        {
            return None;
        }
        let body = pilot.body()?;
        let suit = pilot.snapshot(&world.physics)?;
        let support = suit.support?;
        if suit.balance != SpacelingBalance::Balanced
            || support.collider.role.value() < physics::terrain_spec().first_chunk_role
            || physics::planet_index(support.collider.entity).is_none()
        {
            return None;
        }
        let r = field(world, support.collider.entity.value(), self.availability)?;
        let foot = support.local_surface;
        let origin = r
            .geometry
            .contact_cell(r.terrain, foot.position, foot.normal)?;
        if r.terrain.cell(origin)?.material != SOIL.id {
            return None;
        }
        let up = biological_up(world, &r, [origin.x, origin.y])?;
        let site = Site { origin, up };
        let mut grass = site.policy(r.assembly.plant_support());
        grass.traits.starting_reserves = seed.reserves;
        let blade = site.cell(0, 1);
        let blade = [blade.x, blade.y];
        physiology::exposed_point(world, &r, blade, up)?;
        // The planter alone can stand here. Normal germination checks
        // include the suit, so the seed waits for the player to move.
        let planet = r.assembly.body();
        let angle = r.world.motion(planet)?.angle;
        for cell in [grass.origin, blade] {
            if !r.world.current_cuboid_is_clear(
                position(&r, cell),
                angle,
                Vec2::splat(0.5),
                CollisionGroups::ALL,
                &[planet.entity, body.body().entity],
            ) {
                return None;
            }
        }
        Some(Sowing {
            parent: seed.parent,
            grass,
            ground: r,
        })
    }

    pub(in crate::surface_sortie) fn can_sow(
        &self,
        world: &SpacewarsState,
        pilot: &SurfacePilot,
    ) -> bool {
        self.sowing(world, pilot).is_some_and(|s| {
            self.plants.can_sow_grass(
                s.parent,
                &s.grass,
                &GrassEnvironment {
                    roots: &s.ground,
                    physiology: &s.ground,
                },
                self.support_limit,
            )
        })
    }

    pub(in crate::surface_sortie) fn sow(
        &mut self,
        world: &SpacewarsState,
        pilot: &SurfacePilot,
    ) -> bool {
        self.sowing(world, pilot).is_some_and(|s| {
            self.plants.sow_grass(
                s.parent,
                s.grass,
                &GrassEnvironment {
                    roots: &s.ground,
                    physiology: &s.ground,
                },
                self.support_limit,
            )
        })
    }
}
