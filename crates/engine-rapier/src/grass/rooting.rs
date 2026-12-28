//! Resolve a loose tissue's world point on one host-selected field. This
//! samples the solid surface itself, never a nearby body or a rendered layer.
use super::*;
use engine_core::plants::grass::rooting::{Point, Site};

pub fn point(
    roots: &RootUptake<'_>,
    position: Vec2,
    velocity: Vec2,
    gravity: Vec2,
) -> Option<Point> {
    let body = roots.assembly.body();
    let local = roots.world.world_point_to_body(body, position)?;
    let coord = roots.terrain.local_to_cell(local)?;
    let cell = [coord.x, coord.y];
    let support = roots.assembly.plant_support();
    if !roots.support_valid(Some(support), cell) {
        return None;
    }
    let pitch = roots.terrain.cell_size();
    let relative = velocity - roots.world.velocity_at_point(body, position)?;
    let soil = (roots.geometry.source_cell(roots.terrain, local) == Some(coord))
        .then(|| roots.soil(cell))
        .flatten();
    Some(Point {
        site: Site {
            support,
            cell,
            up: local_up(roots, gravity).ok()?,
        },
        offset: (local - roots.terrain.cell_center(coord)) / pitch,
        relative_speed: relative.length() / pitch,
        soil,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        SURFACE_GRAVITY,
        terrain::{TerrainAssembly, TerrainSpec},
        world::*,
    };
    use engine_core::plants::grass::rooting::MAX_SPEED;
    use engine_terrain::{Material, Terrain, TerrainGeometry};

    #[test]
    fn motion_is_measured_at_the_touching_point_in_the_live_material_frame() {
        let dirt = MaterialId(1);
        let rock = MaterialId(2);
        let terrain = Terrain::generate(
            10,
            6,
            0.5,
            vec![
                Material {
                    id: dirt,
                    hardness: 10,
                },
                Material {
                    id: rock,
                    hardness: 100,
                },
            ],
            |c| {
                if c.y > 2 {
                    MaterialId::VOID
                } else if c.x < 3 {
                    rock
                } else {
                    dirt
                }
            },
        )
        .unwrap();
        let geometry = TerrainGeometry::new(&terrain);
        let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
        let assembly = TerrainAssembly::insert(
            &mut world,
            PhysicsId::new(1),
            BodySpec {
                kind: BodyKind::KinematicVelocity,
                position: Vec2::new(-5., 4.),
                linear_velocity: Vec2::new(3., 2.),
                angular_velocity: 2.,
                angle: 0.25,
                ..Default::default()
            },
            &terrain,
            &geometry,
            TerrainSpec::default(),
        )
        .unwrap();
        world.step(1. / 60.);
        let roots = RootUptake {
            world: &world,
            assembly: &assembly,
            terrain: &terrain,
            geometry: &geometry,
            dirt,
            rates: [1000; 2],
            availability: [1000, 250],
            tick_ms: 1000,
        };
        let at = |x, y| {
            world
                .body_point_to_world(assembly.body(), terrain.cell_center(CellCoord::new(x, y)))
                .unwrap()
        };
        let p = at(8, 2);
        let v = world.velocity_at_point(assembly.body(), p).unwrap();
        assert!(v.length() > 1.);
        let gravity = -Vec2::Y * SURFACE_GRAVITY;
        let riding = point(&roots, p, v, gravity).unwrap();
        assert_eq!(riding.site.cell, [8, 2]);
        assert_eq!(riding.site.up, [0, 1]);
        assert_eq!(riding.soil, Some([1000, 250]));
        assert!(riding.relative_speed < 0.0001);
        for velocity in [Vec2::ZERO, Vec2::new(3., 2.), v + Vec2::X * 0.11] {
            assert!(point(&roots, p, velocity, gravity).unwrap().relative_speed > MAX_SPEED);
        }
        assert_eq!(
            point(&roots, p, v, Vec2::X * SURFACE_GRAVITY)
                .unwrap()
                .site
                .up,
            [-1, 0]
        );
        assert!(point(&roots, p, v, Vec2::ZERO).is_none());
        for pos in [at(1, 2), at(7, 4)] {
            assert_eq!(point(&roots, pos, v, gravity).unwrap().soil, None);
        }
        world.remove_entity(PhysicsId::new(1));
        let stale = RootUptake {
            world: &world,
            assembly: &assembly,
            terrain: &terrain,
            geometry: &geometry,
            dirt,
            rates: [1000; 2],
            availability: [1000; 2],
            tick_ms: 1000,
        };
        assert!(point(&stale, p, v, gravity).is_none());
    }
}
